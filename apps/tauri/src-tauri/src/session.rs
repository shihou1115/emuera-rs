use std::{cell::Cell, collections::BTreeSet, ffi::OsString, fs, path::{Path, PathBuf}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

use emuera_console::{CbgViewSnapshot, DisplayLine, FrontendEvent, SoundCommand, TooltipSettings};
use emuera_core::{Config, RgbColor, ScriptPosition, Warning, decode_era_bytes, encode_era_str};
use emuera_core::key_macro::{KeyMacroStore, MAX_FKEY, MAX_GROUP};
use emuera_runtime::{DefinedNameType, IdentifierDictionary, HeadlessConsole, InputRequest, InputResponse, InputType, Process, RunOutcome, RuntimeGame};
use emuera_runtime::{HotReloadOutcome, SourceFingerprint};
use crate::erb_reload::{ReloadErbMode, ReloadErbReport, ReloadErbResult, ReloadFallbackReason, ReloadOutcome, saturating_u32};
use serde::{Deserialize, Serialize};
use emuera_data::{CsvNameTable, VariableCode};

pub const ASSET_BASE_URL: &str = if cfg!(windows) { "http://emuera.localhost" } else { "emuera://localhost" };
pub type SessionResult<T> = Result<T, String>;

pub const WINDOW_SCROLLBAR_WIDTH: i32 = 17;
/// Height of the HTML input bar. The menu bar is native (non-client area), so it is not
/// part of the inner size.
pub const WINDOW_INPUTBAR_HEIGHT: i32 = 46;
/// Vertical padding around the stage (.viewport 6px top + 6px bottom, .lines 4px bottom) so
/// rows never kiss or clip against the top menu bar or bottom input bar.
pub const WINDOW_STAGE_PAD_Y: i32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowGeometry {
    pub title: String,
    pub inner_width: i32,
    pub inner_height: i32,
    pub sizable_window: bool,
    pub set_window_pos: bool,
    pub window_pos_x: i32,
    pub window_pos_y: i32,
    pub window_maximized: bool,
}

impl WindowGeometry {
    pub fn from_config(config: &Config, title: String) -> Self {
        let base_w = config.window_x.max(128);
        let base_h = config.window_y.max(128);
        let input_extra = (WINDOW_INPUTBAR_HEIGHT - config.line_height).max(0);
        Self {
            title,
            inner_width: base_w.saturating_add(WINDOW_SCROLLBAR_WIDTH),
            inner_height: base_h.saturating_add(input_extra).saturating_add(WINDOW_STAGE_PAD_Y),
            sizable_window: config.sizable_window,
            set_window_pos: config.set_window_pos,
            window_pos_x: config.window_pos_x,
            window_pos_y: config.window_pos_y,
            window_maximized: config.window_maximized,
        }
    }

    pub fn same_frame(&self, other: &Self) -> bool {
        self.inner_width == other.inner_width
            && self.inner_height == other.inner_height
            && self.sizable_window == other.sizable_window
            && self.set_window_pos == other.set_window_pos
            && self.window_pos_x == other.window_pos_x
            && self.window_pos_y == other.window_pos_y
            && self.window_maximized == other.window_maximized
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct StartupArgs {
    pub game_dir: Option<PathBuf>,
    pub save_dir: Option<PathBuf>,
    pub debug_mode: bool,
}

impl StartupArgs {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut result = Self::default();
        let mut args = args.into_iter().skip(1).peekable();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--debug" | "-debug") => result.debug_mode = true,
                Some("--save-dir") => {
                    if args.peek().is_some_and(|next| !next.to_string_lossy().starts_with('-')) {
                        result.save_dir = args.next().map(PathBuf::from);
                    }
                }
                Some(flag) if flag.starts_with('-') => {}
                _ if result.game_dir.is_none() => result.game_dir = Some(PathBuf::from(arg)),
                _ => {}
            }
        }
        result
    }
}

#[derive(Serialize)]
pub struct SessionSnapshot {
    pub epoch: u64,
    pub pending_async: Option<PendingAsyncLlm>,
    pub ai_input_sensitive: bool,
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub save_dir: Option<PathBuf>,
    pub debug_mode: bool,
    pub title: String,
    pub bg_color: RgbColor,
    pub fore_color: RgbColor,
    pub focus_color: RgbColor,
    pub log_color: RgbColor,
    pub font_name: String,
    pub font_size: i32,
    pub line_height: i32,
    pub text_drawing_mode: String,
    pub window_x: i32,
    pub window_y: i32,
    pub sizable_window: bool,
    pub set_window_pos: bool,
    pub window_pos_x: i32,
    pub window_pos_y: i32,
    pub window_maximized: bool,
    pub scroll_height: i32,
    pub max_log: i32,
    pub use_mouse: bool,
    pub use_menu: bool,
    pub use_key_macro: bool,
    pub use_debug_command: bool,
    pub allow_long_input_by_mouse: bool,
    pub lines: Vec<DisplayLine>,
    pub tooltip: Option<TooltipSettings>,
    pub cbg: CbgViewSnapshot,
    pub anime_timer_ms: i32,
    pub asset_version: u64,
    pub asset_base_url: &'static str,
    pub pending_input: Option<InputRequest>,
    pub running: bool,
    pub quit: bool,
    pub error: Option<String>,
    pub warnings: Vec<Warning>,
    /// EM+EE SETBGIMAGE layers and HTML_PRINT_ISLAND lines currently shown.
    pub bg_images: Vec<emuera_console::BackgroundImageLayer>,
    pub html_island: Vec<DisplayLine>,
    /// v0.1.8 Track B: bumped on every patch apply / undo, reset on load_game.
    #[serde(default)]
    pub source_revision: u64,
    /// v0.1.8 Track B: game-relative files written since the last load / reload.
    #[serde(default)]
    pub dirty_sources: Vec<String>,
}

#[derive(Serialize)]
pub struct StepBatch {
    pub epoch: u64,
    pub pending_async: Option<PendingAsyncLlm>,
    pub ai_input_sensitive: bool,
    pub events: Vec<FrontendEvent>,
    pub pending_input: Option<InputRequest>,
    pub await_ms: Option<i64>,
    pub step_limit_reached: bool,
    pub rejected: bool,
    pub quit: bool,
    pub error: Option<String>,
    pub anime_timer_ms: i32,
    pub asset_version: u64,
    pub asset_base_url: &'static str,
    /// Warnings raised since the previous snapshot/batch (the snapshot carries the full list).
    pub warnings: Vec<Warning>,
}

#[derive(Serialize)]
pub struct ConfigState {
    pub config: Config,
    pub fixed_keys: Vec<String>,
    /// Built-in defaults, for the config dialog's "reset to default".
    pub defaults: Config,
}

#[derive(Serialize)]
pub struct MacroState {
    pub groups: Vec<String>,
    pub macros: Vec<Vec<String>>,
}

#[derive(Serialize)]
pub struct DebugState {
    pub enabled: bool,
    pub trace: String,
    pub console_log: String,
    pub watches: Vec<Watch>,
}

#[derive(Serialize)]
pub struct Watch {
    pub expr: String,
    pub value: String,
}

#[derive(Serialize)]
pub struct DebugResponse {
    pub ok: bool,
    pub message: Option<String>,
    pub events: Vec<FrontendEvent>,
    pub debug_console_log: String,
}

#[derive(Serialize)]
pub struct SavedLog {
    pub saved_path: PathBuf,
}

#[derive(Default)]
pub struct HostInput {
    pub mouse_x: Option<i32>,
    pub mouse_y: Option<i32>,
    pub client_width: Option<i32>,
    pub client_height: Option<i32>,
    pub is_active: Option<bool>,
    pub vk: Option<i32>,
    pub key_down: Option<bool>,
    pub mes_skip: Option<bool>,
    /// EM+EE GETTEXTBOX: current contents of the input box.
    pub text_box: Option<String>,
    /// EM+EE MOUSEB: input string of the button under the mouse ("" when none).
    pub hovered_button: Option<String>,
}

#[derive(Serialize)]
pub struct HostState {
    pub cbg_hit: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingAsyncLlm {
    pub request_id: u64,
    pub kind: String,
    pub prompt_preview: String,
    pub stream: bool,
}

/// Runtime warnings kept by the session (newest).
const MAX_SESSION_WARNINGS: usize = 2000;

pub struct AppSession {
    llm_enabled: bool,
    comfyui_enabled: bool,
    process: Option<Process>,
    macros: KeyMacroStore,
    game_dir: Option<PathBuf>,
    save_dir: Option<PathBuf>,
    debug_mode: bool,
    error: Option<String>,
    warnings: Vec<Warning>,
    /// How many of `warnings` the frontend has already received.
    warnings_sent: Cell<usize>,
    anime_timer_ms: i32,
    load_seq: u64,
    session_epoch: u64,
    mouse_pos: (i32, i32),
    client_width: Option<i32>,
    client_height: Option<i32>,
    step_budget: u64,
    outcome: Option<RunOutcome>,
    await_until: Option<Instant>,
    quit: bool,
    bg_color: Option<RgbColor>,
    tooltip: Option<TooltipSettings>,
    cbg: CbgViewSnapshot,
    /// Hashes of the sources the running program was loaded from (differential reload).
    source_fingerprint: Option<SourceFingerprint>,
    /// Bumped on every successful apply / undo, and reset to 0 on load_game.
    source_revision: u64,
    /// Game-relative files written since the last load/reload (normalized, sorted).
    dirty_sources: BTreeSet<String>,
    /// Warnings added by the last differential reload that hit a parse error. Replaced by the
    /// next reload's result, so fix/break cycles do not pile up stale load errors.
    reload_parse_warnings: Vec<Warning>,
}

impl Default for AppSession {
    fn default() -> Self {
        Self {
            llm_enabled: false, comfyui_enabled: false, process: None, macros: KeyMacroStore::new(), game_dir: None, save_dir: None,
            debug_mode: false, error: None, warnings: Vec::new(), warnings_sent: Cell::new(0), anime_timer_ms: 0,
            load_seq: 0, session_epoch: 0, mouse_pos: (0, 0), client_width: None, client_height: None, step_budget: 50_000,
            outcome: None, await_until: None, quit: false, bg_color: None, tooltip: None, cbg: CbgViewSnapshot::default(),
            source_fingerprint: None,
            source_revision: 0, dirty_sources: BTreeSet::new(), reload_parse_warnings: Vec::new(),
        }
    }
}

impl AppSession {
    pub fn new() -> Self { Self::default() }

    pub(crate) fn set_error(&mut self, msg: impl Into<String>) {
        self.error = Some(msg.into());
    }

    pub(crate) fn recover_from_panic(&mut self, message: &str) -> Self {
        self.advance_epoch();
        let mut recovered = Self {
            session_epoch: self.session_epoch, llm_enabled: self.llm_enabled, comfyui_enabled: self.comfyui_enabled,
            debug_mode: self.debug_mode, save_dir: self.save_dir.clone(), ..Self::default()
        };
        recovered.set_error(message);
        recovered
    }

    pub fn from_startup(args: StartupArgs) -> Self {
        Self::from_startup_with_ai(args, false, false)
    }

