use emuera_core::{Config, DiagnosticSink, RenameMap, ReplaceConfig, Sfmt19937, WarningLevel};
use emuera_data::{ConstantData, GameBase, VariableData};
use emuera_script::{
    ConsoleQuery, ErbLoadOptions, ErbLoader, ErbSourceFile, EvalContext, Expr, FunctionCode,
    HeaderFileLoader, HeaderLoadResult, HeadlessConsoleQuery, IdentifierDictionary, InstructionArg,
    LlmHistoryAddArg, LlmHistoryClearArg, LlmHistoryPopArg, LlmMemAddArg, LlmMemClearArg,
    LlmMemDeleteArg, LlmMemSearchArg,
    LlmRequestArg, ParseContext, ParsedLine, Program, UserCallExpr, Value, ValueType, VarsRef,
    build_instruction_arg, eval_expr, parse_expression_str, parse_line,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct HeaderDir(PathBuf);

impl HeaderDir {
    fn new(source: &str) -> Self {
        static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
        let mut path = std::env::temp_dir();
        loop {
            path.push(format!(
                "emuera-llm-opt-in-{}-{}",
                std::process::id(),
                NEXT_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    path.pop();
                }
                Err(e) => panic!("could not create test header directory: {e}"),
            }
        }
        let dir = Self(path);
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(source.as_bytes());
        std::fs::write(dir.0.join("llm.ERH"), bytes).unwrap();
        dir
    }
}

impl Drop for HeaderDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("llm.ERH"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

struct Fixture {
    config: Config,
    replace: ReplaceConfig,
    constant: ConstantData,
    vars: VariableData,
    idents: IdentifierDictionary,
    rng: Sfmt19937,
    diag: DiagnosticSink,
}

impl Fixture {
    fn load(source: &str) -> (Self, HeaderLoadResult) {
        let dir = HeaderDir::new(source);
        let config = Config::default();
        let replace = ReplaceConfig::default();
        let constant = ConstantData::new();
        let mut vars = VariableData::new(GameBase::default(), &constant, &replace);
        let mut idents = IdentifierDictionary::new(&config, &constant);
        let mut diag = DiagnosticSink::default();
        let result = HeaderFileLoader::load_header_files(
            &dir.0,
            &config,
            &replace,
            &RenameMap::default(),
            &constant,
            &mut vars,
            &mut idents,
            &mut diag,
        )
        .unwrap();
        (
            Self {
                config,
                replace,
                constant,
                vars,
                idents,
                rng: Sfmt19937::from_seed(1),
                diag,
            },
            result,
        )
    }

    fn eval_context<'a>(&'a mut self, console: &'a mut dyn ConsoleQuery) -> EvalContext<'a> {
        EvalContext {
            config: &self.config,
            replace: &self.replace,
            constant: &self.constant,
            vars: VarsRef::ReadWrite(&mut self.vars),
            rng: &mut self.rng,
            idents: &self.idents,
            diag: &mut self.diag,
            console,
            user_methods: None,
            current_function_key: None,
            private_var_defs: None,
            game_dir: None,
            position: None,
        }
    }

    fn parse_context(&mut self) -> ParseContext<'_> {
        ParseContext {
            config: &self.config,
            constant: &self.constant,
            idents: &self.idents,
            diag: &mut self.diag,
            allow_private_vars: None,
            position: None,
        }
    }

    fn parse_line(&mut self, line: &str) -> ParsedLine {
        parse_line(line, &self.config, &self.idents, &mut self.diag, None, false)
    }

    fn load_erb(&mut self, content: &str) -> Program {
        ErbLoader::load_erb_sources(
            &[ErbSourceFile {
                filename: "llm.ERB".to_owned(),
                content: content.to_owned(),
            }],
            &self.config,
            &self.replace,
            &RenameMap::default(),
            &self.constant,
            &mut self.vars,
            &mut self.idents,
            &mut self.diag,
            ErbLoadOptions {
                force_reduce_all: true,
                ..ErbLoadOptions::default()
            },
        )
        .unwrap()
    }

    fn assert_no_warnings(&self) {
        assert_eq!(self.diag.warnings(), &[]);
    }
}

#[test]
fn disabled_names_remain_available_to_existing_scripts() {
    let (mut fixture, result) =
        Fixture::load("#DEFINE LLM_READY 42\n#DIM LLM_CHAT\n#DIMS LLM_ESCAPE_HTML\n");
    assert!(!result.had_error);
    assert_eq!(
        (result.files_loaded, result.macros_added, result.vars_added),
        (1, 1, 2)
    );
    assert!(!fixture.idents.llm_enabled());
    assert!(fixture.idents.llm_exposed_vars().is_empty());
    assert!(fixture.idents.get_builtin_method("LLM_READY").is_none());
    assert!(fixture.idents.get_builtin_method("LLM_ESCAPE_HTML").is_none());

    let program = fixture.load_erb(
        "@LLM_JSON\n#FUNCTION\nRETURNF LLM_READY\n@MAIN\nLLM_CHAT = 7\nPRINTV LLM_JSON()\n",
    );
    let function = program.get_label(program.resolve_non_event("LLM_JSON").unwrap());
    assert_eq!(function.lines().len(), 1);
    let Some(InstructionArg::ReturnF(Some(returned))) =
        function.lines()[0].as_instruction().unwrap().arg.get()
    else {
        panic!("expected the user function to return its macro value");
    };
    let main = program.get_label(program.resolve_non_event("MAIN").unwrap());
    assert!(main.lines().iter().all(|line| !line.is_error()));

    let assignment = main.lines()[0].as_instruction().unwrap();
    assert_eq!(assignment.code, FunctionCode::Set);
    let Some(InstructionArg::Set(set)) = assignment.arg.get() else {
        panic!("expected a normal integer assignment");
    };
    let variable = parse_expression_str("LLM_CHAT", &mut fixture.parse_context()).unwrap();
    let string_var =
        parse_expression_str("LLM_ESCAPE_HTML", &mut fixture.parse_context()).unwrap();
    assert!(matches!(&string_var, Expr::Var(v) if v.value_type == ValueType::Str));
    let user_call = parse_expression_str("LLM_JSON()", &mut fixture.parse_context()).unwrap();
    assert!(matches!(user_call, Expr::UserCall(u) if u.name.as_ref() == "LLM_JSON"));

    let mut console = HeadlessConsoleQuery::default();
    let mut ctx = fixture.eval_context(&mut console);
    assert_eq!(eval_expr(returned, &mut ctx).unwrap(), Value::Int(42));
    assert_eq!(eval_expr(&string_var, &mut ctx).unwrap(), Value::Str(String::new()));
    let value = eval_expr(&set.rhs[0], &mut ctx).unwrap().as_int().unwrap();
    emuera_script::var_eval::set_var_int(&set.lhs, value, &mut ctx).unwrap();
    assert_eq!(eval_expr(&variable, &mut ctx).unwrap(), Value::Int(7));
    assert!(
        build_instruction_arg(FunctionCode::LLM_CHAT, r#""hi""#, &mut ctx, false).is_err()
    );
    assert!(matches!(
        fixture.parse_line(r#"LLM_CHAT "hi""#),
        ParsedLine::Instruction { code: FunctionCode::Set, .. }
    ));
    fixture.assert_no_warnings();
}

#[test]
fn header_directives_validate_order_and_entries() {
    let (fixture, result) = Fixture::load(
        "#LLM_ENABLE ; 有効化\n#LLM_EXPOSE cflag:好感度, TALENT:恋慕 ; コメント\n\
         #LLM_EXPOSE Name:\"愛称;別名,呼び名\", flag:進行度\n\
         #LLM_EXPOSE NICKNAME, MASTERNAME, MAXBASE:*, RELATION:*, CSTR:*\n",
    );
    assert!(!result.had_error);
    assert!(fixture.idents.llm_enabled());
    assert_eq!(
        fixture.idents.llm_exposed_vars(),
        &[
            ("CFLAG".into(), "好感度".into()),
            ("TALENT".into(), "恋慕".into()),
            ("NAME".into(), "愛称;別名,呼び名".into()),
            ("FLAG".into(), "進行度".into()),
            ("NICKNAME".into(), "*".into()),
            ("MASTERNAME".into(), "*".into()),
            ("MAXBASE".into(), "*".into()),
            ("RELATION".into(), "*".into()),
            ("CSTR".into(), "*".into()),
        ],
    );
    fixture.assert_no_warnings();

    for header in [
        "#LLM_EXPOSE CFLAG:好感度\n",
        "#LLM_EXPOSE CFLAG\n",
        "#LLM_ENABLE EXTRA\n",
        "#DEFINE LLM_READY 42\n#LLM_ENABLE\n",
        // A bad #DEFINE name stops the load at the next header line, like C#'s `noError` field.
        "#LLM_ENABLE\n#DEFINE LLM_READY 42\n#DEFINE AFTER 1\n",
        "#LLM_ENABLE\n#DIM LLM_CHAT\n",
        "#LLM_ENABLE\n#LLM_EXPOSE CFLAG:好感度, UNKNOWN:名前\n",
        "#LLM_ENABLE\n#LLM_EXPOSE CFLAG:   ; 名前なし\n",
        "#LLM_ENABLE\n#LLM_EXPOSE CFLAG:好感度, ; 余分なカンマ\n",
        "#LLM_ENABLE\n#LLM_EXPOSE CFLAG:\"未閉鎖\n",
    ] {
        let (fixture, result) = Fixture::load(header);
        assert!(result.had_error, "{header}");
        assert!(fixture.idents.llm_exposed_vars().is_empty(), "{header}");
        let [warning] = fixture.diag.warnings() else {
            panic!("{header}: {:?}", fixture.diag.warnings());
        };
        assert_eq!(warning.level, WarningLevel::Error, "{header}");
    }

    assert!(fixture.idents.check_user_label_name("LLM_JSON", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_CHARA_PROFILE", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_MEM_COUNT", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_HISTORY_POP", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_IMAGE", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_IMAGE_READY", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_MEM_DELETE", false).0.is_some());
    assert!(fixture.idents.check_user_label_name("LLM_MEM_CLEAR", false).0.is_some());
}

#[test]
fn disabled_mem_delete_and_clear_remain_normal_identifiers() {
    let (mut fixture, result) = Fixture::load("#DIM LLM_MEM_DELETE\n#DIMS LLM_MEM_CLEAR\n");
    assert!(!result.had_error);
    let mut console = HeadlessConsoleQuery::default();
    let mut ctx = fixture.eval_context(&mut console);
    assert!(build_instruction_arg(FunctionCode::LLM_MEM_DELETE, r#""k""#, &mut ctx, false).is_err());
    assert!(build_instruction_arg(FunctionCode::LLM_MEM_CLEAR, r#""scope""#, &mut ctx, false).is_err());
    assert!(matches!(
        fixture.parse_line(r#"LLM_MEM_DELETE "k""#),
        ParsedLine::Instruction { code: FunctionCode::Set, .. }
    ));
    assert!(matches!(
        fixture.parse_line(r#"LLM_MEM_CLEAR "scope""#),
        ParsedLine::Instruction { code: FunctionCode::Set, .. }
    ));
    fixture.assert_no_warnings();
}

#[test]
fn enabled_instructions_build_typed_arguments() {
    use FunctionCode::{
        LLM_CANCEL, LLM_CHAT, LLM_HISTORY_ADD, LLM_HISTORY_CLEAR, LLM_HISTORY_POP, LLM_IMAGE,
        LLM_JSON, LLM_MEM_ADD, LLM_MEM_CLEAR, LLM_MEM_DELETE, LLM_MEM_SEARCH, LLM_STREAM,
    };

    let (mut fixture, result) = Fixture::load("#LLM_ENABLE\n");
    assert!(!result.had_error);
    let program = fixture.load_erb(
        r#"@SYSTEM_TITLE
LLM_CHAT "質問"
LLM_STREAM "配信", "設定", 50, "profile", "npc"
LLM_JSON "質問", "schema", , 64, GET_PROFILE()
LLM_CANCEL ; 中止
LLM_MEM_ADD "key", "記憶", 3
LLM_MEM_DELETE "key"
LLM_MEM_CLEAR "scope"
LLM_MEM_CLEAR
LLM_MEM_SEARCH "探す", 5, "scope"
LLM_HISTORY_ADD "npc", "assistant", "こんにちは"
LLM_HISTORY_POP "npc", 2
LLM_HISTORY_POP "npc"
LLM_HISTORY_CLEAR "npc"
LLM_HISTORY_CLEAR
LLM_IMAGE "sunset", 10, "CG_SUN", "blurry", 512, 768, 42
@GET_PROFILE
#FUNCTIONS
RETURNF "json"
"#,
    );
    let main = program.get_label(program.resolve_non_event("SYSTEM_TITLE").unwrap());
    let profile = program.get_label(program.resolve_non_event("GET_PROFILE").unwrap());
    assert!(profile.is_called);
    let nodes: Vec<_> = main
        .lines()
        .iter()
        .map(|line| line.as_instruction().unwrap())
        .collect();
    assert_eq!(
        nodes.iter().map(|node| node.code).collect::<Vec<_>>(),
        [
            LLM_CHAT,
            LLM_STREAM,
            LLM_JSON,
            LLM_CANCEL,
            LLM_MEM_ADD,
            LLM_MEM_DELETE,
            LLM_MEM_CLEAR,
            LLM_MEM_CLEAR,
            LLM_MEM_SEARCH,
            LLM_HISTORY_ADD,
            LLM_HISTORY_POP,
            LLM_HISTORY_POP,
            LLM_HISTORY_CLEAR,
            LLM_HISTORY_CLEAR,
            LLM_IMAGE,
        ]
    );
    assert!(nodes
        .iter()
        .all(|node| !node.is_error && node.code.is_llm_opt_in()));
    let string = |s: &str| Expr::Str(s.into());
    let expected = [
        InstructionArg::LlmRequest(Box::new(LlmRequestArg {
            prompt: string("質問"),
            schema: None,
            system: None,
            max_tokens: None,
            profile: None,
            thread: None,
        })),
        InstructionArg::LlmRequest(Box::new(LlmRequestArg {
            prompt: string("配信"),
            schema: None,
            system: Some(string("設定")),
            max_tokens: Some(Expr::Int(50)),
            profile: Some(string("profile")),
            thread: Some(string("npc")),
        })),
        InstructionArg::LlmRequest(Box::new(LlmRequestArg {
            prompt: string("質問"),
            schema: Some(string("schema")),
            system: None,
            max_tokens: Some(Expr::Int(64)),
            profile: Some(Expr::UserCall(Box::new(UserCallExpr {
                name: "GET_PROFILE".into(),
                args: Box::new([]),
                return_type: ValueType::Str,
            }))),
            thread: None,
        })),
        InstructionArg::Void,
        InstructionArg::LlmMemAdd(Box::new(LlmMemAddArg {
            key: string("key"),
            text: string("記憶"),
            importance: Some(Expr::Int(3)),
        })),
        InstructionArg::LlmMemDelete(Box::new(LlmMemDeleteArg {
            key: string("key"),
        })),
        InstructionArg::LlmMemClear(Box::new(LlmMemClearArg {
            scope: Some(string("scope")),
        })),
        InstructionArg::LlmMemClear(Box::new(LlmMemClearArg { scope: None })),
        InstructionArg::LlmMemSearch(Box::new(LlmMemSearchArg {
            query: string("探す"),
            top_k: Some(Expr::Int(5)),
            scope: Some(string("scope")),
        })),
        InstructionArg::LlmHistoryAdd(Box::new(LlmHistoryAddArg {
            thread: string("npc"),
            role: string("assistant"),
            text: string("こんにちは"),
        })),
        InstructionArg::LlmHistoryPop(Box::new(LlmHistoryPopArg {
            thread: string("npc"),
            count: Some(Expr::Int(2)),
        })),
        InstructionArg::LlmHistoryPop(Box::new(LlmHistoryPopArg {
            thread: string("npc"),
            count: None,
        })),
        InstructionArg::LlmHistoryClear(Box::new(LlmHistoryClearArg {
            thread: Some(string("npc")),
        })),
        InstructionArg::LlmHistoryClear(Box::new(LlmHistoryClearArg { thread: None })),
        InstructionArg::LlmImage(Box::new(emuera_script::LlmImageArg {
            prompt: string("sunset"),
            gid: Expr::Int(10),
            sprite_name: Some(string("CG_SUN")),
            negative: Some(string("blurry")),
            width: Some(Expr::Int(512)),
            height: Some(Expr::Int(768)),
            seed: Some(Expr::Int(42)),
        })),
    ];
    for (node, expected) in nodes.iter().zip(&expected) {
        assert_eq!(node.arg.get(), Some(expected));
    }
    fixture.assert_no_warnings();

    let mut console = HeadlessConsoleQuery::default();
    let mut ctx = fixture.eval_context(&mut console);
    for (code, args) in [
        (LLM_CHAT, ""),
        (LLM_CHAT, r#""prompt", 1"#),
        (LLM_CHAT, r#""prompt", "system", 32, "profile", 10"#),
        (LLM_STREAM, r#""prompt", "system", "max""#),
        (LLM_JSON, r#""prompt""#),
        (LLM_JSON, r#", "schema""#),
        (LLM_JSON, r#""prompt", 42"#),
        (LLM_CANCEL, "1"),
        (LLM_MEM_ADD, r#""key""#),
        (LLM_MEM_ADD, r#""key", "text", "importance""#),
        (LLM_MEM_DELETE, ""),
        (LLM_MEM_DELETE, "1"),
        (LLM_MEM_DELETE, r#""a", "b""#),
        (LLM_MEM_CLEAR, "1"),
        (LLM_MEM_CLEAR, r#""a", "b""#),
        (LLM_MEM_SEARCH, r#""query", "top_k""#),
        (LLM_MEM_SEARCH, r#""query", 1, 2"#),
        (LLM_HISTORY_POP, ""),
        (LLM_HISTORY_POP, r#"1"#),
        (LLM_HISTORY_POP, r#""npc", "bad""#),
        (LLM_HISTORY_POP, r#""npc", 1, 2"#),
        (LLM_IMAGE, ""),
        (LLM_IMAGE, r#""prompt""#),
        (LLM_IMAGE, r#"10, 1"#),
        (LLM_IMAGE, r#""prompt", "bad""#),
        (LLM_IMAGE, r#""prompt", 1, 2"#),
        (LLM_IMAGE, r#""prompt", 1, "sp", "neg", "badw""#),
        (LLM_IMAGE, r#""prompt", 1, "sp", "neg", 512, 512, 1, 9"#),
    ] {
        assert!(
            build_instruction_arg(code, args, &mut ctx, false).is_err(),
            "{code:?} {args}",
        );
    }
}

struct LlmConsole;

impl ConsoleQuery for LlmConsole {
    fn llm_ready(&self) -> i64 {
        1
    }

    fn comfyui_ready(&self) -> i64 {
        1
    }

    fn llm_last_error(&self) -> String {
        "接続エラー".to_owned()
    }

    fn llm_json_int(&self, field: &str, default: i64) -> i64 {
        assert_eq!(field, "count");
        default + 2
    }

    fn llm_json_str(&self, field: &str, default: &str) -> String {
        assert_eq!(field, "name");
        format!("{default}様")
    }

    fn llm_json_bool(&self, field: &str, default: i64) -> i64 {
        assert_eq!(field, "present");
        i64::from(default == 0)
    }

    fn llm_mem_count(&self, scope: &str) -> i64 {
        if scope.is_empty() { 5 } else { 2 }
    }
}

#[test]
fn enabled_methods_type_check_and_evaluate() {
    let (mut fixture, result) = Fixture::load("#LLM_ENABLE\n");
    assert!(!result.had_error);
    let mut console = LlmConsole;
    let chara_id = fixture.vars.add_pseudo_character(&fixture.constant, &fixture.replace);
    fixture.vars.characters[chara_id].data_string[emuera_data::VariableCode::NAME.slot_index()] = Some("人物".into());
    for (source, expected) in [
        ("LLM_READY()", Value::Int(1)),
        ("LLM_IMAGE_READY()", Value::Int(1)),
        ("LLM_LAST_ERROR()", Value::Str("接続エラー".into())),
        ("LLM_CHARA_BRIEF(0)", Value::Str("人物".into())),
        ("LLM_CHARA_BRIEF(8)", Value::Str(String::new())),
        ("LLM_CHARA_PROFILE(0)", Value::Str("名前: 人物".into())),
        ("LLM_CHARA_PROFILE(0, 3)", Value::Str("名前:".into())),
        ("LLM_CHARA_PROFILE(8)", Value::Str(String::new())),
        ("LLM_MEM_COUNT()", Value::Int(5)),
        (r#"LLM_MEM_COUNT("akari:")"#, Value::Int(2)),
        (r#"LLM_JSON_INT("count", 40)"#, Value::Int(42)),
        (r#"LLM_JSON_INT("count")"#, Value::Int(2)),
        (r#"LLM_JSON_STR("name", "花")"#, Value::Str("花様".into())),
        (r#"LLM_JSON_BOOL("present", -1)"#, Value::Int(0)),
        (r#"LLM_JSON_BOOL("present")"#, Value::Int(1)),
        (
            r#"LLM_ESCAPE_HTML("<a&'\"b>")"#,
            Value::Str("&lt;a&amp;&#39;&quot;b&gt;".into()),
        ),
    ] {
        let expr = parse_expression_str(source, &mut fixture.parse_context()).unwrap();
        assert!(matches!(&expr, Expr::BuiltinCall { id, .. } if id.is_llm_opt_in()));
        assert_eq!(expr.value_type(), expected.value_type(), "{source}");
        let mut ctx = fixture.eval_context(&mut console);
        assert_eq!(eval_expr(&expr, &mut ctx).unwrap(), expected, "{source}");
    }
    fixture.assert_no_warnings();

    for source in [
        "LLM_READY(1)",
        "LLM_IMAGE_READY(1)",
        r#"LLM_LAST_ERROR("unused")"#,
        r#"LLM_CHARA_BRIEF("8")"#,
        "LLM_CHARA_PROFILE()",
        r#"LLM_CHARA_PROFILE("0")"#,
        r#"LLM_CHARA_PROFILE(0, "100")"#,
        "LLM_CHARA_PROFILE(0, 100, 1)",
        "LLM_MEM_COUNT(1)",
        r#"LLM_MEM_COUNT("a", "b")"#,
        r#"LLM_JSON_INT("count", "bad")"#,
        r#"LLM_JSON_STR("name", 1)"#,
        "LLM_JSON_BOOL()",
        r#"LLM_JSON_BOOL("present", 1, 2)"#,
        "LLM_ESCAPE_HTML(1)",
    ] {
        assert!(
            parse_expression_str(source, &mut fixture.parse_context()).is_err(),
            "{source}",
        );
    }

    let mut headless = HeadlessConsoleQuery::default();
    let ctx = fixture.eval_context(&mut headless);
    assert_eq!(ctx.console.llm_ready(), 0);
    assert_eq!(ctx.console.comfyui_ready(), 0);
    assert_eq!(ctx.console.llm_last_error(), "");
    assert_eq!(ctx.console.llm_chara_brief(8), "");
    assert_eq!(ctx.console.llm_json_int("count", 42), 42);
    assert_eq!(ctx.console.llm_json_str("name", "花"), "花");
    assert_eq!(ctx.console.llm_json_bool("present", 0), 0);
    assert_eq!(ctx.console.llm_json_bool("present", -1), 1);
}
