//! v0.1.9 Track 1B: long-session soak and malformed-input stability tests.
//!
//! * a 1,000+ turn interactive session (`PRINTFORML`, clickable `[n]` menu, `INPUT`,
//!   `CLEARLINE`, `SAVEDATA` / `LOADDATA`) must stay panic-free, keep exact variable state and
//!   keep the console line buffer bounded by `max_log`;
//! * corrupt / truncated `.sav` files, undecodable `.erb` / `.csv` bytes and deeply nested
//!   expressions must produce errors or diagnostics, never a panic.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use emuera_data::VariableCode;
use emuera_runtime::{HeadlessConsole, InputResponse, Process, RunOutcome, RuntimeGame};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "emuera-soak-{tag}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create {}: {error}", path.display()),
            }
        }
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bom(text: &str) -> Vec<u8> {
    format!("\u{feff}{text}").into_bytes()
}

/// A game directory with a minimal `GAMEBASE.CSV` and the given `erb/main.erb`.
fn game(script: &str) -> TempDir {
    let root = TempDir::new("game");
    root.write("csv/GAMEBASE.CSV", &bom("コード,12345\nバージョン,1000\n"));
    root.write("erb/main.erb", &bom(script));
    root
}

fn boot(root: &Path, saves: &Path, max_log: i32) -> Result<Process, String> {
    let mut game = RuntimeGame::load_from_dir(root, Some(saves.to_owned()), false, false).map_err(|e| e.to_string())?;
    game.config.max_log = max_log;
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().map_err(|e| e.to_string())?;
    Ok(process)
}

/// Picks "start" (0) on the built-in title menu, so `@EVENTFIRST` runs next.
fn past_title(process: &mut Process) {
    let outcome = process.run(1_000_000).expect("title runs");
    assert!(matches!(outcome, RunOutcome::WaitInput(_)), "expected the title menu, got {outcome:?}");
    process.submit_input(InputResponse::Int(0)).expect("title accepts 0");
}

fn flags(process: &Process) -> [i64; 4] {
    let f = process.game().var_data.int_1d(VariableCode::FLAG);
    [f[0], f[1], f[2], f[3]]
}

// ------------------------------------------------------------------------------------------------
// 1,000-turn soak

const SOAK_SCRIPT: &str = r#"
@EVENTFIRST
CALL MAINLOOP

@EVENTLOAD
PRINTFORML ロード完了 進行{FLAG:0}
CALL MAINLOOP

@MAINLOOP
$LOOP
FLAG:3 += 1
PRINTFORML ターン{FLAG:3} 進行{FLAG:0} 合計{FLAG:1} セーブ{FLAG:2}
PRINTL [0] 進む  [1] セーブ  [2] ロード
INPUT
CLEARLINE 1
SELECTCASE RESULT
    CASE 0
        FLAG:0 += 1
        FLAG:1 += FLAG:0
    CASE 1
        FLAG:2 += 1
        SAVEDATA 0, "soak"
    CASE 2
        LOADDATA 0
    CASEELSE
        PRINTL 無効な入力
ENDSELECT
GOTO LOOP
"#;

const SOAK_TURNS: usize = 1_200;
const SOAK_MAX_LOG: i32 = 500;

/// Rust model of the script's FLAG:0..=3 and the slot-0 save.
#[derive(Default)]
struct Model {
    flags: [i64; 4],
    saved: Option<[i64; 4]>,
}

