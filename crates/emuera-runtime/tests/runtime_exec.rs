use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use emuera_core::{Config, DiagnosticSink, RenameMap, ReplaceConfig, Sfmt19937, WarningLevel};
use emuera_data::{ConstantData, GameBase, VariableCode, VariableData};
use emuera_runtime::{
    HeadlessConsole, InputResponse, InputType, Process, RunOutcome, RuntimeGame, SystemStateCode,
};
use emuera_script::{ErbLoadOptions, ErbLoader, HeaderFileLoader, IdentifierDictionary};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "emuera-runtime-{}-{}",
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
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove test directory");
    }
}

fn boot(root: &Path, saves: &TempDir, binary: Option<bool>) -> Process {
    boot_with_console(root, saves, binary, Box::new(HeadlessConsole::new()))
}

fn boot_with_console(
    root: &Path,
    saves: &TempDir,
    binary: Option<bool>,
    console: Box<dyn emuera_runtime::RuntimeConsole>,
) -> Process {
    let csv = root.join("csv");
    let erb = root.join("erb");
    let mut diag = DiagnosticSink::new(1, false);
    let mut config = Config::load_from_dir(root, &csv, false, &mut diag).unwrap();
    // setting.json, as Process::load_with_options applies it
    config.use_scoped_variable_instruction = emuera_core::SettingJson::load_from_dir(root, &mut diag).use_scoped_variable_instruction;
    if let Some(binary) = binary {
        config.auto_save = false;
        config.system_save_in_binary = binary;
    }
    let mut replace = ReplaceConfig::default();
    if config.use_replace_file {
        replace
            .load_from_file(&csv.join("_Replace.csv"), config.use_language, &mut diag)
            .unwrap();
    }
    let rename = if config.use_rename_file {
        RenameMap::load_from_file(&csv.join("_Rename.csv"), config.use_language).unwrap()
    } else {
        RenameMap::default()
    };
    let base = GameBase::load_from_csv(&csv.join("GAMEBASE.CSV"), &config, &mut diag).unwrap();
    let constant = ConstantData::load_data(&csv, &config, &mut diag).unwrap();
    let mut var_data = VariableData::new(base, &constant, &replace);
    let mut idents = IdentifierDictionary::new(&config, &constant);
    let headers = HeaderFileLoader::load_header_files(
        &erb, &config, &replace, &rename, &constant, &mut var_data, &mut idents, &mut diag,
    )
    .unwrap();
    let (program, _) = ErbLoader::load_erb_dir(
        &erb, &config, &replace, &rename, &constant, &mut var_data, &mut idents, &mut diag,
        ErbLoadOptions::default(),
    )
    .unwrap();
    assert!(!headers.had_error);
    let game = RuntimeGame {
        setting: emuera_core::SettingJson::default(),
        contents: emuera_runtime::ContentStore::default(),
        config,
        replace,
        constant,
        var_data,
        idents,
        program,
        diag,
        rng: Sfmt19937::from_seed(42),
        game_dir: root.to_owned(),
        save_dir: Some(saves.0.clone()),
        debug_mode: false,
    };
    let mut process = Process::new(game, console);
    process.begin_title().unwrap();
    process
}

fn assert_no_errors(process: &Process) {
    let errors: Vec<_> = process
        .game()
        .diag
        .warnings()
        .iter()
        .filter(|warning| warning.level >= WarningLevel::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

fn fixture(script: &str, header: &str, binary: bool) -> (TempDir, TempDir, Process) {
    fixture_with_console(script, header, binary, Box::new(HeadlessConsole::new()))
}

fn fixture_with_console(
    script: &str,
    header: &str,
    binary: bool,
    console: Box<dyn emuera_runtime::RuntimeConsole>,
) -> (TempDir, TempDir, Process) {
    let root = TempDir::new();
    let saves = TempDir::new();
    fs::create_dir(root.0.join("csv")).unwrap();
    fs::create_dir(root.0.join("erb")).unwrap();
    for (file, content) in [
        ("csv/GAMEBASE.CSV", "コード,12345\nバージョン,1000\n"),
        ("csv/TRAIN.CSV", "0,Train\n"),
        ("csv/CHARA0.CSV", "番号,0\n名前,Master\n"),
        ("csv/CHARA1.CSV", "番号,1\n名前,Guest\n"),
        ("erb/test.erh", header),
        ("erb/test.erb", script),
    ] {
        // A UTF-8 BOM makes the fixture independent of the machine's configured code page.
        fs::write(root.0.join(file), format!("\u{feff}{content}")).unwrap();
    }
    // Emuera.NET's VARI / VARS statements exist only with setting.json's
    // UseScopedVariableInstruction (off by default), so scripts using them turn it on.
    if script.lines().any(|l| l.trim_start().starts_with("VARI ") || l.trim_start().starts_with("VARS ")) {
        fs::write(root.0.join("setting.json"), r#"{"UseScopedVariableInstruction":true}"#).unwrap();
    }
    let process = boot_with_console(&root.0, &saves, Some(binary), console);
    (root, saves, process)
}

fn run(process: &mut Process) -> RunOutcome {
    assert_no_errors(process);
    let outcome = process.run(1_000_000).unwrap();
    assert_no_errors(process);
    outcome
}

fn wait(process: &mut Process, response: InputResponse) {
    let RunOutcome::WaitInput(request) = run(process) else {
        panic!("expected input in {:?}", process.state().system_state());
    };
    assert!(
        request.accepts(&response),
        "{request:?} rejected {response:?}"
    );
    process.submit_input(response).unwrap();
}

fn quit(process: &mut Process) {
    assert_eq!(run(process), RunOutcome::Quit);
}

fn flags(process: &Process, count: usize) -> &[i64] {
    &process.game().var_data.int_1d(VariableCode::FLAG)[..count]
}

#[test]
fn private_loop_counters_use_live_values_and_respect_indices() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
#DIM DYNAMIC OUTER
#DIM STATIC INNER, 2
FOR OUTER, 0, 4
    FOR INNER, 0, 4
        FLAG:0 += OUTER + INNER
        INNER++
    NEXT
    OUTER++
NEXT
FLAG:1 = OUTER
FLAG:2 = INNER
FOR INNER:1, 3, 0, -1
    FLAG:3 += INNER:1
NEXT
FLAG:4 = INNER
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 5), &[8, 4, 4, 6, 4]);
}

#[test]
fn default_title_through_turn_end() {
    let (_root, _saves, mut process) = fixture(
        r"
@EVENTFIRST
FLAG:0 = 1
ADDCHARA 0
BEGIN SHOP
@EVENTSHOP
FLAG:0 = FLAG:0 * 10 + 2
@SHOW_SHOP
FLAG:0 = FLAG:0 * 10 + 3
@USERSHOP
FLAG:0 = FLAG:0 * 10 + 4
BEGIN TRAIN
@EVENTTRAIN
FLAG:0 = FLAG:0 * 10 + 5
@SHOW_STATUS
FLAG:1++
@COM_ABLE0
FLAG:2++
RETURN 1
@SHOW_USERCOM
FLAG:3++
@COM0
FLAG:0 = FLAG:0 * 10 + 6
RETURN 1
@SOURCE_CHECK
FLAG:0 = FLAG:0 * 10 + 7
@EVENTCOMEND
FLAG:0 = FLAG:0 * 10 + 8
@USERCOM
BEGIN AFTERTRAIN
@EVENTEND
FLAG:0 = FLAG:0 * 10 + 9
BEGIN ABLUP
@SHOW_JUEL
FLAG:4++
@SHOW_ABLUP_SELECT
FLAG:5++
@USERABLUP
BEGIN TURNEND
@EVENTTURNEND
FLAG:6++
QUIT
",
        "",
        false,
    );
    wait(&mut process, InputResponse::Int(0));
    wait(&mut process, InputResponse::Int(999));
    assert_eq!(process.state().system_state(), SystemStateCode::ShopWaitInput);
    wait(&mut process, InputResponse::Int(0));
    wait(&mut process, InputResponse::AnyKey);
    wait(&mut process, InputResponse::Int(999));
    wait(&mut process, InputResponse::Int(999));
    quit(&mut process);
    assert_eq!(flags(&process, 7), [123456789, 2, 2, 2, 1, 1, 1]);
}

#[test]
fn begin_inside_show_shop_is_allowed_like_em_ee() {
    // erablue: @SHOW_SHOP → CALL TRAIN_MAIN → ... → BEGIN ABLUP. EM+EE forces plain BEGIN.
    let (_root, _saves, mut process) = fixture(
        r"
@EVENTFIRST
BEGIN SHOP
@SHOW_SHOP
CALL NESTED
@NESTED
BEGIN TURNEND
@EVENTTURNEND
FLAG:0 = 7
QUIT
",
        "",
        false,
    );
    wait(&mut process, InputResponse::Int(0));
    quit(&mut process);
    assert_eq!(flags(&process, 1), [7]);
}

#[test]
fn form_call_names_drop_whitespace_before_comment_or_end_of_line() {
    let (_root, _saves, mut process) = fixture(
        "
@SYSTEM_TITLE
FLAG:9 = 2
CALLFORM TARGET_{FLAG:9}\t;comment after a tab
TRYCALLFORM TARGET_{FLAG:9}  
JUMPFORM TARGET_{FLAG:9} \t; jump
@TARGET_2
FLAG:0++
SIF FLAG:0 == 3
    QUIT
",
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 1), [3]);
}

#[test]
fn calls_jumps_conditionals_and_loops() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
FLAG:0++
SIF FLAG:0 == 1
    RESTART
CALL CHAIN
CALLFORM %"WORK"%
TRYCALL MISSING
TRYCCALL WORK
    FLAG:1++
CATCH
    THROW unexpected catch
ENDCATCH
TRYCCALL MISSING
    THROW missing label executed
CATCH
    FLAG:1++
ENDCATCH
TRYCALLLIST
    FUNC MISSING
    FUNC WORK
ENDFUNC
TRYGOTOLIST
    FUNC MISSING
    FUNC PICKED
ENDFUNC
THROW list did not jump
$PICKED
GOTO RUN_LOOPS
THROW goto did not jump
$RUN_LOOPS
IF FLAG:0 == 1
    THROW unexpected if
ELSEIF FLAG:0 == 2
    FLAG:2++
ELSE
    THROW unexpected else
ENDIF
SELECTCASE FLAG:2
CASE 0
    THROW unexpected case
CASE 1 TO 3
    FLAG:2++
CASEELSE
    THROW unexpected caseelse
ENDSELECT
SELECTCASE FLAG:2
CASE 0
    THROW unexpected case
CASEELSE
    FLAG:2++
ENDSELECT
FOR LOCAL, 0, 5
    SIF LOCAL == 1
        CONTINUE
    SIF LOCAL == 4
        BREAK
    FLAG:3 += LOCAL
NEXT
FOR LOCAL, 5, 0, -2
    FLAG:4 += LOCAL
NEXT
WHILE FLAG:5 < 3
    FLAG:5++
WEND
REPEAT 4
    FLAG:6 = FLAG:6 * 10 + COUNT
REND
DO
    FLAG:7++
LOOP FLAG:7 < 2
QUIT
@CHAIN
JUMP CHAIN2
THROW returned to first JUMP
@CHAIN2
TRYJUMPLIST
    FUNC MISSING
    FUNC WORK
ENDFUNC
THROW returned to second JUMP
@WORK
FLAG:8++
RETURN
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 9), [2, 2, 3, 5, 9, 3, 123, 2, 4]);
}


#[test]
fn methods_have_isolated_dynamic_and_persistent_static_storage() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
FLAG:0 = RECURSE(5)
FLAG:1 = RECURSE(2)
FLAG:2 = STATIC_COUNTER()
FLAG:3 = STATIC_COUNTER()
FLAG:4 = STRLENS(MESSAGE())
CALLF SIDE_EFFECT()
CALLFORMF %"SIDE_EFFECT"%()
QUIT
@RECURSE(ARG)
#FUNCTION
#DIM DYNAMIC SNAPSHOT
SNAPSHOT = ARG
IF ARG > 0
    RETURNF RECURSE(ARG - 1) + SNAPSHOT
ENDIF
RETURNF SNAPSHOT
@STATIC_COUNTER
#FUNCTION
#DIM STATIC ACCUMULATOR
ACCUMULATOR++
RETURNF ACCUMULATOR
@MESSAGE
#FUNCTIONS
RETURNF "hello"
@SIDE_EFFECT
#FUNCTION
FLAG:5++
RETURNF 99
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 6), [15, 3, 1, 2, 5, 2]);
}

#[test]
fn method_recursion_is_bounded() {
    let script = r"
@SYSTEM_TITLE
FLAG:0 = RECURSE(99)
FLAG:1 = RECURSE(100)
QUIT
@RECURSE(ARG)
#FUNCTION
IF ARG > 0
    RETURNF RECURSE(ARG - 1)
ENDIF
RETURNF 42
";
    // Recursive evaluation uses the host stack as well as the runtime's own stack.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let (_root, _saves, mut process) = fixture(script, "", false);
            assert_no_errors(&process);
            let error = process.run(10_000).unwrap_err();
            assert!(error.to_string().contains("呼び出しスタック"), "{error}");
            assert_eq!(flags(&process, 2), [42, 0]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn methods_reject_wait_and_input() {
    for instruction in ["WAIT", "INPUT"] {
        let script = format!(
            "@SYSTEM_TITLE\nCALLF BLOCKING()\nQUIT\n@BLOCKING\n#FUNCTION\n{instruction}\nRETURNF 1\n"
        );
        let (_root, _saves, process) = fixture(&script, "", false);
        assert!(process.game().diag.warnings().iter().any(|warning| {
            warning.level >= WarningLevel::Error && warning.message.contains(instruction)
        }));
        assert!(process.pending_input().is_none());
    }
}

#[test]
fn references_alias_private_and_builtin_arrays() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
#DIM DYNAMIC PRIVATE_ARRAY, 3
#DIM REF ALIAS, 0
REF ALIAS, PRIVATE_ARRAY
ALIAS:1 = 10
REFBYNAME ALIAS, "PRIVATE_ARRAY"
ALIAS:1 += 1
FLAG:0 = PRIVATE_ARRAY:1
REF ALIAS, FLAG
ALIAS:1 = 20
REFBYNAME ALIAS, "FLAG"
ALIAS:1 += 2
REFBYNAME ALIAS, "MISSING"
FLAG:2 = RESULT
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 3), [11, 22, 0]);
}

#[test]
fn print_data_styles_and_wait() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
PRINT Hello
PRINTL  world
PRINTFORML formatted {2 + 3}
PRINTDATAL
    DATA shown
ENDDATA
STRDATA STR:0
    DATAFORM stored {2 + 3}
ENDDATA
SIF STR:0 != "stored 5"
    THROW STRDATA did not store the formatted row
SKIPDISP 1
PRINTL hidden
NOSKIP
    PRINTL visible
ENDNOSKIP
PRINTL hidden again
SKIPDISP 0
SETCOLOR 0x123456
FONTSTYLE 1
ALIGNMENT CENTER
BAR 2, 4, 8
PRINTL
DRAWLINE
PRINTW ready
FLAG:0 = 1
QUIT
"#,
        "",
        false,
    );
    wait(&mut process, InputResponse::AnyKey);
    let style = process.console().style();
    assert_eq!(style.fore_color, Some(0x123456));
    assert_eq!(style.font_style, 1);
    assert_eq!(style.align, emuera_runtime::ConsoleAlign::Center);
    assert_eq!(flags(&process, 1), [0]);
    let html_lines: Vec<_> = (0..process.console().line_count())
        .rev()
        .map(|i| process.console().html_get_printed_str(i).unwrap())
        .collect();
    assert!(html_lines.iter().any(|h| h.contains("<p align='center'><nobr>")));
    let lines: Vec<_> = html_lines
        .iter()
        .map(|h| emuera_console::html::html_to_plain_text(h).unwrap())
        .collect();
    assert!(lines.iter().any(|line| line.contains("Hello")));
    assert!(lines.iter().any(|line| line.contains("world")));
    assert!(lines.iter().any(|line| line.contains("formatted 5")));
    assert!(lines.iter().any(|line| line.contains("shown")));
    assert!(lines.iter().any(|line| line.contains("visible")));
    assert!(lines.iter().any(|line| line.contains("ready")));
    let replacement = &process.game().replace;
    let bar = format!(
        "[{}{}]",
        replacement.bar_char1.to_string().repeat(4),
        replacement.bar_char2.to_string().repeat(4)
    );
    assert!(lines.contains(&bar));
    assert!(lines.iter().any(|line| {
        line.chars().count() > 8 && line.chars().all(|character| character == '-')
    }));
    assert!(!lines.iter().any(|line| line.contains("hidden")));
    quit(&mut process);
    assert_eq!(flags(&process, 1), [1]);
}

#[test]
fn arithmetic_and_array_instructions() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
#DIM VALUES, 4
#DIM OTHER_VALUES, 4
#DIMS PARTS, 8
FLAG:0 = 3
TIMES FLAG:0, 2.5
POWER FLAG:1, 2, 5
SWAP FLAG:0, FLAG:1
SETBIT FLAG:1, 3
CLEARBIT FLAG:1, 0
INVERTBIT FLAG:1, 1
VARSET VALUES, 7
VALUES:0 = 4
VALUES:2 = 2
ARRAYSORT VALUES, FORWARD
ARRAYSHIFT VALUES, 1, 9
ARRAYREMOVE VALUES, 2, 1
ARRAYCOPY "VALUES", "OTHER_VALUES"
FLAG:2 = OTHER_VALUES:0 * 1000 + OTHER_VALUES:1 * 100 + OTHER_VALUES:2 * 10 + OTHER_VALUES:3
SPLIT "a,b,c", ",", PARTS, FLAG:3
SIF PARTS:1 != "b"
    THROW SPLIT did not write its second field
HTML_TAGSPLIT "a<b>c</b>", PARTS, FLAG:4
SIF PARTS:1 != "<b>"
    THROW HTML_TAGSPLIT did not preserve the tag
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 5), [32, 12, 9270, 3, 4]);
}

#[test]
fn arraycopy_copies_globals_and_privates_of_every_shape() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
#DIM P1, 3
#DIM DYNAMIC P1B, 8
#DIM DYNAMIC P2, 3, 4
#DIM DYNAMIC P2S, 2, 4
#DIM DYNAMIC P2W, 3, 5
#DIMS DYNAMIC PS, 6
FOR LOCAL, 0, 5
    G1:LOCAL = LOCAL + 10
