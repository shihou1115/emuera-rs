use std::{path::PathBuf, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, mpsc, Mutex}, time::{SystemTime, UNIX_EPOCH}};
use emuera_core::{Config, ScriptPosition};
use crate::ai::*;
use crate::diag_analysis::DiagnosticAnalysis;
use crate::sidecar::{self, SlotBookmark, StoryBookmarks};
use emuera_llm::{
    ComfyConnectionTestResult, ComfyGenerateRequest, ComfyLoaderMode, ComfyModelCatalog,
    ComfyPresetSuggestion, ComfyUiClient, ComfyUiConfig, ConnectionTestResult, LlmClient,
    LlmConfig, ModelInfo, compose_prompts, suggest_comfy_preset,
    APPEARANCE_DRAFT_INSTRUCTION, DanbooruCandidate, DanbooruClient, DanbooruTranslation, NAME_TRANSLATION_INSTRUCTION,
    clean_appearance_tags, exact_candidate, translated_candidate, ensure_appearance, resolve_prompt_style,
    scene_prompt_instruction,
};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State, Window, Wry, menu::MenuItem};
use tauri_plugin_dialog::DialogExt;

use crate::recent::{self, RecentGameView};
use crate::session::*;

/// Native-window state shared between setup, menu events and IPC commands.
#[derive(Default)]
pub struct UiState {
    pub debug_item: Mutex<Option<MenuItem<Wry>>>,
    pub mica: AtomicBool,
}

#[derive(Serialize)]
pub struct UiEnv {
    /// True when the Mica backdrop was applied (Windows 11); the frontend then uses
    /// translucent chrome. False → opaque chrome.
    pub mica: bool,
    pub app_version: &'static str,
}

fn recent_file(app: &AppHandle) -> SessionResult<PathBuf> {
    app.path().app_data_dir().map(|d| d.join(recent::RECENT_FILE_NAME)).map_err(|e| e.to_string())
}

fn record_recent(app: &AppHandle, snap: &SessionSnapshot) {
    let (true, Some(dir)) = (snap.loaded, snap.game_dir.as_ref()) else { return; };
    let Ok(file) = recent_file(app) else { return; };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let list = recent::record(recent::load(&file), dir, &snap.title, now);
    let _ = recent::save(&file, &list);
}

/// セッションスレッドのスタック (予約のみで、実際に使った分しか確保されない)。
const SESSION_STACK_SIZE: usize = 256 * 1024 * 1024;

type Job = Box<dyn FnOnce(&mut Option<AppSession>) + Send>;

const MIN_URL_USERNAME_SECRET_CHARS: usize = 8;

fn push_url_credentials(secrets: &mut Vec<String>, raw_url: &str) {
    let Ok(url) = reqwest::Url::parse(raw_url.trim()) else { return };
    // A short username ("user", "admin") is not a credential on its own and would mangle
    // unrelated words in reports; token-style usernames (`https://<token>@host`) are long.
    if url.username().len() >= MIN_URL_USERNAME_SECRET_CHARS {
        secrets.push(url.username().to_owned());
    }
    if let Some(password) = url.password().filter(|p| !p.is_empty()) {
        secrets.push(password.to_owned());
    }
}

fn collect_llm_config_secrets(llm_cfg: &LlmConfig) -> Vec<String> {
    let mut secrets = Vec::new();
    if !llm_cfg.api_key.trim().is_empty() {
        secrets.push(llm_cfg.api_key.clone());
    }
    push_url_credentials(&mut secrets, &llm_cfg.base_url);
    if !llm_cfg.comfyui.api_key.trim().is_empty() {
        secrets.push(llm_cfg.comfyui.api_key.clone());
    }
    push_url_credentials(&mut secrets, &llm_cfg.comfyui.base_url);
    for profile in llm_cfg.profiles.values() {
        if let Some(key) = profile.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            secrets.push(key.to_owned());
        }
        if let Some(url) = profile.base_url.as_deref() {
            push_url_credentials(&mut secrets, url);
        }
    }
    secrets
}

fn collect_llm_config_secrets_from_dir(app_data_dir: &std::path::Path) -> Vec<String> {
    let cfg = emuera_llm::load_config(&app_data_dir.join(emuera_llm::LLM_CONFIG_FILE_NAME))
        .unwrap_or_default();
    collect_llm_config_secrets(&cfg)
}

pub struct SessionHost {
    jobs: mpsc::Sender<Job>,
    startup_debug: bool,
    applied_window_seq: AtomicU64,
    app_data_dir: Option<PathBuf>,
}

impl SessionHost {
    pub fn new(args: StartupArgs) -> Self {
        Self::new_with_llm(args, false)
    }

    pub(crate) fn new_with_llm(args: StartupArgs, llm_enabled: bool) -> Self {
        Self::new_with_ai(args, llm_enabled, false)
    }

    pub(crate) fn new_with_ai(args: StartupArgs, llm_enabled: bool, comfyui_enabled: bool) -> Self {
        Self::new_with_ai_and_data_dir(args, llm_enabled, comfyui_enabled, None)
    }

    pub(crate) fn new_with_ai_and_data_dir(
        args: StartupArgs,
        llm_enabled: bool,
        comfyui_enabled: bool,
        app_data_dir: Option<PathBuf>,
    ) -> Self {
        let startup_debug = args.debug_mode;
        let thread_data_dir = app_data_dir.clone();
        let (jobs, queue) = mpsc::channel::<Job>();
        // Keep the runtime and its console on one thread. IPC and asset rendering share this queue.
        // 数千行を行連結した1つの式 (SinEraTenseiP の ERH など) は式木が深く、既定の 2MB では溢れる。
        std::thread::Builder::new().name("emuera-session".into()).stack_size(SESSION_STACK_SIZE).spawn(move || {
            let mut session = AppSession::from_startup_with_ai(StartupArgs {
                game_dir: None, ..args.clone()
            }, llm_enabled, comfyui_enabled);
            let startup_game = args.game_dir.as_ref().map(|p| p.to_string_lossy().into_owned());
            let startup_save = args.save_dir.as_ref().map(|p| p.to_string_lossy().into_owned());
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session.load_startup_game(args))) {
                if let Some(dir) = thread_data_dir.as_deref() {
                    let msg = crate::diag_report::extract_panic_message_raw(payload.as_ref());
                    let mut secret_strings = collect_llm_config_secrets_from_dir(dir);
                    if let Some(game) = startup_game {
                        secret_strings.push(game);
                    }
                    if let Some(save) = startup_save {
                        secret_strings.push(save);
                    }
                    let secrets: Vec<&str> = secret_strings.iter().map(String::as_str).collect();
                    let _ = crate::diag_report::write_crash_log(dir, "session_startup", &msg, &secrets);
                }
                session = session.recover_from_panic("セッション初期化中にパニックが発生しました。");
            }
            let mut slot = Some(session);
            for job in queue {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut slot)));
            }
        }).expect("failed to spawn session thread");
        Self { jobs, startup_debug, applied_window_seq: AtomicU64::new(0), app_data_dir }
    }

    pub fn call<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut AppSession) -> SessionResult<T> + Send + 'static,
    ) -> SessionResult<T> {
        let (reply, response) = mpsc::sync_channel(1);
        self.call_async(operation, move |res| {
            let _ = reply.send(res);
        });
        response.recv().map_err(|_| "Session worker stopped".to_string())?
    }

    pub async fn call_await<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut AppSession) -> SessionResult<T> + Send + 'static,
    ) -> SessionResult<T> {
        let (reply, response) = tokio::sync::oneshot::channel();
        self.call_async(operation, move |res| {
            let _ = reply.send(res);
        });
        response.await.map_err(|_| "Session worker stopped".to_string())?
    }

    pub fn call_async<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut AppSession) -> SessionResult<T> + Send + 'static,
        on_done: impl FnOnce(SessionResult<T>) + Send + 'static,
    ) {
        let cb = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let cb_worker = std::sync::Arc::clone(&cb);
        let crash_dir = self.app_data_dir.clone();
        let res = self.jobs.send(Box::new(move |slot| {
            let session = slot.get_or_insert_with(AppSession::new);
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(session)));
            let result = match panicked {
                Ok(r) => r,
                Err(payload) => {
                    if let Some(dir) = crash_dir.as_deref() {
                        let summary = session.diagnostic_summary();
                        let mut secret_strings = collect_llm_config_secrets_from_dir(dir);
                        if let Some(game_dir) = summary.game_dir_secret.as_ref() {
                            secret_strings.push(game_dir.to_string_lossy().into_owned());
                        }
                        if let Some(save_dir) = summary.save_dir_secret.as_ref() {
                            secret_strings.push(save_dir.to_string_lossy().into_owned());
                        }
                        let secrets: Vec<&str> = secret_strings.iter().map(String::as_str).collect();
                        let msg = crate::diag_report::extract_panic_message_raw(payload.as_ref());
                        let _ = crate::diag_report::write_crash_log(dir, "session_job", &msg, &secrets);
                    }
                    // Replace potentially torn state with a clean recoverable session.
                    *slot = Some(session.recover_from_panic("処理中に内部エラー(panic)が発生しました。再起動してください。"));
                    Err("処理中に内部エラー(panic)が発生しました。".into())
                }
            };
            if let Ok(mut guard) = cb_worker.lock()
                && let Some(done) = guard.take()
            {
                done(result);
            }
        }));
        if res.is_err()
            && let Ok(mut guard) = cb.lock()
            && let Some(done) = guard.take()
        {
            done(Err("Session worker stopped".into()));
        }
    }
}

/// Applies an `emuera.config` window frame (precedence plan 1).
///
/// - The title and the resize constraints (min/max size, resizable, maximizable) always follow
///   `emuera.config`.
/// - The size, position and maximized state follow `emuera.config` only when `force_config` is set
///   (the player just saved a new frame in the settings dialog; the remembered geometry is then
///   discarded) or when no player geometry is remembered yet. Otherwise the restored
///   `ui_state.json` geometry wins. A non-sizable window still gets the configured size, since the
///   player could not have chosen another one.
/// - The programmatic resize/move runs with geometry tracking paused, so it is not recorded as the
///   player's choice, and a `SetWindowPos` position is clamped into the monitor work areas.
fn apply_window_geometry(window: &Window, ui_store: &crate::ui_state::UiStateStore, geom: &WindowGeometry, force_config: bool) {
    let _ = window.set_title(&geom.title);
    let min_w = f64::from(geom.inner_width).min(320.0);
    let min_h = f64::from(geom.inner_height).min(160.0);
    ui_store.with_tracking_paused(|| {
        if force_config {
            ui_store.clear_window_geometry();
        }
        let apply_frame = force_config || !ui_store.has_saved_geometry();
        let resize = apply_frame || !geom.sizable_window;
        let maximize = geom.sizable_window && if apply_frame {
            geom.window_maximized
        } else {
            ui_store.snapshot().maximized
        };
        // On Windows changing size constraints can restore a maximized window
        // at its maximized dimensions. Preserve the normal frame across this change.
        if (resize || cfg!(windows)) && window.is_maximized().unwrap_or(false) {
            let _ = window.unmaximize();
        }
        let _ = window.set_min_size(Some(tauri::Size::Logical(tauri::LogicalSize::new(min_w, min_h))));
        let _ = window.set_max_size(None::<tauri::Size>);
        let _ = window.set_resizable(geom.sizable_window);
        let _ = window.set_maximizable(geom.sizable_window);
        if resize {
            let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
                f64::from(geom.inner_width),
                f64::from(geom.inner_height),
            )));
            if apply_frame && geom.set_window_pos {
                set_config_window_position(window, geom);
            }
        }
        if maximize {
            let _ = window.maximize();
        }
        // Window setters are queued to the event loop; this getter waits for them (and the
        // `Resized` / `Moved` events they raise) before tracking resumes.
        let _ = window.is_maximized();
    });
}

