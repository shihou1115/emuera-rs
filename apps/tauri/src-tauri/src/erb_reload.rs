//! IPC types of `reload_erb` (docs/V0_1_8_CONTRACTS.md §3). The engine side is
//! `emuera_runtime::hot_reload`.

use emuera_runtime::SwapRejection;
use serde::{Deserialize, Serialize};

/// Cap of `changed_files` and `swapped_functions`.
const MAX_LISTED: usize = 200;
/// Cap of `blocking_functions`.
const MAX_BLOCKING: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadErbMode {
    /// Swap changed function bodies and keep VM and variable state. Falls back to `Full` if unsafe.
    #[default]
    Differential,
    /// Full reboot (`AppSession::reboot_game`).
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadOutcome {
    /// Bodies swapped and state kept.
    Differential,
    /// No ERB/ERH/CSV byte changed; nothing was done.
    NoChanges,
    /// A full reboot ran (requested, or after fallback).
    FullReboot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadFallbackReason {
    Requested,
    ErhChanged,
    CsvChanged,
    ConfigChanged,
    /// An ERB file was added, removed or renamed.
    FileSetChanged,
    /// A global `#DIM` / `#DIMS`, `#DEFINE`, or `#FUNCTION(S)` declaration changed.
    DeclarationChanged,
    CharaDataChanged,
    /// A label was added, removed, renamed or reordered, or its parameters or attributes changed.
    SignatureChanged,
    /// A function-private `#DIM` or `#LOCALSIZE` changed.
    PrivateDimChanged,
    /// A changed label is on the call stack.
    ActiveFrame,
    /// The new sources produced load errors; the old program is kept.
    ParseError,
    /// No process is running (title failed, game not loaded).
    NotRunning,
    /// Unexpected internal failure while building the candidate program.
    Internal,
}

impl From<SwapRejection> for ReloadFallbackReason {
    fn from(rejection: SwapRejection) -> Self {
        match rejection {
            SwapRejection::ErhChanged => Self::ErhChanged,
            SwapRejection::CsvChanged => Self::CsvChanged,
            SwapRejection::ConfigChanged => Self::ConfigChanged,
            SwapRejection::FileSetChanged => Self::FileSetChanged,
            SwapRejection::DeclarationChanged => Self::DeclarationChanged,
            SwapRejection::CharaDataChanged => Self::CharaDataChanged,
            SwapRejection::SignatureChanged => Self::SignatureChanged,
            SwapRejection::PrivateDimChanged => Self::PrivateDimChanged,
            SwapRejection::ActiveFrame => Self::ActiveFrame,
            SwapRejection::Internal => Self::Internal,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReloadErbReport {
    pub requested: ReloadErbMode,
    pub outcome: ReloadOutcome,
    /// Set when a full reboot ran, or when `ParseError` kept the old program.
    pub fallback_reason: Option<ReloadFallbackReason>,
    /// Game-relative files whose bytes changed, sorted.
    pub changed_files: Vec<String>,
    pub changed_files_omitted: u32,
    /// Labels whose bodies were replaced (`Differential` only).
    pub swapped_functions: Vec<String>,
    /// For `ActiveFrame` / `SignatureChanged` / `PrivateDimChanged`: the offending labels.
    pub blocking_functions: Vec<String>,
    /// Warnings produced by the reload's parse (already appended to the session warnings).
    pub warning_count: u32,
    pub elapsed_ms: u32,
}

impl ReloadErbReport {
    pub fn new(requested: ReloadErbMode) -> Self {
        Self {
            requested,
            outcome: ReloadOutcome::NoChanges,
            fallback_reason: None,
            changed_files: Vec::new(),
            changed_files_omitted: 0,
            swapped_functions: Vec::new(),
            blocking_functions: Vec::new(),
            warning_count: 0,
            elapsed_ms: 0,
        }
    }

    pub fn set_changed_files(&mut self, mut files: Vec<String>) {
        self.changed_files_omitted = saturating_u32(files.len().saturating_sub(MAX_LISTED));
        files.truncate(MAX_LISTED);
        self.changed_files = files;
    }

    pub fn set_swapped_functions(&mut self, mut names: Vec<String>) {
        names.truncate(MAX_LISTED);
        self.swapped_functions = names;
    }

    pub fn set_blocking_functions(&mut self, mut names: Vec<String>) {
        names.truncate(MAX_BLOCKING);
        self.blocking_functions = names;
    }
}

pub fn saturating_u32(value: impl TryInto<u32>) -> u32 {
    value.try_into().unwrap_or(u32::MAX)
}

/// Return value of `reload_erb`. Serialize only: `SessionSnapshot` is output-only.
#[derive(Serialize)]
pub struct ReloadErbResult {
    pub snapshot: crate::session::SessionSnapshot,
    pub report: ReloadErbReport,
}