    pub(crate) fn from_startup_with_ai(args: StartupArgs, llm_enabled: bool, comfyui_enabled: bool) -> Self {
        let mut session = Self { llm_enabled, comfyui_enabled, debug_mode: args.debug_mode, save_dir: args.save_dir.clone(), ..Self::default() };
        session.load_startup_game(args);
        session
    }

    pub(crate) fn load_startup_game(&mut self, args: StartupArgs) {
        if let Some(game_dir) = args.game_dir {
            self.load_game(game_dir, args.save_dir, args.debug_mode);
        }
    }

    pub fn process_mut(&mut self) -> Option<&mut Process> { self.process.as_mut() }

    fn config(&self) -> Config {
        self.process.as_ref().map(|p| p.game().config.clone()).unwrap_or_default()
    }

    fn effective_client_size(&self) -> (i32, i32) {
        let c = self.config();
        (self.client_width.unwrap_or(c.window_x), self.client_height.unwrap_or(c.window_y))
    }

    fn current_asset_version(&self) -> u64 {
        let content_rev = self.process.as_ref().map_or(0, |p| p.contents().asset_revision());
        self.load_seq.saturating_mul(1_000_000).saturating_add(content_rev)
    }

    fn pending(&self) -> Option<InputRequest> {
        if self.quit { return None; }
        self.process.as_ref()?.pending_input().cloned()
    }

    pub fn set_llm_enabled(&mut self, enabled: bool) {
        self.llm_enabled = enabled;
        if let Some(process) = self.process.as_mut() {
            process.set_llm_ready(enabled);
        }
    }

    pub fn set_comfyui_enabled(&mut self, enabled: bool) {
        self.comfyui_enabled = enabled;
        if let Some(process) = self.process.as_mut() {
            process.set_comfyui_ready(enabled);
        }
    }

    pub fn snapshot_async_llm(&self) -> Option<(u64, emuera_runtime::AsyncLlmRequest)> {
        Some((self.session_epoch, self.process.as_ref()?.pending_async()?.clone()))
    }

    pub fn has_async_llm(&self, epoch: u64, request_id: u64) -> bool {
        self.session_epoch == epoch && self.process.as_ref().and_then(Process::pending_async)
            .is_some_and(|req| req.request_id == request_id)
    }

    pub fn push_async_llm_chunk(&mut self, epoch: u64, request_id: u64, chunk: &str) -> bool {
        self.has_async_llm(epoch, request_id) && self.process.as_mut()
            .is_some_and(|process| process.append_async_stream_chunk(request_id, chunk))
    }

    pub fn apply_async_llm(&mut self, epoch: u64, response: emuera_runtime::AsyncLlmResponse) -> Option<StepBatch> {
        if !self.has_async_llm(epoch, response.request_id) || !self.process.as_mut()
            .is_some_and(|process| process.submit_async_llm_result(response))
        {
            return None;
        }
        Some(self.continue_run())
    }

    fn pending_async_view(&self) -> Option<PendingAsyncLlm> {
        use emuera_runtime::AsyncLlmKind;
        let request = self.process.as_ref()?.pending_async()?;
        let (kind, prompt) = match &request.kind {
            AsyncLlmKind::Chat { prompt, .. } => ("chat", prompt),
            AsyncLlmKind::Stream { prompt, .. } => ("stream", prompt),
            AsyncLlmKind::Json { prompt, .. } => ("json", prompt),
            AsyncLlmKind::MemorySearch { query, .. } => ("memory_search", query),
            AsyncLlmKind::ImageGen { prompt, .. } => ("image_gen", prompt),
        };
        Some(PendingAsyncLlm {
            request_id: request.request_id,
            kind: kind.into(),
            prompt_preview: prompt.chars().take(160).collect(),
            stream: kind == "stream",
        })
    }

    fn storage_root(&self) -> SessionResult<&Path> {
        self.save_dir.as_deref().or(self.game_dir.as_deref()).ok_or_else(|| "No game directory".into())
    }

    pub fn load_seq(&self) -> u64 { self.load_seq }

    /// The script's SETTITLE, else GAMEBASE.CSV's window title (C# `MainWindow.Text =
    /// GameBase.ScriptWindowTitle` at startup), else "Emuera".
    fn window_title(&self) -> String {
        let Some(process) = self.process.as_ref() else { return "Emuera".into(); };
        process.console().window_title().map(str::to_owned)
            .unwrap_or_else(|| process.game().var_data.game_base.window_title.clone())
    }

    pub fn window_geometry(&self) -> Option<WindowGeometry> {
        self.process.as_ref()?;
        Some(WindowGeometry::from_config(&self.config(), self.window_title()))
    }

    pub fn get_session_state(&self) -> SessionSnapshot {
        let c = self.config();
        let console = self.process.as_ref().map(Process::console);
        self.warnings_sent.set(self.warnings.len());
        SessionSnapshot {
            epoch: self.session_epoch, pending_async: self.pending_async_view(),
            ai_input_sensitive: self.choice_filter_input_sensitive(),
            loaded: console.is_some(), game_dir: self.game_dir.clone(), save_dir: self.save_dir.clone(),
            debug_mode: self.debug_mode, title: self.window_title(),
            bg_color: self.bg_color.unwrap_or(c.back_color), fore_color: c.fore_color, focus_color: c.focus_color,
            log_color: c.log_color, font_name: c.font_name, font_size: c.font_size, line_height: c.line_height,
            text_drawing_mode: c.text_drawing_mode.to_string(),
            window_x: c.window_x, window_y: c.window_y, sizable_window: c.sizable_window,
            set_window_pos: c.set_window_pos, window_pos_x: c.window_pos_x, window_pos_y: c.window_pos_y,
            window_maximized: c.window_maximized, scroll_height: c.scroll_height, max_log: c.max_log,
            use_mouse: c.use_mouse, use_menu: c.use_menu, use_key_macro: c.use_key_macro,
            use_debug_command: c.use_debug_command, allow_long_input_by_mouse: c.allow_long_input_by_mouse,
            lines: console.map(|c| c.display_lines().to_vec()).unwrap_or_default(),
            tooltip: self.tooltip.clone(), cbg: self.cbg.clone(), anime_timer_ms: self.anime_timer_ms,
            asset_version: self.current_asset_version(), asset_base_url: ASSET_BASE_URL, pending_input: self.pending(),
            running: matches!(self.outcome, Some(RunOutcome::Await { .. } | RunOutcome::StepLimitReached { .. })),
            quit: self.quit, error: self.error.clone(), warnings: self.warnings.clone(),
            bg_images: self.process.as_ref().map(|p| p.console().bg_images().to_vec()).unwrap_or_default(),
            html_island: self.process.as_ref().map(|p| p.console().html_island().to_vec()).unwrap_or_default(),
            source_revision: self.source_revision, dirty_sources: self.dirty_sources.iter().cloned().collect(),
        }
    }

