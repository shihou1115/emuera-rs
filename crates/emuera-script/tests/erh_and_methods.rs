use emuera_core::{
    Config, DiagnosticSink, EmueraError, LexAnalyzeFlag, LexEndWith, LexOptions,
    LexicalAnalyzer, RenameMap, ReplaceConfig, Sfmt19937, StringStream, UseLanguage,
    Warning, WarningLevel, encode_era_str,
};
use emuera_data::{ConstantData, GameBase, VariableCode, VariableData};
use emuera_script::{
    ConsoleQuery, EvalContext, EvalEnv, EvalEnvRef, GraphicsCall, UserCallArg, UserMethodInvoker, HeaderFileLoader, HeaderLoadResult, HeadlessConsoleQuery,
    IdentifierDictionary, ParseContext, Value, VarsRef, eval_case_match, eval_expr, eval_str_form,
    parse_case_expressions, parse_expression_str, parse_str_form_str, restructure,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TestEnv {
    dir: PathBuf,
    config: Config,
    replace: ReplaceConfig,
    constant: ConstantData,
    var_data: VariableData,
    idents: IdentifierDictionary,
    rng: Sfmt19937,
    diag: DiagnosticSink,
    header_res: HeaderLoadResult,
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl TestEnv {
    fn new(name: &str, extra_erh: Option<(&str, &str)>) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("emuera_script_{name}_{nanos}_{seq}"));
        let csv = dir.join("csv");
        let erb = dir.join("erb");
        std::fs::create_dir_all(&csv).unwrap();
        std::fs::create_dir_all(&erb).unwrap();

        std::fs::write(
            csv.join("_fixed.config"),
            encode_era_str(
                "大文字小文字の違いを無視する:YES\r\n全角スペースをホワイトスペースに含める:YES\r\nセーブフォルダを使う:YES\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            csv.join("_Replace.csv"),
            encode_era_str(
                "お金の単位,円\r\n単位の位置,後\r\nBARの文字1,*\r\nBARの文字2,.\r\nEXPLVの初期値,0/10/50/200\r\nPALAMLVの初期値,0/100/500/3000\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            csv.join("GAMEBASE.CSV"),
            encode_era_str(
                "コード,777\r\nバージョン,2400\r\nタイトル,ScriptTest\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            csv.join("ABL.CSV"),
            encode_era_str("0,技巧\r\n1,感覚\r\n2,会話\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();
        std::fs::write(
            csv.join("BASE.CSV"),
            encode_era_str("0,体力\r\n1,気力\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();
        std::fs::write(
            csv.join("TALENT.CSV"),
            encode_era_str("0,処女\r\n10,勇敢\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();
        std::fs::write(
            csv.join("EXP.CSV"),
            encode_era_str("0,戦闘経験\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();
        std::fs::write(
            csv.join("MARK.CSV"),
            encode_era_str("0,屈服刻印\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();
        std::fs::write(
            csv.join("CFLAG.CSV"),
            encode_era_str("0,SPフラグ\r\n1,好感度\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();
        std::fs::write(
            csv.join("Chara0.csv"),
            encode_era_str(
                "番号,0\r\n名前,博麗 霊夢\r\n呼び名,れいむ\r\n基礎,0,1500\r\n基礎,1,1000\r\n能力,0,3\r\n能力,1,5\r\n素質,10,1\r\n経験,0,60\r\nCFLAG,1,500\r\nCSTR,0,巫女\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            csv.join("Chara1.csv"),
            encode_era_str(
                "番号,1\r\n名前,十六夜 咲夜\r\n呼び名,咲夜\r\nあだ名,メイド長\r\n主人の呼び方,お嬢様\r\n基礎,0,1200\r\n能力,0,7\r\n能力,1,2\r\nCFLAG,1,900\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            csv.join("Chara2.csv"),
            encode_era_str(
                "番号,2\r\n名前,SP咲夜\r\n呼び名,SP咲夜\r\nCFLAG,0,1\r\nCFLAG,1,999\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();

        if let Some((erh_name, erh_src)) = extra_erh {
            std::fs::write(
                erb.join(erh_name),
                encode_era_str(erh_src, true, UseLanguage::Japanese),
            )
            .unwrap();
        }

        let mut diag = DiagnosticSink::new(1, false);
        let config = Config::load_from_dir(&dir, &csv, false, &mut diag).unwrap();
        diag.min_level = config.display_warning_level;
        let mut replace = ReplaceConfig::default();
        replace
            .load_from_file(&csv.join("_Replace.csv"), config.use_language, &mut diag)
            .unwrap();
        let rename = RenameMap::default();
        let game_base = GameBase::load_from_csv(&csv.join("GAMEBASE.CSV"), &config, &mut diag).unwrap();
        let constant = ConstantData::load_data(&csv, &config, &mut diag).unwrap();
        let mut var_data = VariableData::new(game_base, &constant, &replace);
        let mut idents = IdentifierDictionary::new(&config, &constant);
        let header_res = HeaderFileLoader::load_header_files(
            &erb,
            &config,
            &replace,
            &rename,
            &constant,
            &mut var_data,
            &mut idents,
            &mut diag,
        )
        .unwrap();

        // Chara 0 = 霊夢 (idx 0), Chara 1 = 咲夜 (idx 1)
        var_data
            .add_character_from_template(0, &constant, &replace)
            .unwrap();
        var_data
            .add_character_from_template(1, &constant, &replace)
            .unwrap();

        Self {
            dir,
            config,
            replace,
            constant,
            var_data,
            idents,
            rng: Sfmt19937::from_seed(12345),
            diag,
            header_res,
        }
    }

    fn eval(&mut self, src: &str) -> Result<Value, EmueraError> {
        let mut console = HeadlessConsoleQuery::default();
        self.eval_with_console(src, &mut console)
    }

    fn eval_with_console(
        &mut self,
        src: &str,
        console: &mut dyn ConsoleQuery,
    ) -> Result<Value, EmueraError> {
        let ast = {
            let mut pctx = ParseContext {
                config: &self.config,
                constant: &self.constant,
                idents: &self.idents,
                diag: &mut self.diag,
                allow_private_vars: None,
                position: None,
            };
            parse_expression_str(src, &mut pctx)?
        };
        let mut ectx = EvalContext {
            config: &self.config,
            replace: &self.replace,
            constant: &self.constant,
            vars: VarsRef::ReadWrite(&mut self.var_data),
            rng: &mut self.rng,
            idents: &self.idents,
            diag: &mut self.diag,
            console,
            user_methods: None,
            current_function_key: None,
            private_var_defs: None,
            game_dir: Some(&self.dir),
            position: None,
        };
        let folded = restructure(ast, &mut ectx)?;
        eval_expr(&folded, &mut ectx)
    }

    fn eval_int(&mut self, src: &str) -> i64 {
        self.eval(src).unwrap().as_int().unwrap()
    }

    fn eval_str(&mut self, src: &str) -> String {
        self.eval(src).unwrap().into_str().unwrap()
    }

    fn eval_strform(&mut self, src: &str) -> String {
        let sf = {
            let mut pctx = ParseContext {
                config: &self.config,
                constant: &self.constant,
                idents: &self.idents,
                diag: &mut self.diag,
                allow_private_vars: None,
                position: None,
            };
            parse_str_form_str(src, &mut pctx).unwrap()
        };
        let mut console = HeadlessConsoleQuery::default();
        let mut ectx = EvalContext {
            config: &self.config,
            replace: &self.replace,
            constant: &self.constant,
            vars: VarsRef::ReadWrite(&mut self.var_data),
            rng: &mut self.rng,
            idents: &self.idents,
            diag: &mut self.diag,
            console: &mut console,
            user_methods: None,
            current_function_key: None,
            private_var_defs: None,
            game_dir: Some(&self.dir),
            position: None,
        };
        eval_str_form(&sf, &mut ectx).unwrap()
    }

    fn drain_warnings(&mut self) -> Vec<Warning> {
        self.diag.drain()
    }
}

struct MockConsole;
impl ConsoleQuery for MockConsole {
    fn font(&self, _config: &Config) -> String {
        "Test Gothic".to_string()
    }
    fn chk_font(&self, name: &str) -> i64 {
        i64::from(name == "Test Gothic")
    }
    fn current_align(&self) -> &'static str {
        "CENTER"
    }
    fn current_redraw(&self) -> i64 {
        0
    }
    fn mouse_skip(&self) -> bool {
        true
    }
    fn client_width(&self, _config: &Config) -> i64 {
        1280
    }
}

#[test]
fn operators_precedence_short_circuit_inc_dec_and_min_neg() {
    let mut env = TestEnv::new("ops", None);
    assert_eq!(env.eval_int("1 + 2 * 3 - (4 << 1)"), -1);
    assert_eq!(env.eval_int("(10 > 3 && 5 <= 5) ? 42 # 99"), 42);
    assert_eq!(env.eval_str("\"abc\" + \"def\""), "abcdef");
    assert_eq!(env.eval_str("\"ha\" * 3"), "hahaha");
    // C# 1824+v24 GreaterEqualStrStr/LessEqualStrStr both test `Compare < 0`
    assert_eq!(env.eval_int("\"b\" >= \"b\""), 0);
    assert_eq!(env.eval_int("\"a\" >= \"b\""), 1);
    assert_eq!(env.eval_int("\"a\" <= \"b\""), 1);
    assert_eq!(env.eval_int("\"c\" <= \"b\""), 0);

    // Pre/post ++/-- and short-circuit on FLAG:0
    env.var_data.int_1d_mut(VariableCode::FLAG)[0] = 5;
    assert_eq!(env.eval_int("0 && (++FLAG:0)"), 0);
    assert_eq!(env.var_data.int_1d(VariableCode::FLAG)[0], 5);
    assert_eq!(env.eval_int("1 || (++FLAG:0)"), 1);
    assert_eq!(env.var_data.int_1d(VariableCode::FLAG)[0], 5);
    assert_eq!(env.eval_int("1 ? 7 # (++FLAG:0)"), 7);
    assert_eq!(env.var_data.int_1d(VariableCode::FLAG)[0], 5);
    assert_eq!(env.eval_int("FLAG:0++"), 5);
    assert_eq!(env.eval_int("++FLAG:0"), 7);
    assert_eq!(env.eval_int("FLAG:0--"), 7);
    assert_eq!(env.eval_int("--FLAG:0"), 5);

    // Negating i64::MIN wraps; C# prints a system line (checked in runtime_exec), not a warning.
    env.var_data.int_1d_mut(VariableCode::FLAG)[1] = i64::MIN;
    let neg_min = env.eval_int("-FLAG:1");
    assert_eq!(neg_min, i64::MIN);
}

#[test]
fn strform_width_ternary_and_triple_symbols() {
    let mut env = TestEnv::new("strform", None);
    // TARGET = 1 (咲夜), MASTER = 0 (れいむ), PLAYER = 0, ASSI = 1 (十六夜 咲夜)
    env.var_data.int_1d_mut(VariableCode::TARGET)[0] = 1;
    env.var_data.int_1d_mut(VariableCode::MASTER)[0] = 0;
    env.var_data.int_1d_mut(VariableCode::PLAYER)[0] = 0;
    env.var_data.int_1d_mut(VariableCode::ASSI)[0] = 1;
    env.var_data.int_1d_mut(VariableCode::FLAG)[0] = 12;

    assert_eq!(env.eval_strform("[{FLAG:0, 4, RIGHT}]"), "[  12]");
    assert_eq!(env.eval_strform("[{FLAG:0, 4, LEFT}]"), "[12  ]");
    // "咲夜" has Shift_JIS width 4 -> width 8 RIGHT = 4 spaces + "咲夜"
    assert_eq!(env.eval_strform("[%CALLNAME:TARGET, 8, RIGHT%]"), "[    咲夜]");
    assert_eq!(env.eval_strform("[%CALLNAME:TARGET, 8, LEFT%]"), "[咲夜    ]");
    assert_eq!(
        env.eval_strform("\\@ FLAG:0 > 10 ? 多い # 少ない \\@"),
        "多い"
    );
    assert_eq!(
        env.eval_strform("\\@ FLAG:0 < 10 ? 多い # 少ない \\@"),
        "少ない"
    );
    assert_eq!(
        env.eval_strform("*** / +++ / === / /// / $$$"),
        "十六夜 咲夜 / れいむ / れいむ / 十六夜 咲夜 / 咲夜"
    );
}

#[test]
fn case_expressions_and_variable_str_arg_term() {
    let mut env = TestEnv::new("case_and_strarg", None);
    let opts = LexOptions {
        system_allow_full_space: true,
        system_ignore_triple_symbol: false,
        debug_mode: false,
        use_macro: env.idents.use_macro(),
        has_rename_dic: false,
    };

    let parse_cases = |env: &mut TestEnv, line: &str| {
        let mut st = StringStream::new(line);
        let mut wc = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::ALLOW_SINGLE_QUOTATION_STR,
            &opts,
            &env.idents,
            Some((&mut env.diag, None)),
        )
        .unwrap();
        let mut pctx = ParseContext {
            config: &env.config,
            constant: &env.constant,
            idents: &env.idents,
            diag: &mut env.diag,
            allow_private_vars: None,
            position: None,
        };
        parse_case_expressions(&mut wc, &mut pctx).unwrap()
    };

    let int_cases = parse_cases(&mut env, "1, 3 TO 5, IS >= 10");
    let str_cases = parse_cases(&mut env, "\"apple\", \"c\" TO \"f\", IS >= \"x\"");

    let mut console = HeadlessConsoleQuery::default();
    let mut ectx = EvalContext {
        config: &env.config,
        replace: &env.replace,
        constant: &env.constant,
        vars: VarsRef::ReadWrite(&mut env.var_data),
        rng: &mut env.rng,
        idents: &env.idents,
        diag: &mut env.diag,
        console: &mut console,
        user_methods: None,
        current_function_key: None,
        private_var_defs: None,
        game_dir: Some(&env.dir),
        position: None,
    };

    assert!(eval_case_match(&Value::Int(4), &int_cases[1], &mut ectx).unwrap());
    assert!(eval_case_match(&Value::Int(12), &int_cases[2], &mut ectx).unwrap());
    assert!(!eval_case_match(&Value::Int(2), &int_cases[0], &mut ectx).unwrap());
    assert!(eval_case_match(&Value::Str("dog".into()), &str_cases[1], &mut ectx).unwrap());
    // CASE IS >= shares the C# string-operator bug (`Compare < 0`).
    assert!(!eval_case_match(&Value::Str("zoo".into()), &str_cases[2], &mut ectx).unwrap());
    assert!(eval_case_match(&Value::Str("abc".into()), &str_cases[2], &mut ectx).unwrap());

    // VariableStrArgTerm: static keyword `ABL:0:技巧` and dynamic `ABL:0:(RESULTS:0)`
    assert_eq!(env.eval_int("ABL:0:技巧"), 3);
    env.var_data.str_1d_mut(VariableCode::RESULTS)[0] = Some("感覚".to_string());
    assert_eq!(env.eval_int("ABL:0:(RESULTS:0)"), 5);
}

#[test]
fn erh_loader_macros_chaining_forward_dim_and_v7_error() {
    let erh = concat!(
        "#DIM SAVEDATA FORWARD_ARR, SIZE_CONST\r\n",
        "#DIM CONST SIZE_CONST = 4\r\n",
        "#DIM CHARADATA CHARA_SCORE, 3\r\n",
        "#DIMS GLOBAL GLOBAL_TAG = \"alpha\", \"beta\"\r\n",
        "#DIM GRID, 2, 3\r\n",
        "#DEFINE GRID_ROW0 GRID:0\r\n",
    );
    let mut env = TestEnv::new("erh_ok", Some(("test.erh", erh)));
    assert!(!env.header_res.had_error);
    assert_eq!(env.header_res.files_loaded, 1);
    assert_eq!(env.eval_int("VARSIZE(\"FORWARD_ARR\", 0)"), 4);
    assert_eq!(env.eval_int("SIZE_CONST"), 4);
    assert_eq!(env.eval_str("GLOBAL_TAG:1"), "beta");
    // Macro chaining: GRID_ROW0:2 -> GRID:0:2
    assert_eq!(env.eval_int("++GRID_ROW0:2"), 1);
    assert_eq!(env.eval_int("GRID:0:2"), 1);
    // Chara user var expanded for already-loaded characters
    assert_eq!(env.eval_int("CHARA_SCORE:1:2"), 0);

    // v7 error propagation: deferred #DIM fails on undefined constant -> had_error == true
    let bad_erh = "#DIM BAD_ARR, NO_SUCH_CONST\r\n";
    let env_bad = TestEnv::new("erh_bad", Some(("bad.erh", bad_erh)));
    assert!(env_bad.header_res.had_error);
}

#[test]
fn math_array_and_getnum_methods() {
    let mut env = TestEnv::new(
        "math",
        Some((
            "defs.erh",
            "#DIM MY_ARR = 5, 10, 15, 10, 25\r\n#DIM BASE_NUM\r\n",
        )),
    );
    assert_eq!(env.eval_int("ABS(-42)"), 42);
    assert_eq!(env.eval_int("POWER(2, 10)"), 1024);
    assert_eq!(env.eval_int("SQRT(81)"), 9);
    assert_eq!(env.eval_int("CBRT(27)"), 3);
    assert_eq!(env.eval_int("LOG10(1000)"), 3);
    assert_eq!(env.eval_int("LOG(1)"), 0);
    assert_eq!(env.eval_int("EXPONENT(0)"), 1);
    assert_eq!(env.eval_int("SIGN(-99)"), -1);
    assert_eq!(env.eval_int("LIMIT(120, 0, 100)"), 100);
    assert_eq!(env.eval_int("MIN(9, 3, 7)"), 3);
    assert_eq!(env.eval_int("MAX(9, 3, 7)"), 9);
    assert_eq!(env.eval_int("GETBIT(0b1010, 3)"), 1);
    assert_eq!(env.eval_int("INRANGE(5, 1, 5)"), 1);
    assert_eq!(env.eval_int("SUMARRAY(MY_ARR, 1, 4)"), 35);
    assert_eq!(env.eval_int("MATCH(MY_ARR, 10)"), 2);
    assert_eq!(env.eval_int("MAXARRAY(MY_ARR)"), 25);
    assert_eq!(env.eval_int("MINARRAY(MY_ARR)"), 5);
    // INRANGEARRAY is half-open [min, max) in Emuera 1.824 (unlike closed INRANGE)
    assert_eq!(env.eval_int("INRANGEARRAY(MY_ARR, 10, 15)"), 2);
    assert_eq!(env.eval_int("INRANGEARRAY(MY_ARR, 10, 16)"), 3);
    assert_eq!(env.eval_int("SUMCARRAY(ABL:1)"), 7);
    assert_eq!(env.eval_int("SUMCARRAY(ABL:1, 0, 1)"), 5);
    assert_eq!(env.eval_int("CMATCH(CFLAG:1, 900)"), 1);
    assert_eq!(env.eval_int("GROUPMATCH(10, 1, 10, 2, 10)"), 2);
    assert_eq!(env.eval_int("NOSAMES(1, 2, 3, 4)"), 1);
    assert_eq!(env.eval_int("NOSAMES(1, 2, 1)"), 0);
    assert_eq!(env.eval_int("ALLSAMES(7, 7, 7)"), 1);
    assert_eq!(env.eval_int("GETPALAMLV(500, 3)"), 2);
    assert_eq!(env.eval_int("GETEXPLV(50, 3)"), 2);
    // v22/v23 GETNUM & GETNUMB including NAME -> -1
    assert_eq!(env.eval_int("GETNUM(ABL, \"感覚\")"), 1);
    assert_eq!(env.eval_int("GETNUMB(\"TALENT\", \"勇敢\")"), 10);
    assert_eq!(env.eval_int("GETNUM(ABL, \"存在しない\")"), -1);
    assert_eq!(env.eval_int("GETNUMB(\"FLAG\", \"NAME\")"), -1);
}

#[test]
fn string_html_and_private_mod_string_methods() {
    let mut env = TestEnv::new(
        "str",
        Some((
            "s.erh",
            "#DIM NUMS = 10, 20, 30\r\n#DIMS TAGS = \"a\", \"b\", \"c\"\r\n",
        )),
    );
    assert_eq!(env.eval_int("STRLENS(\"あいA\")"), 5);
    assert_eq!(env.eval_int("STRLENSU(\"あいA\")"), 3);
    assert_eq!(env.eval_str("SUBSTRING(\"あいうえ\", 2, 4)"), "いう");
    assert_eq!(env.eval_str("SUBSTRINGU(\"あいうえ\", 1, 2)"), "いう");
    assert_eq!(env.eval_int("STRFIND(\"あいうあい\", \"い\", 3)"), 8);
    assert_eq!(env.eval_int("STRFINDU(\"あいうあい\", \"い\", 2)"), 4);
    assert_eq!(env.eval_int("STRCOUNT(\"a1b23c4\", \"\\\\d+\")"), 3);

    // TOSTR standard + custom formats
    assert_eq!(env.eval_str("TOSTR(42, \"D4\")"), "0042");
    assert_eq!(env.eval_str("TOSTR(255, \"X4\")"), "00FF");
    assert_eq!(env.eval_str("TOSTR(12345, \"N0\")"), "12,345");
    assert_eq!(env.eval_str("TOSTR(7, \"000\")"), "007");
    assert_eq!(env.eval_str("TOSTR(1234567, \"#,##0\")"), "1,234,567");
    assert_eq!(env.eval_str("TOSTR(-5, \"+0;(-0);zero\")"), "(-5)");

    // Emuera ToIntMethod: no trimming; read like an integer literal (0x / 0b / e / p).
    assert_eq!(env.eval_int("TOINT(\"  -42 \")"), 0);
    assert_eq!(env.eval_int("TOINT(\"-42\")"), -42);
    assert_eq!(env.eval_int("TOINT(\"0x780000\")"), 0x780000);
    assert_eq!(env.eval_int("TOINT(\"0b101\")"), 5);
    assert_eq!(env.eval_int("TOINT(\"1e3\")"), 1000);
    assert_eq!(env.eval_int("TOINT(\"12.75\")"), 12);
    assert_eq!(env.eval_int("TOINT(\"12.7x\")"), 0);
    assert_eq!(env.eval_int("TOINT(\"12a\")"), 0);
    assert_eq!(env.eval_int("TOINT(\"１２\")"), 0);
    assert_eq!(env.eval_int("TOINT(\"abc\")"), 0);
    assert_eq!(env.eval_str("TOUPPER(\"aBc\")"), "ABC");
    assert_eq!(env.eval_str("TOLOWER(\"AbC\")"), "abc");
    assert_eq!(env.eval_str("TOHALF(\"ＡＢ１２ガ\")"), "AB12ｶﾞ");
    assert_eq!(env.eval_str("TOFULL(\"AB12ｶﾞ\")"), "ＡＢ１２ガ");
    assert_eq!(env.eval_str("REPLACE(\"a12b\", \"(\\\\d+)\", \"[$&]\")"), "a[12]b");

    // UNICODE (v6: control chars warn and return "")
    assert_eq!(env.eval_str("UNICODE(0x3042)"), "あ");
    assert_eq!(env.eval_str("UNICODE(1)"), "");
    assert!(env.drain_warnings().iter().any(|w| w.level == WarningLevel::Warn));
    assert_eq!(env.eval_int("UNICODEBYTE(\"あ\")"), 0x3042);
    assert_eq!(env.eval_str("CONVERT(255, 16)"), "ff");

    // ISNUMERIC v24 rejects fullwidth digits
    assert_eq!(env.eval_int("ISNUMERIC(\"-123.45\")"), 1);
    assert_eq!(env.eval_int("ISNUMERIC(\"１２３\")"), 0);
    assert_eq!(env.eval_int("ISNUMERIC(\"abc\")"), 0);
    // C# IsNumericMethod: trailing '.' is accepted, a bare sign is not,
    // and readDigits overflow propagates as an error.
    assert_eq!(env.eval_int("ISNUMERIC(\"1.\")"), 1);
    assert_eq!(env.eval_int("ISNUMERIC(\"-\")"), 0);
    assert_eq!(env.eval_int("ISNUMERIC(\"1.2.3\")"), 0);
    assert!(env.eval("ISNUMERIC(\"9223372036854775808\")").is_err());
    // .NET Int64 MinValue / -1 throws OverflowException (Survey arithmetic edges).
    let err = env.eval("(-9223372036854775807 - 1) / -1").unwrap_err();
    assert!(err.to_string().contains("オーバーフロー"), "{err}");
    assert!(env.eval("(-9223372036854775807 - 1) % -1").is_err());
    // C# wording: StrCount/Replace append the .NET detail (Replace uses a fullwidth digit),
    // and CheckElement names the token kind with a fullwidth argument number.
    let mut msg = |src: &str| env.eval(src).unwrap_err().to_string();
    assert!(msg("STRCOUNT(\"a\", \"[\")").contains("第2引数が正規表現として不正です：解析中 \"[\" - 未終了の [] セットです。"));
    assert!(msg("REPLACE(\"a\", \"[\", \"b\")").contains("第２引数が正規表現として不正です："));
    assert!(msg("FLAG:(-1)").contains("配列変数FLAGの第１引数(-1)は配列の範囲外です"));
    assert!(msg("GETCONFIG(\"\")").contains("GETCONFIG関数に空文字列が渡されました"));

    assert_eq!(env.eval_str("ESCAPE(\"a+b?\")"), "a\\+b\\?");
    assert_eq!(env.eval_int("ENCODETOUNI(\"あいう\", 1)"), 0x3044);
    assert_eq!(env.eval_str("CHARATU(\"あいう\", 1)"), "い");

    // STRFORM (v5/v5.1): evaluates non-const variable template dynamically
    env.var_data.int_1d_mut(VariableCode::FLAG)[0] = 77;
    env.var_data.str_1d_mut(VariableCode::RESULTS)[0] = Some("値={FLAG:0}".to_string());
    assert_eq!(env.eval_str("STRFORM(RESULTS:0)"), "値=77");

    // STRJOIN (v1/v5/v7.2/v10): user str/int arrays and CSV *NAME array
    assert_eq!(env.eval_str("STRJOIN(TAGS, \"-\")"), "a-b-c");
    assert_eq!(env.eval_str("STRJOIN(NUMS, \",\", 1, 2)"), "20,30");
    assert_eq!(env.eval_str("STRJOIN(ABLNAME, \"/\", 0, 3)"), "技巧/感覚/会話");

    assert_eq!(env.eval_str("BARSTR(3, 10, 5)"), "[*....]");
    assert_eq!(env.eval_str("MONEYSTR(500, \"#,##0\")"), "500円");
    assert_eq!(env.eval_str("HTML_ESCAPE(\"<a b='c'>&\")"), "&lt;a b=&apos;c&apos;&gt;&amp;");
    assert_eq!(
        env.eval_str("HTML_TOPLAINTEXT(\"<font color='#fff'>A&amp;B</font><br>C\")"),
        "A&BC"
    );
}

#[test]
fn chara_csv_search_msort_system_and_console_methods() {
    let erh = concat!(
        "#DIM KEYS = 5000000000, 1000000000, 3000000000, 0\r\n",
        "#DIMS VALS = \"fifty\", \"ten\", \"thirty\", \"unused\"\r\n",
        "#DIMS WORDS = \"alpha\", \"beta_1\", \"beta_2\", \"gamma\"\r\n",
    );
    let mut env = TestEnv::new("chara_sys", Some(("m.erh", erh)));

    // CSV & Chara
    assert_eq!(env.eval_int("EXISTCSV(1)"), 1);
    assert_eq!(env.eval_int("EXISTCSV(2)"), 1);
    assert_eq!(env.eval_int("EXISTCSV(99)"), 0);
    assert_eq!(env.eval_str("CSVNAME(1)"), "十六夜 咲夜");
    assert_eq!(env.eval_str("CSVCALLNAME(1)"), "咲夜");
    assert_eq!(env.eval_str("CSVNICKNAME(1)"), "メイド長");
    assert_eq!(env.eval_str("CSVMASTERNAME(1)"), "お嬢様");
    assert_eq!(env.eval_str("CSVCSTR(0, 0)"), "巫女");
    assert_eq!(env.eval_int("CSVBASE(1, 0)"), 1200);
    assert_eq!(env.eval_int("CSVABL(1, 0)"), 7);
    assert_eq!(env.eval_int("GETCHARA(1)"), 1);
    // C# GetspcharaMethod throws unless CompatiSPChara is on.
    assert!(env.eval("GETSPCHARA(1)").is_err());
    assert_eq!(env.eval_int("FINDCHARA(ABL:0, 7)"), 1);
    assert_eq!(env.eval_int("FINDLASTCHARA(CFLAG:1, 500)"), 0);
    assert_eq!(env.eval_int("VARSIZE(\"KEYS\", 0)"), 4);
    assert_eq!(env.eval_int("FINDELEMENT(WORDS, \"beta_.*\")"), 1);
    assert_eq!(env.eval_int("FINDLASTELEMENT(WORDS, \"beta_.*\")"), 2);
    assert_eq!(env.eval_int("FINDELEMENT(WORDS, \"beta\", 0, 4, 1)"), -1);

    // ARRAYMSORT v9 (64-bit safe + lockstep reorder)
    assert_eq!(env.eval_int("ARRAYMSORT(KEYS, VALS)"), 1);
    assert_eq!(env.eval_int("KEYS:0"), 1_000_000_000);
    assert_eq!(env.eval_str("VALS:0"), "ten");
    assert_eq!(env.eval_str("VALS:1"), "thirty");
    assert_eq!(env.eval_str("VALS:2"), "fifty");

    // System, Colors, SAVETEXT/LOADTEXT v15 (\r stripped)
    assert!(env.eval_int("PRINTCPERLINE()") > 0);
    assert!(env.eval_int("PRINTCLENGTH()") > 0);
    assert!(env.eval_int("SAVENOS()") >= 20);
    assert!(env.eval_int("GETTIME()") > 20_200_101_000_000_000);
    assert_eq!(env.eval_str("GETTIMES()").len(), 19);
    assert!(env.eval_int("GETMILLISECOND()") > 0);
    assert!(env.eval_int("GETSECOND()") > 0);
    assert_eq!(env.eval_int("GETCONFIG(\"PRINTCを並べる数\")"), 3);
    assert!(env.eval("HTML_GETPRINTEDSTR(\"0\")").is_err());
    assert!(env.eval("HTML_GETPRINTEDSTR(0, 1)").is_err());
    assert_eq!(env.eval_str("GETCONFIGS(\"お金の単位\")"), "円");
    assert_eq!(env.eval_int("COLOR_FROMRGB(0x12, 0x34, 0x56)"), 0x123456);
    assert_eq!(env.eval_int("COLOR_FROMNAME(\"Crimson\")"), 0xDC143C);
    assert!(env.eval("COLOR_FROMNAME(\"Transparent\")").is_err());

    assert_eq!(
        env.eval_int("SAVETEXT(\"L1\" + UNICODE(13) + UNICODE(10) + \"L2\", 7, 1, 1)"),
        1
    );
    assert_eq!(env.eval_str("LOADTEXT(7, 1)"), "L1\nL2");

    // ConsoleQuery + MOUSESKIP deprecation warning + Phase 6/7 NotImpl
    let mut mock = MockConsole;
    assert_eq!(
        env.eval_with_console("GETDEFCOLOR()", &mut mock).unwrap(),
        Value::Int((192 << 16) | (192 << 8) | 192)
    );
    assert_eq!(
        env.eval_with_console("GETDEFBGCOLOR()", &mut mock).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        env.eval_with_console("GETFONT()", &mut mock).unwrap(),
        Value::Str("Test Gothic".into())
    );
    assert_eq!(
        env.eval_with_console("CHKFONT(\"Test Gothic\")", &mut mock).unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        env.eval_with_console("CURRENTALIGN()", &mut mock).unwrap(),
        Value::Str("CENTER".into())
    );
    assert_eq!(
        env.eval_with_console("CURRENTREDRAW()", &mut mock).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        env.eval_with_console("CLIENTWIDTH()", &mut mock).unwrap(),
        Value::Int(1280)
    );
    assert_eq!(
        env.eval_with_console("MOUSESKIP()", &mut mock).unwrap(),
        Value::Int(1)
    );
    assert!(!env.drain_warnings().is_empty());

    assert!(matches!(
        env.eval("GCREATE(0, 100, 100)"),
        Err(EmueraError::NotImpl { .. })
    ));
}

#[test]
fn savetext_loadtext_savdir_utf8_overwrite_and_range() {
    let mut env = TestEnv::new("savetext_parity", None);
    let sav = env.dir.join("sav").join("txt03.txt");
    let root = env.dir.join("txt03.txt");

    // use_save_folder = true: default -> sav/
    env.config.use_save_folder = true;
    assert_eq!(env.eval_int("SAVETEXT(\"a\", 3)"), 1);
    assert!(sav.is_file());
    assert!(!root.exists());
    assert_eq!(env.eval_str("LOADTEXT(3)"), "a");

    // Existing file is always overwritten (arg 3 is force_savdir, not a guard)
    assert_eq!(env.eval_int("SAVETEXT(\"b\", 3, 0)"), 1);
    assert_eq!(env.eval_str("LOADTEXT(3)"), "b");
    assert_eq!(env.eval_int("SAVETEXT(\"c\", 3, 1)"), 1);
    assert_eq!(env.eval_str("LOADTEXT(3, 1)"), "c");

    // force_UTF8 writes UTF-8 with BOM; non-forced uses the legacy encoding
    assert_eq!(env.eval_int("SAVETEXT(\"あ\", 3, 0, 1)"), 1);
    let bytes = std::fs::read(&sav).unwrap();
    assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
    assert_eq!(&bytes[3..], "あ".as_bytes());
    assert_eq!(env.eval_str("LOADTEXT(3)"), "あ");
    assert_eq!(env.eval_int("SAVETEXT(\"あ\", 3, 0, 0)"), 1);
    let bytes = std::fs::read(&sav).unwrap();
    assert_ne!(&bytes[..3.min(bytes.len())], &[0xEF, 0xBB, 0xBF]);
    assert_eq!(env.eval_str("LOADTEXT(3)"), "あ");

    // BOM-less UTF-8 is decoded as UTF-8 only with force_UTF8
    std::fs::write(&sav, "い".as_bytes()).unwrap();
    assert_eq!(env.eval_str("LOADTEXT(3, 0, 1)"), "い");

    // CRLF -> LF
    std::fs::write(&sav, b"x\r\ny\r\n").unwrap();
    assert_eq!(env.eval_str("LOADTEXT(3)"), "x\ny\n");

    // use_save_folder = false: root unless force_savdir
    env.config.use_save_folder = false;
    assert_eq!(env.eval_int("SAVETEXT(\"r\", 3)"), 1);
    assert!(root.is_file());
    assert_eq!(env.eval_str("LOADTEXT(3)"), "r");
    assert_eq!(env.eval_str("LOADTEXT(3, 1)"), "x\ny\n");
    assert_eq!(env.eval_int("SAVETEXT(\"s\", 3, 1)"), 1);
    assert_eq!(env.eval_str("LOADTEXT(3, 1)"), "s");
    assert_eq!(env.eval_str("LOADTEXT(3)"), "r");

    // Out-of-range numbers
    assert_eq!(env.eval_int("SAVETEXT(\"z\", -1)"), 0);
    assert_eq!(env.eval_int("SAVETEXT(\"z\", 9223372036854775807)"), 0);
    assert_eq!(env.eval_str("LOADTEXT(-1)"), "");
    assert_eq!(env.eval_str("LOADTEXT(9223372036854775807)"), "");
    assert_eq!(env.eval_str("LOADTEXT(99)"), "");
}

#[test]
fn savetext_loadtext_argument_checks() {
    let mut env = TestEnv::new("savetext_args", None);
    assert!(env.eval("SAVETEXT(\"a\", 1, , 1)").is_err());
    assert!(env.eval("SAVETEXT(\"a\")").is_err());
    assert!(env.eval("SAVETEXT(\"a\", 1, 0, 0, 0)").is_err());
    assert!(env.eval("SAVETEXT(1, 1)").is_err());
    assert!(env.eval("LOADTEXT()").is_err());
    assert!(env.eval("LOADTEXT(1, , 1)").is_err());
    assert!(env.eval("LOADTEXT(1, 0, 0, 0)").is_err());
    // EM+EE: a string names a file relative to the game folder; one without a ValidExtension
    // extension is refused with an empty result instead of a type error.
    assert_eq!(env.eval("LOADTEXT(\"x\")").unwrap(), Value::Str(String::new()));
    assert!(env.eval("LOADTEXT(\"../x.txt\")").is_ok_and(|v| v == Value::Str(String::new())));
    assert!(env.eval("FIND_CHARADATA(1)").is_err());
    assert!(env.eval("FIND_CHARADATA(\"a\", \"b\")").is_err());
    // Valid arities pass check_args; with no bridge invoker the failure is a runtime one.
    for src in ["FIND_CHARADATA()", "FIND_CHARADATA(\"foo*\")"] {
        let msg = format!("{:?}", env.eval(src).unwrap_err());
        assert!(!msg.contains("引数の数"), "{src}: {msg}");
    }
}

#[derive(Default)]
struct GfxRecorder {
    calls: Vec<GraphicsCall>,
}

impl UserMethodInvoker for GfxRecorder {
    fn call_user_method(
        &mut self,
        _name: &str,
        _args: &[Option<UserCallArg>],
        _env: &mut EvalEnv<'_>,
    ) -> Result<Value, EmueraError> {
        unreachable!()
    }
    fn get_private_var(&self, _: &str, _: &[i64], _: &EvalEnvRef<'_>) -> Result<Value, EmueraError> {
        unreachable!()
    }
    fn set_private_var(
        &mut self,
        _: &str,
        _: &[i64],
        _: Value,
        _: &mut EvalEnv<'_>,
    ) -> Result<(), EmueraError> {
        unreachable!()
    }
    fn plus_private_var(
        &mut self,
        _: &str,
        _: &[i64],
        _: i64,
        _: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        unreachable!()
    }
    fn private_var_lengths(&self, _: &str, _: &EvalEnvRef<'_>) -> Result<emuera_script::VarLengths, EmueraError> {
        unreachable!()
    }
    fn call_graphics(
        &mut self,
        call: GraphicsCall,
        _env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        // Existence probes made before the later arguments are read (C# IsCreated checks).
        if !matches!(call, GraphicsCall::GCreated { .. } | GraphicsCall::SpriteCreated { .. }) {
            self.calls.push(call);
        }
        Ok(7)
    }
}

#[derive(Default)]
struct AnimeConsole {
    timer: Option<i32>,
}
impl ConsoleQuery for AnimeConsole {
    fn set_anime_timer(&mut self, ms: i32) {
        self.timer = Some(ms);
    }
    fn get_key(&self, vk: i64) -> i64 {
        vk + 1
    }
    fn get_key_triggered(&self, vk: i64) -> i64 {
        vk + 2
    }
}

impl TestEnv {
    fn eval_gfx(&mut self, src: &str, inv: &mut GfxRecorder) -> Result<Value, EmueraError> {
        let mut console = HeadlessConsoleQuery::default();
        let ast = {
            let mut pctx = ParseContext {
                config: &self.config,
                constant: &self.constant,
                idents: &self.idents,
                diag: &mut self.diag,
                allow_private_vars: None,
                position: None,
            };
            parse_expression_str(src, &mut pctx)?
        };
        let mut ectx = EvalContext {
            config: &self.config,
            replace: &self.replace,
            constant: &self.constant,
            vars: VarsRef::ReadWrite(&mut self.var_data),
            rng: &mut self.rng,
            idents: &self.idents,
            diag: &mut self.diag,
            console: &mut console,
            user_methods: Some(inv),
            current_function_key: None,
            private_var_defs: None,
            game_dir: Some(&self.dir),
            position: None,
        };
        let folded = restructure(ast, &mut ectx)?;
        eval_expr(&folded, &mut ectx)
    }
}

#[test]
fn graphics_method_arity_and_type_checks() {
    let erh = "#DIM CM, 8, 8\r\n#DIM CM3, 2, 8, 8\r\n#DIM ONED, 8\r\n";
    let mut env = TestEnv::new("gfx_args", Some(("g.erh", erh)));
    let mut inv = GfxRecorder::default();
    let ok = [
        "GSETCOLOR(1, 0xFF0000, 2, 3)",
        "GSETBRUSH(1, 5)",
        "GSETFONT(1, \"f\", 12)",
        "GSETPEN(1, 5, 2)",
        "GDRAWSPRITE(1, \"s\")",
        "GDRAWSPRITE(1, \"s\", 1, 2)",
        "GDRAWSPRITE(1, \"s\", 1, 2, 3, 4)",
        "GDRAWSPRITE(1, \"s\", 1, 2, 3, 4, CM)",
        "GDRAWSPRITE(1, \"s\", 1, 2, 3, 4, CM3)",
        "GDRAWG(1, 2, 0, 0, 1, 1, 0, 0, 1, 1)",
        "GDRAWG(1, 2, 0, 0, 1, 1, 0, 0, 1, 1, CM)",
        "GDRAWGWITHMASK(1, 2, 3, 4, 5)",
        "SPRITECREATE(\"n\", 1)",
        "SPRITECREATE(\"n\", 1, 0, 0, 5, 5)",
        "CBGSETBMAPG(3)",
        "CBGREMOVEBMAP()",
        "CBGSETBUTTONSPRITE(1, \"a\", \"b\", 0, 0, 1)",
        "CBGSETBUTTONSPRITE(1, \"a\", \"b\", 0, 0, 1, \"tip\")",
    ];
    for src in ok {
        // CM:0:0 style whole-array references evaluate their (absent) indices lazily; use explicit windows.
        let src = src.replace(", CM)", ", CM:0:0)").replace(", CM3)", ", CM3:0:0:0)");
        assert_eq!(env.eval_gfx(&src, &mut inv).unwrap(), Value::Int(7), "{src}");
    }
    assert_eq!(inv.calls.len(), ok.len());
    let bad = [
        "GSETCOLOR(1, 2)",
        "GSETBRUSH(1, 2, 3)",
        "GSETFONT(1, \"f\")",
        // EM+EE: GSETFONT takes an optional 4th argument (font style), so 4 args are valid.
        "GSETFONT(1, \"f\", 2, 3, 4)",
        "GSETPEN(1, 2)",
        "GDRAWSPRITE(1, \"s\", 1)",
        "GDRAWSPRITE(1, \"s\", 1, 2, 3)",
        "GDRAWSPRITE(1, \"s\", , 2)",
        "GDRAWSPRITE(1, \"s\", 1, 2, 3, 4, ONED:0)",
        "GDRAWSPRITE(1, \"s\", 1, 2, 3, 4, 5)",
        "GDRAWG(1, 2, 0, 0, 1, 1, 0, 0, 1)",
        "GDRAWG(1, 2, 0, , 1, 1, 0, 0, 1, 1)",
        "GDRAWG(1, 2, 0, 0, 1, 1, 0, 0, 1, 1, ONED:0)",
        "GDRAWGWITHMASK(1, 2, 3, 4, 5, 6, 7)",
        "GDRAWGWITHMASK(1, 2, 3)",
        "SPRITECREATE(\"n\", 1, 0)",
        "SPRITECREATE(\"n\", 1, 0, 0, 5)",
        "SPRITECREATE(\"n\", 1, 0, , 5, 5)",
        "CBGSETBMAPG(1, 2, 3, 4)",
        "CBGREMOVEBMAP(1)",
        "CBGSETBUTTONSPRITE(1, \"a\", \"b\", 0, 0)",
        "CBGSETBUTTONSPRITE(1, \"a\", \"b\", , 0, 1)",
        "CBGSETBUTTONSPRITE(1, \"a\", \"b\", 0, 0, 1, 2)",
    ];
    for src in bad {
        let r = env.eval_gfx(src, &mut inv);
        assert!(r.is_err() && !matches!(r, Err(EmueraError::NotImpl { .. })), "{src}: {r:?}");
    }
}

#[test]
fn gdrawsprite_gdrawg_color_matrix_and_restructure() {
    let erh = "#DIM CM, 8, 8\r\n#DIM CM3, 2, 8, 8\r\n#DIM SMALL, 4, 4\r\n";
    let mut env = TestEnv::new("gfx_cm", Some(("g.erh", erh)));
    {
        let Some(emuera_data::UserDefinedVarStorage::Int2D(a)) =
            env.var_data.user_def_storage.get_mut("CM")
        else {
            panic!("CM must be Int2D");
        };
        for x in 0..5 {
            for y in 0..5 {
                *a.get_mut(1 + x, 2 + y).unwrap() = (x * 5 + y) as i64 * 128;
            }
        }
        let Some(emuera_data::UserDefinedVarStorage::Int3D(b)) =
            env.var_data.user_def_storage.get_mut("CM3")
        else {
            panic!("CM3 must be Int3D");
        };
        *b.get_mut(1, 3, 3).unwrap() = 256;
        *b.get_mut(1, 7, 7).unwrap() = 512;
    }
    let mut inv = GfxRecorder::default();
    env.eval_gfx("GDRAWSPRITE(1, \"s\", 1, 2, 3, 4, CM:1:2)", &mut inv).unwrap();
    let GraphicsCall::GDrawSprite { x, y, size, color_matrix: Some(cm), .. } = &inv.calls[0] else {
        panic!("{:?}", inv.calls[0]);
    };
    assert_eq!((*x, *y, *size), (1, 2, Some((3, 4))));
    assert_eq!(cm[0][0], 0.0);
    assert_eq!(cm[0][1], 0.5);
    assert_eq!(cm[4][4], 12.0);
    env.eval_gfx("GDRAWG(1, 2, 0, 0, 1, 1, 0, 0, 1, 1, CM3:1:3:3)", &mut inv).unwrap();
    let GraphicsCall::GDrawG { color_matrix: Some(cm), .. } = &inv.calls[1] else {
        panic!();
    };
    assert_eq!(cm[0][0], 1.0);
    assert_eq!(cm[4][4], 2.0);
    // Out of range windows are rejected
    assert!(env.eval_gfx("GDRAWSPRITE(1, \"s\", 0, 0, 1, 1, CM:4:0)", &mut inv).is_err());
    assert!(env.eval_gfx("GDRAWSPRITE(1, \"s\", 0, 0, 1, 1, CM:0:4)", &mut inv).is_err());
    assert!(env.eval_gfx("GDRAWSPRITE(1, \"s\", 0, 0, 1, 1, SMALL:0:0)", &mut inv).is_err());
    assert!(env.eval_gfx("GDRAWSPRITE(1, \"s\", 0, 0, 1, 1, CM3:2:0:0)", &mut inv).is_err());
    assert!(env.eval_gfx("GDRAWSPRITE(1, \"s\", 0, 0, 1, 1, CM3:0:4:0)", &mut inv).is_err());
    assert_eq!(inv.calls.len(), 2);
    env.eval_gfx("GDRAWSPRITE(1, \"s\")", &mut inv).unwrap();
    assert!(matches!(
        &inv.calls[2],
        GraphicsCall::GDrawSprite { x: 0, y: 0, size: None, color_matrix: None, .. }
    ));
}

#[test]
fn anime_timer_and_key_methods() {
    let mut env = TestEnv::new("anime", None);
    let mut con = AnimeConsole::default();
    assert_eq!(env.eval_with_console("SETANIMETIMER(16)", &mut con).unwrap(), Value::Int(1));
    assert_eq!(con.timer, Some(16));
    assert_eq!(env.eval_with_console("SETANIMETIMER(-5)", &mut con).unwrap(), Value::Int(1));
    assert_eq!(con.timer, Some(-5));
    assert!(env.eval_with_console("SETANIMETIMER(32768)", &mut con).is_err());
    assert!(env.eval_with_console("SETANIMETIMER(-2147483649)", &mut con).is_err());
    assert_eq!(con.timer, Some(-5));
    assert_eq!(env.eval_with_console("GETKEY(10)", &mut con).unwrap(), Value::Int(11));
    assert_eq!(env.eval_with_console("GETKEYTRIGGERED(10)", &mut con).unwrap(), Value::Int(12));
    assert_eq!(env.eval_int("GETKEY(10)"), 0);
    assert!(matches!(
        env.eval("SPRITECREATE(\"n\", 1)"),
        Err(EmueraError::NotImpl { .. })
    ));
}

#[test]
fn em_ee_varsize_dimension_base_and_header_continuation() {
    let mut env = TestEnv::new("varsize_base", Some(("test.erh", "#DIM MATRIX, 3, 5\n")));
    assert_eq!(env.eval_int(r#"VARSIZE("MATRIX")"#), 3);
    assert_eq!(env.eval_int(r#"VARSIZE("MATRIX", 0)"#), 3);
    assert_eq!(env.eval_int(r#"VARSIZE("MATRIX", 1)"#), 5);
    assert!(env.eval(r#"VARSIZE("MATRIX", 2)"#).is_err());

    env.config.varsize_dim_config = true;
    assert_eq!(env.eval_int(r#"VARSIZE("MATRIX")"#), 3);
    assert_eq!(env.eval_int(r#"VARSIZE("MATRIX", 1)"#), 3);
    assert_eq!(env.eval_int(r#"VARSIZE("MATRIX", 2)"#), 5);
    assert!(env.eval(r#"VARSIZE("MATRIX", 0)"#).is_err());

    env.config.replace_continuation_br.clear();
    let erb = env.dir.join("erb");
    std::fs::write(erb.join("test.erh"), "{\n#DIM JOINED, 1\n2\n}\n").unwrap();
    let mut idents = IdentifierDictionary::new(&env.config, &env.constant);
    let result = HeaderFileLoader::load_header_files(
        &erb, &env.config, &env.replace, &RenameMap::default(), &env.constant,
        &mut env.var_data, &mut idents, &mut env.diag,
    ).unwrap();
    assert!(!result.had_error, "{:?}", env.diag.warnings());
    env.idents = idents;
    assert_eq!(env.eval_int(r#"VARSIZE("JOINED")"#), 12);
}

#[test]
fn em_ee_header_folding_does_not_use_unloaded_erd_tables() {
    let mut env = TestEnv::new("erd_header", Some(("test.erh", r#"
#DIM BUILTIN_LOOKUP = GETNUM(ABL, "感覚")
#DIM HOGE, 3
#DIM EARLY_GETNUM = GETNUM(HOGE, "AAA")
#DIM EARLY_GETNUMB = GETNUMB("HOGE", "AAA")
#DIMS EARLY_ERDNAME = ERDNAME(HOGE, 0)
"#)));
    assert_eq!(env.eval_int("BUILTIN_LOOKUP"), 1);
    assert!(env.header_res.had_error);
    let warnings = env.diag.warnings();
    for line in 4..=6 {
        assert!(warnings.iter().any(|warning| {
            warning.level == WarningLevel::Error
                && warning.message.contains("配列の初期値には定数のみ指定できます")
                && warning.position.as_ref().is_some_and(|pos| pos.line_no == line)
        }), "{warnings:?}");
    }
}

#[test]
fn em_ee_reference_erd_fixture_is_read_only() {
    let root = std::path::Path::new(r"E:\AI_temp\Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan");
    let csv = root.join("CSV");
    let erb = root.join("ERB");
    let base_csv = csv.join("GameBase.csv");
    if !base_csv.is_file() || !erb.join("ERH.ERH").is_file() {
        eprintln!("EM+EE reference fixture is unavailable at {}", root.display());
        return;
    }

    let mut diag = DiagnosticSink::new(0, false);
    let config = Config { use_erd: true, ..Config::default() };
    let replace = ReplaceConfig::default();
    let base = GameBase::load_from_csv(&base_csv, &config, &mut diag).unwrap();
    let mut constant = ConstantData::load_data(&csv, &config, &mut diag).unwrap();
    let mut vars = VariableData::new(base, &constant, &replace);
    let mut idents = IdentifierDictionary::new(&config, &constant);
    let headers = HeaderFileLoader::load_header_files(
        &erb, &config, &replace, &RenameMap::default(), &constant, &mut vars, &mut idents, &mut diag,
    ).unwrap();
    assert!(!headers.had_error, "{:?}", diag.warnings());
    HeaderFileLoader::load_erd_files(&csv, &erb, &config, &vars, &mut constant, &mut diag).unwrap();
    vars.add_pseudo_character(&constant, &replace);
    vars.int_1d_mut(VariableCode::TARGET)[0] = 0;
    let mut console = HeadlessConsoleQuery::default();
    let mut rng = Sfmt19937::from_seed(0);
    let mut eval = |src: &str| -> Result<Value, EmueraError> {
        let mut parse_ctx = ParseContext {
            config: &config, constant: &constant, idents: &idents, diag: &mut diag,
            allow_private_vars: None, position: None,
        };
        let ast = parse_expression_str(src, &mut parse_ctx)?;
        let mut eval_ctx = EvalContext {
            config: &config, replace: &replace, constant: &constant, vars: VarsRef::ReadWrite(&mut vars),
            rng: &mut rng, idents: &idents, diag: &mut diag, console: &mut console,
            user_methods: None, current_function_key: None, private_var_defs: None,
            game_dir: None, position: None,
        };
        let folded = restructure(ast, &mut eval_ctx)?;
        eval_expr(&folded, &mut eval_ctx)
    };
    for (expression, expected) in [
        ("HOGE:あああ", 0),
        ("HOGE:ううう", 2),
        ("CHOGE:AAA", 0),
        ("CHOGE:0:AAA", 0),
        ("HOGE2D:あああ:ききき", 0),
        ("HOGE3D:あああ:ききき:すすす", 0),
        ("COLUMNDIV:0:CREATED", 0),
        (r#"GETNUM(HOGE, "ううう")"#, 2),
        (r#"GETNUM(CHOGE, "BBB")"#, 1),
        (r#"GETNUM(HOGE2D, "ききき", 2)"#, 1),
        (r#"GETNUMB("HOGE3D", "すすす", 3)"#, 2),
        (r#"GETNUM(COLUMNDIV, "WIDTH", 2)"#, 1),
    ] {
        assert_eq!(eval(expression).unwrap_or_else(|error| panic!("{expression}: {error}")), Value::Int(expected));
    }
    assert_eq!(eval("ERDNAME(HOGE3D, 2, 3)").unwrap(), Value::Str("すすす".into()));
    assert!(eval("CHOGE:AAA:BBB").unwrap_err().to_string().contains("登録番号"));
    assert!(eval(r#"HOGE:"missing""#).unwrap_err().to_string().contains("ERD変数HOGE"));
}

/// .NET Regex 互換: 後方参照・先読み/後読みを含むパターン (eratohoK `@SINGLE_DRAWLINE` が使用)。
#[test]
fn regex_backreference_and_lookaround_dotnet_compat() {
    let erh = "#DIMS LINES = \"ab\", \"----------------\", \"x\"\r\n";
    let mut env = TestEnv::new("regex_compat", Some(("r.erh", erh)));
    // eratohoK ERB/SYSTEM/_FUNCTION.ERB: FINDELEMENT(TMP, "([^ ])\\1{15}", 0, 1, 0)
    assert_eq!(env.eval_int(r#"FINDELEMENT(LINES, "([^ ])\\1{15}")"#), 1);
    assert_eq!(env.eval_int(r#"FINDELEMENT(LINES, "([^ ])\\1{15}", 0, 1, 0)"#), -1);
    assert_eq!(env.eval_int(r#"FINDELEMENT(LINES, "(.)\\1+", 0, 3, 1)"#), 1);
    assert_eq!(env.eval_int(r#"STRCOUNT("aabbcd", "(.)\\1")"#), 2);
    assert_eq!(env.eval_int(r#"STRCOUNT("a1b2c", "(?<=[a-z])\\d")"#), 2);
    assert_eq!(env.eval_str(r#"REPLACE("aabbcd", "(.)\\1", "[$1]")"#), "[a][b]cd");
    assert_eq!(env.eval_str(r#"REPLACE("price100", "\\d+(?!\\d)", "N")"#), "priceN");
}

/// C# __INT_MAX__ / __INT_MIN__ は CanRestructure = true のため定数配列の初期値に使える
/// (erablue_resort DIM.ERH: `#DIM CONST 年齢ボーダー, (年齢層_最大 + 1) = ..., __INT_MAX__`)。
#[test]
fn int_max_min_fold_in_const_array_initializer() {
    let erh = "#DIM CONST BORDER, 3 = 0, __INT_MAX__, __INT_MIN__\r\n";
    let mut env = TestEnv::new("int_max_fold", Some(("b.erh", erh)));
    assert!(!env.header_res.had_error, "{:?}", env.diag.warnings());
    assert_eq!(env.eval_int("BORDER:1"), i64::MAX);
    assert_eq!(env.eval_int("BORDER:2"), i64::MIN);
}

// ---- Audit areas 03/04 regression tests ----

#[test]
fn audit_nested_ternary_is_right_associative() {
    let mut env = TestEnv::new("audit_ternary", None);
    // `a ? b # c ? d # e` must parse as `a ? b # (c ? d # e)`.
    assert_eq!(env.eval_int("1 ? 10 # 0 ? 20 # 30"), 10);
    assert_eq!(env.eval_int("0 ? 10 # 1 ? 20 # 30"), 20);
    assert_eq!(env.eval_int("0 ? 10 # 0 ? 20 # 30"), 30);
    // (1 ? 0 # 5) ? 20 # 30 would be 30 under left-assoc; right-assoc gives 0.
    assert_eq!(env.eval_int("1 ? 0 # 5 ? 20 # 30"), 0);
    // Nesting in the middle branch.
    assert_eq!(env.eval_int("1 ? 0 ? 1 # 2 # 3"), 2);
    assert_eq!(env.eval_int("1 ? 1 ? 1 # 2 # 3"), 1);
    assert_eq!(env.eval_int("0 ? 1 ? 1 # 2 # 3"), 3);
    assert_eq!(env.eval_str("0 ? \"a\" # 1 ? \"b\" # \"c\""), "b");
    // Unbalanced operators are rejected.
    assert!(env.eval("1 ? 2").is_err());
}

#[test]
fn audit_case_is_accepts_any_binary_operator() {
    let mut env = TestEnv::new("audit_case_is", None);
    let opts = LexOptions {
        system_allow_full_space: true,
        system_ignore_triple_symbol: false,
        debug_mode: false,
        use_macro: env.idents.use_macro(),
        has_rename_dic: false,
    };
    let mut st = StringStream::new("IS & 1");
    let mut wc = LexicalAnalyzer::analyse(
        &mut st,
        LexEndWith::EoL,
        LexAnalyzeFlag::ALLOW_SINGLE_QUOTATION_STR,
        &opts,
        &env.idents,
        Some((&mut env.diag, None)),
    )
    .unwrap();
    let mut pctx = ParseContext {
        config: &env.config,
        constant: &env.constant,
        idents: &env.idents,
        diag: &mut env.diag,
        allow_private_vars: None,
        position: None,
    };
    // Emuera 1824 only requires a binary operator after IS (bitwise `&` is valid).
    let cases = parse_case_expressions(&mut wc, &mut pctx).unwrap();
    let mut console = HeadlessConsoleQuery::default();
    let mut ectx = EvalContext {
        config: &env.config,
        replace: &env.replace,
        constant: &env.constant,
        vars: VarsRef::ReadWrite(&mut env.var_data),
        rng: &mut env.rng,
        idents: &env.idents,
        diag: &mut env.diag,
        console: &mut console,
        user_methods: None,
        current_function_key: None,
        private_var_defs: None,
        game_dir: Some(&env.dir),
        position: None,
    };
    assert!(eval_case_match(&Value::Int(3), &cases[0], &mut ectx).unwrap());
    assert!(!eval_case_match(&Value::Int(2), &cases[0], &mut ectx).unwrap());
}

#[test]
fn audit_math_overflow_and_precision_edges() {
    let mut env = TestEnv::new("audit_math", None);
    // C# CBRT truncates Math.Pow(v, 1.0 / 3.0): 64 gives 3.999.. and so 3 (Survey MATHINVOKE).
    assert_eq!(env.eval_int("CBRT(64)"), 3);
    assert_eq!(env.eval_int("CBRT(63)"), 3);
    assert_eq!(env.eval_int("CBRT(125)"), 4);
    assert_eq!(env.eval_int("CBRT(1000000)"), 99);
    assert_eq!(env.eval_int("CBRT(0)"), 0);
    assert_eq!(env.eval_int("CBRT(9223372036854775807)"), 2_097_151);
    assert!(env.eval("CBRT(-8)").is_err());
    // RAND over the full i64 span must not overflow.
    for _ in 0..16 {
        let _ = env.eval_int("RAND(-9223372036854775807 - 1, 9223372036854775807)");
        let v = env.eval_int("RAND(-5, 5)");
        assert!((-5..5).contains(&v));
    }
    assert!(env.eval("RAND(0)").is_err());
    assert!(env.eval("RAND(5, 5)").is_err());
    // i64::MIN formatting must not panic on abs().
    let s = env.eval_str("TOSTR(-9223372036854775807 - 1, \"#,0\")");
    assert!(s.starts_with('-'), "{s}");
    // STRJOIN with an out-of-range start is an error, not an overflow panic.
    assert!(env.eval("STRJOIN(RESULTS, \",\", -9223372036854775807)").is_err());
    assert!(env.eval("STRJOIN(RESULTS, \",\", -9223372036854775807 - 1)").is_err());
    assert!(env.eval("STRJOIN(RESULTS, \",\", 0, 9223372036854775807)").is_err());
}

#[test]
fn audit_array_methods_keep_const_array_operands() {
    let mut env = TestEnv::new(
        "audit_const_arr",
        Some(("defs.erh", "#DIM CONST AUDIT_CARR = 4, 9, 2\r\n#DIMS CONST AUDIT_CSTR = \"x\", \"y\"\r\n")),
    );
    assert_eq!(env.eval_int("SUMARRAY(AUDIT_CARR)"), 15);
    assert_eq!(env.eval_int("MAXARRAY(AUDIT_CARR)"), 9);
    assert_eq!(env.eval_int("MINARRAY(AUDIT_CARR)"), 2);
    assert_eq!(env.eval_int("INRANGEARRAY(AUDIT_CARR, 3, 10)"), 2);
    // REPLACE mode 1 reads replacements from a (const) string array.
    assert_eq!(env.eval_str("REPLACE(\"a-b\", \"[ab]\", AUDIT_CSTR, 1)"), "x-y");
    assert_eq!(env.eval_str("REPLACE(\"a-a\", \"a\", \"z\")"), "z-z");
}

#[test]
fn audit_html_string_lines_default_wraps_by_columns() {
    let mut env = TestEnv::new("audit_html_lines", None);
    assert_eq!(env.eval_int("HTML_STRINGLINES(\"abcdef\", 3)"), 2);
    assert_eq!(env.eval_int("HTML_STRINGLINES(\"abcdefg\", 3)"), 3);
    assert_eq!(env.eval_int("HTML_STRINGLINES(\"\", 3)"), 1);
    // A character wider than the limit still makes progress (no infinite loop / undercount).
    assert_eq!(env.eval_int("HTML_STRINGLINES(\"あいう\", 1)"), 3);
}

#[test]
fn audit_erh_preprocessor_and_dim_keyword_checks() {
    // [SKIPSTART]..[SKIPEND] and false [IF] branches in an ERH are not parsed as #DIM.
    let skipped = "[SKIPSTART]\r\n#DIM BAD_ARR, NO_SUCH_CONST\r\n[SKIPEND]\r\n[IF NO_SUCH_MACRO]\r\n#DIM BAD2, NO_SUCH_CONST\r\n[ENDIF]\r\n#DIM AUDIT_OK = 7\r\n";
    let mut env = TestEnv::new("audit_erh_pp", Some(("pp.erh", skipped)));
    assert!(!env.header_res.had_error, "{:?}", env.drain_warnings());
    assert_eq!(env.eval_int("AUDIT_OK"), 7);

    let unclosed = "[SKIPSTART]\r\n#DIM AUDIT_X\r\n";
    let env = TestEnv::new("audit_erh_unclosed", Some(("pp.erh", unclosed)));
    assert!(env.header_res.had_error);

    // REF is only valid for private (function-local) declarations.
    let env = TestEnv::new("audit_erh_ref", Some(("ref.erh", "#DIM REF AUDIT_R, 0\r\n")));
    assert!(env.header_res.had_error);

    // C# has no duplicate check for GLOBAL.
    let env = TestEnv::new("audit_erh_global2", Some(("g.erh", "#DIM GLOBAL GLOBAL AUDIT_G\r\n")));
    assert!(!env.header_res.had_error);
}
