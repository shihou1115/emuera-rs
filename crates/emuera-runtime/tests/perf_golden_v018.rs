use emuera_core::ScriptPosition;
use emuera_runtime::{HeadlessConsole, Process, RunOutcome, RuntimeGame, save_load, state::SavedProcessState};
use emuera_script::Value;
use std::fs;
use std::path::PathBuf;

#[test]
fn legacy_process_state_keeps_scalar_sequences() {
    let fixture = serde_json::json!({
        "frames": [{
            "name":"F","top_label":0,"current_label":0,"return_address":null,
            "is_event":false,"is_jump":false,"is_method":false,"finished":false,
            "event":null,"local_key":"F","ref_args":[],"ref_binds":{},"loops":[],"loop_states":[],
            "privates":[{"is_str":false,"lengths":[],"ints":[-17],"strs":[]},
                        {"is_str":true,"lengths":[],"ints":[],"strs":["値"]}]
        }],
        "current_line":null,"sys_state":"Normal","begin_type":"Null","current_min":0
    });
    let state: SavedProcessState = serde_json::from_value(fixture.clone()).unwrap();
    let slots = &state.frames[0].privates;
    assert!(!slots.get(0).unwrap().ints.spilled());
    assert!(!slots.get(1).unwrap().strs.spilled());
    assert_eq!(slots.get(0).unwrap().get(&[]).unwrap(), Value::Int(-17));
    assert_eq!(slots.get(1).unwrap().get(&[0]).unwrap(), Value::Str("値".into()));
    assert_eq!(serde_json::to_value(state).unwrap(), fixture);
}

#[test]
fn public_position_compares_and_serializes_by_filename() {
    let a = ScriptPosition::new(String::from("scripts/main.erb"), 17);
    let b = ScriptPosition::new(String::from("scripts/main.erb"), 17);
    assert_eq!(a, b);
    assert_ne!(a, ScriptPosition::new("scripts/other.erb", 17));
    assert_eq!(serde_json::to_value(a).unwrap(), serde_json::json!({
        "filename": "scripts/main.erb", "line_no": 17
    }));
}

#[test]
fn character_operations_preserve_binary_save_bytes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target")
        .join(format!("perf-golden-{}", std::process::id()));
    fs::create_dir_all(root.join("csv")).unwrap();
    fs::create_dir_all(root.join("erb")).unwrap();
    for (file, text) in [
        ("csv/GAMEBASE.CSV", "コード,1\nバージョン,1\n"),
        ("csv/CHARA0.CSV", "番号,0\n名前,fixture\n"),
        ("erb/test.erb", r#"@SYSTEM_TITLE
#DIM ARR, 3
REPEAT 256
    ADDCHARA 0
    CFLAG:COUNT:0 = COUNT + 1
REND
ADDVOIDCHARA
COPYCHARA 2, 255
SWAPCHARA 1, 3
DELCHARA 0
SORTCHARA CFLAG:0, BACK
ARR:0 = 71
CALL SETREF(ARR:1)
FLAG:1 = ARR:2
QUIT

@SETREF(pArr)
#DIM REF pArr
pArr:2 = pArr:0 + 2
"#),
    ] {
        fs::write(root.join(file), format!("\u{feff}{text}")).unwrap();
    }
    let mut game = RuntimeGame::load_with_options(&root, Some(root.clone()), false, false, false, &mut Vec::new()).unwrap();
    game.config.system_save_in_binary = true;
    game.config.zip_save_data = false;
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    assert_eq!(process.run(100_000).unwrap(), RunOutcome::Quit);
    let game = process.game();
    assert_eq!(game.var_data.characters.len(), 256);
    assert_eq!(game.var_data.int_1d(emuera_data::VariableCode::FLAG)[1], 73);
    save_load::save_to(&root, 0, "v018", &game.config, &game.constant, &game.var_data).unwrap();
    let bytes = fs::read(save_load::save_file_path(&root, &game.config, 0).unwrap()).unwrap();
    // Captured on 77a8cb2 with the ERB fixture above; regenerated after SORTCHARA was fixed to sort in place like C#.
    let mut expected = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::GzDecoder::new(&include_bytes!("fixtures/v017_256_characters.sav.gz")[..]),
        &mut expected,
    ).unwrap();
    assert_eq!(bytes.len(), expected.len());
    assert_eq!(bytes.iter().zip(&expected).position(|(a, b)| a != b), None);
    let mut restored = game.var_data.clone();
    restored.del_all_characters();
    save_load::load_from(&root, 0, &game.config, &game.replace, &game.constant, &game.idents, &mut restored).unwrap();
    save_load::save_to(&root, 1, "v018", &game.config, &game.constant, &restored).unwrap();
    let saved_again = fs::read(save_load::save_file_path(&root, &game.config, 1).unwrap()).unwrap();
    assert_eq!(saved_again.len(), expected.len());
    assert_eq!(saved_again.iter().zip(&expected).position(|(a, b)| a != b), None);
}

