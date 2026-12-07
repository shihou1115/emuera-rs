//! v0.1.8 Track C: differential ERB hot reload (docs/V0_1_8_CONTRACTS.md §3, §7 C).

use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicUsize, Ordering}};

use emuera_runtime::hot_reload::{Verdict, build_candidate, check_candidate, read_erb_sources};
use emuera_runtime::{CallFrame, SwapRejection};
use emuera_tauri::erb_reload::{
    ReloadErbMode, ReloadErbReport, ReloadFallbackReason as Reason, ReloadOutcome as Outcome,
};
use emuera_tauri::session::AppSession;

struct Game(PathBuf);

impl Drop for Game {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

impl Game {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target");
        let path = root.join(format!("hot-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("csv")).unwrap();
        fs::create_dir_all(path.join("erb")).unwrap();
        let game = Self(path);
        game.write("csv/GAMEBASE.CSV", "コード,12345\nバージョン,1000\n");
        game.write("erb/vars.ERH", "#DIM SAVEDATA SAVED, 3\n#DIMS PLAIN\n");
        game.write("erb/main.erb", MAIN);
        game.write("erb/other.erb", OTHER);
        game
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), format!("\u{feff}{text}")).unwrap();
    }

    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.0.join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file} does not contain {from:?}");
        fs::write(path, text.replace(from, to)).unwrap();
    }

    /// Loads the game and runs it to the `INPUT` inside `@WAITER`.
    fn start(&self) -> AppSession {
        let mut session = AppSession::new();
        let state = session.load_game(self.0.clone(), None, false);
        assert_eq!(state.error, None);
        assert!(state.pending_input.is_some(), "{:?}", state.warnings);
        session
    }
}

// SYSTEM_TITLE -> OUTER -> WAITER (waiting for input). HELPER and VALUE run only afterwards,
// except for the first HELPER call before the wait (so its arguments are already parsed).
const MAIN: &str = "\
@SYSTEM_TITLE
FLAG:0 = 10
SAVED:1 = 41
PLAIN = \"kept\"
ADDVOIDCHARA
CFLAG:0:1 = 77
CALL HELPER
CALL OUTER
@OUTER
#DIM DYNAMIC DYN
#DIM KEPT
DYN = 5
KEPT = 6
CALL WAITER
PRINTFORML outer {DYN} {KEPT}
SAVEDATA 0, \"memo\"
CALL HELPER
PRINTFORML value {VALUE()}
WAIT
@WAITER
INPUT
PRINTFORML got {RESULT}
";

const OTHER: &str = "\
@HELPER
#DIM TALLY
TALLY += 1
PRINTFORML helper v1 {TALLY}
@VALUE
#FUNCTION
RETURNF 1
";

fn reload(session: &mut AppSession) -> ReloadErbReport {
    session.reload_erb_with(ReloadErbMode::Differential).report
}

fn eval(session: &mut AppSession, expr: &str) -> String {
    session.process_mut().unwrap().eval_debug_expr(expr).unwrap()
}

fn frames(session: &mut AppSession) -> Vec<CallFrame> {
    session.process_mut().unwrap().state().frames().to_vec()
}

fn assert_fallback(report: &ReloadErbReport, reason: Reason, blocking: &[&str]) {
    assert_eq!((report.outcome, report.fallback_reason), (Outcome::FullReboot, Some(reason)), "{report:?}");
    assert_eq!(report.blocking_functions, blocking, "{report:?}");
}

#[test]
fn body_only_change_swaps_and_keeps_state() {
    let game = Game::new();
    let mut session = game.start();
    // Values changed at the prompt must survive (a reboot would rerun SYSTEM_TITLE).
    session.process_mut().unwrap().run_debug_command("FLAG:0 = 99", false).unwrap();
    let before = session.get_session_state();
    let stack = frames(&mut session);
    let load_seq = session.load_seq();

    game.edit("erb/other.erb", "helper v1", "helper v2");
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    let report = result.report;
    assert_eq!((report.outcome, report.fallback_reason), (Outcome::Differential, None), "{report:?}");
    assert_eq!(report.swapped_functions, ["HELPER"]);
    assert_eq!(report.changed_files, ["erb/other.erb"]);
    assert_eq!(report.changed_files_omitted, 0);
    assert_eq!(result.snapshot.epoch, before.epoch);
    assert_eq!(session.load_seq(), load_seq);
    assert_eq!(result.snapshot.pending_input, before.pending_input);
    assert_eq!(result.snapshot.lines.len(), before.lines.len());
    assert_eq!(frames(&mut session), stack);
    assert_eq!(session.process_mut().unwrap().game().program.generation(), 1);
    for (expr, value) in [("FLAG:0", "99"), ("SAVED:1", "41"), ("PLAIN", "\"kept\""), ("CHARANUM", "1"), ("CFLAG:0:1", "77")] {
        assert_eq!(eval(&mut session, expr), value, "{expr}");
    }

    session.submit_text_input("3".into(), false, false);
    let log = session.get_plain_log();
    // New body, old STATIC private (TALLY is 2 on the second call) and old dynamic privates.
    for expected in ["got 3", "outer 5 6", "helper v1 1", "helper v2 2", "value 1"] {
        assert!(log.contains(expected), "{expected}: {log}");
    }

    // The new fingerprint is the baseline of the next reload.
    let again = reload(&mut session);
    assert_eq!((again.outcome, again.fallback_reason), (Outcome::NoChanges, None));
    assert!(again.changed_files.is_empty());
}

