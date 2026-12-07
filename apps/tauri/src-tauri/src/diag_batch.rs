//! v0.1.8 Track B: batch static analysis for the "クイック修正 N 件" badges (`docs/V0_1_8_CONTRACTS.md` §2.2).
//!
//! No LLM, no network, no file writes: every item goes through [`AppSession::analyze_diagnostic_with_reader`],
//! the same offline path as `analyze_diagnostic`, so the counts always match it.

// `IpcError` is the contract envelope (docs/V0_1_8_CONTRACTS.md §0); its size is fixed by that contract.
#![allow(clippy::result_large_err)]

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use emuera_core::ScriptPosition;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::SessionHost;
use crate::diag_analysis::{DiagnosticAnalysis, DiagnosticCategory};
use crate::session::AppSession;
use crate::ui_error::IpcError;

/// Most items in one request.
pub const MAX_BATCH_ITEMS: usize = 500;
/// Wall-clock budget of one request.
pub const BATCH_BUDGET: Duration = Duration::from_millis(150);
/// Memo capacity per session.
pub const MEMO_CAPACITY: usize = 2_000;
const MAX_KEY_CHARS: usize = 128;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchItem {
    /// Opaque client key echoed back (e.g. the warning-group id). ≤ 128 chars.
    pub key: String,
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub position: Option<ScriptPosition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchRequest {
    pub epoch: u64,
    /// At most 500 items. Extra items → `analysis.too_many_items`.
    pub items: Vec<DiagnosticBatchItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchItemStatus { Done, Skipped }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchEntry {
    pub key: String,
    pub status: BatchItemStatus,
    pub category: DiagnosticCategory,
    pub resolved_file: Option<String>,
    pub line: Option<usize>,
    /// Quick fixes with `edit: Some(_)`. This is the badge number "クイック修正 N 件".
    pub quick_fix_count: u32,
    /// Quick fixes without an edit (show-definition / signature hints).
    pub hint_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchResult {
    pub epoch: u64,
    pub source_revision: u64,
    pub entries: Vec<DiagnosticBatchEntry>,
    /// True when the time budget ran out; `Skipped` entries can be re-requested.
    pub truncated: bool,
}

/// The counted part of an analysis (what the badge shows).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Counted {
    category: DiagnosticCategory,
    resolved_file: Option<String>,
    line: Option<usize>,
    quick_fix_count: u32,
    hint_count: u32,
}

/// Badge counts of an analysis: fixes with an edit, and the others.
pub fn quick_fix_counts(analysis: &DiagnosticAnalysis) -> (u32, u32) {
    let with_edit = analysis.quick_fixes.iter().filter(|fix| fix.edit.is_some()).count() as u32;
    (with_edit, analysis.quick_fixes.len() as u32 - with_edit)
}

fn counted(analysis: &DiagnosticAnalysis) -> Counted {
    let (quick_fix_count, hint_count) = quick_fix_counts(analysis);
    Counted {
        category: analysis.category, resolved_file: analysis.resolved_file.clone(), line: analysis.line,
        quick_fix_count, hint_count,
    }
}

/// Identity of the analysed sources: the memo is dropped when any part changes (load_game advances the
/// epoch and load_seq, a reload the epoch or the program generation, apply / undo the source revision).
#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionKey {
    game_dir: String,
    epoch: u64,
    load_seq: u64,
    generation: u64,
    source_revision: u64,
}

type ItemKey = (String, String, Option<(String, i64)>);

struct Memo {
    session: Option<SessionKey>,
    items: HashMap<ItemKey, Counted>,
}

static MEMO: LazyLock<Mutex<Memo>> = LazyLock::new(|| Mutex::new(Memo { session: None, items: HashMap::new() }));

fn session_key(session: &AppSession) -> SessionKey {
    SessionKey {
        game_dir: session.game_dir().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default(),
        epoch: session.session_epoch(), load_seq: session.load_seq(), generation: session.program_generation(),
        source_revision: session.source_revision(),
    }
}

fn item_key(item: &DiagnosticBatchItem) -> ItemKey {
    (item.level.clone(), item.message.clone(),
        item.position.as_ref().map(|pos| (pos.filename.to_string(), i64::from(pos.line_no))))
}

/// Clears the memo (used by tests; the memo also resets itself whenever the session key changes).
pub fn clear_memo() {
    if let Ok(mut memo) = MEMO.lock() {
        memo.session = None;
        memo.items.clear();
    }
}

fn truncate_key(key: &str) -> String {
    key.chars().take(MAX_KEY_CHARS).collect()
}

/// `analyze_diagnostics_batch` with the default 150 ms budget.
pub fn analyze_batch(session: &AppSession, request: &DiagnosticBatchRequest) -> Result<DiagnosticBatchResult, IpcError> {
    analyze_batch_with_budget(session, request, BATCH_BUDGET)
}

/// `analyze_diagnostics_batch` with an explicit budget (tests use `Duration::ZERO` to force skipping).
pub fn analyze_batch_with_budget(
    session: &AppSession, request: &DiagnosticBatchRequest, budget: Duration,
) -> Result<DiagnosticBatchResult, IpcError> {
    if request.epoch != session.session_epoch() {
        return Err(IpcError::new("analysis.epoch_mismatch", Vec::new(),
            "ゲームが再読込または切り替えられたため、解析結果は無効です"));
    }
    if request.items.len() > MAX_BATCH_ITEMS {
        return Err(IpcError::new("analysis.too_many_items", vec![request.items.len().to_string(), MAX_BATCH_ITEMS.to_string()],
            format!("一度に解析できるのは {MAX_BATCH_ITEMS} 件までです")));
    }
    let key = session_key(session);
    let started = Instant::now();
    // Each source file is read at most once per batch.
    let sources: RefCell<HashMap<String, Option<(String, String)>>> = RefCell::new(HashMap::new());
    let read = |file: &str| -> Option<(String, String)> {
        if let Some(hit) = sources.borrow().get(file) {
            return hit.clone();
        }
        let value = session.read_game_source_file(file);
        sources.borrow_mut().insert(file.to_owned(), value.clone());
        value
    };
    let mut memo = MEMO.lock().map_err(|_| IpcError::from("analysis memo poisoned".to_owned()))?;
    if memo.session.as_ref() != Some(&key) {
        memo.session = Some(key);
        memo.items.clear();
    }
    let mut truncated = false;
    let mut entries = Vec::with_capacity(request.items.len());
    for item in &request.items {
        let memo_key = item_key(item);
        let hit = memo.items.get(&memo_key).cloned();
        let counted = match hit {
            Some(hit) => Some(hit),
            None if truncated || started.elapsed() >= budget => {
                truncated = true;
                None
            }
            None => {
                let analysis = session.analyze_diagnostic_with_reader(&item.message, item.position.as_ref(), read);
                let value = counted(&analysis);
                if memo.items.len() >= MEMO_CAPACITY {
                    memo.items.clear();
                }
                memo.items.insert(memo_key, value.clone());
                Some(value)
            }
        };
        entries.push(match counted {
            Some(c) => DiagnosticBatchEntry {
                key: truncate_key(&item.key), status: BatchItemStatus::Done, category: c.category,
                resolved_file: c.resolved_file, line: c.line, quick_fix_count: c.quick_fix_count, hint_count: c.hint_count,
            },
            None => DiagnosticBatchEntry {
                key: truncate_key(&item.key), status: BatchItemStatus::Skipped, category: DiagnosticCategory::Other,
                resolved_file: None, line: None, quick_fix_count: 0, hint_count: 0,
            },
        });
    }
    Ok(DiagnosticBatchResult { epoch: request.epoch, source_revision: session.source_revision(), entries, truncated })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn analyze_diagnostics_batch(
    host: State<'_, SessionHost>, request: DiagnosticBatchRequest,
) -> Result<DiagnosticBatchResult, IpcError> {
    host.call_await(move |session| Ok(analyze_batch(session, &request))).await.map_err(IpcError::from)?
}