#[test]
fn call_cache_preserves_overloads_case_and_generation_changes() {
    use emuera_script::{FunctionLabel, LabelId, LineId, Program};
    let mut program = Program::default();
    let first = LabelId(0);
    let second = LabelId(1);
    let site = Some(LineId { label: first, index: 3 });
    for id in [first, second] {
        program.labels.push(FunctionLabel::new(
            id, "Foo", "FOO", ScriptPosition::new("f.erb", 1), 0, false, false,
        ));
    }
    program.non_event_labels.insert("FOO".into(), first);
    assert_eq!(program.resolve_method_call(site, "Foo", false, str::to_owned), None);
    assert_eq!(program.resolve_method_call(site, "Foo", true, str::to_uppercase), Some(first));
    assert_eq!(program.resolve_method_call(site, "Foo", true, |_| panic!("cache miss")), Some(first));
    let mut next = program.clone();
    next.non_event_labels.insert("FOO".into(), second);
    assert_eq!(next.resolve_method_call(site, "Foo", true, str::to_uppercase), Some(second));
    program.bump_generation();
    program.overloads.insert("FOO".into(), vec![second]);
    program.labels[second.0].is_overloaded = true;
    let calls = std::cell::Cell::new(0);
    for _ in 0..2 {
        assert_eq!(program.resolve_method_call(site, "Foo", true, |name| {
            calls.set(calls.get() + 1);
            name.to_uppercase()
        }), Some(first));
    }
    assert_eq!(calls.get(), 2);
}
#[test]
fn parsed_calls_keep_overload_precedence_argument_order_and_ref_slots() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target")
        .join(format!("perf-call-{}", std::process::id()));
    fs::create_dir_all(root.join("csv")).unwrap();
    fs::create_dir_all(root.join("erb")).unwrap();
    fs::write(root.join("csv/GAMEBASE.CSV"), "\u{feff}コード,1\n").unwrap();
    fs::write(root.join("erb/vars.erh"), "\u{feff}#DIM SharedRow, 3 = 7, 9\n").unwrap();
    let script = r#"@SYSTEM_TITLE
#DIM DYNAMIC workRow, 3
FLAG:0 = SharedRow:0
FLAG:1 = SharedRow:1
LOCAL:0 = 4
FLAG:2 = Pick(Tick(), Tick(), Tick(), Tick())
CALL Change(workRow)
FLAG:3 = workRow:1
FLAG:4 = LOCAL:0
QUIT

@Tick()
#FUNCTION
SharedRow:2 += 1
RETURNF SharedRow:2

@Pick(ARG:0, ARG:1, ARG:2, ARG:3)
#FUNCTION
RETURNF ARG:0 * 1000 + ARG:1 * 100 + ARG:2 * 10 + ARG:3

@Pick(ARG:0, ARG:1, ARG:2, ARG:3)
#FUNCTION
RETURNF -1

@Change(otherRow)
#DIM REF otherRow
otherRow:1 = SharedRow:0 + LOCAL@SYSTEM_TITLE:0
"#;
    fs::write(root.join("erb/test.erb"), format!("\u{feff}{script}")).unwrap();
    let game = RuntimeGame::load_with_options(
        &root, Some(root.clone()), false, false, false, &mut Vec::new(),
    ).unwrap();
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    assert_eq!(process.run(100_000).unwrap(), RunOutcome::Quit);
    assert_eq!(&process.game().var_data.int_1d(emuera_data::VariableCode::FLAG)[..5], &[7,9,1234,11,4]);
}