NEXT
FOR LOCAL, 0, 3
    FOR LOCAL:1, 0, 4
        G2:LOCAL:(LOCAL:1) = LOCAL * 10 + LOCAL:1
    NEXT
NEXT
GS:0 '= "a"
GS:2 '= "c"
ARRAYCOPY "G1", "P1"
FLAG:0 = P1:0 * 100 + P1:1 * 10 + P1:2
P1B:7 = 99
ARRAYCOPY "G1", "P1B"
FLAG:1 = P1B:4 * 1000 + P1B:5 * 100 + P1B:7
ARRAYCOPY "G2", "P2"
FLAG:2 = P2:2:3 * 100 + P2:1:2
ARRAYCOPY "G2", "P2S"
FLAG:3 = P2S:1:3
P2W:0:4 = 77
ARRAYCOPY "G2", "P2W"
FLAG:4 = P2W:2:3 * 100 + P2W:0:4
PS:5 '= "z"
PS:1 '= "x"
ARRAYCOPY "GS", "PS"
FLAG:5 = (PS:0 == "a") + (PS:1 == "") * 2 + (PS:2 == "c") * 4 + (PS:5 == "z") * 8
P1B:6 = 5
ARRAYCOPY "UNTOUCHED", "P1B"
FLAG:6 = P1B:0 + P1B:4 + P1B:6 * 10 + P1B:7 * 100
ARRAYCOPY "INIT", "P1"
FLAG:7 = P1:0 * 100 + P1:1 * 10 + P1:2
P2:0:0 = 555
ARRAYCOPY "P2", "G2"
FLAG:8 = G2:0:0 * 100 + G2:2:3
ARRAYCOPY "P1", "P1B"
FLAG:9 = P1B:2 * 10 + P1B:7 * 1000 + P1B:3
ARRAYCOPY "P2", "P2S"
FLAG:10 = P2S:0:0 * 100 + P2S:1:3
QUIT
"#,
        "#DIM G1, 5\n#DIM G2, 3, 4\n#DIMS GS, 4\n#DIM UNTOUCHED, 6\n#DIM INIT, 3 = 1, 2, 3\n",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 11), [1122, 14099, 2312, 13, 2377, 15, 9950, 123, 55523, 99030, 55513]);
}

#[test]
fn strform_resolves_private_variables_in_the_current_method() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
#DIM DYNAMIC index
index = 8
FLAG:0 = EVALUATE("index + 1", 3)
FLAG:1 = EVALUATE("index + 2", 5)
FLAG:2 = TOINT(STRFORM("{index}"))
QUIT
@EVALUATE(template, index)
#FUNCTION
#DIMS template
#DIM DYNAMIC index
RETURNF TOINT(STRFORM("{" + template + "}"))
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 3), [4, 7, 8]);
}

#[test]
fn builtin_method_as_statement_stores_result_and_results() {
    // era紅魔館protoNTR MAP_PRINT.ERB relies on `TOHALF X` / `TOINT RESULTS` /
    // `TOSTR N` / `TOFULL RESULTS` writing their return values to RESULT/RESULTS.
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
#DIMS PARTS, 10
RESULTS = stale
SPLIT "■/２２/■", "/", PARTS
SIF RESULT != 3
    THROW SPLIT count missing
TOHALF PARTS:0
TOINT RESULTS
FLAG:0 = RESULT
TOHALF PARTS:1
SIF RESULTS != "22"
    THROW TOHALF did not store RESULTS
TOINT RESULTS
FLAG:1 = RESULT
TOSTR 7
TOFULL RESULTS
SIF RESULTS != "７"
    THROW TOSTR/TOFULL did not store RESULTS
STRLENS("abcd")
FLAG:2 = RESULT
GETBIT (MAX(4, 2)), (1 + 1)
FLAG:3 = RESULT
GETBIT(4, 1)
FLAG:4 = RESULT
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 5), [0, 22, 4, 1, 0]);
}

#[test]
fn character_instructions_preserve_identity_and_data() {
    let (_root, _saves, mut process) = fixture(
        r"
@SYSTEM_TITLE
ADDCHARA 0, 1
CVARSET CFLAG, 0, 8
SWAPCHARA 0, 1
FLAG:0 = NO:0
FLAG:1 = CFLAG:1:0
ADDCOPYCHARA 0
COPYCHARA 1, 0
FLAG:2 = NO:0
DELCHARA 1
SORTCHARA NO, BACK
FLAG:3 = NO:0
PICKUPCHARA 1
FLAG:4 = CHARANUM
FLAG:5 = NO:0
TARGET = 0
UP:0 = 3
UPCHECK
CUP:0:0 = 4
CUPCHECK 0
STAIN:0:0 = 63
RESET_STAIN 0
FLAG:6 = STAIN:0:0
FLAG:7 = PALAM:0:0
FLAG:8 = CUP:0:0 + UP:0
QUIT
",
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 9), [1, 8, 0, 0, 1, 1, 0, 7, 0]);
}

fn save_roundtrip(binary: bool) {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
ADDCHARA 1
CFLAG:0:0 = 42
GLOBAL:0 = 71
SAVEGLOBAL
GLOBAL:0 = 0
LOADGLOBAL
SIF RESULT != 1 || GLOBAL:0 != 71
    THROW global roundtrip failed
SAVECHARA "guest", "character roundtrip", 0
SIF CHKCHARADATA("guest") != 0
    THROW character save is invalid
SIF FIND_CHARADATA("*") != 1
    THROW character save is missing from search
DELCHARA 0
LOADCHARA "guest"
SIF RESULT != 1 || CHARANUM != 1 || NO:0 != 1 || CFLAG:0:0 != 42
    THROW character roundtrip failed
FLAG:0 = 73
SAVEDATA 3, "slot roundtrip"
SIF CHKDATA(3) != 0
    THROW slot is invalid
FLAG:0 = 0
DELCHARA 0
LOADDATA 3
THROW LOADDATA returned to the caller
@SYSTEM_LOADEND
SIF FLAG:0 != 73 || CHARANUM != 1 || NO:0 != 1 || CFLAG:0:0 != 42
    THROW slot roundtrip failed
DELDATA 3
FLAG:1 = CHKDATA(3)
QUIT
"#,
        "",
        binary,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 2), [73, 1]);
}

#[test]
fn script_save_roundtrip_text() {
    save_roundtrip(false);
}

#[test]
fn script_save_roundtrip_binary() {
    save_roundtrip(true);
}

#[test]
fn real_variant_reaches_shop_headlessly() {
    let root = Path::new(r"E:\AI_temp\Emuera1824+v24\era紅魔館protoNTR");
    if !root.try_exists().unwrap() {
        eprintln!("skipping real-variant smoke test: {} is missing", root.display());
        return;
    }
    let saves = TempDir::new();
    let mut process = boot(root, &saves, None);
    assert_no_errors(&process);
    let mut choices = 0;
    for _ in 0..256 {
        match run(&mut process) {
            RunOutcome::WaitInput(request) => {
                if process.state().system_state() == SystemStateCode::ShopWaitInput {
                    assert!(choices >= 2, "title/mode input was not consumed");
                    return;
                }
                let function = process.console().current_function();
                let response = match request.input_type {
                    InputType::EnterKey => InputResponse::Enter,
                    InputType::AnyKey => InputResponse::AnyKey,
                    InputType::IntButton | InputType::IntValue => {
                        choices += 1;
                        assert!(
                            choices <= 64,
                            "too many choices before shop: {function} {request:?}"
                        );
                        let last_line = process.console().html_get_printed_str(0).unwrap();
                        InputResponse::Int(match function {
                            "CUSTOM_TERMINAL" => 1000,
                            "CHARA_CUSTUM" | "体詳細設定１" | "CLOTHES_EX"
                                if last_line.contains("設定完了") =>
                            {
                                999
                            }
                            "日付初期設定" => 2,
                            "寝間着設定" if last_line.contains("[999] OK") => 999,
                            "体詳細設定２" if last_line.contains("[99] 完了") => 99,
                            "CLOTHES_SYSTEM" => 100,
                            _ => 0,
                        })
                    }
                    InputType::StrValue => {
                        InputResponse::Str("SmokeTest".into())
                    }
                    _ => panic!("unexpected request before shop: {request:?}"),
                };
                process.submit_input(response).unwrap();
            }
            RunOutcome::Await { .. } => {}
            outcome => panic!("stopped before shop: {outcome:?}"),
        }
    }
    panic!("did not reach shop within 256 headless interactions");
}


#[test]
fn character_array_reference_declaration_is_rejected() {
    // The failed private #DIM also stops start-up (C# ErbLoader noError = false).
    let (_root, game) = parity_game("", &[
        ("erb/test.erh", "#DIM CHARADATA CUSTOM, 3\n"),
        ("erb/test.erb", "@SYSTEM_TITLE\n#DIM CHARADATA REF ALIAS, 0\nREF ALIAS, CUSTOM\nREFBYNAME ALIAS, \"CUSTOM\"\nQUIT\n"),
    ]);
    let load_error = game.program.load_error.clone().expect("load error recorded");
    assert!(load_error.message.contains("CHARADATA") && load_error.message.contains("ローカル変数"), "{load_error:?}");
    assert!(game.diag.warnings().iter().any(|warning| {
        warning.level >= WarningLevel::Error
            && warning.message.contains("CHARADATA")
            && warning.message.contains("ローカル変数")
    }));
}

#[test]
fn save_dir_isolation_for_savetext_and_outputlog() {
    let (root, saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
SIF SAVETEXT("secret text", 2, 1) != 1 || LOADTEXT(2, 1) != "secret text"
    THROW savetext force_savdir roundtrip failed
SIF SAVETEXT("root text", 3) != 1 || LOADTEXT(3) != "root text"
    THROW savetext root roundtrip failed
PRINTL hello log
OUTPUTLOG
QUIT
"#,
        "",
        true,
    );
    quit(&mut process);
    assert!(!process.game().config.use_save_folder);
    assert!(saves.0.join("sav").join("txt02.txt").is_file());
    assert!(saves.0.join("txt03.txt").is_file());
    assert!(!saves.0.join("txt02.txt").exists());
    assert!(!saves.0.join("sav").join("txt03.txt").exists());
    assert!(!root.0.join("txt03.txt").exists());
    assert!(!root.0.join("sav").join("txt03.txt").exists());
    assert!(!root.0.join("txt02.txt").exists());
    assert!(!root.0.join("sav").join("txt02.txt").exists());
    let log_path = saves.0.join("emuera.log");
    assert!(log_path.is_file());
    let raw = fs::read(&log_path).unwrap();
    assert_eq!(&raw[..2], &[0xFF, 0xFE]);
    let units: Vec<u16> = raw[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    let decoded = String::from_utf16(&units).unwrap();
    assert!(decoded.contains("hello log"));
    assert!(!root.0.join("emuera.log").exists());
}

#[test]
fn times_uses_decimal_precision_and_config_fallback() {
    let (_root, _saves, mut exact) = fixture(
        r#"
@SYSTEM_TITLE
FLAG:0 = 100
TIMES FLAG:0, 0.29
FLAG:1 = -100
TIMES FLAG:1, 0.29
QUIT
"#,
        "",
        true,
    );
    quit(&mut exact);
    assert_eq!(flags(&exact, 2), [29, -29]);

    let (_root2, _saves2, mut approx) = fixture(
        r#"
@SYSTEM_TITLE
FLAG:0 = 100
TIMES FLAG:0, 0.29
QUIT
"#,
        "",
        true,
    );
    approx.game_mut().config.times_not_rigorous_calculation = true;
    quit(&mut approx);
    assert_eq!(flags(&approx, 1), [28]);
}

#[test]
fn calltrain_snapshots_commands_and_stopcalltrain_calls_end() {
    let (_root, _saves, mut proc) = fixture(
        r#"
@EVENTFIRST
ADDCHARA 0
BEGIN TRAIN
@EVENTTRAIN
SELECTCOM:1 = 0
SELECTCOM:2 = 0
CALLTRAIN 2
SELECTCOM:1 = 99
SELECTCOM:2 = 99
@COM_ABLE0
RETURN 1
@SHOW_STATUS
@SHOW_USERCOM
@COM0
FLAG:0 += 1
IF FLAG:0 == 2
    STOPCALLTRAIN
    FLAG:1 = 10
ENDIF
RETURN 1
@CALLTRAINEND
FLAG:2 += 20
@SOURCE_CHECK
@EVENTCOMEND
SIF FLAG:0 == 2
    QUIT
"#,
        "",
        true,
    );
    wait(&mut proc, InputResponse::Int(0));
    // @EVENTCOMEND waits after command 1 unless WAIT runs; command 2 triggers QUIT cleanly.
    wait(&mut proc, InputResponse::Enter);
    quit(&mut proc);
    assert_eq!(flags(&proc, 3), [2, 10, 20]);

    let (_root2, _saves2, mut neg_proc) = fixture(
        r#"
@SYSTEM_TITLE
CALLTRAIN -1
QUIT
"#,
        "",
        true,
    );
    assert!(neg_proc.run(1_000_000).is_err());
}

#[test]
fn eventcomend_wait_suppresses_duplicate_system_wait() {
    let (_root, _saves, mut proc) = fixture(
        r#"
@EVENTFIRST
ADDCHARA 0
BEGIN TRAIN
@SHOW_STATUS
FLAG:3 += 1
@COM_ABLE0
RETURN 1
@SHOW_USERCOM
@COM0
FLAG:0 += 1
RETURN 1
@SOURCE_CHECK
@EVENTCOMEND
FLAG:1 += 1
WAIT
FLAG:2 += 1
"#,
        "",
        true,
    );
    // Choose New Game at default Title screen.
    wait(&mut proc, InputResponse::Int(0));
    // Select COM0 at TrainWaitInput.
    wait(&mut proc, InputResponse::Int(0));
    // Answer the WAIT inside @EVENTCOMEND; there must NOT be a second wait before the next turn.
    wait(&mut proc, InputResponse::Enter);
    assert_eq!(flags(&proc, 4), [1, 1, 0, 1]);
    // Next run must immediately reach TrainWaitInput for turn 2 (FLAG:3 incremented to 2).
    let RunOutcome::WaitInput(req) = run(&mut proc) else {
        panic!("expected TrainWaitInput on next turn");
    };
    assert_eq!(req.input_type, InputType::IntValue);
    assert_eq!(flags(&proc, 4), [1, 1, 1, 2]);
}

#[test]
fn malformed_or_oversized_save_is_rejected_atomically() {
    let (_root, saves, mut proc) = fixture(
        r#"
@SYSTEM_TITLE
FLAG:0 = 777
QUIT
"#,
        "",
        true,
    );
    quit(&mut proc);
    assert_eq!(flags(&proc, 1), [777]);

    let sav_dir = emuera_runtime::save_load::resolve_sav_dir(&saves.0, &proc.game().config);
    fs::create_dir_all(&sav_dir).unwrap();

    // Craft a Binary 1808 save declaring an oversized 1D FLAG array (> 1 << 20).
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x0A1A_0A0D_4152_4589u64.to_le_bytes());
    bytes.extend_from_slice(&1808u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.push(0u8); // EraSaveFileType::Normal
    bytes.extend_from_slice(&12345i64.to_le_bytes());
    bytes.extend_from_slice(&1000i64.to_le_bytes());
    bytes.push(0u8); // empty description string
    bytes.extend_from_slice(&0i64.to_le_bytes()); // 0 characters
    let name_utf16: Vec<u8> = "FLAG".encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes.push(0x01u8); // T_INT_ARRAY
    bytes.push(name_utf16.len() as u8);
    bytes.extend_from_slice(&name_utf16);
    bytes.extend_from_slice(&((1i32 << 20) + 1).to_le_bytes());
    bytes.push(0xFFu8);
    fs::write(sav_dir.join("save00.sav"), &bytes).unwrap();

    let (config, replace, constant, idents, vars) = {
        let g = proc.game_mut();
        (
            g.config.clone(),
            g.replace.clone(),
            g.constant.clone(),
            g.idents.clone(),
            &mut g.var_data,
        )
    };
    let err = emuera_runtime::save_load::load_from(
        &saves.0, 0, &config, &replace, &constant, &idents, vars,
    );
    assert!(err.is_err());
    assert_eq!(flags(&proc, 1), [777]);

    // Crafted file claiming 10,000 characters with a truncated body must also leave vars intact.
    let mut trunc = Vec::new();
    trunc.extend_from_slice(&0x0A1A_0A0D_4152_4589u64.to_le_bytes());
    trunc.extend_from_slice(&1808u32.to_le_bytes());
    trunc.extend_from_slice(&0u32.to_le_bytes());
    trunc.push(0u8);
    trunc.extend_from_slice(&12345i64.to_le_bytes());
    trunc.extend_from_slice(&1000i64.to_le_bytes());
    trunc.push(0u8);
    trunc.extend_from_slice(&10_000i64.to_le_bytes());
    fs::write(sav_dir.join("save01.sav"), &trunc).unwrap();

    let (config, replace, constant, idents, vars) = {
        let g = proc.game_mut();
        (
            g.config.clone(),
            g.replace.clone(),
            g.constant.clone(),
            g.idents.clone(),
            &mut g.var_data,
        )
    };
    let err2 = emuera_runtime::save_load::load_from(
        &saves.0, 1, &config, &replace, &constant, &idents, vars,
    );
    assert!(err2.is_err());
    assert_eq!(flags(&proc, 1), [777]);
}




// Phase 5 console integration through ERB execution.

#[test]
fn phase5_html_history_and_pending_buffer() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
HTML_PRINT "<b>first</b>"
HTML_PRINT "second"
IF HTML_GETPRINTEDSTR() != HTML_GETPRINTEDSTR(0)
    THROW omitted line number should read the newest line
ENDIF
IF HTML_GETPRINTEDSTR(0) != "<p align='left'><nobr>second</nobr></p>"
    THROW unexpected newest line
ENDIF
IF HTML_GETPRINTEDSTR(1) != "<p align='left'><nobr><b>first</b></nobr></p>"
    THROW unexpected previous line
ENDIF
IF HTML_GETPRINTEDSTR(99) != ""
    THROW unexpected out-of-bounds line
ENDIF
PRINT pending
IF HTML_POPPRINTINGSTR() != "pending" || HTML_POPPRINTINGSTR() != ""
    THROW pending text was not popped
ENDIF
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
}

