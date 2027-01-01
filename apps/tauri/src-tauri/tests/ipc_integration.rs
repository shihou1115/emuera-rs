use std::{ffi::OsString, fs, path::{Path, PathBuf}, sync::atomic::{AtomicUsize, Ordering}};

use emuera_console::{CbgLayerKind, CbgLayerView, CbgViewSnapshot};
use emuera_runtime::InputType;
use emuera_tauri::session::{AppSession, HostInput, SessionSnapshot, StartupArgs, handle_emuera_asset_request};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target");
        fs::create_dir_all(&root).unwrap();
        loop {
            let path = root.join(format!("ipc-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), format!("\u{feff}{text}")).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

fn fixture(script: &str) -> TempDir {
    let game = TempDir::new();
    fs::create_dir(game.0.join("csv")).unwrap();
    fs::create_dir(game.0.join("erb")).unwrap();
    game.write("csv/GAMEBASE.CSV", "コード,12345\nバージョン,1000\n");
    game.write("erb/test.erb", &format!("@SYSTEM_TITLE\n{script}\n"));
    game
}

#[test]
fn diagnostic_analysis_resolves_real_script_context_and_safe_fixes() {
    use emuera_core::ScriptPosition;
    use emuera_tauri::diag_analysis::{DiagnosticCategory as Category, IdentifierKind as Kind, QuickFixKind as Fix};

    let game = fixture(concat!(
        "WAIT\n",
        "@CHECK\n",
        "CALL ISIMTERCHANGEABILITY_K4518 ; leave ISIMTERCHANGEABILITY_K4518 in the comment\n",
        "GLOBAL_TOTLA = 1\n",
        "RESULT = FINDELEMENT(FLAG, 0, 1, 2, 3, 4)\n",
        "LOCAL = GLOBAL_TOTAL + ABL:筋力 + BUMP + HELPER() +\n",
        "GLOBAL_TOTLA = GLOBAL_TOTLA + 1\n",
        "SPLIT \"x\", \",\", RESULTS, RESULT, RESULT\n",
        "@ISINTERCHANGEABILITY_K4518\n",
        "RETURN\n",
        "@HELPER\n",
        "#FUNCTION\n",
        "RETURNF 1\n",
        "@パラメータ強化\n",
        "RETURN",
    ));
    game.write("emuera.config", "FunctionNotFoundWarning:DISPLAY");
    game.write("erb/vars.ERH", "#DIM GLOBAL GLOBAL_TOTAL\n#DIMS パラメータ強化\n#DEFINE BUMP 4");
    game.write("csv/ABL.CSV", "0,筋力");
    let mut session = AppSession::new();
    let state = session.load_game(game.0.clone(), None, true);
    assert_loaded(&state);
    let analyze = |message: &str, line| {
        session.analyze_diagnostic("warn", message, Some(&ScriptPosition::new("test.erb", line)))
    };

    let analyze_warning = |message: &str| {
        let warning = state.warnings.iter().find(|warning| warning.message == message)
            .unwrap_or_else(|| panic!("Missing warning: {message}\n{:?}", state.warnings));
        session.analyze_diagnostic("warn", &warning.message, warning.position.as_ref())
    };
    let unknown = analyze_warning("指定された関数名\"@ISIMTERCHANGEABILITY_K4518\"は存在しません");
    let expected_file = Path::new("erb").join("test.erb").to_string_lossy().into_owned();
    assert_eq!(unknown.category, Category::UnknownFunction);
    assert_eq!(unknown.resolved_file.as_deref(), Some(expected_file.as_str()));
    assert_eq!(unknown.line, Some(4));
    let function = unknown.function.as_ref().unwrap();
    assert_eq!((&*function.name, function.start_line, function.end_line), ("CHECK", 3, 9));
    assert!(function.text.starts_with("3: @CHECK\n4: CALL "));
    assert_eq!(unknown.identifiers[0].candidates[0], "ISINTERCHANGEABILITY_K4518");
    assert_eq!(unknown.quick_fixes[0].kind, Fix::Rename);
    let edit = unknown.quick_fixes[0].edit.as_ref().unwrap();
    assert_eq!(edit.original, "CALL ISIMTERCHANGEABILITY_K4518 ; leave ISIMTERCHANGEABILITY_K4518 in the comment");
    assert_eq!(edit.replacement, "CALL ISINTERCHANGEABILITY_K4518 ; leave ISIMTERCHANGEABILITY_K4518 in the comment");
    assert_eq!(edit.file, expected_file);
    assert_eq!(edit.line, 4);
    assert!(unknown.format_for_llm().contains("ISIMTERCHANGEABILITY_K4518 | Unknown"));
    assert_eq!(serde_json::to_value(&unknown).unwrap()["category"], "unknown_function");

    let typo_message = "\"GLOBAL_TOTLA\"は解釈できない識別子です";
    let typo = analyze(typo_message, 5);
    assert_eq!(typo.category, Category::UnknownIdentifier);
    assert_eq!(typo.identifiers[0].candidates[0], "GLOBAL_TOTAL");
    let rename = &typo.quick_fixes[0];
    assert_eq!(rename.edit.as_ref().unwrap().replacement, "GLOBAL_TOTAL = 1");
    let ambiguous = analyze(typo_message, 8);
    assert_eq!(ambiguous.quick_fixes[0].kind, Fix::Rename);
    assert!(ambiguous.quick_fixes.iter().all(|fix| fix.edit.is_none()));

    let expression = analyze("式が異常です", 7);
    assert_eq!(expression.category, Category::ExpressionError);
    let identifier = |name| expression.identifiers.iter().find(|ident| ident.name == name).unwrap();
    assert_eq!(identifier("LOCAL").kind, Kind::BuiltinVariable);
    assert_eq!(identifier("筋力").kind, Kind::CsvName);
    assert_eq!(identifier("BUMP").kind, Kind::Macro);
    assert_eq!(identifier("GLOBAL_TOTAL").definition.as_ref().unwrap().text, "#DIM GLOBAL GLOBAL_TOTAL");
    let helper = identifier("HELPER");
    assert_eq!(helper.kind, Kind::UserFunction);
    assert_eq!(helper.definition.as_ref().unwrap().text, "@HELPER");
    assert_eq!(helper.definition.as_ref().unwrap().line, 12);

    for (message, line, name, min, max, kind) in [
        ("FINDELEMENT関数の引数が多すぎます", 6, "FINDELEMENT", 2, 5, Kind::BuiltinFunction),
        ("FINDLASTELEMENT関数には少なくとも2つの引数が必要です", 6, "FINDLASTELEMENT", 2, 5, Kind::BuiltinFunction),
        ("SPLITの引数が多すぎます", 9, "SPLIT", 3, 4, Kind::BuiltinInstruction),
    ] {
        let args = analyze(message, line);
        assert_eq!(args.category, Category::ArgumentCount);
        assert_eq!(args.identifiers[0].kind, kind);
        let spec = args.signature.unwrap();
        assert_eq!((&*spec.name, spec.min_args, spec.max_args), (name, min, Some(max)));
        if name == "FINDELEMENT" {
            assert!(spec.summary.contains("FLAG は整数配列のため最大4引数"), "{}", spec.summary);
        }
        assert_eq!(args.quick_fixes[0].kind, Fix::Signature);
        assert!(args.quick_fixes[0].edit.is_none());
    }

    // C# CheckUserLabelName never reports a function named after a user ERH global, so the
    // loader stays silent; the analyzer still explains the message when it is pasted in.
    let conflict_message = "関数名パラメータ強化はユーザー定義の広域変数名に使用されています";
    assert!(state.warnings.iter().all(|warning| warning.message != conflict_message));
    let conflict = analyze(conflict_message, 15);
    assert_eq!(conflict.category, Category::NameConflict);
    let def = conflict.identifiers[0].definition.as_ref().unwrap();
    assert_eq!((def.line, def.text.as_str()), (2, "#DIMS パラメータ強化"));
    assert!(def.file.ends_with("vars.ERH"));
    assert_eq!(conflict.identifiers[1].kind, Kind::UserFunction);
    assert_eq!(conflict.identifiers[1].definition.as_ref().unwrap().text, "@パラメータ強化");
    assert_eq!(conflict.quick_fixes.len(), 2);
    assert!(conflict.quick_fixes.iter().all(|fix| fix.kind == Fix::ShowDefinition && fix.edit.is_none()));
    assert!(conflict.quick_fixes[0].label.ends_with("test.erb:15"));
    assert!(conflict.quick_fixes[1].label.ends_with("vars.ERH:2"));

    assert_eq!(analyze("その他の警告", 1).category, Category::Other);
    assert!(session.read_game_source_file("../outside.txt").is_none());
    assert!(session.read_game_source_file("erb\\..\\game.txt").is_none());
    assert!(session.read_game_source_file("csv/GAMEBASE.CSV").is_some());
    assert!(session.read_game_source_file("unknown.json").is_none());
    let missing = session.analyze_diagnostic("error", "式が異常です", Some(&ScriptPosition::new("missing.erb", 13)));
    assert_eq!(missing.category, Category::ExpressionError);
    assert_eq!(missing.line, Some(13));
    assert!(missing.resolved_file.is_none());
    assert!(missing.function.is_none());
    assert_eq!(AppSession::new().analyze_diagnostic("info", "", None), Default::default());
}

#[test]
fn diagnostic_excerpt_bounds_keep_the_diagnostic_line() {
    use emuera_core::ScriptPosition;

    let filler = format!(";{}\n", "行".repeat(90)).repeat(150);
    let script = format!("WAIT\n@LONG\n{filler}RESULT = 42\n{filler}@NEXT\nRETURN");
    let game = fixture(&script);
    let mut session = AppSession::new();
    assert_loaded(&session.load_game(game.0.clone(), None, false));
    let pos = ScriptPosition::new("test.erb", 154);
    let analysis = session.analyze_diagnostic("error", "式が異常です", Some(&pos));
    let excerpt = analysis.function.as_ref().unwrap();
    assert_eq!((excerpt.start_line, excerpt.end_line), (3, 304));
    assert!(excerpt.text.lines().count() <= 120);
    assert!(excerpt.text.chars().count() <= 6000);
    assert!(excerpt.text.contains("154: RESULT = 42"));
    assert!(!excerpt.text.contains("@NEXT"));
    assert!(analysis.format_for_llm().chars().count() <= 8000);
}

#[test]
fn diagnostic_analysis_unclosed_form_and_printform_tokens() {
    use emuera_core::ScriptPosition;
    use emuera_tauri::diag_analysis::{DiagnosticCategory as Category, IdentifierKind as Kind, QuickFixKind as Fix};

    let filler = format!("\tPRINTFORML {}\n", "あ".repeat(60)).repeat(75);
    let script = format!(
        "WAIT\n@KOJO_LONG\n#DIMS NAMES, 4\n{filler}\tPRINTFORML ぎゅぶぎゅぶと音を立て、根元まで吸い込むように飲み込まれていく%男の逸物。\n\tPRINTFORMW %CALLNAME:TAREGT%は%CALLNAME:PLAYER%に奉仕している\n\tRESULT = FINDELEMENT(NAMES, \"x\", 0, 1, 2, 3)\n{filler}RETURN"
    );
    let game = fixture(&script);
    let mut session = AppSession::new();
    assert_loaded(&session.load_game(game.0.clone(), None, false));

    let unclosed = session.analyze_diagnostic(
        "error",
        "'%'が使われましたが対応する'%'が見つかりません",
        Some(&ScriptPosition::new("test.erb", 80)),
    );
    assert_eq!(unclosed.category, Category::ExpressionError);
    assert!(unclosed.identifiers.iter().any(|i| i.name == "PRINTFORML" && i.kind == Kind::BuiltinInstruction));
    assert!(!unclosed.identifiers.iter().any(|i| i.name.contains("ぎゅぶ") || i.name.contains("男の逸物")));
    assert_eq!(unclosed.quick_fixes.len(), 2);
    assert!(unclosed.quick_fixes.iter().all(|f| f.kind == Fix::Syntax));
    assert_eq!(
        unclosed.quick_fixes[0].edit.as_ref().unwrap().replacement,
        "\tPRINTFORML ぎゅぶぎゅぶと音を立て、根元まで吸い込むように飲み込まれていく男の逸物。"
    );
    assert_eq!(
        unclosed.quick_fixes[1].edit.as_ref().unwrap().replacement,
        "\tPRINTFORML ぎゅぶぎゅぶと音を立て、根元まで吸い込むように飲み込まれていく\\%男の逸物。"
    );
    let llm = unclosed.format_for_llm();
    assert!(llm.contains("Diagnostic line"));
    assert!(llm.contains("80: \tPRINTFORML ぎゅぶぎゅぶと音を立て、根元まで吸い込むように飲み込まれていく%男の逸物。"));
    assert!(llm.contains("Static analysis hints / quick fixes:"));
    assert!(emuera_llm::estimate_tokens(&llm) <= 2_600, "tokens={}", emuera_llm::estimate_tokens(&llm));

    let typo = session.analyze_diagnostic(
        "error",
        "Identifier not found: \"TAREGT\"は解釈できない識別子です",
        Some(&ScriptPosition::new("test.erb", 81)),
    );
    assert_eq!(typo.category, Category::UnknownIdentifier);
    assert_eq!(typo.identifiers[0].name, "TAREGT");
    assert_eq!(typo.identifiers[0].candidates[0], "TARGET");
    assert!(typo.identifiers.iter().any(|i| i.name == "CALLNAME" && i.kind == Kind::BuiltinVariable));
    assert!(!typo.identifiers.iter().any(|i| i.name.contains("奉仕")));
    assert_eq!(typo.quick_fixes[0].kind, Fix::Rename);
    assert_eq!(
        typo.quick_fixes[0].edit.as_ref().unwrap().replacement,
        "\tPRINTFORMW %CALLNAME:TARGET%は%CALLNAME:PLAYER%に奉仕している"
    );

    let str_find = session.analyze_diagnostic(
        "error",
        "FINDELEMENT関数の引数が多すぎます",
        Some(&ScriptPosition::new("test.erb", 82)),
    );
    assert!(str_find.signature.unwrap().summary.contains("NAMES は文字列配列のため最大5引数"));
}

fn assert_loaded(snapshot: &SessionSnapshot) {
    assert!(snapshot.loaded && snapshot.error.is_none(), "{:?}\n{:?}", snapshot.error, snapshot.warnings);
}

#[test]
fn startup_and_failed_load() {
    let args = StartupArgs::parse(["emuera", "--unknown", "-debug", "--save-dir", "s"].map(OsString::from));
    assert_eq!(args.game_dir, None);
    assert_eq!(args.save_dir, Some(PathBuf::from("s")));
    assert!(args.debug_mode);
    let mut app = AppSession::from_startup(args);
    assert!(!app.get_session_state().loaded);
    let dir = TempDir::new();
    let failed = app.load_game(dir.0.clone(), None, false);
    assert!(!failed.loaded);
    assert!(failed.error.as_deref().unwrap().contains("csv folder"));
}

#[test]
fn text_input_and_system_command_gating() {
    let game = fixture("INPUTS\nPRINTFORML literal=%RESULTS%\nINPUT\nPRINTFORML int=%TOSTR(RESULT)%\nWAIT");
    game.write("emuera.config", "UseDebugCommand:YES\n");
    let save = TempDir::new();
    let mut app = AppSession::new();
    let initial = app.load_game(game.0.clone(), Some(save.0.clone()), false);
    assert_loaded(&initial);
    assert_eq!(initial.pending_input.as_ref().unwrap().input_type, InputType::StrValue);
    // H4: @debug runs when UseDebugCommand is enabled, preserves pending_input
    let debug = app.submit_text_input("@1+2".into(), false, false);
    assert_eq!(debug.pending_input, initial.pending_input);
    assert!(debug.error.is_none(), "{:?}", debug.error);
    assert!(app.get_plain_log().contains('3'));
    // v20 literal '@' passes through cleanly at StrValue
    let literal = app.submit_text_input("@".into(), false, false);
    assert_eq!(literal.pending_input.as_ref().unwrap().input_type, InputType::IntValue);
    assert!(app.get_plain_log().contains("literal=@"));
    // Literal '@' at IntValue is rejected as invalid int (NOT treated as empty system cmd)
    let bad_at = app.submit_text_input("@".into(), false, false);
    assert!(bad_at.rejected);
    // @1+2 clicked by mouse (by_mouse=true) must NOT invoke debug command
    let clicked_at = app.submit_text_input("@1+2".into(), false, true);
    assert!(clicked_at.rejected);
    assert!(app.submit_text_input("x".into(), false, false).rejected);
    let saved = app.output_log(false).unwrap().saved_path;
    assert_eq!(saved.parent(), Some(save.0.as_path()));
    assert_eq!(saved.file_name().unwrap().len(), 19);
    // Move to WAIT then invoke built-in @OUTPUTLOG & @QUIT even when UseDebugCommand=false
    let _ = app.submit_text_input("42".into(), false, false);
    assert!(app.get_plain_log().contains("int=42"));
    let mut cfg = app.get_config().config;
    cfg.use_debug_command = false;
    app.save_config(cfg, false).unwrap();
    let blocked = app.submit_text_input("@1+2".into(), false, false);
    assert!(blocked.error.is_some());
    let outlog = app.submit_text_input("@OUTPUTLOG".into(), false, false);
    assert!(outlog.error.is_none(), "{:?}", outlog.error);
    assert!(save.0.join("emuera.log").is_file());
    assert!(app.submit_text_input("@QUIT".into(), false, false).quit);
}

#[test]
fn macro_multi_input_and_expansion() {
    let game = fixture("INPUT\nLOCAL = RESULT\nINPUT\nLOCAL += RESULT * 10\nINPUT\nPRINTFORML sum={LOCAL + RESULT * 100}\nWAIT\nQUIT");
    let mut app = AppSession::new();
    assert_loaded(&app.load_game(game.0.clone(), None, false));
    let b = app.submit_text_input("1\\n(2\\n)*2".into(), false, false);
    assert!(b.error.is_none(), "{:?}", b.error);
    assert!(b.quit);
    assert!(app.get_plain_log().contains("sum=221"));
}

#[test]
fn fixed_config_save_dir_isolation_and_reloading_scripts() {
    let game = fixture("PRINTL old script\nWAIT");
    game.write("csv/_fixed.config", "WindowX:801\n");
    let save = TempDir::new();
    let mut app = AppSession::new();
    assert_loaded(&app.load_game(game.0.clone(), Some(save.0.clone()), false));
    let state = app.get_config();
    assert_eq!(state.fixed_keys, ["WindowX"]);
    let mut config = state.config;
    config.window_x = 999;
    config.font_size = 22;
    let applied = app.save_config(config, false).unwrap();
    assert_eq!(applied.window_x, 801);
    assert_eq!(applied.font_size, 22);
    // M2: config saved into save_dir, leaving read-only game_dir untouched
    assert!(save.0.join("emuera.config").is_file());
    assert!(!game.0.join("emuera.config").exists());
    game.write("csv/_fixed.config", "");
    game.write("erb/test.erb", "@SYSTEM_TITLE\nPRINTL new script\nWAIT\n");
    let rebooted = app.reboot_game();
    assert_loaded(&rebooted);
    assert!(app.get_config().fixed_keys.is_empty());
    assert!(app.get_plain_log().contains("new script"));
    game.write("erb/test.erb", "@SYSTEM_TITLE\nPRINTL reloaded\nWAIT\n");
    assert_loaded(&app.reload_erb());
    assert!(app.get_plain_log().contains("reloaded"));
}

#[test]
fn protocol_asset_version_and_cbg_serde_contract() {
    // M10: plain text steps keep asset_version steady; GCREATE/SPRITECREATE/GOTO TITLE change it
    let game = fixture("PRINTL step1\nWAIT\nPRINTL step2\nWAIT\nGCREATE(1,2,2)\nSPRITECREATE(\"猫\",1)\nWAIT");
    let mut app = AppSession::new();
    let s0 = app.load_game(game.0.clone(), None, false);
    assert_loaded(&s0);
    let b_plain = app.submit_text_input("".into(), false, false);
    assert_eq!(b_plain.asset_version, s0.asset_version);
    let b1 = app.submit_text_input("".into(), false, false);
    assert_eq!(b1.asset_version, s0.asset_version + 2);
    for path in ["/sprite/%E7%8C%AB?t=1&v=1", "/graphics/1?v=1"] {
        let response = handle_emuera_asset_request(&mut app, path, 1);
        assert_eq!(response.status, 200, "{path}");
        assert_eq!(response.content_type, "image/png");
        assert_eq!(response.cache_control, "no-store");
        assert!(response.body.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
    for path in ["/sprite/%FF", "/sprite/%", "/sprite/../erb/test.erb", "/sprite/..%2Ferb%2Ftest.erb", "/graphics/abc", "/erb/test.erb"] {
        assert_eq!(handle_emuera_asset_request(&mut app, path, 1).status, 404);
    }
    assert_loaded(&app.goto_title());
    assert_eq!(handle_emuera_asset_request(&mut app, "/graphics/1", 1).status, 404);
    app.submit_text_input("".into(), false, false);
    assert_loaded(&app.reboot_game());
    assert_eq!(handle_emuera_asset_request(&mut app, "/graphics/1", 1).status, 404);

    // C1 contract check: serialize real CbgViewSnapshot types
    let cbg = CbgViewSnapshot {
        layers: vec![
            CbgLayerView {
                kind: CbgLayerKind::Sprite { name: "N".into(), button_name: Some("H".into()) },
                x: 1, y: 2, dest_base_pos: (3, 4), zdepth: 5,
                is_button: true, button_value: 7, tooltip: Some("tip".into()), width: 10, height: 20,
            },
            CbgLayerView {
                kind: CbgLayerKind::Graphics { id: 3 },
                x: 0, y: 0, dest_base_pos: (0, 0), zdepth: -1,
                is_button: false, button_value: -1, tooltip: None, width: 8, height: 8,
            },
        ],
        has_button_map: true,
    };
    let json = serde_json::to_value(&cbg).unwrap();
    assert_eq!(json["layers"][0]["kind"]["Sprite"]["name"], "N");
    assert_eq!(json["layers"][0]["kind"]["Sprite"]["button_name"], "H");
    assert_eq!(json["layers"][1]["kind"]["Graphics"]["id"], 3);
}

#[test]
fn macros_debug_and_watch_persistence() {
    let game = fixture("WAIT");
    let save = TempDir::new();
    let mut app = AppSession::new();
    assert_loaded(&app.load_game(game.0.clone(), Some(save.0.clone()), true));
    assert_eq!(app.set_macro(2, 4, "入力").unwrap().macros[2][4], "入力");
    assert!(save.0.join("macro.txt").is_file());
    assert!(!game.0.join("macro.txt").exists());
    assert_loaded(&app.reboot_game());
    assert_eq!(app.get_macros().macros[2][4], "入力");
    let exprs = vec!["1+2".into(), "3+4".into()];
    app.save_watch_list(&exprs).unwrap();
    let raw_watch = fs::read(save.0.join("debug/watchlist.csv")).unwrap();
    assert!(raw_watch.ends_with(b"\r\n"));
    assert_eq!(app.load_watch_list().unwrap(), exprs);
    let state = app.get_debug_state(exprs);
    assert!(state.enabled);
    assert_eq!(state.watches[0].value, "3");
    let result = app.run_debug_command("1+2", true);
    assert!(result.ok, "{:?}", result.message);
    assert!(result.debug_console_log.contains('3'));
}

#[test]
fn host_input_origin_and_primitive_response() {
    let game = fixture(
        "GCREATE(2, 50, 50)\n\
         GCLEAR(2, 0xFF00007B)\n\
         CBGSETBMAPG(2)\n\
         INPUTMOUSEKEY\n\
         PRINTFORML {RESULT:0}/{RESULT:1}/{RESULT:2}/{RESULT:3}/{RESULT:4}\n\
         INPUTMOUSEKEY\n\
         PRINTFORML {RESULT:0}/{RESULT:1}/{RESULT:2}/{RESULT:3}/{RESULT:4}\n\
         QUIT"
    );
    let mut app = AppSession::new();
    let snapshot = app.load_game(game.0.clone(), None, false);
    assert_loaded(&snapshot);
    assert_eq!(snapshot.pending_input.unwrap().input_type, InputType::PrimitiveMouseKey);
    // Bottom-left inside client height 321: top-left (12, 300) -> MOUSEY = 300 - 321 = -21, live hit test on bmap bottom-left = 0x7B (123)
    let host = app.update_host_input(HostInput {
        mouse_x: Some(12), mouse_y: Some(300), client_width: Some(640), client_height: Some(321), is_active: Some(true),
        vk: Some(65), key_down: Some(true), mes_skip: Some(false), ..Default::default()
    });
    assert_eq!(host.cbg_hit, 0x7B);
    let p = app.process_mut().unwrap();
    assert_eq!((p.console().mouse_x(), p.console().mouse_y()), (12, -21));
    assert!(p.console().is_active());
    assert_ne!(p.console().get_key(65), 0);
    // H1: mouse down -> kind=1, WinForms Left=0x100000, x=12, y=300-321=-21, live cbg_hit=123
    let mouse_batch = app.submit_primitive_input(1, 0x10_0000, None, Some(12), Some(300), None, None);
    assert!(mouse_batch.error.is_none(), "{:?}", mouse_batch.error);
    assert!(app.get_plain_log().contains("1/1048576/12/-21/123"));
    // H1: key down -> kind=3, vk=65, keydata=65 | Shift(0x10000) = 65601
    let key_batch = app.submit_primitive_input(3, 65, Some(0x1_0000), None, None, None, None);
    assert!(key_batch.quit, "{:?}", key_batch.error);
    assert!(app.get_plain_log().contains("3/65/65601/0/0"));
}

#[test]
fn primitive_mouse_forwards_button_values_for_ee_and_vvii() {
    for (vvii_setting, expected_col) in [(false, 0usize), (true, 5usize)] {
        let game = fixture(
            "RESULTS:0 = keep\n\
             RESULTS:5 = stale\n\
             INPUTMOUSEKEY\n\
             PRINTFORML STR:{RESULT:5}/%RESULTS:0%/%RESULTS:5%\n\
             INPUTMOUSEKEY\n\
             PRINTFORML INT:{RESULT:5}/%RESULTS:0%/%RESULTS:5%\n\
             QUIT",
        );
        if vvii_setting {
            fs::write(game.0.join("setting.json"), r#"{"FontAntialias":1}"#).unwrap();
        }
        let mut app = AppSession::new();
        let snapshot = app.load_game(game.0.clone(), None, false);
        assert_loaded(&snapshot);
        assert_eq!(snapshot.pending_input.unwrap().input_type, InputType::PrimitiveMouseKey);

        let str_batch = app.submit_primitive_input(1, 0x10_0000, None, Some(5), Some(5), None, Some("POPUP".into()));
        assert!(str_batch.error.is_none(), "{:?}", str_batch.error);
        let int_batch = app.submit_primitive_input(1, 0x10_0000, None, Some(5), Some(5), Some(77), None);
        assert!(int_batch.quit, "{:?}", int_batch.error);

        let log = app.get_plain_log();
        if expected_col == 5 {
            assert!(log.contains("STR:0/keep/POPUP"), "{log}");
            assert!(log.contains("INT:77/keep/"), "{log}");
            assert!(!log.contains("INT:77/keep/POPUP"), "{log}");
        } else {
            assert!(log.contains("STR:0/POPUP/stale"), "{log}");
            assert!(log.contains("INT:77/POPUP/stale"), "{log}");
        }
    }
}

#[cfg(windows)]
#[test]
fn real_game_read_only_title_smoke() {
    let game = PathBuf::from(r"E:\AI_temp\Emuera1824+v24\era紅魔館protoNTR");
    // A local game, absent on CI runners: skip like the other real-variant tests.
    if !game.is_dir() {
        eprintln!("skipping real variant: {} is missing", game.display());
        return;
    }
    let saves = TempDir::new();
    let mut app = AppSession::new();
    let snapshot = app.load_game(game, Some(saves.0.clone()), false);
    assert_loaded(&snapshot);
    assert_eq!(snapshot.pending_input.unwrap().input_type, InputType::IntButton);
    assert!(app.get_plain_log().contains("[0] 最初からはじめる"));
}

#[test]
fn llm_demo_loads_and_reaches_shop_menu() {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/llm-demo");
    let saves = TempDir::new();
    let mut app = AppSession::new();
    let snapshot = app.load_game(game, Some(saves.0.clone()), false);
    assert_loaded(&snapshot);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert_eq!(snapshot.pending_input.unwrap().input_type, InputType::IntButton);
    assert!(app.get_plain_log().contains("喫茶ひだまり"));
    let opening = app.submit_text_input("0".into(), false, false);
    assert!(opening.error.is_none() && opening.warnings.is_empty(), "{:?} {:?}", opening.error, opening.warnings);
    let shop = app.submit_text_input(String::new(), false, false);
    assert!(shop.error.is_none() && shop.warnings.is_empty(), "{:?} {:?}", shop.error, shop.warnings);
    let log = app.get_plain_log();
    assert!(log.contains("[100] 話す相手を変える") && log.contains("日向灯"), "{log}");
}

#[test]
fn timeout_only_resumes_the_matching_request() {
    let game = fixture("INPUTMOUSEKEY 1000\nPRINTFORML {RESULT:0}\nQUIT");
    let mut app = AppSession::new();
    let snapshot = app.load_game(game.0.clone(), None, false);
    assert_loaded(&snapshot);
    let pending = snapshot.pending_input.unwrap();
    let stale = app.submit_timeout(pending.id + 1);
    assert!(stale.rejected);
    assert_eq!(stale.pending_input, Some(pending.clone()));
    assert!(app.submit_timeout(pending.id).quit);
    assert!(app.get_plain_log().contains('4'));
}

#[test]
fn default_config_without_emuera_config_sets_window_geometry_and_clears_stale_client_size() {
    let game = fixture("WAIT");
    fs::write(
        game.0.join("csv/_default.config"),
        "ウィンドウ幅:940\r\nウィンドウ高さ:620\r\nフォントサイズ:17\r\n一行の高さ:17\r\n起動時のウィンドウ位置を指定する:YES\r\nウィンドウ位置X:120\r\nウィンドウ位置Y:80\r\nウィンドウの高さを可変にする:NO\r\nメニューを使用する:YES\r\n",
    )
    .unwrap();
    let mut app = AppSession::new();
    app.update_host_input(HostInput {
        client_width: Some(800),
        client_height: Some(600),
        ..Default::default()
    });
    let snap = app.load_game(game.0.clone(), None, false);
    assert_loaded(&snap);
    assert_eq!(snap.window_x, 940);
    assert_eq!(snap.window_y, 620);
    assert_eq!(snap.font_size, 17);
    assert_eq!(snap.line_height, 17);
    assert!(snap.set_window_pos);
    assert_eq!(snap.window_pos_x, 120);
    assert_eq!(snap.window_pos_y, 80);
    assert!(!snap.sizable_window);
    assert_eq!(
        app.window_geometry(),
        Some(emuera_tauri::session::WindowGeometry {
            title: "Emuera".into(),
            inner_width: 957,
            // 620 + (input bar 46 - line height 17) + stage vertical padding 16; the native menu bar is non-client.
            inner_height: 665,
            sizable_window: false,
            set_window_pos: true,
            window_pos_x: 120,
            window_pos_y: 80,
            window_maximized: false,
        })
    );
    let cfg = app.get_config().config;
    assert_eq!(app.process_mut().unwrap().console().client_width(&cfg), 940);
}

#[test]
fn config_state_carries_defaults_and_batches_do_not_resend_snapshot_warnings() {
    let game = fixture("WAIT");
    let mut app = AppSession::new();
    let snap = app.load_game(game.0.clone(), None, false);
    assert_loaded(&snap);
    let state = app.get_config();
    assert_eq!(
        serde_json::to_value(&state.defaults).unwrap(),
        serde_json::to_value(emuera_core::Config::default()).unwrap()
    );
    let _ = app.get_session_state();
    assert!(app.continue_run().warnings.is_empty(), "warnings already in the snapshot are not sent again");
}

#[test]
fn player_context_only_includes_buttons_from_current_wait() {
    let game = fixture("PRINTBUTTON \"古い選択肢\", 1\nINPUT\nPRINTBUTTON \"現在の選択肢\", 2\nINPUT");
    let mut session = AppSession::new();
    assert_loaded(&session.load_game(game.0.clone(), None, false));
    let before = session.snapshot_player_context(20, 1000);
    assert_eq!(before.buttons.iter().map(|button| button.value.as_str()).collect::<Vec<_>>(), ["1"]);
    let after_input = session.submit_text_input("1".into(), false, false);
    assert!(after_input.pending_input.is_some());
    let after = session.snapshot_player_context(20, 1000);
    assert!(after.plain_tail.contains("古い選択肢"));
    assert_eq!(after.buttons.iter().map(|button| button.value.as_str()).collect::<Vec<_>>(), ["2"]);
}

#[test]
fn ai_snapshots_and_readonly_debug_validation() {
    use emuera_core::ScriptPosition;
    use emuera_tauri::session::validate_readonly_debug_expr;

    let root = TempDir::new();
    fs::create_dir_all(root.0.join("game/erb")).unwrap();
    fs::create_dir(root.0.join("game/csv")).unwrap();
    root.write("secret.txt", "private");
    root.write("game/secret.json", "private");
    root.write("game/notes.TXT", "visible");
    root.write("game/erb/test.erh", "#DEFINE WATCH_MACRO FLAG:0");
    root.write("game/erb/test.erb", "@SYSTEM_TITLE\nPRINTL visible\nINPUT\nQUIT\n@WATCH_METHOD\n#FUNCTION\nRETURNF 1");
    let mut session = AppSession::new();
    assert_loaded(&session.load_game(root.0.join("game"), None, true));
    let epoch = session.session_epoch();
    let snapshot = session.snapshot_diagnostic_context(Some(&ScriptPosition::new("test.erb", 2)), 1);
    assert_eq!(snapshot.source_excerpt, "1: @SYSTEM_TITLE\n2: PRINTL visible\n3: INPUT");
    assert_eq!(snapshot.epoch, epoch);
    let rejected = session.snapshot_diagnostic_context(Some(&ScriptPosition::new("../secret.txt", 1)), 1);
    assert!(rejected.resolved_file.is_none() && rejected.source_excerpt.is_empty());
    assert!(session.snapshot_diagnostic_context(Some(&ScriptPosition::new("secret.json", 1)), 0).resolved_file.is_none());
    assert_eq!(session.snapshot_diagnostic_context(Some(&ScriptPosition::new("notes.TXT", 1)), 0).source_excerpt, "1: visible");
    assert!(session.snapshot_player_context(2, 3).plain_tail.chars().count() <= 3);
    let turn = session.snapshot_turn_delta(0);
    assert!(turn.new_lines_text.contains("visible"));
    assert_eq!(session.snapshot_turn_delta(usize::MAX).since_line, turn.total_lines);
    let expressions = ["FLAG:0 == 0", "FLAG:0 = 1", "LOCAL++", "MONEY += 10", ";", "RAND:100",
        "WATCH_MACRO + 1", "WATCH_METHOD", "WATCH_METHOD()"]
        .map(str::to_owned);
    assert!(validate_readonly_debug_expr(&expressions[0]).is_ok());
    assert!(validate_readonly_debug_expr(r#""a=b" == "a=b""#).is_ok());
    let results = session.dry_run_debug_expressions(&expressions);
    assert!(results[0].safe && results[0].ok, "{results:?}");
    assert_eq!(results[0].value_or_error, "1");
    assert!(results[1..].iter().all(|result| !result.safe && !result.ok));
    assert_eq!(session.session_epoch(), epoch);
    session.continue_run();
    assert_eq!(session.session_epoch(), epoch);
    session.submit_text_input("0".into(), false, false);
    assert!(session.session_epoch() > epoch);
}

mod ai_http {
    use super::*;
    use emuera_llm::{LlmConfig, RemotePolicy};
    use emuera_tauri::{
        ai::{AiHub, AiRequest, RemoteApproval},
        commands::{BookmarkRequest, SessionHost, update_bookmark},
        sidecar,
    };
    use serde_json::{Value, json};
    use std::{sync::Mutex, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::oneshot,
        time::timeout,
    };

    async fn mock() -> (TcpListener, LlmConfig) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = LlmConfig {
            enabled: true, base_url: format!("http://{}", listener.local_addr().unwrap()),
            model: "mock".into(), timeout_secs: 3, ..Default::default()
        };
        (listener, config)
    }

    async fn receive(listener: &TcpListener) -> (TcpStream, Value) {
        timeout(Duration::from_secs(5), async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(socket.read_u8().await.unwrap());
            }
            let headers = String::from_utf8(headers).unwrap();
            let length = headers.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case("content-length").then(|| value.trim().parse().unwrap())
            }).unwrap();
            let mut bytes = vec![0; length];
            socket.read_exact(&mut bytes).await.unwrap();
            (socket, serde_json::from_slice(&bytes).unwrap())
        }).await.unwrap()
    }

    async fn reply(mut socket: TcpStream, content_type: &str, body: &str) {
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        socket.write_all(response.as_bytes()).await.unwrap();
    }

    async fn stream_reply(socket: TcpStream, content: &str) {
        let chunk = json!({"model":"mock", "choices":[{"delta":{"content":content,"reasoning_content":"why"}}]});
        reply(socket, "text/event-stream", &format!("data: {chunk}\n\ndata: [DONE]\n\n")).await;
    }


    fn script_host(script: &str) -> (TempDir, SessionHost, SessionSnapshot) {
        let game = fixture(script);
        game.write("erb/llm.erh", "#LLM_ENABLE\n");
        let host = SessionHost::new(StartupArgs::default());
        let dir = game.0.clone();
        let snapshot = host.call(move |session| {
            session.set_llm_enabled(true);
            Ok(session.load_game(dir, None, false))
        }).unwrap();
        assert_loaded(&snapshot);
        (game, host, snapshot)
    }

    async fn chat_reply(socket: TcpStream, content: &str) {
        let body = json!({"model":"mock", "choices":[{"message":{"content":content}}]});
        reply(socket, "application/json", &body.to_string()).await;
    }

    #[tokio::test]
    async fn script_chat_and_json_resume_with_profile_and_repair() {
        let (_game, host, snapshot) = script_host(r#"
PRINTFORML ready={LLM_READY()}
LLM_CHAT "こんにちは", "指示", 42, "script"
PRINTFORML chat={RESULT}:%RESULTS%
LLM_JSON "pick", "score:int(0..10);text:str(2)"
PRINTFORML json={RESULT}:{LLM_JSON_INT("score")}:%LLM_JSON_STR("text")%
WAIT"#);
        let hub = AiHub::default();
        let (listener, mut config) = mock().await;
        config.profiles.entry("script".into()).or_default().model = Some("profile-model".into());
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            assert_eq!(body["model"], "profile-model");
            assert_eq!(body["messages"][0]["content"], "指示");
            assert_eq!(body["messages"][1]["content"], "こんにちは");
            assert_eq!(body["max_tokens"], 42);
            chat_reply(socket, "お返事").await;
            let (socket, body) = receive(&listener).await;
            assert_eq!(body["response_format"]["json_schema"]["strict"], true);
            assert_eq!(body["response_format"]["json_schema"]["schema"]["additionalProperties"], false);
            chat_reply(socket, r#"{"score":"wrong","text":"長い"}"#).await;
            let (socket, body) = receive(&listener).await;
            assert_eq!(body["messages"][1]["role"], "assistant");
            assert!(body["messages"][2]["content"].as_str().unwrap().contains("score"));
            chat_reply(socket, r#"{"score":99,"text":"長い文章"}"#).await;
        });
        let pending = snapshot.pending_async.unwrap();
        assert_eq!(pending.kind, "chat");
        assert_eq!(pending.prompt_preview, "こんにちは");
        let batch = resolve_script(&host, &hub, config.clone(), pending.request_id, None)
            .await.data.unwrap();
        let pending = batch.pending_async.unwrap();
        assert_eq!(pending.kind, "json");
        let batch = resolve_script(&host, &hub, config, pending.request_id, None).await.data.unwrap();
        assert!(batch.pending_input.is_some() && batch.error.is_none());
        let log = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log.contains("ready=1") && log.contains("chat=0:お返事") && log.contains("json=0:10:長い"), "{log}");
        server.await.unwrap();
    }

    async fn resolve_script(
        host: &SessionHost, hub: &AiHub, config: LlmConfig, id: u64, allow_remote: Option<bool>,
    ) -> emuera_tauri::ai::AiCallOutcome<emuera_tauri::session::StepBatch> {
        emuera_tauri::commands::resolve_async_llm_with_config(host, hub, Ok(config), id, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: None }, |_| {})
            .await.unwrap()
    }

    #[tokio::test]
    async fn script_confirmation_and_blocking_leave_no_network_request() {
        let (_game, host, snapshot) = script_host(r#"
LLM_CHAT "confirm"
PRINTFORML first={RESULT}:%LLM_LAST_ERROR()%
LLM_CHAT "block"
PRINTFORML second={RESULT}
WAIT"#);
        let hub = AiHub::default();
        let mut config = LlmConfig {
            enabled: true, model: "mock".into(), base_url: "https://example.invalid/v1".into(),
            remote_policy: RemotePolicy::ConfirmRemote, ..Default::default()
        };
        let id = snapshot.pending_async.unwrap().request_id;
        let needed = resolve_script(&host, &hub, config.clone(), id, None).await;
        assert!(needed.needs_confirmation.unwrap().preview.contains("confirm"));
        assert!(needed.data.is_none());
        let batch = emuera_tauri::commands::cancel_async_llm_with_host(&host, &hub, id, Some("declined".into())).unwrap();
        let id = batch.pending_async.unwrap().request_id;
        config.remote_policy = RemotePolicy::LocalOnly;
        let blocked = resolve_script(&host, &hub, config, id, Some(true)).await;
        assert!(blocked.blocked_remote);
        assert!(blocked.data.unwrap().pending_input.is_some());
        let log = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log.contains("first=5:declined") && log.contains("second=5"), "{log}");
    }

    #[tokio::test]
    async fn script_confirmation_previews_and_sends_bounded_fields() {
        let (_game, host, snapshot) = script_host("LLM_JSON \"日本語の依頼\", \"count:int(1..3)\"\nWAIT");
        let hub = AiHub::default();
        let (listener, mut config) = mock().await;
        config.base_url = format!("http://localhost.:{}", listener.local_addr().unwrap().port());
        config.remote_policy = RemotePolicy::ConfirmRemote;
        config.system_prompt = format!("{}SYSTEM_TAIL_SENTINEL", "日".repeat(5000));
        let id = snapshot.pending_async.unwrap().request_id;
        let prompt = resolve_script(&host, &hub, config.clone(), id, Some(true)).await
            .needs_confirmation.unwrap();
        assert!(prompt.preview.contains("日本語の依頼") && prompt.preview.contains("count:int(1..3)"));
        assert!(prompt.preview.contains("(truncated)") && emuera_llm::estimate_tokens(&prompt.preview) <= 1024);
        let server = tokio::spawn(async move {
            let (socket, payload) = receive(&listener).await;
            let system = payload["messages"][0]["content"].as_str().unwrap();
            let system_tokens = emuera_llm::estimate_tokens(system);
            assert!(system_tokens > 1024 && system_tokens <= 2048 && !system.contains("SYSTEM_TAIL_SENTINEL"));
            assert_eq!(payload["messages"][1]["content"], "日本語の依頼");
            assert_eq!(payload["response_format"]["json_schema"]["schema"]["properties"]["count"]["maximum"], 3);
            chat_reply(socket, r#"{"count":2}"#).await;
        });
        let approved = RemoteApproval { allow_remote: true, confirm_token: prompt.confirm_token.as_deref() };
        let outcome = emuera_tauri::commands::resolve_async_llm_with_config(
            &host, &hub, Ok(config), id, approved, |_| {},
        ).await.unwrap();
        assert!(outcome.ok && outcome.data.unwrap().pending_input.is_some());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn script_disabled_returns_before_remote_confirmation() {
        let (_game, host, snapshot) = script_host("LLM_CHAT \"prompt\"\nPRINTFORML {RESULT}:%LLM_LAST_ERROR()%\nWAIT");
        let config = LlmConfig { enabled: false, model: "mock".into(),
            base_url: "https://example.invalid/v1".into(), remote_policy: RemotePolicy::ConfirmRemote,
            ..LlmConfig::default() };
        let outcome = resolve_script(&host, &AiHub::default(), config, snapshot.pending_async.unwrap().request_id, None).await;
        assert!(outcome.needs_confirmation.is_none() && outcome.data.unwrap().pending_input.is_some());
        assert!(host.call(|session| Ok(session.get_plain_log())).unwrap().contains("1:LLM is disabled"));
    }

    #[tokio::test]
    async fn script_http_is_cancellable_while_session_worker_is_free() {
        let (_game, host, snapshot) = script_host(r#"
LLM_CHAT "slow"
PRINTFORML status={RESULT}:%LLM_LAST_ERROR()%
WAIT"#);
        let hub = AiHub::default();
        let id = snapshot.pending_async.unwrap().request_id;
        let (listener, config) = mock().await;
        let (accepted, request_received) = oneshot::channel();
        let (finished, hold_socket) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (_socket, _) = receive(&listener).await;
            accepted.send(()).unwrap();
            hold_socket.await.unwrap();
        });
        let inference = resolve_script(&host, &hub, config, id, None);
        let probe = async {
            request_received.await.unwrap();
            let (send, recv) = oneshot::channel();
            host.call_async(|session| Ok(session.get_session_state()), move |result| { assert!(send.send(result).is_ok()); });
            let state = timeout(Duration::from_secs(1), recv).await.unwrap().unwrap().unwrap();
            assert_eq!(state.pending_async.unwrap().request_id, id);
            let batch = emuera_tauri::commands::cancel_async_llm_with_host(&host, &hub, id, Some("user_cancel".into())).unwrap();
            assert!(batch.pending_async.is_none() && batch.pending_input.is_some());
        };
        let (outcome, ()) = tokio::join!(inference, probe);
        assert!(outcome.cancelled && outcome.data.is_none());
        assert!(!hub.cancel(&format!("async-{id}")));
        let log = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log.contains("status=3:user_cancel"), "{log}");
        finished.send(()).unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn script_stream_emits_live_chunk_and_commits_once() {
        let (_game, host, snapshot) = script_host("LLM_STREAM \"story\"\nWAIT");
        let hub = AiHub::default();
        let pending = snapshot.pending_async.unwrap();
        assert!(pending.stream);
        let (listener, config) = mock().await;
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            assert_eq!(body["stream"], true);
            stream_reply(socket, "続き").await;
        });
        let chunks = std::sync::Arc::new(Mutex::new(Vec::new()));
        let captured = chunks.clone();
        let outcome = emuera_tauri::commands::resolve_async_llm_with_config(
            &host, &hub, Ok(config), pending.request_id, RemoteApproval::default(),
            move |event| captured.lock().unwrap().push(event),
        ).await.unwrap();
        assert!(outcome.data.unwrap().pending_input.is_some());
        let chunks = chunks.lock().unwrap().clone();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].request_id, pending.request_id);
        assert_eq!(chunks[0].epoch, snapshot.epoch);
        assert_eq!(chunks[0].delta_content, "続き");
        let log = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert_eq!(log.matches("続き").count(), 1, "{log}");
        server.await.unwrap();
    }


    #[tokio::test]
    async fn script_memory_search_uses_embeddings_then_keyword_fallback() {
        let (_game, host, snapshot) = script_host(r#"
LLM_MEM_ADD "a", "森の道"
LLM_MEM_ADD "b", "川の橋"
LLM_MEM_SEARCH "森", 1
PRINTFORML embedding={RESULT}:%RESULTS:0%
LLM_MEM_SEARCH "森", 1
PRINTFORML keyword={RESULT}:%RESULTS:0%
WAIT"#);
        let hub = AiHub::default();
        let (listener, config) = mock().await;
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            assert_eq!(body["input"], json!(["森", "森の道", "川の橋"]));
            let response = json!({"data": [
                {"index":0, "embedding":[1.0, 0.0]},
                {"index":1, "embedding":[0.0, 1.0]},
                {"index":2, "embedding":[1.0, 0.0]}
            ]});
            reply(socket, "application/json", &response.to_string()).await;
            let (socket, _) = receive(&listener).await;
            reply(socket, "application/json", "{}").await;
        });
        let id = snapshot.pending_async.unwrap().request_id;
        let batch = resolve_script(&host, &hub, config.clone(), id, None).await.data.unwrap();
        let id = batch.pending_async.unwrap().request_id;
        let batch = resolve_script(&host, &hub, config, id, None).await.data.unwrap();
        assert!(batch.pending_input.is_some());
        let log = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log.contains("embedding=1:川の橋") && log.contains("keyword=1:森の道"), "{log}");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn preempted_memory_and_log_search_fall_back_to_keywords() {
        use emuera_tauri::commands::semantic_search_log_with_config;

        for script_memory in [true, false] {
            let hub = AiHub::default();
            let (_game, host, snapshot) = if script_memory {
                script_host("LLM_MEM_ADD \"a\", \"森の記憶\"\nLLM_MEM_SEARCH \"森\"\nPRINTFORML hit=%RESULTS:0%\nWAIT")
            } else {
                script_host("PRINTL 森の記憶\nINPUT")
            };
            let (low_listener, low_config) = mock().await;
            let (high_listener, high_config) = mock().await;
            let (low_started, started) = oneshot::channel();
            let low_server = tokio::spawn(async move {
                let (mut socket, request) = receive(&low_listener).await;
                assert_eq!(request["input"][0], "森");
                low_started.send(()).unwrap();
                // The low-priority server deliberately never replies.
                let _ = timeout(Duration::from_secs(5), socket.read_u8()).await.unwrap();
            });
            let high_server = tokio::spawn(async move {
                let (socket, _) = receive(&high_listener).await;
                stream_reply(socket, "回答").await;
            });
            let low = async {
                if let Some(pending) = snapshot.pending_async {
                    let result = resolve_script(&host, &hub, low_config, pending.request_id, None).await;
                    assert!(result.ok && !result.cancelled);
                    assert!(host.call(|session| Ok(session.get_plain_log())).unwrap().contains("hit=森の記憶"));
                } else {
                    let result = semantic_search_log_with_config(&host, &hub, async { Ok(low_config) }, "search".into(),
                        "森".into(), Some(1), RemoteApproval::default()).await.unwrap();
                    assert!(result.ok && !result.cancelled);
                    assert_eq!(result.data.unwrap()["mode"], "keyword_ngram");
                }
            };
            let high = async {
                started.await.unwrap();
                let request = AiRequest {
                    config: &high_config, feature: "explain_term", id: "high", epoch: 0, allow_remote: false,
                    confirm_token: None, context: "text", redact: &[], priority: emuera_llm::LlmPriority::High,
                    preemptible: false,
                };
                assert!(hub.stream_text(&request, "explain", |_| {}).await.ok);
            };
            timeout(Duration::from_secs(10), async { tokio::join!(low, high); }).await.unwrap();
            low_server.await.unwrap();
            high_server.await.unwrap();
        }
    }

    #[test]
    fn panic_recovery_advances_epoch_and_retains_llm_opt_in() {
        let (game, host, snapshot) = script_host("PRINTFORML ready={LLM_READY()}\nWAIT");
        let result = host.call::<()>(|_| panic!("intentional session failure"));
        assert!(result.is_err());
        let recovery = host.call(|session| Ok(session.get_session_state())).unwrap();
        assert!(!recovery.loaded && recovery.epoch > snapshot.epoch);
        let dir = game.0.clone();
        let reloaded = host.call(move |session| Ok(session.load_game(dir, None, false))).unwrap();
        assert!(reloaded.epoch > recovery.epoch);
        assert_loaded(&reloaded);
        assert!(host.call(|session| Ok(session.get_plain_log())).unwrap().contains("ready=1"));
    }

    #[tokio::test]
    async fn saved_policy_controls_remote_settings_checks() {
        use emuera_tauri::commands::{list_llm_models_with_config, test_llm_connection_with_config};
        let dir = TempDir::new();
        let path = dir.0.join("llm_config.json");
        let hub = AiHub::default();
        let mut saved = LlmConfig::default();
        let (listener, mut draft) = mock().await;
        draft.base_url = format!("http://localhost.:{}", listener.local_addr().unwrap().port());
        draft.remote_policy = RemotePolicy::AllowRemote;
        let spoofed = RemoteApproval { allow_remote: true, confirm_token: Some("spoofed") };
        emuera_llm::save_config(&path, &saved).unwrap();
        assert!(list_llm_models_with_config(&hub, &path, draft.clone(), spoofed).await.unwrap().blocked_remote);
        assert!(test_llm_connection_with_config(&hub, &path, draft.clone(), None, spoofed).await.unwrap().blocked_remote);

        saved.remote_policy = RemotePolicy::ConfirmRemote;
        emuera_llm::save_config(&path, &saved).unwrap();
        let models = list_llm_models_with_config(&hub, &path, draft.clone(), spoofed).await.unwrap();
        let model_token = models.needs_confirmation.unwrap().confirm_token.unwrap();
        let cross_feature = RemoteApproval { allow_remote: true, confirm_token: Some(&model_token) };
        let test = test_llm_connection_with_config(&hub, &path, draft.clone(), Some("テスト".into()), cross_feature)
            .await.unwrap().needs_confirmation.unwrap();
        assert!(test.preview.contains("テスト"));
        let changed = test_llm_connection_with_config(&hub, &path, draft, Some("変更".into()),
            RemoteApproval { allow_remote: true, confirm_token: test.confirm_token.as_deref() })
            .await.unwrap().needs_confirmation.unwrap();
        assert_ne!(changed.confirm_token, test.confirm_token);
        assert!(timeout(Duration::from_millis(30), listener.accept()).await.is_err());
    }

    #[tokio::test]
    async fn profile_settings_checks_override_endpoint_isolate_keys_and_enforce_policy() {
        use emuera_tauri::commands::{list_llm_models_for_profile_with_config, test_llm_connection_for_profile_with_config};
        let dir = TempDir::new();
        let path = dir.0.join("llm_config.json");
        let hub = AiHub::default();
        let (listener, profile_cfg) = mock().await;
        let seen_auth = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Option<String>>::new()));
        let seen_models = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let auth_bg = seen_auth.clone();
        let models_bg = seen_models.clone();
        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    headers.push(socket.read_u8().await.unwrap());
                }
                let headers = String::from_utf8(headers).unwrap();
                let first_line = headers.lines().next().unwrap_or_default().to_owned();
                let auth = headers.lines().find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("authorization").then(|| value.trim().to_owned())
                });
                let length = headers.lines().find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
                }).unwrap_or(0);
                let mut body = vec![0; length];
                if length > 0 {
                    socket.read_exact(&mut body).await.unwrap();
                }
                auth_bg.lock().unwrap().push(auth);
                if first_line.starts_with("GET /models") {
                    reply(socket, "application/json", r#"{"data":[{"id":"profile-model"}]}"#).await;
                } else {
                    let req_json: Value = serde_json::from_slice(&body).unwrap();
                    models_bg.lock().unwrap().push(req_json["model"].as_str().unwrap_or_default().to_owned());
                    reply(socket, "application/json",
                        r#"{"model":"profile-model","choices":[{"finish_reason":"stop","message":{"content":"ok"}}],"usage":{"prompt_tokens":4,"completion_tokens":2,"total_tokens":6}}"#).await;
                }
            }
        });

        let mut saved = LlmConfig::default();
        emuera_llm::save_config(&path, &saved).unwrap();
        let mut draft = LlmConfig {
            enabled: true,
            base_url: "http://127.0.0.1:1".into(),
            api_key: "sk-base-secret".into(),
            model: "base-model".into(),
            ..Default::default()
        };
        draft.profiles.insert("translate".into(), emuera_llm::LlmProfileOverride {
            base_url: Some(profile_cfg.base_url.clone()),
            model: Some("profile-model".into()),
            ..Default::default()
        });

        let models = list_llm_models_for_profile_with_config(
            &hub, &path, draft.clone(), Some("translate"), RemoteApproval::default(),
        ).await.unwrap();
        assert!(models.ok);
        assert_eq!(models.data.unwrap()[0].id, "profile-model");

        let tested = test_llm_connection_for_profile_with_config(
            &hub, &path, draft.clone(), Some("ping".into()), Some("translate"), RemoteApproval::default(),
        ).await.unwrap();
        let result = tested.data.unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(result.model, "profile-model");
        server.await.unwrap();
        assert!(seen_auth.lock().unwrap().iter().all(Option::is_none), "base key must not leak to another origin");
        assert_eq!(*seen_models.lock().unwrap(), vec!["profile-model".to_owned()]);

        // Remote profile endpoint enforces strictest(saved, draft) and binds confirmation token to profile.
        let (remote_listener, remote_cfg) = mock().await;
        let remote_url = format!("http://localhost.:{}", remote_listener.local_addr().unwrap().port());
        let mut remote_draft = LlmConfig {
            enabled: true,
            remote_policy: RemotePolicy::AllowRemote,
            ..Default::default()
        };
        remote_draft.profiles.insert("translate".into(), emuera_llm::LlmProfileOverride {
            base_url: Some(remote_url.clone()),
            ..Default::default()
        });
        remote_draft.profiles.insert("story".into(), emuera_llm::LlmProfileOverride {
            base_url: Some(remote_url),
            ..Default::default()
        });
        let spoofed = RemoteApproval { allow_remote: true, confirm_token: Some("spoofed") };
        assert!(list_llm_models_for_profile_with_config(
            &hub, &path, remote_draft.clone(), Some("translate"), spoofed,
        ).await.unwrap().blocked_remote);

        saved.remote_policy = RemotePolicy::ConfirmRemote;
        emuera_llm::save_config(&path, &saved).unwrap();
        let needs = list_llm_models_for_profile_with_config(
            &hub, &path, remote_draft.clone(), Some("translate"), spoofed,
        ).await.unwrap().needs_confirmation.unwrap();
        assert!(needs.preview.contains("translate"));
        let replay = list_llm_models_for_profile_with_config(
            &hub, &path, remote_draft, Some("story"),
            RemoteApproval { allow_remote: true, confirm_token: needs.confirm_token.as_deref() },
        ).await.unwrap().needs_confirmation.unwrap();
        assert_ne!(replay.confirm_token, needs.confirm_token);
        assert!(timeout(Duration::from_millis(30), remote_listener.accept()).await.is_err());
        let _ = remote_cfg;
    }

    #[tokio::test]
    async fn trace_records_token_usage_and_tokens_per_sec() {
        let (listener, config) = mock().await;
        let server = tokio::spawn(async move {
            let (socket, _) = receive(&listener).await;
            tokio::time::sleep(Duration::from_millis(10)).await;
            let payload = serde_json::json!({
                "model": "mock",
                "choices": [{
                    "finish_reason": "stop",
                    "message": {
                        "content": serde_json::json!({
                            "summary": "s",
                            "root_cause": "r",
                            "patch_snippet": "",
                            "cautions": [],
                            "fix_location": "unknown",
                            "confidence": "low",
                            "edits": []
                        }).to_string()
                    }
                }],
                "usage": { "prompt_tokens": 20, "completion_tokens": 10, "total_tokens": 30 }
            }).to_string();
            reply(socket, "application/json", &payload).await;
        });
        let hub = AiHub::default();
        let req = AiRequest {
            priority: emuera_llm::LlmPriority::High, preemptible: false,
            config: &config, id: "trace-usage", feature: "explain_diagnostic", epoch: 1,
            allow_remote: false, confirm_token: None, context: "Warn: test", redact: &[],
        };
        let out = hub.explain_diagnostic(&req, Some("ja")).await;
        server.await.unwrap();
        assert!(out.ok, "{:?}", out.error);
        let trace = hub.traces().into_iter().next().expect("trace recorded");
        assert_eq!(trace.prompt_tokens, Some(20));
        assert_eq!(trace.completion_tokens, Some(10));
        assert!(trace.tokens_per_sec.is_some_and(|tps| tps > 0.0), "{trace:?}");
    }

    #[tokio::test]
    async fn diagnostic_remote_policy_and_masked_traces() {
        let (listener, mut config) = mock().await;
        config.base_url = format!("http://localhost.:{}", listener.local_addr().unwrap().port());
        config.api_key = "test-secret".into();
        assert!(!config.is_loopback());
        let hub = AiHub::default();
        let request = |config, allow_remote, confirm_token, context| AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
            config, id: "diag", feature: "explain_diagnostic", epoch: 3, allow_remote, confirm_token,
            context, redact: &[],
        };
        let context = "/home/private-user/game test-secret";
        assert!(hub.explain_diagnostic(&request(&config, true, None, context), None).await.blocked_remote);
        let confirmed_config = LlmConfig { remote_policy: RemotePolicy::ConfirmRemote, ..config.clone() };
        let needs = hub.explain_diagnostic(&request(&confirmed_config, true, None, context), None).await.needs_confirmation.unwrap();
        assert!(!needs.preview.contains("private-user") && !needs.preview.contains("test-secret"));
        let first = needs.confirm_token.as_deref();
        let mismatched = LlmConfig { base_url: format!("{}/other", confirmed_config.base_url), ..confirmed_config.clone() };
        let wrong_endpoint = hub.explain_diagnostic(&request(&mismatched, true, first, context), None).await;
        assert_ne!(wrong_endpoint.needs_confirmation.unwrap().confirm_token.as_deref(), first);
        let wrong_preview = hub.explain_diagnostic(&request(&confirmed_config, true, first, "changed"), None).await;
        assert_ne!(wrong_preview.needs_confirmation.unwrap().confirm_token.as_deref(), first);
        let server = tokio::spawn(async move {
            let (socket, payload) = receive(&listener).await;
            assert!(!payload.to_string().contains("private-user"));
            let content = json!({"summary":"test-secret", "root_cause":"cause", "patch_snippet":"patch", "cautions":[]});
            reply(socket, "application/json", &json!({"model":"mock","choices":[{"message":{"content":content.to_string()}}]}).to_string()).await;
        });
        let result = hub.explain_diagnostic(&request(&confirmed_config, true, first, context), None).await;
        assert!(result.ok, "{result:?}");
        assert_eq!(result.data.unwrap().root_cause, "cause");
        server.await.unwrap();
        let reused = hub.explain_diagnostic(&request(&confirmed_config, true, first, context), None).await;
        assert_ne!(reused.needs_confirmation.unwrap().confirm_token.as_deref(), first);
        let trace = hub.traces().remove(0);
        assert!(trace.is_remote);
        assert_eq!(trace.epoch, 3);
        let serialized = serde_json::to_string(&trace).unwrap();
        assert!(!serialized.contains("private-user") && !serialized.contains("test-secret"));
    }

    #[tokio::test]
    async fn streaming_and_cancellation_leave_session_worker_available() {
        let host = SessionHost::new(StartupArgs::default());
        let hub = AiHub::default();
        for (feature, cancelled) in [("explain_term", false), ("translate", false), ("translate", true)] {
            let (listener, config) = mock().await;
            let (ready, request_received) = oneshot::channel();
            let (resume, wait) = oneshot::channel();
            let server = tokio::spawn(async move {
                let (socket, body) = receive(&listener).await;
                assert_eq!(body["stream"], true);
                ready.send(()).unwrap();
                wait.await.unwrap();
                if !cancelled { stream_reply(socket, "mock delta").await; }
            });
            let request = AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false, config: &config, id: "stream", feature, epoch: 0,
                allow_remote: false, confirm_token: None, context: "text", redact: &[] };
            let events = Mutex::new(Vec::new());
            let inference = hub.stream_text(&request, "Respond in plain text.", |event| events.lock().unwrap().push(event));
            let probe = async {
                request_received.await.unwrap();
                let (send, recv) = oneshot::channel();
                host.call_async(|session| Ok(session.session_epoch()), move |result| { send.send(result).unwrap(); });
                assert_eq!(timeout(Duration::from_secs(1), recv).await.unwrap().unwrap().unwrap(), 0);
                if cancelled { assert!(hub.cancel("stream")); }
                if !cancelled { resume.send(()).unwrap(); } else {
                    // Keep the response pending until after the client observes cancellation.
                    return Some(resume);
                }
                None
            };
            let (result, resume) = tokio::join!(inference, probe);
            if let Some(resume) = resume { resume.send(()).unwrap(); }
            assert_eq!(result.cancelled, cancelled);
            assert_eq!(result.ok, !cancelled);
            assert!(!hub.cancel("stream"));
            let events = events.into_inner().unwrap();
            assert!(events.last().unwrap().done);
            assert_eq!(events.iter().map(|event| event.delta_content.as_str()).collect::<String>(),
                if cancelled { "" } else { "mock delta" });
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn story_bookmark_writes_only_app_data_and_replaces_previous_json() {
        let game = fixture("PRINTL story\nINPUT");
        game.write("save00.sav", "untouched");
        let before = fs::read(game.0.join("save00.sav")).unwrap();
        let app_data = TempDir::new();
        let host = SessionHost::new(StartupArgs { game_dir: Some(game.0.clone()), ..Default::default() });
        let hub = AiHub::default();
        for (index, summary) in ["First summary", "Updated summary"].into_iter().enumerate() {
            let (listener, config) = mock().await;
            let server = tokio::spawn(async move {
                let (socket, _) = receive(&listener).await;
                stream_reply(socket, summary).await;
            });
            let result = update_bookmark(&host, &hub, BookmarkRequest {
                app_data: &app_data.0, config: &config, request_id: "story",
                slot_key: Some(index.to_string()), ui_lang: None, allow_remote: false, confirm_token: None,
            }, |_| {}).await.unwrap();
            assert!(result.ok, "{result:?}");
            let stored = sidecar::load_bookmarks(&app_data.0, &game.0, "").unwrap();
            assert_eq!(stored, result.data.unwrap());
            assert_eq!(stored.rolling_summary, summary);
            assert_eq!(stored.slots.len(), index + 1);
            server.await.unwrap();
        }
        assert_eq!(fs::read(game.0.join("save00.sav")).unwrap(), before);
        assert!(!game.0.join("ai_sidecars").exists());
    }

    #[tokio::test]
    async fn light_prompt_uses_selected_command_without_llm_and_preserves_image_confirmation() {
        use emuera_llm::{ComfyGenerateRequest, ComfyUiConfig};
        use emuera_tauri::commands::{generate_scene_prompt_with_config, generate_comfyui_image_with_config};
        let game = fixture(concat!(
            "ADDCHARA 0\nADDCHARA 1\nTARGET = 1\nPRINTL 昨日は散歩した。\n",
            "PRINTBUTTON \"会話[300]\", 300\nPRINTBUTTON \"お茶を淹れる[301]\", 301\nINPUT\n",
            "PRINTL 藍は台所で微笑んだ。\nPRINTL 「次は魚釣りに行こう」\nWAIT",
        ));
        game.write("csv/chara0.csv", "番号,0\n名前,あなた\n");
        game.write("csv/chara1.csv", "番号,1\n名前,藍\n素質,女性\nCSTR,画像タグ,fox ears\n");
        game.write("csv/CSTR.CSV", "10,画像タグ\n");
        game.write("csv/TALENT.CSV", "1,女性\n");
        let host = SessionHost::new(StartupArgs::default());
        let dir = game.0.clone();
        assert_loaded(&host.call(move |session| Ok(session.load_game(dir, None, false))).unwrap());
        host.call(|session| Ok(session.submit_text_input("301".into(), false, false))).unwrap();
        let log = emuera_tauri::commands::scene_log_snapshot(&host).await.unwrap();
        assert_eq!(log["command"], "お茶を淹れる");
        assert!(log["log"].as_str().unwrap().contains("会話[300]"));
        assert!(log["characters"].as_array().unwrap().iter().any(|c|
            c["role"] == "target" && c["name"] == "藍" && c["image_tags"] == "fox ears"));
        assert!(log.get("game_dir").is_none());
        let hub = AiHub::default();
        let config = LlmConfig {
            enabled: false, base_url: "https://llm.example.com".into(), remote_policy: RemotePolicy::LocalOnly,
            comfyui: ComfyUiConfig {
                enabled: true, light_prompt: true, light_dictionary: "微笑=happy smile\n星祭り=fireworks".into(),
                base_url: "https://comfy.example.com".into(), remote_policy: RemotePolicy::ConfirmRemote,
                ..Default::default()
            }, ..Default::default()
        };
        let draft = generate_scene_prompt_with_config(&host, &hub, async { Ok(config.clone()) },
            "light".into(), Some("星祭り".into()), RemoteApproval::default()).await.unwrap().data.unwrap();
        assert!(draft.negative.contains("speech bubble"));
        for tag in ["1girl", "solo", "fox ears", "holding cup", "tea", "happy smile", "kitchen", "fireworks"] {
            assert!(draft.prompt.split(", ").any(|s| s == tag), "{tag}: {}", draft.prompt);
        }
        for excluded in ["talking", "fishing", "walking", "smile"] {
            assert!(!draft.prompt.split(", ").any(|s| s == excluded), "{}", draft.prompt);
        }
        let result = generate_comfyui_image_with_config(&host, &hub, async { Ok(config) },
            "light-auto".into(), ComfyGenerateRequest::default(), true, None, RemoteApproval::default(), |_| {}).await.unwrap();
        let confirmation = result.needs_confirmation.unwrap();
        assert!(confirmation.preview.contains("holding cup"));
        assert!(!confirmation.preview.contains("llm.example.com"));
    }

    #[tokio::test]
    async fn scene_prompt_uses_scene_roles_appearance_book_and_model_prompt_style() {
        use emuera_llm::ComfyUiConfig;
        use emuera_tauri::commands::{
            generate_scene_prompt_with_config, save_character_appearance_with, scene_characters_with_config,
        };
        let game = fixture(concat!(
            "ADDCHARA 0\nADDCHARA 1\nADDCHARA 2\nADDCHARA 3\n",
            "TARGET = 1\nTARGET:1 = 1\nTARGET:2 = 2\n",
            "PRINTL 【藍】\nPRINTL [冠] [袴]\nPRINTL 【あなた】\nPRINTL [赤キャップ][赤ジャケット]\n",
            "PRINTL あなたは赤いジャケットを着た。\nPRINTL ------------------\nPRINTL 藍が台所で料理をしている\nWAIT",
        ));
        game.write("erb/llm.erh", "#LLM_ENABLE\n");
        game.write("csv/CSTR.CSV", "10,画像タグ\n");
        game.write("csv/TALENT.CSV", "1,狐\n2,猫\n");
        game.write("csv/chara0.csv", "番号,0\n名前,あなた\n呼び名,あなた\n");
        game.write("csv/chara1.csv", "番号,1\n名前,八雲藍\n呼び名,藍\n素質,狐\n");
        game.write("csv/chara2.csv", "番号,2\n名前,橙\n呼び名,橙\n素質,猫\nCSTR,画像タグ,cat ears\n");
        game.write("csv/chara3.csv", "番号,3\n名前,博麗霊夢\n呼び名,霊夢\n");
        let host = SessionHost::new(StartupArgs::default());
        let dir = game.0.clone();
        assert_loaded(&host.call(move |session| {
            session.set_llm_enabled(true);
            Ok(session.load_game(dir, None, false))
        }).unwrap());

        let book_dir = TempDir::new();
        let hub = AiHub::default();
        hub.set_appearance_dir(Some(book_dir.0.clone()));
        let saved = save_character_appearance_with(&host, &hub, "八雲藍", " yakumo ran ,fox ears, nine tails ").unwrap();
        assert_eq!(saved, "yakumo ran, fox ears, nine tails");

        let comfy = ComfyUiConfig { checkpoint: "waiIllustriousSDXL.safetensors".into(), ..ComfyUiConfig::default() };
        let listed = scene_characters_with_config(&host, &hub, &comfy).unwrap();
        assert_eq!(listed.prompt_style, "tags");
        let names: Vec<_> = listed.characters.iter().map(|c| (c.name.as_str(), c.role.as_str())).collect();
        assert_eq!(names, [("八雲藍", "target"), ("橙", "companion")]);
        assert_eq!(listed.characters[0].user_tags, "yakumo ran, fox ears, nine tails");
        assert_eq!(listed.characters[1].game_tags, "cat ears");

        let (listener, mut config) = mock().await;
        config.comfyui = comfy;
        let server = tokio::spawn(async move {
            let (socket, request) = receive(&listener).await;
            let system = request["messages"][0]["content"].as_str().unwrap().to_owned();
            let context = request["messages"][1]["content"].as_str().unwrap().to_owned();
            let answer = json!({"prompt": "1girl, 1boy, pov hands, cat ears, cooking, kitchen, speech bubble, the player watches Ran", "negative": "fog", "summary_ja": "台所で料理"});
            reply(socket, "application/json", &json!({"model": "mock",
                "choices": [{"message": {"content": answer.to_string()}}]}).to_string()).await;
            (system, context)
        });
        let result = generate_scene_prompt_with_config(&host, &hub, async { Ok(config) }, "scene".into(), None,
            RemoteApproval::default()).await.unwrap();
        let (system, context) = server.await.unwrap();
        assert!(system.contains("Danbooru tags") && system.contains("`player` is the protagonist"), "{system}");
        assert!(context.contains(r#""prompt_style":"tags""#), "{context}");
        assert!(context.contains(r#""role":"target""#) && !context.contains(r#""role":"companion""#), "{context}");
        assert!(!context.contains(r#""role":"player""#) && system.contains("always off camera"));
        assert!(context.contains("yakumo ran, fox ears, nine tails") && !context.contains("cat ears"), "{context}");
        assert!(context.contains(r#""traits":["狐"]"#), "{context}");
        assert!(context.contains(r#""outfit_hint":"[冠] [袴]""#), "{context}");
        assert!(!context.contains("ジャケット") && !context.contains("赤キャップ"), "{context}");
        assert!(!context.contains("------"), "rule lines are not story text: {context}");
        assert!(!context.contains("博麗霊夢"), "filler characters must not reach the scene prompt: {context}");
        let data = result.data.expect("scene prompt");
        assert_eq!(data.prompt, "solo, yakumo ran, fox ears, nine tails, hakama, cooking, kitchen");
        assert!(data.negative.contains("fog") && data.negative.contains("subtitles"));
        assert_eq!(data.prompt_style, "tags");
    }

    /// Minimal Danbooru: answers GETs by path, counting requests.
    async fn danbooru_mock() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = hits.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = socket.read_u8().await else { break };
                    head.push(byte);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = percent_decode(head.split_whitespace().nth(1).unwrap_or_default());
                let body = if path.starts_with("/autocomplete.json") && path.contains("八雲藍") {
                    json!([{"type":"tag-word","label":"yakumo ran","value":"yakumo_ran","category":4,"post_count":23410,"antecedent":"八雲藍"}])
                } else if path.starts_with("/autocomplete.json") && path.contains("博麗霊夢") {
                    json!([{"label":"hakurei reimu","value":"hakurei_reimu","category":4,"post_count":90000,"antecedent":"博麗霊夢"}])
                } else if path.starts_with("/autocomplete.json") {
                    json!([{"label":"orange (fruit)","value":"orange_(fruit)","category":0,"post_count":5000}])
                } else if path.contains("query=yakumo_ran") {
                    json!({"query":"yakumo_ran","post_count":23410,"related_tags":[
                        {"tag":{"name":"blonde_hair","category":0},"frequency":0.9},
                        {"tag":{"name":"fox_tail","category":0},"frequency":0.85},
                        {"tag":{"name":"smile","category":0},"frequency":0.5}]})
                } else if path.contains("query=hakurei_reimu") {
                    json!({"query":"hakurei_reimu","post_count":90000,"related_tags":[
                        {"tag":{"name":"hair_tubes","category":0},"frequency":0.8}]})
                } else if path.contains("query=chen") {
                    json!({"query":"chen","post_count":21003,"related_tags":[
                        {"tag":{"name":"cat_ears","category":0},"frequency":0.9}]})
                } else {
                    json!([])
                };
                let body = body.to_string();
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        (base, hits, server)
    }

    fn percent_decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
            } else {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn danbooru_prefetch_maps_exact_names_and_feeds_the_scene_prompt() {
        use emuera_llm::{ComfyUiConfig, DanbooruClient};
        use emuera_tauri::commands::{
            danbooru_dict_summary_with, danbooru_pick_with, danbooru_prefetch_with, generate_scene_prompt_with_config,
            save_character_appearance_with, scene_characters_with_config,
        };
        let game = fixture("ADDCHARA 0\nADDCHARA 1\nADDCHARA 2\nTARGET = 1\nTARGET:1 = 2\nPRINTL 藍と橙が縁側にいる\nWAIT");
        game.write("erb/llm.erh", "#LLM_ENABLE\n");
        game.write("csv/chara0.csv", "番号,0\n名前,あなた\n");
        game.write("csv/chara1.csv", "番号,1\n名前,八雲藍\n呼び名,藍\n");
        game.write("csv/chara2.csv", "番号,2\n名前,橙\n呼び名,橙\n");
        game.write("csv/chara3.csv", "番号,3\n名前,博麗霊夢\n");
        let host = SessionHost::new(StartupArgs::default());
        let dir = game.0.clone();
        assert_loaded(&host.call(move |session| {
            session.set_llm_enabled(true);
            Ok(session.load_game(dir, None, false))
        }).unwrap());
        let dict_dir = TempDir::new();
        let hub = AiHub::default();
        hub.set_appearance_dir(Some(dict_dir.0.clone()));
        let (base, hits, server) = danbooru_mock().await;
        let client = DanbooruClient::with_base_url(&base).unwrap();

        let mut events = Vec::new();
        let done = danbooru_prefetch_with(&host, &hub, &client, false, Duration::ZERO, |p| events.push(p.clone())).await.unwrap();
        assert_eq!((done.total, done.resolved, done.unresolved, done.skipped, done.errors), (3, 2, 1, 0, 0), "{done:?}");
        assert!(done.finished && !done.cancelled);
        assert_eq!(events.first().unwrap().done, 0);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 5, "two lookups per match, one per miss");
        let summary = danbooru_dict_summary_with(&host, &hub).unwrap();
        assert_eq!((summary.names, summary.resolved, summary.unresolved, summary.cached_characters), (3, 2, 1, 2));
        assert!(!summary.running);

        // A second run asks nothing: every name is in the dictionary.
        let again = danbooru_prefetch_with(&host, &hub, &client, false, Duration::ZERO, |_| {}).await.unwrap();
        assert_eq!((again.skipped, again.resolved), (3, 0));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 5);

        let comfy = ComfyUiConfig { checkpoint: "waiIllustriousSDXL.safetensors".into(), ..ComfyUiConfig::default() };
        let listed = scene_characters_with_config(&host, &hub, &comfy).unwrap();
        assert_eq!(listed.characters[0].danbooru_tag.as_deref(), Some("yakumo_ran"));
        assert_eq!(listed.characters[0].danbooru_tags, "yakumo ran, blonde hair, fox tail");
        assert_eq!(listed.characters[1].danbooru_tag.as_deref(), Some(""), "橙 had no exact match");

        // Picking by hand records the mapping; picking a cached character asks nothing.
        let pick = danbooru_pick_with(&host, &hub, &client, "橙", "chen", false).await.unwrap();
        assert_eq!((pick.tags.as_str(), pick.cached), ("chen, cat ears", false));
        let pick = danbooru_pick_with(&host, &hub, &client, "橙", "chen", false).await.unwrap();
        assert!(pick.cached);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 6);

        // Saved tags still win over the dictionary.
        save_character_appearance_with(&host, &hub, "橙", "chen, green hat").unwrap();
        let (listener, mut config) = mock().await;
        config.comfyui = comfy;
        let llm = tokio::spawn(async move {
            let (socket, request) = receive(&listener).await;
            let context = request["messages"][1]["content"].as_str().unwrap().to_owned();
            let answer = json!({"prompt": "2girls, porch", "negative": "", "summary_ja": "縁側"});
            reply(socket, "application/json", &json!({"model": "mock",
                "choices": [{"message": {"content": answer.to_string()}}]}).to_string()).await;
            context
        });
        let result = generate_scene_prompt_with_config(&host, &hub, async { Ok(config) }, "scene".into(), None,
            RemoteApproval::default()).await.unwrap();
        let context = llm.await.unwrap();
        assert!(context.contains("yakumo ran, blonde hair, fox tail") && !context.contains("chen, green hat"), "{context}");
        assert!(!context.contains("cat ears"), "{context}");
        assert_eq!(result.data.expect("scene prompt").prompt, "1girl, solo, yakumo ran, blonde hair, fox tail, porch");
        server.abort();
    }

    /// Danbooru mock answering the first route whose key the decoded path contains.
    async fn danbooru_routes(routes: Vec<(&'static str, Value)>) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = socket.read_u8().await else { break };
                    head.push(byte);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = percent_decode(head.split_whitespace().nth(1).unwrap_or_default());
                let body = routes.iter().find(|(key, _)| path.contains(key)).map_or(json!([]), |(_, body)| body.clone()).to_string();
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        (base, server)
    }

    #[tokio::test]
    async fn danbooru_llm_translation_resolves_names_the_japanese_search_cannot() {
        use emuera_llm::DanbooruClient;
        use emuera_tauri::commands::{danbooru_dict_summary_with, danbooru_prefetch_with, danbooru_translate_names_with_config};
        let game = fixture("ADDCHARA 0\nADDCHARA 1\nWAIT");
        game.write("erb/llm.erh", "#LLM_ENABLE\n");
        game.write("csv/chara0.csv", "番号,0\n名前,あなた\n");
        game.write("csv/chara1.csv", "番号,1\n名前,ピクシー\n");
        game.write("csv/chara2.csv", "番号,2\n名前,ジャックフロスト\n");
        game.write("csv/chara3.csv", "番号,3\n名前,鈴木一郎\n");
        let host = SessionHost::new(StartupArgs::default());
        let dir = game.0.clone();
        assert_loaded(&host.call(move |session| {
            session.set_llm_enabled(true);
            Ok(session.load_game(dir, None, false))
        }).unwrap());
        let dict_dir = TempDir::new();
        let hub = AiHub::default();
        hub.set_appearance_dir(Some(dict_dir.0.clone()));

        let (listener, config) = mock().await;
        let llm = tokio::spawn(async move {
            let (socket, request) = receive(&listener).await;
            let context = request["messages"][1]["content"].as_str().unwrap().to_owned();
            let answer = json!({"work": "megami_tensei", "characters": [
                {"name": "ピクシー", "romaji": "ピクシー", "english": "", "tags": [], "copyright": ""},
                {"name": "ジャックフロスト", "romaji": "jack_frost", "english": "Jack Frost", "tags": [], "copyright": "megami_tensei"},
                {"name": "鈴木一郎", "romaji": "suzuki_ichirou", "english": "Ichiro Suzuki", "tags": ["suzuki_ichirou"], "copyright": ""},
                {"name": "誰か", "romaji": "x", "english": "", "tags": [], "copyright": ""},
            ]});
            reply(socket, "application/json", &json!({"model": "mock",
                "choices": [{"message": {"content": answer.to_string()}}]}).to_string()).await;
            context
        });
        let outcome = danbooru_translate_names_with_config(&host, &hub, async { Ok(config) }, "tr".into(), None, false,
            RemoteApproval::default()).await.unwrap();
        let context = llm.await.unwrap();
        assert!(context.contains("ピクシー") && context.contains("鈴木一郎") && !context.contains("あなた"), "{context}");
        let data = outcome.data.expect("translated");
        assert_eq!(data.remaining, 0);
        let names: Vec<_> = data.translated.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["ピクシー", "ジャックフロスト", "鈴木一郎"], "names not asked for are ignored");
        assert_eq!(data.translated[0].translation.romaji, "pikushi", "a Japanese echo is replaced by our kana reading");
        assert_eq!(data.translated[0].translation.work, "megami_tensei");
        assert_eq!(data.translated[1].queries, ["jack_frost", "frost_jack"]);
        assert_eq!(danbooru_dict_summary_with(&host, &hub).unwrap().translated, 3);

        let (base, server) = danbooru_routes(vec![
            ("search[query]=ピクシー", json!([
                {"label":"clefable","value":"clefable","category":4,"post_count":565,"antecedent":"ピクシー"},
                {"label":"pixie (megami tensei)","value":"pixie_(megami_tensei)","category":4,"post_count":325,"antecedent":"ピクシー"}])),
            ("search[query]=jack_frost", json!([
                {"label":"jack frost (megami tensei)","value":"jack_frost_(megami_tensei)","category":4,"post_count":1061},
                {"label":"jack frost (rise of the guardians)","value":"jack_frost_(rise_of_the_guardians)","category":4,"post_count":75}])),
            ("search[query]=suzuki_ichirou", json!([
                {"label":"suzuki ichirou","value":"suzuki_ichirou","category":4,"post_count":40}])),
            ("query=pixie_(megami_tensei)", json!({"query":"pixie_(megami_tensei)","post_count":325,"related_tags":[
                {"tag":{"name":"fairy_wings","category":0},"frequency":0.9}]})),
            ("query=jack_frost_(megami_tensei)", json!({"query":"jack_frost_(megami_tensei)","post_count":1061,"related_tags":[
                {"tag":{"name":"blue_headwear","category":0},"frequency":0.8}]})),
        ]).await;
        let client = DanbooruClient::with_base_url(&base).unwrap();
        let done = danbooru_prefetch_with(&host, &hub, &client, false, Duration::ZERO, |_| {}).await.unwrap();
        assert_eq!((done.resolved, done.unresolved, done.errors), (2, 1, 0), "{done:?}");
        let dict = hub.danbooru_dict();
        let variant = dict.variants.keys().next().unwrap().clone();
        assert_eq!(dict.mapping(&variant, "ピクシー"), Some("pixie_(megami_tensei)"), "the game's work settles the shared name");
        assert_eq!(dict.mapping(&variant, "ジャックフロスト"), Some("jack_frost_(megami_tensei)"));
        assert_eq!(dict.mapping(&variant, "鈴木一郎"), Some(""), "a guessed tag for an original character is not trusted");
        server.abort();
    }

    async fn structured_reply(listener: TcpListener, feature: &str, data: Value) {
        let (socket, request) = receive(&listener).await;
        let schema = &request["response_format"]["json_schema"];
        assert_eq!(schema["name"], feature);
        assert_eq!(schema["strict"], true);
        assert_eq!(schema["schema"]["additionalProperties"], false);
        match feature {
            "suggest_debug_watches" => assert_eq!(schema["schema"]["properties"]["suggestions"]["maxItems"], 8),
            "analyze_debug_trace" => {
                assert_eq!(schema["schema"]["properties"]["suggested_watches"]["maxItems"], 8);
                let context = request["messages"][1]["content"].as_str().unwrap();
                assert!(context.contains("(truncated)") && !context.contains("TRACE_TAIL_SENTINEL"));
                assert!(emuera_llm::estimate_tokens(context) <= 4096 + 16);
            }
            _ => {}
        }
        reply(socket, "application/json", &json!({"model":"mock",
            "choices":[{"message":{"content":data.to_string()}}]}).to_string()).await;
    }

    fn phase_two_host(game: &TempDir) -> SessionHost {
        SessionHost::new(StartupArgs { game_dir: Some(game.0.clone()), debug_mode: true, ..Default::default() })
    }

    #[tokio::test]
    async fn phase_two_debug_watches_and_trace_reject_assignments() {
        use emuera_tauri::commands::{analyze_debug_trace_with_config, suggest_debug_watches_with_config};
        let game = fixture("PRINTL visible\nINPUT");
        let host = phase_two_host(&game);
        let hub = AiHub::default();
        let (listener, config) = mock().await;
        let suggestions: Vec<_> = (0..9).map(|index| json!({
            "expr": if index == 0 { "FLAG:0 = 1" } else { "FLAG:0" },
            "label": "flag", "reason": "test"
        })).collect();
        let server = tokio::spawn(structured_reply(listener, "suggest_debug_watches", json!({
            "summary":"watch", "suggestions": suggestions,
        })));
        let result = suggest_debug_watches_with_config(&host, &hub, async { Ok(config) },
            "watch".into(), "flags".into(), RemoteApproval::default()).await.unwrap();
        let data = result.data.unwrap();
        assert_eq!(data["suggestions"].as_array().unwrap().len(), 8);
        assert_eq!(data["suggestions"][0]["valid"], false);
        assert!(data["suggestions"][0]["validation_error"].is_string());
        assert_eq!(data["suggestions"][1]["preview_value"], "0");
        server.await.unwrap();

        let (listener, config) = mock().await;
        let server = tokio::spawn(structured_reply(listener, "analyze_debug_trace", json!({
            "summary":"trace", "hypotheses":[{"cause":"test","evidence":"trace","confidence":"low"}],
            "suggested_watches":["FLAG:0 = 1", "FLAG:0"], "cautions":[],
        })));
        let result = analyze_debug_trace_with_config(&host, &hub, async { Ok(config) }, "trace".into(),
            Some(format!("{}TRACE_TAIL_SENTINEL", "あ".repeat(5000))),
            Some(vec!["FLAG:0 = 1".into()]), RemoteApproval::default()).await.unwrap();
        let data = result.data.unwrap();
        assert_eq!(data["suggested_watches"][0]["valid"], false);
        assert_eq!(data["suggested_watches"][1]["preview_value"], "0");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn phase_two_filter_guards_and_checks_button_values() {
        use emuera_tauri::commands::filter_choices_with_config;
        let hub = AiHub::default();
        for script in ["TINPUT 10000, 0", "TINPUT -1, 0", "INPUTMOUSEKEY", "TWAIT 10000, 0"] {
            let game = fixture(&format!("PRINTBUTTON \"Alpha\", 1\n{script}"));
            let host = phase_two_host(&game);
            assert!(host.call(|session| Ok(session.get_session_state().ai_input_sensitive)).unwrap());
            let result = filter_choices_with_config(&host, &hub, async { panic!("loaded LLM config for {script}") },
                "guard".into(), "Alpha".into(), RemoteApproval::default()).await.unwrap();
            assert_eq!(result.error.as_deref(), Some("時間制限入力またはマウス/キー入力中は選択肢フィルタを使用できません"), "{script}");
        }

        let game = fixture("PRINTBUTTON \"Alpha\", 1\nPRINTBUTTON \"Beta\", 2\nINPUT 0");
        let host = phase_two_host(&game);
        let (listener, config) = mock().await;
        let server = tokio::spawn(structured_reply(listener, "filter_choices", json!({
            "summary":"choices","matches":[{"value":"1","label":"Alpha","reason":"test","score":1},
                {"value":"01","label":"Invalid","reason":"test","score":0.5},
                {"value":"1","label":"Duplicate","reason":"test","score":0.4}],
        })));
        let result = filter_choices_with_config(&host, &hub, async { Ok(config) }, "filter".into(),
            "Alpha".into(), RemoteApproval::default()).await.unwrap();
        let data = result.data.unwrap();
        assert_eq!(data["matches"].as_array().unwrap().len(), 1);
        assert_eq!(data["dropped_hallucinations"], 2);
        server.await.unwrap();

        let (listener, config) = mock().await;
        let server = tokio::spawn(async move {
            let (socket, _) = receive(&listener).await;
            reply(socket, "application/json", r#"{"choices":[{"message":{"content":"invalid JSON"}}]}"#).await;
        });
        let result = filter_choices_with_config(&host, &hub, async { Ok(config) }, "fallback".into(),
            "Alpha".into(), RemoteApproval::default()).await.unwrap();
        assert_eq!(result.fallback_used.as_deref(), Some("keyword_ngram"));
        assert_eq!(result.data.unwrap()["matches"][0]["value"], "1");
        assert!(hub.traces()[0].fallback_reason.is_some());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn phase_two_macro_draft_does_not_change_store_or_input() {
        use emuera_tauri::commands::draft_key_macro_with_config;
        let game = fixture("INPUT");
        let host = phase_two_host(&game);
        let before = host.call(|session| Ok((json!(session.set_macro(0, 0, "original")?),
            session.get_session_state().pending_input))).unwrap();
        let (listener, config) = mock().await;
        let server = tokio::spawn(structured_reply(listener, "draft_key_macro", json!({
            "summary":"draft","sequence":" 1\r\n2\t3\u{7} ", "explanation":"test", "cautions":[],
        })));
        let result = draft_key_macro_with_config(&host, &AiHub::default(), async { Ok(config) },
            "macro".into(), "draft".into(), RemoteApproval::default()).await.unwrap();
        let data = result.data.unwrap();
        assert_eq!(data["sequence"], "1  2 3");
        assert_eq!(data["cautions"].as_array().unwrap().len(), 1);
        let after = host.call(|session| Ok((json!(session.get_macros()),
            session.get_session_state().pending_input))).unwrap();
        assert_eq!(before, after);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn screen_translation_streams_whole_records_with_room_for_the_reply() {
        use emuera_tauri::commands::translate_screen_with_config;
        let game = fixture("ADDCHARA 0\nPRINTL x\nINPUT 0\n");
        game.write("csv/chara0.csv", "番号,0\n名前,アリス\n呼び名,アリス\n");
        let host = phase_two_host(&game);
        let hub = AiHub::default();
        let (listener, mut config) = mock().await;
        config.max_tokens = Some(64);
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            let user = body["messages"][1]["content"].as_str().unwrap_or_default();
            assert!(user.contains("Target language: English") && user.contains("1|<player>は笑った\n2|店"), "{user}");
            assert!(body["max_tokens"].as_u64().unwrap() > 256, "{body}");
            assert!((body["temperature"].as_f64().unwrap() - 0.2).abs() < 1e-3, "{body}");
            let chunks: String = ["1|<pla", "yer> smiled\n2|Sh", "op"].iter()
                .map(|content| format!("data: {}\n\n", json!({"model":"mock", "choices":[{"delta":{"content":content}}]})))
                .collect();
            reply(socket, "text/event-stream", &format!("{chunks}data: [DONE]\n\n")).await;
        });
        let deltas = std::sync::Mutex::new(Vec::new());
        let outcome = translate_screen_with_config(
            &host, &hub, &config, None, "screen", vec!["アリスは笑った".into(), "店".into()], Some("en"),
            RemoteApproval::default(), |event| {
                if !event.delta_content.is_empty() { deltas.lock().unwrap().push(event.delta_content); }
            },
        ).await.unwrap();
        server.await.unwrap();
        assert_eq!(outcome.data.unwrap().translated_text, "1|アリス smiled\n2|Shop");
        assert_eq!(*deltas.lock().unwrap(), ["1|アリス smiled\n"]);
    }

    #[tokio::test]
    async fn phase_two_scene_qa_glossary_bookmark_history_and_ui_lang() {
        use emuera_tauri::commands::{
            ask_scene_question_with_config, get_translation_glossary_in_dir,
            restore_story_bookmark_in_dir, save_story_bookmark_in_dir,
            save_translation_glossary_in_dir, translate_text_with_config,
            suggest_debug_watches_in_lang_with_config, analyze_debug_trace_in_lang_with_config,
            filter_choices_in_lang_with_config, draft_key_macro_in_lang_with_config,
        };
        let game = fixture(concat!(
            "ADDCHARA 0\nADDCHARA 1\n",
            "TARGET = 1\n",
            "PRINTL Welcome to the Cafe!\n",
            "PRINTBUTTON \"Order coffee\", 1\n",
            "INPUT 0\n",
        ));
        game.write("csv/chara0.csv", "番号,0\n名前,SecretHero\n呼び名,SecretHero\n");
        game.write("csv/chara1.csv", "番号,1\n名前,Mina\n呼び名,Mina\n");
        let host = phase_two_host(&game);
        let app_data = TempDir::new();
        let hub = AiHub::default();

        // 1. ask_scene_question rejects empty question & includes scene + masks player + respects ui_lang
        let (listener, config) = mock().await;
        assert!(ask_scene_question_with_config(
            &host, &hub, &config, "qa-empty", "   ", Some("en"), RemoteApproval::default(), |_| {},
        ).await.unwrap().error.as_deref() == Some("質問を入力してください"));
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            let system = body["messages"][0]["content"].as_str().unwrap_or_default();
            let user = body["messages"][1]["content"].as_str().unwrap_or_default();
            assert!(system.contains("in English"), "{system}");
            assert!(user.contains("Mina"), "{user}");
            assert!(user.contains("Order coffee"), "{user}");
            assert!(user.contains("Who is here?"), "{user}");
            assert!(!user.contains("SecretHero"), "player name must be masked: {user}");
            stream_reply(socket, "Mina is here.").await;
        });
        let qa = ask_scene_question_with_config(
            &host, &hub, &config, "qa-1", "Who is here?", Some("en"), RemoteApproval::default(), |_| {},
        ).await.unwrap();
        assert!(qa.ok, "{qa:?}");
        assert_eq!(qa.data.unwrap().text, "Mina is here.");
        server.await.unwrap();

        // 2. Glossary save/load stays outside game_dir and injects prioritized terms into translate_text
        let saved_glossary = save_translation_glossary_in_dir(
            &app_data.0, &host, &hub,
            vec![
                sidecar::GlossaryEntry { source: "UnusedTerm".into(), target: "未使用".into(), note: String::new() },
                sidecar::GlossaryEntry { source: "Cafe".into(), target: "喫茶ひだまり".into(), note: "店名".into() },
            ],
        ).await.unwrap();
        assert_eq!(saved_glossary.entries.len(), 2);
        assert_eq!(get_translation_glossary_in_dir(&app_data.0, &host).await.unwrap(), saved_glossary);
        assert!(!game.0.join("glossary.json").exists());
        assert!(!game.0.join("ai_sidecars").exists());
        let (listener, config) = mock().await;
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            let user = body["messages"][1]["content"].as_str().unwrap_or_default();
            assert!(user.contains("Glossary (use these translations consistently):"), "{user}");
            assert!(user.contains("- Cafe => 喫茶ひだまり (店名)"), "{user}");
            stream_reply(socket, "喫茶ひだまりへようこそ！").await;
        });
        let tr = translate_text_with_config(
            &host, &hub, &config, Some(&app_data.0), "tr-glossary",
            Some("Welcome to the Cafe!".into()), None, Some("ja"), RemoteApproval::default(), |_| {},
        ).await.unwrap();
        assert!(tr.ok, "{tr:?}");
        server.await.unwrap();

        // 3. Bookmark manual edit + AI update + restore history + ui_lang propagation
        let manual1 = save_story_bookmark_in_dir(&app_data.0, &host, &hub, "Manual v1".into(), None).await.unwrap();
        assert_eq!(manual1.rolling_summary, "Manual v1");
        assert_eq!(manual1.last_source, "manual");
        let (listener, config) = mock().await;
        let server = tokio::spawn(async move {
            let (socket, body) = receive(&listener).await;
            let system = body["messages"][0]["content"].as_str().unwrap_or_default();
            assert!(system.contains("in Korean"), "{system}");
            stream_reply(socket, "AI v2").await;
        });
        let ai2 = update_bookmark(&host, &hub, BookmarkRequest {
            app_data: &app_data.0, config: &config, request_id: "bm-ko",
            slot_key: None, ui_lang: Some("ko"), allow_remote: false, confirm_token: None,
        }, |_| {}).await.unwrap();
        server.await.unwrap();
        assert_eq!(ai2.data.unwrap().history[0].summary, "Manual v1");
        let restored = restore_story_bookmark_in_dir(&app_data.0, &host, &hub, 0).await.unwrap();
        assert_eq!(restored.rolling_summary, "Manual v1");
        assert_eq!(restored.last_source, "restore");
        assert_eq!(restored.history[0].summary, "AI v2");

        // 4. ui_lang propagation across remaining AI assist commands
        let check_lang = |listener: TcpListener, expected: &'static str, name: &'static str, data: Value| {
            tokio::spawn(async move {
                let (socket, body) = receive(&listener).await;
                let system = body["messages"][0]["content"].as_str().unwrap_or_default();
                assert!(system.contains(expected), "{name} system prompt missing {expected}: {system}");
                let payload = json!({
                    "model": "mock",
                    "choices": [{ "finish_reason": "stop", "message": { "content": data.to_string() } }]
                }).to_string();
                reply(socket, "application/json", &payload).await;
            })
        };
        let (l, c) = mock().await;
        let s = check_lang(l, "Use English", "suggest_debug_watches", json!({"summary":"s","suggestions":[]}));
        assert!(suggest_debug_watches_in_lang_with_config(&host, &hub, async { Ok(c) }, "w-en".into(), "g".into(), Some("en"), RemoteApproval::default()).await.unwrap().ok);
        s.await.unwrap();
        let (l, c) = mock().await;
        let s = check_lang(l, "in Traditional Chinese", "analyze_debug_trace", json!({"summary":"s","hypotheses":[],"suggested_watches":[],"cautions":[]}));
        assert!(analyze_debug_trace_in_lang_with_config(&host, &hub, async { Ok(c) }, "t-tw".into(), Some("q".into()), None, Some("zh-TW"), RemoteApproval::default()).await.unwrap().ok);
        s.await.unwrap();
        let (l, c) = mock().await;
        let s = check_lang(l, "in Simplified Chinese", "filter_choices", json!({"summary":"s","matches":[]}));
        assert!(filter_choices_in_lang_with_config(&host, &hub, async { Ok(c) }, "f-cn".into(), "g".into(), Some("zh-CN"), RemoteApproval::default()).await.unwrap().ok);
        s.await.unwrap();
        let (l, c) = mock().await;
        let s = check_lang(l, "in Korean", "draft_key_macro", json!({"summary":"s","sequence":"1","explanation":"e","cautions":[]}));
        assert!(draft_key_macro_in_lang_with_config(&host, &hub, async { Ok(c) }, "m-ko".into(), "g".into(), Some("ko"), RemoteApproval::default()).await.unwrap().ok);
        s.await.unwrap();
    }

    #[tokio::test]
    async fn phase_two_semantic_search_ranks_embeddings_and_falls_back_on_404() {
        use emuera_tauri::commands::semantic_search_log_with_config;
        let game = fixture("PRINTL Alpha\nPRINTL first\nPRINTL second\nPRINTL third\nPRINTL Beta\nINPUT");
        let host = phase_two_host(&game);
        let hub = AiHub::default();
        for missing in [false, true] {
            let (listener, config) = mock().await;
            let server = tokio::spawn(async move {
                let (mut socket, request) = receive(&listener).await;
                assert_eq!(request["input"][0], "Alpha");
                if missing {
                    socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                } else {
                    let data: Vec<_> = request["input"].as_array().unwrap().iter().enumerate().map(|(index, text)|
                        json!({"index": index, "embedding": if text.as_str().unwrap().contains("Alpha") {
                            [1, 0]
                        } else { [0, 1] }})).collect();
                    reply(socket, "application/json", &json!({"model":"mock", "data":data}).to_string()).await;
                }
            });
            let result = semantic_search_log_with_config(&host, &hub, async { Ok(config) },
                "search".into(), "Alpha".into(), Some(1), RemoteApproval::default()).await.unwrap();
            assert!(result.ok, "{result:?}");
            assert_eq!(result.fallback_used.as_deref(), missing.then_some("keyword_ngram"));
            let data = result.data.unwrap();
            assert_eq!(data["mode"], if missing { "keyword_ngram" } else { "embeddings" });
            assert_eq!(data["hits"].as_array().unwrap().len(), 1);
            assert_eq!(data["hits"][0]["line_index"], 0);
            assert!(data["hits"][0]["preview"].as_str().unwrap().contains("Alpha"));
            assert_eq!(hub.traces()[0].fallback_reason.is_some(), missing);
            server.await.unwrap();
        }
    }

    fn make_test_png_1x1() -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xFFFF_FFFFu32;
            for &b in data {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            !crc
        }
        fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(tag);
            out.extend_from_slice(data);
            let mut crc_input = Vec::with_capacity(4 + data.len());
            crc_input.extend_from_slice(tag);
            crc_input.extend_from_slice(data);
            out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        }
        let raw = [0u8, 255, 0, 0, 255];
        let mut s1 = 1u32;
        let mut s2 = 0u32;
        for &b in &raw {
            s1 = (s1 + u32::from(b)) % 65521;
            s2 = (s2 + s1) % 65521;
        }
        let adler = (s2 << 16) | s1;
        let mut idat = vec![0x78, 0x01, 0x01, 5, 0, 0xFA, 0xFF];
        idat.extend_from_slice(&raw);
        idat.extend_from_slice(&adler.to_be_bytes());

        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        push_chunk(&mut png, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
        push_chunk(&mut png, b"IDAT", &idat);
        push_chunk(&mut png, b"IEND", &[]);
        png
    }

    async fn receive_http(listener: &TcpListener) -> (tokio::net::TcpStream, String, String, serde_json::Value) {
        use tokio::io::AsyncReadExt;
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let header_end = loop {
            let mut chunk = [0u8; 4096];
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0, "unexpected EOF waiting for HTTP headers");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let headers = String::from_utf8_lossy(&buf[..header_end]);
        let mut lines = headers.lines();
        let req_line = lines.next().unwrap_or_default().to_string();
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        let content_len = lines
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        while buf.len() < header_end + content_len {
            let mut chunk = [0u8; 4096];
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0, "unexpected EOF waiting for HTTP body");
            buf.extend_from_slice(&chunk[..n]);
        }
        let body = if content_len > 0 {
            serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap_or(serde_json::Value::Null)
        } else {
            serde_json::Value::Null
        };
        (socket, method, path, body)
    }

    async fn receive_comfy_http(listener: &TcpListener) -> (tokio::net::TcpStream, String, String, serde_json::Value) {
        loop {
            let (mut socket, method, path, body) = receive_http(listener).await;
            if method == "GET" && path.starts_with("/ws?") {
                let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                continue;
            }
            return (socket, method, path, body);
        }
    }

    async fn reply_http(mut socket: tokio::net::TcpStream, content_type: &str, body: &[u8]) {
        use tokio::io::AsyncWriteExt;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(body).await.unwrap();
    }

    #[tokio::test]
    async fn comfyui_panel_auto_prompt_and_session_cache() {
        use emuera_llm::{ComfyGenerateRequest, ComfyUiConfig};
        use emuera_tauri::commands::{
            generate_comfyui_image_with_config, list_comfyui_checkpoints_with_config,
        };

        let (llm_listener, mut config) = mock().await;
        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let saved_dir = TempDir::new();
        config.comfyui = ComfyUiConfig {
            enabled: true,
            base_url: format!("http://{comfy_addr}"),
            checkpoint: "model_a.safetensors".into(),
            style_prefix: "masterpiece".into(),
            default_negative: "lowres".into(),
            free_vram_after: true,
            ..ComfyUiConfig::default()
        };

        let png = make_test_png_1x1();
        let png_for_server = png.clone();
        let llm_server = tokio::spawn(async move {
            let (socket, body) = receive(&llm_listener).await;
            assert!(body["messages"][1]["content"].as_str().unwrap().contains("昼の森"));
            let inner = json!({
                "prompt": "forest clearing, sunlight",
                "negative": "blurry",
                "summary_ja": "森の広場"
            })
            .to_string();
            reply(socket, "application/json", &json!({"choices":[{"message":{"content": inner}}]}).to_string()).await;
        });

        let comfy_server = tokio::spawn(async move {
            // 1. GET /object_info/CheckpointLoaderSimple
            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/object_info/CheckpointLoaderSimple"));
            let ckpts = json!({
                "CheckpointLoaderSimple": {
                    "input": { "required": { "ckpt_name": [["model_a.safetensors", "model_b.safetensors"]] } }
                }
            });
            reply_http(sock, "application/json", ckpts.to_string().as_bytes()).await;

            // 2. POST /prompt
            let (sock, method, path, body) = receive_comfy_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("POST", "/prompt"));
            assert_eq!(body["prompt"]["1"]["inputs"]["ckpt_name"], "model_a.safetensors");
            let pos = body["prompt"]["2"]["inputs"]["text"].as_str().unwrap();
            assert!(pos.contains("masterpiece") && pos.contains("forest clearing, sunlight"), "{pos}");
            let neg = body["prompt"]["3"]["inputs"]["text"].as_str().unwrap();
            assert!(neg.contains("lowres") && neg.contains("blurry"), "{neg}");
            reply_http(sock, "application/json", br#"{"prompt_id":"p-1"}"#).await;

            // 3. GET /history/p-1
            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/history/p-1"));
            let hist = json!({
                "p-1": {
                    "outputs": {
                        "9": { "images": [{ "filename": "out.png", "subfolder": "", "type": "output" }] }
                    }
                }
            });
            reply_http(sock, "application/json", hist.to_string().as_bytes()).await;

            // 4. GET /view?...
            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!(method, "GET");
            assert!(path.starts_with("/view?"), "{path}");
            reply_http(sock, "image/png", &png_for_server).await;

            // 5. POST /free
            let (sock, method, path, body) = receive_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("POST", "/free"));
            assert_eq!(body["unload_models"], true);
            reply_http(sock, "application/json", b"{}").await;
        });

        let hub = AiHub::default();
        let ckpts = list_comfyui_checkpoints_with_config(
            &hub,
            &saved_dir.0.join("missing.json"),
            config.comfyui.clone(),
            RemoteApproval::default(),
        )
        .await
        .unwrap();
        assert_eq!(ckpts.data.unwrap(), vec!["model_a.safetensors", "model_b.safetensors"]);

        let (_game, host, _snap) = script_host("PRINTL test\nWAIT");
        let events = std::sync::Arc::new(Mutex::new(Vec::new()));
        let events_tx = events.clone();
        let outcome = generate_comfyui_image_with_config(
            &host,
            &hub,
            async { Ok(config.clone()) },
            "panel-1".into(),
            ComfyGenerateRequest::default(),
            true,
            Some("昼の森".into()),
            RemoteApproval::default(),
            move |ev| events_tx.lock().unwrap().push(ev),
        )
        .await
        .unwrap();
        assert!(outcome.ok, "{:?}", outcome.error);
        let img = outcome.data.unwrap();
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.summary_ja.as_deref(), Some("森の広場"));
        assert!(events.lock().unwrap().iter().any(|e| e.stage == "prompting"));
        assert_eq!(hub.get_comfy_image(&img.id).unwrap().0, png);
        assert_eq!(hub.list_comfy_images().len(), 1);
        hub.clear_comfy_images();
        assert!(hub.list_comfy_images().is_empty());
        assert!(hub.get_comfy_image(&img.id).is_none());

        llm_server.await.unwrap();
        comfy_server.await.unwrap();
    }

    #[tokio::test]
    async fn script_llm_image_loads_sprite_and_serves_asset() {
        use emuera_llm::ComfyUiConfig;
        let (_game, host, _snap) = script_host(
            r#"
WAIT
PRINTFORML ready={LLM_IMAGE_READY()}
LLM_IMAGE "sunny beach", 5, "BEACH_IMG", "dark", 512, 512, 42
PRINTFORML status={RESULT}
HTML_PRINT "<img src='BEACH_IMG'>"
WAIT"#,
        );
        let batch = host
            .call(|session| {
                session.set_comfyui_enabled(true);
                Ok(session.submit_text_input(String::new(), false, false))
            })
            .unwrap();
        let id = batch.pending_async.unwrap().request_id;
        assert!(batch.pending_input.is_none());

        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let config = LlmConfig {
            comfyui: ComfyUiConfig {
                enabled: true,
                base_url: format!("http://{comfy_addr}"),
                checkpoint: "model_a.safetensors".into(),
                free_vram_after: false,
                ..ComfyUiConfig::default()
            },
            ..LlmConfig::default()
        };
        let png = make_test_png_1x1();
        let png_for_server = png.clone();
        let server = tokio::spawn(async move {
            let (sock, method, path, body) = receive_comfy_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("POST", "/prompt"));
            assert!(body["prompt"]["2"]["inputs"]["text"].as_str().unwrap().contains("sunny beach"));
            assert_eq!(body["prompt"]["5"]["inputs"]["seed"], 42);
            reply_http(sock, "application/json", br#"{"prompt_id":"p-script"}"#).await;

            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/history/p-script"));
            let hist = json!({
                "p-script": {
                    "outputs": { "9": { "images": [{ "filename": "s.png", "subfolder": "", "type": "output" }] } }
                }
            });
            reply_http(sock, "application/json", hist.to_string().as_bytes()).await;

            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!(method, "GET");
            assert!(path.starts_with("/view?"), "{path}");
            reply_http(sock, "image/png", &png_for_server).await;
        });

        let hub = AiHub::default();
        let outcome = resolve_script(&host, &hub, config, id, None).await;
        assert!(outcome.ok, "{:?}", outcome.error);
        let done = outcome.data.unwrap();
        assert!(done.pending_input.is_some());
        let log = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log.contains("ready=1") && log.contains("status=0"), "{log}");

        let asset = host
            .call(|session| Ok(handle_emuera_asset_request(session, "/sprite/BEACH_IMG", 1)))
            .unwrap();
        assert_eq!(asset.status, 200);
        assert_eq!(asset.content_type, "image/png");
        assert!(asset.body.starts_with(b"\x89PNG\r\n\x1a\n"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn comfyui_remote_policy_and_interrupt_cancellation() {
        use emuera_llm::{ComfyGenerateRequest, ComfyUiConfig, RemotePolicy};
        use emuera_tauri::commands::{
            generate_comfyui_image_with_config, list_comfyui_checkpoints_with_config,
        };

        let saved_dir = TempDir::new();
        let hub = AiHub::default();
        let (_game, host, _snap) = script_host("PRINTL test\nWAIT");

        let blocked_cfg = ComfyUiConfig {
            enabled: true,
            base_url: "https://comfy.example.com:8188".into(),
            remote_policy: RemotePolicy::LocalOnly,
            ..ComfyUiConfig::default()
        };
        let blocked = list_comfyui_checkpoints_with_config(
            &hub,
            &saved_dir.0.join("missing.json"),
            blocked_cfg,
            RemoteApproval::default(),
        )
        .await
        .unwrap();
        assert!(!blocked.ok && blocked.blocked_remote);

        let confirm_llm = LlmConfig {
            comfyui: ComfyUiConfig {
                enabled: true,
                base_url: "https://comfy.example.com:8188".into(),
                remote_policy: RemotePolicy::ConfirmRemote,
                ..ComfyUiConfig::default()
            },
            ..LlmConfig::default()
        };
        let confirm = generate_comfyui_image_with_config(
            &host,
            &hub,
            async { Ok(confirm_llm) },
            "panel-confirm".into(),
            ComfyGenerateRequest { prompt: "cat in rain".into(), ..Default::default() },
            false,
            None,
            RemoteApproval::default(),
            |_| {},
        )
        .await
        .unwrap();
        let preview = confirm.needs_confirmation.expect("expected confirmation");
        assert!(preview.preview.contains("cat in rain"));

        // Cancellation sends POST /interrupt
        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let cancel_cfg = LlmConfig {
            comfyui: ComfyUiConfig {
                enabled: true,
                base_url: format!("http://{comfy_addr}"),
                checkpoint: "model_a.safetensors".into(),
                free_vram_after: false,
                ..ComfyUiConfig::default()
            },
            ..LlmConfig::default()
        };
        let (started_tx, started_rx) = oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (sock, method, path, _) = receive_comfy_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("POST", "/prompt"));
            reply_http(sock, "application/json", br#"{"prompt_id":"p-cancel"}"#).await;

            let mut started_tx = Some(started_tx);
            let mut saw_interrupt = false;
            while !saw_interrupt {
                let (sock, method, path, _body) = receive_http(&comfy_listener).await;
                if method == "GET" && path == "/history/p-cancel" {
                    reply_http(sock, "application/json", b"{}").await;
                    if let Some(tx) = started_tx.take() {
                        let _ = tx.send(());
                    }
                } else if method == "POST" && path == "/interrupt" {
                    reply_http(sock, "application/json", b"{}").await;
                    saw_interrupt = true;
                } else {
                    panic!("unexpected request {method} {path}");
                }
            }
        });

        let inference = generate_comfyui_image_with_config(
            &host,
            &hub,
            async { Ok(cancel_cfg) },
            "panel-cancel".into(),
            ComfyGenerateRequest { prompt: "night sky".into(), ..Default::default() },
            false,
            None,
            RemoteApproval::default(),
            |_| {},
        );
        let probe = async {
            started_rx.await.unwrap();
            assert!(hub.cancel("panel-cancel"));
        };
        let (cancelled, ()) = tokio::join!(inference, probe);
        let cancelled = cancelled.unwrap();
        assert!(cancelled.cancelled && cancelled.data.is_none());
        server.await.unwrap();
    }

    #[cfg(windows)]
    fn build_store_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data) in entries {
            let lfh_offset = out.len() as u32;
            let crc = crc32fast::hash(data);
            let nb = name.as_bytes();
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(nb);
            out.extend_from_slice(data);

            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&lfh_offset.to_le_bytes());
            cd.extend_from_slice(nb);
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_be_bytes());
        // Fix cd_size endianness right below:
        let len = out.len();
        out[len - 4..len].copy_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[cfg(windows)]
    async fn reply_redirect(mut socket: tokio::net::TcpStream, location: &str) {
        use tokio::io::AsyncWriteExt;
        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    }

    // Self-update replaces the Windows build only (`can_self_update` is false elsewhere).
    #[cfg(windows)]
    #[tokio::test]
    async fn updater_manual_check_sha256_redirect_replace_and_cleanup() {
        use emuera_tauri::updater::{
            UpdaterClient, UpdaterState, apply_update_with, check_for_updates_with,
            cleanup_old_update_files_in,
        };
        use sha2::{Digest, Sha256};

        let zip_bytes = build_store_zip(&[
            ("emuera-rs-v0.1.5-windows-x64/emuera-tauri.exe", b"MZ-v015-tauri"),
            ("emuera-rs-v0.1.5-windows-x64/emuera-cli.exe", b"MZ-v015-cli"),
            ("emuera-rs-v0.1.5-windows-x64/LLM_GUIDE.md", b"# guide v0.1.5"),
            ("emuera-rs-v0.1.5-windows-x64/README.ja.md", b"# readme ja v0.1.5"),
        ]);
        let actual_sha: String = Sha256::digest(&zip_bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        let install_dir = TempDir::new();
        let exe_path = install_dir.0.join("emuera-tauri.exe");
        let cli_path = install_dir.0.join("emuera-cli.exe");
        let readme_ja_path = install_dir.0.join("README.ja.md");
        fs::write(&exe_path, b"MZ-v014-tauri").unwrap();
        fs::write(&cli_path, b"MZ-v014-cli").unwrap();
        fs::write(&readme_ja_path, b"# readme ja v0.1.4").unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let latest_url = format!("{base}/latest");
        let dl_redirect_url = format!("{base}/redirect");
        let dl_final_url = format!("{base}/download/emuera-rs-v0.1.5-windows-x64.zip");

        let sha_for_server = actual_sha.clone();
        let zip_for_server = zip_bytes.clone();
        let server = tokio::spawn(async move {
            let release_json = |digest: &str| {
                json!({
                    "tag_name": "v0.1.5",
                    "name": "v0.1.5",
                    "body": "## v0.1.5\n- 改善",
                    "html_url": "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.5",
                    "published_at": "2026-12-04T00:00:00Z",
                    "assets": [{
                        "name": "emuera-rs-v0.1.5-windows-x64.zip",
                        "browser_download_url": dl_redirect_url,
                        "size": zip_for_server.len(),
                        "digest": format!("sha256:{digest}"),
                    }]
                })
                .to_string()
            };

            // 1. Check when already up-to-date
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/latest"));
            reply_http(sock, "application/json", release_json(&sha_for_server).as_bytes()).await;

            // 2. Check with mismatched digest (expect apply failure & no file mutation)
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/latest"));
            reply_http(sock, "application/json", release_json(&"0".repeat(64)).as_bytes()).await;

            // 3. Apply #1 downloads from redirect -> asset, then fails SHA check
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/redirect"));
            reply_redirect(sock, &dl_final_url).await;
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/download/emuera-rs-v0.1.5-windows-x64.zip"));
            reply_http(sock, "application/zip", &zip_for_server).await;

            // 4. Check with real SHA-256
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/latest"));
            reply_http(sock, "application/json", release_json(&sha_for_server).as_bytes()).await;

            // 5. Apply #2 downloads via redirect -> valid ZIP -> applies
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/redirect"));
            reply_redirect(sock, &dl_final_url).await;
            let (sock, method, path, _) = receive_http(&listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/download/emuera-rs-v0.1.5-windows-x64.zip"));
            reply_http(sock, "application/zip", &zip_for_server).await;
        });

        let client = UpdaterClient::for_test_loopback(latest_url).unwrap();
        let state = UpdaterState::default();

        // 1. Up-to-date check
        let up_to_date = check_for_updates_with(&client, &state, "0.1.5", &exe_path).await.unwrap();
        assert!(!up_to_date.update_available);

        // 2-3. SHA mismatch rejection leaves files unchanged
        let bad_chk = check_for_updates_with(&client, &state, "0.1.4", &exe_path).await.unwrap();
        assert!(bad_chk.update_available && bad_chk.can_self_update);
        let bad_err = apply_update_with(&client, &state, "v0.1.5", &exe_path, |_| {})
            .await
            .unwrap_err();
        assert!(bad_err.contains("SHA-256"), "{bad_err}");
        assert_eq!(fs::read(&exe_path).unwrap(), b"MZ-v014-tauri");

        // 4-5. Valid update via redirect + replacement + cleanup
        let good_chk = check_for_updates_with(&client, &state, "0.1.4", &exe_path).await.unwrap();
        assert_eq!(good_chk.expected_sha256.as_deref(), Some(actual_sha.as_str()));
        assert!(good_chk.can_self_update);

        let stages = std::sync::Arc::new(Mutex::new(Vec::new()));
        let stages_tx = stages.clone();
        let applied = apply_update_with(&client, &state, "v0.1.5", &exe_path, move |ev| {
            stages_tx.lock().unwrap().push(ev.stage);
        })
        .await
        .unwrap();
        assert_eq!(applied.updated_version, "0.1.5");
        assert!(applied.replaced_files.contains(&"emuera-tauri.exe".to_owned()));
        assert_eq!(fs::read(&exe_path).unwrap(), b"MZ-v015-tauri");
        assert_eq!(fs::read(&cli_path).unwrap(), b"MZ-v015-cli");
        assert_eq!(fs::read(install_dir.0.join("LLM_GUIDE.md")).unwrap(), b"# guide v0.1.5");
        assert_eq!(fs::read(&readme_ja_path).unwrap(), b"# readme ja v0.1.5");
        assert!(install_dir.0.join("emuera-tauri.exe.old").exists());
        assert!(install_dir.0.join("README.ja.md.old").exists());

        let recorded_stages = stages.lock().unwrap().clone();
        for required in ["downloading", "verifying", "extracting", "applying"] {
            assert!(recorded_stages.iter().any(|s| s == required), "{recorded_stages:?}");
        }

        cleanup_old_update_files_in(&exe_path);
        assert!(!install_dir.0.join("emuera-tauri.exe.old").exists());
        assert!(!install_dir.0.join("emuera-cli.exe.old").exists());
        assert!(!install_dir.0.join("README.ja.md.old").exists());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn list_comfyui_models_with_config_and_remote_policy() {
        use emuera_llm::{ComfyUiConfig, RemotePolicy};
        use emuera_tauri::commands::list_comfyui_models_with_config;

        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for expected in [
                "/object_info/CheckpointLoaderSimple",
                "/object_info/UNETLoader",
                "/object_info/CLIPLoader",
                "/object_info/DualCLIPLoader",
                "/object_info/VAELoader",
                "/object_info/KSampler",
                "/object_info/LoraLoader",
            ] {
                let (sock, method, path, _) = receive_http(&comfy_listener).await;
                assert_eq!((method.as_str(), path.as_str()), ("GET", expected));
                let body = match expected {
                    "/object_info/CheckpointLoaderSimple" => json!({
                        "CheckpointLoaderSimple": { "input": { "required": { "ckpt_name": [["illustrious.safetensors"]] } } }
                    }),
                    "/object_info/UNETLoader" => json!({
                        "UNETLoader": { "input": { "required": {
                            "unet_name": [["flux1-dev.safetensors"]],
                            "weight_dtype": [["default", "fp8_e4m3fn"]]
                        } } }
                    }),
                    "/object_info/CLIPLoader" => json!({
                        "CLIPLoader": { "input": { "required": {
                            "clip_name": [["qwen_3_06b_base.safetensors"]],
                            "type": [["qwen_image", "lumina2"]]
                        } } }
                    }),
                    "/object_info/DualCLIPLoader" => json!({
                        "DualCLIPLoader": { "input": { "required": {
                            "clip_name1": [["clip_l.safetensors"]],
                            "type": [["flux", "sd3"]]
                        } } }
                    }),
                    "/object_info/VAELoader" => json!({
                        "VAELoader": { "input": { "required": { "vae_name": [["ae.safetensors"]] } } }
                    }),
                    "/object_info/KSampler" => json!({
                        "KSampler": { "input": { "required": {
                            "sampler_name": [["euler", "er_sde"]],
                            "scheduler": [["normal", "simple"]]
                        } } }
                    }),
                    "/object_info/LoraLoader" => json!({
                        "LoraLoader": { "input": { "required": {
                            "lora_name": [["anime_style.safetensors"]]
                        } } }
                    }),
                    _ => unreachable!(),
                };
                reply_http(sock, "application/json", body.to_string().as_bytes()).await;
            }
        });

        let saved_dir = TempDir::new();
        let hub = AiHub::default();
        let blocked = list_comfyui_models_with_config(
            &hub,
            &saved_dir.0.join("missing.json"),
            ComfyUiConfig {
                base_url: "https://comfy.example.invalid:8188".into(),
                remote_policy: RemotePolicy::LocalOnly,
                ..ComfyUiConfig::default()
            },
            RemoteApproval::default(),
        )
        .await
        .unwrap();
        assert!(!blocked.ok && blocked.blocked_remote);

        let ok = list_comfyui_models_with_config(
            &hub,
            &saved_dir.0.join("missing.json"),
            ComfyUiConfig {
                base_url: format!("http://{comfy_addr}"),
                ..ComfyUiConfig::default()
            },
            RemoteApproval::default(),
        )
        .await
        .unwrap();
        assert!(ok.ok, "{:?}", ok.error);
        let cat = ok.data.unwrap();
        assert_eq!(cat.checkpoints, vec!["illustrious.safetensors"]);
        assert_eq!(cat.unets, vec!["flux1-dev.safetensors"]);
        assert_eq!(cat.clips, vec!["qwen_3_06b_base.safetensors"]);
        assert_eq!(cat.clip_types, vec!["qwen_image", "lumina2"]);
        assert_eq!(cat.dual_clip_types, vec!["flux", "sd3"]);
        assert_eq!(cat.vaes, vec!["ae.safetensors"]);
        assert_eq!(cat.samplers, vec!["euler", "er_sde"]);
        assert_eq!(cat.schedulers, vec!["normal", "simple"]);
        assert_eq!(cat.loras, vec!["anime_style.safetensors"]);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn llm_demo_scene_illustration_112_generates_sprite_without_day_warning() {
        use emuera_llm::ComfyUiConfig;

        let demo_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/llm-demo");
        let save_dir = TempDir::new();
        let host = SessionHost::new(StartupArgs::default());
        let demo_for_load = demo_dir.clone();
        let save_for_load = save_dir.0.clone();
        let loaded = host
            .call(move |session| {
                session.set_comfyui_enabled(true);
                Ok(session.load_game(demo_for_load, Some(save_for_load), false))
            })
            .unwrap();
        assert_loaded(&loaded);

        // Start New Game (0) -> @OPENING WAIT -> "" -> @SHOW_SHOP INPUT -> "112" -> @場面挿絵生成 INPUTS
        let after_opening = host
            .call(|session| Ok(session.submit_text_input("0".into(), false, false)))
            .unwrap();
        assert!(after_opening.error.is_none(), "{:?}", after_opening.error);
        let at_shop = host
            .call(|session| Ok(session.submit_text_input(String::new(), false, false)))
            .unwrap();
        assert!(at_shop.error.is_none(), "{:?}", at_shop.error);
        let at_hint = host
            .call(|session| Ok(session.submit_text_input("112".into(), false, false)))
            .unwrap();
        assert!(at_hint.error.is_none(), "{:?}", at_hint.error);
        assert!(at_hint.warnings.is_empty(), "unexpected warnings: {:?}", at_hint.warnings);
        let log_before_hint = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log_before_hint.contains("1日目"), "{log_before_hint}");

        let batch = host
            .call(|session| Ok(session.submit_text_input(String::new(), false, false)))
            .unwrap();
        assert!(batch.error.is_none(), "{:?}", batch.error);
        let req_id = batch.pending_async.expect("LLM_IMAGE should yield pending_async").request_id;

        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let config = LlmConfig {
            comfyui: ComfyUiConfig {
                enabled: true,
                base_url: format!("http://{comfy_addr}"),
                checkpoint: "anima.safetensors".into(),
                clip_name: "JANIMA_v10_txt.safetensors".into(),
                clip_type: "stable_diffusion".into(),
                vae_name: "qwen_image_vae.safetensors".into(),
                free_vram_after: false,
                ..ComfyUiConfig::default()
            },
            ..LlmConfig::default()
        };
        let png = make_test_png_1x1();
        let png_for_server = png.clone();
        let server = tokio::spawn(async move {
            let (sock, method, path, body) = receive_comfy_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("POST", "/prompt"));
            assert_eq!(body["prompt"]["8"]["class_type"], "CLIPLoader");
            assert_eq!(body["prompt"]["9"]["class_type"], "VAELoader");
            reply_http(sock, "application/json", br#"{"prompt_id":"p-demo-112"}"#).await;

            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!((method.as_str(), path.as_str()), ("GET", "/history/p-demo-112"));
            let hist = json!({
                "p-demo-112": {
                    "outputs": { "7": { "images": [{ "filename": "demo.png", "subfolder": "", "type": "output" }] } }
                }
            });
            reply_http(sock, "application/json", hist.to_string().as_bytes()).await;

            let (sock, method, path, _) = receive_http(&comfy_listener).await;
            assert_eq!(method, "GET");
            assert!(path.starts_with("/view?"), "{path}");
            reply_http(sock, "image/png", &png_for_server).await;
        });

        let hub = AiHub::default();
        let outcome = resolve_script(&host, &hub, config, req_id, None).await;
        assert!(outcome.ok, "{:?}", outcome.error);
        let done = outcome.data.unwrap();
        assert!(done.error.is_none(), "{:?}", done.error);
        let log_after = host.call(|session| Ok(session.get_plain_log())).unwrap();
        assert!(log_after.contains("生成完了（スプライト：DEMO_SCENE ／ G:10）"), "{log_after}");

        let asset = host
            .call(|session| Ok(handle_emuera_asset_request(session, "/sprite/DEMO_SCENE", 1)))
            .unwrap();
        assert_eq!(asset.status, 200);
        assert_eq!(asset.content_type, "image/png");
        assert!(asset.body.starts_with(b"\x89PNG\r\n\x1a\n"));
        server.await.unwrap();
    }

    #[test]
    fn suggest_comfyui_preset_ipc_covers_anima_flux_zimage_and_illustrious() {
        use emuera_llm::{ComfyLatentType, ComfyLoaderMode, ComfyModelCatalog};
        use emuera_tauri::commands::suggest_comfyui_preset;

        let catalog = ComfyModelCatalog {
            clips: vec![
                "JANIMA_v10_txt.safetensors".into(),
                "clip_l.safetensors".into(),
                "t5xxl_fp8_e4m3fn.safetensors".into(),
                "qwen_3_4b.safetensors".into(),
            ],
            vaes: vec!["ae.safetensors".into(), "qwen_image_vae.safetensors".into()],
            samplers: vec!["euler".into(), "er_sde".into(), "res_multistep".into()],
            schedulers: vec!["normal".into(), "simple".into()],
            ..Default::default()
        };

        let anima = suggest_comfyui_preset(
            ComfyLoaderMode::Checkpoint,
            r"ANIMA\JANIMA29b_V1.1_bf16.safetensors".into(),
            catalog.clone(),
        );
        assert!(anima.matched);
        assert_eq!(anima.clip_name, "JANIMA_v10_txt.safetensors");
        assert_eq!(anima.clip_type, "stable_diffusion");
        assert_eq!(anima.vae_name, "qwen_image_vae.safetensors");
        assert_eq!(anima.latent_type, ComfyLatentType::Standard);

        let flux = suggest_comfyui_preset(
            ComfyLoaderMode::Unet,
            r"flux\flux1-dev.safetensors".into(),
            catalog.clone(),
        );
        assert!(flux.matched);
        assert_eq!(flux.clip_name, "clip_l.safetensors");
        assert_eq!(flux.clip_name2, "t5xxl_fp8_e4m3fn.safetensors");
        assert_eq!(flux.vae_name, "ae.safetensors");
        assert_eq!(flux.latent_type, ComfyLatentType::Sd3);

        let zimg = suggest_comfyui_preset(
            ComfyLoaderMode::Unet,
            "z_image_turbo_bf16.safetensors".into(),
            catalog.clone(),
        );
        assert!(zimg.matched);
        assert_eq!(zimg.clip_name, "qwen_3_4b.safetensors");
        assert_eq!(zimg.clip_type, "lumina2");
        assert_eq!(zimg.vae_name, "ae.safetensors");
        assert_eq!(zimg.sampler_name, "res_multistep");
        assert_eq!(zimg.steps, Some(8));

        let ill = suggest_comfyui_preset(
            ComfyLoaderMode::Checkpoint,
            r"illustrious\waiIllustriousSDXL_v170.safetensors".into(),
            catalog,
        );
        assert!(ill.matched);
        assert!(ill.clip_name.is_empty() && ill.vae_name.is_empty());
        assert_eq!(ill.latent_type, ComfyLatentType::Standard);
    }

    #[tokio::test]
    async fn comfyui_saves_panel_and_script_images_under_variant_temp_dir() {
        use emuera_llm::ComfyUiConfig;
        use emuera_tauri::ai::COMFY_TEMP_DIR_NAME;
        use emuera_tauri::commands::generate_comfyui_image_with_config;

        let temp_base = TempDir::new();
        let temp_root = temp_base.0.join(COMFY_TEMP_DIR_NAME);
        let hub = AiHub::default();
        hub.set_comfy_temp_dirs(Some(temp_root.clone()), None);

        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let png = make_test_png_1x1();
        let png_srv = png.clone();
        let server = tokio::spawn(async move {
            for (job, fname) in [("p-panel", "panel.png"), ("p-script", "script.png")] {
                let (sock, method, path, _) = receive_comfy_http(&comfy_listener).await;
                assert_eq!((method.as_str(), path.as_str()), ("POST", "/prompt"));
                reply_http(sock, "application/json", json!({ "prompt_id": job }).to_string().as_bytes()).await;

                let (sock, method, path, _) = receive_http(&comfy_listener).await;
                assert_eq!((method.as_str(), path.as_str()), ("GET", format!("/history/{job}").as_str()));
                let hist = json!({
                    job: { "outputs": { "7": { "images": [{ "filename": fname, "subfolder": "", "type": "temp" }] } } }
                });
                reply_http(sock, "application/json", hist.to_string().as_bytes()).await;

                let (sock, method, path, _) = receive_http(&comfy_listener).await;
                assert_eq!(method, "GET");
                assert!(path.contains("type=temp"), "{path}");
                reply_http(sock, "image/png", &png_srv).await;
            }
        });

        let config = LlmConfig {
            comfyui: ComfyUiConfig {
                enabled: true,
                base_url: format!("http://{comfy_addr}"),
                checkpoint: "model_a.safetensors".into(),
                free_vram_after: false,
                ..ComfyUiConfig::default()
            },
            ..LlmConfig::default()
        };

        // 1. Panel generation saves under <temp_root>/<fixture_dir_name>/
        let (panel_game, panel_host, _) = script_host("WAIT");
        let panel_variant = panel_game.0.file_name().unwrap().to_string_lossy().into_owned();
        let panel_res = generate_comfyui_image_with_config(
            &panel_host,
            &hub,
            async { Ok(config.clone()) },
            "panel-temp".into(),
            emuera_llm::ComfyGenerateRequest { prompt: "tea".into(), seed: Some(101), ..Default::default() },
            false,
            None,
            RemoteApproval::default(),
            |_| {},
        )
        .await
        .unwrap();
        let panel_img = panel_res.data.unwrap();
        let saved = PathBuf::from(panel_img.saved_path.expect("saved_path should be populated"));
        assert_eq!(saved.parent(), Some(temp_root.join(&panel_variant).as_path()));
        assert!(saved.file_name().unwrap().to_string_lossy().contains("_panel_seed101."));
        assert_eq!(fs::read(&saved).unwrap(), png);

        // 2. ERB LLM_IMAGE on examples/llm-demo saves under <temp_root>/llm-demo/
        let demo_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/llm-demo");
        let save_dir = TempDir::new();
        let demo_host = SessionHost::new(StartupArgs::default());
        let demo_load = demo_dir.clone();
        let save_load = save_dir.0.clone();
        assert_loaded(&demo_host.call(move |s| {
            s.set_comfyui_enabled(true);
            Ok(s.load_game(demo_load, Some(save_load), false))
        }).unwrap());
        let _ = demo_host.call(|s| Ok(s.submit_text_input("0".into(), false, false))).unwrap();
        let _ = demo_host.call(|s| Ok(s.submit_text_input(String::new(), false, false))).unwrap();
        let _ = demo_host.call(|s| Ok(s.submit_text_input("112".into(), false, false))).unwrap();
        let batch = demo_host.call(|s| Ok(s.submit_text_input(String::new(), false, false))).unwrap();
        let req_id = batch.pending_async.unwrap().request_id;
        let script_res = resolve_script(&demo_host, &hub, config, req_id, None).await;
        assert!(script_res.ok, "{:?}", script_res.error);

        let demo_temp_dir = temp_root.join("llm-demo");
        let files: Vec<PathBuf> = fs::read_dir(&demo_temp_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].file_name().unwrap().to_string_lossy().contains("_script_DEMO_SCENE_seed"));
        assert_eq!(fs::read(&files[0]).unwrap(), png);

        server.await.unwrap();
    }


    async fn reply_status(mut socket: TcpStream, status: &str, extra_headers: &str, body: &str) {
        let response = format!("HTTP/1.1 {status}
Content-Type: application/json
{extra_headers}Content-Length: {}
Connection: close

{body}", body.len());
        socket.write_all(response.as_bytes()).await.unwrap();
    }

    fn feature_request<'a>(config: &'a LlmConfig, id: &'a str, feature: &'static str, context: &'a str) -> AiRequest<'a> {
        AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false, config, id, feature, epoch: 1,
            allow_remote: false, confirm_token: None, context, redact: &[] }
    }

    #[tokio::test]
    async fn explain_diagnostic_uses_ui_language_and_reports_json_mode_fallback() {
        let (listener, mut config) = mock().await;
        config.api_key = "sk-fallback-secret".into();
        let hub = AiHub::default();
        let server = tokio::spawn(async move {
            let (socket, first) = receive(&listener).await;
            assert_eq!(first["response_format"]["type"], "json_schema");
            assert!(first["max_tokens"].as_u64().unwrap() >= 2048, "{first}");
            assert!(first["messages"][0]["content"].as_str().unwrap().contains("in English"));
            reply_status(socket, "400 Bad Request", "",
                r#"{"error":{"message":"response_format json_schema is not supported (sk-fallback-secret)"}}"#).await;
            let (socket, second) = receive(&listener).await;
            assert!(second.get("response_format").is_none(), "{second}");
            let instruction = second["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_owned();
            assert!(instruction.contains("JSON schema"));
            let content = json!({"summary":"s", "root_cause":"c", "patch_snippet":"p", "cautions":[]});
            chat_reply(socket, &format!("```json
{content}
```")).await;
        });
        let outcome = hub.explain_diagnostic(&feature_request(&config, "diag-en", "explain_diagnostic", "Warn: x"), Some("en")).await;
        server.await.unwrap();
        assert!(outcome.ok, "{outcome:?}");
        assert_eq!(outcome.data.as_ref().unwrap().root_cause, "c");
        assert_eq!(outcome.warnings.iter().map(|w| w.code.as_str()).collect::<Vec<_>>(), ["llm.warning.response_format_fallback"]);
        let trace = hub.traces().remove(0);
        assert_eq!(trace.warnings, outcome.warnings);
        let serialized = serde_json::to_string(&(trace, &outcome)).unwrap();
        assert!(!serialized.contains("sk-fallback-secret"), "{serialized}");
        assert!(!hub.circuit_status().paused);
    }

    #[tokio::test]
    async fn consecutive_transient_failures_open_the_circuit_with_structured_errors() {
        let (listener, config) = mock().await;
        let hub = AiHub::default();
        let server = tokio::spawn(async move {
            // Three calls, each one attempt plus two immediate (`Retry-After: 0`) retries.
            for _ in 0..9 {
                let (socket, _) = receive(&listener).await;
                reply_status(socket, "503 Service Unavailable", "Retry-After: 0
", r#"{"error":{"message":"loading"}}"#).await;
            }
        });
        for attempt in 1..=3 {
            let id = format!("sub-{attempt}");
            let outcome = hub.stream_text(&feature_request(&config, &id, "translate", "こんにちは"), "Translate", |_| {}).await;
            assert!(!outcome.ok);
            let detail = outcome.error_detail.as_ref().expect("structured error detail");
            assert_eq!(detail.kind, emuera_llm::LlmErrorKind::ServerError);
            assert_eq!(detail.recovery, Some(emuera_tauri::ui_error::RecoveryAction::Retry));
            assert_eq!(outcome.circuit_paused, attempt == 3, "attempt {attempt}");
        }
        server.await.unwrap();
        let status = hub.circuit_status();
        assert!(status.paused);
        assert_eq!(status.consecutive_failures, 3);
        let skipped: emuera_tauri::ai::AiCallOutcome<()> = emuera_tauri::commands::circuit_paused_outcome(7, &status);
        assert!(skipped.circuit_paused && !skipped.ok);
        let value = serde_json::to_value(&skipped).unwrap();
        assert_eq!(value["error_detail"]["message"]["code"], "llm.circuit.paused");
        assert_eq!(value["error_detail"]["recovery"], "retry");
        assert!(value["warnings"].as_array().unwrap().is_empty());
        assert!(!hub.reset_circuit().paused);
        assert!(hub.traces().iter().all(|trace| trace.error_detail.is_some()));
    }

    #[test]
    fn llm_memory_sidecar_failures_surface_as_warnings() {
        let (game, host, _) = script_host("SAVEDATA 0, \"t\"
LOADDATA 0
WAIT
@SHOW_SHOP
WAIT");
        for dir in [game.0.join("save00.sav.llm_mem.json"), game.0.join("sav").join("save00.sav.llm_mem.json")] {
            fs::create_dir_all(dir.join("blocker")).unwrap();
        }
        let hub = AiHub::default();
        let dir = game.0.clone();
        host.call(move |session| {
            session.set_llm_enabled(true);
            Ok(session.load_game(dir, None, false))
        }).unwrap();
        let warnings = emuera_tauri::commands::take_llm_warnings_with_host(&host, &hub).unwrap();
        let codes: Vec<_> = warnings.iter().map(|w| w.code.as_str()).collect();
        assert!(codes.contains(&"llm.memory.save_failed"), "{warnings:?}");
        assert!(codes.contains(&"llm.memory.load_failed"), "{warnings:?}");
        assert!(warnings.iter().all(|w| w.params[0].ends_with("save00.sav.llm_mem.json") && !w.fallback_ja.is_empty()));
        assert!(emuera_tauri::commands::take_llm_warnings_with_host(&host, &hub).unwrap().is_empty(), "drained once");
        let summary = hub.warning_summary();
        assert_eq!(summary.total, warnings.len());
        assert!(summary.groups.iter().all(|group| group.source == "llm_memory"));
    }

    #[test]
    fn diagnostic_context_includes_plus_minus_20_lines_and_related_definitions() {
        use emuera_core::ScriptPosition;
        let root = TempDir::new();
        fs::create_dir_all(root.0.join("erb")).unwrap();
        fs::create_dir_all(root.0.join("csv")).unwrap();
        root.write("erb/defs.erh", "#DIM SHARED_COUNTER\n");
        let mut lines = vec!["@SYSTEM_TITLE".to_owned(), "#DIM LOCAL_ITEM".to_owned()];
        for i in 3..=45 {
            if i == 25 {
                lines.push("CALL HELPER_PROC(SHARED_COUNTER, LOCAL_ITEM)".to_owned());
            } else {
                lines.push(format!("PRINTL line_{i}"));
            }
        }
        lines.push("INPUT".to_owned());
        lines.push("@HELPER_PROC(ARG, ARG:1)".to_owned());
        lines.push("RETURN ARG + ARG:1".to_owned());
        root.write("erb/main.erb", &lines.join("\n"));

        let mut session = AppSession::new();
        assert_loaded(&session.load_game(root.0.clone(), None, false));
        let mut snap = session.snapshot_diagnostic_context(Some(&ScriptPosition::new("erb/main.erb", 25)), 20);
        assert_eq!(snap.excerpt_start_line, 5);
        assert!(snap.source_excerpt.contains("5: PRINTL line_5"), "{}", snap.source_excerpt);
        assert!(snap.source_excerpt.contains("45: PRINTL line_45"), "{}", snap.source_excerpt);

        snap.related_definitions = session.collect_related_definitions(
            "関数 @HELPER_PROC の引数エラー",
            Some(&ScriptPosition::new("erb/main.erb", 25)),
            &snap.source_excerpt,
            12,
        );
        assert!(snap.related_definitions.iter().any(|d| d == "var #DIM SHARED_COUNTER"), "{:?}", snap.related_definitions);
        assert!(snap.related_definitions.iter().any(|d| d == "local #DIM LOCAL_ITEM"), "{:?}", snap.related_definitions);
        assert!(snap.related_definitions.iter().any(|d| d.starts_with("func ") && d.contains("@HELPER_PROC(ARG, ARG:1)")), "{:?}", snap.related_definitions);

        let composed = emuera_tauri::diag_patch::compose_diagnostic_context(&emuera_tauri::diag_patch::DiagnosticPrompt {
            title: &snap.title,
            level: "Error",
            message: "関数 @HELPER_PROC の引数エラー",
            file: snap.resolved_file.as_deref(),
            excerpt: &snap.source_excerpt,
            analysis: "",
            has_function_excerpt: false,
            related: &[],
            related_omitted: 0,
            related_definitions: &snap.related_definitions,
        });
        assert!(composed.contains("Related definitions (#DIM / #DIMS / function signatures):"), "{composed}");
        assert!(composed.contains("- var #DIM SHARED_COUNTER\n"), "{composed}");
        assert!(composed.contains("- local #DIM LOCAL_ITEM\n"), "{composed}");
    }

    #[tokio::test]
    async fn image_prompt_profile_overrides_structured_json_for_scene_prompt() {
        use emuera_llm::LlmProfileOverride;
        use emuera_tauri::commands::generate_scene_prompt_with_config;

        let (game, host, _) = script_host("PRINTL カフェで珈琲を飲んだ\nINPUT");
        let _ = game;
        let (structured_listener, mut config) = mock().await;
        let (image_listener, image_cfg) = mock().await;
        let seen_models = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));

        let seen_s = seen_models.clone();
        let s_srv = tokio::spawn(async move {
            let (sock, body) = receive(&structured_listener).await;
            seen_s.lock().unwrap().push(body["model"].as_str().unwrap().to_owned());
            let inner = json!({"prompt":"cafe","negative":"","summary_ja":"カフェ"}).to_string();
            chat_reply(sock, &inner).await;
        });
        let seen_i = seen_models.clone();
        let i_srv = tokio::spawn(async move {
            let (sock, body) = receive(&image_listener).await;
            seen_i.lock().unwrap().push(body["model"].as_str().unwrap().to_owned());
            let inner = json!({"prompt":"cafe, warm light","negative":"","summary_ja":"暖かいカフェ"}).to_string();
            chat_reply(sock, &inner).await;
        });

        config.profiles.insert("structured_json".into(), LlmProfileOverride {
            model: Some("structured-model".into()),
            ..Default::default()
        });
        let hub = AiHub::default();
        let out_fallback = generate_scene_prompt_with_config(
            &host, &hub, async { Ok(config.clone()) }, "ip-fallback".into(), None, RemoteApproval::default(),
        ).await.unwrap();
        assert!(out_fallback.ok, "{:?}", out_fallback.error);
        s_srv.await.unwrap();

        config.profiles.insert("image_prompt".into(), LlmProfileOverride {
            base_url: Some(image_cfg.base_url),
            model: Some("image-prompt-model".into()),
            ..Default::default()
        });
        let out_override = generate_scene_prompt_with_config(
            &host, &hub, async { Ok(config) }, "ip-override".into(), None, RemoteApproval::default(),
        ).await.unwrap();
        assert!(out_override.ok, "{:?}", out_override.error);
        i_srv.await.unwrap();

        assert_eq!(*seen_models.lock().unwrap(), vec!["structured-model", "image-prompt-model"]);
    }

    #[test]
    fn open_comfyui_temp_dir_creates_variant_dir_and_launches_without_shell() {
        use emuera_tauri::ai::COMFY_TEMP_DIR_NAME;
        use emuera_tauri::commands::open_comfyui_temp_dir_with;
        use emuera_tauri::editor_open::Launcher;
        use std::path::Path;

        struct Rec(Vec<(PathBuf, Vec<String>, PathBuf)>);
        impl Launcher for Rec {
            fn launch(&mut self, program: &Path, args: &[String], cwd: &Path) -> std::io::Result<()> {
                self.0.push((program.to_path_buf(), args.to_vec(), cwd.to_path_buf()));
                Ok(())
            }
        }

        let (_game, host, _) = script_host("INPUT");
        let temp_base = TempDir::new();
        let temp_root = temp_base.0.join(COMFY_TEMP_DIR_NAME);
        let hub = AiHub::default();
        hub.set_comfy_temp_dirs(Some(temp_root.clone()), None);

        let mut rec = Rec(Vec::new());
        let opened = open_comfyui_temp_dir_with(&host, &hub, &mut rec).unwrap();
        let opened_path = PathBuf::from(&opened);
        assert!(opened_path.is_dir(), "{opened}");
        assert!(opened_path.starts_with(&temp_root), "{opened}");
        assert_eq!(rec.0.len(), 1);
        assert_eq!(rec.0[0].1, vec![opened]);
    }

    #[tokio::test]
    async fn comfyui_ws_progress_events_and_temp_rotation() {
        use emuera_llm::{ComfyGenerateRequest, ComfyUiConfig};
        use emuera_tauri::ai::COMFY_TEMP_DIR_NAME;
        use emuera_tauri::commands::generate_comfyui_image_with_config;

        fn ws_frame(payload: &str) -> Vec<u8> {
            let b = payload.as_bytes();
            let mut out = vec![0x81, b.len() as u8];
            out.extend_from_slice(b);
            out
        }

        let (_game, host, _) = script_host("INPUT");
        let temp_base = TempDir::new();
        let temp_root = temp_base.0.join(COMFY_TEMP_DIR_NAME);
        let hub = AiHub::default();
        hub.set_comfy_temp_dirs(Some(temp_root.clone()), None);

        let comfy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let comfy_addr = comfy_listener.local_addr().unwrap();
        let png = make_test_png_1x1();
        let server = tokio::spawn(async move {
            let ws_slot = std::sync::Arc::new(tokio::sync::Mutex::new(None::<TcpStream>));
            let sent_ws = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let done_view = std::sync::Arc::new(tokio::sync::Notify::new());
            let mut handles = Vec::new();
            for _ in 0..4 {
                let Ok((mut sock, _)) = comfy_listener.accept().await else { break };
                let ws_slot = ws_slot.clone();
                let sent_ws = sent_ws.clone();
                let png = png.clone();
                let done_view = done_view.clone();
                handles.push(tokio::spawn(async move {
                    use tokio::io::AsyncReadExt;
                    loop {
                        let mut buf = Vec::new();
                        let header_end = loop {
                            let mut chunk = [0u8; 4096];
                            let Ok(n) = sock.read(&mut chunk).await else { return };
                            if n == 0 { return; }
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break pos + 4;
                            }
                        };
                        let headers = String::from_utf8_lossy(&buf[..header_end]);
                        let req_line = headers.lines().next().unwrap_or_default().to_owned();
                        let mut parts = req_line.split_whitespace();
                        let _method = parts.next().unwrap_or_default();
                        let path = parts.next().unwrap_or_default().to_owned();
                        let content_len = headers.lines().find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                        }).unwrap_or(0);
                        while buf.len() < header_end + content_len {
                            let mut chunk = [0u8; 4096];
                            let Ok(n) = sock.read(&mut chunk).await else { return };
                            if n == 0 { return; }
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        if path.starts_with("/ws?") {
                            let upgrade = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";
                            let _ = sock.write_all(upgrade).await;
                            *ws_slot.lock().await = Some(sock);
                            return;
                        }
                        if path == "/prompt" {
                            let body = r#"{"prompt_id":"ws-rot"}"#;
                            let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n", body.len());
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(body.as_bytes()).await;
                        } else if path == "/history/ws-rot" {
                            let body = if !sent_ws.swap(true, std::sync::atomic::Ordering::SeqCst) {
                                if let Some(mut ws) = ws_slot.lock().await.take() {
                                    let _ = ws.write_all(&ws_frame(r#"{"type":"progress","data":{"value":2,"max":5,"prompt_id":"ws-rot"}}"#)).await;
                                    let _ = ws.write_all(&ws_frame(r#"{"type":"executing","data":{"prompt_id":"ws-rot","node":null}}"#)).await;
                                    let d = done_view.clone();
                                    tokio::spawn(async move { d.notified().await; drop(ws); });
                                }
                                "{}".to_owned()
                            } else {
                                json!({"ws-rot":{"outputs":{"7":{"images":[{"filename":"r.png","subfolder":"","type":"temp"}]}}}}).to_string()
                            };
                            let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n", body.len());
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(body.as_bytes()).await;
                        } else if path.starts_with("/view?") {
                            let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", png.len());
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&png).await;
                            done_view.notify_waiters();
                            return;
                        }
                    }
                }));
            }
            for h in handles { let _ = h.await; }
        });

        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev_tx = events.clone();
        let config = LlmConfig {
            comfyui: ComfyUiConfig {
                enabled: true,
                base_url: format!("http://{comfy_addr}"),
                checkpoint: "model_a.safetensors".into(),
                temp_max_files: 1,
                ..ComfyUiConfig::default()
            },
            ..LlmConfig::default()
        };
        let old_dir = {
            let (_, gd, title) = host.call(|s| Ok(s.variant_context())).unwrap();
            let v = emuera_tauri::ai::variant_folder_name(gd.as_deref(), &title);
            let d = temp_root.join(v);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("20200101_000001_000_panel_seed1.png"), b"old").unwrap();
            d
        };

        let out = generate_comfyui_image_with_config(
            &host, &hub, async { Ok(config) }, "ws-rot-req".into(),
            ComfyGenerateRequest { prompt: "night cafe".into(), seed: Some(9), ..Default::default() },
            false, None, RemoteApproval::default(),
            move |ev| ev_tx.lock().unwrap().push(ev),
        ).await.unwrap();
        assert!(out.ok, "{:?}", out.error);
        let evs = events.lock().unwrap().clone();
        assert!(evs.iter().any(|e| e.stage == "sampling" && e.step == Some(2) && e.max_steps == Some(5)), "{evs:?}");
        let remaining: Vec<_> = fs::read_dir(&old_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(remaining.len(), 1, "{remaining:?}");
        assert!(!remaining[0].starts_with("20200101_"), "{remaining:?}");
        server.abort();
    }
}