    pub fn load_game(&mut self, game_dir: PathBuf, save_dir: Option<PathBuf>, debug_mode: bool) -> SessionSnapshot {
        self.advance_epoch();
        if let Some(mut previous) = self.process.take() {
            previous.unload_all_contents();
            // 大きなバリアントでは数百万行分の解放に 1 秒近くかかるので、読み込みを待たせないよう別スレッドで捨てる。
            let program = previous.take_program();
            std::thread::spawn(move || {
                drop(program);
                emuera_core::reclaim_memory();
            });
        }
        // Emuera.NET 配置 (exe の隣の Data/ に csv・erb) ではデータフォルダを基準にする。
        let game_dir = emuera_core::resolve_game_dir(&game_dir);
        let macro_path = save_dir.as_ref().unwrap_or(&game_dir).join("macro.txt");
        self.game_dir = Some(game_dir.clone());
        self.save_dir = save_dir.clone();
        self.debug_mode = debug_mode;
        self.warnings.clear();
        self.macros = KeyMacroStore::new();
        self.error = None;
        self.outcome = None;
        self.await_until = None;
        self.quit = false;
        self.anime_timer_ms = 0;
        self.client_width = None;
        self.client_height = None;
        self.bg_color = None;
        self.tooltip = None;
        self.cbg = CbgViewSnapshot::default();
        self.load_seq = self.load_seq.saturating_add(1);
        self.source_fingerprint = None;
        self.reload_parse_warnings.clear();
        self.source_revision = 0;
        self.dirty_sources.clear();
        crate::patch_apply::on_game_loaded(&game_dir);

        match RuntimeGame::load_with_options(&game_dir, save_dir, debug_mode, false, false, &mut self.warnings) {
            Ok(mut game) => {
                self.source_fingerprint = game.source_fingerprint(game.diag.warnings().to_vec()).ok();
                self.warnings.extend(game.diag.drain());
                let mut console = HeadlessConsole::new();
                console.set_record_output_events(false);
                self.tooltip = Some(console.tooltip().clone());
                if let Err(error) = self.macros.load_from_file(&macro_path, game.config.use_language) {
                    self.warnings.push(Warning { message: error.to_string(), position: None, level: emuera_core::WarningLevel::Warn });
                }
                if self.client_width.is_some() || self.client_height.is_some() {
                    use emuera_runtime::RuntimeConsole;
                    console.set_client_size(
                        self.client_width.unwrap_or(game.config.window_x),
                        self.client_height.unwrap_or(game.config.window_y),
                    );
                }
                let mut process = Process::new(game, Box::new(console));
                process.set_llm_ready(self.llm_enabled);
                process.set_comfyui_ready(self.comfyui_enabled);
                match process.begin_title() {
                    Ok(()) => {
                        self.process = Some(process);
                        self.continue_run();
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        self.get_session_state()
    }

    fn take_events(&mut self) -> Vec<FrontendEvent> {
        let Some(process) = self.process.as_mut() else { return Vec::new(); };
        let events = process.console_mut().take_frontend_events();
        for event in &events {
            match event {
                FrontendEvent::SetAnimeTimer(ms) => self.anime_timer_ms = *ms,
                FrontendEvent::SetBgColor(color) => self.bg_color = Some(*color),
                FrontendEvent::SetTooltipStyle(style) => self.tooltip = Some(style.clone()),
                FrontendEvent::UpdateCbg(cbg) => self.cbg = cbg.clone(),
                _ => {}
            }
        }
        events
    }

    fn batch_with_events(&mut self, events: Vec<FrontendEvent>, rejected: bool, error: Option<String>) -> StepBatch {
        let sent = self.warnings_sent.get().min(self.warnings.len());
        let warnings = self.warnings[sent..].to_vec();
        // A warning repeated every step would otherwise grow for the whole session (and every
        // snapshot clones the list). The frontend keeps only the newest 500 anyway.
        if self.warnings.len() > MAX_SESSION_WARNINGS + MAX_SESSION_WARNINGS / 4 {
            let cut = self.warnings.len() - MAX_SESSION_WARNINGS;
            self.warnings.drain(..cut);
        }
        self.warnings_sent.set(self.warnings.len());
        StepBatch {
            epoch: self.session_epoch, pending_async: self.pending_async_view(),
            ai_input_sensitive: self.choice_filter_input_sensitive(),
            warnings,
            events, pending_input: self.pending(), rejected, quit: self.quit, error,
            await_ms: self.await_until.map(|until| {
                let ms = until.saturating_duration_since(Instant::now()).as_nanos().div_ceil(1_000_000);
                ms.min(i64::MAX as u128) as i64
            }),
            step_limit_reached: matches!(self.outcome, Some(RunOutcome::StepLimitReached { .. })),
            anime_timer_ms: self.anime_timer_ms, asset_version: self.current_asset_version(), asset_base_url: ASSET_BASE_URL,
        }
    }

    fn batch(&mut self, rejected: bool, error: Option<String>) -> StepBatch {
        let events = self.take_events();
        self.batch_with_events(events, rejected, error)
    }

    pub fn continue_run(&mut self) -> StepBatch {
        if self.await_until.is_some_and(|until| until > Instant::now()) {
            return self.batch(false, self.error.clone());
        }
        let previous_await = self.await_until.take();
        let previous_outcome = self.outcome.clone();
        let previous_error = self.error.clone();
        if !self.quit && let Some(process) = self.process.as_mut() {
            let steps = process.total_steps();
            match process.run(self.step_budget) {
                Ok(outcome) => {
                    self.quit = outcome == RunOutcome::Quit;
                    if let RunOutcome::Await { ms } = outcome {
                        self.await_until = Instant::now().checked_add(Duration::from_millis(ms.max(0) as u64));
                    }
                    self.outcome = Some(outcome);
                    self.error = None;
                }
                Err(error) => {
                    self.error = Some(error.to_string());
                    self.outcome = None;
                }
            }
            self.warnings.extend(process.game_mut().diag.drain());
            if steps != process.total_steps() || previous_await != self.await_until
                || previous_outcome != self.outcome || previous_error != self.error
            {
                self.advance_epoch();
            }
        }
        if self.quit && self.process.as_ref().is_some_and(Process::restart_requested) {
            return self.reboot_batch();
        }
        self.batch(false, self.error.clone())
    }

    /// Reboots the game and describes the fresh screen as frontend events (`@REBOOT`,
    /// EM+EE `QUIT_AND_RESTART`).
    fn reboot_batch(&mut self) -> StepBatch {
        let snap = self.reboot_game();
        let mut events = reboot_stop_sound_events();
        events.extend([
            FrontendEvent::ClearDisplay,
            FrontendEvent::SetTitle(snap.title),
            FrontendEvent::SetBgColor(snap.bg_color),
            FrontendEvent::UpdateCbg(snap.cbg),
            FrontendEvent::SetAnimeTimer(snap.anime_timer_ms),
        ]);
        if let Some(tip) = snap.tooltip {
            events.push(FrontendEvent::SetTooltipStyle(tip));
        }
        if !snap.lines.is_empty() {
            events.push(FrontendEvent::PrintLines(snap.lines));
        }
        self.batch_with_events(events, false, snap.error)
    }

    fn submit(&mut self, response: InputResponse, mes_skip: bool) -> StepBatch {
        if self.pending().is_none() { return self.batch(true, None); }
        // `pending()` implies a process, but never panic on the IPC path if that ever changes.
        let Some(process) = self.process.as_mut() else { return self.batch(true, None); };
        if let Err(error) = process.submit_input(response) {
            return self.batch(true, Some(error.to_string()));
        }
        process.console_mut().set_messkip(mes_skip);
        self.advance_epoch();
        self.continue_run()
    }

    fn handle_system_command(&mut self, text: &str, request: &InputRequest) -> StepBatch {
        if request.timelimit >= 0 {
            return self.batch(false, Some("タイマー系命令の待ち時間中はコマンドを入力できません".into()));
        }
        if let Some(process) = self.process.as_mut() {
            process.console_mut().print(text);
            process.console_mut().new_line();
        }
        self.advance_epoch();
        let cmd = &text[1..];
        let trimmed = cmd.trim();
        if trimmed.eq_ignore_ascii_case("REBOOT") {
            return self.reboot_batch();
        }
        if trimmed.eq_ignore_ascii_case("OUTPUT") || trimmed.eq_ignore_ascii_case("OUTPUTLOG") {
            let err = self.storage_root().map(|r| r.join("emuera.log"))
                .and_then(|path| self.write_log_file(&path, false).map(|_| ())).err();
            return self.batch(false, err);
        }
        if trimmed.eq_ignore_ascii_case("QUIT") || trimmed.eq_ignore_ascii_case("EXIT") {
            self.quit = true;
            self.outcome = None;
            return self.batch(false, None);
        }
        if trimmed.eq_ignore_ascii_case("CONFIG") {
            return self.batch(false, None);
        }
        if trimmed.eq_ignore_ascii_case("DEBUG") {
            let err = (!self.debug_mode).then(|| "デバッグウインドウは-Debug引数付きで起動したときのみ使えます".to_string());
            return self.batch(false, err);
        }
        if !self.config().use_debug_command {
            return self.batch(false, Some("デバッグコマンドを使用できない設定になっています".into()));
        }
        let err = self.execute_debug(cmd, false).err();
        self.batch(false, err)
    }

    pub fn submit_text_input(&mut self, text: String, mes_skip: bool, by_mouse: bool) -> StepBatch {
        let Some(first_request) = self.pending() else { return self.batch(true, None); };
        // H4 / v20 parity: @ system commands only run for keyboard input, length > 1, non-OneInput.
        if !by_mouse && text.starts_with('@') && text.chars().count() > 1 && !first_request.one_input {
            return self.handle_system_command(&text, &first_request);
        }
        if !by_mouse && first_request.input_type == InputType::Void {
            return self.batch(false, None);
        }

        let cfg = self.config();
        let pieces: Vec<String> = if by_mouse {
            vec![text]
        } else {
            let expanded = if text.contains('(') { parse_input_str(&text) } else { text };
            split_macro_pieces(&expanded)
        };

        let mut all_events = Vec::new();
        for piece_raw in pieces {
            let Some(request) = self.pending() else { break; };
            if request.input_type == InputType::Void {
                break;
            }
            let has_skip_esc = !by_mouse && piece_raw.contains("\\e");
            let mut piece = if has_skip_esc { piece_raw.replace("\\e", "") } else { piece_raw };
            if request.one_input && (!cfg.allow_long_input_by_mouse || !by_mouse) {
                piece = piece.chars().take(1).collect();
            }
            let piece_skip = (mes_skip || has_skip_esc) && !request.stop_messkip;
            let response = match parse_single_response(&request, piece) {
                Ok(resp) => resp,
                Err(err_msg) => return self.batch_with_events(all_events, true, Some(err_msg)),
            };
            let mut batch = self.submit(response, piece_skip);
            all_events.append(&mut batch.events);
            if batch.rejected || batch.error.is_some() || batch.quit || batch.await_ms.is_some() {
                return self.batch_with_events(all_events, batch.rejected, batch.error);
            }
            if piece_skip {
                for _ in 0..256 {
                    let Some(next) = self.pending() else { break; };
                    if next.need_value || next.stop_messkip {
                        break;
                    }
                    let resp = if next.input_type == InputType::AnyKey { InputResponse::AnyKey } else { InputResponse::Enter };
                    let mut next_batch = self.submit(resp, true);
                    all_events.append(&mut next_batch.events);
                    if next_batch.rejected || next_batch.error.is_some() || next_batch.quit || next_batch.await_ms.is_some() {
                        return self.batch_with_events(all_events, next_batch.rejected, next_batch.error);
                    }
                }
            }
            if self.pending().is_none() {
                break;
            }
        }
        self.batch_with_events(all_events, false, self.error.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_primitive_input(
        &mut self,
        kind: i64,
        key_or_button: i64,
        modifiers: Option<i64>,
        x: Option<i64>,
        y: Option<i64>,
        button_int: Option<i64>,
        button_str: Option<String>,
    ) -> StepBatch {
        let (_w, height) = self.effective_client_size();
        let px = x.unwrap_or(i64::from(self.mouse_pos.0));
        let py_top = y.unwrap_or(i64::from(self.mouse_pos.1));
        let py_bottom = py_top - i64::from(height);
        let response = match kind {
            1 => {
                let cbg_hit = self.process.as_ref().map_or(-1, |p| p.cbg_hit_test(px as i32, py_top as i32, height));
                let (result5, results) = match (button_int, button_str) {
                    (Some(v), _) => (v, None),
                    (None, Some(s)) => (0, Some(s)),
                    (None, None) => (0, None),
                };
                InputResponse::MouseKey {
                    result0: 1, result1: key_or_button, result2: px, result3: py_bottom, result4: i64::from(cbg_hit), result5, results,
                }
            }
            2 => InputResponse::MouseKey {
                result0: 2, result1: key_or_button, result2: px, result3: py_bottom, result4: 0, result5: 0, results: None,
            },
            3 => InputResponse::MouseKey {
                result0: 3, result1: key_or_button, result2: key_or_button | modifiers.unwrap_or(0), result3: 0, result4: 0, result5: 0, results: None,
            },
            _ => return self.batch(true, Some("不正なプリミティブ入力種別です。".into())),
        };
        self.submit(response, false)
    }

    pub fn submit_timeout(&mut self, request_id: u64) -> StepBatch {
        if self.pending().is_none_or(|request| request.id != request_id || request.timelimit < 0) {
            return self.batch(true, None);
        }
        self.submit(InputResponse::Timeout, false)
    }

    pub fn goto_title(&mut self) -> SessionSnapshot {
        if let Some(process) = self.process.as_mut() {
            process.goto_title();
            self.advance_epoch();
            self.await_until = None;
            self.quit = false;
            self.continue_run();
        }
        self.get_session_state()
    }

    pub fn reboot_game(&mut self) -> SessionSnapshot {
        match self.game_dir.clone() {
            Some(dir) => self.load_game(dir, self.save_dir.clone(), self.debug_mode),
            None => self.get_session_state(),
        }
    }

    /// Differential reload with automatic fallback; see [`Self::reload_erb_with`].
    pub fn reload_erb(&mut self) -> SessionSnapshot { self.reload_erb_with(ReloadErbMode::Differential).snapshot }

    pub fn update_host_input(&mut self, input: HostInput) -> HostState {
        if let Some(width) = input.client_width { self.client_width = Some(width); }
        if let Some(height) = input.client_height { self.client_height = Some(height); }
        if let Some(mx) = input.mouse_x { self.mouse_pos.0 = mx; }
        if let Some(my) = input.mouse_y { self.mouse_pos.1 = my; }
        let (width, height) = self.effective_client_size();
        let Some(process) = self.process.as_mut() else { return HostState { cbg_hit: -1 }; };
        let (mx, my_top) = self.mouse_pos;
        let console = process.console_mut();
        // H2: C# GetMousePosition subtracts ClientHeight (bottom-left MOUSEY <= 0).
        console.set_mouse_pos(mx, my_top - height);
        console.set_client_size(width, height);
        if let Some(active) = input.is_active { console.set_active(active); }
        if let Some(skip) = input.mes_skip { console.set_messkip(skip); }
        if let Some(text) = input.text_box { console.set_text_box_from_host(text); }
        if let Some(text) = input.hovered_button { console.set_hovered_button(text); }
        if let (Some(vk), Some(down)) = (input.vk, input.key_down) { console.set_key_state(vk, down); }
        HostState { cbg_hit: process.cbg_hit_test(mx, my_top, height) }
    }

    pub fn get_config(&self) -> ConfigState {
        let config = self.config();
        let mut fixed_keys: Vec<_> = config.fixed_items.iter().map(|code| code.code_name().into()).collect();
        fixed_keys.sort();
        ConfigState { config, fixed_keys, defaults: Config::default() }
    }

    pub fn save_config(&mut self, config: Config, reboot: bool) -> SessionResult<SessionSnapshot> {
        let root = self.storage_root()?.to_path_buf();
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let path = root.join("emuera.config");
        let process = self.process.as_mut().ok_or("No game loaded")?;
        let previous = process.game().config.clone();
        process.apply_config_live(config);
        if let Err(error) = process.game().config.save_to_file(&path) {
            process.apply_config_live(previous);
            return Err(error.to_string());
        }
        self.advance_epoch();
        self.bg_color = None;
        self.take_events();
        Ok(if reboot { self.reboot_game() } else { self.get_session_state() })
    }

    pub fn get_macros(&self) -> MacroState {
        MacroState { groups: self.macros.groups().to_vec(), macros: self.macros.macros_by_group() }
    }

    pub fn set_macro(&mut self, group: usize, fkey: usize, text: &str) -> SessionResult<MacroState> {
        if group >= MAX_GROUP || fkey >= MAX_FKEY || text.contains(['\r', '\n']) { return Err("Invalid macro".into()); }
        let root = self.storage_root()?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let mut macros = self.macros.clone();
        macros.set_macro(fkey, group, text);
        macros.save_to_file(&root.join("macro.txt"), self.config().use_language).map_err(|e| e.to_string())?;
        self.macros = macros;
        Ok(self.get_macros())
    }

    pub fn load_watch_list(&self) -> SessionResult<Vec<String>> {
        match fs::read(self.storage_root()?.join("debug/watchlist.csv")) {
            Ok(bytes) => Ok(decode_era_bytes(&bytes, self.config().use_language).lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save_watch_list(&self, exprs: &[String]) -> SessionResult<()> {
        if exprs.iter().any(|expr| expr.contains(['\r', '\n'])) { return Err("Invalid watch expression".into()); }
        let dir = self.storage_root()?.join("debug");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut content = exprs.join("\r\n");
        if !content.is_empty() {
            content.push_str("\r\n");
        }
        fs::write(dir.join("watchlist.csv"), encode_era_str(&content, false, self.config().use_language)).map_err(|e| e.to_string())
    }

    pub fn get_debug_state(&mut self, watch_exprs: Vec<String>) -> DebugState {
        let mut state = DebugState { enabled: false, trace: String::new(), console_log: String::new(), watches: Vec::new() };
        if let Some(process) = self.process.as_mut().filter(|_| self.debug_mode) {
            state.enabled = true;
            state.trace = process.debug_trace_text();
            state.console_log = process.console().debug_console_log();
            state.watches = watch_exprs.into_iter().map(|expr| {
                let value = process.eval_debug_expr(&expr).unwrap_or_else(|e| e.to_string());
                Watch { expr, value }
            }).collect();
        }
        state
    }

    fn execute_debug(&mut self, command: &str, debug_console: bool) -> SessionResult<Option<String>> {
        self.advance_epoch();
        let process = self.process.as_mut().ok_or("No game loaded")?;
        process.run_debug_command(command, debug_console).map_err(|e| e.to_string())
    }

    pub fn run_debug_command(&mut self, command: &str, output_debug_console: bool) -> DebugResponse {
        let result = if self.debug_mode || self.config().use_debug_command {
            self.execute_debug(command.strip_prefix('@').unwrap_or(command), output_debug_console)
        } else { Err("Debug commands are disabled".into()) };
        DebugResponse {
            ok: result.is_ok(), message: result.unwrap_or_else(Some), events: self.take_events(),
            debug_console_log: self.process.as_ref().map(|p| p.console().debug_console_log()).unwrap_or_default(),
        }
    }

    pub fn get_plain_log(&self) -> String {
        self.process.as_ref().map(|p| p.console().plain_log_text()).unwrap_or_default()
    }

    fn write_log_file(&self, path: &Path, hide_info: bool) -> SessionResult<SavedLog> {
        let process = self.process.as_ref().ok_or("No game loaded")?;
        if !process.output_log(path, hide_info).map_err(|e| e.to_string())? {
            return Err("No log was written".into());
        }
        Ok(SavedLog { saved_path: path.to_owned() })
    }

    pub fn output_log(&self, hide_info: bool) -> SessionResult<SavedLog> {
        let root = self.storage_root()?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        self.write_log_file(&root.join(log_filename(SystemTime::now())), hide_info)
    }
}

fn parse_single_response(request: &InputRequest, text: String) -> SessionResult<InputResponse> {
    let parsed = text.trim().parse::<i64>();
    Ok(match request.input_type {
        InputType::EnterKey | InputType::Void => InputResponse::Enter,
        InputType::AnyKey => InputResponse::AnyKey,
        InputType::IntValue | InputType::IntButton => match parsed {
            Ok(value) => InputResponse::Int(value),
            Err(_) if text.trim().is_empty() && request.has_def_value => InputResponse::Int(request.def_int_value),
            Err(_) => return Err("整数を入力してください。".into()),
        },
        InputType::StrValue | InputType::StrButton => InputResponse::Str(text),
        InputType::AnyValue => parsed.map(InputResponse::Int).unwrap_or(InputResponse::Str(text)),
        InputType::PrimitiveMouseKey => return Err("プリミティブ入力待ちです。".into()),
    })
}

fn split_macro_pieces(input: &str) -> Vec<String> {
    // C# EmueraConsole.cs:740 spliter = { "\\n", "\r\n", "\n", "\r" }
    let mut out = Vec::new();
    let mut rest = input;
    loop {
        let next = ["\\n", "\r\n", "\n", "\r"]
            .into_iter()
            .filter_map(|sep| rest.find(sep).map(|idx| (idx, sep.len())))
            .min_by_key(|&(idx, _)| idx);
        match next {
            Some((idx, len)) => {
                out.push(rest[..idx].to_owned());
                rest = &rest[idx + len..];
            }
            None => {
                out.push(rest.to_owned());
                return out;
            }
        }
    }
}

const MAX_MACRO_NEST_DEPTH: usize = 32;
const MAX_MACRO_OUTPUT_BYTES: usize = 1024 * 1024;

fn push_bounded_char(sb: &mut String, ch: char, remaining: &mut usize) -> bool {
    let len = ch.len_utf8();
    if len > *remaining {
        *remaining = 0;
        return false;
    }
    *remaining -= len;
    sb.push(ch);
    true
}

fn push_bounded_str(sb: &mut String, text: &str, remaining: &mut usize) -> bool {
    if text.len() > *remaining {
        *remaining = 0;
        return false;
    }
    *remaining -= text.len();
    sb.push_str(text);
    true
}

fn parse_input_str(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut pos = 0usize;
    let mut remaining = MAX_MACRO_OUTPUT_BYTES;
    parse_input_inner(&chars, &mut pos, false, 0, &mut remaining)
}

fn parse_input_inner(
    chars: &[char],
    pos: &mut usize,
    is_nest: bool,
    depth: usize,
    remaining: &mut usize,
) -> String {
    let mut sb = String::new();
    let mut has_ret = false;
    while *pos < chars.len() && *remaining > 0 && (!is_nest || chars[*pos] != ')') {
        match chars[*pos] {
            '(' => {
                if depth >= MAX_MACRO_NEST_DEPTH {
                    if !push_bounded_char(&mut sb, '(', remaining) {
                        break;
                    }
                    *pos += 1;
                    continue;
                }
                *pos += 1;
                // `inner`'s bytes were already charged against `remaining` while it was built, so
                // moving one copy up a level is free; only extra repeat copies cost budget.
                let inner = parse_input_inner(chars, pos, true, depth + 1, remaining);
                if *pos < chars.len() && chars[*pos] == ')' {
                    *pos += 1; // consume ')'
                    if *pos < chars.len() && chars[*pos] == '*' {
                        *pos += 1;
                        let start = *pos;
                        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
                            *pos += 1;
                        }
                        let count = (*pos > start)
                            .then(|| chars[start..*pos].iter().collect::<String>().parse::<usize>().ok())
                            .flatten()
                            .map_or(0, |count| count.min(1000));
                        if count == 0 {
                            // Dropped: refund the bytes charged for it.
                            *remaining += inner.len();
                        } else {
                            sb.push_str(&inner);
                            for _ in 1..count {
                                if !push_bounded_str(&mut sb, &inner, remaining) {
                                    break;
                                }
                            }
                        }
                    } else {
                        sb.push_str(&inner);
                    }
                    continue;
                }
                sb.push_str(&inner);
                break;
            }
            '\\' => {
                *pos += 1;
                if *pos >= chars.len() {
                    break;
                }
                match chars[*pos] {
                    'n' => {
                        if !has_ret {
                            if !push_bounded_char(&mut sb, '\n', remaining) {
                                break;
                            }
                        } else {
                            has_ret = false;
                        }
                    }
                    'r' => {
                        if !push_bounded_char(&mut sb, '\r', remaining) {
                            break;
                        }
                    }
                    'e' => {
                        if !push_bounded_str(&mut sb, "\\e\n", remaining) {
                            break;
                        }
                        has_ret = true;
                    }
                    '\n' => {}
                    other => {
                        if !push_bounded_char(&mut sb, other, remaining) {
                            break;
                        }
                    }
                }
                *pos += 1;
            }
            other => {
                if !push_bounded_char(&mut sb, other, remaining) {
                    break;
                }
                *pos += 1;
            }
        }
    }
    sb
}

pub struct AssetResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    pub body: Vec<u8>,
}

pub fn handle_emuera_asset_request(session: &mut AppSession, path: &str, now_ms: u64) -> AssetResponse {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let mut versions = query.split('&').filter_map(|field| field.strip_prefix("v="));
    let current = versions.next().and_then(|v| v.parse::<u64>().ok()) == Some(session.current_asset_version())
        && versions.next().is_none();
    // EM+EE sound files: `/sound/<name>` from the game's `sound/` folder (no sub-folders or `..`).
    // Only recognized audio extensions are served; the `sound/` folder itself must be a real
    // directory inside the game folder (not a symlink/junction), and so must every file.
    if let Some(name) = path.strip_prefix("/sound/") {
        let file = decode_sprite_name(name).and_then(|name| {
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.contains(['\\', '/', ':', '\0'])
            {
                return None;
            }
            let content_type = sound_content_type(&name)?;
            let game_dir = session.game_dir.as_ref()?;
            let canonical_game = fs::canonicalize(game_dir).ok()?;
            let dir = emuera_core::ci_join(game_dir, "sound");
            let dir_meta = fs::symlink_metadata(&dir).ok()?;
            if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
                return None;
            }
            let canonical_dir = fs::canonicalize(&dir).ok()?;
            if !canonical_dir.starts_with(&canonical_game) {
                return None;
            }
            let candidate = dir.join(&name);
            let meta = fs::symlink_metadata(&candidate).ok()?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return None;
            }
            let canonical_file = fs::canonicalize(&candidate).ok()?;
            canonical_file.starts_with(&canonical_dir).then_some((canonical_file, content_type))
        });
        return match file.and_then(|(p, content_type)| fs::read(p).ok().map(|body| (body, content_type))) {
            Some((body, content_type)) => AssetResponse { status: 200, content_type, cache_control: "max-age=3600", body },
            None => AssetResponse { status: 404, content_type: "text/plain", cache_control: "no-store", body: b"Not Found".to_vec() },
        };
    }
    let png = session.process_mut().and_then(|process| {
        if let Some(name) = path.strip_prefix("/sprite/") {
            let name = decode_sprite_name(name)?;
            process.contents_mut().render_sprite_asset(&name, now_ms)
        } else {
            let id = path.strip_prefix("/graphics/")?.parse().ok()?;
            Some((process.contents().render_graphics_png(id)?, "image/png", false))
        }
    });
    match png {
        Some((body, content_type, is_static)) => AssetResponse { status: 200, content_type,
            cache_control: if current && is_static { "private, max-age=31536000, immutable" } else { "no-store" }, body },
        None => AssetResponse { status: 404, content_type: "text/plain", cache_control: "no-store", body: b"Not Found".to_vec() },
    }
}

/// MIME type for a `/sound/` asset, or `None` for anything that is not a recognized audio file
/// (so `.sav`, `.txt`, `.json`, ... in `sound/` are never served).
fn sound_content_type(name: &str) -> Option<&'static str> {
    let (_, ext) = name.rsplit_once('.')?;
    Some(match ext.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "webm" => "audio/webm",
        "mid" | "midi" => "audio/midi",
        "wma" => "audio/x-ms-wma",
        "aif" | "aiff" => "audio/aiff",
        _ => return None,
    })
}

fn decode_sprite_name(name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') { return None; }
    let mut bytes = name.bytes();
    let mut decoded = Vec::with_capacity(name.len());
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else { byte };
        decoded.push(byte);
    }
    String::from_utf8(decoded).ok()
}

fn log_filename(now: SystemTime) -> String {
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let days = seconds / 86_400;
    // Gregorian leap years repeat every 400 years.
    let mut year = 1970 + (days / 146_097) * 400;
    let mut day = days % 146_097;
    let leap = |year: u64| year.is_multiple_of(4)
        && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    while day >= 365 + u64::from(leap(year)) {
        day -= 365 + u64::from(leap(year));
        year += 1;
    }
    let months = [31, 28 + u64::from(leap(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 1;
    for days_in_month in months {
        if day < days_in_month {
            break;
        }
        day -= days_in_month;
        month += 1;
    }
    let date = day + 1;
    let hour = seconds / 3600 % 24;
    let minute = seconds / 60 % 60;
    let second = seconds % 60;
    format!("{year:04}{month:02}{date:02}-{hour:02}{minute:02}{second:02}.log")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticContextSnapshot {
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub resolved_file: Option<String>,
    pub excerpt_start_line: usize,
    pub source_excerpt: String,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharaBriefSnapshot {
    pub name: String,
    pub callname: String,
    pub attributes: Vec<String>,
    /// `player` (MASTER), `target` (TARGET), `companion` (other TARGET:1.. entries),
    /// `assistant` (ASSI), or `other` (filler, not known to be in the scene).
    #[serde(default)]
    pub role: String,
    /// Non-zero TALENT names only (the visual-trait candidates among `attributes`).
    #[serde(default)]
    pub talents: Vec<String>,
    /// The game's own image tags: a CSTR named 画像タグ / 外見タグ / IMAGE_TAGS / APPEARANCE.
    #[serde(default)]
    pub image_tags: String,
}

/// CSTR names a game can define to give a character fixed image-generation tags.
pub const IMAGE_TAG_CSTR_NAMES: [&str; 5] = ["画像タグ", "外見タグ", "外見", "IMAGE_TAGS", "APPEARANCE"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisibleButtonSnapshot {
    pub label: String,
    pub value: String,
    pub is_integer: bool,
    pub tooltip: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerContextSnapshot {
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub plain_tail: String,
    /// The newest story lines only: menus of buttons, separators, gauges and blank lines removed.
    #[serde(default)]
    pub scene_tail: String,
    /// The newest line that lists bracketed items (e.g. `[冠] [単] [袴]`), often worn clothing.
    #[serde(default)]
    pub outfit_hint: String,
    pub total_lines: usize,
    pub characters: Vec<CharaBriefSnapshot>,
    pub buttons: Vec<VisibleButtonSnapshot>,
    pub pending_input: Option<InputRequest>,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnDeltaSnapshot {
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub new_lines_text: String,
    pub since_line: usize,
    pub total_lines: usize,
    pub glossary_names: Vec<String>,
    pub pending_input: Option<InputRequest>,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebugMetadataSnapshot {
    pub loaded: bool,
    pub debug_mode: bool,
    pub title: String,
    pub trace: String,
    pub var_defs: Vec<String>,
    pub chara_count: usize,
    pub has_target: bool,
    pub has_master: bool,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DryRunExprResult {
    pub expr: String,
    pub safe: bool,
    pub ok: bool,
    pub value_or_error: String,
}

const SCENE_MAX_LINES: usize = 24;
const SCENE_MAX_CHARS: usize = 2400;
/// How far back (logical lines) to look for story text and an outfit line.
const SCENE_SCAN_LINES: usize = 400;

/// One logical console line split into all text and the part outside buttons.
struct SceneLine {
    text: String,
    plain: String,
    has_button: bool,
}

/// Story text and outfit hint from the newest display lines (see `PlayerContextSnapshot`).
fn scene_text(display: &[DisplayLine]) -> (String, String) {
    let mut lines: Vec<SceneLine> = Vec::new();
    let mut current: Option<SceneLine> = None;
    for line in display.iter().rev() {
        let mut part = SceneLine { text: String::new(), plain: String::new(), has_button: false };
        for button in &line.buttons {
            let text = button.to_plain_text();
            if button.is_button { part.has_button = true; } else { part.plain.push_str(&text); }
            part.text.push_str(&text);
        }
        // Walking backwards: continuations come before the logical line that starts them.
        let merged = match current.take() {
            Some(rest) => SceneLine {
                text: part.text + &rest.text, plain: part.plain + &rest.plain, has_button: part.has_button || rest.has_button,
            },
            None => part,
        };
        if line.is_logical_line {
            lines.push(merged);
            if lines.len() >= SCENE_SCAN_LINES { break; }
        } else {
            current = Some(merged);
        }
    }
    lines.reverse();
    scene_text_from(&lines)
}

fn scene_text_from(lines: &[SceneLine]) -> (String, String) {
    let mut picked: Vec<String> = Vec::new();
    let mut chars = 0;
    let mut outfit = String::new();
    for line in lines.iter().rev() {
        let text = strip_html_tags(&line.text);
        let text = text.trim();
        if outfit.is_empty() && !line.has_button && is_outfit_line(text) {
            outfit = text.split_whitespace().collect::<Vec<_>>().join(" ");
            continue;
        }
        if picked.len() >= SCENE_MAX_LINES || chars >= SCENE_MAX_CHARS || !is_story_line(text, line) {
            continue;
        }
        chars += text.chars().count();
        picked.push(text.to_owned());
    }
    picked.reverse();
    (picked.join("\n"), outfit)
}

fn strip_html_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Whether a line carries story text rather than UI: not blank, not a rule line, not a gauge,
/// and not a menu whose text is all buttons (`搾乳[ 6]  胸愛撫[ 8]`, `[0] NEW GAME`).
fn is_story_line(text: &str, line: &SceneLine) -> bool {
    if text.is_empty() {
        return false;
    }
    let meaningful = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    if meaningful(text) == 0 {
        return false; // ----- / ===== / 　
    }
    const GAUGE: [char; 12] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█', '▋', '▌', '■', '□'];
    if text.chars().filter(|c| GAUGE.contains(c)).count() >= 4 {
        return false;
    }
    if line.has_button && meaningful(&strip_html_tags(&line.plain)) < 4 {
        return false;
    }
    // Button lists printed as plain text (`調教終了[999]`, `搾乳[  6]  胸愛撫[ 8]`): numbered
    // brackets with no sentence punctuation around them.
    let (rest, numbered) = strip_numbered_brackets(text);
    !(numbered > 0 && !rest.chars().any(|c| "。、！？…「」『』!?".contains(c)))
}

/// Removes `[ 12]` / `[-1]` style button numbers; returns the rest and how many were removed.
fn strip_numbered_brackets(text: &str) -> (String, usize) {
    let mut rest = String::with_capacity(text.len());
    let mut count = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '[' && let Some(len) = text[i + 1..].find(']') {
            let inner = text[i + 1..i + 1 + len].trim();
            let inner = inner.strip_prefix('-').unwrap_or(inner);
            if !inner.is_empty() && inner.chars().all(|d| d.is_ascii_digit()) {
                count += 1;
                while chars.peek().is_some_and(|&(j, _)| j <= i + 1 + len) { chars.next(); }
                continue;
            }
        }
        rest.push(c);
    }
    (rest, count)
}

/// `[冠] [単] [袴]`: two or more bracketed non-numeric items and nothing else.
fn is_outfit_line(text: &str) -> bool {
    let items: Vec<&str> = text.split_whitespace().collect();
    items.len() >= 2 && items.iter().all(|item| {
        let inner = item.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
            .or_else(|| item.strip_prefix('［').and_then(|s| s.strip_suffix('］')));
        inner.is_some_and(|s| !s.is_empty() && !s.trim().chars().all(|c| c.is_ascii_digit() || c == ' '))
    })
}

fn logical_lines(log: &str) -> Vec<&str> {
    if log.is_empty() { Vec::new() } else { log.split('\n').collect() }
}

fn active_character(index: i64, count: usize) -> Option<usize> {
    usize::try_from(index).ok().filter(|&index| index < count)
}

/// Characters for the AI context with their scene role, main subject first: TARGET, the rest
/// of the TARGET list (eraTW-style games keep everyone in the room in TARGET:1..), ASSI, MASTER.
/// A TARGET equal to MASTER means "no target". Up to 6 role-bearing characters; when fewer than
/// 4, the lowest-numbered characters fill in as `other` so non-training games still get names.
fn scene_roles(vars: &emuera_data::VariableData) -> Vec<(usize, &'static str)> {
    let count = vars.characters.len();
    let master = active_character(vars.master(), count);
    let targets = &vars.data_integer_array[VariableCode::TARGET.slot_index()];
    let mut out: Vec<(usize, &'static str)> = Vec::new();
    let push = |out: &mut Vec<(usize, &'static str)>, index: Option<usize>, role| {
        if let Some(index) = index && !out.iter().any(|(i, _)| *i == index) && out.len() < 6 {
            out.push((index, role));
        }
    };
    let main = active_character(vars.target(), count).filter(|&t| Some(t) != master);
    push(&mut out, main, "target");
    for &t in targets.iter().skip(1).take_while(|&&t| t > 0) {
        let index = active_character(t, count).filter(|&t| Some(t) != master);
        push(&mut out, index, if main.is_some() { "companion" } else { "target" });
    }
    push(&mut out, active_character(vars.assi(), count).filter(|&a| Some(a) != master), "assistant");
    push(&mut out, master, "player");
    for index in 0..count.min(4) {
        if out.len() >= 4 { break; }
        push(&mut out, Some(index), "other");
    }
    out
}

pub fn validate_readonly_debug_expr(expr: &str) -> Result<(), String> {
    let expr = expr.trim();
    let unsafe_expr = || "Expected a read-only debug expression".to_owned();
    if expr.is_empty() || expr.len() > 256 || expr.contains(['\r', '\n', ';', '@', '#', '{', '}', '$']) {
        return Err(unsafe_expr());
    }
    let mut chars = expr.chars().peekable();
    let mut quoted = false;
    let mut last = None;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '\\' => { chars.next(); }
                '"' => { quoted = false; last = Some('"'); }
                _ => {}
            }
            continue;
        }
        match (c, chars.peek().copied()) {
            ('"', _) => quoted = true,
            ('+' | '-', Some(next)) if c == next => return Err(unsafe_expr()),
            ('=' | '!' | '<' | '>', Some('=')) => {
                if matches!((last, c), (Some('<'), '<') | (Some('>'), '>')) {
                    return Err(unsafe_expr());
                }
                chars.next();
            }
            ('=' | '\\', _) => return Err(unsafe_expr()),
            ('(', _) if last.is_some_and(|prev: char| prev.is_alphanumeric() || prev == '_') => {
                return Err(unsafe_expr());
            }
            _ => {}
        }
        if !c.is_whitespace() {
            last = Some(c);
        }
    }
    if quoted || expr.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word.eq_ignore_ascii_case("RAND")) {
        return Err(unsafe_expr());
    }
    Ok(())
}

pub fn validate_readonly_debug_expr_with_idents(expr: &str, idents: &IdentifierDictionary) -> Result<(), String> {
    use emuera_core::{LexEndWith, LexAnalyzeFlag, LexOptions, LexicalAnalyzer, StringStream, Word, lexer::NoMacros};
    validate_readonly_debug_expr(expr)?;
    let words = LexicalAnalyzer::analyse(
        &mut StringStream::new(expr.trim()), LexEndWith::EoL, LexAnalyzeFlag::NONE,
        &LexOptions::default(), &NoMacros, None,
    ).map_err(|e| e.to_string())?;
    for entry in words.collection {
        if let Word::Identifier(name) = entry.word
            && matches!(idents.get_defined_name_type(&name), Some(DefinedNameType::UserMacro | DefinedNameType::UserMethod))
        {
            return Err("Expected a read-only debug expression without macros or user methods".into());
        }
    }
    Ok(())
}

impl AppSession {
    pub fn session_epoch(&self) -> u64 { self.session_epoch }

    pub fn variant_context(&self) -> (u64, Option<PathBuf>, String) {
        (self.session_epoch, self.game_dir.clone(), self.window_title())
    }

    pub fn is_loaded(&self) -> bool {
        self.process.is_some()
    }

    /// Names in the loaded game's character CSVs (chara*.csv), sorted by character number (`no`),
    /// without the player template (No 0) and duplicates. Empty when no game is loaded.
    pub fn character_template_names(&self) -> Vec<String> {
        let Some(process) = &self.process else { return Vec::new() };
        let mut templates: Vec<_> = process.game().constant.character_templates.iter().collect();
        templates.sort_by_key(|template| template.no);
        let mut names: Vec<String> = Vec::new();
        for template in templates {
            let Some(name) = template.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) else { continue };
            if template.no != 0 && !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        }
        names
    }

    fn advance_epoch(&mut self) {
        self.session_epoch = self.session_epoch.saturating_add(1);
    }

    pub fn snapshot_diagnostic_context(&self, position: Option<&ScriptPosition>, radius: usize) -> DiagnosticContextSnapshot {
        let mut snapshot = DiagnosticContextSnapshot {
            game_dir: self.game_dir.clone(), title: self.window_title(), epoch: self.session_epoch,
            resolved_file: None, excerpt_start_line: 0, source_excerpt: String::new(),
        };
        let Some(pos) = position else { return snapshot };
        let Some((relative, decoded)) = self.read_game_source_file(&pos.filename) else { return snapshot };
        let line = pos.line_no.max(1) as usize;
        let start = line.saturating_sub(radius).max(1);
        let end = line.saturating_add(radius);
        snapshot.resolved_file = Some(relative);
        snapshot.excerpt_start_line = start;
        snapshot.source_excerpt = decoded.lines().enumerate().skip(start - 1).take(end - start + 1)
            .map(|(index, text)| format!("{}: {text}", index + 1)).collect::<Vec<_>>().join("\n");
        snapshot
    }

    /// Resolves a diagnostic filename and reads a source file inside the current game.
    pub fn read_game_source_file(&self, relative: &str) -> Option<(String, String)> {
        let root = self.game_dir.as_ref()?.canonicalize().ok()?;
        if relative.split(['/', '\\']).any(|part| part == "..") {
            return None;
        }
        let rel = Path::new(relative);
        for subdir in ["", "erb", "csv"] {
            let Ok(path) = emuera_core::ci_join(&root, subdir).join(rel).canonicalize() else { continue };
            let Ok(relative) = path.strip_prefix(&root) else { continue };
            if !path.is_file() || !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext|
                ["erb", "erh", "csv", "txt"].iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
            {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else { continue };
            let language = self.process.as_ref().map_or_else(|| Config::default().use_language, |p| p.game().config.use_language);
            return Some((relative.to_string_lossy().into_owned(), decode_era_bytes(&bytes, language)));
        }
        None
    }

    pub fn analyze_diagnostic(&self, _level: &str, message: &str, position: Option<&ScriptPosition>) -> crate::diag_analysis::DiagnosticAnalysis {
        crate::diag_analysis::analyze(
            message, position, self.game_dir.as_deref(), self.process.as_ref().map(Process::game),
            |file| self.read_game_source_file(file),
        )
    }

    pub fn choice_filter_input_sensitive(&self) -> bool {
        use emuera_runtime::PendingScriptInput;
        self.process.as_ref().is_some_and(|process| {
            matches!(process.state().pending_input_kind, Some(
                PendingScriptInput::TInputInt { .. } | PendingScriptInput::TInputStr { .. } | PendingScriptInput::MouseKey
            )) || process.pending_input().is_some_and(|pending| {
                pending.timelimit != -1 || matches!(pending.input_type,
                    InputType::PrimitiveMouseKey | InputType::EnterKey | InputType::AnyKey | InputType::Void)
            })
        })
    }

    pub fn snapshot_player_context(&self, tail_lines: usize, max_chars: usize) -> PlayerContextSnapshot {
        let log = self.get_plain_log();
        let lines = logical_lines(&log);
        let mut plain_tail = lines[lines.len().saturating_sub(tail_lines)..].join("\n");
        if let Some((offset, c)) = plain_tail.char_indices().rev().nth(max_chars) {
            plain_tail.drain(..offset + c.len_utf8());
        }
        let mut characters = Vec::new();
        let mut buttons = Vec::new();
        let (mut scene_tail, mut outfit_hint) = (String::new(), String::new());
        if let Some(process) = &self.process {
            (scene_tail, outfit_hint) = scene_text(process.console().display_lines());
            let game = process.game();
            let vars = &game.var_data;
            let image_tag_slots: Vec<usize> = game.constant.csv_name_list(CsvNameTable::Cstr).iter().enumerate()
                .filter(|(_, name)| name.as_deref().is_some_and(|n| IMAGE_TAG_CSTR_NAMES.iter().any(|k| n.eq_ignore_ascii_case(k))))
                .map(|(i, _)| i).collect();
            for (index, role) in scene_roles(vars) {
                let chara = &vars.characters[index];
                let mut attributes = Vec::new();
                let mut talents = Vec::new();
                for (code, table) in [
                    (VariableCode::TALENT, CsvNameTable::Talent), (VariableCode::ABL, CsvNameTable::Abl),
                    (VariableCode::MARK, CsvNameTable::Mark), (VariableCode::BASE, CsvNameTable::Base),
                ] {
                    for (value, name) in chara.data_integer_array[code.slot_index()].iter().zip(game.constant.csv_name_list(table)) {
                        if *value != 0 && let Some(name) = name {
                            attributes.push(name.clone());
                            if code == VariableCode::TALENT { talents.push(name.clone()); }
                        }
                    }
                }
                let cstr = chara.data_string_array.get(VariableCode::CSTR.slot_index());
                let image_tags = image_tag_slots.iter()
                    .filter_map(|&slot| cstr.and_then(|v| v.get(slot)).and_then(|s| s.as_deref()))
                    .map(str::trim).find(|s| !s.is_empty()).unwrap_or_default().to_owned();
                characters.push(CharaBriefSnapshot {
                    name: chara.name().into(), callname: chara.callname().into(), attributes,
                    role: role.into(), talents, image_tags,
                });
            }
            let display = process.console().display_lines();
            let last_gen = process.console().last_button_generation();
            buttons = display[display.len().saturating_sub(tail_lines)..].iter()
                .flat_map(|line| &line.buttons).filter(|button| button.is_button && button.generation == last_gen)
                .map(|button| VisibleButtonSnapshot {
                    label: button.to_plain_text(),
                    value: if button.is_integer { button.input_int.to_string() } else { button.input_str.clone().unwrap_or_default() },
                    is_integer: button.is_integer, tooltip: button.title.clone(),
                }).collect();
        }
        PlayerContextSnapshot {
            loaded: self.process.is_some(), game_dir: self.game_dir.clone(), title: self.window_title(),
            plain_tail, scene_tail, outfit_hint, total_lines: lines.len(), characters, buttons, pending_input: self.pending(), epoch: self.session_epoch,
        }
    }

    /// NAME / CALLNAME / NICKNAME of the MASTER character (for `mask_sensitive`).
    pub fn player_names(&self) -> Vec<String> {
        let Some(process) = &self.process else { return Vec::new() };
        let vars = &process.game().var_data;
        let Some(index) = active_character(vars.master(), vars.characters.len()) else { return Vec::new() };
        let chara = &vars.characters[index];
        [VariableCode::NAME, VariableCode::CALLNAME, VariableCode::NICKNAME].iter()
            .filter_map(|code| chara.data_string[code.slot_index()].as_deref())
            .map(str::trim).filter(|name| !name.is_empty())
            .map(str::to_owned).collect()
    }

    pub fn snapshot_turn_delta(&self, since_line: usize) -> TurnDeltaSnapshot {
        let log = self.get_plain_log();
        let lines = logical_lines(&log);
        let since_line = since_line.min(lines.len());
        let glossary_names = self.process.as_ref().map(|process| process.game().var_data.characters.iter().take(16)
            .flat_map(|ch| [ch.name(), ch.callname()]).filter(|name| !name.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default();
        TurnDeltaSnapshot {
            loaded: self.process.is_some(), game_dir: self.game_dir.clone(), title: self.window_title(),
            new_lines_text: lines[since_line..].join("\n"), since_line, total_lines: lines.len(),
            glossary_names, pending_input: self.pending(), epoch: self.session_epoch,
        }
    }

    pub fn snapshot_debug_metadata(&self, query: &str, max_defs: usize) -> DebugMetadataSnapshot {
        let mut snapshot = DebugMetadataSnapshot {
            loaded: self.process.is_some(), debug_mode: self.debug_mode, title: self.window_title(),
            trace: String::new(), var_defs: Vec::new(), chara_count: 0, has_target: false, has_master: false,
            epoch: self.session_epoch,
        };
        let Some(process) = &self.process else { return snapshot };
        let game = process.game();
        let vars = &game.var_data;
        snapshot.trace = process.debug_trace_text();
        snapshot.chara_count = vars.characters.len();
        snapshot.has_target = active_character(vars.target(), snapshot.chara_count).is_some();
        snapshot.has_master = active_character(vars.master(), snapshot.chara_count).is_some();
        let mut defs = Vec::new();
        for table in [CsvNameTable::Abl, CsvNameTable::Talent, CsvNameTable::Cflag, CsvNameTable::Exp,
            CsvNameTable::Mark, CsvNameTable::Base, CsvNameTable::Flag, CsvNameTable::Tflag,
            CsvNameTable::Tcvar, CsvNameTable::Item]
        {
            defs.extend(game.constant.csv_name_list(table).iter().enumerate().filter_map(|(index, name)|
                name.as_ref().map(|name| format!("{table:?}:{index} {name}"))));
        }
        defs.extend(vars.user_def_defs.iter().chain(&vars.user_def_chara_defs).map(|def| def.name.clone()));
        let mut ranked: Vec<_> = defs.into_iter().map(|def| (emuera_llm::keyword_ngram_score(query, &def), def)).collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        snapshot.var_defs = ranked.into_iter().take(max_defs).map(|(_, def)| def).collect();
        snapshot
    }

    pub fn dry_run_debug_expressions(&mut self, exprs: &[String]) -> Vec<DryRunExprResult> {
        exprs.iter().map(|expr| {
            let validation = self.process.as_ref().map_or_else(
                || validate_readonly_debug_expr(expr),
                |process| validate_readonly_debug_expr_with_idents(expr, &process.game().idents),
            );
            let safe = validation.is_ok();
            let value = validation.and_then(|()| self.process.as_mut().ok_or_else(|| "No game loaded".to_owned())?
                .eval_debug_expr(expr.trim()).map_err(|e| e.to_string()));
            DryRunExprResult { expr: expr.clone(), safe, ok: value.is_ok(), value_or_error: value.unwrap_or_else(|e| e) }
        }).collect()
    }
}

pub struct SearchChunkSnapshot {
    pub line_index: usize,
    pub preview: String,
    pub text: String,
}

pub struct SearchLogSnapshot {
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub chunks: Vec<SearchChunkSnapshot>,
    pub epoch: u64,
}

impl AppSession {
    pub fn snapshot_search_chunks(&self, max_chunks: usize) -> SearchLogSnapshot {
        let mut chunks = Vec::new();
        if let Some(process) = &self.process {
            chunks.extend(process.console().display_lines().chunks(4).enumerate().rev()
                .filter_map(|(index, lines)| {
                    let text = lines.iter().map(|line| line.to_plain_text()).collect::<Vec<_>>().join("\n");
                    let preview = text.trim().chars().take(240).collect();
                    (!text.trim().is_empty()).then_some(SearchChunkSnapshot { line_index: index * 4, preview, text })
                }).take(max_chunks));
        }
        SearchLogSnapshot { loaded: self.process.is_some(), game_dir: self.game_dir.clone(),
            title: self.window_title(), chunks, epoch: self.session_epoch }
    }
}

// ---- v0.1.8 Track C ----
impl AppSession {
    /// `reload_erb` (docs/V0_1_8_CONTRACTS.md §3). A differential reload that cannot be applied
    /// safely falls back to [`Self::reboot_game`]; a script error keeps the running program.
    /// The session epoch only advances when the game is rebooted.
    pub fn reload_erb_with(&mut self, mode: ReloadErbMode) -> ReloadErbResult {
        let started = Instant::now();
        let mut report = ReloadErbReport::new(mode);
        let (fallback, detail) = match mode {
            ReloadErbMode::Full => (Some(ReloadFallbackReason::Requested), None),
            ReloadErbMode::Differential => self.differential_reload(&mut report),
        };
        let snapshot = match fallback {
            Some(reason) => {
                report.outcome = ReloadOutcome::FullReboot;
                report.fallback_reason = Some(reason);
                let mut snapshot = self.reboot_game();
                report.warning_count = saturating_u32(snapshot.warnings.len());
                if let Some(detail) = detail {
                    self.warnings.push(Warning {
                        message: format!("差分再読込の内部エラー: {detail}"), position: None,
                        level: emuera_core::WarningLevel::Warn,
                    });
                    snapshot = self.get_session_state();
                }
                snapshot
            }
            None => self.get_session_state(),
        };
        report.elapsed_ms = saturating_u32(started.elapsed().as_millis());
        ReloadErbResult { snapshot, report }
    }

    /// Returns why a full reboot is needed (and the cause of an internal failure), or `None`
    /// when `report` already describes the result.
    fn differential_reload(&mut self, report: &mut ReloadErbReport) -> (Option<ReloadFallbackReason>, Option<String>) {
        let quit = self.quit;
        let Some(process) = self.process.as_mut().filter(|_| !quit) else {
            return (Some(ReloadFallbackReason::NotRunning), None);
        };
        let Some(baseline) = self.source_fingerprint.as_ref() else {
            return (Some(ReloadFallbackReason::Internal), Some("読込時のファイル情報がありません".into()));
        };
        let reload = process.hot_reload_erb(baseline);
        report.set_changed_files(reload.changed_files);
        // Every outcome below supersedes the previous parse error's warnings (Rejected reboots).
        let previous_parse = std::mem::take(&mut self.reload_parse_warnings);
        if !previous_parse.is_empty() {
            self.warnings.retain(|w| !previous_parse.contains(w));
        }
        match reload.outcome {
            HotReloadOutcome::NoChanges => {
                self.dirty_sources.clear();
            }
            HotReloadOutcome::Swapped { fingerprint, swapped_functions, warnings } => {
                report.outcome = ReloadOutcome::Differential;
                report.set_swapped_functions(swapped_functions);
                report.warning_count = saturating_u32(warnings.len());
                // Replace the previous load's script warnings, so fixed ones disappear.
                let stale: Vec<&Warning> = baseline.load_warnings().iter()
                    .filter(|w| emuera_runtime::hot_reload::is_script_warning(w)).collect();
                self.warnings.retain(|w| !stale.contains(&w));
                self.warnings.extend(warnings);
                self.source_fingerprint = Some(fingerprint);
                self.dirty_sources.clear();
                crate::diag_batch::clear_memo();
            }
            HotReloadOutcome::ParseError { new_warnings } => {
                report.fallback_reason = Some(ReloadFallbackReason::ParseError);
                report.warning_count = saturating_u32(new_warnings.len());
                self.reload_parse_warnings.clone_from(&new_warnings);
                self.warnings.extend(new_warnings);
            }
            HotReloadOutcome::Rejected { reason, blocking_functions, detail } => {
                report.set_blocking_functions(blocking_functions);
                return (Some(reason.into()), detail);
            }
        }
        (None, None)
    }
}

/// Events that silence BGM and sound effects before a reboot's fresh screen is shown.
fn reboot_stop_sound_events() -> Vec<FrontendEvent> {
    vec![FrontendEvent::Sound(SoundCommand::StopSound), FrontendEvent::Sound(SoundCommand::StopBgm)]
}

#[cfg(test)]
mod reboot_sound_tests {
    use super::*;

    #[test]
    fn reboot_stops_bgm_and_se_first() {
        let events = reboot_stop_sound_events();
        assert!(matches!(events.as_slice(), [FrontendEvent::Sound(SoundCommand::StopSound), FrontendEvent::Sound(SoundCommand::StopBgm)]));
    }
}

#[cfg(test)]
mod scene_text_tests {
    use super::*;

    fn line(text: &str, button: Option<&str>) -> SceneLine {
        SceneLine {
            text: format!("{text}{}", button.unwrap_or("")),
            plain: text.to_owned(),
            has_button: button.is_some(),
        }
    }

    #[test]
    fn keeps_story_and_drops_menus_rules_gauges() {
        let lines = [
            line(" [冠] [単] [袴] [肌小袖] [足袋]", None),
            line("体力 ▅▅▅▅▅▅▅▅▅▅ (24950/25000)", None),
            line("------------------------------", None),
            line("", Some("                搾乳[  6]            乳首責め[  7]")),
            line("            調教終了[999]", None),
            line("歌唱トレーニング", None),
            line("あなたはタマモに歌の練習をさせた", None),
            line("<img src='A807_101_1'>", None),
            line("「それでも聞きたいって、知りませんからね！」", None),
            line("　", None),
        ];
        let (scene, outfit) = scene_text_from(&lines);
        assert_eq!(scene, "歌唱トレーニング\nあなたはタマモに歌の練習をさせた\n「それでも聞きたいって、知りませんからね！」");
        assert_eq!(outfit, "[冠] [単] [袴] [肌小袖] [足袋]");
    }

    #[test]
    fn numbered_brackets_mark_menus_but_not_dialogue() {
        assert_eq!(strip_numbered_brackets("歌の練習[ -1] 調教終了[999]"), ("歌の練習 調教終了".to_owned(), 2));
        assert!(!is_story_line("調教終了[999]", &line("調教終了[999]", None)));
        assert!(is_story_line("「はい、旦那様」[0]", &line("「はい、旦那様」[0]", None)));
        assert!(is_story_line("[冠] は外さないでください。", &line("[冠] は外さないでください。", None)));
    }

    #[test]
    fn outfit_lines_need_two_non_numeric_items() {
        assert!(is_outfit_line("[冠] [単]"));
        assert!(is_outfit_line("［制服］ ［靴下］"));
        assert!(!is_outfit_line("[冠]"));
        assert!(!is_outfit_line("[0] [1]"));
        assert!(!is_outfit_line("[冠] 単"));
    }

    #[test]
    fn caps_line_count() {
        let lines: Vec<_> = (0..40).map(|i| line(&format!("行{i}"), None)).collect();
        let (scene, _) = scene_text_from(&lines);
        assert_eq!(scene.lines().count(), SCENE_MAX_LINES);
        assert!(scene.ends_with("行39"));
    }
}

// ---- v0.1.8 Track B ----
impl AppSession {
    /// The resolved game directory (after `emuera_core::resolve_game_dir`).
    pub fn game_dir(&self) -> Option<&Path> { self.game_dir.as_deref() }

    pub fn save_dir(&self) -> Option<&Path> { self.save_dir.as_deref() }

    pub fn source_revision(&self) -> u64 { self.source_revision }

    pub fn dirty_sources(&self) -> &BTreeSet<String> { &self.dirty_sources }

    /// `UseLanguage` of the loaded game (the default config when none is loaded).
    pub fn use_language(&self) -> emuera_core::UseLanguage {
        self.process.as_ref().map_or_else(|| Config::default().use_language, |p| p.game().config.use_language)
    }

    /// `Program::generation` of the loaded program (0 when none is loaded).
    pub fn program_generation(&self) -> u64 {
        self.process.as_ref().map_or(0, |p| p.game().program.generation())
    }

    /// Records files written by a patch apply / undo and bumps `source_revision`.
    pub fn note_sources_written(&mut self, files: impl IntoIterator<Item = String>) -> u64 {
        self.dirty_sources.extend(files);
        self.source_revision = self.source_revision.saturating_add(1);
        self.source_revision
    }

    /// [`AppSession::analyze_diagnostic`] with a caller-provided source reader, so a batch can share
    /// one read per file. `read` must behave like [`AppSession::read_game_source_file`].
    pub fn analyze_diagnostic_with_reader(
        &self, message: &str, position: Option<&ScriptPosition>, read: impl Fn(&str) -> Option<(String, String)>,
    ) -> crate::diag_analysis::DiagnosticAnalysis {
        crate::diag_analysis::analyze(message, position, self.game_dir.as_deref(), self.process.as_ref().map(Process::game), read)
    }
}

// ---- v0.1.9 Track 1B: diagnostic report summary ----

/// Most recent warnings included in [`DiagnosticSessionSummary::recent_warnings`].
pub const DIAG_SUMMARY_RECENT_WARNINGS: usize = 5;
/// Generous pre-redaction ceiling per formatted warning / error; [`crate::diag_report::build_diagnostic_report`]
/// applies redaction first and then truncates lines to [`crate::diag_report::DIAG_REPORT_LINE_MAX_CHARS`].
const DIAG_SUMMARY_RAW_MAX_CHARS: usize = 16_384;

/// Session state for the redacted diagnostic report (`crate::diag_report`).
///
/// The text fields are **not** redacted yet: pass them through
/// [`crate::diag_report::DiagnosticReportInput`] / `redact_diagnostic_text` together with
/// `game_dir_secret`, which is never serialized.
#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticSessionSummary {
    pub loaded: bool,
    pub title: String,
    pub epoch: u64,
    pub warning_count: usize,
    /// Up to [`DIAG_SUMMARY_RECENT_WARNINGS`] newest warnings, oldest first, each truncated.
    pub recent_warnings: Vec<String>,
    pub last_error: Option<String>,
    /// The raw game directory, only for use as a redaction secret. Skipped by serde.
    #[serde(skip)]
    pub game_dir_secret: Option<PathBuf>,
    /// The raw `--save-dir` override, only for use as a redaction secret. Skipped by serde.
    #[serde(skip)]
    pub save_dir_secret: Option<PathBuf>,
}

fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

impl AppSession {
    /// A cheap snapshot of what a bug report needs; never panics and never touches the frontend
    /// warning cursor.
    pub fn diagnostic_summary(&self) -> DiagnosticSessionSummary {
        let start = self.warnings.len().saturating_sub(DIAG_SUMMARY_RECENT_WARNINGS);
        DiagnosticSessionSummary {
            loaded: self.process.is_some(),
            title: self.window_title(),
            epoch: self.session_epoch,
            warning_count: self.warnings.len(),
            recent_warnings: self.warnings[start..].iter()
                .map(|w| truncate_chars(&w.to_string().replace(['\r', '\n'], " "), DIAG_SUMMARY_RAW_MAX_CHARS))
                .collect(),
            last_error: self.error.as_deref().map(|e| truncate_chars(e, DIAG_SUMMARY_RAW_MAX_CHARS)),
            game_dir_secret: self.game_dir.clone(),
            save_dir_secret: self.save_dir.clone(),
        }
    }
}

#[cfg(test)]
mod macro_parse_tests {
    use super::*;

    #[test]
    fn repeat_and_nesting_still_expand() {
        assert_eq!(parse_input_str("(ab)*3"), "ababab");
        assert_eq!(parse_input_str("((a)*2b)*2"), "aabaab");
    }

    #[test]
    fn exponential_repeat_is_capped() {
        // 1000^4 copies without the output cap.
        let out = parse_input_str("((((a)*1000)*1000)*1000)*1000");
        assert!(out.len() <= MAX_MACRO_OUTPUT_BYTES, "{}", out.len());
        assert!(out.chars().all(|c| c == 'a'));
    }

    #[test]
    fn deep_nesting_does_not_recurse_unbounded() {
        let input = format!("{}x{}", "(".repeat(100_000), ")".repeat(100_000));
        let out = parse_input_str(&input);
        assert!(out.contains('x'));
        assert!(out.len() <= MAX_MACRO_OUTPUT_BYTES);
    }

    #[test]
    fn nested_content_is_not_charged_once_per_level() {
        // 40 KiB nested 30 levels deep must survive (the cap applies to output, not per copy).
        let body = "a".repeat(40 * 1024);
        let input = format!("{}{body}{}", "(".repeat(30), ")".repeat(30));
        assert_eq!(parse_input_str(&input), body);
        assert_eq!(parse_input_str("(a)*0b"), "b");
    }
}

#[cfg(test)]
mod diagnostic_summary_tests {
    use super::*;

    #[test]
    fn empty_session_summary() {
        let summary = AppSession::new().diagnostic_summary();
        assert!(!summary.loaded);
        assert_eq!(summary.title, "Emuera");
        assert_eq!(summary.warning_count, 0);
        assert!(summary.recent_warnings.is_empty() && summary.last_error.is_none() && summary.game_dir_secret.is_none());
    }

    #[test]
    fn summary_keeps_five_newest_and_hides_game_dir() {
        let mut session = AppSession::new();
        for i in 0..8 {
            session.warnings.push(Warning { message: format!("w{i}\nnext"), position: None, level: emuera_core::WarningLevel::Warn });
        }
        session.set_error("x".repeat(1000));
        session.game_dir = Some(PathBuf::from("secret-game-dir"));
        let summary = session.diagnostic_summary();
        assert_eq!(summary.warning_count, 8);
        assert_eq!(summary.recent_warnings.len(), DIAG_SUMMARY_RECENT_WARNINGS);
        assert!(summary.recent_warnings[0].contains("w3 next"), "{:?}", summary.recent_warnings);
        assert!(summary.recent_warnings[4].contains("w7"));
        assert_eq!(summary.last_error.as_ref().unwrap().len(), 1000);
        let json = serde_json::to_string(&summary).unwrap();
        assert!(!json.contains("secret-game-dir") && !json.contains("game_dir"), "{json}");
    }

    #[test]
    fn submit_without_process_is_rejected_not_panicking() {
        let mut session = AppSession::new();
        let batch = session.submit_text_input("0".into(), false, false);
        assert!(batch.rejected);
    }
}

#[cfg(test)]
mod sound_asset_tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let root = std::env::temp_dir().join(format!("emuera-sound-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn session_for(game: &Path) -> AppSession {
        let mut session = AppSession::new();
        session.game_dir = Some(game.to_path_buf());
        session
    }

    #[cfg(unix)]
    fn symlink_file(src: &Path, dst: &Path) -> bool { std::os::unix::fs::symlink(src, dst).is_ok() }
    #[cfg(windows)]
    fn symlink_file(src: &Path, dst: &Path) -> bool { std::os::windows::fs::symlink_file(src, dst).is_ok() }
    #[cfg(unix)]
    fn symlink_dir(src: &Path, dst: &Path) -> bool { std::os::unix::fs::symlink(src, dst).is_ok() }
    /// A real directory symlink, or (Windows without the symlink privilege) an NTFS junction.
    #[cfg(windows)]
    fn symlink_dir(src: &Path, dst: &Path) -> bool {
        std::os::windows::fs::symlink_dir(src, dst).is_ok()
            || std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(dst).arg(src)
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .status().is_ok_and(|s| s.success())
    }

    #[test]
    fn serves_audio_and_rejects_non_audio_extensions() {
        let root = temp_root("ext");
        let game = root.join("game");
        fs::create_dir_all(game.join("sound")).unwrap();
        fs::write(game.join("sound").join("bgm.ogg"), b"OggS").unwrap();
        fs::write(game.join("sound").join("se.MP3"), b"ID3").unwrap();
        fs::write(game.join("sound").join("notes.txt"), b"secret").unwrap();
        fs::write(game.join("sound").join("save.sav"), b"secret").unwrap();
        fs::write(game.join("sound").join("cfg.json"), b"{}").unwrap();
        fs::write(game.join("sound").join("noext"), b"secret").unwrap();
        let mut session = session_for(&game);
        let ok = handle_emuera_asset_request(&mut session, "/sound/bgm.ogg", 0);
        assert_eq!((ok.status, ok.content_type, ok.body.as_slice()), (200, "audio/ogg", &b"OggS"[..]));
        let ok = handle_emuera_asset_request(&mut session, "/sound/se.MP3", 0);
        assert_eq!((ok.status, ok.content_type), (200, "audio/mpeg"));
        for bad in ["notes.txt", "save.sav", "cfg.json", "noext", "missing.ogg", "..", "a%2Fb.ogg"] {
            let res = handle_emuera_asset_request(&mut session, &format!("/sound/{bad}"), 0);
            assert_eq!(res.status, 404, "{bad}");
            assert_eq!(res.body, b"Not Found".to_vec(), "{bad}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_symlinked_audio_file_inside_sound_dir() {
        let root = temp_root("file-link");
        let game = root.join("game");
        fs::create_dir_all(game.join("sound")).unwrap();
        let outside = root.join("outside.ogg");
        fs::write(&outside, b"outside").unwrap();
        fs::write(game.join("sound").join("inner.ogg"), b"inner").unwrap();
        let mut session = session_for(&game);
        let link_ok = symlink_file(&outside, &game.join("sound").join("link.ogg"))
            && symlink_file(&game.join("sound").join("inner.ogg"), &game.join("sound").join("inner_link.ogg"));
        if !link_ok {
            eprintln!("skipping symlink assertions: OS denied symlink creation");
            let _ = fs::remove_dir_all(&root);
            return;
        }
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/link.ogg", 0).status, 404);
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/inner_link.ogg", 0).status, 404);
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/inner.ogg", 0).status, 200);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_symlinked_sound_dir_pointing_outside_game_dir() {
        let root = temp_root("dir-link");
        let game = root.join("game");
        fs::create_dir_all(&game).unwrap();
        let outside = root.join("outside_sound");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("bgm.ogg"), b"outside").unwrap();
        if !symlink_dir(&outside, &game.join("sound")) {
            eprintln!("skipping symlink assertions: OS denied symlink creation");
            let _ = fs::remove_dir_all(&root);
            return;
        }
        let mut session = session_for(&game);
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/bgm.ogg", 0).status, 404);
        let _ = fs::remove_dir_all(&root);
    }
}