fn phase5_error(instruction: &str) -> String {
    let script = format!("@SYSTEM_TITLE\n{instruction}\nQUIT\n");
    let (_root, _saves, mut process) = fixture(&script, "", false);
    assert_no_errors(&process);
    let result = process.run(1_000_000);
    match result {
        Err(error) => error.to_string(),
        Ok(outcome) => {
            let diagnostics: Vec<_> = process
                .game()
                .diag
                .warnings()
                .iter()
                .filter(|warning| warning.level >= WarningLevel::Error)
                .map(|warning| warning.message.as_str())
                .collect();
            assert!(!diagnostics.is_empty(), "{instruction} succeeded: {outcome:?}");
            diagnostics.join("\n")
        }
    }
}

#[test]
fn phase5_rejects_invalid_console_arguments() {
    for instruction in [
        "PRINTFORML %HTML_GETPRINTEDSTR(-1)%",
        "TOOLTIP_SETCOLOR -1, 0",
        "TOOLTIP_SETCOLOR 0, 16777216",
        "TOOLTIP_SETDELAY -1",
        "TOOLTIP_SETDELAY 2147483648",
        "TOOLTIP_SETDURATION -1",
        "TOOLTIP_SETDURATION 2147483648",
        "BAR 1, 0, 4",
        "BAR 1, 2, 0",
        "BAR 1, 2, 100",
        "BARL 1, -1, 4",
        "BARL 1, 2, -1",
        "BARL 1, 2, 100",
    ] {
        assert!(!phase5_error(instruction).is_empty(), "{instruction}");
    }
    assert!(phase5_error("DRAWLINEFORM %\"\"%").contains("\u{7a7a}\u{6587}\u{5b57}\u{5217}"));
}

fn phase5_display_line(process: &Process, offset: i64) -> emuera_console::DisplayLine {
    let html = process.console().html_get_printed_str(offset).unwrap();
    assert!(!html.is_empty(), "missing printed line {offset}");
    let cfg = emuera_console::ConsoleConfig::from_configs(&process.game().config, &process.game().replace);
    emuera_console::html::html_to_display_lines(
        &html,
        &emuera_console::MonospaceStringMeasure::default(),
        &cfg,
        0,
    )
    .unwrap()
    .remove(0)
}

#[test]
fn phase5_tooltips_and_64bit_button_input() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
TOOLTIP_SETCOLOR 0x123456, 0xABCDEF
TOOLTIP_SETDELAY 123
TOOLTIP_SETDURATION 40000
PRINTBUTTON "max", 9223372036854775807
PRINTL
HTML_PRINT "<button value='-9223372036854775807' title='select'>min</button><nonbutton title='read'>hint</nonbutton>"
PRINTL [5000000000] auto
INPUT
FLAG:0 = RESULT
INPUT
FLAG:1 = RESULT
INPUT
FLAG:2 = RESULT
QUIT
"#,
        "",
        false,
    );
    wait(&mut process, InputResponse::Int(i64::MAX));
    for (offset, value) in [(0, 5_000_000_000), (1, i64::MIN + 1), (2, i64::MAX)] {
        let line = phase5_display_line(&process, offset);
        let button = line.buttons.iter().find(|button| button.is_button).unwrap();
        assert!(button.is_integer);
        assert_eq!(button.input_int, value);
        if offset == 1 {
            assert_eq!(button.title.as_deref(), Some("select"));
            assert!(line.buttons.iter().any(|button| {
                !button.is_button && button.title.as_deref() == Some("read")
            }));
        }
    }
    wait(&mut process, InputResponse::Int(i64::MIN + 1));
    wait(&mut process, InputResponse::Int(5_000_000_000));
    quit(&mut process);
    assert_eq!(flags(&process, 3), [i64::MAX, i64::MIN + 1, 5_000_000_000]);
}

#[test]
fn phase5_setcolor_applies_only_to_color_enabled_prints() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
SETCOLOR 0x123456
PRINTBUTTON "button", 1
PRINTL
PRINTBUTTONC "right", 2
PRINTL
PRINTBUTTONLC "left", 3
PRINTL
PRINTPLAIN plain
PRINTL
PRINTPLAINFORM plain-form
PRINTL
PRINTD default
PRINTL
PRINTDL default-line
PRINTCD default-column
PRINTL
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    for (offset, expected) in [
        (0, "default-column"), (1, "default-line"), (2, "default"),
        (3, "plain-form"), (4, "plain"), (5, "left"), (6, "right"), (7, "button"),
    ] {
        let line = phase5_display_line(&process, offset);
        assert_eq!(line.to_plain_text().trim(), expected);
        let part = line.buttons.iter().flat_map(|b| &b.parts).find_map(|part| {
            if let emuera_console::DisplayPart::Text(text) = part { Some(text) } else { None }
        }).unwrap();
        assert_eq!(part.color_changed, offset >= 3, "{expected}");
        if offset >= 3 {
            assert_eq!(part.style.color.to_packed_i64(), 0x123456);
        }
    }
}

#[test]
fn phase5_custom_drawline_preserves_drawlinestr_and_bars_render() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
DRAWLINE
CUSTOMDRAWLINE =
DRAWLINE
BAR 1, 2, 4
PRINTL !
BARL 4, 2, 4
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    let replace = &process.game().replace;
    let filled = replace.bar_char1;
    let empty = replace.bar_char2;
    assert_eq!(phase5_display_line(&process, 0).to_plain_text(), format!("[{filled}{filled}{filled}{filled}]"));
    assert_eq!(phase5_display_line(&process, 1).to_plain_text(), format!("[{filled}{filled}{empty}{empty}]!"));
    let original = phase5_display_line(&process, 4).to_plain_text();
    assert!(!original.is_empty());
    assert_eq!(phase5_display_line(&process, 2).to_plain_text(), original);
    let custom = phase5_display_line(&process, 3).to_plain_text();
    assert!(!custom.is_empty() && custom.chars().all(|ch| ch == '='));
    assert_ne!(custom, original);
}

#[test]
fn phase5_reuse_clear_and_tag_split() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
#DIMS PARTS, 10
PRINTL keep
REUSELASTLINE temporary
REUSELASTLINE updated
IF HTML_GETPRINTEDSTR(0) != "<p align='left'><nobr>updated</nobr></p>"
    THROW temporary line was not replaced
ENDIF
PRINTL abcdefghijklmnopqrstuvwxyz
IF STRFIND(HTML_GETPRINTEDSTR(0), "<br>") < 0
    THROW expected a wrapped logical line before CLEARLINE
ENDIF
CLEARLINE 1
HTML_TAGSPLIT "<br><br>", PARTS, FLAG:0
IF FLAG:0 != 2 || PARTS:0 != "<br>" || PARTS:1 != "<br>"
    THROW consecutive tags were not split
ENDIF
HTML_TAGSPLIT "", PARTS, FLAG:1
IF FLAG:1 != 0
    THROW empty tag split was not empty
ENDIF
HTML_TAGSPLIT "a<b<c>d", PARTS, FLAG:2
IF FLAG:2 != 3 || PARTS:1 != "<b<c>"
    THROW nested opening bracket split incorrectly
ENDIF
QUIT
"#,
        "",
        false,
    );
    let mut config = process.game().config.clone();
    config.window_x = 120;
    config.drawable_width = 120;
    config.font_size = 20;
    let replace = process.game().replace.clone();
    process.console_mut().configure(&config, &replace);
    quit(&mut process);
    assert_eq!(phase5_display_line(&process, 0).to_plain_text(), "keep");
    // The line before "keep" is the "Now Loading..." load label.
    assert_eq!(
        process.console().html_get_printed_str(1).unwrap(),
        "<p align='left'><nobr>Now Loading...</nobr></p>"
    );
}

#[test]
fn phase5_real_variant_exposes_structured_title_buttons() {
    let root = Path::new("E:/AI_temp/Emuera1824+v24/era\u{7d05}\u{9b54}\u{9928}protoNTR");
    if !root.try_exists().unwrap() {
        eprintln!("skipping unavailable real variant: {}", root.display());
        return;
    }
    let saves = TempDir::new();
    let mut process = boot(root, &saves, None);
    let RunOutcome::WaitInput(request) = run(&mut process) else {
        panic!("real variant did not reach title input");
    };
    assert!(matches!(request.input_type, InputType::IntButton | InputType::IntValue));
    let mut found = false;
    for offset in 0..64 {
        let html = process.console().html_get_printed_str(offset).unwrap();
        if html.is_empty() {
            break;
        }
        if html.contains("<button ") {
            let line = phase5_display_line(&process, offset);
            found |= line.buttons.iter().any(|button| {
                button.is_button && button.is_integer && !button.to_plain_text().is_empty()
            });
        }
    }
    assert!(found, "real title screen had no structured integer buttons");
}


#[test]
fn phase5_headless_console_keeps_structured_tooltip_metadata() {
    use emuera_runtime::RuntimeConsole;

    let mut console = HeadlessConsole::new();
    console.set_tooltip_color(0x123456, 0xabcdef);
    console.set_tooltip_delay(123);
    console.set_tooltip_duration(32767);
    console
        .print_html(
            "<button value='1' title='select'>answer</button><nonbutton title='read'>hint</nonbutton>",
            false,
        )
        .unwrap();

    let tooltip = console.tooltip();
    assert_eq!(tooltip.fore_color.to_packed_i64(), 0x123456);
    assert_eq!(tooltip.back_color.to_packed_i64(), 0xabcdef);
    assert_eq!((tooltip.delay_ms, tooltip.duration_ms), (123, 32767));
    let [button, nonbutton] = console.display_lines()[0].buttons.as_slice() else {
        panic!("expected a selectable button and a nonbutton");
    };
    assert!(button.is_button && !nonbutton.is_button);
    assert_eq!(button.title.as_deref(), Some("select"));
    assert_eq!(nonbutton.title.as_deref(), Some("read"));
}

