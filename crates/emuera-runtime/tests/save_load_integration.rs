use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use emuera_core::{
    Config, DiagnosticSink, EmueraError, RenameMap, ReplaceConfig, Sfmt19937, WarningLevel,
};
use emuera_data::{ConstantData, GameBase, VariableCode, VariableData};
use emuera_runtime::{
    HeadlessConsole, InputResponse, InputType, Process, RunOutcome, RuntimeGame, SystemStateCode as State,
};
use emuera_script::{ErbLoadOptions, ErbLoader, HeaderFileLoader, IdentifierDictionary};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "emuera-save-integration-{}-{}",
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
    let csv = root.join("csv");
    let erb = root.join("erb");
    let mut diag = DiagnosticSink::new(1, false);
    let mut config = Config::load_from_dir(root, &csv, false, &mut diag).unwrap();
    if let Some(binary) = binary {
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
    assert!(!headers.had_error, "{:#?}", diag.warnings());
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
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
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
    let root = TempDir::new();
    let saves = TempDir::new();
    fs::create_dir(root.0.join("csv")).unwrap();
    fs::create_dir(root.0.join("erb")).unwrap();
    for (file, content) in [
        ("csv/GAMEBASE.CSV", "コード,12345\nバージョン,1000\n"),
        ("csv/TRAIN.CSV", "0,Train\n"),
        ("csv/STR.CSV", "0,default text\n"),
        ("csv/ITEM.CSV", "0,Test item,123\n"),
        ("csv/VariableSize.csv", "CDFLAG,2,2\n"),
        ("csv/CHARA0.CSV", "番号,0\n名前,Master\n"),
        ("csv/CHARA1.CSV", "番号,1\n名前,Guest\n"),
        ("erb/test.erh", header),
        ("erb/test.erb", script),
    ] {
        // A UTF-8 BOM makes the fixture independent of the machine's configured code page.
        fs::write(root.0.join(file), format!("\u{feff}{content}")).unwrap();
    }
    let process = boot(&root.0, &saves, Some(binary));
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





fn at(process: &mut Process, state: State) {
    assert!(matches!(run(process), RunOutcome::WaitInput(_)));
    assert_eq!(process.state().system_state(), state);
}

fn choose(process: &mut Process, value: i64) {
    process.submit_input(InputResponse::Int(value)).unwrap();
}

fn menu_text(process: &Process) -> String {
    (0..process.console().line_count().min(50))
        .filter_map(|line| process.console().html_get_printed_str(line).ok())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn interactive_save_and_load() {
    for binary in [false, true] {
        let (_root, saves, mut process) = fixture(r#"
@SYSTEM_TITLE
#DIM PRIVATEVALUE
LOCAL = 51
PRIVATEVALUE = 52
SAVEDATA 99, "autosave marker"
SAVEGAME
FLAG:0 = 1
SAVEGAME
FLAG:0 = 2
SAVEGAME
SIF LOCAL != 51 || PRIVATEVALUE != 52
    THROW caller state lost
LOADGAME
THROW load returned to caller
@SAVEINFO
PUTFORM manual marker {FLAG:0}
@SYSTEM_LOADEND
QUIT
"#, "", binary);
        process.game_mut().config.save_data_nos = 40;
        at(&mut process, State::SaveGameWaitInput);
        assert!(!menu_text(&process).contains("autosave marker"));
        choose(&mut process, 99);
        at(&mut process, State::SaveGameWaitInput);
        assert!(process.console().last_line_is_temporary());
        choose(&mut process, 20);
        at(&mut process, State::SaveGameWaitInput);
        assert!(menu_text(&process).contains("[39]"));
        choose(&mut process, 0);
        at(&mut process, State::SaveGameWaitInput);
        assert!(menu_text(&process).contains("[19]"));
        choose(&mut process, 0);
        at(&mut process, State::SaveGameWaitInput);
        let slot = saves.0.join("save00.sav");
        let original = fs::read(&slot).unwrap();
        let game = process.game();
        assert!(emuera_runtime::save_load::check_data(&saves.0, 0, &game.config, &game.var_data)
            .data_message.contains("manual marker 0"));
        choose(&mut process, 0);
        at(&mut process, State::SaveGameWaitInputOverwrite);
        let display = menu_text(&process);
        assert!(display.contains("上書きしますか？"));
        assert!(display.contains("[0] はい") && display.contains("[1] いいえ"), "{display}");
        choose(&mut process, 1);
        at(&mut process, State::SaveGameWaitInput);
        assert_eq!(fs::read(&slot).unwrap(), original);
        choose(&mut process, 0);
        at(&mut process, State::SaveGameWaitInputOverwrite);
        choose(&mut process, 0);
        at(&mut process, State::SaveGameWaitInput);
        assert_ne!(fs::read(&slot).unwrap(), original);
        choose(&mut process, 100);
        at(&mut process, State::LoadGameWaitInput);
        assert!(menu_text(&process).contains("autosave marker"));
        choose(&mut process, 3);
        at(&mut process, State::LoadGameWaitInput);
        assert!(menu_text(&process).contains("データがありません"));
        choose(&mut process, 99);
        quit(&mut process);
        assert_eq!(process.game().var_data.last_load_no, 99);
        paged_save_and_load(binary);
    }
}

#[test]
fn title_load_hooks() {
    for binary in [false, true] {
        for hook in ["", "@TITLE_LOADGAME\nRETURN\n", "@TITLE_LOADGAME\nLOADDATA 0\n"] {
            let (_root, saves, mut process) = fixture(&format!(r#"
@EVENTFIRST
FLAG:0 = 7
SAVEDATA 0, "title fixture"
BEGIN TITLE
{hook}
@SYSTEM_LOADEND
FLAG:1 = FLAG:0 + 1
@EVENTLOAD
FLAG:2 = FLAG:1 + 1
@SHOW_SHOP
FLAG:3 = FLAG:2 + 1
@USERSHOP
"#), "", binary);
            process.game_mut().config.auto_save = true;
            wait(&mut process, InputResponse::Int(0));
            wait(&mut process, InputResponse::Int(1));
            if hook == "@TITLE_LOADGAME\nRETURN\n" {
                let RunOutcome::WaitInput(_) = run(&mut process) else { panic!("custom hook did not return to title") };
                assert!(menu_text(&process).contains("[1]"));
                continue;
            }
            if hook.is_empty() {
                at(&mut process, State::LoadGameOpenningWaitInput);
                choose(&mut process, 100);
                wait(&mut process, InputResponse::Int(1));
                at(&mut process, State::LoadGameOpenningWaitInput);
                choose(&mut process, 0);
            }
            at(&mut process, State::ShopWaitInput);
            assert_eq!(flags(&process, 4), [7, 8, 9, 10]);
            assert!(!saves.0.join("save99.sav").exists());
        }
    }
}

#[test]
fn autosave_matrix() {
    for binary in [false, true] {
        for (enabled, override_hook, normal, expected) in [
            (true, false, true, 1),
            (false, false, true, 0),
            (true, true, true, 2),
            (true, false, false, 0),
        ] {
            let restart = if normal { "" } else { "@USERSHOP\nBEGIN SHOP\n" };
            let hook = if override_hook { "@SYSTEM_AUTOSAVE\nFLAG:0 = 2\n" } else { "" };
            let (_root, saves, mut process) = fixture(&format!(r#"
@SYSTEM_TITLE
BEGIN SHOP
@SAVEINFO
FLAG:0 = 1
PUTFORM auto marker
@SHOW_SHOP
{hook}
{restart}
"#), "", binary);
            process.game_mut().config.auto_save = enabled && normal;
            at(&mut process, State::ShopWaitInput);
            if !normal {
                process.game_mut().config.auto_save = enabled;
                choose(&mut process, 999);
                at(&mut process, State::ShopWaitInput);
            }
            assert_eq!(flags(&process, 1), [expected], "enabled={enabled}, override={override_hook}, normal={normal}");
            assert_eq!(saves.0.join("save99.sav").is_file(), expected == 1);
        }
    }
}

#[test]
fn savetext_paths_encodings_and_overwrite() {
    for folder in [false, true] {
        for utf8 in [false, true] {
            let (_root, saves, mut process) = fixture(r#"
@SYSTEM_TITLE
FLAG:0 = SAVETEXT("old", 2, 0, 0)
FLAG:1 = SAVETEXT("日本♥", 2, 0, 0)
FLAG:2 = SAVETEXT("日本♥", 3, 1, 1)
SIF STRFIND(LOADTEXT(2), "日本") != 0 || LOADTEXT(3, 1) != "日本♥" || LOADTEXT(5, 1) != "a" + UNICODE(10) + "b"
    THROW text decoding failed
SIF SAVETEXT("x", -1) || SAVETEXT("x", 2147483648)
    THROW invalid text slot accepted
SIF LOADTEXT(-1) != "" || LOADTEXT(2147483648) != "" || LOADTEXT(4) != ""
    THROW missing or invalid text slot yielded data
QUIT
"#, "", false);
            process.game_mut().config.use_save_folder = folder;
            process.game_mut().config.system_save_in_utf8 = utf8;
            fs::create_dir(saves.0.join("sav")).unwrap();
            fs::write(saves.0.join("sav/txt05.txt"), b"a\r\nb").unwrap();
            quit(&mut process);
            assert_eq!(flags(&process, 3), [1, 1, 1]);
            let base = if folder { saves.0.join("sav") } else { saves.0.clone() };
            let raw = fs::read(base.join("txt02.txt")).unwrap();
            assert_eq!(raw.starts_with(&[0xef, 0xbb, 0xbf]), utf8);
            assert_eq!(fs::read(saves.0.join("sav/txt03.txt")).unwrap(), "\u{feff}日本♥".as_bytes());
        }
    }
}

#[test]
fn save_configuration_commands_and_unavailable_variable_commands() {
    let (_root, _saves, mut process) = fixture(r#"
@SYSTEM_TITLE
SAVENOS
FLAG:0 = RESULT
RESULT = 91
SAVENOS FLAG:1
FLAG:2 = RESULT
FLAG:3 = SAVENOS()
PRINTCPERLINE
FLAG:4 = RESULT
RESULT = 92
PRINTCPERLINE FLAG:5
FLAG:6 = RESULT
QUIT
"#, "", false);
    process.game_mut().config.save_data_nos = 40;
    process.game_mut().config.print_c_per_line = 5;
    quit(&mut process);
    assert_eq!(flags(&process, 7), [40, 40, 91, 40, 5, 5, 92]);

    for command in ["SAVEVAR", "LOADVAR"] {
        let args = if command == "SAVEVAR" { r#""vars", "description", FLAG"# } else { r#""vars""# };
        let (_root, _saves, mut process) = fixture(
            &format!("@SYSTEM_TITLE\n{command} {args}\n"), "", false);
        assert_no_errors(&process);
        let outcome = process.run(1_000);
        assert!(matches!(&outcome, Err(EmueraError::NotImpl { message, .. }) if message.contains(command)), "{outcome:?}");
    }
}

fn reach_shop(process: &mut Process) {
    let mut choices = 0;
    for _ in 0..256 {
        match run(process) {
            RunOutcome::WaitInput(request) => {
                if process.state().system_state() == State::ShopWaitInput {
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


fn game_save_files(root: &Path) -> Vec<(PathBuf, std::time::SystemTime, u64)> {
    fn visit(dir: &Path, files: &mut Vec<(PathBuf, std::time::SystemTime, u64)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const REPARSE_POINT: u32 = 0x400;
                if entry.metadata().unwrap().file_attributes() & REPARSE_POINT != 0 {
                    continue;
                }
            }
            if kind.is_dir() {
                visit(&path, files);
            } else if kind.is_file() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".sav") || name.ends_with(".dat")
                    || (name.starts_with("txt") && name.ends_with(".txt"))
                {
                    let metadata = entry.metadata().unwrap();
                    files.push((path, metadata.modified().unwrap(), metadata.len()));
                }
            }
        }
    }
    let mut files = Vec::new();
    visit(root, &mut files);
    files.sort();
    files
}

#[test]
fn real_variant_save_load_roundtrip() {
    let root = Path::new(r"E:\AI_temp\Emuera1824+v24\era紅魔館protoNTR");
    if !root.try_exists().unwrap() {
        eprintln!("skipping real variant: {} is missing", root.display());
        return;
    }
    let before = game_save_files(root);
    let result = std::panic::catch_unwind(|| {
        for binary in [None, Some(true)] {
            let saves = TempDir::new();
            let mut process = boot(root, &saves, binary);
            assert!(!process.game().config.use_save_folder);
            assert_eq!(process.game().config.system_save_in_binary, binary.unwrap_or(false));
            reach_shop(&mut process);
            assert!(saves.0.join("save99.sav").is_file());
            choose(&mut process, 200);
            at(&mut process, State::SaveGameWaitInput);
            choose(&mut process, 0);
            reach_shop(&mut process);
            assert!(saves.0.join("save00.sav").is_file());
            let vars = &process.game().var_data;
            let day = vars.int_1d(VariableCode::DAY)[0];
            let money = vars.money();

            let mut reloaded = boot(root, &saves, binary);
            wait(&mut reloaded, InputResponse::Int(1));
            at(&mut reloaded, State::LoadGameOpenningWaitInput);
            choose(&mut reloaded, 0);
            reach_shop(&mut reloaded);
            let vars = &reloaded.game().var_data;
            assert!(!vars.characters.is_empty());
            assert_eq!(vars.int_1d(VariableCode::DAY)[0], day);
            assert_eq!(vars.money(), money);
            assert_eq!(vars.last_load_no, 0);
            assert!(vars.last_load_text.contains("日目"), "{}", vars.last_load_text);
        }
    });
    assert_eq!(game_save_files(root), before);
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

#[test]
fn resets_keep_the_other_storage_domain() {
    for binary in [false, true] {
        let (_root, _saves, mut process) = fixture(r#"
@SYSTEM_TITLE
#DIM PRIVATEVALUE
ADDCHARA 1
FLAG:0 = 41
GLOBAL:0 = 42
GLOBALS:0 = retained
SHAREDVALUE = 43
LOCAL = 44
PRIVATEVALUE = 45
STATICVALUE = 46
SETCOLOR 0x123456
STR:0 = changed

RESETDATA
SIF CHARANUM || FLAG:0 || LOCAL || PRIVATEVALUE || STATICVALUE
    THROW RESETDATA left non-global state
SIF GLOBAL:0 != 42 || GLOBALS:0 != "retained" || SHAREDVALUE != 43
    THROW RESETDATA erased global state
SIF LASTLOAD_NO != -1 || LASTLOAD_VERSION != -1 || LASTLOAD_TEXT != ""
    THROW RESETDATA left load metadata
SIF STR:0 != "default text" || ITEMPRICE:0 != 123
    THROW RESETDATA lost CSV defaults
ADDCHARA 1
FLAG:0 = 51
STATICVALUE = 52
RESETGLOBAL
SIF GLOBAL:0 || GLOBALS:0 != "" || SHAREDVALUE
    THROW RESETGLOBAL left global state
SIF CHARANUM != 1 || FLAG:0 != 51 || STATICVALUE != 52
    THROW RESETGLOBAL erased non-global state
QUIT
"#, "#DIM STATICVALUE\n#DIM GLOBAL SHAREDVALUE\n", binary);
        let vars = &mut process.game_mut().var_data;
        vars.last_load_no = 5;
        vars.last_load_version = 1000;
        vars.last_load_text = "prior".into();
        quit(&mut process);
        assert_eq!(process.console().style(), &Default::default());
    }
}

#[test]
fn full_load_restores_saved_data_and_resets_local_state() {
    for binary in [false, true] {
        let mut header = String::from(r#"
#DIM GLOBAL SHAREDVALUE
#DIM SAVEDATA KEEPONE, 2
#DIM SAVEDATA KEEPTWO, 2, 2
#DIM SAVEDATA KEEPTHREE, 2, 2, 2
#DIMS SAVEDATA KEEPTEXT, 2
"#);
        let mut writes = String::new();
        let mut checks = String::new();
        if binary {
            header.push_str("#DIM CHARADATA SAVEDATA KEEPCHAR, 2\n#DIM CHARADATA SAVEDATA KEEPCHARGRID, 2, 2\n#DIMS SAVEDATA KEEPTEXTGRID, 2, 2\n#DIMS SAVEDATA KEEPTEXTCUBE, 2, 2, 2\n#DIMS CHARADATA SAVEDATA KEEPCHARTEXT, 2\n#DIMS CHARADATA SAVEDATA KEEPCHARTEXTGRID, 2, 2\n");
            for name in ["KEEPTEXTGRID:1:1", "KEEPTEXTCUBE:1:1:1", "KEEPCHARTEXT:0:1", "KEEPCHARTEXTGRID:0:1:1"] {
                writes.push_str(&format!("{name} = binary\n"));
                checks.push_str(&format!("SIF {name} != \"binary\"\n    THROW {name} was lost\n"));
            }
        }
        let char_vars: &[_] = if binary { &["KEEPCHAR:0:1", "KEEPCHARGRID:0:1:1"] } else { &[] };
        for (index, name) in ["KEEPONE:1", "KEEPTWO:1:1", "KEEPTHREE:1:1:1", "CDFLAG:0:1:1", "DA:0:0", "DB:0:0", "DC:0:0", "DD:0:0", "DE:0:0", "TA:0:0:0", "TB:0:0:0"].into_iter().chain(char_vars.iter().copied()).enumerate() {
            let value = index + 11;
            writes.push_str(&format!("{name} = {value}\n"));
            checks.push_str(&format!("SIF {name} != {value}\n    THROW {name} was lost\n"));
        }
        for name in ["KEEPTEXT:1", "CSTR:0:0", "TSTR:0"] {
            writes.push_str(&format!("{name} = saved\n"));
            checks.push_str(&format!("SIF {name} != \"saved\"\n    THROW {name} was lost\n"));
        }
        for load in ["LOADDATA 4", "LOADGAME"] {
            let (_root, _saves, mut process) = fixture(&format!(r#"
@SYSTEM_TITLE
ADDCHARA 1
{writes}
CALL LOCALS_TEST, 1, "arg"
DUMPRAND
SAVEDATA 4, "full fixture"
GLOBAL:1 = RAND:1000000
GLOBAL:2 = RAND:1000000
GLOBAL:0 = 42
GLOBALS:0 = retained
SHAREDVALUE = 43
DELCHARA 0
{load}
THROW load returned
@SYSTEM_LOADEND
{checks}
INITRAND
SIF GLOBAL:1 != RAND:1000000 || GLOBAL:2 != RAND:1000000
    THROW RANDDATA was lost
SIF GLOBAL:0 != 42 || GLOBALS:0 != "retained" || SHAREDVALUE != 43
    THROW load erased globals
SIF LASTLOAD_VERSION != 1000 || LASTLOAD_NO != 4 || LASTLOAD_TEXT != "full fixture"
    THROW load metadata mismatch
CALL LOCALS_TEST
QUIT
@LOCALS_TEST, ARG, ARGS
#DIM PRIVATEVALUE
IF ARG == 1
    LOCAL = 41
    LOCALS = prior
    PRIVATEVALUE = 42
ELSE
    SIF LOCAL || LOCALS != "" || ARG || ARGS != "" || PRIVATEVALUE
        THROW load left local state
ENDIF
"#), &header, binary);
            if load == "LOADGAME" {
                at(&mut process, State::LoadGameWaitInput);
                choose(&mut process, 4);
            }
            quit(&mut process);
        }
    }
}


fn binary_fixture(kind: u8, code: i64, version: i64, description: &str) -> Vec<u8> {
    // C# 1808 header, file type, game code and version (little endian),
    // then a 7-bit byte count followed by UTF-16LE text.
    let mut bytes = b"\x89ERA\r\n\x1a\n\x10\x07\0\0\0\0\0\0".to_vec();
    bytes.push(kind);
    bytes.extend(code.to_le_bytes());
    bytes.extend(version.to_le_bytes());
    let units: Vec<_> = description.encode_utf16().collect();
    let length = u8::try_from(units.len() * 2).unwrap();
    assert!(length < 128);
    bytes.push(length);
    bytes.extend(units.into_iter().flat_map(u16::to_le_bytes));
    bytes
}

fn fixture_version(process: &mut Process) {
    let base = &mut process.game_mut().var_data.game_base;
    base.compatible_min_version = 1000;
    base.version_defined = true;
    assert_eq!((base.unique_code, base.version), (12345, 1000));
}

#[test]
fn character_files_search_status_and_validation() {
    for binary in [false, true] {
        let header = if binary { "#DIM CHARADATA SAVEDATA KEEPVALUE, 2\n" } else { "" };
        let set_user = if binary { "KEEPVALUE:1:1 = 73" } else { "" };
        let check_user = if binary { "SIF KEEPVALUE:1:1 != 73\n    THROW user character data lost" } else { "" };
        let (_root, saves, mut process) = fixture(&format!(r#"
@SYSTEM_TITLE
ADDCHARA 0, 1
CFLAG:1:0 = 72
{set_user}
SAVECHARA "pair", "character marker", 0, 1
SIF CHKCHARADATA("pair") != 0 || RESULTS:0 != "character marker"
    THROW valid character status mismatch
SIF CHKCHARADATA("missing") != 1 || RESULTS:0 != "----"
    THROW missing character status mismatch
SIF CHKCHARADATA("other") != 2 || RESULTS:0 == ""
    THROW wrong game status mismatch
SIF CHKCHARADATA("old") != 3 || RESULTS:0 == ""
    THROW wrong version status mismatch
SIF CHKCHARADATA("broken") != 4 || RESULTS:0 == ""
    THROW corrupt character status mismatch
SIF CHKCHARADATA("") != 1 || RESULTS:0 != "----" || CHKCHARADATA("a*") != 1 || RESULTS:0 != "----"
    THROW invalid charadata check mismatch
LOADCHARA ""
SIF RESULT != 0
    THROW empty chara load succeeded
SIF FIND_CHARADATA() != 4
    THROW unfiltered character listing mismatch
RESULTS:1 = preserve
SIF FIND_CHARADATA("p*") != 1 || RESULTS:0 != "pair" || RESULTS:1 != "preserve"
    THROW filtered character listing mismatch
SIF FIND_CHARADATA("") != 0 || RESULTS:0 != "pair"
    THROW empty pattern changed results
SAVECHARA "dot..ok", "dot chara", 0
SIF FIND_CHARADATA("dot..ok") != 1
    THROW double-dot chara listing mismatch
LOADCHARA "dot..ok"
SIF RESULT != 1 || CHARANUM != 3
    THROW double-dot chara load failed
DELCHARA 2
DELCHARA 0, 1
LOADCHARA "pair"
SIF RESULT != 1 || CHARANUM != 2 || NO:0 != 0 || NO:1 != 1 || CFLAG:1:0 != 72
    THROW character roundtrip mismatch
{check_user}
QUIT
"#), header, binary);
        fixture_version(&mut process);
        let dat = saves.0.join("dat");
        fs::create_dir(&dat).unwrap();
        fs::write(dat.join("chara_other.dat"), binary_fixture(3, 12, 1000, "wrong game")).unwrap();
        fs::write(dat.join("chara_old.dat"), binary_fixture(3, 12345, 999, "wrong version")).unwrap();
        fs::write(dat.join("chara_broken.dat"), b"garbage").unwrap();
        quit(&mut process);

        for args in [r#""dup", "bad", 0, 0"#, r#""range", "bad", 9"#, r#""../invalid", "bad", 0"#] {
            let (_root, saves, mut invalid) = fixture(
                &format!("@SYSTEM_TITLE\nADDCHARA 0\nSAVECHARA {args}\nQUIT\n"), "", binary);
            assert_no_errors(&invalid);
            let outcome = invalid.run(1_000);
            assert!(outcome.is_err(), "{args}: {outcome:?}");
            assert!(!saves.0.join("dat").exists());
        }
    }
}

#[test]
fn cross_format_fixtures_and_atomic_load_failures() {
    let mut normal = binary_fixture(0, 12345, 1000, "binary");
    normal.extend(0i64.to_le_bytes()); // no characters
    normal.extend(b"\x01\x0aM\0O\0N\0E\0Y\0\x01\0\0\0\x4d\xff\xff");

    let mut global = binary_fixture(1, 12345, 1000, "");
    global.extend(b"\x01\x0cG\0L\0O\0B\0A\0L\0\x01\0\0\0\x4e\xff\xff");

    let mut chara = binary_fixture(3, 12345, 1000, "character");
    chara.extend(1i64.to_le_bytes());
    chara.extend(b"\0\x04N\0O\0\x4f\xfe\xff");

    let mut fixtures = vec![(normal.clone(), "binary", 77)];
    for (marker, groups) in [
        ("", 0),
        ("__EMUERA_STRAT__", 4),
        ("__EMUERA_1708_STRAT__", 6),
        ("__EMUERA_1729_STRAT__", 8),
        ("__EMUERA_1803_STRAT__", 8),
        ("__EMUERA_1808_STRAT__", 15),
    ] {
        for utf8 in [false, true] {
            let mut text = if utf8 { b"\xef\xbb\xbf".to_vec() } else { Vec::new() };
            text.extend(b"12345\r\n1000\r\n");
            text.extend(if utf8 { "日本".as_bytes() } else { b"\x93\xfa\x96\x7b" });
            text.extend(b"\r\n0\r\n__FINISHED\r\n123\r\n");
            text.extend(b"__FINISHED\r\n".repeat(60));
            if !marker.is_empty() {
                text.extend(format!("{marker}\r\n").into_bytes());
                text.extend(b"__EMU_SEPARATOR__\r\n".repeat(groups));
            }
            fixtures.push((text, "日本", 123));
        }
    }

    for binary in [false, true] {
        for (bytes, description, money) in &fixtures {
            let (_root, saves, mut process) = fixture(&format!(r#"
@SYSTEM_TITLE
SIF CHKDATA(0) != 0 || RESULTS:0 != "{description}"
    THROW golden header mismatch
LOADGLOBAL
SIF RESULT != 1 || GLOBAL:0 != 78
    THROW golden global mismatch
LOADCHARA "golden"
SIF RESULT != 1 || CHARANUM != 1 || NO:0 != 79
    THROW golden character mismatch
LOADDATA 0
THROW load returned
@SYSTEM_LOADEND
SIF MONEY != {money} || CHARANUM != 0 || GLOBAL:0 != 78
    THROW golden ordinary data mismatch
QUIT
"#), "", binary);
            process.game_mut().config.system_save_in_utf8 = !binary;
            fixture_version(&mut process);
            fs::write(saves.0.join("save00.sav"), bytes).unwrap();
            let text_global = b"12345\r\n1000\r\n78\r\n__FINISHED\r\n__FINISHED\r\n";
            let global_bytes = if *description == "binary" {
                global.as_slice()
            } else {
                text_global
            };
            fs::write(saves.0.join("global.sav"), global_bytes).unwrap();
            fs::create_dir(saves.0.join("dat")).unwrap();
            fs::write(saves.0.join("dat/chara_golden.dat"), &chara).unwrap();
            quit(&mut process);
        }

        for (bytes, status) in [
            (b"invalid\r\n".to_vec(), 4),
            (normal[..normal.len() - 2].to_vec(), 0),
            (binary_fixture(0, 12, 1000, "wrong game"), 2),
            (binary_fixture(0, 12345, 999, "old version"), 3),
        ] {
            let (_root, saves, mut process) = fixture(&format!(r#"
@SYSTEM_TITLE
ADDCHARA 1
MONEY = 91
FLAG:0 = 92
GLOBAL:0 = 93
SIF CHKDATA(0) != {status} || RESULTS:0 == ""
    THROW invalid fixture status mismatch
LOADDATA 0
THROW load accepted invalid data
"#), "", binary);
            fixture_version(&mut process);
            fs::write(saves.0.join("save00.sav"), bytes).unwrap();
            let outcome = process.run(1_000);
            assert!(matches!(&outcome,
                Err(EmueraError::File { .. }) if status == 0
            ) || matches!(&outcome,
                Err(EmueraError::Code { message, .. }) if status != 0 && message.contains("不正なデータ")
            ), "status {status}: {outcome:?}");
            let vars = &process.game().var_data;
            assert_eq!(vars.money(), 91);
            assert_eq!(vars.characters.len(), 1);
            assert_eq!(vars.int_1d(VariableCode::GLOBAL)[0], 93);
            assert_eq!(flags(&process, 1), [92]);
            assert_eq!(vars.last_load_no, -1);
        }
        invalid_global_and_character_files(binary, &global, &chara);
    }
}


fn paged_save_and_load(binary: bool) {
    let (_root, saves, mut process) = fixture(r#"
@SYSTEM_TITLE
FLAG:0 = 77
SAVEGAME
FLAG:0 = 88
LOADGAME
THROW paged load returned
@SAVEINFO
PUTFORM paged marker
@SYSTEM_LOADEND
QUIT
"#, "", binary);
    process.game_mut().config.save_data_nos = 40;
    at(&mut process, State::SaveGameWaitInput);
    choose(&mut process, 20);
    at(&mut process, State::SaveGameWaitInput);
    choose(&mut process, 21);
    at(&mut process, State::LoadGameWaitInput);
    assert!(saves.0.join("save21.sav").is_file());
    choose(&mut process, 20);
    at(&mut process, State::LoadGameWaitInput);
    assert!(menu_text(&process).contains("paged marker"));
    choose(&mut process, 0);
    at(&mut process, State::LoadGameWaitInput);
    choose(&mut process, 20);
    at(&mut process, State::LoadGameWaitInput);
    choose(&mut process, 21);
    quit(&mut process);
    assert_eq!(flags(&process, 1), [77]);
    assert_eq!(process.game().var_data.last_load_no, 21);
}


fn invalid_global_and_character_files(binary: bool, global: &[u8], chara: &[u8]) {
    for (kind, command, path, valid) in [
        (1, "LOADGLOBAL", "global.sav", global),
        (3, "LOADCHARA \"golden\"", "dat/chara_golden.dat", chara),
    ] {
        for (bytes, payload_truncated) in [
            (b"garbage".to_vec(), false),
            (binary_fixture(kind, 12, 1000, ""), false),
            (binary_fixture(kind, 12345, 999, ""), false),
            (valid[..valid.len() - 2].to_vec(), true),
        ] {
            let (_root, saves, mut process) = fixture(
                &format!(
                    "@SYSTEM_TITLE\nADDCHARA 1\nGLOBAL:0 = 91\n{command}\n\
                     SIF RESULT != 0\n    THROW invalid file was accepted\nQUIT\n"
                ),
                "",
                binary,
            );
            fixture_version(&mut process);
            fs::create_dir(saves.0.join("dat")).unwrap();
            fs::write(saves.0.join(path), bytes).unwrap();
            let outcome = process.run(1_000);
            if kind == 3 && payload_truncated {
                assert!(matches!(outcome, Err(EmueraError::File { .. })), "{outcome:?}");
            } else {
                assert_eq!(outcome.unwrap(), RunOutcome::Quit);
            }
            let vars = &process.game().var_data;
            assert_eq!(vars.int_1d(VariableCode::GLOBAL)[0], 91);
            assert_eq!(vars.characters.len(), 1);
        }
    }
}

#[test]
fn wave4_encoding_scope_and_loadglobal_overlap_regressions() {
    // M1 & M2: Even when UseLanguage = Korean, text saves and SAVETEXT/LOADTEXT use Shift_JIS
    // (with `?` for unmappable characters) unless UTF-8 is enabled.
    let (_root, saves, mut process) = fixture(
        r#"
@SYSTEM_TITLE
SIF SAVETEXT("テスト♥", 0) != 1 || LOADTEXT(0) != "テスト?"
    THROW shift_jis fallback mismatch
SIF SAVETEXT("テスト♥", 1, 0, 1) != 1 || LOADTEXT(1, 0, 1) != "テスト♥"
    THROW utf8 forced text mismatch
SAVESTR:0 = セーブ♥
SAVEDATA 0, "メモ♥"
SAVESTR:0 = cleared
LOADDATA 0
@SYSTEM_LOADEND
SIF SAVESTR:0 != "セーブ?" || LASTLOAD_TEXT != "メモ?"
    THROW shift_jis save text mismatch
QUIT
"#,
        "",
        false,
    );
    process.game_mut().config.use_language = emuera_core::UseLanguage::Korean;
    quit(&mut process);
    assert_eq!(
        fs::read(saves.0.join("txt00.txt")).unwrap(),
        [0x83, 0x65, 0x83, 0x58, 0x83, 0x67, b'?']
    );

    // L1: SAVEGAME/LOADGAME disallowed inside nested call reports the innermost function name.
    let (_root, _saves, mut nested) = fixture(
        r#"
@SYSTEM_TITLE
CALL OUTER
@OUTER
CALL INNER
@INNER
BEGIN TRAIN
@EVENTTRAIN
SAVEGAME
"#,
        "",
        true,
    );
    let err = nested.run(1_000).unwrap_err();
    assert!(
        err.to_string().contains("@EVENTTRAIN中"),
        "expected innermost function name in error: {err}"
    );
    let (_root, _saves, mut nested_call) = fixture(
        r#"
@EVENTFIRST
BEGIN TRAIN
@EVENTTRAIN
CALL INNER_SAVE
@INNER_SAVE
SAVEGAME
"#,
        "",
        true,
    );
    wait(&mut nested_call, InputResponse::Int(0));
    let err = nested_call.run(1_000).unwrap_err();
    assert!(
        err.to_string().contains("@INNER_SAVE中"),
        "expected @INNER_SAVE in error: {err}"
    );

    // L2: LOADGLOBAL for a resized #DIM GLOBAL SAVEDATA 2D array clears only the overlap.
    let (_root, saves, mut saver) = fixture(
        r#"
@SYSTEM_TITLE
GRID:1:0 = 42
SAVEGLOBAL
QUIT
"#,
        "#DIM GLOBAL SAVEDATA GRID, 2, 3\n",
        true,
    );
    quit(&mut saver);
    let (_root, loader_saves, mut loader) = fixture(
        r#"
@SYSTEM_TITLE
GRID:0:1 = 77
GRID:2:0 = 88
GRID:2:1 = 99
LOADGLOBAL
SIF RESULT != 1 || GRID:1:0 != 42 || GRID:0:1 != 0 || GRID:2:0 != 88 || GRID:2:1 != 99
    THROW partial overlap loadglobal mismatch
QUIT
"#,
        "#DIM GLOBAL SAVEDATA GRID, 3, 2\n",
        true,
    );
    loader.game_mut().config.system_save_in_binary = true;
    fs::copy(saves.0.join("global.sav"), loader_saves.0.join("global.sav")).unwrap();
    quit(&mut loader);
}



#[test]
fn zipped_em_extensions_follow_save_and_reset_lifecycles() {
    let (root, saves, _) = fixture("@SYSTEM_TITLE\nQUIT\n", "", true);
    fs::write(root.0.join("csv/_fixed.config"), "SystemSaveInBinary:YES\nZipSaveData:YES\n").unwrap();
    fs::write(root.0.join("csv/VarExt.csv"), concat!(
        "GLOBAL_MAPS,gm\nSAVE_MAPS,sm\nSTATIC_MAPS,pm\n",
        "GLOBAL_XMLS,gx\nSAVE_XMLS,sx\nSTATIC_XMLS,px\n",
        "GLOBAL_DTS,gt\nSAVE_DTS,st\nSTATIC_DTS,pt\n",
    )).unwrap();
    fs::write(root.0.join("erb/test.erb"), r#"
@SYSTEM_TITLE
MAP_CREATE "gm"
MAP_CREATE "sm"
MAP_CREATE "pm"
MAP_SET "gm","key","global"
MAP_SET "sm","key","slot"
MAP_SET "pm","key","static"
XML_DOCUMENT "gx","<global/>"
XML_DOCUMENT "sx","<slot/>"
XML_DOCUMENT "px","<static/>"
DT_CREATE "gt"
DT_CREATE "st"
DT_CREATE "pt"
DT_COLUMN_ADD "gt","n","int16",0
DT_COLUMN_ADD "st","n","int32",0
DT_ROW_ADD "gt","n",11
DT_ROW_ADD "st","n",22
LOADGLOBAL
SIF RESULT != 0 || MAP_HAS("gm","key") != 1 || XML_EXIST("gx") != 1 || DT_ROW_LENGTH("gt") != 1
    THROW missing global save changed data
SAVEGLOBAL
SAVEDATA 3,"EM slot"
RESETDATA
SIF MAP_EXIST("sm") || XML_EXIST("sx") || DT_EXIST("st")
    THROW RESETDATA retained slot data
SIF MAP_EXIST("gm") != 1 || XML_EXIST("gx") != 1 || DT_EXIST("gt") != 1
    THROW RESETDATA cleared global data
SIF MAP_EXIST("pm") != 1 || XML_EXIST("px") != 1 || DT_EXIST("pt") != 1
    THROW RESETDATA cleared static data
RESETGLOBAL
SIF MAP_EXIST("gm") || XML_EXIST("gx") || DT_EXIST("gt") || MAP_EXIST("pm") || XML_EXIST("px") || DT_EXIST("pt")
    THROW RESETGLOBAL retained persistent data
LOADGLOBAL
SIF RESULT != 1 || MAP_GET("gm","key") != "global" || XML_TOSTR("gx") != "<global />" || DT_CELL_GET("gt",0,"n") != 11
    THROW global restore failed
LOADDATA 3
THROW LOADDATA returned
@SYSTEM_LOADEND
SIF MAP_GET("sm","key") != "slot" || XML_TOSTR("sx") != "<slot />" || DT_CELL_GET("st",0,"n") != 22
    THROW slot restore failed
SIF MAP_GET("gm","key") != "global" || MAP_EXIST("pm") || XML_EXIST("px") || DT_EXIST("pt")
    THROW slot load changed persistent data
QUIT
"#).unwrap();
    let mut process = boot(&root.0, &saves, None);
    assert!(process.game().config.zip_save_data);
    assert!(matches!(run(&mut process), RunOutcome::Quit));
    for file in ["save03.sav", "global.sav"] {
        assert_eq!(&fs::read(saves.0.join(file)).unwrap()[..8], b"\x89ERAZIP\n");
    }
}