/// Moves the window to the configured `SetWindowPos` spot, kept inside the monitor work areas.
fn set_config_window_position(window: &Window, geom: &WindowGeometry) {
    let apply_clamped = |scale: f64| {
        let (frame_w, frame_h) = window.outer_size().ok().zip(window.inner_size().ok())
            .map(|(outer, inner)| (
                f64::from(outer.width.saturating_sub(inner.width)) / scale,
                f64::from(outer.height.saturating_sub(inner.height)) / scale,
            ))
            .unwrap_or_default();
        let monitors = crate::ui_state::window_monitor_rects(window);
        match crate::ui_state::clamp_config_window_position(
            geom.window_pos_x, geom.window_pos_y,
            f64::from(geom.inner_width) + frame_w, f64::from(geom.inner_height) + frame_h,
            scale, &monitors,
        ) {
            Some((x, y)) => {
                let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
            }
            None => {
                let _ = window.set_position(tauri::Position::Logical(tauri::LogicalPosition::new(
                    f64::from(geom.window_pos_x),
                    f64::from(geom.window_pos_y),
                )));
            }
        }
    };
    let initial_scale = window.scale_factor().unwrap_or(1.0);
    apply_clamped(initial_scale);
    let post_scale = window.scale_factor().unwrap_or(initial_scale);
    if (post_scale - initial_scale).abs() > 0.001 {
        let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
            f64::from(geom.inner_width),
            f64::from(geom.inner_height),
        )));
        apply_clamped(post_scale);
    }
}