#[test]
fn phase5_wave4_parity_generation_split_printc_blank_newline_and_tooltip_clamp() {
    use emuera_console::DisplayLineAlignment;
    use emuera_core::{Config, ReplaceConfig};
    use emuera_runtime::{
        ButtonValue, ConsoleStyleState, InputRequest, RuntimeConsole,
    };
    use emuera_script::{ConsoleQuery, TextAlignment};
    use std::cell::Cell;
    use std::rc::Rc;

    struct Captured {
        inner: HeadlessConsole,
        out: Rc<Cell<Option<HeadlessConsole>>>,
    }

    impl Drop for Captured {
        fn drop(&mut self) {
            self.out.set(Some(std::mem::take(&mut self.inner)));
        }
    }

    macro_rules! fwd {
        ($($name:ident($receiver:ident: $receiver_ty:ty $(, $arg:ident: $ty:ty)*) $(-> $ret:ty)?;)*) => {
            $(fn $name($receiver: $receiver_ty $(, $arg: $ty)*) $(-> $ret)? {
                $receiver.inner.$name($($arg),*)
            })*
        };
    }

    impl ConsoleQuery for Captured {
        fwd! {
            line_count(self: &Self) -> i64;
            is_timeout(self: &Self) -> i64;
            is_skip(self: &Self) -> bool;
            window_title(self: &Self) -> Option<&str>;
            set_window_title(self: &mut Self, title: &str);
            draw_line_str(self: &Self) -> Option<&str>;
            get_st_bar(self: &Self, pattern: &str, config: &Config) -> String;
            color(self: &Self, config: &Config) -> i64;
            bg_color(self: &Self, config: &Config) -> i64;
            focus_color(self: &Self, config: &Config) -> i64;
            font(self: &Self, config: &Config) -> String;
            font_style(self: &Self) -> i64;
            current_align(self: &Self) -> &'static str;
            current_redraw(self: &Self) -> i64;
            line_is_empty(self: &Self) -> bool;
            html_get_printed_str(self: &Self, line_no: i64) -> Result<String, emuera_core::EmueraError>;
            html_pop_printing_str(self: &mut Self) -> Result<String, emuera_core::EmueraError>;
            current_file(self: &Self) -> &str;
            current_function(self: &Self) -> &str;
            current_line(self: &Self) -> i64;
            emit_print(self: &mut Self, text: &str);
            emit_print_plain(self: &mut Self, text: &str);
            emit_print_single_line(self: &mut Self, text: &str);
            emit_system_line(self: &mut Self, line: &str) -> bool;
            emit_print_html(self: &mut Self, html: &str, no_newline: bool) -> Result<(), emuera_core::EmueraError>;
            emit_print_img(self: &mut Self, name: &str);
            emit_print_shape(self: &mut Self, kind: &str, params: &[i32]);
            emit_print_temporary_line(self: &mut Self, text: &str);
            emit_new_line(self: &mut Self);
            emit_print_c(self: &mut Self, text: &str, right_align: bool, config: &Config);
            emit_draw_line(self: &mut Self, config: &Config);
            emit_draw_custom_line(self: &mut Self, pattern: &str, config: &Config) -> Result<(), emuera_core::EmueraError>;
            emit_print_button_c_int(self: &mut Self, text: &str, value: i64, right_align: bool, config: &Config);
            emit_print_button_c_str(self: &mut Self, text: &str, value: &str, right_align: bool, config: &Config);
            last_line_is_empty(self: &Self) -> bool;
            emit_set_draw_line_str(self: &mut Self, s: Option<String>);
            emit_print_button_int(self: &mut Self, text: &str, value: i64);
            emit_print_button_str(self: &mut Self, text: &str, value: &str);
            emit_clear_display(self: &mut Self);
            emit_clear_lines(self: &mut Self, count: usize);
            emit_clear_text_box(self: &mut Self);
            emit_debug_print(self: &mut Self, text: &str);
            emit_debug_new_line(self: &mut Self);
            emit_debug_clear(self: &mut Self);
            emit_set_color(self: &mut Self, color: i64);
            emit_reset_color(self: &mut Self);
            emit_set_bg_color(self: &mut Self, color: i64);
            emit_reset_bg_color(self: &mut Self);
            emit_set_focus_color(self: &mut Self, color: i64);
            emit_set_font(self: &mut Self, name: Option<&str>);
            emit_set_font_style(self: &mut Self, style: i64);
            emit_set_alignment(self: &mut Self, align: TextAlignment);
            emit_set_redraw(self: &mut Self, redraw: bool);
            emit_reset_style(self: &mut Self);
            emit_set_use_user_style(self: &mut Self, v: bool);
            emit_set_use_set_color_style(self: &mut Self, v: bool);
            emit_set_is_timeout(self: &mut Self, timeout: bool);
            emit_set_is_skip(self: &mut Self, skip: bool);
            emit_set_tooltip_color(self: &mut Self, fg: i64, bg: i64);
            emit_set_tooltip_delay(self: &mut Self, ms: i32);
            emit_set_tooltip_duration(self: &mut Self, ms: i32);
            emit_set_position(self: &mut Self, position: Option<emuera_core::PositionRef<'_>>, function: &str);
            emit_output_log(self: &Self, path: &Path, hide_info: bool, config: &Config) -> Result<bool, emuera_core::EmueraError>;
        }
    }

    impl RuntimeConsole for Captured {
        fwd! {
            as_query_mut(self: &mut Self) -> &mut dyn ConsoleQuery;
            print(self: &mut Self, text: &str);
            print_plain(self: &mut Self, text: &str);
            print_single_line(self: &mut Self, text: &str);
            print_html(self: &mut Self, html: &str, no_newline: bool) -> Result<(), emuera_core::EmueraError>;
            print_img(self: &mut Self, name: &str);
            print_shape(self: &mut Self, kind: &str, params: &[i32]);
            print_temporary_line(self: &mut Self, text: &str);
            new_line(self: &mut Self);
            print_c(self: &mut Self, text: &str, right_align: bool, config: &Config);
            draw_line(self: &mut Self, config: &Config);
            draw_custom_line(self: &mut Self, pattern: &str, config: &Config) -> Result<(), emuera_core::EmueraError>;
            set_draw_line_str(self: &mut Self, s: Option<String>);
            print_button(self: &mut Self, text: &str, value: ButtonValue);
            clear_display(self: &mut Self);
            clear_lines(self: &mut Self, count: usize);
            clear_text_box(self: &mut Self);
            debug_print(self: &mut Self, text: &str);
            debug_new_line(self: &mut Self);
            debug_clear(self: &mut Self);
            style(self: &Self) -> &ConsoleStyleState;
            style_mut(self: &mut Self) -> &mut ConsoleStyleState;
            reset_style(self: &mut Self);
            set_use_user_style(self: &mut Self, v: bool);
            set_use_set_color_style(self: &mut Self, v: bool);
            set_is_timeout(self: &mut Self, timeout: bool);
            set_is_skip(self: &mut Self, skip: bool);
            set_tooltip_color(self: &mut Self, fg: i64, bg: i64);
            set_tooltip_delay(self: &mut Self, ms: i32);
            set_tooltip_duration(self: &mut Self, ms: i32);
            set_position(self: &mut Self, position: Option<emuera_core::PositionRef<'_>>, function: &str);
            output_log(self: &Self, path: &Path, hide_info: bool, config: &Config) -> Result<bool, emuera_core::EmueraError>;
            last_line_is_temporary(self: &Self) -> bool;
            configure(self: &mut Self, config: &Config, replace: &ReplaceConfig);
            on_wait_input(self: &mut Self, req: &InputRequest);
            print_button_c(self: &mut Self, text: &str, value: ButtonValue, right_align: bool, config: &Config);
        }
    }

    let out = Rc::new(Cell::new(None));
    let (_root, _saves, mut process) = fixture_with_console(
        r#"@SYSTEM_TITLE
TOOLTIP_SETDURATION 40000
PRINT [0]
PRINT Name
PRINTL
PRINTL [1] A [2] B
INPUT
PRINTL [3] C
INPUT
PRINTC one
PRINTC two
PRINTC three
PRINTC four
PRINTL
PRINTL
CLEARLINE 0
QUIT
"#,
        "",
        false,
        Box::new(Captured {
            inner: HeadlessConsole::new(),
            out: Rc::clone(&out),
        }),
    );
    assert!(matches!(run(&mut process), RunOutcome::WaitInput(_)));
    process.submit_input(InputResponse::Int(1)).unwrap();
    assert!(matches!(run(&mut process), RunOutcome::WaitInput(_)));
    process.submit_input(InputResponse::Int(3)).unwrap();
    quit(&mut process);
    drop(process);

    let console = out.take().expect("captured console");
    assert_eq!(console.tooltip().duration_ms, 32767);
    // Skip the "Now Loading..." load label line.
    let display = &console.display_lines()[1..];
    // Line 0: "[0]" + "Name" joined into a single button (H2) with generation 0 (H1).
    assert_eq!(display[0].buttons.len(), 1);
    assert!(display[0].buttons[0].is_button && display[0].buttons[0].input_int == 0);
    // Line 1: "[1] A " and "[2] B" both have generation 0 (H1).
    assert_eq!(display[1].buttons[0].generation, 0);
    assert_eq!(display[1].buttons[1].generation, 0);
    // Line 2: echoed "1" from first INPUT; Line 3: "[3] C" after INPUT has incremented generation 1 (H1).
    assert_eq!(display[2].to_plain_text(), "1");
    assert!(display[3].buttons[0].is_button && display[3].buttons[0].input_int == 3);
    assert_eq!(display[3].buttons[0].generation, 1);
    // Line 4: echoed "3" from second INPUT; Line 5: all 4 PRINTC items before PRINTL share one logical line (H4).
    assert_eq!(display[4].to_plain_text(), "3");
    let printc_line_no = display[5].line_no;
    assert_eq!(display[5].align, DisplayLineAlignment::Left);
    let printc_text: String = display
        .iter()
        .filter(|l| l.line_no == printc_line_no)
        .map(emuera_console::DisplayLine::to_plain_text)
        .collect();
    assert!(printc_text.contains("three") && printc_text.contains("four"));
    // Last logical line: empty PRINTL produces single space line (M1).
    assert_eq!(display.last().unwrap().to_plain_text(), " ");
}

fn parity_game(config: &str, files: &[(&str, &str)]) -> (TempDir, RuntimeGame) {
    let root = TempDir::new();
    for (file, content) in [
        ("emuera.config", config),
        ("csv/GameBase.csv", "コード,12345\nバージョン名,EM+EE\nバージョン情報URL,https://example.test/game\n"),
    ]
    .into_iter()
    .chain(files.iter().copied())
    {
        let path = root.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("\u{feff}{content}")).unwrap();
    }
    let mut warnings = Vec::new();
    let game = RuntimeGame::load_with_options(&root.0, None, false, false, true, &mut warnings)
        .unwrap_or_else(|error| panic!("{error}\n{warnings:#?}"));
    (root, game)
}

#[test]
fn charadata_erd_accepts_selector_numbering_only_when_first_table_is_absent() {
    let (_root, game) = parity_game("UseERD:YES\n", &[
        ("erb/slots@2.erd", "1,TROOP\n2,ESCAPE\n"),
        ("erb/both@1.erd", "0,TROOP\n"),
        ("erb/both@2.erd", "1,TROOP\n"),
        ("erb/test.erh", "#DIM CHARADATA SLOTS, 3, 3\n#DIM CHARADATA BOTH, 3, 3\n"),
        ("erb/test.erb", r#"
@SYSTEM_TITLE
ADDVOIDCHARA
LOCALS '= "TROOP"
SLOTS:0:(LOCALS):0 = 41
SLOTS:0:ESCAPE:1 = 42
BOTH:0:TROOP:TROOP = 43
FLAG:0 = SLOTS:0:1:0
FLAG:1 = SLOTS:0:2:1
FLAG:2 = BOTH:0:0:1
FLAG:3 = GETNUM(SLOTS, "TROOP", 1)
CVARSET SLOTS, "TROOP", 44
FLAG:4 = SLOTS:0:1:0
QUIT
"#),
    ]);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    quit(&mut process);
    assert_eq!(flags(&process, 5), [41, 42, 43, -1, 44]);
}

#[test]
fn em_ee_erd_variables_and_methods_through_runtime() {
    let script = r#"
@SYSTEM_TITLE
ADDVOIDCHARA
TARGET = 0
HOGE:あああ = 10
CHOGE:AAA = 20
HOGE2D:あああ:ききき = 30
HOGE3D:あああ:ききき:すすす = 40
COLUMNDIV:0:CREATED = 50
LOCALS '= "あああ"
CVARSET CHOGE, "BBB", 60
DAY:WEEKDAY = 7
TIME:DAWN = 8
MONEY:COINS = 9
FLAG:0 = HOGE:LOCALS
FLAG:1 = CHOGE:0:AAA
FLAG:2 = HOGE2D:0:1
FLAG:3 = HOGE3D:0:1:2
FLAG:4 = COLUMNDIV:0:0
FLAG:5 = CHOGE:0:BBB
FLAG:6 = GETNUM(HOGE, "あああ")
FLAG:7 = GETNUM(CHOGE, "BBB", )
FLAG:8 = GETNUMB("CHOGE", "BBB")
FLAG:9 = GETNUM(HOGE2D, "ききき", 2)
FLAG:10 = GETNUMB("HOGE3D", "すすす", 3)
FLAG:11 = GETNUM(HOGE, "あああ", 1)
FLAG:12 = GETNUMB("HOGE", "あああ", 1)
FLAG:13 = GETNUM(HOGE3D, "すすす")
FLAG:14 = GETNUM(HOGE3D, "すすす", 4294967299)
LOCAL = 3
FLAG:15 = GETNUM(HOGE3D, "すすす", LOCAL)
FLAG:16 = GETNUM(CDFLAG, "ROW", 1)
FLAG:17 = GETNUMB("CDFLAG", "COLUMN_KEY", 2)
FLAG:18 = GETNUM(CDFLAG, "ROW")
FLAG:19 = GETNUM(ABL, "ABILITY", 1)
FLAG:20 = DAY:1 + TIME:DAWN + MONEY:COINS
FLAG:21 = GETNUM(DAY, "WEEKDAY")
FLAG:22 = GETCONFIG("UseERD")
FLAG:23 = GETCONFIG("VarsizeDimConfig")
FLAG:24 = GETCONFIG("CheckDuplicateIdentifier")
FLAG:25 = GETCONFIG("ZipSaveData")
FLAG:26 = GETCONFIG("ForbidUpdateCheck")
FLAG:27 = VARSIZE("HOGE2D", 2)
FLAG:28 = VARSIZE("HOGE2D")
RESULTS:1 '= ERDNAME(HOGE, 0)
RESULTS:2 '= ERDNAME(HOGE, 0, 1)
RESULTS:3 '= ERDNAME(CHOGE, 1)
RESULTS:4 '= ERDNAME(HOGE3D, 2, LOCAL)
RESULTS:5 '= ERDNAME(HOGE3D, -1, 3)
RESULTS:6 '= ERDNAME(CDFLAG, 0, 1)
RESULTS:7 '= GAMEBASE_VERSIONNAME
RESULTS:8 '= GAMEBASE_URL
RESULTS:9 '= DAYNAME:1
RESULTS:10 '= TIMENAME:1
RESULTS:11 '= MONEYNAME:1
RESULTS:12 '= GETCONFIGS("ReplaceContinuationBR")
RESULTS:13 '= GETCONFIGS("ValidExtension")
ERDNAME HOGE3D, 2, 3
QUIT
"#;
    let (_root, game) = parity_game(
        "UseERD:YES\nVarsizeDimConfig:YES\nCheckDuplicateIdentifier:YES\nZipSaveData:YES\nForbidUpdateCheck:YES\nReplaceContinuationBR:,\nValidExtension:png/webp\n",
        &[
            ("setting.json", r#"{"UseNewRandom":true}"#),
            ("csv/VariableSize.csv", "CDFLAG,3,3\n"),
            ("csv/Day.csv", "1,MONDAY\n"),
            ("csv/Day.als", "1,WEEKDAY\n"),
            ("csv/Time.csv", "1,DAWN\n"),
            ("csv/Money.csv", "1,COINS\n"),
            ("csv/Abl.csv", "0,ABILITY\n"),
            ("csv/Cdflag1.csv", "1,ROW\n"),
            ("csv/Cdflag2.csv", "2,COLUMN_KEY\n"),
            ("csv/Hoge.csv", "0,あああ\n1,ARG\n"),
            ("erb/Choge.erd", "0,AAA\n1,BBB\n"),
            ("erb/Hoge2D@1.erd", "0,あああ\n"),
            ("erb/Hoge2D@2.erd", "1,ききき\n"),
            ("erb/Hoge3D@1.erd", "0,あああ\n"),
            ("erb/Hoge3D@2.erd", "1,ききき\n"),
            ("erb/Hoge3D@3.erd", "2,すすす\n"),
            ("erb/ColumnDiv@2.erd", "0,CREATED\n"),
            ("erb/test.erh", "#DIM HOGE, 3\n#DIM CHARADATA CHOGE, 3\n#DIM HOGE2D, 3, 4\n#DIM HOGE3D, 3, 4, 5\n#DIM COLUMNDIV, 2, 3\n"),
            ("erb/test.erb", script),
        ],
    );
    assert!(game.setting.use_new_random);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    quit(&mut process);
    assert_eq!(
        flags(&process, 29),
        [10, 20, 30, 40, 50, 60, 0, 1, 1, 1, 2, -1, -1, -1, -1, 2, 1, 2, -1, -1, 24, 1, 1, 1, 1, 1, 1, 4, 3],
    );
    let actual: Vec<_> = process.game().var_data.str_1d(VariableCode::RESULTS)[..14]
        .iter().map(|value| value.as_deref().unwrap_or_default()).collect();
    assert_eq!(actual, [
        "すすす", "あああ", "", "BBB", "すすす", "", "", "EM+EE",
        "https://example.test/game", "MONDAY", "DAWN", "COINS", ",", "png/webp",
    ]);
}

#[test]
fn em_ee_disabling_erd_disables_lookup_methods() {
    let (_root, game) = parity_game("UseERD:NO\n", &[
        ("erb/test.erh", "#DIM HOGE, 2\n"),
        ("erb/Hoge.erd", "1,AAA\n"),
        ("erb/test.erb", r#"
@SYSTEM_TITLE
FLAG:0 = GETNUM(HOGE, "AAA")
FLAG:1 = GETNUMB("HOGE", "AAA")
ERDNAME HOGE, 1
QUIT
"#),
    ]);
    assert!(game.constant.erd.dims.is_empty());
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    quit(&mut process);
    assert_eq!(flags(&process, 2), [-1, -1]);
    assert_eq!(process.game().var_data.results(), "");
}

#[test]
fn em_ee_forbidden_count_warns_at_load_and_fails_at_execution() {
    let (_root, game) = parity_game("", &[
        ("csv/VariableSize.csv", "COUNT,-1\n"),
        ("erb/test.erb", "@SYSTEM_TITLE\nREPEAT 0\nREND\nQUIT\n"),
    ]);
    assert!(game.diag.warnings().iter().any(|warning| {
        warning.level == WarningLevel::Warn
            && warning.message == "COUNTの使用が禁止されているためREPEAT命令は実行時にエラーになります"
    }));
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    let error = process.run(100).unwrap_err();
    assert!(error.to_string().contains("呼び出された変数\"COUNT\"は設定により使用が禁止されています"), "{error}");
}

#[test]
fn em_ee_erd_identifier_collision_warnings_follow_config() {
    for (enabled, config) in [
        (true, "CheckDuplicateIdentifier:YES\n"),
        (false, "CheckDuplicateIdentifier:NO\n"),
    ] {
        let (_root, game) = parity_game(config, &[
            ("erb/test.erh", "#DIM HOGE, 3\n"),
            ("erb/Hoge.erd", "0,AAA\n1,BBB\n2,ARG\n"),
            ("erb/test.erb", "@SYSTEM_TITLE\nQUIT\n@TEST(ARG)\n#DIM AAA\n#DIMS BBB\nRETURN\n"),
        ]);
        for name in ["AAA", "BBB", "ARG"] {
            let message = format!("ローカル変数\"{name}\"がERDで定義された識別子と重複しています");
            assert_eq!(game.diag.warnings().iter().any(|warning| {
                warning.level == WarningLevel::Warn && warning.message == message
            }), enabled, "{name}");
        }
    }
}

#[test]
fn em_ee_hash_subdirectory_wins_function_override_and_loads_its_header_first() {
    let (_root, game) = parity_game("SearchSubdirectory:YES\nUseMacro:YES\n", &[
        ("erb/aaa/#preferred/library.erh", "#DEFINE ORDER_SIZE 7\n"),
        ("erb/aaa/aaa_regular/library.erh", "#DIM HEADER_ORDER, ORDER_SIZE\n"),
        ("erb/aaa/#preferred/library.erb", "@SELECT_WINNER\nRETURN 7\n"),
        ("erb/aaa/aaa_regular/library.erb", "@SELECT_WINNER\nRETURN 8\n"),
        ("erb/main.erb", "@SYSTEM_TITLE\nCALL SELECT_WINNER\nFLAG:0 = RESULT\nFLAG:1 = VARSIZE(\"HEADER_ORDER\", 0)\nQUIT\n"),
    ]);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    quit(&mut process);
    assert_eq!(flags(&process, 2), [7, 7]);
}

#[test]
fn em_ee_phase2_reflection_and_dynamic_variable_methods() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
SIF EXISTFUNCTION("NOPE") != 0 || EXISTFUNCTION("HELPER") != 1 || EXISTFUNCTION("FN_I") != 2 || EXISTFUNCTION("FN_S") != 3
    THROW EXISTFUNCTION kinds
SIF EXISTFUNCTION("helper") != 0 || EXISTFUNCTION("helper", 1) != 1 || EXISTFUNCTION("STRLENS") != 0
    THROW EXISTFUNCTION case / builtin
SIF EXISTMETH("FN_I") != 1 || EXISTMETH("FN_S") != 2 || EXISTMETH("HELPER") != 0
    THROW EXISTMETH
SIF GETMETH("FN_I", -1, 20) != 21 || GETMETH("MISSING", -7) != -7 || GETMETHS("FN_S", "d") != "fs" || GETMETHS("FN_I", "d") != "d"
    THROW GETMETH
SIF EXISTVAR("MYVAR") != (1 | 8) || EXISTVAR("MYSTR") != 2 || EXISTVAR("MYCONST") != (1 | 4) || EXISTVAR("NOPE") != 0 || EXISTVAR("FLAG") != 1
    THROW EXISTVAR bits
SIF ENUMFUNCBEGINSWITH("FN_") != 2 || RESULTS:0 != "FN_I" || RESULTS:1 != "FN_S" || ENUMFUNCENDSWITH("PER") != 1 || ENUMFUNCWITH("N_") != 2
    THROW ENUMFUNC
SIF ENUMVARBEGINSWITH("MY") != 4 || ENUMVARWITH("STR") != 1 || RESULTS:0 != "MYSTR"
    THROW ENUMVAR
SIF ENUMMACROWITH("MAC") != 1 || RESULTS:0 != "MYMAC" || ISDEFINED("MYMAC") != 1 || ISDEFINED("NOPE") != 0
    THROW ENUMMACRO / ISDEFINED
FLAG:3 = 42
SIF GETVAR("FLAG:3") != 42 || GETVARS("MYSTR") != "init" || GETVAR("MYCONST") != 7
    THROW GETVAR
SIF SETVAR("FLAG:4", 9) != 1 || FLAG:4 != 9
    THROW SETVAR int
SETVAR "MYSTR", "changed"
SIF MYSTR != "changed"
    THROW SETVAR as instruction
VARSETEX "MYVAR", 5
SIF MYVAR:0:0 != 5 || MYVAR:2:3 != 5
    THROW VARSETEX all dims
VARSETEX "MYVAR:1:0", 8, 0, 1, 3
SIF MYVAR:1:0 != 5 || MYVAR:1:1 != 8 || MYVAR:1:2 != 8 || MYVAR:1:3 != 5 || MYVAR:0:1 != 5
    THROW VARSETEX range
SIF REGEXPMATCH("a1b22c333", "[0-9]+") != 3
    THROW REGEXPMATCH count
SIF REGEXPMATCH("k=v; x=y", "([a-z])=([a-z])", 1) != 2 || RESULT:1 != 3 || RESULTS:0 != "k=v" || RESULTS:2 != "v" || RESULTS:4 != "x"
    THROW REGEXPMATCH output
SIF REGEXPMATCH("ab", "(a)(b)", FLAG:5, MYARR) != 1 || FLAG:5 != 3 || MYARR:1 != "a" || MYARR:2 != "b"
    THROW REGEXPMATCH ref
SIF REGEXPMATCH("xxyzz", "(.)\\1") != 2 || REGEXPMATCH("a1b2", "(?<=b)\\d") != 1
    THROW REGEXPMATCH backreference/lookbehind
SIF EXISTFILE("csv/TRAIN.CSV") != 1 || EXISTFILE("csv/NONE.CSV") != 0 || EXISTFILE("../x") != 0
    THROW EXISTFILE
SIF ENUMFILES("csv", "CHARA*.CSV") != 2 || ENUMFILES("csv") != 4 || ENUMFILES("..") != 0
    THROW ENUMFILES
SIF GETDOINGFUNCTION() != "SYSTEM_TITLE" || GETMEMORYUSAGE() < 0 || CLEARMEMORY() != 0
    THROW GETDOINGFUNCTION / memory
CALL HELPER
SIF HTML_STRINGLEN("<b>abc</b>") != 3 || HTML_STRINGLINES("abcdef", 4) != 2 || HTML_SUBSTRING("abcdef", 4) != "abcd" || RESULTS:1 != "ef"
    THROW HTML_STRING*
PRINTL first
PRINTL second
SIF GETDISPLAYLINE(LINECOUNT - 1) != "second" || GETDISPLAYLINE(-1) != "" || GETDISPLAYLINE(99999) != ""
    THROW GETDISPLAYLINE
QUIT
@HELPER
SIF GETDOINGFUNCTION() != "HELPER"
    THROW GETDOINGFUNCTION in callee
@FN_I(X)
#FUNCTION
RETURNF X + 1
@FN_S
#FUNCTIONS
RETURNF "fs"
"#,
        "#DIM MYVAR, 3, 4\n#DIMS MYSTR = \"init\"\n#DIM CONST MYCONST = 7\n#DIMS MYARR, 5\n#DEFINE MYMAC 1\n",
        false,
    );
    quit(&mut process);
}

#[test]
fn em_ee_phase2_flow_and_dynamic_variable_instructions() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
TRYCALLF NOT_DEFINED
TRYCALLFORMF NOT_%"DEFINED"%
TRYCALLF FN_SET(5)
SIF FLAG:0 != 5
    THROW TRYCALLF did not call an existing #FUNCTION
VARS QUESTION = "answer"
VARI ANSWER = 42
VARI INTEGER, 3
REPEAT 3
    INTEGER:COUNT = COUNT * 14
REND
SIF QUESTION != "answer" || ANSWER != 42 || INTEGER:2 != 28 || VARSIZE("INTEGER") != 3
    THROW VARI/VARS
REPEAT 2
    VARI RUNTIME_INIT = ANSWER + COUNT
    SIF RUNTIME_INIT != 42 + COUNT
        THROW VARI initializer is evaluated at runtime
    RUNTIME_INIT += 100
REND
IF ANSWER
    VARS SAME_NAME = "a\b"
ELSE
    VARS SAME_NAME = "x"
ENDIF
SIF SAME_NAME != "a\\b"
    THROW VARS redeclaration in another branch
VARS EMPTY_INIT =
SIF EMPTY_INIT != ""
    THROW VARS without a value
VARI ZERO_INIT
SIF ZERO_INIT != 0
    THROW VARI without a value
UPDATECHECK
SIF RESULT != 3
    THROW UPDATECHECK offline result
FORCE_BEGIN FIRST
@EVENTFIRST
FLAG:1 = 1
QUIT_AND_RESTART
@FN_SET(X)
#FUNCTION
FLAG:0 = X
RETURNF 0
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 2), [5, 1]);
    assert!(process.restart_requested(), "QUIT_AND_RESTART asks the host to reboot");
}

