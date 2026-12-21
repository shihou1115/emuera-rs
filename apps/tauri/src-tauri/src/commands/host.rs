use std::{path::PathBuf, sync::{atomic::{AtomicBool, AtomicU64}, mpsc, Mutex}, time::{SystemTime, UNIX_EPOCH}};
use emuera_llm::LlmConfig;
use serde::Serialize;
use tauri::{AppHandle, Manager, Wry, menu::MenuItem};

use crate::recent::{self};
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

pub(super) fn recent_file(app: &AppHandle) -> SessionResult<PathBuf> {
    app.path().app_data_dir().map(|d| d.join(recent::RECENT_FILE_NAME)).map_err(|e| e.to_string())
}

pub(super) fn record_recent(app: &AppHandle, snap: &SessionSnapshot) {
    let (true, Some(dir)) = (snap.loaded, snap.game_dir.as_ref()) else { return; };
    let Ok(file) = recent_file(app) else { return; };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let list = recent::record(recent::load(&file), dir, &snap.title, now);
    let _ = recent::save(&file, &list);
}

/// セッションスレッドのスタック (予約のみで、実際に使った分しか確保されない)。
pub(super) const SESSION_STACK_SIZE: usize = 256 * 1024 * 1024;

pub(super) type Job = Box<dyn FnOnce(&mut Option<AppSession>) + Send>;

pub(super) const MIN_URL_USERNAME_SECRET_CHARS: usize = 8;

pub(super) fn push_url_credentials(secrets: &mut Vec<String>, raw_url: &str) {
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

pub(super) fn collect_llm_config_secrets(llm_cfg: &LlmConfig) -> Vec<String> {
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
    for preset in &llm_cfg.saved_presets {
        if !preset.api_key.trim().is_empty() {
            secrets.push(preset.api_key.clone());
        }
        push_url_credentials(&mut secrets, &preset.base_url);
        for profile in preset.profiles.values() {
            if let Some(key) = profile.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                secrets.push(key.to_owned());
            }
            if let Some(url) = profile.base_url.as_deref() {
                push_url_credentials(&mut secrets, url);
            }
        }
    }
    secrets
}

pub(super) fn collect_llm_config_secrets_from_dir(app_data_dir: &std::path::Path) -> Vec<String> {
    let cfg = emuera_llm::load_config(&app_data_dir.join(emuera_llm::LLM_CONFIG_FILE_NAME))
        .unwrap_or_default();
    collect_llm_config_secrets(&cfg)
}

pub struct SessionHost {
    pub(super) jobs: mpsc::Sender<Job>,
    pub(super) startup_debug: bool,
    pub(super) applied_window_seq: AtomicU64,
    pub(super) app_data_dir: Option<PathBuf>,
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
