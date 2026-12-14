use std::fs;

use emuera_data::VariableCode;
use emuera_runtime::{FrontendEvent, HeadlessConsole, InputRequest, InputResponse, InputType, Process, RunOutcome, RuntimeGame};

struct TestDir(std::path::PathBuf);

impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn fixture(script: &str) -> (TestDir, Process) {
    fixture_with_setting(script, None)
}

fn fixture_with_setting(script: &str, setting_json: Option<&str>) -> (TestDir, Process) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("emuera-wave3a-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    let root = TestDir(path);
    let resources = root.0.join("resources");
    fs::create_dir(&resources).unwrap();
    let mut image = emuera_content::GraphicsImage::new(0);
    image.g_create(1, 1).unwrap();
    image.g_save_png(resources.join("test.png")).unwrap();
    fs::write(resources.join("sprites.csv"), "low,test.png\nhigh,test.png\n").unwrap();
    fs::create_dir(root.0.as_path().join("csv")).unwrap();
    fs::create_dir(root.0.as_path().join("erb")).unwrap();
    fs::write(root.0.as_path().join("erb/test.erb"), format!("\u{feff}@SYSTEM_TITLE\n{script}\n")).unwrap();
    fs::write(root.0.as_path().join("csv/GAMEBASE.CSV"), "\u{feff}\u{30b3}\u{30fc}\u{30c9},12345\n").unwrap();
    if let Some(json) = setting_json {
        fs::write(root.0.as_path().join("setting.json"), json).unwrap();
    }
    let game = RuntimeGame::load_from_dir(root.0.as_path(), None, false, false).unwrap();
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().unwrap();
    (root, process)
}

fn wait(process: &mut Process) -> InputRequest {
    match process.run(1000).unwrap() {
        RunOutcome::WaitInput(request) => request,
        other => panic!("expected input, got {other:?}"),
    }
}

fn submit(process: &mut Process, response: InputResponse) {
    process.submit_input(response).unwrap();
}

fn finish(process: &mut Process) {
    assert_eq!(process.run(1000).unwrap(), RunOutcome::Quit);
}

fn ints(process: &Process) -> &[i64] {
    process.game().var_data.int_1d(VariableCode::RESULT)
}

fn strings(process: &Process) -> &[Option<String>] {
    process.game().var_data.str_1d(VariableCode::RESULTS)
}