#[test]
fn emuera_net_vvii_instructions_and_functions() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
#DIMS NAMES, 5
#DIM NUMS, 6
NAMES:0 = カキ
NAMES:1 = あか
NAMES:2 = がっこう
NAMES:3 = いぬ
NAMES:4 = かき
ARRAYSORTLOCALE NAMES, "ja-JP", FORWARD, 0, 5
SIF NAMES:0 != "あか" || NAMES:1 != "いぬ" || NAMES:2 != "かき" || NAMES:3 != "カキ" || NAMES:4 != "がっこう"
    THROW ARRAYSORTLOCALE %NAMES:0%,%NAMES:1%,%NAMES:2%,%NAMES:3%,%NAMES:4%
ARRAYSORTLOCALE NAMES, "ja-JP", BACK
SIF NAMES:0 != "がっこう"
    THROW ARRAYSORTLOCALE BACK
NUMS:1 = 7
NUMS:4 = 7
NUMS:5 = 7
MATCHALL NUMS, 7
SIF RESULT != 3 || RESULT:1 != 1 || RESULT:2 != 4 || RESULT:3 != 5
    THROW MATCHALL {RESULT}
MATCHALL NUMS, 7, 2, 5
SIF RESULT != 1 || RESULT:1 != 4
    THROW MATCHALL range
CALL SIZE_OF_REF(NAMES)
SIF RESULT != 5
    THROW VARSIZE on a REF argument
VARSIZE NUMS
SIF RESULT != 6
    THROW VARSIZE
ENCODETOUNI %NAMES:4%あ
SIF RESULT != 3 || RESULT:1 != 0x3042 || RESULT:3 != 0x3042
    THROW ENCODETOUNI takes a FORM string
SIF GETCSVNOBYNAME("Guest") != 1 || GETCSVNOBYNAME("None") != -1
    THROW GETCSVNOBYNAME
SIF HASH_XXH32("abc") != 0x32D153FF
    THROW HASH_XXH32
QUIT
@SIZE_OF_REF(ARR)
#DIMS REF ARR, 0
VARSIZE ARR
RETURN RESULT
"#,
        "",
        false,
    );
    quit(&mut process);
}

#[test]
fn arraymsort_sorts_function_private_arrays() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
CALL SORT_PRIVATE
QUIT
@SORT_PRIVATE
#DIM KEYS, 5
#DIM VALS, 5
#DIMS LABELS, 5
KEYS:0 = -3
KEYS:1 = -1
KEYS:2 = -2
VALS:0 = 30
VALS:1 = 10
VALS:2 = 20
LABELS:0 = c
LABELS:1 = a
LABELS:2 = b
ARRAYMSORT KEYS, VALS, LABELS
SIF KEYS:0 != -3 || KEYS:1 != -2 || KEYS:2 != -1
    THROW keys {KEYS:0},{KEYS:1},{KEYS:2}
SIF VALS:0 != 30 || VALS:1 != 20 || VALS:2 != 10
    THROW vals {VALS:0},{VALS:1},{VALS:2}
SIF LABELS:0 != "c" || LABELS:1 != "b" || LABELS:2 != "a"
    THROW labels %LABELS:0%,%LABELS:1%,%LABELS:2%
"#,
        "",
        false,
    );
    quit(&mut process);
}

#[test]
fn em_ee_phase2_callsharp_is_reported_as_unsupported() {
    let (_root, _saves, mut process) = fixture("@SYSTEM_TITLE\nCALLSHARP Plugin.Main\nQUIT\n", "", false);
    let err = process.run(1_000).unwrap_err();
    assert!(err.to_string().contains("CALLSHARP"), "{err}");
}

#[test]
fn em_ee_phase2_text_io_paths_and_outputlog_file_name() {
    let (root, saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
SIF SAVETEXT("hello", "notes/memo.txt") == 0
    THROW SAVETEXT path
SIF LOADTEXT("notes/memo.txt") != "hello"
    THROW LOADTEXT path
SIF SAVETEXT("x", "notes/evil.erb") != 0 || SAVETEXT("x", "../escape.txt") != 0 || LOADTEXT("../escape.txt") != ""
    THROW SAVETEXT/LOADTEXT must refuse other extensions and parent folders
SIF SAVETEXT("numbered", 3) == 0 || LOADTEXT(3) != "numbered"
    THROW numbered text files still work
PRINTL logged line
OUTPUTLOG "logs/custom.log", 1
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert!(root.0.join("notes/memo.txt").is_file());
    assert!(!root.0.join("notes/evil.erb").exists());
    let log = fs::read(saves.0.join("logs/custom.log")).expect("OUTPUTLOG wrote the named file");
    let utf16: Vec<u16> = log.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    let text = format!("{}{}", String::from_utf8_lossy(&log), String::from_utf16_lossy(&utf16));
    assert!(text.contains("logged line"), "log content: {text:?}");
}

#[test]
fn em_methods_dispatch_through_erb() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
XML_DOCUMENT "x","<r><n>value</n></r>"
SIF RESULT != 1 || XML_GET_BYNAME("x","/r/n") != 1
    THROW XML dispatch failed
MAP_CREATE "m"
MAP_SET "m","k","v"
SIF RESULT != 1 || MAP_GET("m","k") != "v"
    THROW MAP dispatch failed
DT_CREATE "t"
DT_COLUMN_ADD "t","n","int16",0
DT_COLUMN_OPTIONS "t","n",DEFAULT,12
DT_ROW_ADD "t"
FLAG:1 = RESULT
DT_ROW_ADD "t","n",13
FLAG:2 = RESULT
DT_SELECT "t","n >= 12"
SIF RESULT != 2 || RESULT:1 != FLAG:1 || RESULT:2 != FLAG:2
    THROW DT_SELECT results failed
SIF DT_SELECT("t","n = 13") != 1 || RESULT:1 != FLAG:2
    THROW DT_SELECT expression failed
DT_TOXML "t"
FLAG:0 = DT_FROMXML("copy",RESULTS:1,RESULTS:0)
SIF FLAG:0 != 1 || DT_CELL_GET("copy",0,"n") != 12 || DT_CELL_GET("copy",1,"n") != 13
    THROW DT_TOXML results failed
KEYS:0 = 2
KEYS:1 = 1
LABELS:0 = two
LABELS:1 = one
SORT_TARGETS:0 = KEYS
SORT_TARGETS:1 = LABELS
ARRAYMSORTEX KEYS,SORT_TARGETS
SIF RESULT != 1 || KEYS:0 != 1 || LABELS:0 != "one"
    THROW ARRAYMSORTEX statement failed
KEYS:0 = 2
KEYS:1 = 1
SIF ARRAYMSORTEX(KEYS,SORT_TARGETS) != 1 || KEYS:0 != 1 || LABELS:0 != "two"
    THROW ARRAYMSORTEX expression failed
QUIT
"#,
        "#DIM KEYS, 2\n#DIMS LABELS, 2\n#DIMS SORT_TARGETS, 2\n",
        true,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 1), [1]);
}

#[test]
fn em_ee_phase5_graphics_text_lines_rotation_and_sound_commands() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
SIF GCREATE(1, 200, 50) == 0
    THROW GCREATE
GSETFONT 1, "MS Gothic", 20, 1
SIF GGETFONT(1) != "MS Gothic" || GGETFONTSIZE(1) != 20 || GGETFONTSTYLE(1) != 1
    THROW font getters
GSETBRUSH 1, 0xFFFF0000
SIF GDRAWTEXT(1, "あいう", 0, 0) == 0
    THROW GDRAWTEXT
GGETTEXTSIZE "あいう", "MS Gothic", 20
SIF RESULT <= 0 || RESULT:1 <= 0
    THROW GGETTEXTSIZE
GSETPEN 1, 0xFF00FF00, 3
SIF GGETPEN(1) != 0xFF00FF00 || GGETPENWIDTH(1) != 3 || GGETBRUSH(1) != 0xFFFF0000
    THROW pen / brush getters
GDASHSTYLE 1, 1, 0
SIF GDRAWLINE(1, 0, 40, 199, 40) == 0 || GGETCOLOR(1, 1, 40) != 0xFF00FF00
    THROW GDRAWLINE
GCREATE 2, 10, 4
GCLEAR 2, 0xFF0000FF
SIF GDRAWGWITHROTATE(1, 2, 90, 100, 25) == 0 || GGETCOLOR(1, 100, 25) != 0xFF0000FF
    THROW GDRAWGWITHROTATE
SIF SPRITEDISPOSEALL(1) != 0 || EXISTSOUND("none.mp3") != 0
    THROW SPRITEDISPOSEALL / EXISTSOUND
PLAYSOUND "se.mp3", 2
PLAYBGM "bgm.ogg"
SETSOUNDVOLUME 150
SETBGMVOLUME 40
STOPSOUND
STOPBGM
BITMAP_CACHE_ENABLE 1
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    // Antialiased CJK strokes can have very few fully opaque pixels on Linux.
    // Measure the equivalent area of opaque red, excluding the line and rotated image.
    let bitmap = process.contents().graphics(1).and_then(|g| g.bitmap()).expect("text bitmap");
    let red_alpha: u32 = bitmap.enumerate_pixels()
        .filter(|(x, y, p)| *x < 90 && *y < 30 && p.0[..3] == [255, 0, 0])
        .map(|(_, _, p)| u32::from(p.0[3]))
        .sum();
    assert!(red_alpha > 20 * 255, "GDRAWTEXT red glyph coverage (alpha sum): {red_alpha}");
    use emuera_core::SoundCommand as S;
    let sounds: Vec<S> = process
        .console_mut()
        .take_frontend_events()
        .into_iter()
        .filter_map(|e| match e {
            emuera_console::FrontendEvent::Sound(cmd) => Some(cmd),
            _ => None,
        })
        .collect();
    assert_eq!(sounds, [
        S::PlaySound { file: "se.mp3".into(), count: 2 },
        S::PlayBgm { file: "bgm.ogg".into() },
        S::SoundVolume(100),
        S::BgmVolume(40),
        S::StopSound,
        S::StopBgm,
    ]);
}

#[test]
fn em_ee_phase6_compat_fixes_found_by_the_sample_game() {
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
SIF COLOR_FROMNAME("") != -1 || COLOR_FROMNAME("nosuchcolor") != -1 || COLOR_FROMNAME("red") != 0xFF0000
    THROW COLOR_FROMNAME unknown names return -1
SIF STRFIND("abc", "b", -1) != 1 || STRFINDU("abc", "b", -5) != -1 || STRFIND("abc", "c", 1) != 2
    THROW STRFIND negative start searches from 0 and STRFINDU negative start returns -1
SIF MOVETEXTBOX(10, 20, 300) != 1 || RESUMETEXTBOX() != 1
    THROW MOVETEXTBOX / RESUMETEXTBOX
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    let moves: Vec<_> = process
        .console_mut()
        .take_frontend_events()
        .into_iter()
        .filter_map(|e| match e {
            emuera_console::FrontendEvent::MoveTextBox(place) => Some(place),
            _ => None,
        })
        .collect();
    assert_eq!(moves, [Some([10, 20, 300]), None]);
}

#[test]
fn em_ee_phase6_load_errors_do_not_block_start_up() {
    // C# Process.Initialize ignores `noError` and begins TITLE; only the error line fails when run.
    let root = TempDir::new();
    fs::create_dir(root.0.join("csv")).unwrap();
    fs::create_dir(root.0.join("erb")).unwrap();
    fs::write(root.0.join("csv/GAMEBASE.CSV"), "\u{feff}コード,1\n").unwrap();
    fs::write(root.0.join("erb/a.erb"), "\u{feff}@SYSTEM_TITLE\nFLAG:0 = 7\nQUIT\n@NEVER_CALLED\nBREAK\n").unwrap();
    let mut warnings = Vec::new();
    let game = emuera_runtime::RuntimeGame::load_with_options(&root.0, None, false, false, false, &mut warnings)
        .expect("a game with a load error still starts");
    let mut all = warnings;
    all.extend(game.diag.warnings().iter().cloned());
    assert!(all.iter().any(|w| w.message.contains("BREAK")), "the load error is still reported: {all:?}");
}

/// eraTW 4.920 起動時に踏んだ C# 互換性の差異:
/// - `WINDOW_TITLE` は __CALC__ だが代入可能 (C# getChangeableVariable は IsConst のみ検査)
/// - INT_EXPRESSION 引数の末尾カンマは ReduceArguments で黙って無視される (`SIF A && B,`)
/// - REF 引数に添字付き配列を渡すと添字は無視され配列全体が参照される (`CALL F(iRand:1)`)
#[test]
fn eratw_startup_csharp_parity() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
#DIM ARR, 3
WINDOW_TITLE = %GAMEBASE_TITLE% 1.00
WINDOW_TITLE '= "TITLE_X"
SIF WINDOW_TITLE == "TITLE_X"
    FLAG:0 = 1
SIF FLAG:0 == 1 && !FLAG:9,
    FLAG:1 = 1
IF 1,
    FLAG:2 = 1
ENDIF
ARR:0 = 5
CALL SETREF(ARR:1)
FLAG:3 = ARR:2
QUIT

@SETREF(pArr)
#DIM REF pArr
pArr:2 = pArr:0 + 2
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 4), [1, 1, 1, 7]);
}

/// erablue_resort 起動時に踏んだ EM+EE 互換性の差異:
/// - `PRINT_IMG src, width, height[, ypos]` / `src, srcb, ...` / `src, srcb, srcm, ...` の拡張形式
/// - `DT_COLUMN_ADD` の type 省略時は string (5)
#[test]
fn erablue_startup_emee_parity() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
PRINT_IMG "logo"
PRINT_IMG "logo", 5330, 1520
PRINT_IMG "logo", 100, 100, -5
PRINT_IMG "normal", "hover", 200, 100, 0
PRINT_IMG "normal", "hover", "mask", 200, 100, 0
PRINTL
DT_CREATE "db"
DT_COLUMN_ADD "db", "名前"
FLAG:0 = DT_COLUMN_EXIST("db", "名前")
DT_ROW_ADD "db", "名前", "アリス"
FLAG:1 = RESULT > 0
SIF DT_CELL_GETS("db", 0, "名前") == "アリス"
    FLAG:2 = 1
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 3), [5, 1, 1]);
}

/// erablue_resort のロード後 CSV チェック高速化で追加した高速経路が従来と同じ結果になること:
/// FINDELEMENT / FINDLASTELEMENT / MATCH の行スライス走査 (グローバル・キャラ・組込・LOCAL)、
/// VARSET の一括書き込み、SET の単一評価コンテキスト経路 (C# と同じ右辺→左辺の順)、
/// EXISTFUNCTION / ENUMFUNC* のキャッシュ。
#[test]
fn fast_paths_match_generic_semantics() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
ADDCHARA 1
GARR:3 = 7
GARR:8 = 7
CARR:0:5 = 9
FLAG:10 = 4
LOCAL:2 = 6
SIF FINDELEMENT(GARR, 7) != 3 || FINDLASTELEMENT(GARR, 7) != 8 || FINDELEMENT(GARR, 7, 4, 8) != -1
    THROW FINDELEMENT global
SIF FINDELEMENT(CARR:0:0, 9) != 5 || FINDELEMENT(CARR:0:0, 1) != -1
    THROW FINDELEMENT chara
SIF FINDELEMENT(FLAG, 4) != 10 || FINDELEMENT(LOCAL, 6) != 2
    THROW FINDELEMENT builtin/local
SIF MATCH(GARR, 7) != 2 || MATCH(GARR, 7, 0, 5) != 1 || MATCH(CARR:0:0, 9) != 1
    THROW MATCH
RESULTS:3 = abc
VARSET RESULTS
SIF RESULTS:3 != "" || RESULTS:(VARSIZE("RESULTS") - 1) != ""
    THROW VARSET RESULTS
VARSET GARR, 5, 2, 4
SIF GARR:1 != 0 || GARR:2 != 5 || GARR:3 != 5 || GARR:4 != 0 || GARR:8 != 7
    THROW VARSET range
VARSET CARR:0:0, 3
SIF CARR:0:0 != 3 || CARR:0:9 != 3
    THROW VARSET chara
LOCALS:1 = x
VARSET LOCALS, "y"
SIF LOCALS:0 != "y" || LOCALS:1 != "y"
    THROW VARSET LOCALS
IDX = 1
GARR:IDX = BUMP()
SIF GARR:2 != 100 || GARR:1 != 0
    THROW SET order rhs then lhs indices
FLAG:20 = 5
FLAG:20 += 3
FLAG:20 *= 2
FLAG:20 --
STR:0 = ab
STR:0 += "cd"
SIF FLAG:20 != 15 || STR:0 != "abcd"
    THROW SET compound
SIF EXISTFUNCTION("BUMP") != 2 || EXISTFUNCTION("bump") != 0 || EXISTFUNCTION("bump", 1) != 2 || EXISTFUNCTION("NOPE") != 0
    THROW EXISTFUNCTION
SIF ENUMFUNCBEGINSWITH("BU") != 1 || RESULTS:0 != "BUMP" || ENUMFUNCENDSWITH("TITLE") != 1
    THROW ENUMFUNC
QUIT

@BUMP
#FUNCTION
IDX = 2
RETURNF 100
"#,
        "#DIM GARR, 10\n#DIM CHARADATA CARR, 10\n#DIM IDX\n",
        false,
    );
    quit(&mut process);
}