#[test]
fn unchanged_sources_do_nothing() {
    let game = Game::new();
    let mut session = game.start();
    let epoch = session.session_epoch();
    let report = reload(&mut session);
    assert_eq!((report.requested, report.outcome, report.fallback_reason), (ReloadErbMode::Differential, Outcome::NoChanges, None));
    assert_eq!(session.session_epoch(), epoch);
    // Rewriting the same bytes is not a change either.
    game.write("erb/other.erb", OTHER);
    assert_eq!(reload(&mut session).outcome, Outcome::NoChanges);
}

#[test]
fn lines_inserted_above_the_running_function_only_move_it() {
    let game = Game::new();
    let mut session = game.start();
    let trace = session.process_mut().unwrap().debug_trace_text();
    game.edit("erb/main.erb", "@SYSTEM_TITLE\n", "; comment\n\n@SYSTEM_TITLE\n");
    let report = reload(&mut session);
    assert_eq!(report.outcome, Outcome::Differential, "{report:?}");
    assert!(report.swapped_functions.is_empty(), "{report:?}");
    // INPUT was on line 21 and is now on line 23; the callers' return positions move too.
    assert!(trace.contains("行番号:21") && trace.contains("main.erb:9行目"), "{trace}");
    let moved = session.process_mut().unwrap().debug_trace_text();
    assert!(moved.contains("行番号:23") && moved.contains("main.erb:11行目"), "{moved}");
    session.submit_text_input("8".into(), false, false);
    assert!(session.get_plain_log().contains("got 8"));
}

#[test]
fn changed_function_on_the_stack_is_an_active_frame() {
    // The waiting function, and a caller that execution returns into.
    for (from, to, label) in [("got {RESULT}", "received {RESULT}", "WAITER"), ("outer {DYN}", "OUTER {DYN}", "OUTER")] {
        let game = Game::new();
        let mut session = game.start();
        let epoch = session.session_epoch();
        session.process_mut().unwrap().run_debug_command("FLAG:0 = 99", false).unwrap();
        game.edit("erb/main.erb", from, to);
        let report = reload(&mut session);
        assert_fallback(&report, Reason::ActiveFrame, &[label]);
        assert!(session.session_epoch() > epoch);
        assert_eq!(eval(&mut session, "FLAG:0"), "10", "the game restarted");
    }
}

#[test]
fn changed_event_function_under_the_cursor_is_an_active_frame() {
    let game = Game::new();
    game.edit("erb/main.erb", "CALL OUTER\n", "CALLEVENT EVENTBUY\nCALL OUTER\n");
    game.write("erb/event.erb", "@EVENTBUY\n#PRI\nINPUT\nPRINTL first\n@EVENTBUY\nPRINTL second\n");
    let mut session = game.start();
    assert!(session.process_mut().unwrap().state().frames().iter().any(|f| f.event.is_some()));
    // A later handler of the same event has not started yet and can be swapped.
    game.edit("erb/event.erb", "PRINTL second", "PRINTL second v2");
    assert_eq!(reload(&mut session).outcome, Outcome::Differential);
    game.edit("erb/event.erb", "PRINTL first", "PRINTL first v2");
    assert_fallback(&reload(&mut session), Reason::ActiveFrame, &["EVENTBUY"]);
}