#[test]
fn button_inputs_validate_current_generation_and_normalize_one() {
    let (_root, mut process) = fixture(r#"
PRINTBUTTON "old", 91
BINPUT
PRINTBUTTON "first", 2
PRINT separator
PRINTBUTTON "second", 37
ONEBINPUT
PRINTBUTTON "text", "wide"
BINPUTS
PRINTBUTTON "text", "word"
ONEBINPUTS
QUIT
"#);
    assert_eq!(wait(&mut process).input_type, InputType::IntButton);
    submit(&mut process, InputResponse::Int(91));
    let request = wait(&mut process);
    assert!(request.one_input);
    for invalid in [91, 99] {
        assert!(process.submit_input(InputResponse::Int(invalid)).is_err());
        assert_eq!(process.pending_input(), Some(&request));
    }
    submit(&mut process, InputResponse::Int(37));
    assert_eq!(wait(&mut process).input_type, InputType::StrButton);
    assert_eq!(ints(&process)[0], 3);
    submit(&mut process, InputResponse::Str("wide".into()));
    assert!(wait(&mut process).one_input);
    assert_eq!(strings(&process)[0].as_deref(), Some("wide"));
    submit(&mut process, InputResponse::Str("word".into()));
    finish(&mut process);
    assert_eq!(strings(&process)[0].as_deref(), Some("w"));
}

#[test]
fn button_defaults_and_skip() {
    let (_root, mut process) = fixture("BINPUT 8\nWAIT\nSKIPLOG 1\nBINPUT 23,1,1\nBINPUTS word,1,1\nBINPUT 42,0,1\nQUIT");
    wait(&mut process);
    assert_eq!(ints(&process)[0], 8);
    submit(&mut process, InputResponse::Enter);
    finish(&mut process);
    assert_eq!(&ints(&process)[..2], &[42, 23]);
    assert_eq!(strings(&process)[0].as_deref(), Some("word"));
    assert_eq!(strings(&process)[1].as_deref(), Some("word"));

    let (_root, mut process) = fixture("BINPUT\nQUIT");
    assert!(process.run(1000).is_err());
}

#[test]
fn input_flags_and_mouse_metadata() {
    let (_root, mut process) = fixture(r#"
INPUT ,1
INPUTS ,1
TINPUT 300,7,,,1
TINPUTS 300,"fallback",,,1
SKIPLOG 1
INPUT 12,1,1
INPUTS word,1,1
TINPUT 300,18,,,0,1
TINPUTS 300,"last",,,0,1
QUIT
"#);
    assert!(wait(&mut process).mouse_input);
    submit(&mut process, InputResponse::IntMouse { value: 88, mouse_button: 2, modifiers: 7 });
    assert!(wait(&mut process).mouse_input);
    assert_eq!(&ints(&process)[..3], &[88, 2, 7]);
    submit(&mut process, InputResponse::StrMouse { value: "text".into(), mouse_button: 1, modifiers: 0 });
    assert!(wait(&mut process).mouse_input);
    assert_eq!(strings(&process)[0].as_deref(), Some("text"));
    assert_eq!(&ints(&process)[1..3], &[1, 0]);
    submit(&mut process, InputResponse::IntMouse { value: 15, mouse_button: 3, modifiers: 1 });
    assert!(wait(&mut process).mouse_input);
    assert_eq!(&ints(&process)[..3], &[15, 3, 1]);
    submit(&mut process, InputResponse::Timeout);
    finish(&mut process);
    assert_eq!(&ints(&process)[..2], &[18, 12]);
    assert_eq!(strings(&process)[0].as_deref(), Some("last"));
    assert_eq!(strings(&process)[1].as_deref(), Some("word"));
}

#[test]
fn any_input_and_primitive_mouse_results() {
    let (_root, mut process) = fixture("RESULTS = keep\nINPUTANY\nINPUTANY\nINPUTANY\nINPUTMOUSEKEY\nQUIT");
    assert_eq!(wait(&mut process).input_type, InputType::AnyValue);
    submit(&mut process, InputResponse::Int(88));
    wait(&mut process);
    assert_eq!(strings(&process)[0].as_deref(), Some("keep"));
    submit(&mut process, InputResponse::Str(" 42 ".into()));
    wait(&mut process);
    assert_eq!(ints(&process)[0], 42);
    submit(&mut process, InputResponse::Str("words".into()));
    assert_eq!(wait(&mut process).input_type, InputType::PrimitiveMouseKey);
    assert_eq!(ints(&process)[0], 42);
    assert_eq!(strings(&process)[0].as_deref(), Some("words"));
    submit(&mut process, InputResponse::MouseKey {
        result0: 1, result1: 2, result2: 3, result3: 4, result4: 5, result5: 6,
        results: Some("hovered".into()),
    });
    finish(&mut process);
    assert_eq!(&ints(&process)[..6], &[1, 2, 3, 4, 5, 6]);
    assert_eq!(strings(&process)[0].as_deref(), Some("hovered"));
}

#[test]
fn vvii_inputmousekey_writes_and_clears_results_5_without_touching_results_0() {
    let (_root, mut process) = fixture_with_setting(
        "RESULTS:0 = keep\nRESULTS:5 = stale\nINPUTMOUSEKEY\nINPUTMOUSEKEY\nINPUTMOUSEKEY\nQUIT",
        Some(r#"{"FontAntialias":1}"#),
    );
    assert_eq!(wait(&mut process).input_type, InputType::PrimitiveMouseKey);
    submit(&mut process, InputResponse::MouseKey {
        result0: 1, result1: 0x10_0000, result2: 10, result3: -10, result4: 0, result5: 0,
        results: Some("POPUP_OK".into()),
    });
    assert_eq!(wait(&mut process).input_type, InputType::PrimitiveMouseKey);
    assert_eq!(strings(&process)[0].as_deref(), Some("keep"));
    assert_eq!(strings(&process)[5].as_deref(), Some("POPUP_OK"));
    assert_eq!(ints(&process)[5], 0);

    submit(&mut process, InputResponse::MouseKey {
        result0: 1, result1: 0x10_0000, result2: 10, result3: -10, result4: 0, result5: 42,
        results: None,
    });
    assert_eq!(wait(&mut process).input_type, InputType::PrimitiveMouseKey);
    assert_eq!(strings(&process)[0].as_deref(), Some("keep"));
    assert_eq!(strings(&process)[5].as_deref(), Some(""));
    assert_eq!(ints(&process)[5], 42);

    submit(&mut process, InputResponse::MouseKey {
        result0: 1, result1: 0x10_0000, result2: 10, result3: -10, result4: 0, result5: 0,
        results: None,
    });
    finish(&mut process);
    assert_eq!(strings(&process)[0].as_deref(), Some("keep"));
    assert_eq!(strings(&process)[5].as_deref(), Some(""));
    assert_eq!(ints(&process)[5], 0);
}

#[test]
fn print_n_variants_leave_a_pending_line_until_printl() {
    for instruction in ["PRINTN 3", "PRINTVN 3", r#"PRINTSN "3""#, "PRINTFORMN {3}", r#"PRINTFORMSN "3""#] {
        let (_root, mut process) = fixture(&format!("{instruction}\nPRINTL tail\nQUIT"));
        assert!(!wait(&mut process).flush_before_wait, "{instruction}");
        assert!(process.console_mut().take_frontend_events().iter().any(|event| matches!(event, FrontendEvent::PendingLine(Some(_)))));
        assert_eq!(process.console().line_count(), 1, "only the load label line");
        submit(&mut process, InputResponse::Enter);
        finish(&mut process);
        assert_eq!(process.console().line_count(), 2);
        assert!(process.console().html_get_printed_str(0).unwrap().contains("3tail"));
        assert!(process.console_mut().take_frontend_events().iter().any(|event| matches!(event, FrontendEvent::PendingLine(None))));
    }
}

#[test]
fn tooltip_textbox_and_flow_callbacks() {
    let (_root, mut process) = fixture(r#"
TOOLTIP_SETFONT "Arial"
TOOLTIP_SETFONTSIZE 12
TOOLTIP_CUSTOM 1
TOOLTIP_FORMAT 9
TOOLTIP_IMG 1
RESULTS = %MOUSEB()%/%GETTEXTBOX()%
SETTEXTBOX("updated")
FLOWINPUT(7,1,1,1)
FLOWINPUTS(1,"fallback")
QUIT
"#);
    process.console_mut().set_hovered_button("hover".into());
    process.console_mut().set_text_box_from_host("host".into());
    finish(&mut process);
    assert_eq!(strings(&process)[0].as_deref(), Some("hover/host"));
    assert_eq!(process.console().current_text_box(), "updated");
    let flow = process.console().flow_input_state();
    assert!(flow.active && flow.is_str && flow.mouse_input && flow.can_skip && flow.force_skip);
    assert_eq!((flow.def_int, flow.def_str.as_str()), (7, "fallback"));
    let events = process.console_mut().take_frontend_events();
    assert_eq!(events.iter().filter(|event| matches!(event, FrontendEvent::SetTooltipStyle(_))).count(), 5);
    assert!(events.iter().any(|event| matches!(event, FrontendEvent::SetTextBox(text) if text == "updated")));
}

#[test]
fn html_buttons_and_island_cleanup() {
    let (_root, mut process) = fixture(r#"
HTML_PRINT "<div size='40px,100'><button value='73'>normal</button></div>"
HTML_PRINT_ISLAND "<div size='40px,100'><button value='island'>island</button></div>"
BINPUT
HTML_PRINT_ISLAND_CLEAR
HTML_PRINT_ISLAND "<div size='40px,100'><button value='next'>next</button></div>"
BINPUTS
HTML_PRINT_ISLAND_CLEAR
QUIT
"#);
    assert_eq!(wait(&mut process).input_type, InputType::IntButton);
    assert!(!process.console().html_island().is_empty());
    submit(&mut process, InputResponse::Int(73));
    let request = wait(&mut process);
    assert!(process.submit_input(InputResponse::Str("island".into())).is_err());
    assert_eq!(process.pending_input(), Some(&request));
    submit(&mut process, InputResponse::Str("next".into()));
    finish(&mut process);
    assert!(process.console().html_island().is_empty());
}

#[test]
fn html_island_orders_and_clears_by_layer() {
    let (_root, mut process) = fixture(r#"
HTML_PRINT_ISLAND "<div size='40px,100'><button value='top'>top</button></div>", 99
HTML_PRINT_ISLAND "<div size='40px,100'><button value='back'>back</button></div>", 98
WAIT
HTML_PRINT_ISLAND_CLEAR 123
WAIT
HTML_PRINT_ISLAND_CLEAR 99
WAIT
HTML_PRINT_ISLAND_CLEAR
QUIT
"#);
    assert!(process.game().diag.warnings().is_empty(), "{:?}", process.game().diag.warnings());
    wait(&mut process);
    let text_order = |p: &Process| -> Vec<String> {
        p.console().html_island().iter().map(|line| line.to_plain_text()).collect()
    };
    assert_eq!(text_order(&process), ["back", "top"]);
    submit(&mut process, InputResponse::Enter);
    wait(&mut process);
    assert_eq!(text_order(&process), ["back", "top"]);
    submit(&mut process, InputResponse::Enter);
    wait(&mut process);
    assert_eq!(text_order(&process), ["back"]);
    assert!(process.console().matches_active_str_button("back"));
    assert!(!process.console().matches_active_str_button("top"));
    submit(&mut process, InputResponse::Enter);
    finish(&mut process);
    assert!(process.console().html_island().is_empty());
    assert!(process.game().diag.warnings().is_empty(), "{:?}", process.game().diag.warnings());
}

#[test]
fn backgrounds_sort_and_clamp_opacity() {
    let (_root, mut process) = fixture(r#"
SETBGIMAGE low,-1,128
SETBGIMAGE high,5,700
SETBGIMAGE missing,10
WAIT
REMOVEBGIMAGE high
WAIT
CLEARBGIMAGE
QUIT
"#);
    wait(&mut process);
    let layers = process.console().bg_images();
    assert_eq!(layers.len(), 2);
    assert_eq!((layers[0].sprite_name.as_str(), layers[0].depth, layers[0].opacity), ("high", 5, 1.0));
    assert_eq!((layers[1].sprite_name.as_str(), layers[1].depth, layers[1].opacity), ("low", -1, 128.0 / 255.0));
    submit(&mut process, InputResponse::Enter);
    wait(&mut process);
    assert_eq!(process.console().bg_images().len(), 1);
    submit(&mut process, InputResponse::Enter);
    finish(&mut process);
    assert!(process.console().bg_images().is_empty());
}

#[test]
fn flow_input_string_submission_and_force_skip_drive_shop_dispatch() {
    for force_skip in [0, 1] {
        let (_root, mut process) = fixture(&format!(r#"
FLOWINPUT(12345,1,0,{force_skip})
FLOWINPUTS(1,"fallback")
BEGIN SHOP
@SHOW_SHOP
RETURN
@USERSHOP
QUIT
"#));
        if force_skip == 0 {
            let request = wait(&mut process);
            assert_eq!(request.input_type, InputType::StrValue);
            assert!(request.has_def_value && request.mouse_input);
            assert_eq!(request.def_int_value, 12345);
            assert_eq!(request.def_str_value, "fallback");
            submit(&mut process, InputResponse::StrMouse {
                value: "typed".into(), mouse_button: 2, modifiers: 3,
            });
        }
        finish(&mut process);
        assert_eq!(ints(&process)[0], 12345);
        if force_skip == 0 {
            assert_eq!(&ints(&process)[1..3], &[2, 3]);
        }
        assert_eq!(strings(&process)[0].as_deref(), Some(if force_skip == 0 { "typed" } else { "fallback" }));
    }
}
