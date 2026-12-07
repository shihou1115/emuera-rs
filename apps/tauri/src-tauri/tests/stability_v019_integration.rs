//! v0.1.9 Track 1B: rapid patch / undo / differential-reload stress on a Shift-JIS CRLF game,
//! and redaction guarantees of `diag_report` crash logs and diagnostic reports.

// `IpcError` is the contract envelope (docs/V0_1_8_CONTRACTS.md §0); its size is fixed by that contract.
#![allow(clippy::result_large_err)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use emuera_tauri::diag_patch::PatchEdit;
use emuera_tauri::diag_report::{self, DiagnosticReportInput, MAX_CRASH_LOGS};
use emuera_tauri::erb_reload::{ReloadErbMode, ReloadErbReport, ReloadFallbackReason, ReloadOutcome};
use emuera_tauri::patch_apply::{
    self, ApplyPatchRequest, ApplyPatchResult, PatchOrigin, PatchPreviewRequest, PatchStore, SourceEncoding,
    UndoPatchRequest,
};
use emuera_tauri::session::AppSession;
use emuera_tauri::ui_error::IpcError;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target");
        fs::create_dir_all(&root).unwrap();
        loop {
            let path = root.join(format!("stab019-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn read(&self, rel: &str) -> Vec<u8> { fs::read(self.0.join(rel)).unwrap() }
}

impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn sjis(text: &str) -> Vec<u8> {
    let (bytes, _, unmappable) = encoding_rs::SHIFT_JIS.encode(text);
    assert!(!unmappable);
    bytes.into_owned()
}

/// Files under `dir` (recursively) whose name ends in `.tmp`.
fn temp_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.to_string_lossy().ends_with(".tmp") {
                out.push(path);
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------
// Rapid patch / undo / reload

// Line numbers matter: HELPER's body is line 11, OTHER's body is line 13.
const SCRIPT: &str = "@SYSTEM_TITLE\r\n\
CALL HELPER\r\n\
CALL WAITER\r\n\
@WAITER\r\n\
INPUT\r\n\
PRINTFORML 結果 {RESULT}\r\n\
CALL HELPER\r\n\
CALL OTHER\r\n\
WAIT\r\n\
@HELPER\r\n\
PRINTL ヘルパー初版\r\n\
@OTHER\r\n\
PRINTL その他初版\r\n";

const HELPER_LINE: &str = "PRINTL ヘルパー初版";
const OTHER_LINE: &str = "PRINTL その他初版";

fn edit(line: usize, original: &str, replacement: &str) -> PatchEdit {
    PatchEdit { file: "erb/main.erb".into(), line_start: line, line_end: line, original: original.into(), replacement: replacement.into() }
}

fn apply(session: &mut AppSession, store: &PatchStore, edits: &[PatchEdit]) -> Result<ApplyPatchResult, IpcError> {
    let preview = patch_apply::preview_patch(session, &PatchPreviewRequest {
        epoch: session.session_epoch(), origin: PatchOrigin::QuickFix, edits: edits.to_vec(),
    })?;
    assert!(preview.applicable, "{preview:?}");
    patch_apply::apply_patch(session, store, &ApplyPatchRequest {
        epoch: session.session_epoch(), origin: PatchOrigin::QuickFix, edits: edits.to_vec(),
        bases: preview.bases, label: "stress".into(),
    })
}

fn undo(session: &mut AppSession, store: &PatchStore) {
    let epoch = session.session_epoch();
    patch_apply::undo_patch(session, store, &UndoPatchRequest { epoch, entry_id: None }).expect("undo succeeds");
}

fn reload(session: &mut AppSession) -> ReloadErbReport {
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    assert!(result.snapshot.loaded && result.snapshot.error.is_none(), "{:?}", result.snapshot.error);
    assert!(result.snapshot.pending_input.is_some(), "the game keeps waiting at INPUT: {:?}", result.report);
    result.report
}

#[test]
fn rapid_patch_undo_reload_cycles_restore_bytes_and_recover() {
    let game = TempDir::new("game");
    game.write("csv/GAMEBASE.CSV", &sjis("コード,12345\r\nバージョン,1000\r\n"));
    let original = sjis(SCRIPT);
    game.write("erb/main.erb", &original);
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);

    let mut session = AppSession::new();
    let state = session.load_game(game.0.clone(), None, false);
    assert!(state.loaded && state.error.is_none(), "{:?} {:?}", state.error, state.warnings);
    assert!(state.pending_input.is_some());
    let epoch = session.session_epoch();
    let initial_warnings = session.diagnostic_summary().warning_count;

    for i in 0..16 {
        let helper_v = format!("PRINTL ヘルパー第{i}版");
        let valid = apply(&mut session, &store, &[edit(11, HELPER_LINE, &helper_v)]).unwrap();
        assert_eq!(valid.files[0].encoding, SourceEncoding::Legacy, "Shift-JIS is kept");
        assert_eq!(valid.files[0].codepage, "Shift_JIS");
        assert_eq!(game.read("erb/main.erb"), sjis(&SCRIPT.replace(HELPER_LINE, &helper_v)), "CRLF + Shift-JIS bytes");

        if i % 4 == 3 {
            // Rapid: break, then undo everything before any reload. The files end up unchanged.
            apply(&mut session, &store, &[edit(13, OTHER_LINE, "IF 1\nPRINTL 壊れた")]).unwrap();
            undo(&mut session, &store);
            undo(&mut session, &store);
            assert_eq!(game.read("erb/main.erb"), original, "iteration {i}");
            let report = reload(&mut session);
            assert_eq!(report.outcome, ReloadOutcome::NoChanges, "iteration {i}: {report:?}");
        } else {
            let report = reload(&mut session);
            assert_eq!((report.outcome, report.fallback_reason), (ReloadOutcome::Differential, None), "iteration {i}: {report:?}");
            assert_eq!(report.swapped_functions, ["HELPER"]);

            apply(&mut session, &store, &[edit(13, OTHER_LINE, "IF 1\nPRINTL 壊れた")]).unwrap();
            let report = reload(&mut session);
            assert_eq!(report.fallback_reason, Some(ReloadFallbackReason::ParseError), "iteration {i}: {report:?}");
            assert_ne!(report.outcome, ReloadOutcome::FullReboot, "a parse error keeps the running program");

            undo(&mut session, &store);
            let report = reload(&mut session);
            assert_eq!(report.outcome, ReloadOutcome::NoChanges, "iteration {i}: back to the swapped program: {report:?}");

            undo(&mut session, &store);
            assert_eq!(game.read("erb/main.erb"), original, "iteration {i}: undo restores exact bytes");
            let report = reload(&mut session);
            assert_eq!((report.outcome, report.fallback_reason), (ReloadOutcome::Differential, None), "iteration {i}: {report:?}");
        }
        assert!(temp_files(&game.0).is_empty(), "iteration {i}: {:?}", temp_files(&game.0));
        assert_eq!(session.session_epoch(), epoch, "iteration {i}: no reboot happened");
        let summary = session.diagnostic_summary();
        assert!(summary.loaded && summary.last_error.is_none());
        assert_eq!(summary.warning_count, initial_warnings, "iteration {i}: fixed parse errors leave no stale warnings");
    }

    assert_eq!(game.read("erb/main.erb"), original);
    assert!(temp_files(&game.0).is_empty());
    let history = patch_apply::patch_history(&session, &store, None).unwrap();
    assert!(history.undo_target.is_none(), "every patch was undone");

    // The game recovered: the original HELPER / OTHER bodies run after the input.
    let before = session.get_plain_log().len();
    session.submit_text_input("7".into(), false, false);
    let log = session.get_plain_log();
    let tail = &log[before..];
    for expected in ["ヘルパー初版", "その他初版", "結果 7"] {
        assert!(tail.contains(expected), "{expected} missing from {tail:?}");
    }
    assert!(!tail.contains("壊れた") && !tail.contains("第"), "{tail:?}");
}

// ------------------------------------------------------------------------------------------------
// diag_report

#[test]
fn crash_logs_and_reports_never_leak_paths_or_keys() {
    let app_data = TempDir::new("diag");
    let game = TempDir::new("diag-game");
    let game_dir = game.0.canonicalize().unwrap_or_else(|_| game.0.clone()).to_string_lossy().into_owned();
    let raw_game_dir = game.0.to_string_lossy().into_owned();
    let api_key = "sk-test-SYNTHETIC0123456789abcdef";
    let other_key = "ZZ-synthetic-api-key-42";
    let fake_home_win = r"C:\Users\SyntheticUser\Documents\era";
    let fake_home_unix = "/home/syntheticuser/era";
    let secrets: [&str; 4] = [&game_dir, &raw_game_dir, api_key, other_key];

    let context = format!("command load_game({game_dir}) raw={raw_game_dir} home={fake_home_win} {fake_home_unix}");
    let panic = format!("index out of bounds in {raw_game_dir}/erb/main.erb; Authorization: Bearer {other_key}; key {api_key}");
    for _ in 0..(MAX_CRASH_LOGS + 3) {
        diag_report::write_crash_log(&app_data.0, &context, &panic, &secrets).unwrap();
    }
    let logs: Vec<_> = fs::read_dir(app_data.0.join("logs")).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("crash-")).collect();
    assert_eq!(logs.len(), MAX_CRASH_LOGS, "rotation keeps the newest {MAX_CRASH_LOGS}");

    let excerpt = diag_report::latest_crash_log_excerpt(&app_data.0, 8_000).expect("a crash log exists");
    let warnings = vec![format!("[Warn] {raw_game_dir}/erb/main.erb:3: undefined"), format!("[Error] {fake_home_win}\\x.erb")];
    let last_error = format!("failed to read {game_dir}");
    let input = DiagnosticReportInput {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        loaded: true,
        title: "Stress",
        epoch: 3,
        warning_count: 2,
        recent_warnings: &warnings,
        last_error: Some(&last_error),
        llm_enabled: true,
        llm_endpoint_host: Some("http://user:pass@127.0.0.1:1234/v1/chat/completions?api_key=ZZ-synthetic-api-key-42"),
        latest_crash_excerpt: Some(&excerpt),
        secrets: &secrets,
    };
    let report = diag_report::build_diagnostic_report(&input);

    // The OS user name (from the real temp/target path) must not appear either.
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let mut leaks: Vec<&str> = vec![&game_dir, &raw_game_dir, api_key, other_key, "SyntheticUser", "syntheticuser", "pass@", "/v1/chat"];
    if user.len() >= 3 && !["runner", "root"].contains(&user.as_str()) {
        leaks.push(&user);
    }
    for text in [&excerpt, &report] {
        for leak in &leaks {
            assert!(!text.contains(leak), "leaked {leak:?} in:\n{text}");
        }
    }
    for log in &logs {
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(!text.contains(api_key) && !text.contains(&raw_game_dir), "{text}");
    }
    assert!(report.contains("llm: enabled (http://127.0.0.1:1234)"), "{report}");
    assert!(report.contains("<REDACTED>") && report.contains("<USER_HOME>"), "{report}");

    // A real session summary goes through the same path.
    let mut session = AppSession::new();
    let _ = session.load_game(game.0.join("missing"), None, false);
    let summary = session.diagnostic_summary();
    let summary_dir = summary.game_dir_secret.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let summary_secrets: Vec<&str> = [summary_dir.as_str(), raw_game_dir.as_str(), game_dir.as_str()].into_iter().collect();
    let report = diag_report::build_diagnostic_report(&DiagnosticReportInput::from_summary(&summary, &summary_secrets));
    assert!(summary.last_error.is_some(), "loading a missing game sets an error");
    assert!(!report.contains(&raw_game_dir) && !report.contains("missing"), "{report}");
}