#[test]
fn parse_error_keeps_the_running_program() {
    let game = Game::new();
    let mut session = game.start();
    let epoch = session.session_epoch();
    let stack = frames(&mut session);
    game.edit("erb/other.erb", "PRINTFORML helper v1 {TALLY}", "IF 1\nPRINTFORML broken");
    for _ in 0..2 {
        let result = session.reload_erb_with(ReloadErbMode::Differential);
        let report = result.report;
        assert_eq!((report.outcome, report.fallback_reason), (Outcome::NoChanges, Some(Reason::ParseError)), "{report:?}");
        assert!(report.warning_count > 0);
        assert!(result.snapshot.warnings.iter().any(|w| w.message.contains("ENDIF")), "{:?}", result.snapshot.warnings);
        assert_eq!(report.changed_files, ["erb/other.erb"]);
        assert_eq!(session.session_epoch(), epoch);
        assert_eq!(frames(&mut session), stack);
        assert_eq!(session.process_mut().unwrap().game().program.generation(), 0);
    }
    // Fixing the file reloads differentially and drops nothing but the stale script warnings.
    game.edit("erb/other.erb", "IF 1\nPRINTFORML broken", "PRINTFORML helper v3");
    assert_eq!(reload(&mut session).outcome, Outcome::Differential);
    session.submit_text_input("1".into(), false, false);
    assert!(session.get_plain_log().contains("helper v3"));
}

#[test]
fn parse_error_is_detected_when_warnings_are_hidden() {
    let game = Game::new();
    game.write("emuera.config", "表示する最低警告レベル:3");
    let mut session = game.start();
    game.edit("erb/other.erb", "PRINTFORML helper v1 {TALLY}", "IF 1\nPRINTFORML broken");
    let report = reload(&mut session);
    assert_eq!(report.fallback_reason, Some(Reason::ParseError), "{report:?}");
}

#[test]
fn existing_errors_that_only_move_do_not_block_and_fixed_ones_disappear() {
    let game = Game::new();
    game.write("erb/broken.erb", "@BROKEN\nIF 1\n");
    let mut session = game.start();
    let broken = |state: &emuera_tauri::session::SessionSnapshot| {
        state.warnings.iter().filter(|w| w.message.contains("ENDIF")).count()
    };
    assert_eq!(broken(&session.get_session_state()), 1);

    game.edit("erb/broken.erb", "@BROKEN\n", "; moved\n@BROKEN\n");
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    assert_eq!(result.report.outcome, Outcome::Differential, "{:?}", result.report);
    assert_eq!(broken(&result.snapshot), 1);

    game.edit("erb/broken.erb", "IF 1\n", "IF 1\nENDIF\n");
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    assert_eq!(result.report.outcome, Outcome::Differential, "{:?}", result.report);
    assert_eq!(broken(&result.snapshot), 0);
}

#[test]
fn requested_full_reload_reboots() {
    let game = Game::new();
    let mut session = game.start();
    let load_seq = session.load_seq();
    let report = session.reload_erb_with(ReloadErbMode::Full).report;
    assert_eq!(report.requested, ReloadErbMode::Full);
    assert_fallback(&report, Reason::Requested, &[]);
    assert_eq!(session.load_seq(), load_seq + 1);
}

type Change = fn(&Game);

#[test]
fn changes_outside_erb_bodies_fall_back() {
    let cases: [(Reason, Change); 5] = [
        (Reason::ErhChanged, |g| g.write("erb/vars.ERH", "#DIM SAVEDATA SAVED, 4\n#DIMS PLAIN\n")),
        (Reason::CsvChanged, |g| g.write("csv/GAMEBASE.CSV", "コード,12345\nバージョン,1001\n")),
        (Reason::ConfigChanged, |g| g.write("emuera.config", "MaxLog:4000")),
        (Reason::FileSetChanged, |g| g.write("erb/added.erb", "@ADDED\n")),
        (Reason::FileSetChanged, |g| fs::rename(g.0.join("erb/other.erb"), g.0.join("erb/renamed.erb")).unwrap()),
    ];
    for (reason, change) in cases {
        let game = Game::new();
        let mut session = game.start();
        change(&game);
        let report = reload(&mut session);
        assert_fallback(&report, reason, &[]);
        // The reboot recorded the new files.
        assert_eq!(reload(&mut session).outcome, Outcome::NoChanges, "{reason:?}");
    }
}

#[test]
fn changed_function_declaration_falls_back() {
    let game = Game::new();
    let mut session = game.start();
    game.edit("erb/other.erb", "#FUNCTION\nRETURNF 1", "#FUNCTIONS\nRETURNF \"1\"");
    // The caller formats an integer; keep it valid for the new type.
    game.edit("erb/main.erb", "value {VALUE()}", "value %VALUE()%");
    assert_fallback(&reload(&mut session), Reason::DeclarationChanged, &[]);
}