#[test]
fn thousand_turn_soak_keeps_state_exact_and_console_bounded() {
    let root = game(SOAK_SCRIPT);
    let saves = TempDir::new("saves");
    let started = Instant::now();
    let mut process = boot(&root.0, &saves.0, SOAK_MAX_LOG).expect("soak fixture loads");
    past_title(&mut process);
    let mut model = Model::default();
    let mut max_lines = 0usize;
    let (mut saves_done, mut loads_done, mut invalid_done) = (0, 0, 0);

    for turn in 0..SOAK_TURNS {
        let outcome = process.run(1_000_000).unwrap_or_else(|e| panic!("turn {turn}: {e}"));
        let RunOutcome::WaitInput(request) = outcome else {
            panic!("turn {turn}: expected input, got {outcome:?}");
        };
        // The prompt increments FLAG:3 before waiting.
        model.flags[3] += 1;
        assert_eq!(flags(&process), model.flags, "turn {turn}: state drifted");

        let choice = match turn {
            t if t % 97 == 50 => 7, // invalid choice: handled by CASEELSE
            t if t % 11 == 5 && model.saved.is_some() => 2,
            t if t % 7 == 3 => 1,
            _ => 0,
        };
        let response = InputResponse::Int(choice);
        assert!(request.accepts(&response), "turn {turn}: {request:?}");
        process.submit_input(response).unwrap_or_else(|e| panic!("turn {turn}: submit: {e}"));
        match choice {
            0 => {
                model.flags[0] += 1;
                model.flags[1] += model.flags[0];
            }
            1 => {
                model.flags[2] += 1;
                model.saved = Some(model.flags);
                saves_done += 1;
            }
            2 => {
                model.flags = model.saved.expect("load only after a save");
                loads_done += 1;
            }
            _ => invalid_done += 1,
        }
        max_lines = max_lines.max(process.console().display_lines().len());
    }

    // Final state, after the last submitted input is processed.
    let RunOutcome::WaitInput(_) = process.run(1_000_000).unwrap() else { panic!("expected the next prompt") };
    model.flags[3] += 1;
    assert_eq!(flags(&process), model.flags);
    assert!(saves_done > 50 && loads_done > 50 && invalid_done > 5, "{saves_done} saves, {loads_done} loads, {invalid_done} invalid");

    // The display log is bounded by max_log even though > 2,400 lines were printed.
    let lines = process.console().display_lines().len();
    assert!(max_lines <= SOAK_MAX_LOG as usize, "display lines grew to {max_lines}");
    assert!(lines > 10, "the log still holds recent output ({lines})");
    let log = process.console().plain_log_text();
    assert!(log.contains("[0] 進む") && log.contains(&format!("ターン{}", model.flags[3])), "recent turns are visible");

    let errors: Vec<_> = process.game().diag.warnings().iter()
        .filter(|w| w.level >= emuera_core::WarningLevel::Error).collect();
    assert!(errors.is_empty(), "{errors:#?}");

    let elapsed = started.elapsed();
    eprintln!("soak: {SOAK_TURNS} turns ({saves_done} saves, {loads_done} loads) in {elapsed:?}, max display lines {max_lines}");
    // Generous bound for slow CI runners; locally this runs well under 3 s in debug.
    assert!(elapsed < Duration::from_secs(60), "soak took {elapsed:?}");
}

// ------------------------------------------------------------------------------------------------
// Malformed save files

const SAVE_SCRIPT: &str = r#"
@EVENTFIRST
FLAG:0 = 1234
FLAG:1 = 5678
SAVEDATA 0, "valid"
QUIT
"#;

/// Writes a valid slot-0 save with the given format and returns (game, saves, process, bytes).
fn valid_save(binary: bool) -> (TempDir, TempDir, Process, PathBuf, Vec<u8>) {
    let root = game(SAVE_SCRIPT);
    let saves = TempDir::new("badsave");
    let mut game = RuntimeGame::load_from_dir(&root.0, Some(saves.0.clone()), false, false).unwrap();
    game.config.system_save_in_binary = binary;
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    past_title(&mut process);
    assert_eq!(process.run(1_000_000).unwrap(), RunOutcome::Quit);
    let game = process.game();
    let path = emuera_runtime::save_load::save_file_path(&saves.0, &game.config, 0).unwrap();
    let bytes = fs::read(&path).unwrap();
    assert!(!bytes.is_empty());
    (root, saves, process, path, bytes)
}

fn try_load(process: &mut Process, base: &Path) -> Result<(), String> {
    let game = process.game_mut();
    emuera_runtime::save_load::load_from(base, 0, &game.config, &game.replace, &game.constant, &game.idents, &mut game.var_data)
        .map_err(|e| e.to_string())
}

