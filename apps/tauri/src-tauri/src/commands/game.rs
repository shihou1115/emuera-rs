use std::{path::PathBuf, sync::atomic::Ordering};
use emuera_core::Config;
use tauri::{AppHandle, Emitter, Manager, State, Window};
use tauri_plugin_dialog::DialogExt;

use crate::recent::{self, RecentGameView};
use crate::session::*;
use super::*;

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
pub(super) fn apply_window_geometry(window: &Window, ui_store: &crate::ui_state::UiStateStore, geom: &WindowGeometry, force_config: bool) {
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
pub(super) fn set_config_window_position(window: &Window, geom: &WindowGeometry) {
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

pub(super) fn sync_batch_title(window: &Window, events: &[emuera_console::FrontendEvent]) {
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
