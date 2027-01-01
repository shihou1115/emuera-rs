use std::{cell::Cell, collections::BTreeSet, ffi::OsString, path::PathBuf, time::Instant};

use emuera_console::{CbgViewSnapshot, DisplayLine, FrontendEvent, TooltipSettings};
use emuera_core::{Config, RgbColor, Warning};
use emuera_core::key_macro::KeyMacroStore;
use emuera_runtime::{InputRequest, Process, RunOutcome};
use emuera_runtime::SourceFingerprint;
use serde::{Deserialize, Serialize};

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
pub(super) const MAX_SESSION_WARNINGS: usize = 2000;

pub struct AppSession {
    pub(super) llm_enabled: bool,
    pub(super) comfyui_enabled: bool,
    pub(super) process: Option<Process>,
    pub(super) macros: KeyMacroStore,
    pub(super) game_dir: Option<PathBuf>,
    pub(super) save_dir: Option<PathBuf>,
    pub(super) debug_mode: bool,
    pub(super) error: Option<String>,
    pub(super) warnings: Vec<Warning>,
    /// How many of `warnings` the frontend has already received.
    pub(super) warnings_sent: Cell<usize>,
    pub(super) anime_timer_ms: i32,
    pub(super) load_seq: u64,
    pub(super) session_epoch: u64,
    pub(super) light_turn: super::LightTurn,
    pub(super) mouse_pos: (i32, i32),
    pub(super) client_width: Option<i32>,
    pub(super) client_height: Option<i32>,
    pub(super) step_budget: u64,
    pub(super) outcome: Option<RunOutcome>,
    pub(super) await_until: Option<Instant>,
    pub(super) quit: bool,
    pub(super) bg_color: Option<RgbColor>,
    pub(super) tooltip: Option<TooltipSettings>,
    pub(super) cbg: CbgViewSnapshot,
    /// Hashes of the sources the running program was loaded from (differential reload).
    pub(super) source_fingerprint: Option<SourceFingerprint>,
    /// Bumped on every successful apply / undo, and reset to 0 on load_game.
    pub(super) source_revision: u64,
    /// Game-relative files written since the last load/reload (normalized, sorted).
    pub(super) dirty_sources: BTreeSet<String>,
    /// Warnings added by the last differential reload that hit a parse error. Replaced by the
    /// next reload's result, so fix/break cycles do not pile up stale load errors.
    pub(super) reload_parse_warnings: Vec<Warning>,
}

impl Default for AppSession {
    fn default() -> Self {
        Self {
            llm_enabled: false, comfyui_enabled: false, process: None, macros: KeyMacroStore::new(), game_dir: None, save_dir: None,
            debug_mode: false, error: None, warnings: Vec::new(), warnings_sent: Cell::new(0), anime_timer_ms: 0,
            load_seq: 0, session_epoch: 0, mouse_pos: (0, 0), client_width: None, client_height: None, step_budget: 50_000,
            light_turn: Default::default(),
            outcome: None, await_until: None, quit: false, bg_color: None, tooltip: None, cbg: CbgViewSnapshot::default(),
            source_fingerprint: None,
            source_revision: 0, dirty_sources: BTreeSet::new(), reload_parse_warnings: Vec::new(),
        }
    }
}