fn sync_batch_title(window: &Window, events: &[emuera_console::FrontendEvent]) {
    if let Some(title) = events.iter().rev().find_map(|ev| match ev {
        emuera_console::FrontendEvent::SetTitle(title) => Some(title),
        _ => None,
    }) {
        let _ = window.set_title(title);
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn minimize_window(window: Window) -> SessionResult<()> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pick_game_dir(app: AppHandle) -> SessionResult<Option<PathBuf>> {
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    app.dialog().file().pick_folder(move |folder| { let _ = send.send(folder); });
    let folder = tauri::async_runtime::spawn_blocking(move || receive.recv().ok().flatten())
        .await.map_err(|error| error.to_string())?;
    folder.map(|path| path.into_path().map_err(|error| error.to_string())).transpose()
}

/// File-dialog filter for the external editor executable (`None` → any file).
pub fn editor_executable_filter(target_os: &str) -> Option<(&'static str, &'static [&'static str])> {
    (target_os == "windows").then_some(("Executable", &["exe", "cmd", "bat"][..]))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pick_editor_executable(app: AppHandle) -> SessionResult<Option<PathBuf>> {
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let mut dialog = app.dialog().file();
    if let Some((name, extensions)) = editor_executable_filter(std::env::consts::OS) {
        dialog = dialog.add_filter(name, extensions);
    }
    dialog.pick_file(move |file| { let _ = send.send(file); });
    let file = tauri::async_runtime::spawn_blocking(move || receive.recv().ok().flatten())
        .await.map_err(|error| error.to_string())?;
    file.map(|path| path.into_path().map_err(|error| error.to_string())).transpose()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_session_state(app: AppHandle, window: Window, host: State<'_, SessionHost>, ui_store: State<'_, crate::ui_state::UiStateStore>) -> SessionResult<SessionSnapshot> {
    let (snap, seq, geom) = host.call_await(move |s| Ok((s.get_session_state(), s.load_seq(), s.window_geometry()))).await?;
    if let Some(geom) = geom
        && host.applied_window_seq.swap(seq, Ordering::SeqCst) != seq
    {
        // First look at a game loaded from the command line (or a reload): size the window
        // and remember the game for the launcher.
        apply_window_geometry(&window, &ui_store, &geom, false);
        record_recent(&app, &snap);
    }
    Ok(snap)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn load_game(app: AppHandle, window: Window, host: State<'_, SessionHost>, ui_store: State<'_, crate::ui_state::UiStateStore>, game_dir: PathBuf, save_dir: Option<PathBuf>, debug_mode: Option<bool>) -> SessionResult<SessionSnapshot> {
    let startup_debug = host.startup_debug;
    let (snap, seq, geom) = host.call_await(move |s| {
        let snap = s.load_game(game_dir, save_dir, debug_mode.unwrap_or(startup_debug));
        Ok((snap, s.load_seq(), s.window_geometry()))
    }).await?;
    if let Some(geom) = geom {
        host.applied_window_seq.store(seq, Ordering::SeqCst);
        apply_window_geometry(&window, &ui_store, &geom, false);
    }
    record_recent(&app, &snap);
    Ok(snap)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_recent_games(app: AppHandle) -> SessionResult<Vec<RecentGameView>> {
    Ok(recent::views(&recent::load(&recent_file(&app)?)))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_recent_game(app: AppHandle, path: PathBuf) -> SessionResult<Vec<RecentGameView>> {
    let file = recent_file(&app)?;
    let list = recent::remove(recent::load(&file), &path);
    recent::save(&file, &list)?;
    Ok(recent::views(&list))
}

/// Maps a dropped file/folder to its game folder (see [`recent::resolve_game_dir`]).
#[tauri::command(rename_all = "snake_case")]
pub async fn resolve_game_dir(path: PathBuf) -> SessionResult<Option<PathBuf>> {
    Ok(recent::resolve_game_dir(&path))
}

/// Path of the bundled demo variant (`examples/llm-demo`), when it ships next to the app.
#[tauri::command(rename_all = "snake_case")]
pub fn get_bundled_demo_path() -> Option<String> {
    recent::find_bundled_demo().map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_ui_env(ui: State<'_, UiState>) -> SessionResult<UiEnv> {
    Ok(UiEnv {
        mica: ui.mica.load(Ordering::SeqCst),
        app_version: env!("CARGO_PKG_VERSION"),
    })
}

/// Shows/hides the native menu bar (`UseMenu`) and enables the debug menu in debug mode.
#[tauri::command(rename_all = "snake_case")]
pub async fn sync_menu(window: Window, ui: State<'_, UiState>, visible: bool, debug: bool) -> SessionResult<()> {
    let _ = if visible { window.show_menu() } else { window.hide_menu() };
    if let Ok(guard) = ui.debug_item.lock()
        && let Some(item) = guard.as_ref()
    {
        let _ = item.set_enabled(debug);
    }
    Ok(())
}

/// Rebuilds the native menu in the interface language ("ja" / "en"), keeping whether it is shown
/// and whether the debug window item is enabled.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_menu_language(app: AppHandle, window: Window, ui: State<'_, UiState>, lang: String) -> SessionResult<()> {
    let visible = window.is_menu_visible().unwrap_or(true);
    let debug_enabled = ui
        .debug_item
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(|item| item.is_enabled().ok()))
        .unwrap_or(false);
    let Ok((menu, debug_item)) = crate::build_menu(&app, &lang) else { return Ok(()) };
    let _ = debug_item.set_enabled(debug_enabled);
    if window.set_menu(menu).is_ok() {
        if !visible {
            let _ = window.hide_menu();
        }
        if let Ok(mut slot) = ui.debug_item.lock() {
            *slot = Some(debug_item);
        }
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_text_input(window: Window, host: State<'_, SessionHost>, text: String, mes_skip: Option<bool>, by_mouse: Option<bool>) -> SessionResult<StepBatch> {
    let batch = host.call_await(move |s| Ok(s.submit_text_input(text, mes_skip.unwrap_or_default(), by_mouse.unwrap_or_default()))).await?;
    sync_batch_title(&window, &batch.events);
    Ok(batch)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn submit_primitive_input(
    window: Window,
    host: State<'_, SessionHost>,
    kind: i64,
    key_or_button: i64,
    modifiers: Option<i64>,
    x: Option<i64>,
    y: Option<i64>,
    button_int: Option<i64>,
    button_str: Option<String>,
) -> SessionResult<StepBatch> {
    let batch = host
        .call_await(move |s| Ok(s.submit_primitive_input(kind, key_or_button, modifiers, x, y, button_int, button_str)))
        .await?;
    sync_batch_title(&window, &batch.events);
    Ok(batch)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_timeout(window: Window, host: State<'_, SessionHost>, request_id: u64) -> SessionResult<StepBatch> {
    let batch = host.call_await(move |s| Ok(s.submit_timeout(request_id))).await?;
    sync_batch_title(&window, &batch.events);
    Ok(batch)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn continue_run(window: Window, host: State<'_, SessionHost>) -> SessionResult<StepBatch> {
    let batch = host.call_await(move |s| Ok(s.continue_run())).await?;
    sync_batch_title(&window, &batch.events);
    Ok(batch)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn goto_title(window: Window, host: State<'_, SessionHost>) -> SessionResult<SessionSnapshot> {
    let snap = host.call_await(move |s| Ok(s.goto_title())).await?;
    if snap.loaded {
        let _ = window.set_title(&snap.title);
    }
    Ok(snap)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reboot_game(window: Window, host: State<'_, SessionHost>, ui_store: State<'_, crate::ui_state::UiStateStore>) -> SessionResult<SessionSnapshot> {
    let (snap, seq, geom) = host.call_await(move |s| {
        let snap = s.reboot_game();
        Ok((snap, s.load_seq(), s.window_geometry()))
    }).await?;
    if let Some(geom) = geom {
        host.applied_window_seq.store(seq, Ordering::SeqCst);
        apply_window_geometry(&window, &ui_store, &geom, false);
    }
    Ok(snap)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reload_erb(window: Window, host: State<'_, SessionHost>, ui_store: State<'_, crate::ui_state::UiStateStore>, mode: Option<crate::erb_reload::ReloadErbMode>) -> SessionResult<crate::erb_reload::ReloadErbResult> {
    let (result, seq, geom) = host.call_await(move |s| {
        let result = s.reload_erb_with(mode.unwrap_or_default());
        Ok((result, s.load_seq(), s.window_geometry()))
    }).await?;
    // A differential reload keeps the window as the player left it.
    if result.report.outcome == crate::erb_reload::ReloadOutcome::FullReboot
        && let Some(geom) = geom
    {
        host.applied_window_seq.store(seq, Ordering::SeqCst);
        apply_window_geometry(&window, &ui_store, &geom, false);
    }
    let _ = window.emit("erb-reloaded", &result.report);
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_config(host: State<'_, SessionHost>) -> SessionResult<ConfigState> {
    host.call_await(move |s| Ok(s.get_config())).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_macros(host: State<'_, SessionHost>) -> SessionResult<MacroState> {
    host.call_await(move |s| Ok(s.get_macros())).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_plain_log(host: State<'_, SessionHost>) -> SessionResult<String> {
    host.call_await(move |s| Ok(s.get_plain_log())).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_config(window: Window, host: State<'_, SessionHost>, ui_store: State<'_, crate::ui_state::UiStateStore>, config: Config, reboot: bool) -> SessionResult<SessionSnapshot> {
    let (prev_geom, snap, seq, new_geom) = host.call_await(move |s| {
        let prev_geom = s.window_geometry();
        let snap = s.save_config(config, reboot)?;
        Ok((prev_geom, snap, s.load_seq(), s.window_geometry()))
    }).await?;
    if let Some(geom) = new_geom {
        let _ = window.set_title(&geom.title);
        if reboot || prev_geom.as_ref().is_none_or(|p| !p.same_frame(&geom)) {
            host.applied_window_seq.store(seq, Ordering::SeqCst);
            apply_window_geometry(&window, &ui_store, &geom, true);
        }
    }
    Ok(snap)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_macro(host: State<'_, SessionHost>, group: usize, fkey: usize, text: String) -> SessionResult<MacroState> {
    host.call_await(move |s| s.set_macro(group, fkey, &text)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn output_log(host: State<'_, SessionHost>, hide_info: Option<bool>) -> SessionResult<SavedLog> {
    host.call_await(move |s| s.output_log(hide_info.unwrap_or_default())).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_diagnostic_report(app: AppHandle, host: State<'_, SessionHost>) -> SessionResult<String> {
    let summary = host.call_await(|s| Ok(s.diagnostic_summary())).await?;
    let llm_cfg = llm_config_file(&app)
        .ok()
        .and_then(|path| emuera_llm::load_config(&path).ok())
        .unwrap_or_default();
    let mut secret_strings = collect_llm_config_secrets(&llm_cfg);
    if let Some(dir) = summary.game_dir_secret.as_ref() {
        secret_strings.push(dir.to_string_lossy().into_owned());
    }
    if let Some(dir) = summary.save_dir_secret.as_ref() {
        secret_strings.push(dir.to_string_lossy().into_owned());
    }
    let secret_refs: Vec<&str> = secret_strings.iter().map(String::as_str).collect();
    let excerpt = app
        .path()
        .app_data_dir()
        .ok()
        .and_then(|dir| crate::diag_report::latest_crash_log_excerpt(&dir, 4000));
    let mut input = crate::diag_report::DiagnosticReportInput::from_summary(&summary, &secret_refs);
    input.llm_enabled = llm_cfg.enabled;
    input.llm_endpoint_host = (!llm_cfg.base_url.trim().is_empty()).then_some(llm_cfg.base_url.as_str());
    input.latest_crash_excerpt = excerpt.as_deref();
    Ok(crate::diag_report::build_diagnostic_report(&input))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_debug_state(host: State<'_, SessionHost>, watch_exprs: Vec<String>) -> SessionResult<DebugState> {
    host.call_await(move |s| Ok(s.get_debug_state(watch_exprs))).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn run_debug_command(host: State<'_, SessionHost>, command: String, output_debug_console: bool) -> SessionResult<DebugResponse> {
    host.call_await(move |s| Ok(s.run_debug_command(&command, output_debug_console))).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn load_watch_list(host: State<'_, SessionHost>) -> SessionResult<Vec<String>> {
    host.call_await(move |s| s.load_watch_list()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_watch_list(host: State<'_, SessionHost>, exprs: Vec<String>) -> SessionResult<()> {
    host.call_await(move |s| s.save_watch_list(&exprs)).await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn update_host_input(host: State<'_, SessionHost>, mouse_x: Option<i32>, mouse_y: Option<i32>, client_width: Option<i32>, client_height: Option<i32>, is_active: Option<bool>, vk: Option<i32>, key_down: Option<bool>, mes_skip: Option<bool>, text_box: Option<String>, hovered_button: Option<String>) -> SessionResult<HostState> {
    host.call_await(move |s| Ok(s.update_host_input(HostInput { mouse_x, mouse_y, client_width, client_height, is_active, vk, key_down, mes_skip, text_box, hovered_button }))).await
}

pub(crate) fn llm_config_file(app: &AppHandle) -> SessionResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map(|d| d.join(emuera_llm::LLM_CONFIG_FILE_NAME))
        .map_err(|e| e.to_string())
}

/// Connection state shown in the status bar.
#[derive(Debug, Clone, Serialize)]
pub struct LlmStatus {
    /// `disabled` / `online` / `offline` / `model_missing` / `no_model` / `remote` (an external
    /// endpoint that is not contacted without the "always allow" policy).
    pub state: &'static str,
    pub endpoint: String,
    pub model: String,
    pub models_count: Option<usize>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn llm_status(app: AppHandle, warmup: Option<bool>) -> SessionResult<LlmStatus> {
    let config = get_llm_config(app.clone()).await?;
    let mut status = LlmStatus {
        state: "disabled", endpoint: config.normalized_base_url().unwrap_or_else(|_| config.base_url.clone()),
        model: config.model.trim().to_owned(), models_count: None, elapsed_ms: 0, error: None,
    };
    if !config.enabled {
        return Ok(status);
    }
    if !config.is_loopback() && config.remote_policy != emuera_llm::RemotePolicy::AllowRemote {
        status.state = "remote";
        return Ok(status);
    }
    // A short timeout: this only asks for the model list.
    let probe = LlmConfig { timeout_secs: config.timeout_secs.min(5), ..config.clone() };
    let started = std::time::Instant::now();
    let listed = match LlmClient::new(probe) {
        Ok(client) => client.with_remote_confirmation().list_models().await,
        Err(error) => Err(error),
    };
    status.elapsed_ms = started.elapsed().as_millis() as u64;
    match listed {
        Ok(models) => {
            status.models_count = Some(models.len());
            status.state = if status.model.is_empty() {
                "no_model"
            } else if models.iter().any(|m| m.id == status.model) {
                "online"
            } else {
                "model_missing"
            };
        }
        Err(error) => {
            status.state = "offline";
            status.error = Some(redact_prompt(&error.to_string(), &[config.api_key.as_str()]));
        }
    }
    if warmup.unwrap_or_default() && matches!(status.state, "online" | "model_missing") {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            app.state::<AiHub>().warmup(&config).await;
        });
    }
    Ok(status)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_config(app: AppHandle) -> SessionResult<LlmConfig> {
    let path = llm_config_file(&app)?;
    emuera_llm::load_config(&path).map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_llm_config(app: AppHandle, host: State<'_, SessionHost>, config: LlmConfig) -> SessionResult<LlmConfig> {
    let path = llm_config_file(&app)?;
    emuera_llm::save_config(&path, &config).map_err(|e| e.to_string())?;
    let enabled = config.enabled;
    let comfy_enabled = config.comfyui.enabled;
    host.call_await(move |session| {
        session.set_llm_enabled(enabled);
        session.set_comfyui_enabled(comfy_enabled);
        Ok(())
    }).await?;
    if let Some(hub) = app.try_state::<AiHub>() {
        hub.reset_circuit();
    }
    Ok(config)
}

fn strictest_policy(a: emuera_llm::RemotePolicy, b: emuera_llm::RemotePolicy) -> emuera_llm::RemotePolicy {
    use emuera_llm::RemotePolicy::*;
    match (a, b) {
        (LocalOnly, _) | (_, LocalOnly) => LocalOnly,
        (ConfirmRemote, _) | (_, ConfirmRemote) => ConfirmRemote,
        _ => AllowRemote,
    }
}

fn connection_config(path: &std::path::Path, mut draft: LlmConfig) -> SessionResult<LlmConfig> {
    let saved = emuera_llm::load_config(path).map_err(|error| error.to_string())?;
    draft.remote_policy = strictest_policy(saved.remote_policy, draft.remote_policy);
    Ok(draft)
}

fn comfy_connection_config(path: &std::path::Path, mut draft: ComfyUiConfig) -> SessionResult<ComfyUiConfig> {
    let saved = emuera_llm::load_config(path).map_err(|error| error.to_string())?;
    draft.remote_policy = strictest_policy(saved.comfyui.remote_policy, draft.remote_policy);
    Ok(draft)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_llm_models(
    app: AppHandle, hub: State<'_, AiHub>, config: LlmConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<Vec<ModelInfo>>> {
    list_llm_models_with_config(&hub, &llm_config_file(&app)?, config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn list_llm_models_with_config(
    hub: &AiHub, saved_path: &std::path::Path, config: LlmConfig, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<Vec<ModelInfo>>> {
    let config = connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize(&config, ("list_llm_models", "", 0), approval, "モデル一覧を取得します。", "") {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = LlmClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    match client.list_models().await {
        Ok(models) => Ok(AiCallOutcome::success(0, models)),
        Err(error) => Ok(AiCallOutcome::empty(0)
            .fail(crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_llm_connection(
    app: AppHandle, hub: State<'_, AiHub>, config: LlmConfig, prompt: Option<String>,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ConnectionTestResult>> {
    test_llm_connection_with_config(&hub, &llm_config_file(&app)?, config, prompt,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn test_llm_connection_with_config(
    hub: &AiHub, saved_path: &std::path::Path, config: LlmConfig, prompt: Option<String>,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ConnectionTestResult>> {
    let mut config = connection_config(saved_path, config)?;
    let redact = |text: &str| emuera_llm::trim_to_token_budget(&redact_prompt(text, &[config.api_key.as_str()]), 512);
    let system = redact(&config.system_prompt);
    let prompt = prompt.as_deref().map(str::trim).filter(|prompt| !prompt.is_empty()).map(redact);
    let preview = format!("モデル一覧を取得し、接続をテストします。\nSystem: {system}\nPrompt: {}",
        prompt.as_deref().unwrap_or("（既定のテストメッセージ）"));
    config.system_prompt = system;
    if let Err(outcome) = hub.authorize(&config, ("test_llm_connection", "", 0), approval, &preview, "") {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = LlmClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    Ok(AiCallOutcome::success(0, client.test_connection(prompt.as_deref()).await))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn resolve_async_llm(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
    request_id: u64, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<StepBatch>> {
    let config = get_llm_config(app.clone()).await;
    resolve_async_llm_with_config(&host, &hub, config, request_id, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }, move |event| {
        let _ = app.emit("llm-async-chunk", event);
    }).await
}

pub async fn resolve_async_llm_with_config(
    host: &SessionHost, hub: &AiHub, config: SessionResult<LlmConfig>, request_id: u64,
    approval: RemoteApproval<'_>, emit: impl Fn(AsyncLlmChunkEvent) + Send + Sync + 'static,
) -> SessionResult<AiCallOutcome<StepBatch>> {
    let (epoch, request, game_dir, title) = host.call_await(move |session| {
        let (epoch, req) = session.snapshot_async_llm().filter(|(_, req)| req.request_id == request_id)
            .ok_or_else(|| "Async LLM request is no longer pending".to_owned())?;
        let (_, game_dir, title) = session.variant_context();
        Ok((epoch, req, game_dir, title))
    }).await?;
    let variant = variant_folder_name(game_dir.as_deref(), &title);
    let registry_id = script_request_id(request_id);
    let Some((cancel, _registration)) = hub.register(&registry_id) else {
        return Ok(AiCallOutcome::empty(epoch));
    };
    if !host.call_await(move |session| Ok(session.has_async_llm(epoch, request_id))).await? {
        return Ok(AiCallOutcome::empty(epoch));
    }
    let result = match config {
        Ok(config) => {
            let emit = std::sync::Arc::new(emit);
            hub.run_script_llm(&config, request, epoch, &variant, approval, &cancel, |delta_content| {
                let chunk = delta_content.clone();
                let emit = std::sync::Arc::clone(&emit);
                host.call_async(
                    move |session| Ok(session.push_async_llm_chunk(epoch, request_id, &chunk)),
                    move |result| {
                        if result == Ok(true) {
                            emit(AsyncLlmChunkEvent { request_id, delta_content, epoch });
                        }
                    },
                );
            }).await
        }
        Err(error) => ScriptLlmOutcome::Completed(emuera_runtime::AsyncLlmResponse::offline(request_id, error)),
    };
    let mut outcome = AiCallOutcome::empty(epoch);
    match result {
        ScriptLlmOutcome::Confirmation(prompt) => outcome.needs_confirmation = Some(prompt),
        ScriptLlmOutcome::Completed(response) => {
            outcome.blocked_remote = response.status == emuera_runtime::AsyncLlmStatus::RemoteBlocked;
            outcome.cancelled = response.status == emuera_runtime::AsyncLlmStatus::Cancelled;
            // The session queue applies the final response after all previously queued chunks.
            let (send, receive) = tokio::sync::oneshot::channel();
            host.call_async(move |session| Ok(session.apply_async_llm(epoch, response)), move |result| {
                let _ = send.send(result);
            });
            outcome.data = receive.await.map_err(|_| "Session worker stopped".to_owned())??;
            outcome.ok = outcome.data.is_some() && !outcome.blocked_remote && !outcome.cancelled;
        }
    }
    Ok(outcome)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_async_llm(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: u64, reason: Option<String>,
) -> SessionResult<StepBatch> {
    cancel_async_llm_with_host(&host, &hub, request_id, reason)
}

pub fn cancel_async_llm_with_host(
    host: &SessionHost, hub: &AiHub, request_id: u64, reason: Option<String>,
) -> SessionResult<StepBatch> {
    let batch = host.call(move |session| {
        use emuera_runtime::{AsyncLlmResponse, AsyncLlmStatus};
        let reason = reason.as_deref().unwrap_or("cancelled");
        let status = if reason.eq_ignore_ascii_case("declined") || reason.eq_ignore_ascii_case("blocked") {
            AsyncLlmStatus::RemoteBlocked
        } else {
            AsyncLlmStatus::Cancelled
        };
        let response = AsyncLlmResponse::err(request_id, status, reason.chars().take(512).collect::<String>());
        session.apply_async_llm(session.session_epoch(), response)
            .ok_or_else(|| "Async LLM request is no longer pending".into())
    });
    hub.cancel(&script_request_id(request_id));
    batch
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_llm_request(hub: State<'_, AiHub>, request_id: String) -> SessionResult<bool> {
    Ok(hub.cancel(&request_id))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_traces(hub: State<'_, AiHub>) -> SessionResult<Vec<LlmTraceEntry>> {
    Ok(hub.traces())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_circuit_status(hub: State<'_, AiHub>) -> SessionResult<LlmCircuitStatus> {
    Ok(hub.circuit_status())
}

/// Closes the consecutive-failure circuit breaker so background live subtitles resume.
#[tauri::command(rename_all = "snake_case")]
pub async fn reset_llm_circuit(hub: State<'_, AiHub>) -> SessionResult<LlmCircuitStatus> {
    Ok(hub.reset_circuit())
}

/// Takes the `.llm_mem.json` load/save/parse warnings raised by the game since the last call.
#[tauri::command(rename_all = "snake_case")]
pub async fn take_llm_warnings(host: State<'_, SessionHost>, hub: State<'_, AiHub>) -> SessionResult<Vec<crate::ui_error::UiMessage>> {
    take_llm_warnings_with_host(&host, &hub)
}

pub fn take_llm_warnings_with_host(host: &SessionHost, hub: &AiHub) -> SessionResult<Vec<crate::ui_error::UiMessage>> {
    let warnings = host.call(|session| Ok(session.process_mut().map(|process| process.take_llm_warnings()).unwrap_or_default()))?;
    let messages: Vec<_> = warnings.iter().map(crate::ui_error::runtime_warning_message).collect();
    hub.record_runtime_warnings(&messages);
    Ok(messages)
}

/// Grouped summary of LLM warnings: memory sidecar problems, trace warnings and trace errors.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_warning_summary(host: State<'_, SessionHost>, hub: State<'_, AiHub>) -> SessionResult<WarningSummary> {
    take_llm_warnings_with_host(&host, &hub)?;
    Ok(hub.warning_summary())
}

/// Groups identical / repeated diagnostics supplied by the frontend.
#[tauri::command(rename_all = "snake_case")]
pub async fn summarize_warnings(items: Vec<crate::ui_error::WarningInput>) -> SessionResult<WarningSummary> {
    Ok(WarningSummary { total: items.len(), groups: crate::ui_error::group_warnings(&items) })
}

#[tauri::command(rename_all = "snake_case")]
pub fn analyze_diagnostic(
    host: State<'_, SessionHost>, level: String, message: String, position: Option<ScriptPosition>,
) -> SessionResult<DiagnosticAnalysis> {
    host.call(move |session| Ok(session.analyze_diagnostic(&level, &message, position.as_ref())))
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn explain_diagnostic(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    level: String, message: String, position: Option<ScriptPosition>, allow_remote: Option<bool>, confirm_token: Option<String>,
    ui_lang: Option<String>, related: Option<Vec<crate::diag_patch::RelatedDiagnostic>>,
) -> SessionResult<AiCallOutcome<DiagnosticExplanation>> {
    let (snapshot, context) = host.call_await(move |session| {
        Ok(diagnostic_context(session, &level, &message, position.as_ref(), related.as_deref().unwrap_or_default()))
    }).await?;
    let config = get_llm_config(app).await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    sync_player_names(&host, &hub).await;
    let outcome = hub.explain_diagnostic(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config: &config, id: &request_id, feature: "explain_diagnostic", epoch: snapshot.epoch,
        allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, ui_lang.as_deref()).await;
    let mut outcome = reconcile_ai_outcome(&host, outcome).await?;
    if let Some(data) = outcome.data.as_mut().filter(|data| !data.edits.is_empty()) {
        let edits = data.edits.clone();
        let (verified, diff) = host.call_await(move |session| {
            Ok(crate::diag_patch::verify_with_diff(&edits, |file| session.read_game_source_file(file)))
        }).await?;
        data.verified_edits = verified;
        data.unified_diff = diff;
    }
    Ok(outcome)
}

/// The `explain_diagnostic` context: the diagnostic, the offline analysis (function excerpt,
/// identifiers, …), the ±8 source lines when the analysis has no function excerpt, and up to
/// [`crate::diag_patch::MAX_RELATED`] related diagnostics with their source lines.
fn diagnostic_context(
    session: &AppSession, level: &str, message: &str, position: Option<&ScriptPosition>,
    related: &[crate::diag_patch::RelatedDiagnostic],
) -> (DiagnosticContextSnapshot, String) {
    use crate::diag_patch::{DiagnosticPrompt, RelatedSource, compose_diagnostic_context, select_related};
    let snapshot = session.snapshot_diagnostic_context(position, 8);
    let analysis = session.analyze_diagnostic(level, message, position);
    let (kept, related_omitted) = select_related(message, position, related);
    let related: Vec<RelatedSource> = kept.into_iter().map(|item| {
        let line = session.snapshot_diagnostic_context(item.position.as_ref(), 0);
        RelatedSource {
            message: item.message.clone(),
            file: line.resolved_file.or_else(|| item.position.as_ref().map(|pos| pos.filename.to_string())),
            line: item.position.as_ref().and_then(|pos| usize::try_from(pos.line_no).ok()).filter(|line| *line > 0),
            source_line: line.source_excerpt,
        }
    }).collect();
    let context = compose_diagnostic_context(&DiagnosticPrompt {
        title: &snapshot.title, level, message, file: snapshot.resolved_file.as_deref().or(analysis.resolved_file.as_deref()), excerpt: &snapshot.source_excerpt,
        analysis: &analysis.format_for_llm(), has_function_excerpt: analysis.function.is_some(),
        related: &related, related_omitted,
    });
    (snapshot, context)
}

/// Outcome of a background request skipped because the circuit breaker is open.
pub fn circuit_paused_outcome<T>(epoch: u64, status: &LlmCircuitStatus) -> AiCallOutcome<T> {
    let message = crate::ui_error::UiMessage::new(
        "llm.circuit.paused",
        vec![status.consecutive_failures.to_string()],
        format!("LLM への接続に {} 回続けて失敗したため、リアルタイム字幕を一時停止しました", status.consecutive_failures),
    );
    let mut outcome = AiCallOutcome::empty(epoch).fail(message.fallback_ja.clone());
    outcome.circuit_paused = true;
    outcome.error_detail = Some(status.last_error.clone().map_or_else(
        || crate::ui_error::UiErrorDetail {
            kind: emuera_llm::LlmErrorKind::ConnectionRefused, message: message.clone(),
            recovery: Some(crate::ui_error::RecoveryAction::Retry), retryable: true,
        },
        |mut detail| { detail.message = message.clone(); detail },
    ));
    outcome
}

/// Hands the MASTER's names to the hub so `mask_sensitive` can mask them in prompts.
async fn sync_player_names(host: &SessionHost, hub: &AiHub) {
    if let Ok(names) = host.call_await(|session| Ok(session.player_names())).await {
        hub.set_player_names(names);
    }
}

async fn reconcile_ai_outcome<T>(host: &SessionHost, outcome: AiCallOutcome<T>) -> SessionResult<AiCallOutcome<T>> {
    if outcome.ok && host.call_await(|session| Ok(session.session_epoch())).await? != outcome.epoch {
        return Ok(outcome.fail("Game session changed"));
    }
    Ok(outcome)
}

fn emit_stream(app: &AppHandle, event: LlmStreamEvent) {
    let _ = app.emit("llm-stream", event);
}

#[tauri::command(rename_all = "snake_case")]
pub async fn explain_term(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    selected_text: String, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<TextAiResult>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(12, 2000))).await?;
    let config = get_llm_config(app.clone()).await?;
    let context = format!("Game: {}\nRecent text:\n{}\nSelected term:\n{selected_text}", snapshot.title, snapshot.plain_tail);
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    sync_player_names(&host, &hub).await;
    let outcome = hub.stream_text(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config: &config, id: &request_id, feature: "explain_term", epoch: snapshot.epoch,
        allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, "Explain the selected term in Japanese using the available context. Mark uncertainty and avoid spoilers.", |event| emit_stream(&app, event)).await;
    reconcile_ai_outcome(&host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn translate_text(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    text_override: Option<String>, since_line: Option<usize>, target_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<TranslationResult>> {
    let snapshot = host.call_await(move |session| Ok(session.snapshot_turn_delta(since_line.unwrap_or_default()))).await?;
    let config = get_llm_config(app.clone()).await?;
    let lang = target_lang.filter(|lang| !lang.trim().is_empty()).unwrap_or_else(|| config.translate_lang.clone());
    let target = crate::ai::language_name(&lang).to_owned();
    // Live subtitles (no explicit text): send only lines that were not translated before.
    let subtitle = text_override.is_none();
    let mut source_text = text_override.unwrap_or(snapshot.new_lines_text);
    let mut fresh_lines: Vec<String> = Vec::new();
    if subtitle {
        let mut memory = hub.subtitles.lock().unwrap_or_else(|e| e.into_inner());
        fresh_lines = memory.fresh_lines(&lang, &source_text).into_iter().map(str::to_owned).collect();
        let unchanged = fresh_lines.is_empty() && !source_text.trim().is_empty();
        source_text = fresh_lines.join("\n");
        if unchanged {
            let mut outcome = AiCallOutcome::empty(snapshot.epoch);
            outcome.ok = true;
            outcome.data = Some(TranslationResult { source_text, translated_text: String::new(),
                total_lines: snapshot.total_lines, model: String::new(), elapsed_ms: 0, unchanged: true });
            return Ok(outcome);
        }
    }
    if source_text.trim().is_empty() {
        let mut outcome = AiCallOutcome::empty(snapshot.epoch);
        outcome.ok = true;
        outcome.data = Some(TranslationResult { source_text, translated_text: String::new(),
            total_lines: snapshot.total_lines, model: String::new(), elapsed_ms: 0, unchanged: false });
        return Ok(outcome);
    }
    // Background live subtitles stop after repeated transient failures until the user resumes.
    if subtitle && hub.circuit_paused() {
        return Ok(circuit_paused_outcome(snapshot.epoch, &hub.circuit_status()));
    }
    let context = format!("Target language: {target}\nCharacter names: {}\nSource:\n{source_text}", snapshot.glossary_names.join(", "));
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    sync_player_names(&host, &hub).await;
    let outcome = hub.stream_text(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config: &config, id: &request_id, feature: "translate", epoch: snapshot.epoch,
        allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, "Translate only the source text into the specified target language. Preserve names and line breaks.", |event| emit_stream(&app, event)).await;
    if subtitle && outcome.ok {
        let lines: Vec<&str> = fresh_lines.iter().map(String::as_str).collect();
        hub.subtitles.lock().unwrap_or_else(|e| e.into_inner()).remember(&lang, &lines);
    }
    reconcile_ai_outcome(&host, outcome.map(|result| TranslationResult { source_text, translated_text: result.text,
        total_lines: snapshot.total_lines, model: result.model, elapsed_ms: result.elapsed_ms, unchanged: false })).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_story_bookmarks(app: AppHandle, host: State<'_, SessionHost>) -> SessionResult<StoryBookmarks> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = snapshot.game_dir else { return Ok(StoryBookmarks::default()) };
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    sidecar::load_bookmarks(&app_data, &dir, &snapshot.title).map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn update_story_bookmark(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    slot_key: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<StoryBookmarks>> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let config = get_llm_config(app.clone()).await?;
    update_bookmark(&host, &hub, BookmarkRequest {
        app_data: &app_data, config: &config, request_id: &request_id,
        slot_key, allow_remote: allow_remote.unwrap_or_default(), confirm_token,
    }, |event| emit_stream(&app, event)).await
}

pub struct BookmarkRequest<'a> {
    pub app_data: &'a std::path::Path,
    pub config: &'a LlmConfig,
    pub request_id: &'a str,
    pub slot_key: Option<String>,
    pub allow_remote: bool,
    pub confirm_token: Option<String>,
}

pub async fn update_bookmark(
    host: &SessionHost, hub: &AiHub, request: BookmarkRequest<'_>,
    emit: impl Fn(LlmStreamEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<StoryBookmarks>> {
    let BookmarkRequest { app_data, config, request_id, slot_key, allow_remote, confirm_token } = request;
    let identity = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = identity.game_dir else { return Ok(AiCallOutcome::empty(identity.epoch).fail("No game loaded")) };
    let baseline = sidecar::load_bookmarks(app_data, &dir, &identity.title).map_err(|e| e.to_string())?;
    let since = baseline.last_summarized_lines;
    let snapshot = host.call_await(move |session| {
        let delta = session.snapshot_turn_delta(since);
        Ok(if delta.total_lines < since { session.snapshot_turn_delta(0) } else { delta })
    }).await?;
    if !snapshot.loaded || snapshot.epoch != identity.epoch {
        return Ok(AiCallOutcome::empty(identity.epoch).fail("Game session changed"));
    }
    let context = format!("Game: {}\nPrevious summary:\n{}\nNew events:\n{}",
        snapshot.title, baseline.rolling_summary, snapshot.new_lines_text);
    let path = dir.to_string_lossy();
    sync_player_names(host, hub).await;
    let mut outcome = hub.stream_text(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config, id: request_id, feature: "update_story_bookmark", epoch: snapshot.epoch,
        allow_remote, confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, "Update the story recap in Japanese from the previous summary and new events. Return only the concise recap.", emit).await;
    let result = outcome.data.take();
    let mut outcome = outcome.map(|_| StoryBookmarks::default());
    let Some(result) = result else { return Ok(outcome) };
    if result.text.trim().is_empty() {
        return Ok(outcome.fail("The generated story summary is empty"));
    }

    if host.call_await(|session| Ok(session.session_epoch())).await? != snapshot.epoch {
        return Ok(outcome.fail("Game session changed"));
    }
    let _guard = hub.bookmarks.lock().unwrap_or_else(|e| e.into_inner());
    if sidecar::load_bookmarks(app_data, &dir, &snapshot.title).map_err(|e| e.to_string())? != baseline {
        return Ok(outcome.fail("Story bookmarks changed during inference"));
    }
    let mut bookmarks = baseline;
    bookmarks.game_title = snapshot.title;
    bookmarks.rolling_summary = result.text;
    bookmarks.last_summarized_lines = snapshot.total_lines;
    bookmarks.updated_at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if let Some(slot_key) = slot_key {
        bookmarks.slots.insert(slot_key.clone(), SlotBookmark {
            slot_key, summary: bookmarks.rolling_summary.clone(), updated_at: bookmarks.updated_at,
        });
    }
    sidecar::save_bookmarks(app_data, &dir, &bookmarks).map_err(|e| e.to_string())?;
    outcome.data = Some(bookmarks);
    Ok(outcome)
}

fn object_schema(properties: &[(&str, serde_json::Value)]) -> serde_json::Value {
    let fields: serde_json::Map<_, _> = properties.iter()
        .map(|(name, schema)| ((*name).to_owned(), schema.clone())).collect();
    json!({"type": "object", "required": fields.keys().collect::<Vec<_>>(),
        "properties": fields, "additionalProperties": false})
}

macro_rules! phase_two_request {
    ($config:expr, $id:expr, $feature:literal, $snapshot:expr, $approval:expr, $context:expr, $path:expr, $priority:ident, $preemptible:expr) => {
        AiRequest { config: &$config, id: &$id, feature: $feature, epoch: $snapshot.epoch,
            allow_remote: $approval.allow_remote, confirm_token: $approval.confirm_token, context: &$context, redact: &[$path.as_ref()],
            priority: emuera_llm::LlmPriority::$priority, preemptible: $preemptible }
    };
}

/// Error for a structured LLM reply whose JSON shape slipped past schema validation.
pub const AI_MALFORMED_RESPONSE: &str = "AI response had an unexpected shape";

/// Keeps at most 8 watch entries under `key` and returns their expressions, or `None` when the
/// reply is not the expected array of strings (or `{"expr": string}` objects when `suggested`).
pub fn ai_watch_exprs(data: &mut serde_json::Value, key: &str, suggested: bool) -> Option<Vec<String>> {
    let watches = data.get_mut(key)?.as_array_mut()?;
    watches.truncate(8);
    watches.iter().map(|item| {
        let expr = if suggested { item.get("expr")? } else { item };
        expr.as_str().map(str::to_owned)
    }).collect()
}

/// Drops `matches` whose value is not a visible button (or repeats one) and records the count in
/// `dropped_hallucinations`. `false` when `matches` is not an array.
pub fn retain_visible_choice_matches(data: &mut serde_json::Value, visible: &std::collections::HashSet<&str>) -> bool {
    let Some(matches) = data.get_mut("matches").and_then(serde_json::Value::as_array_mut) else { return false };
    let count = matches.len();
    let mut seen = std::collections::HashSet::new();
    matches.retain(|item| item.get("value").and_then(serde_json::Value::as_str).is_some_and(|value|
        visible.contains(value) && seen.insert(value.to_owned())));
    let dropped = count - matches.len();
    data["dropped_hallucinations"] = json!(dropped);
    true
}

/// Strips control characters and surrounding blanks from `sequence`, noting it in `cautions`.
/// `false` when `sequence` is not a string or `cautions` is not an array.
pub fn sanitize_key_macro_draft(data: &mut serde_json::Value) -> bool {
    let Some(original) = data.get("sequence").and_then(serde_json::Value::as_str) else { return false };
    let replaced: String = original.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = replaced.trim().to_owned();
    if clean != original {
        let Some(cautions) = data.get_mut("cautions").and_then(serde_json::Value::as_array_mut) else { return false };
        cautions.push(json!("制御文字または前後の空白を除去しました。"));
    }
    data["sequence"] = json!(clean);
    true
}

async fn validate_ai_watches(
    host: &SessionHost, outcome: AiCallOutcome<serde_json::Value>, suggested: bool,
    config: &LlmConfig, game_dir: &str,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let mut outcome = reconcile_ai_outcome(host, outcome).await?;
    let Some(data) = &mut outcome.data else { return Ok(outcome) };
    let key = if suggested { "suggestions" } else { "suggested_watches" };
    let Some(exprs) = ai_watch_exprs(data, key, suggested) else {
        return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
    };
    let epoch = outcome.epoch;
    let validation = host.call_await(move |session| Ok(
        (session.session_epoch() == epoch).then(|| session.dry_run_debug_expressions(&exprs))
    )).await?;
    let Some(validation) = validation else { return Ok(outcome.fail("Game session changed")) };
    let Some(watches) = outcome.data.as_mut().and_then(|data| data.get_mut(key)).and_then(serde_json::Value::as_array_mut) else {
        return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
    };
    let resolved = config.resolve_profile(Some("structured_json"));
    let secrets = [game_dir, config.api_key.as_str(), resolved.api_key.as_str()];
    for (item, result) in watches.iter_mut().zip(validation) {
        if !suggested {
            *item = json!({"expr": result.expr});
        }
        item["valid"] = json!(result.ok);
        item["preview_value"] = json!(result.ok.then_some(&result.value_or_error));
        item["validation_error"] = json!((!result.ok).then(|| redact_prompt(&result.value_or_error, &secrets)));
    }
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn suggest_debug_watches(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    goal: String, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    suggest_debug_watches_with_config(&host, &hub, get_llm_config(app), request_id, goal, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn suggest_debug_watches_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let (snapshot, game_dir, goal) = host.call_await(move |session| Ok((
        session.snapshot_debug_metadata(&goal, 48), session.snapshot_diagnostic_context(None, 0).game_dir, goal,
    ))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No game loaded")).await;
    }
    let config = config.await?;
    let path = game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({"goal": goal, "debug": snapshot}).to_string();
    let string = json!({"type": "string"});
    let watch = object_schema(&[("expr", string.clone()), ("label", string.clone()), ("reason", string.clone())]);
    let schema = object_schema(&[("summary", string), ("suggestions", json!({"type": "array", "items": watch, "maxItems": 8}))]);
    sync_player_names(host, hub).await;
    let outcome = hub.structured(&phase_two_request!(config, request_id, "suggest_debug_watches", snapshot,
        approval, context, path, High, false),
        "Suggest up to 8 read-only ERB watch expressions. Use Japanese for the summary, labels and reasons.", schema, || None).await;
    validate_ai_watches(host, outcome, true, &config, &path).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn analyze_debug_trace(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    question: Option<String>, watch_exprs: Option<Vec<String>>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    analyze_debug_trace_with_config(&host, &hub, get_llm_config(app), request_id, question, watch_exprs, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn analyze_debug_trace_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    question: Option<String>, watch_exprs: Option<Vec<String>>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let watch_exprs = watch_exprs.map(|mut expressions| {
        expressions.truncate(8);
        expressions
    });
    let (snapshot, player, watches, question) = host.call_await(move |session| Ok((
        session.snapshot_debug_metadata(question.as_deref().unwrap_or_default(), 48),
        session.snapshot_player_context(16, 2000),
        session.dry_run_debug_expressions(watch_exprs.as_deref().unwrap_or_default()), question,
    ))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No game loaded")).await;
    }
    let config = config.await?;
    let path = player.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({"question": question, "watches": watches, "plain_tail": player.plain_tail, "debug": snapshot}).to_string();
    let string = json!({"type": "string"});
    let strings = json!({"type": "array", "items": string});
    let hypothesis = object_schema(&[("cause", string.clone()), ("evidence", string.clone()),
        ("confidence", json!({"type": "string", "enum": ["high", "medium", "low"]}))]);
    let schema = object_schema(&[("summary", string), ("hypotheses", json!({"type": "array", "items": hypothesis})),
        ("suggested_watches", json!({"type": "array", "items": {"type": "string"}, "maxItems": 8})), ("cautions", strings)]);
    sync_player_names(host, hub).await;
    let outcome = hub.structured(&phase_two_request!(config, request_id, "analyze_debug_trace", snapshot,
        approval, context, path, High, false),
        "Analyze the ERB trace in Japanese. Tie hypotheses to evidence and propose read-only watch expressions.", schema, || None).await;
    validate_ai_watches(host, outcome, false, &config, &path).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn filter_choices(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    goal: String, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    filter_choices_with_config(&host, &hub, get_llm_config(app), request_id, goal, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn filter_choices_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let (snapshot, sensitive_input) = host.call_await(|session| Ok((
        session.snapshot_player_context(20, 2400), session.choice_filter_input_sensitive(),
    ))).await?;
    if !snapshot.loaded || snapshot.pending_input.is_none() {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No pending game input")).await;
    }
    if sensitive_input {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch)
            .fail("時間制限入力またはマウス/キー入力中は選択肢フィルタを使用できません")).await;
    }
    if snapshot.buttons.is_empty() {
        return reconcile_ai_outcome(host, AiCallOutcome::success(snapshot.epoch,
            json!({"summary": "", "matches": [], "dropped_hallucinations": 0, "model": "", "elapsed_ms": 0}))).await;
    }
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let buttons: Vec<_> = snapshot.buttons.iter().enumerate().map(|(index, button)| json!({
        "index": index, "text": button.label, "value": button.value, "is_integer": button.is_integer,
    })).collect();
    let context = json!({"goal": goal, "buttons": buttons, "plain_tail": snapshot.plain_tail}).to_string();
    let string = json!({"type": "string"});
    let item = object_schema(&[("value", string.clone()), ("label", string.clone()),
        ("reason", string.clone()), ("score", json!({"type": "number"}))]);
    let schema = object_schema(&[("summary", string), ("matches", json!({"type": "array", "items": item}))]);
    sync_player_names(host, hub).await;
    let mut outcome = hub.structured(&phase_two_request!(config, request_id, "filter_choices", snapshot,
        approval, context, path, High, false),
        "Rank visible choices for the goal. Copy each selected value exactly.", schema, || {
            let mut ranked: Vec<_> = snapshot.buttons.iter().map(|button|
                (button, emuera_llm::keyword_ngram_score(&goal, &format!("{} {}", button.label, button.value)))).collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut seen = std::collections::HashSet::new();
            let matches: Vec<_> = ranked.into_iter().filter(|(button, score)| *score > 0.0 && seen.insert(&button.value))
                .map(|(button, score)| json!({"value": button.value, "label": button.label,
                    "reason": "Keyword match", "score": score})).collect();
            Some(json!({"summary": "Keyword matching", "matches": matches}))
        }).await;
    if let Some(data) = &mut outcome.data {
        let visible: std::collections::HashSet<_> = snapshot.buttons.iter().map(|button| button.value.as_str()).collect();
        if !retain_visible_choice_matches(data, &visible) {
            return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
        }
    }
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn draft_key_macro(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    goal: String, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    draft_key_macro_with_config(&host, &hub, get_llm_config(app), request_id, goal, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn draft_key_macro_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(20, 2000))).await?;
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({"goal": goal, "title": snapshot.title, "plain_tail": snapshot.plain_tail}).to_string();
    let string = json!({"type": "string"});
    let schema = object_schema(&[("summary", string.clone()), ("sequence", string.clone()),
        ("explanation", string.clone()), ("cautions", json!({"type": "array", "items": string}))]);
    sync_player_names(host, hub).await;
    let mut outcome = hub.structured(&phase_two_request!(config, request_id, "draft_key_macro", snapshot,
        approval, context, path, High, false),
        "Draft a single-line Emuera key macro and explain it in Japanese.", schema, || None).await;
    if let Some(data) = &mut outcome.data
        && !sanitize_key_macro_draft(data)
    {
        return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
    }
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn semantic_search_log(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    query: String, max_results: Option<usize>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    semantic_search_log_with_config(&host, &hub, get_llm_config(app), request_id, query, max_results, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn semantic_search_log_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    query: String, max_results: Option<usize>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_search_chunks(120))).await?;
    if query.trim().is_empty() || snapshot.chunks.is_empty() {
        return reconcile_ai_outcome(host, AiCallOutcome::success(snapshot.epoch, json!({
            "query": query, "mode": "keyword_ngram", "hits": [], "model": "", "elapsed_ms": 0,
        }))).await;
    }
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = "";
    sync_player_names(host, hub).await;
    let outcome = hub.search(&phase_two_request!(config, request_id, "semantic_search_log", snapshot,
        approval, context, path, Low, true), &query, &snapshot.chunks, max_results.unwrap_or(10).clamp(1, 50)).await;
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_comfyui_checkpoints(
    app: AppHandle, hub: State<'_, AiHub>, config: ComfyUiConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<Vec<String>>> {
    list_comfyui_checkpoints_with_config(
        &hub,
        &llm_config_file(&app)?,
        config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn list_comfyui_checkpoints_with_config(
    hub: &AiHub,
    saved_path: &std::path::Path,
    config: ComfyUiConfig,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<Vec<String>>> {
    let config = comfy_connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize_comfyui(
        &config,
        ("list_comfyui_checkpoints", "", 0),
        approval,
        "ComfyUI のチェックポイント一覧を取得します。",
        "",
    ) {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = ComfyUiClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    match client.list_checkpoints().await {
        Ok(checkpoints) => Ok(AiCallOutcome::success(0, checkpoints)),
        Err(error) => Ok(AiCallOutcome::empty(0)
            .fail(crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_comfyui_models(
    app: AppHandle, hub: State<'_, AiHub>, config: ComfyUiConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ComfyModelCatalog>> {
    list_comfyui_models_with_config(
        &hub,
        &llm_config_file(&app)?,
        config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn list_comfyui_models_with_config(
    hub: &AiHub,
    saved_path: &std::path::Path,
    config: ComfyUiConfig,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ComfyModelCatalog>> {
    let config = comfy_connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize_comfyui(
        &config,
        ("list_comfyui_models", "", 0),
        approval,
        "ComfyUI のモデル・CLIP・VAE・サンプラー一覧を取得します。",
        "",
    ) {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = ComfyUiClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    match client.list_models().await {
        Ok(catalog) => Ok(AiCallOutcome::success(0, catalog)),
        Err(error) => Ok(AiCallOutcome::empty(0)
            .fail(crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn suggest_comfyui_preset(
    loader_mode: ComfyLoaderMode,
    model_name: String,
    catalog: ComfyModelCatalog,
) -> ComfyPresetSuggestion {
    suggest_comfy_preset(loader_mode, &model_name, &catalog)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_comfyui_connection(
    app: AppHandle, hub: State<'_, AiHub>, config: ComfyUiConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ComfyConnectionTestResult>> {
    test_comfyui_connection_with_config(
        &hub,
        &llm_config_file(&app)?,
        config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn test_comfyui_connection_with_config(
    hub: &AiHub,
    saved_path: &std::path::Path,
    config: ComfyUiConfig,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ComfyConnectionTestResult>> {
    let config = comfy_connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize_comfyui(
        &config,
        ("test_comfyui_connection", "", 0),
        approval,
        "ComfyUI サーバーの稼働状態とチェックポイント一覧を取得します。",
        "",
    ) {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = ComfyUiClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    Ok(AiCallOutcome::success(0, client.test_connection().await))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn generate_scene_prompt(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    instruction: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ScenePromptResult>> {
    generate_scene_prompt_with_config(
        &host,
        &hub,
        get_llm_config(app),
        request_id,
        instruction,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn generate_scene_prompt_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    instruction: Option<String>,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ScenePromptResult>> {
    generate_scene_prompt_inner(host, hub, config, request_id, instruction, approval, None).await
}

/// `bundled` is only ever `Some` inside [`generate_comfyui_image_with_config`], after the user
/// confirmed the combined auto-prompt + ComfyUI run.
async fn generate_scene_prompt_inner(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    instruction: Option<String>,
    approval: RemoteApproval<'_>,
    bundled: Option<BundledAutoApproval>,
) -> SessionResult<AiCallOutcome<ScenePromptResult>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(28, 3000))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("ゲームが読み込まれていません。")).await;
    }
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let style = resolve_prompt_style(&config.comfyui);
    let variant = variant_folder_name(snapshot.game_dir.as_deref(), &snapshot.title);
    let book = hub.appearance_book(&variant);
    let danbooru = hub.danbooru_dict();
    // Only characters known to be in the scene; `other` is filler that would invite wrong people.
    let scene: Vec<_> = snapshot.characters.iter().filter(|c| c.role != "other").collect();
    // Saved tags first, then the Danbooru dictionary, then the game's own CSTR tags.
    let appearance_of = |c: &CharaBriefSnapshot| {
        book.get(&c.name)
            .map(str::to_owned)
            .or_else(|| danbooru.appearance_for(&variant, &c.name).map(|a| a.prompt_tags()))
            .unwrap_or_else(|| clean_appearance_tags(&c.image_tags))
    };
    let chars: Vec<_> = scene
        .iter()
        .map(|c| json!({
            "name": c.name,
            "callname": c.callname,
            "role": c.role,
            "appearance": appearance_of(c),
            "traits": c.talents.iter().take(30).collect::<Vec<_>>(),
        }))
        .collect();
    let main_appearance = scene.iter().find(|c| c.role == "target").map(|c| appearance_of(c)).unwrap_or_default();
    let context = json!({
        "title": snapshot.title,
        "hint": instruction.as_deref().unwrap_or("").trim(),
        "prompt_style": style.as_str(),
        "characters": chars,
        "outfit_hint": snapshot.outfit_hint,
        "plain_tail": if snapshot.scene_tail.is_empty() { &snapshot.plain_tail } else { &snapshot.scene_tail },
    })
    .to_string();
    let string = json!({"type": "string"});
    let schema = object_schema(&[
        ("prompt", string.clone()),
        ("negative", string.clone()),
        ("summary_ja", string),
    ]);
    sync_player_names(host, hub).await;
    let outcome = hub
        .structured_with_bundled_approval(
            &phase_two_request!(
                config,
                request_id,
                "generate_scene_prompt",
                snapshot,
                approval,
                context,
                path,
                High,
                false
            ),
            &scene_prompt_instruction(style),
            schema,
            || None,
            bundled,
        )
        .await;

    let comfy_cfg = config.comfyui.clone();
    let mapped = outcome.map(|data| {
        let raw_prompt = ensure_appearance(data["prompt"].as_str().unwrap_or_default(), style, &main_appearance);
        let llm_negative = data["negative"].as_str().unwrap_or_default().trim().to_owned();
        let summary_ja = data["summary_ja"].as_str().unwrap_or_default().trim().to_owned();
        let model = data["model"].as_str().unwrap_or_default().to_owned();
        let elapsed_ms = data["elapsed_ms"].as_u64().unwrap_or_default();

        let (prompt, base_neg) = compose_prompts(
            &comfy_cfg,
            &ComfyGenerateRequest { prompt: raw_prompt, ..Default::default() },
        );
        let negative = match (base_neg.is_empty(), llm_negative.is_empty()) {
            (true, true) => String::new(),
            (false, true) => base_neg,
            (true, false) => llm_negative,
            (false, false) => {
                if base_neg.to_ascii_lowercase().contains(&llm_negative.to_ascii_lowercase()) {
                    base_neg
                } else {
                    format!("{base_neg}, {llm_negative}")
                }
            }
        };
        ScenePromptResult { prompt, negative, summary_ja, model, elapsed_ms, prompt_style: style.as_str().into() }
    });
    reconcile_ai_outcome(host, mapped).await
}

/// Characters in the current scene (MASTER excluded) with their game and saved appearance tags.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_scene_characters(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
) -> SessionResult<SceneCharactersResult> {
    scene_characters_with_config(&host, &hub, &get_llm_config(app).await?.comfyui)
}

pub fn scene_characters_with_config(
    host: &SessionHost, hub: &AiHub, comfy: &ComfyUiConfig,
) -> SessionResult<SceneCharactersResult> {
    let snapshot = host.call(|session| Ok(session.snapshot_player_context(0, 0)))?;
    let variant = variant_folder_name(snapshot.game_dir.as_deref(), &snapshot.title);
    let book = hub.appearance_book(&variant);
    let danbooru = hub.danbooru_dict();
    let style = resolve_prompt_style(comfy);
    let characters = snapshot.characters.iter()
        .filter(|c| !matches!(c.role.as_str(), "player" | "other") && !c.name.is_empty())
        .map(|c| SceneCharacterAppearance {
            name: c.name.clone(),
            callname: c.callname.clone(),
            role: c.role.clone(),
            game_tags: clean_appearance_tags(&c.image_tags),
            user_tags: book.get(&c.name).unwrap_or_default().to_owned(),
            danbooru_tag: danbooru.mapping(&variant, &c.name).map(str::to_owned),
            danbooru_tags: danbooru.appearance_for(&variant, &c.name).map(|a| a.prompt_tags()).unwrap_or_default(),
        })
        .collect();
    Ok(SceneCharactersResult {
        variant, prompt_style: style.as_str().into(), prompt_style_label: style.label_ja().into(), characters,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_character_appearance(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>, name: String, tags: String,
) -> SessionResult<String> {
    save_character_appearance_with(&host, &hub, &name, &tags)
}

pub fn save_character_appearance_with(host: &SessionHost, hub: &AiHub, name: &str, tags: &str) -> SessionResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("キャラクター名が空です。".into());
    }
    let (_, game_dir, title) = host.call(|session| Ok(session.variant_context()))?;
    hub.save_appearance(&variant_folder_name(game_dir.as_deref(), &title), name, tags)
}

fn current_variant(host: &SessionHost) -> SessionResult<String> {
    let (_, game_dir, title) = host.call(|session| Ok(session.variant_context()))?;
    Ok(variant_folder_name(game_dir.as_deref(), &title))
}

fn danbooru_client() -> SessionResult<DanbooruClient> {
    DanbooruClient::new().map_err(|e| e.to_string())
}

/// Searches Danbooru character tags for a name. Sends only `query` to danbooru.donmai.us, and
/// only when the player presses the search button.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_search(query: String) -> SessionResult<Vec<DanbooruCandidate>> {
    danbooru_client()?.search_characters(&query).await.map_err(|e| e.to_string())
}

/// Records `tag` as the Danbooru character for the game name `name` in the current variant and
/// returns its appearance tags, from the local dictionary when cached (`refresh` refetches).
/// An empty `tag` records "no Danbooru character" so bulk prefetch skips the name.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_pick(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>, name: String, tag: String, refresh: Option<bool>,
) -> SessionResult<DanbooruPick> {
    danbooru_pick_with(&host, &hub, &danbooru_client()?, &name, &tag, refresh.unwrap_or(false)).await
}

pub async fn danbooru_pick_with(
    host: &SessionHost, hub: &AiHub, client: &DanbooruClient, name: &str, tag: &str, refresh: bool,
) -> SessionResult<DanbooruPick> {
    let (name, tag) = (name.trim(), tag.trim());
    if name.is_empty() {
        return Err("キャラクター名が空です。".into());
    }
    let variant = current_variant(host)?;
    if tag.is_empty() {
        hub.update_danbooru_dict(|dict| dict.set_mapping(&variant, name, ""))?;
        return Ok(DanbooruPick { name: name.into(), tag: String::new(), post_count: 0, tags: String::new(), cached: true });
    }
    let cached = if refresh { None } else { hub.danbooru_dict().characters.get(tag).cloned() };
    let (appearance, from_cache) = match cached {
        Some(appearance) => (appearance, true),
        None => (client.fetch_appearance(tag).await.map_err(|e| e.to_string())?, false),
    };
    hub.update_danbooru_dict(|dict| {
        dict.set_mapping(&variant, name, &appearance.tag);
        dict.characters.insert(appearance.tag.clone(), appearance.clone());
    })?;
    Ok(DanbooruPick {
        name: name.into(),
        tag: appearance.tag.clone(),
        post_count: appearance.post_count,
        tags: appearance.prompt_tags(),
        cached: from_cache,
    })
}

/// Forgets the Danbooru character chosen for `name` in the current variant.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_forget(host: State<'_, SessionHost>, hub: State<'_, AiHub>, name: String) -> SessionResult<()> {
    let variant = current_variant(&host)?;
    hub.update_danbooru_dict(|dict| dict.forget_mapping(&variant, name.trim()))
}

/// What the settings dialog shows about the dictionary for the loaded game.
#[derive(Debug, Clone, Serialize)]
pub struct DanbooruDictSummary {
    pub loaded: bool,
    pub variant: String,
    /// Names in the game's character CSVs.
    pub names: usize,
    /// Names mapped to a Danbooru character.
    pub resolved: usize,
    /// Names looked up without a match.
    pub unresolved: usize,
    /// Names with an LLM translation.
    pub translated: usize,
    /// Characters cached in the dictionary (all games).
    pub cached_characters: usize,
    pub running: bool,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_dict_summary(host: State<'_, SessionHost>, hub: State<'_, AiHub>) -> SessionResult<DanbooruDictSummary> {
    danbooru_dict_summary_with(&host, &hub)
}

pub fn danbooru_dict_summary_with(host: &SessionHost, hub: &AiHub) -> SessionResult<DanbooruDictSummary> {
    let (loaded, names) = host.call(|session| Ok((session.is_loaded(), session.character_template_names())))?;
    let variant = current_variant(host)?;
    let dict = hub.danbooru_dict();
    let (mut resolved, mut unresolved) = (0, 0);
    let translated = dict.translations.get(&variant).map_or(0, |t| names.iter().filter(|n| t.contains_key(*n)).count());
    for name in &names {
        match dict.mapping(&variant, name) {
            Some("") => unresolved += 1,
            Some(_) => resolved += 1,
            None => {}
        }
    }
    Ok(DanbooruDictSummary {
        loaded,
        variant,
        names: names.len(),
        resolved,
        unresolved,
        translated,
        cached_characters: dict.characters.len(),
        running: hub.danbooru_prefetch_running(),
    })
}

/// Looks up every character CSV name of the loaded game on Danbooru (only when the player starts
/// it from the settings dialog). Names already in the dictionary are skipped; only exact
/// other-name matches are recorded, so ambiguous names stay for manual picking.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_prefetch_start(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, retry_unresolved: Option<bool>,
) -> SessionResult<DanbooruPrefetchProgress> {
    danbooru_prefetch_with(
        &host,
        &hub,
        &danbooru_client()?,
        retry_unresolved.unwrap_or(false),
        std::time::Duration::from_millis(DANBOORU_REQUEST_INTERVAL_MS),
        |progress| { let _ = app.emit("danbooru-progress", progress); },
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub fn danbooru_prefetch_cancel(hub: State<'_, AiHub>) -> bool {
    hub.cancel_danbooru_prefetch()
}

/// Pause between Danbooru requests during bulk prefetch, to stay polite to the public API.
const DANBOORU_REQUEST_INTERVAL_MS: u64 = 700;
/// Bulk prefetch stops after this many failed names in a row (offline, blocked, …).
const DANBOORU_MAX_CONSECUTIVE_ERRORS: usize = 3;

pub async fn danbooru_prefetch_with(
    host: &SessionHost,
    hub: &AiHub,
    client: &DanbooruClient,
    retry_unresolved: bool,
    interval: std::time::Duration,
    mut on_progress: impl FnMut(&DanbooruPrefetchProgress),
) -> SessionResult<DanbooruPrefetchProgress> {
    let names = host.call_await(|session| Ok(session.character_template_names())).await?;
    if names.is_empty() {
        return Err("ゲームが読み込まれていないか、キャラ CSV に名前がありません。".into());
    }
    let variant = current_variant(host)?;
    let cancel = hub.begin_danbooru_prefetch().ok_or("Danbooru の一括取得はすでに実行中です。")?;
    struct EndGuard<'a>(&'a AiHub);
    impl Drop for EndGuard<'_> {
        fn drop(&mut self) {
            self.0.end_danbooru_prefetch();
        }
    }
    let _end = EndGuard(hub);

    let mut progress = DanbooruPrefetchProgress { total: names.len(), ..Default::default() };
    on_progress(&progress);
    let mut consecutive_errors = 0;
    let mut first_request = true;
    for name in &names {
        if cancel.load(Ordering::Relaxed) {
            progress.cancelled = true;
            break;
        }
        progress.current = name.clone();
        let known = hub.danbooru_dict().mapping(&variant, name).map(str::to_owned);
        if known.as_deref().is_some_and(|tag| !tag.is_empty() || !retry_unresolved) {
            progress.skipped += 1;
            progress.done += 1;
            on_progress(&progress);
            continue;
        }
        if !first_request {
            tokio::time::sleep(interval).await;
        }
        first_request = false;
        match danbooru_resolve_one(hub, client, &variant, name, interval).await {
            Ok(true) => {
                progress.resolved += 1;
                consecutive_errors = 0;
            }
            Ok(false) => {
                progress.unresolved += 1;
                consecutive_errors = 0;
            }
            Err(error) => {
                progress.errors += 1;
                progress.last_error = error;
                consecutive_errors += 1;
            }
        }
        progress.done += 1;
        on_progress(&progress);
        if consecutive_errors >= DANBOORU_MAX_CONSECUTIVE_ERRORS {
            break;
        }
    }
    progress.current.clear();
    progress.finished = true;
    on_progress(&progress);
    Ok(progress)
}

/// Searches one name and records the match (true) or "no match" (false): first the Japanese name
/// against Danbooru's other names, then the LLM translation's queries, if the name was translated.
async fn danbooru_resolve_one(
    hub: &AiHub, client: &DanbooruClient, variant: &str, name: &str, interval: std::time::Duration,
) -> Result<bool, String> {
    let translation = hub.danbooru_dict().translations.get(variant).and_then(|t| t.get(name)).cloned().unwrap_or_default();
    let candidates = client.search_characters(name).await.map_err(|e| e.to_string())?;
    let mut best = exact_candidate(name, translation.effective_copyright(), &candidates).map(|c| c.tag.clone());
    if best.is_none() {
        for (query, exact) in translation.queries() {
            tokio::time::sleep(interval).await;
            let found = client.search_characters(&query).await.map_err(|e| e.to_string())?;
            if let Some(hit) = translated_candidate(&query, exact, translation.claimed(), translation.effective_copyright(), &found) {
                best = Some(hit.tag.clone());
                break;
            }
        }
    }
    let Some(best) = best else {
        hub.update_danbooru_dict(|dict| dict.set_mapping(variant, name, ""))?;
        return Ok(false);
    };
    let cached = hub.danbooru_dict().characters.get(&best).cloned();
    let appearance = match cached {
        Some(appearance) => appearance,
        None => {
            tokio::time::sleep(interval).await;
            client.fetch_appearance(&best).await.map_err(|e| e.to_string())?
        }
    };
    hub.update_danbooru_dict(|dict| {
        dict.set_mapping(variant, name, &appearance.tag);
        dict.characters.insert(appearance.tag.clone(), appearance);
    })?;
    Ok(true)
}

/// Names translated per LLM request in bulk mode.
const DANBOORU_TRANSLATE_BATCH: usize = 30;

/// Translates game names to Danbooru search terms with the LLM and stores them in the dictionary.
/// With `names`, translates those (again when `retranslate`); without, the next batch of the
/// game's character CSV names that have neither a translation nor a Danbooru character yet.
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn danbooru_translate_names(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    names: Option<Vec<String>>, retranslate: Option<bool>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<DanbooruTranslateResult>> {
    danbooru_translate_names_with_config(
        &host,
        &hub,
        get_llm_config(app),
        request_id,
        names,
        retranslate.unwrap_or(false),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn danbooru_translate_names_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    names: Option<Vec<String>>,
    retranslate: bool,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<DanbooruTranslateResult>> {
    let (epoch, game_dir, title) = host.call_await(|session| Ok(session.variant_context())).await?;
    let variant = variant_folder_name(game_dir.as_deref(), &title);
    let dict = hub.danbooru_dict();
    let pending: Vec<String> = match names {
        Some(names) => names.into_iter().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
            .filter(|n| retranslate || !dict.translations.get(&variant).is_some_and(|t| t.contains_key(n)))
            .collect(),
        None => host.call_await(|session| Ok(session.character_template_names())).await?
            .into_iter()
            .filter(|n| !dict.translations.get(&variant).is_some_and(|t| t.contains_key(n)))
            .filter(|n| dict.mapping(&variant, n).is_none_or(str::is_empty))
            .collect(),
    };
    let batch: Vec<String> = pending.iter().take(DANBOORU_TRANSLATE_BATCH).cloned().collect();
    let remaining = pending.len() - batch.len();
    if batch.is_empty() {
        let done = DanbooruTranslateResult { translated: Vec::new(), remaining: 0, model: String::new() };
        return Ok(AiCallOutcome::success(epoch, done));
    }
    let config = config.await?;
    let path = game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({ "title": title, "names": batch }).to_string();
    let string = json!({"type": "string"});
    let entry = object_schema(&[
        ("name", string.clone()),
        ("romaji", string.clone()),
        ("english", string.clone()),
        ("tags", json!({"type": "array", "items": {"type": "string"}, "maxItems": 3})),
        ("copyright", string),
    ]);
    let schema = object_schema(&[
        ("work", json!({"type": "string"})),
        ("characters", json!({"type": "array", "items": entry, "maxItems": DANBOORU_TRANSLATE_BATCH})),
    ]);
    let outcome = hub
        .structured(
            &AiRequest {
                config: &config, id: &request_id, feature: "danbooru_translate_names", epoch,
                allow_remote: approval.allow_remote, confirm_token: approval.confirm_token, context: &context,
                redact: &[path.as_ref()], priority: emuera_llm::LlmPriority::High, preemptible: false,
            },
            NAME_TRANSLATION_INSTRUCTION,
            schema,
            || None,
        )
        .await;
    let mapped = outcome.map(|data| {
        let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().trim().to_owned();
        let ascii_tag = |value: &serde_json::Value| {
            let tag = emuera_llm::normalize_tag(&text(value));
            if tag.is_ascii() { tag } else { String::new() }
        };
        let work = Some(ascii_tag(&data["work"])).filter(|w| !w.is_empty())
            .unwrap_or_else(|| emuera_llm::title_copyright(&title).to_owned());
        let mut found: Vec<(String, DanbooruTranslation)> = Vec::new();
        for item in data["characters"].as_array().into_iter().flatten() {
            let name = text(&item["name"]);
            if !batch.contains(&name) {
                continue;
            }
            // Small models may echo the Japanese name as the reading: use our own kana reading then.
            let romaji = Some(ascii_tag(&item["romaji"])).filter(|r| !r.is_empty())
                .or_else(|| emuera_llm::kana_to_romaji(&name))
                .unwrap_or_default();
            let english = text(&item["english"]);
            let translation = DanbooruTranslation {
                romaji,
                english: if english.is_ascii() { english } else { String::new() },
                tags: item["tags"].as_array().into_iter().flatten().map(ascii_tag)
                    .filter(|t| !t.is_empty()).take(3).collect(),
                copyright: ascii_tag(&item["copyright"]),
                work: work.clone(),
            };
            found.push((name, translation));
        }
        // Names the model skipped are stored empty so bulk mode does not ask for them forever.
        let translated: Vec<DanbooruNameTranslation> = batch.iter().map(|name| {
            let translation = found.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone()).unwrap_or_else(|| DanbooruTranslation {
                romaji: emuera_llm::kana_to_romaji(name).unwrap_or_default(),
                work: work.clone(),
                ..Default::default()
            });
            DanbooruNameTranslation {
                name: name.clone(),
                queries: translation.queries().into_iter().map(|(q, _)| q).collect(),
                translation,
            }
        }).collect();
        DanbooruTranslateResult { translated, remaining, model: data["model"].as_str().unwrap_or_default().to_owned() }
    });
    if let Some(data) = &mapped.data {
        let save = hub.update_danbooru_dict(|dict| {
            let names = dict.translations.entry(variant.clone()).or_default();
            for item in &data.translated {
                names.insert(item.name.clone(), item.translation.clone());
            }
        });
        if let Err(error) = save {
            return reconcile_ai_outcome(host, mapped.fail(error)).await;
        }
    }
    reconcile_ai_outcome(host, mapped).await
}

/// Asks the LLM for one character's appearance tags (not saved; the player edits and saves).
#[tauri::command(rename_all = "snake_case")]
pub async fn draft_character_appearance(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String, name: String,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<AppearanceDraft>> {
    draft_character_appearance_with_config(
        &host,
        &hub,
        get_llm_config(app),
        request_id,
        name,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn draft_character_appearance_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    name: String,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<AppearanceDraft>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(0, 0))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("ゲームが読み込まれていません。")).await;
    }
    let Some(chara) = snapshot.characters.iter().find(|c| c.name == name.trim()) else {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("そのキャラクターは現在の場面にいません。")).await;
    };
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({
        "title": snapshot.title,
        "name": chara.name,
        "callname": chara.callname,
        "traits": chara.talents.iter().take(40).collect::<Vec<_>>(),
    })
    .to_string();
    let string = json!({"type": "string"});
    let schema = object_schema(&[("tags", string.clone()), ("note_ja", string)]);
    sync_player_names(host, hub).await;
    let outcome = hub
        .structured(
            &phase_two_request!(
                config,
                request_id,
                "draft_character_appearance",
                snapshot,
                approval,
                context,
                path,
                High,
                false
            ),
            APPEARANCE_DRAFT_INSTRUCTION,
            schema,
            || None,
        )
        .await;
    let mapped = outcome.map(|data| AppearanceDraft {
        tags: clean_appearance_tags(data["tags"].as_str().unwrap_or_default()),
        note_ja: data["note_ja"].as_str().unwrap_or_default().trim().to_owned(),
        model: data["model"].as_str().unwrap_or_default().to_owned(),
    });
    reconcile_ai_outcome(host, mapped).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn generate_comfyui_image(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
    request_id: String, prompt: Option<String>, negative: Option<String>,
    width: Option<u32>, height: Option<u32>, seed: Option<i64>,
    auto_prompt: Option<bool>, instruction: Option<String>,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ComfyImageResult>> {
    let config = get_llm_config(app.clone()).await;
    generate_comfyui_image_with_config(
        &host,
        &hub,
        async { config },
        request_id,
        ComfyGenerateRequest {
            prompt: prompt.unwrap_or_default(),
            negative,
            width,
            height,
            seed,
            ..Default::default()
        },
        auto_prompt.unwrap_or(false),
        instruction,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
        move |event| { let _ = app.emit("comfyui-progress", event); },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn generate_comfyui_image_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    mut req: ComfyGenerateRequest,
    auto_prompt: bool,
    instruction: Option<String>,
    approval: RemoteApproval<'_>,
    emit: impl Fn(ComfyProgressEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<ComfyImageResult>> {
    let (epoch, game_dir, title) = host.call_await(|session| Ok(session.variant_context())).await?;
    let variant = variant_folder_name(game_dir.as_deref(), &title);
    let config = config.await?;
    let mut summary_ja = None;
    let mut bundled = None;

    if auto_prompt && req.prompt.trim().is_empty() {
        match hub.authorize_auto_comfyui(
            &config,
            &config.comfyui,
            &request_id,
            epoch,
            instruction.as_deref(),
            &req,
            approval,
        ) {
            Ok(proof) => bundled = proof,
            Err(decision) => return reconcile_ai_outcome(host, decision.into_outcome(epoch)).await,
        }
        emit(ComfyProgressEvent {
            request_id: request_id.clone(),
            stage: "prompting".into(),
            message: "場面ログから画像プロンプトを生成中…".into(),
            epoch,
        });
        let cfg_clone = config.clone();
        let drafted = generate_scene_prompt_inner(
            host,
            hub,
            async { Ok(cfg_clone) },
            request_id.clone(),
            instruction,
            approval,
            bundled,
        )
        .await?;
        let Some(prompt_data) = drafted.data else {
            return Ok(AiCallOutcome {
                ok: drafted.ok,
                data: None,
                needs_confirmation: drafted.needs_confirmation,
                blocked_remote: drafted.blocked_remote,
                cancelled: drafted.cancelled,
                fallback_used: drafted.fallback_used,
                epoch: drafted.epoch,
                error: drafted.error,
                warnings: drafted.warnings,
                error_detail: drafted.error_detail,
                circuit_paused: drafted.circuit_paused,
            });
        };
        req.prompt = prompt_data.prompt;
        if req.negative.as_deref().map(str::trim).unwrap_or("").is_empty() && !prompt_data.negative.is_empty() {
            req.negative = Some(prompt_data.negative);
        }
        if !prompt_data.summary_ja.is_empty() {
            summary_ja = Some(prompt_data.summary_ja);
        }
    }

    if req.prompt.trim().is_empty() {
        return reconcile_ai_outcome(
            host,
            AiCallOutcome::empty(epoch).fail("画像生成プロンプトが空です。プロンプトを入力するか「プロンプト作成」を使用してください。"),
        ).await;
    }

    let outcome = hub
        .generate_comfyui_panel(
            &config.comfyui,
            &request_id,
            epoch,
            &variant,
            approval,
            bundled,
            req,
            summary_ja,
            |progress| {
                emit(ComfyProgressEvent {
                    request_id: request_id.clone(),
                    stage: progress.stage,
                    message: progress.message,
                    epoch,
                });
            },
        )
        .await;
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_comfyui_images(hub: State<'_, AiHub>) -> SessionResult<Vec<ComfyImageResult>> {
    Ok(hub.list_comfy_images())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clear_comfyui_images(hub: State<'_, AiHub>) -> SessionResult<()> {
    hub.clear_comfy_images();
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_comfyui_image(app: AppHandle, hub: State<'_, AiHub>, image_id: String) -> SessionResult<Option<String>> {
    let Some((bytes, mime_type)) = hub.get_comfy_image(&image_id) else {
        return Err("指定された画像が見つかりません（履歴から削除済みの可能性があります）".into());
    };
    let ext = match mime_type.as_str() {
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        _ => "png",
    };
    let default_name = format!("{image_id}.{ext}");
    let (send, receive) = mpsc::sync_channel(1);
    app.dialog()
        .file()
        .set_file_name(&default_name)
        .add_filter("Image", &["png", "webp", "jpg", "jpeg", "gif"])
        .save_file(move |file| {
            let _ = send.send(file);
        });
    let chosen = tauri::async_runtime::spawn_blocking(move || receive.recv().ok().flatten())
        .await
        .map_err(|error| error.to_string())?;
    let Some(file_path) = chosen else {
        return Ok(None);
    };
    let path = file_path.into_path().map_err(|error| error.to_string())?;
    std::fs::write(&path, &bytes).map_err(|error| format!("画像の保存に失敗しました: {error}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn check_for_updates(
    updater: State<'_, crate::updater::UpdaterState>,
) -> SessionResult<crate::updater::UpdateCheckResult> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("実行ファイルのパス取得に失敗しました: {e}"))?;
    crate::updater::check_for_updates_with(
        &crate::updater::UpdaterClient::production(),
        &updater,
        env!("CARGO_PKG_VERSION"),
        &exe,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn apply_update(
    app: AppHandle,
    updater: State<'_, crate::updater::UpdaterState>,
    tag_name: String,
) -> SessionResult<crate::updater::ApplyUpdateResult> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("実行ファイルのパス取得に失敗しました: {e}"))?;
    let app_emit = app.clone();
    let mut res = crate::updater::apply_update_with(
        &crate::updater::UpdaterClient::production(),
        &updater,
        &tag_name,
        &exe,
        move |ev| {
            let _ = app_emit.emit("updater-progress", ev);
        },
    )
    .await?;

    if crate::updater::spawn_restarted_exe_after_exit(&exe).is_ok() {
        let _ = app.emit(
            "updater-progress",
            crate::updater::UpdateProgressEvent {
                stage: "restarting".to_owned(),
                message: "新しいバージョンを起動しています…".to_owned(),
                downloaded_bytes: 0,
                total_bytes: None,
            },
        );
        res.restarting = true;
        let app_exit = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            app_exit.exit(0);
        });
    }
    Ok(res)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_update(
    updater: State<'_, crate::updater::UpdaterState>,
) -> SessionResult<bool> {
    Ok(updater.cancel_active())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_release_page(url: String) -> SessionResult<()> {
    crate::updater::open_release_page_in_browser(&url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_panics_write_redacted_logs_and_keep_the_worker_alive() {
        let dir = std::env::temp_dir().join(format!("emuera-session-logs-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let args = StartupArgs { save_dir: Some("private-save-location".into()), ..Default::default() };
        let host = SessionHost::new_with_ai_and_data_dir(args, false, false, Some(dir.clone()));
        for index in 0..21 {
            let error = host.call::<()>(move |_| panic!("job-{index} private-save-location")).unwrap_err();
            assert!(error.contains("panic"));
        }
        host.call(|_| Ok(())).unwrap();
        let logs = dir.join("logs");
        assert_eq!(std::fs::read_dir(&logs).unwrap().count(), 20);
        let latest = crate::diag_report::latest_crash_log_excerpt(&dir, 4000).unwrap();
        assert!(latest.contains("context: session_job"));
        assert!(latest.contains("job-20"));
        assert!(!latest.contains("private-save-location"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn url_credentials_become_secrets_but_short_usernames_do_not() {
        let mut secrets = Vec::new();
        push_url_credentials(&mut secrets, "https://user:hunter2pw@api.example.com/v1");
        assert_eq!(secrets, vec!["hunter2pw".to_owned()], "short username skipped, password kept");
        let mut secrets = Vec::new();
        push_url_credentials(&mut secrets, " https://ghp_tokenlikeusername@example.com ");
        assert_eq!(secrets, vec!["ghp_tokenlikeusername".to_owned()]);
        let mut secrets = Vec::new();
        push_url_credentials(&mut secrets, "http://localhost:1234/v1");
        push_url_credentials(&mut secrets, "not a url");
        assert!(secrets.is_empty());
    }

    #[test]
    fn editor_filter_is_windows_only() {
        assert_eq!(editor_executable_filter("windows"), Some(("Executable", &["exe", "cmd", "bat"][..])));
        assert_eq!(editor_executable_filter("linux"), None);
        assert_eq!(editor_executable_filter("macos"), None);
    }

    #[test]
    fn watch_exprs_accept_expected_shapes_and_truncate() {
        let mut data = json!({"suggested_watches": ["A", "B", "C", "D", "E", "F", "G", "H", "I"]});
        assert_eq!(ai_watch_exprs(&mut data, "suggested_watches", false).map(|v| v.len()), Some(8));
        assert_eq!(data["suggested_watches"].as_array().map(Vec::len), Some(8));
        let mut data = json!({"suggestions": [{"expr": "MONEY", "reason": "x"}]});
        assert_eq!(ai_watch_exprs(&mut data, "suggestions", true), Some(vec!["MONEY".to_owned()]));
    }

    #[test]
    fn watch_exprs_reject_malformed_shapes_without_panicking() {
        for mut data in [json!(null), json!([]), json!("x"), json!({"suggestions": {}}),
            json!({"suggestions": [{"expr": 1}]}), json!({"suggestions": ["MONEY"]})] {
            assert_eq!(ai_watch_exprs(&mut data, "suggestions", true), None, "{data}");
        }
        let mut data = json!({"suggested_watches": ["A", 3]});
        assert_eq!(ai_watch_exprs(&mut data, "suggested_watches", false), None);
    }

    #[test]
    fn choice_matches_drop_hallucinations_and_reject_bad_shapes() {
        let visible: std::collections::HashSet<&str> = ["1", "2"].into_iter().collect();
        let mut data = json!({"matches": [{"value": "1"}, {"value": "9"}, {"value": "1"}, {"value": 2}, {"value": "2"}]});
        assert!(retain_visible_choice_matches(&mut data, &visible));
        assert_eq!(data["matches"], json!([{"value": "1"}, {"value": "2"}]));
        assert_eq!(data["dropped_hallucinations"], json!(3));
        for mut bad in [json!(null), json!([1]), json!({"matches": "1"}), json!({})] {
            assert!(!retain_visible_choice_matches(&mut bad, &visible), "{bad}");
        }
    }

    #[test]
    fn key_macro_draft_is_cleaned_and_bad_shapes_rejected() {
        let mut data = json!({"sequence": " 1
2	 ", "cautions": []});
        assert!(sanitize_key_macro_draft(&mut data));
        assert_eq!(data["sequence"], json!("1 2"));
        assert_eq!(data["cautions"].as_array().map(Vec::len), Some(1));
        let mut clean = json!({"sequence": "123", "cautions": "n/a"});
        assert!(sanitize_key_macro_draft(&mut clean), "cautions only needed when something was stripped");
        for mut bad in [json!(null), json!([]), json!({"sequence": 5}), json!({"sequence": " x", "cautions": {}})] {
            assert!(!sanitize_key_macro_draft(&mut bad), "{bad}");
        }
    }
}