#[test]
fn corrupt_truncated_and_wrong_magic_saves_fail_gracefully() {
    for binary in [false, true] {
        let (_root, saves, mut process, path, valid) = valid_save(binary);
        // Sanity: the untouched save loads.
        process.game_mut().var_data.int_1d_mut(VariableCode::FLAG)[0] = 0;
        try_load(&mut process, &saves.0).expect("valid save loads");
        assert_eq!(flags(&process)[..2], [1234, 5678]);

        let mut garbage = b"NOT A SAVE FILE\x00\xFF\xFE".to_vec();
        garbage.extend((0..200u32).map(|i| (i * 37 % 251) as u8));
        let mut wrong_magic = valid.clone();
        for byte in wrong_magic.iter_mut().take(8) {
            *byte ^= 0x5A;
        }
        for (name, bytes) in [("empty", Vec::new()), ("garbage", garbage), ("wrong magic", wrong_magic)] {
            fs::write(&path, &bytes).unwrap();
            process.game_mut().var_data.int_1d_mut(VariableCode::FLAG)[0] = -1;
            let result = try_load(&mut process, &saves.0);
            assert!(result.is_err(), "binary={binary} {name}: expected an error");
            assert_eq!(flags(&process)[0], -1, "binary={binary} {name}: a failed load leaves variables untouched");
            // The save browser path must not panic either.
            let game = process.game();
            let _ = emuera_runtime::save_load::check_data(&saves.0, 0, &game.config, &game.var_data);
        }

        // Every truncation point (sampled) and some bit flips: error or success, never a panic,
        // and on error the variables are unchanged.
        let step = (valid.len() / 64).max(1);
        let mut cases: Vec<Vec<u8>> = (0..valid.len()).step_by(step).map(|n| valid[..n].to_vec()).collect();
        for pos in (0..valid.len()).step_by(step.max(3)) {
            let mut flipped = valid.clone();
            flipped[pos] = !flipped[pos];
            cases.push(flipped);
        }
        for (i, bytes) in cases.iter().enumerate() {
            fs::write(&path, bytes).unwrap();
            process.game_mut().var_data.int_1d_mut(VariableCode::FLAG)[0] = -7;
            if try_load(&mut process, &saves.0).is_err() {
                assert_eq!(flags(&process)[0], -7, "binary={binary} case {i}: partial load leaked");
            }
            let game = process.game();
            let _ = emuera_runtime::save_load::check_data(&saves.0, 0, &game.config, &game.var_data);
        }
    }
}

#[test]
fn script_loaddata_of_a_corrupt_save_does_not_panic() {
    let root = game("@EVENTFIRST\nSIF CHKDATA(0) == 0\n    LOADDATA 0\nPRINTL survived\nQUIT\n@EVENTLOAD\nPRINTL loaded\nQUIT\n");
    let saves = TempDir::new("chk");
    let mut process = boot(&root.0, &saves.0, 500).unwrap();
    let path = emuera_runtime::save_load::save_file_path(&saves.0, &process.game().config, 0).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"\x00\x01garbage-save\xFF").unwrap();
    past_title(&mut process);
    // Either the script runs to QUIT or the runtime reports an error: no panic, no hang.
    let _ = process.run(1_000_000);
}

// ------------------------------------------------------------------------------------------------
// Undecodable sources

/// Loads and briefly runs a game whose files are raw bytes. Panics only if the runtime panics.
fn load_and_run(files: &[(&str, &[u8])]) -> Result<(), String> {
    let root = TempDir::new("bytes");
    for (rel, bytes) in files {
        root.write(rel, bytes);
    }
    let saves = TempDir::new("bytes-saves");
    let mut process = boot(&root.0, &saves.0, 500)?;
    for _ in 0..3 {
        match process.run(100_000).map_err(|e| e.to_string())? {
            RunOutcome::WaitInput(_) => process.submit_input(InputResponse::Int(0)).map_err(|e| e.to_string())?,
            RunOutcome::Quit => break,
            _ => {}
        }
    }
    Ok(())
}