#[test]
fn changed_chara_data_declaration_is_reported_by_the_candidate_check() {
    // Through `reload_erb` an ERH edit is already `ErhChanged`; this is the §3.4 rule 2 guard.
    let game = Game::new();
    let mut session = game.start();
    game.write("erb/vars.ERH", "#DIM SAVEDATA SAVED, 3\n#DIMS PLAIN\n#DIM CHARADATA PER_CHARA\n");
    let process = session.process_mut().unwrap();
    let (sources, _) = read_erb_sources(process.game()).unwrap();
    let candidate = build_candidate(process.game(), &sources).unwrap();
    let verdict = check_candidate(process.game(), process.state(), &[], &candidate);
    assert!(matches!(verdict, Verdict::Reject { reason: SwapRejection::CharaDataChanged, .. }), "{verdict:?}");
    assert_eq!(Reason::from(SwapRejection::CharaDataChanged), Reason::CharaDataChanged);
    assert_eq!(process.game().var_data.user_def_chara_defs.len(), 0, "a candidate has no side effect");
}

#[test]
fn changed_signature_falls_back() {
    for (from, to, label) in [
        ("@HELPER\n", "@HELPER, ARG\n", "HELPER"),
        ("@VALUE\n", "@ADDED\n@VALUE\n", "ADDED"),
    ] {
        let game = Game::new();
        let mut session = game.start();
        game.edit("erb/other.erb", from, to);
        assert_fallback(&reload(&mut session), Reason::SignatureChanged, &[label]);
    }
}

#[test]
fn changed_private_storage_falls_back() {
    for to in ["#DIM TALLY, 2\n", "#DIM TALLY\n#DIM EXTRA\n", "#DIM TALLY\n#LOCALSIZE 4\n"] {
        let game = Game::new();
        let mut session = game.start();
        game.edit("erb/other.erb", "#DIM TALLY\n", to);
        assert_fallback(&reload(&mut session), Reason::PrivateDimChanged, &["HELPER"]);
    }
}

#[test]
fn reload_without_a_running_process_reports_not_running() {
    let mut empty = AppSession::new();
    let result = empty.reload_erb_with(ReloadErbMode::Differential);
    assert_fallback(&result.report, Reason::NotRunning, &[]);
    assert!(!result.snapshot.loaded);

    // A game that failed to load is retried from scratch.
    let game = Game::new();
    game.write("erb/vars.ERH", "not a directive\n");
    let mut session = AppSession::new();
    assert!(!session.load_game(game.0.clone(), None, false).loaded);
    game.write("erb/vars.ERH", "#DIM SAVEDATA SAVED, 3\n#DIMS PLAIN\n");
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    assert_fallback(&result.report, Reason::NotRunning, &[]);
    assert!(result.snapshot.loaded);
}

#[test]
fn unreadable_source_is_an_internal_failure() {
    let game = Game::new();
    let mut session = game.start();
    #[cfg(windows)]
    let _lock = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).open(game.0.join("erb/other.erb")).unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = game.0.join("erb/other.erb");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&path).is_ok() {
            return; // running as root
        }
    }
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    assert_fallback(&result.report, Reason::Internal, &[]);
    assert!(result.snapshot.warnings.iter().any(|w| w.message.starts_with("差分再読込の内部エラー")));
}

#[test]
fn save_after_a_swap_is_byte_identical_to_a_save_without_reload() {
    let save_after_input = |reload_first: bool| {
        let game = Game::new();
        let mut session = game.start();
        if reload_first {
            game.edit("erb/other.erb", "helper v1", "helper v2");
            assert_eq!(reload(&mut session).outcome, Outcome::Differential);
        }
        session.submit_text_input("3".into(), false, false);
        let save = [game.0.join("save00.sav"), game.0.join("sav/save00.sav")]
            .into_iter().find(|p| p.is_file()).expect("SAVEDATA wrote a file");
        fs::read(save).unwrap()
    };
    assert_eq!(save_after_input(true), save_after_input(false));
}

#[test]
fn report_serializes_with_the_contract_names() {
    let game = Game::new();
    let mut session = game.start();
    game.edit("erb/other.erb", "@HELPER\n", "@HELPER, ARG\n");
    let result = session.reload_erb_with(ReloadErbMode::Differential);
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["report"]["requested"], "differential");
    assert_eq!(json["report"]["outcome"], "full_reboot");
    assert_eq!(json["report"]["fallback_reason"], "signature_changed");
    assert_eq!(json["report"]["blocking_functions"][0], "HELPER");
    assert_eq!(json["snapshot"]["loaded"], true);
}