#[test]
fn varsize_function_on_ref_parameter_uses_bound_array() {
    // SinEraTenseiP MOUSE_UI_STORE: `FOR LOCAL, 0, VARSIZE("rMenu")` with `#DIMS REF rMenu, 0`.
    // A constant-string VARSIZE must not be folded at load time for a private/REF variable.
    let (_root, _saves, mut process) = fixture(
        r#"@SYSTEM_TITLE
CALL OUTER
QUIT
@OUTER
#DIMS lMenu = "a", "b", "c"
SIF VARSIZE("lMenu") != 3
    THROW outer={VARSIZE("lMenu")}
CALL INNER(lMenu)
@INNER(rMenu)
#DIMS REF rMenu, 0
SIF VARSIZE("rMenu") != 3
    THROW ref={VARSIZE("rMenu")}
"#,
        "",
        false,
    );
    quit(&mut process);
}

#[test]
fn string_assignment_keeps_leading_fullwidth_space() {
    // C# skips only half-width spaces after `=` in a string assignment (SinEraTenseiP map tiles).
    let (_root, _saves, mut process) = fixture(
        "@SYSTEM_TITLE\nRESULTS = \u{3000}\nSIF RESULTS != \"\u{3000}\"\n    THROW len={STRLENS(RESULTS)}\nRESULTS =   a b  \nSIF RESULTS != \"a b\"\n    THROW trim [%RESULTS%]\nQUIT\n",
        "",
        false,
    );
    quit(&mut process);
}

#[test]
fn tryc_goto_form_and_tryc_call_reach_catch_when_missing() {
    // C# GOTO_Instruction: a constant missing label (folded at load, also through TOSTR)
    // falls through to the next line; TRYCCALL still reaches CATCH.
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
CALL TEST_TRYC_FLOW
QUIT

@TEST_TRYC_FLOW
TRYCGOTO TARGET_OK
CATCH
    THROW unexpected catch 0
ENDCATCH
$TARGET_OK
FLAG:0 = 1

TRYCGOTO NO_SUCH_LBL
FLAG:1 = 1
CATCH
    THROW unexpected catch 1
ENDCATCH

TRYCGOTOFORM %"FORM_OK"%
CATCH
    THROW unexpected catch 2
ENDCATCH
$FORM_OK
FLAG:2 = 1

TRYCGOTOFORM %"NO_SUCH_" + TOSTR(1)%
FLAG:3 = 1
CATCH
    THROW unexpected catch 3
ENDCATCH

TRYCCALL MISSING_SUB
    THROW unexpected fallthrough 4
CATCH
    FLAG:4 = 1
ENDCATCH

TRYCCALL EXISTING_SUB
CATCH
    THROW unexpected catch 5
ENDCATCH
RETURN

@EXISTING_SUB
FLAG:5 = 1
RETURN
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 6), [1, 1, 1, 1, 1, 1]);
}

#[test]
fn nextcom_runs_once_and_is_cleared() {
    // EXEC-01: after NEXTCOM dispatches a command, NEXTCOM must become -1; leaving it at 0
    // re-dispatched @COM0 forever (EVENTCOMEND restarts at the post-EVENTTRAIN step).
    let (_root, _saves, mut process) = fixture(
        r#"
@EVENTFIRST
ADDCHARA 0
BEGIN TRAIN
@EVENTTRAIN
NEXTCOM = 0
@COM_ABLE0
RETURN 1
@SHOW_STATUS
@SHOW_USERCOM
@COM0
FLAG:0 += 1
SIF FLAG:0 > 3
    QUIT
RETURN 1
@SOURCE_CHECK
@EVENTCOMEND
"#,
        "",
        false,
    );
    // Title menu: start a new game.
    wait(&mut process, InputResponse::Int(0));
    assert!(matches!(run(&mut process), RunOutcome::WaitInput(_)));
    assert_eq!(flags(&process, 1), [1]);
    assert_eq!(process.game().var_data.nextcom(), -1);
}

#[test]
fn skipdisp_input_with_default_uses_default() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
SKIPDISP 1
INPUT 7
FLAG:0 = RESULT
INPUTS "abc"
SIF RESULTS == "abc"
    FLAG:1 = 1
SKIPDISP 0
QUIT
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 2), [7, 1]);
}

#[test]
fn ref_formal_param_with_subscript_executes_like_csharp() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
LOCALS:0 = a
LOCALS:1 = b
CALL UPDATE_BOTH(1, LOCALS, LOCALS:1)
SIF LOCALS:0 != "x" || LOCALS:1 != "y"
    THROW %LOCALS:0%/%LOCALS:1%
RESULTS:0 '= LOCALS:0
RESULTS:1 '= LOCALS:1
QUIT

@UPDATE_BOTH(NUM_ARG, STR_REF, STR_REF:1)
#DIM NUM_ARG
#DIMS REF STR_REF
STR_REF:0 = x
STR_REF:1 = y
RETURN
"#,
        "",
        false,
    );
    quit(&mut process);
    let results = process.game().var_data.str_1d(VariableCode::RESULTS);
    assert_eq!(
        [results[0].as_deref(), results[1].as_deref()],
        [Some("x"), Some("y")]
    );
}

#[test]
fn calling_errored_function_reports_load_error_not_missing() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
CALL BROKEN_SUB(1)
QUIT

@BROKEN_SUB(123)
RETURN
"#,
        "",
        false,
    );
    let err = process.run(1_000).unwrap_err().to_string();
    assert!(
        err.contains("代入可能な変数") && !err.contains("見つかりません"),
        "expected original Pass-2 error for CALL @BROKEN_SUB, got: {err}"
    );

    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
LOCAL = BROKEN_FN(1)
QUIT

@BROKEN_FN(123)
#FUNCTION
RETURNF 1
"#,
        "",
        false,
    );
    let err = process.run(1_000).unwrap_err().to_string();
    assert!(
        err.contains("代入可能な変数") && !err.contains("見つかりません"),
        "expected original Pass-2 error for BROKEN_FN(), got: {err}"
    );
}

#[test]
fn variant_compat_for_omitted_start_findelement_5arg_and_varset_2d() {
    let (_root, _saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
#DIM ARR = 10, 20, 30, 20
#DIMS S2D, 2, 2
FOR LOCAL, , 4
    FLAG:0 += LOCAL
NEXT
SIF FLAG:0 != 6
    THROW FOR omitted start: {FLAG:0}
SIF FINDELEMENT(ARR, 20, 0, 4, BUMP_FIVE()) != 1
    THROW FINDELEMENT 5arg
SIF FINDLASTELEMENT(ARR, 20, 0, 4, BUMP_FIVE()) != 3
    THROW FINDLASTELEMENT 5arg
SIF FLAG:1 != 2
    THROW 5th arg side effect: {FLAG:1}
S2D:0:0 = foo
S2D:1:1 = bar
VARSET S2D, -1
SIF S2D:0:0 != "" || S2D:1:1 != ""
    THROW VARSET S2D: [%S2D:0:0%]/[%S2D:1:1%]
QUIT

@BUMP_FIVE
#FUNCTION
FLAG:1 += 1
RETURNF 1
"#,
        "",
        false,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 2), [6, 2]);
}

#[test]
fn variant_compat_use_rename_in_chara_csv() {
    let dir = TempDir::new();
    let saves = TempDir::new();
    let csv = dir.0.join("csv");
    let erb = dir.0.join("erb");
    fs::create_dir_all(&csv).unwrap();
    fs::create_dir_all(&erb).unwrap();
    fs::write(
        csv.join("GAMEBASE.CSV"),
        "コード,1\nバージョン,100\nタイトル,RenameCharaTest\n",
    )
    .unwrap();
    fs::write(dir.0.join("emuera.config"), "_Rename.csvを利用する:YES\n").unwrap();
    fs::write(dir.0.join("setting.json"), r#"{"UseRenameInCharaCSV":true}"#).unwrap();
    fs::write(csv.join("_Rename.csv"), "401,スキル:ディア\n").unwrap();
    fs::write(csv.join("ABL.CSV"), "0,スキル1\n").unwrap();
    fs::write(
        csv.join("Chara0.csv"),
        "番号,0\n名前,ピクシー\n能力,0,[[スキル:ディア]]\n",
    )
    .unwrap();
    fs::write(
        erb.join("MAIN.ERB"),
        "@SYSTEM_TITLE\nADDCHARA 0\nFLAG:0 = ABL:0:0\nQUIT\n",
    )
    .unwrap();

    let game = RuntimeGame::load_from_dir(&dir.0, Some(saves.0.clone()), false, false).unwrap();
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    quit(&mut process);
    assert_eq!(flags(&process, 1), [401]);
}

#[test]
fn console_history_matches_native_load_label_warnings_and_outputlog_notice() {
    // Emuera Compatibility Survey 1.3.0 (Native 1824+v24): the console starts with the
    // LoadLabel line, load warnings print as `警告Lv{n}:{file}:{line}行目:{message}` plus the raw
    // source line, and OUTPUTLOG prints a notice after writing (EVENT_PRI_DUPLICATE_20261115,
    // ARRAYCOPY274_SELF).
    let (_root, _saves, mut process) = fixture(
        "\n@SYSTEM_TITLE\nPRINTL before\nOUTPUTLOG\nPRINTL after\nQUIT\n@EVENTFIRST\n#PRI\n#PRI\nRETURN\n",
        "",
        true,
    );
    quit(&mut process);
    let lines: Vec<String> = process.console().plain_log_text().lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        [
            "Now Loading...",
            "警告Lv1:test.erb:9行目:#PRIが重複して使われています",
            "#PRI",
            "before",
            "※※※ログファイルをemuera.logに出力しました※※※",
            "after",
        ]
    );
}

#[test]
fn array_shift_remove_sort_follow_csharp_order_and_bounds() {
    // C# Process.ScriptProc / VariableEvaluator (Survey ARRAYSHIFTEFFECT181_*, ARRAYREMOVE278_*,
    // ARRAYSORT_BOUNDARY_20261114_*): ARRAYSHIFT evaluates the fill value last and skips it
    // when shift or count is 0; start >= length is an error.
    let (_root, _saves, mut process) = fixture(
        "\n@SYSTEM_TITLE\nZZ:0 = 1\nZZ:1 = 2\nZZ:2 = 3\nARRAYSHIFT ZZ, 0, FILL()\nARRAYSHIFT ZZ, 1, FILL(), 0, 0\nFLAG:0 = TRACE\nARRAYSHIFT ZZ, 1, FILL(), 1\nFLAG:1 = TRACE\nFLAG:2 = ZZ:1\nFLAG:3 = ZZ:2\nQUIT\n@FILL\n#FUNCTION\nTRACE += 1\nRETURNF 9\n",
        "#DIM ZZ, 3\n#DIM TRACE\n",
        true,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 4), [0, 1, 9, 2]);

    for (body, message) in [
        ("ARRAYREMOVE ZZ, 3, 1", "命令ARRAYREMOVEの第２引数(3)が配列ZZの範囲を超えています"),
        ("ARRAYREMOVE ZZ, -1, 1", "ARRAYREMOVEの第２引数が負の値(-1)です"),
        ("ARRAYREMOVE ZZ, 1, -1", "ARRAYREMOVEの第３引数が負の値(1)です"),
        ("ARRAYSORT ZZ, FORWARD, 3", "命令ARRAYSORTの第３引数(3)が配列ZZの範囲を超えています"),
        ("ARRAYSORT ZZ, FORWARD, 1, 3", "命令ARRAYSORTの第３引数(1)と第4変数(3)の和が配列ZZの範囲を超えています"),
        ("ARRAYSHIFT ZZ, 1, 0, 3", "命令ARRAYSHIFTの第４引数(3)が配列ZZの範囲を超えています"),
    ] {
        let (_root, _saves, mut process) =
            fixture(&format!("\n@SYSTEM_TITLE\n{body}\nQUIT\n"), "#DIM ZZ, 3\n", true);
        let err = process.run(1_000_000).unwrap_err();
        assert!(err.to_string().contains(message), "{body}: {err}");
    }
}

#[test]
fn array_search_functions_evaluate_range_then_indices_then_target_like_csharp() {
    // C# MatchMethod / SumArrayMethod / FindElementMethod (Survey MATCHARRAY_PARENT_20261116_*,
    // ARRAY_BOUNDARY_NORMAL_CORRECTED_20261115): start/end first, then every index of the
    // variable (GetFixedVariableTerm), then the target value.
    let (_root, _saves, mut process) = fixture(
        "\n@SYSTEM_TITLE\nORD = 0\nFLAG:0 = MATCH(ZZ:T(1, 0), T(2, 0), T(3, 0), T(4, 3))\nFLAG:1 = ORD\nORD = 0\nFLAG:2 = SUMARRAY(ZZ:T(1, 0), T(2, 0), T(3, 3))\nFLAG:3 = ORD\nQUIT\n@T(N, V)\n#FUNCTION\nORD = ORD * 10 + N\nRETURNF V\n",
        "#DIM ZZ, 3\n#DIM ORD\n",
        true,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 4), [3, 3412, 0, 231]);
}

#[test]
fn setcolor_masks_packed_values_and_checks_components_like_csharp() {
    // C# ScriptProc SETCOLOR/SETBGCOLOR (Survey SETCOLOR_SETBGCOLOR_COMPONENT_AND_PACKED_BOUNDARIES_20261115).
    let (_root, _saves, mut process) = fixture(
        "\n@SYSTEM_TITLE\nSETCOLOR -1\nGETCOLOR\nFLAG:0 = RESULT\nSETBGCOLOR 16777216\nGETBGCOLOR\nFLAG:1 = RESULT\nQUIT\n",
        "",
        true,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 2), [0xFF_FFFF, 0]);
    for (body, message) in [
        ("SETCOLOR 256, 0, 0", "SETCOLORの引数に255を超える値が指定されました"),
        ("SETBGCOLOR 0, -1, 0", "SETCOLORの引数に0未満の値が指定されました"),
        ("SETCOLORBYNAME Transparent", "無色透明(Transparent)は色として指定できません"),
    ] {
        let (_root, _saves, mut process) = fixture(&format!("\n@SYSTEM_TITLE\n{body}\nQUIT\n"), "", true);
        let err = process.run(1_000_000).unwrap_err();
        assert!(err.to_string().contains(message), "{body}: {err}");
    }
}

#[test]
fn runtime_error_wording_follows_csharp_messages() {
    // C# ScriptProc / Creator.Method error texts (Survey round 5 message pairs).
    for (body, message) in [
        ("POWER FLAG:0, 10, 30", "累乗結果(1E+30)が64ビット符号付き整数の範囲外です"),
        ("FORCEKANA 4", "命令FORCEKANAの引数が指定可能な範囲(0～3)を超えています"),
        ("PRINTS \"A\" * -1", "文字列に負の値(-1)を乗算しようとしました"),
        ("PRINTS \"A\" * 10000", "文字列に10000以上の値(10000)を乗算しようとしました"),
        ("PRINTS TOSTR(1, \"Z\")", "TOSTR関数の書式指定が間違っています"),
        ("PRINTS STRJOIN(LOCALS, \",\", 0, -1)", "STRJOINの第4引数(-1)が負の値になっています"),
        ("BAR 1, 0, 10", "BARの最大値が正の値ではありません"),
        ("FLAG:0 = FINDCHARA(NO, 0, 5)", "関数の第3引数(5)はキャラクタ位置の範囲外です"),
    ] {
        let (_root, _saves, mut process) = fixture(&format!("\n@SYSTEM_TITLE\n{body}\nQUIT\n"), "", true);
        let err = process.run(1_000_000).expect_err(body);
        assert!(err.to_string().contains(message), "{body}: {err}");
    }
}

#[test]
fn graphics_methods_check_the_image_before_reading_later_arguments_like_csharp() {
    // C# ReadGraphics + IsCreated early returns (Survey GRAPHICS232/233/234/235, GQUERY230):
    // a refused call never evaluates its later arguments, and ID/color errors name the method.
    let (_root, _saves, mut process) = fixture(
        "\n@SYSTEM_TITLE\nFLAG:1 = GSETFONT(MK(1, 9), \"Arial\", MK(2, 12))\nFLAG:2 = GGETCOLOR(MK(3, 9), MK(4, 0), MK(5, 0))\nFLAG:3 = SPRITEANIMECREATE(\"\", MK(6, 4), MK(7, 4))\nFLAG:4 = GLOAD(MK(8, 9), MK(9, 0))\nQUIT\n@MK(ARG, ARG:1)\n#FUNCTION\nFLAG:0 = FLAG:0 * 10 + ARG\nRETURNF ARG:1\n",
        "",
        true,
    );
    quit(&mut process);
    assert_eq!(flags(&process, 5), [1389, 0, -1, 0, 0]);
    for (body, message) in [
        ("FLAG:0 = GLOAD(-1, 0)", "GLOAD関数:GraphicsIDに負の値(-1)が指定されました"),
        ("FLAG:0 = GCLEAR(9, 0x100000000)", "GCLEAR関数:ColorARGB引数に不適切な値(0x100000000)が指定されました"),
    ] {
        let (_root, _saves, mut process) = fixture(&format!("\n@SYSTEM_TITLE\n{body}\nQUIT\n"), "", true);
        let err = process.run(1_000_000).expect_err(body);
        assert!(err.to_string().contains(message), "{body}: {err}");
    }
}

#[test]
fn strform_and_shape_errors_follow_csharp_wording() {
    // C# StrFormMethod wraps expansion errors; toUInt32inArg checks PRINT_RECT/PRINT_SPACE
    // arguments one at a time (Survey STRFORM_INTERP_20261116, SHAPEIMG229).
    for (body, message) in [
        ("PRINTS STRFORM(\"L{1+}R\")", "STRFORM関数:文字列\"L{1+}R\"の展開エラー:式が異常です"),
        ("PRINT_RECT -1, 1 / (A - A)", "PRINT_RECTの第1引数に負の値(-1)が指定されました"),
        ("PRINT_SPACE 2147483648", "PRINT_SPACEの第1引数の値(2147483648)が大きすぎます"),
    ] {
        let (_root, _saves, mut process) = fixture(&format!("\n@SYSTEM_TITLE\n{body}\nQUIT\n"), "", true);
        let err = process.run(1_000_000).expect_err(body);
        assert!(err.to_string().contains(message), "{body}: {err}");
    }
}

fn printed_lines(process: &Process) -> Vec<String> {
    (0..process.console().line_count())
        .map(|i| {
            let html = process.console().html_get_printed_str(i).unwrap();
            html.trim_start_matches("<p align='left'><nobr>").trim_end_matches("</nobr></p>").to_string()
        })
        .rev()
        .collect()
}