#[test]
fn invalid_utf8_and_truncated_shift_jis_sources_do_not_panic() {
    let gamebase = bom("コード,12345\n");
    let (sjis_line, _, _) = encoding_rs::SHIFT_JIS.encode("PRINTL 日本語の行\n");
    let mut truncated_sjis = b"@EVENTFIRST\r\n".to_vec();
    truncated_sjis.extend_from_slice(&sjis_line);
    truncated_sjis.extend_from_slice(b"PRINTL \x82"); // lead byte without its trail byte at EOF
    let mut sjis_mid = b"@EVENTFIRST\r\nPRINTL \x82\r\nPRINTL \x83\x20\r\nQUIT\r\n".to_vec();
    sjis_mid.extend_from_slice(&sjis_line);
    let invalid_utf8_bom = [&b"\xEF\xBB\xBF@EVENTFIRST\nPRINTL \xC3\x28 \xF0\x28\x8C\x28 \xFF\nQUIT\n"[..]].concat();
    let utf16_looking = b"\xFF\xFE@\x00E\x00V\x00\x00\xD8".to_vec(); // UTF-16LE BOM + lone surrogate
    let binary_noise: Vec<u8> = (0..512u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();

    let erb_cases: [(&str, &[u8]); 5] = [
        ("truncated sjis", &truncated_sjis),
        ("sjis mid-line", &sjis_mid),
        ("invalid utf8 with bom", &invalid_utf8_bom),
        ("utf16 bom + lone surrogate", &utf16_looking),
        ("binary noise", &binary_noise),
    ];
    for (name, erb) in erb_cases {
        let result = load_and_run(&[("csv/GAMEBASE.CSV", &gamebase), ("erb/main.erb", erb)]);
        eprintln!("erb {name}: {result:?}");
    }

    let quit = bom("@EVENTFIRST\nQUIT\n");
    let csv_cases: [(&str, &str, &[u8]); 4] = [
        ("gamebase noise", "csv/GAMEBASE.CSV", &binary_noise),
        ("gamebase truncated sjis", "csv/GAMEBASE.CSV", b"\x83R\x81[\x83h,1\r\n\x83o\x81"),
        ("chara invalid utf8", "csv/CHARA0.CSV", b"\xEF\xBB\xBF\xE7\x95\xAA\xE5\x8F,0\n\xFF\xFE,\xC3\n"),
        ("variable size garbage", "csv/VariableSize.CSV", b"\xEF\xBB\xBFFLAG,\xFF\xFF\nCFLAG,-99999999999999999999\n,,,\n"),
    ];
    for (name, rel, bytes) in csv_cases {
        let mut files: Vec<(&str, &[u8])> = vec![(rel, bytes), ("erb/main.erb", &quit)];
        if rel != "csv/GAMEBASE.CSV" {
            files.push(("csv/GAMEBASE.CSV", &gamebase));
        }
        let result = load_and_run(&files);
        eprintln!("csv {name}: {result:?}");
    }
}

// ------------------------------------------------------------------------------------------------
// Deep nesting

#[test]
fn deeply_nested_expressions_evaluate_or_are_rejected() {
    for depth in [64usize, 128] {
        let parens = format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
        let mut sum = String::from("1");
        for _ in 1..depth {
            sum = format!("(1+{sum})");
        }
        let script = format!("@EVENTFIRST\nFLAG:0 = {parens}\nFLAG:1 = {sum}\nQUIT\n");
        let root = game(&script);
        let saves = TempDir::new("nest");
        let mut process = match boot(&root.0, &saves.0, 500) {
            Ok(process) => process,
            Err(error) => {
                eprintln!("depth {depth}: rejected at load: {error}");
                continue;
            }
        };
        past_title(&mut process);
        match process.run(1_000_000) {
            Ok(RunOutcome::Quit) => {
                let errors = process.game().diag.warnings().iter()
                    .any(|w| w.level >= emuera_core::WarningLevel::Error);
                if errors {
                    eprintln!("depth {depth}: rejected with diagnostics");
                } else {
                    assert_eq!(flags(&process)[..2], [1, depth as i64], "depth {depth}");
                    eprintln!("depth {depth}: evaluated");
                }
            }
            other => eprintln!("depth {depth}: rejected at run: {other:?}"),
        }
    }

    // Unbalanced nesting is a diagnostic, not a crash.
    let root = game(&format!("@EVENTFIRST\nFLAG:0 = {}1\nQUIT\n", "(".repeat(100)));
    let saves = TempDir::new("nest-bad");
    if let Ok(mut process) = boot(&root.0, &saves.0, 500) {
        let _ = process.run(1_000_000);
        let _ = process.submit_input(InputResponse::Int(0));
        let _ = process.run(1_000_000);
    }
}