#[test]
fn operators_evaluate_in_csharp_order() {
    // C# OperatorMethod / SETBIT_Instruction / CompoundAssignment ordering
    // (Survey OPCONT262, OPCONT268, COMPOUND248, BITINDEXEFFECT185).
    let script = "\n@SYSTEM_TITLE\n\
A = 0\nB:(GETIDX()) ++\nPRINTFORML {A} {B:1}\n\
A = 0\nB:1 = 0\nB:(GETIDX()) += 5\nPRINTFORML {A} {B:1}\n\
PRINTFORML S{\"a\" <= \"b\"}{\"a\" >= \"b\"}{\"a\" >= \"a\"}\n\
C = -9223372036854775807 - 1\nD = -C\nPRINTFORML {D}\n\
QUIT\n\
@GETIDX\n#FUNCTION\nA += 1\nRETURNF 1\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let _ = process.run(1_000_000);
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("1 1\n1 5"), "{lines}");
    // C# compares strings with `< 0` for both <= and >=.
    assert!(lines.contains("S110"), "{lines}");
    assert!(lines.contains("整数型最小値(-9223372036854775808)は-を取っても値は変化しません"), "{lines}");
    assert!(lines.contains("-9223372036854775808"), "{lines}");

    for (body, message) in [
        // Div/Mod check the right operand before reading the left.
        ("A = F2() / 0", "0による除算が行なわれました"),
        ("SETBIT A, 64", "第2引数がビットのレンジ(0から63)を超えています"),
    ] {
        let (_root, _saves, mut process) =
            fixture(&format!("\n@SYSTEM_TITLE\n{body}\nQUIT\n@F2\n#FUNCTION\nPRINTL LEFT\nRETURNF 1\n"), "", true);
        let err = process.run(1_000_000).expect_err(body);
        assert!(err.to_string().contains(message), "{body}: {err}");
        assert!(!printed_lines(&process).iter().any(|l| l.contains("LEFT")), "{body}");
    }
}

#[test]
fn sortchara_sorts_the_list_directly_with_stable_ties_and_pinned_master() {
    // C# VariableEvaluator.SortChara sorts in place (ties by current order) and keeps MASTER
    // at its index; it does not reuse PICKUPCHARA's swap algorithm (Survey SORTCHARA195).
    let script = "\n@SYSTEM_TITLE\n\
ADDVOIDCHARA\nADDVOIDCHARA\nADDVOIDCHARA\nADDVOIDCHARA\nADDVOIDCHARA\n\
NO:0 = 30\nNO:1 = 10\nNO:2 = 20\nNO:3 = 0\nNO:4 = 40\n\
CFLAG:0:1 = 2\nCFLAG:1:1 = -1\nCFLAG:2:1 = 2\nCFLAG:3:1 = 0\nCFLAG:4:1 = 1\n\
MASTER = -1\nTARGET = 0\nASSI = 2\n\
SORTCHARA CFLAG:0:1\nPRINTFORML A {NO:0} {NO:1} {NO:2} {NO:3} {NO:4} T{TARGET} S{ASSI}\n\
SORTCHARA CFLAG:0:1, BACK\nPRINTFORML B {NO:0} {NO:1} {NO:2} {NO:3} {NO:4}\n\
MASTER = 1\nSORTCHARA NO\nPRINTFORML C {NO:0} {NO:1} {NO:2} {NO:3} {NO:4} M{MASTER}\n\
QUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("A 10 0 40 30 20 T3 S4"), "{lines}");
    assert!(lines.contains("B 30 20 40 0 10"), "{lines}");
    assert!(lines.contains("C 0 20 10 30 40 M1"), "{lines}");
}

#[test]
fn nosames_evaluates_every_argument_before_comparing() {
    // C# NosamesMethod collects all values first (Survey VARIADIC261).
    let script = "\n@SYSTEM_TITLE\nA = NOSAMES(1, 1, 1 / (A - A))\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("NOSAMES must evaluate the third argument");
    assert!(err.to_string().contains("0による除算が行なわれました"), "{err}");
}

#[test]
fn getbit_negative_literal_is_checked_after_the_first_argument() {
    // C# GetbitMethod.CheckArgumentType only sees unreduced SingleTerms, so `-1` is checked at
    // run time after argument 0 is evaluated (Survey MATHSTATIC257).
    let script = "\n@SYSTEM_TITLE\nGETBIT 1 / (A - A), -1\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("GETBIT");
    assert!(err.to_string().contains("0による除算が行なわれました"), "{err}");
    let (_root, _saves, mut process) = fixture("\n@SYSTEM_TITLE\nA = GETBIT(1, -1)\nQUIT\n", "", true);
    let err = process.run(1_000_000).expect_err("GETBIT -1");
    assert!(err.to_string().contains("GETBIT関数の第２引数(-1)が範囲(０～６３)を超えています"), "{err}");
}

#[test]
fn savetext_and_loadtext_read_the_file_index_before_flags() {
    // C# SAVETEXT/LOADTEXT evaluate the index first and return before reading the flags when it
    // is out of range (Survey TEXTFILEINVOKE).
    let script = "\n@SYSTEM_TITLE\n\
A = 0\nB = SAVETEXT(\"x\", -1, 1 / A)\nPRINTFORML S{B}\n\
RESULTS '= LOADTEXT(-1, 1 / A)\nPRINTFORML L[%RESULTS%]\n\
QUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("S0") && lines.contains("L[]"), "{lines}");
}

#[test]
fn strfind_start_at_the_end_returns_minus_one_even_for_an_empty_word() {
    // C# StrfindMethod returns -1 when `UFTstart >= target.Length` (Survey STRINGINVOKE, SEARCH02).
    let script = "\n@SYSTEM_TITLE\n\
PRINTFORML F{STRFIND(\"abc\", \"\", 3)} {STRFINDU(\"abc\", \"\", 3)} {STRFIND(\"abc\", \"\", 2)} {STRFIND(\"\", \"\")}\n\
QUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("F-1 -1 2 -1"), "{lines}");
}

#[test]
fn strfind_negative_start_searches_from_the_beginning_and_strcount_reads_the_pattern_first() {
    // C# StrfindMethod maps a negative start through GetUFTIndex (-> 0); STRFINDU keeps -1.
    // C# StrCountMethod builds the Regex from argument 1 before reading argument 0
    // (Survey SEARCH02, STRING_METHOD_NEXT STRCOUNT).
    let script = "\n@SYSTEM_TITLE\n\
PRINTFORML F{STRFIND(\"AxA\", \"A\", -1)} {STRFINDU(\"AxA\", \"A\", -1)}\n\
B = 0\nA = STRCOUNT(S(1), S(2))\nPRINTFORML C{A} {B}\n\
QUIT\n@S(X)\n#FUNCTIONS\nB = B * 10 + X\nRETURNF X == 1 ? \"aaaa\" # \"\"\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("F0 -1"), "{lines}");
    assert!(lines.contains("C5 21"), "{lines}");
}

#[test]
fn varset_and_cvarset_evaluate_arguments_in_csharp_order() {
    // C# VARSET: end, start, value; CVARSET: index, start, end, value (Survey VARCVARSET192).
    let script = "\n@SYSTEM_TITLE\nADDVOIDCHARA\n\
B = 0\nVARSET LOCAL:0, MARK(2), MARK(3), MARK(4)\nPRINTFORML V{B}\n\
B = 0\nCVARSET CFLAG, MARK(1), MARK(5), MARK(0), MARK(1)\nPRINTFORML C{B}\n\
QUIT\n@MARK(X)\n#FUNCTION\nB = B * 10 + X\nRETURNF X\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("V432"), "{lines}");
    assert!(lines.contains("C1015"), "{lines}");
}

#[test]
fn getchara_ignores_the_second_argument_without_compati_sp_chara() {
    // C# GetcharaMethod skips argument 1 entirely unless CompatiSPChara is on (Survey SPCHARAINVOKE).
    let script = "\n@SYSTEM_TITLE\nADDVOIDCHARA\nNO:0 = 7\nPRINTFORML G{GETCHARA(7, 1 / (A - A))}\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("G0"), "{lines}");
}

#[test]
fn string_case_to_skips_the_upper_bound_when_the_lower_fails() {
    // C# CaseExpression.GetBool(string) short-circuits with `&&` (Survey SELECT277).
    let script = "\n@SYSTEM_TITLE\nSELECTCASE \"b\"\nCASE \"c\" TO HI()\nPRINTL BODY\nENDSELECT\nPRINTFORML H{A}\nQUIT\n\
@HI\n#FUNCTIONS\nA = 1\nRETURNF \"z\"\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("H0") && !lines.contains("BODY"), "{lines}");
}

#[test]
fn strlens_counts_a_non_bmp_character_as_two_replacement_bytes() {
    // .NET Shift-JIS GetByteCount emits one '?' per UTF-16 unit (Survey FUNCTION276).
    let script = "\n@SYSTEM_TITLE\nPRINTFORML L{STRLENS(\"😀\")} {STRLENS(\"あ\")}\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("L2 2"), "{lines}");
}

#[test]
fn strlen_instruction_measures_the_raw_argument_text() {
    // C# STRLEN/STRLENU use STR_NULLABLE, so quotes are part of the text (Survey ARGBOUND246).
    let script = "\n@SYSTEM_TITLE\nSTRLEN \"abc\"\nPRINTFORML L{RESULT}\nSTRLENU abc\nPRINTFORML U{RESULT}\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("L5") && lines.contains("U3"), "{lines}");
}

#[test]
fn html_tagsplit_writes_the_count_first_and_fills_the_array_from_zero() {
    // C# HTML_TAGSPLIT sets the count and then copies into `Var.GetArray()`, ignoring the
    // destination subscript (Survey HTMLTEXT201).
    let script = "\n@SYSTEM_TITLE\n\
HTML_TAGSPLIT \"a<b>c\", LOCALS:MARK(2), LOCAL:MARK(1)\n\
PRINTFORML T{B} {LOCAL:1} [%LOCALS:0%][%LOCALS:1%][%LOCALS:2%]\nQUIT\n\
@MARK(X)\n#FUNCTION\nB = B * 10 + X\nRETURNF X\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("T1 3 [a][&lt;b&gt;][c]"), "{lines}");
}

#[test]
fn spritemove_returns_zero_for_a_missing_sprite_before_reading_the_point() {
    // C# SpriteSetPosMethod checks the sprite before ReadPoint (Survey SPRITEPOS221).
    let script = "\n@SYSTEM_TITLE\nB = SPRITEMOVE(\"NOSPRITE\", 1 / (A - A), 0)\nC = SPRITESETPOS(\"NOSPRITE\", 0, 1 / (A - A))\nPRINTFORML M{B}{C}\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("M00"), "{lines}");
}

#[test]
fn getexplv_follows_csharp_loop_bounds() {
    // C# getExpLv returns a negative max unchanged and overruns the table past its end
    // (Survey LEVEL_BOUNDARY).
    let script = "\n@SYSTEM_TITLE\nPRINTFORML L{GETEXPLV(5, -1)} {GETPALAMLV(0, 1001)}\nA = GETEXPLV(9223372036854775807, VARSIZE(\"EXPLV\"))\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("GETEXPLV past the table end");
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("L-1 0"), "{lines}");
    assert!(err.to_string().contains("インデックスが配列の境界外です"), "{err}");
}

#[test]
fn convert_checks_the_radix_before_reading_the_value() {
    // C# ConvertMethod evaluates and validates the radix first (Survey COVCONVERT, CONVERT_FINAL).
    let script = "\n@SYSTEM_TITLE\nPRINTS CONVERT(1 / (A - A), 3)\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("CONVERT radix 3");
    assert!(err.to_string().contains("CONVERT関数の第２引数は2, 8, 10, 16のいずれかでなければなりません"), "{err}");
}

#[test]
fn encodetouni_follows_csharp_checks() {
    // C# EncodeToUniMethod: "" returns -1 without reading the position, bad positions throw with
    // its "ENCOIDETOUNI" wording, and a surrogate pair yields the code point (Survey ENCODETOUNI*).
    let script = "\n@SYSTEM_TITLE\nPRINTFORML E{ENCODETOUNI(\"\", 1 / (A - A))} {ENCODETOUNI(\"😀\", 0)}\nB = ENCODETOUNI(\"A\", 1)\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("ENCODETOUNI out of range");
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("E-1 128512"), "{lines}");
    assert!(err.to_string().contains("ENCOIDETOUNI関数の第２引数(1)が第１引数の文字列(A)の文字数を超えています"), "{err}");
}

#[test]
fn getnumb_rejects_an_unknown_variable_before_reading_the_key() {
    // C# GetnumBMethod resolves the name first (Survey GETNUMBORDER01, GETNUM222).
    let script = "\n@SYSTEM_TITLE\nLOCALS '= \"NO_SUCH_VAR\"\nA = GETNUMB(LOCALS, KEYFN())\nQUIT\n@KEYFN\n#FUNCTIONS\nPRINTL KEY_EVAL\nRETURNF \"X\"\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("GETNUMB unknown variable");
    assert!(err.to_string().contains("GETNUMBの1番目の引数(\"NO_SUCH_VAR\")が変数名ではありません"), "{err}");
    assert!(!printed_lines(&process).iter().any(|l| l.contains("KEY_EVAL")));
}

#[test]
fn arraymsort_rejects_any_empty_string_key_and_applies_arrays_in_turn() {
    // C# ArrayMultiSortMethod returns 0 on an empty string key anywhere in the array, and
    // permutes arrays one at a time (Survey ARRAYMSORTINVOKE176, ARRAYMSORTPARTIAL177).
    let script = "\n@SYSTEM_TITLE\n\
LOCALS:0 '= \"c\"\nLOCALS:2 '= \"b\"\nLOCAL:0 = 30\nLOCAL:2 = 20\n\
PRINTFORML E{ARRAYMSORT(LOCALS, LOCAL)} {LOCAL:0}\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("E0 30"), "{lines}");
}

#[test]
fn empty_input_takes_the_default_value_like_csharp() {
    // C# EmueraConsole.doInputToEmueraProgram substitutes the default for an empty line, and an
    // empty string echo adds no line (Survey ONEINPUTS_DEFAULT_EMPTY01, ONEINPUTS_DYNAMIC_DEFAULT01).
    let script = "\n@SYSTEM_TITLE\nINPUTS XY\nPRINTFORML A=[%RESULTS%]\nINPUT 7\nPRINTFORML B=[{RESULT}]\nINPUTS\nPRINTFORML C=[%RESULTS%]\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    for _ in 0..3 {
        let RunOutcome::WaitInput(_) = process.run(1_000_000).unwrap() else { panic!("expected input") };
        process.submit_input(InputResponse::Str(String::new())).unwrap();
    }
    assert_eq!(process.run(1_000_000).unwrap(), RunOutcome::Quit);
    let lines = printed_lines(&process);
    let joined = lines.join("\n");
    assert!(joined.contains("A=[XY]") && joined.contains("B=[7]"), "{joined}");
    let c = lines.iter().position(|l| l == "C=[]").unwrap();
    assert!(lines[c - 1].contains("B=[7]"), "{joined}");
}

#[test]
fn color_fromrgb_checks_each_component_as_it_is_read() {
    // C# ColorFromRGBMethod (Survey COLORORDER01, COLORNEGFAULT01).
    let script = "\n@SYSTEM_TITLE\nA = COLOR_FROMRGB(256, 1 / (B - B), 0)\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("COLOR_FROMRGB");
    assert!(err.to_string().contains("第１引数が0から255の範囲外です"), "{err}");
}

#[test]
fn goto_to_a_missing_label_uses_the_csharp_wording() {
    // C# GOTO_Instruction warns "指定されたラベル名…は現在の関数内に存在しません" (Survey GOTO_MISSING_LOCAL_LABEL).
    let script = "\n@SYSTEM_TITLE\nGOTO NOWHERE\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).expect_err("GOTO missing label");
    let all = format!("{err}\n{}", printed_lines(&process).join("\n"));
    assert!(all.contains("指定されたラベル名\"$NOWHERE\"は現在の関数内に存在しません"), "{all}");
}

#[test]
fn erb_load_errors_stop_before_title_unless_compati_error_line() {
    // C# ErbLoader sets noError = false for a failed `#` line, and Process.BeginTitle then
    // refuses to start unless CompatiErrorLine is on (Survey SG_STATIC_DUPLICATE, PERSIST_LOCAL).
    let script = "@SYSTEM_TITLE\nCALL PROBE\nPRINTL AFTER\nQUIT\n@PROBE\n#DIM STATIC STATIC BAD\nRETURN\n";
    let (_root, game) = parity_game("", &[("erb/test.erb", script)]);
    let load_error = game.program.load_error.clone().expect("load error recorded");
    assert_eq!((load_error.line_no, load_error.message.as_str()), (6, "STATICキーワードが二重に指定されています"));
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    let error = process.begin_title().unwrap_err();
    assert_eq!(error.to_string(), "ERBコードに解釈不可能な行があるためEmueraを終了します");
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("※互換性オプション「解釈不可能な行があっても実行する」により強制的に動作させることができます"), "{lines}");

    let (_root, game) = parity_game("解釈不可能な行があっても実行する:YES\n", &[("erb/test.erb", script)]);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
}

#[test]
fn split_never_evaluates_the_destination_subscript() {
    // C# SPLIT writes the bare destination array from index 0 (Survey SPLITCOMMAND191).
    let script = "\n@SYSTEM_TITLE\nB = 0\nSPLIT \"x,y\", \",\", LOCALS:MARK(3), LOCAL:MARK(4)\nPRINTFORML S%LOCALS:0%%LOCALS:1% {LOCAL:1} {B}\nQUIT\n@MARK(X)\n#FUNCTION\nB = B * 10 + X\nRETURNF 1\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("Sxy 2 4"), "{lines}");
}

#[test]
fn times_evaluates_the_destination_subscript_for_the_read_and_the_write() {
    // C# TIMES_Instruction: GetIntValue then SetValue (Survey TIMES_DESTINATION_SIDE_EFFECT).
    let script = "\n@SYSTEM_TITLE\nB = 0\nLOCAL:0 = 10\nLOCAL:1 = 7\nTIMES LOCAL:MARK(), 2\nPRINTFORML T{B} {LOCAL:0} {LOCAL:1}\nQUIT\n@MARK\n#FUNCTION\nB += 1\nRETURNF B - 1\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("T2 10 20"), "{lines}");
}

#[test]
fn getlinestr_empty_and_unknown_color_names_are_errors() {
    // C# GetLineStrMethod and the SETCOLORBYNAME argument builder (Survey HTMLBUFFER219,
    // SETCOLORBYNAME_UNKNOWN).
    for (script, message) in [
        ("\n@SYSTEM_TITLE\nPRINTS GETLINESTR(\"\")\nQUIT\n", "GETLINESTR関数の引数が空文字列です"),
        ("\n@SYSTEM_TITLE\nSETCOLORBYNAME nosuchcolor\nQUIT\n", "指定された色名\"nosuchcolor\"は無効な色名です"),
        ("\n@SYSTEM_TITLE\nSETBGCOLORBYNAME nosuchcolor\nQUIT\n", "指定された色名\"nosuchcolor\"は無効な色名です"),
    ] {
        let (_root, _saves, mut process) = fixture(script, "", true);
        let error = process.run(1_000_000).unwrap_err();
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn pickupchara_matches_assi_against_the_rewritten_pick_list_like_csharp() {
    // C# PickUpChara rewrites pickList while swapping, so ASSI (character 0) is lost when the
    // list is 2, 0 (Survey PICKUPCHARA_NEGATIVE_SPECIAL_TARGET_CHARANUM).
    let script = "\n@SYSTEM_TITLE\nADDVOIDCHARA\nADDVOIDCHARA\nADDVOIDCHARA\nTARGET = 2\nMASTER = 1\nASSI = 0\nPICKUPCHARA 2, 0\nPRINTFORML P{CHARANUM}|{TARGET}|{MASTER}|{ASSI}\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("P2|0|-1|-1"), "{lines}");
}

#[test]
fn continue_reports_a_failing_loop_condition_at_the_loop_line() {
    // C# CONTINUE_Instruction throws CodeEE(tFunc.ErrMes, tFunc.Position) for the LOOP line
    // (Survey CONTINUE_CONDITION_ERROR).
    let script = "\n@SYSTEM_TITLE\nDO\nCONTINUE\nLOOP 1 / 0\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let error = process.run(1_000_000).unwrap_err();
    assert_eq!(error.position().map(|p| p.line_no), Some(5), "{error:?}");
}

#[test]
fn skipdisp_skips_print_family_lines_without_evaluating_arguments() {
    // C# Process skips IS_PRINT lines outright while skipPrint is on (Survey DISPLAYLINES202).
    let script = "\n@SYSTEM_TITLE\nB = 0\nSKIPDISP 1\nPRINTFORML {MARK(1)}\nCLEARLINE MARK(2)\nBAR MARK(3), 10, 10\nSKIPDISP 0\nPRINTFORML K{B}\nQUIT\n@MARK(X)\n#FUNCTION\nB = B * 10 + X\nRETURNF X\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("K0"), "{lines}");
}

#[test]
fn addchara_adds_each_character_before_reading_the_next_argument_and_power_writes_last() {
    // C# ADDCHARA_Instruction (Survey ADDSPCHARA215) and ScriptProc POWER (Survey BITPOWERSWAP184).
    let script = "\n@SYSTEM_TITLE\nC = 0\nADDCHARA PRE(1), PRE(1)\nPRINTFORML A{C}\nB = 0\nPOWER LOCAL:MARK(1), MARK(2), MARK(3)\nPRINTFORML P{B} {LOCAL:1}\nQUIT\n@PRE(X)\n#FUNCTION\nC = C * 10 + CHARANUM\nRETURNF X\n@MARK(X)\n#FUNCTION\nB = B * 10 + X\nRETURNF X\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("A1"), "{lines}");
    assert!(lines.contains("P231 8"), "{lines}");
}

#[test]
fn addcopychara_copies_each_character_before_reading_the_next_argument() {
    // C# ADDCOPYCHARA_Instruction (Survey BOUNDARY241).
    let script = "\n@SYSTEM_TITLE\nADDVOIDCHARA\nC = 0\nADDCOPYCHARA PRE(0), PRE(0)\nPRINTFORML A{C} {CHARANUM}\nQUIT\n@PRE(X)\n#FUNCTION\nC = C * 10 + CHARANUM\nRETURNF X\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("A12 3"), "{lines}");
}

#[test]
fn bar_count_wraps_like_the_unchecked_csharp_product() {
    // C# CreateBar computes (int)(var * length / max) unchecked (Survey BARCONFIG194).
    let script = "\n@SYSTEM_TITLE\nBAR 9223372036854775807, 9223372036854775807, 3\nPRINTL |\nPRINTS BARSTR(9223372036854775807, 9223372036854775807, 3)\nPRINTL |\nBAR 5, 10, 4\nPRINTL |\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("[...]|"), "{lines}");
    assert!(lines.contains("[**..]|"), "{lines}");
    assert!(!lines.contains("[***]"), "{lines}");
}

#[test]
fn trycgoto_to_a_missing_constant_label_runs_the_next_line() {
    // C# GOTO_Instruction returns when a constant label was not found at load, and only a
    // computed label jumps to CATCH (Survey TRYCGOTOFORM01/02).
    let script = "\n@SYSTEM_TITLE\nLOCALS = MISS\nTRYCGOTOFORM MISSING{1}\nPRINTL NEXT1\nCATCH\nPRINTL CATCH1\nENDCATCH\nTRYCGOTOFORM %LOCALS%\nPRINTL NEXT2\nCATCH\nPRINTL CATCH2\nENDCATCH\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("NEXT1") && !lines.contains("CATCH1"), "{lines}");
    assert!(lines.contains("CATCH2") && !lines.contains("NEXT2"), "{lines}");
}

#[test]
fn forcekana_hiragana_keeps_vu_as_katakana() {
    // VB StrConv(Hiragana | Wide) turns ｳﾞ into ヴ, not ゔ (Survey KANALITERAL213).
    let script = "\n@SYSTEM_TITLE\nFORCEKANA 3\nPRINTK ｳﾞｱ\nPRINTL |\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("ヴあ|"), "{lines}");
}

#[test]
fn html_toplaintext_strips_tags_without_newlines_and_rejects_bad_entities() {
    // C# Html2PlainText: Regex.Replace(str, "\<[^<]*\>", "") then Unescape (Survey BARHTML_GUARDS).
    let script = "\n@SYSTEM_TITLE\nPRINTFORML [%HTML_TOPLAINTEXT(\"a<br>b&amp;c\")%]\nPRINTFORML [%HTML_TOPLAINTEXT(\"x&y\")%]\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).unwrap_err();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("[ab&amp;c]"), "{lines}");
    assert!(err.to_string().contains("'&'に対応する';'がみつかりません"), "{err}");
}

#[test]
fn erh_load_errors_stop_at_title_and_global_ref_conflicts_are_checked_first() {
    // C# Process.Initialize stops after a failed ERH load, and UserDefinedVariableData.Create
    // checks keyword conflicts before rejecting a global REF (Survey MODIFIER_CONST_REF, DEFINE_*).
    for (erh, message) in [
        ("#DIM REF CONST AUD = 7\n", "CONSTとREFキーワードは同時に指定できません"),
        ("#DIM GLOBAL REF AUD\n", "REFとGLOBALキーワードは同時に指定できません"),
        ("#DIM REF AUD\n", "この機能は現バージョンでは使えません"),
    ] {
        let script = "@SYSTEM_TITLE\nPRINTL AFTER\nQUIT\n";
        let (_root, game) = parity_game("", &[("erb/test.erb", script), ("erb/probe.erh", erh)]);
        let header_error = game.program.header_load_error.clone().expect("header load error recorded");
        assert_eq!((header_error.line_no, header_error.message.as_str()), (1, message), "{erh}");
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        let error = process.begin_title().unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        let lines = printed_lines(&process).join("\n");
        assert!(lines.contains("ERHの読み込み中にエラーが発生したため処理を終了しました"), "{lines}");
        assert!(!lines.contains("AFTER"), "{lines}");
    }
}

#[test]
fn nested_noskip_overwrites_the_single_saved_skip_flag_like_csharp() {
    // C# NOSKIP saves skipPrint into one `saveSkip` field, so an inner NOSKIP (seeing false)
    // makes the outer ENDNOSKIP leave skipping off (Survey SKIPDISP_COMMAND_NESTING_NORMAL_NESTED).
    let script = "\n@SYSTEM_TITLE\nSKIPDISP 1\nNOSKIP\nCALL INNER\nENDNOSKIP\nPRINTFORML AFTER={ISSKIP()}\nSKIPDISP 0\nQUIT\n@INNER\nNOSKIP\nENDNOSKIP\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("AFTER=0"), "{lines}");
}

#[test]
fn tryc_pairs_with_catch_and_an_unclosed_catch_is_reported_at_the_catch() {
    // C# ErbLoader pops the TRYC at CATCH and pushes the CATCH, so a missing ENDCATCH is
    // reported on the CATCH line and the TRYC still finds it (Survey CATCH_REQUIRED_MISSING_ENDCATCH).
    let script = "\n@SYSTEM_TITLE\nPRINTL BEFORE\nTRYCCALL MISSING_INNER\nPRINTL AFTER_TRY\nCATCH\nPRINTL CATCH_BODY\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("警告Lv2:test.erb:6行目:CATCHに対応するENDCATCHが見つかりません"), "{lines}");
    assert!(lines.contains("BEFORE\nCATCH_BODY"), "{lines}");
}

#[test]
fn a_duplicate_define_name_stops_the_erh_load_only_at_the_next_header_line() {
    // C# analyzeSharpDefine sets the `noError` field, which loadHeaderFile checks only when it
    // reads the next line (Survey DEFINE_DUPLICATE_NAME).
    let script = "@SYSTEM_TITLE\nPRINTFORML V={DDUP}\nQUIT\n";
    let (_root, game) = parity_game("", &[("erb/test.erb", script), ("erb/a.erh", "#DEFINE DDUP 1\n#DEFINE DDUP 2\n")]);
    assert!(game.program.header_load_error.is_none());
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("マクロ名DDUPは既にマクロ名に使用されています"), "{lines}");
    assert!(lines.contains("V=1"), "{lines}");
    assert!(!lines.contains("#DEFINE DDUP 2"), "ERH warnings print no raw line: {lines}");

    let (_root, game) = parity_game("", &[
        ("erb/test.erb", script),
        ("erb/a.erh", "#DEFINE DDUP 1\n#DEFINE DDUP 2\n#DEFINE OTHER 3\n"),
    ]);
    assert!(game.program.header_load_error.is_some());
}

#[test]
fn returnf_of_the_other_type_reads_as_zero_or_empty_without_load_reduction() {
    // C# checks RETURNF's type only for arguments parsed at load; at run time the caller reads
    // SingleTerm.Int / .Str of the other type (Survey FUNCTION_OPPOSITE_RETURN_STRING).
    let script = "\n@SYSTEM_TITLE\nPRINTFORML I={FI()} S=[%FS()%]\nQUIT\n@FI\n#FUNCTION\nRETURNF \"wrong\"\n@FS\n#FUNCTIONS\nRETURNF 5\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("I=0 S=[]"), "{lines}");
    assert!(!lines.contains("警告"), "{lines}");
}

#[test]
fn a_bare_define_line_loads_without_a_warning() {
    // C# ReadSingleIdentifier returns "" rather than null (Survey DEFINE_MISSING_IDENTIFIER).
    let script = "@SYSTEM_TITLE\nPRINTL AFTER\nQUIT\n";
    let (_root, game) = parity_game("", &[("erb/test.erb", script), ("erb/a.erh", "#DEFINE\n")]);
    assert!(game.program.header_load_error.is_none(), "{:?}", game.diag.warnings());
}

#[test]
fn varsize_with_a_negative_dimension_throws_like_the_csharp_variable_classes() {
    // C# user-defined and character variables index `sizes[dimension]`, so -1 throws
    // IndexOutOfRangeException; built-in arrays report the CodeEE (Survey VARSIZE_EXPR_DIM_*_NEG).
    for (expr, expected) in [
        ("VARSIZE(\"ZZV2\", -1)", "System.IndexOutOfRangeException:インデックスが配列の境界外です。"),
        ("VARSIZE(\"CFLAG\", -1)", "System.IndexOutOfRangeException:インデックスが配列の境界外です。"),
        ("VARSIZE(\"FLAG\", -1)", "配列型変数FLAGの存在しない次元の長さを取得しようとしました"),
        ("VARSIZE(\"ZZV2\", 0x100000001)", "OK4"),
    ] {
        let script = format!("\n@SYSTEM_TITLE\nPRINTFORML OK{{{expr}}}\nQUIT\n");
        let (_root, _saves, mut process) = fixture(&script, "#DIM ZZV2,3,4\n", true);
        match process.run(1_000_000) {
            Err(err) => assert_eq!(err.to_string(), expected, "{expr}"),
            Ok(_) => assert!(printed_lines(&process).join("\n").contains(expected), "{expr}"),
        }
    }
}

#[test]
fn spriteanimeaddframe_on_a_missing_sprite_throws_a_null_reference() {
    // C# SpriteAnimeAddFrameMethod checks `img == null && !img.IsCreated` (Survey GRAPHICS234).
    let script = "\n@SYSTEM_TITLE\nB=SPRITEANIMEADDFRAME(\"MISS\",0,0,0,4,3,0,0,100)\nQUIT\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    let err = process.run(1_000_000).unwrap_err();
    assert!(err.to_string().starts_with("System.NullReferenceException:"), "{err}");
}

#[test]
fn adddefchara_also_adds_the_gamebase_default_character() {
    // C# ADDDEFCHARA adds CSV character 0, then GameBase's 最初からいるキャラ when > 0
    // (Survey ADDDEFCHARA_DEFAULTCHARACTER10).
    let script = "@SYSTEM_TITLE\nADDDEFCHARA\nPRINTFORML N={CHARANUM} A1={NO:1} [%NAME:1%]\nQUIT\n";
    let (_root, game) = parity_game("", &[
        ("erb/test.erb", script),
        ("csv/GameBase.csv", "コード,1\n最初からいるキャラ,10\n"),
        ("csv/Chara0.csv", "番号,0\n名前,N0\n"),
        ("csv/Chara10.csv", "番号,10\n名前,N10\n"),
    ]);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("N=2 A1=10 [N10]"), "{lines}");
}

#[test]
fn a_repeated_global_keyword_is_accepted_like_csharp() {
    // C# UserDefinedVariableData.Create has no duplicate check for GLOBAL (Survey SG_GLOBAL_DUPLICATE).
    let script = "@SYSTEM_TITLE\nQUIT\n";
    let (_root, game) = parity_game("", &[("erb/test.erb", script), ("erb/a.erh", "#DIM GLOBAL GLOBAL SG_NUM, 1\n")]);
    assert!(game.program.header_load_error.is_none(), "{:?}", game.diag.warnings());
}

#[test]
fn array_assignment_evaluates_every_value_before_the_destination_index() {
    // C# SET_Instruction builds the value array, then VariableDest.SetValue (Survey SETTRACE01).
    let script = "\n@SYSTEM_TITLE\nFLAG:0 = 0\nLOCAL:(IDX()) = V(2), V(6)\nPRINTFORML O={FLAG:0} {LOCAL:4} {LOCAL:5}\nQUIT\n@IDX\n#FUNCTION\nFLAG:0 = FLAG:0 * 10 + 5\nRETURNF 4\n@V(X)\n#FUNCTION\nFLAG:0 = FLAG:0 * 10 + X\nRETURNF X * 10\n";
    let (_root, _saves, mut process) = fixture(script, "", true);
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("O=265 20 60"), "{lines}");
}

#[test]
fn csvbase_accepts_indices_up_to_the_larger_of_base_and_maxbase() {
    // C# CharacterTemplate.ArrayLength(BASE) (Survey CSVBASE_ASYM_BASE_LT_MAXBASE).
    let script = "@SYSTEM_TITLE\nPRINTFORML V={CSVBASE(10, 100)}\nQUIT\n";
    let (_root, game) = parity_game("", &[
        ("erb/test.erb", script),
        ("csv/Chara10.csv", "番号,10\n名前,A\n基礎,100,1902\n"),
        ("csv/VariableSize.csv", "BASE,100\nMAXBASE,101\n"),
    ]);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(lines.contains("V=1902"), "{lines}");
}

#[test]
fn unicode_control_chars_emit_runtime_system_notice_and_load_warning() {
    // C# Creator.Method.cs:2492-2501 (Survey UNICODE_METHOD_CONTROL_0/9).
    let script = "\
@SYSTEM_TITLE
UNICODE ZZVAL(0)
UNICODE ZZVAL(9)
UNICODE ZZVAL(0x1F)
PRINTFORML CONST=[%UNICODE(1)%]
QUIT
@ZZVAL(V)
#FUNCTION
RETURNF V
";
    let (_root, game) = parity_game("", &[("erb/unicode_ctrl.erb", script)]);
    assert!(
        game.diag
            .warnings()
            .iter()
            .any(|w| w.message == "UNICODE関数に制御文字に対応する値(0x1)が渡されました"),
        "{:?}",
        game.diag.warnings()
    );
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    process.run(1_000_000).unwrap();
    let lines = printed_lines(&process).join("\n");
    assert!(
        lines.contains("注意:unicode_ctrl.erbの2行目でUNICODE関数に制御文字に対応する値(0x0)が渡されました"),
        "{lines}"
    );
    assert!(
        lines.contains("注意:unicode_ctrl.erbの3行目でUNICODE関数に制御文字に対応する値(0x9)が渡されました"),
        "{lines}"
    );
    assert!(
        !lines.contains("0x1F"),
        "0x1F is excluded by C# `< 0x001F` check: {lines}"
    );
    assert!(lines.contains("CONST=[]"), "{lines}");
}

#[test]
fn numeric_leading_function_and_ref_mismatch_print_csharp_warnings() {
    let script = "\
@SYSTEM_TITLE
#DIMS S_ARR, 2
CALL AUD_WORK, S_ARR
QUIT
@1BADFUNC()
#FUNCTION
RETURNF 1
@AUD_WORK(AUD_R)
#DIM REF AUD_R, 0
RETURN
";
    let (_root, game) = parity_game("解釈不可能な行があっても実行する:YES\r\n", &[("erb/check_diag.erb", script)]);
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    let err = process.run(1_000_000).unwrap_err().to_string();
    assert!(
        err.contains("\"@AUD_WORK\"の1番目の引数:型が異なる変数は参照できません"),
        "{err}"
    );
    let lines = process.console().plain_log_text();
    assert!(
        lines.contains("警告Lv2:check_diag.erb:5行目:関数名が不正であるか存在しません"),
        "{lines}"
    );
    assert!(
        lines.contains("警告Lv2:check_diag.erb:3行目:\"@AUD_WORK\"の1番目の引数:型が異なる変数は参照できません"),
        "{lines}"
    );
}
