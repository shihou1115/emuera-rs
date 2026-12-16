use emuera_core::{Config, DiagnosticSink, ReplaceConfig, Sfmt19937};
use emuera_data::{ConstantData, GameBase, UserDefScope, UserDefinedVarDef, VariableData};
use emuera_script::{
    EvalContext, FunctionCode, HeadlessConsoleQuery, IdentifierDictionary, InstructionArg,
    ParseContext, Value, VarsRef, build_instruction_arg, eval_expr, parse_expression_str,
};

fn run(test: impl FnOnce(&mut EvalContext<'_>)) {
    let config = Config::default();
    let replace = ReplaceConfig::default();
    let constant = ConstantData::default();
    let mut vars = VariableData::new(GameBase::default(), &constant, &replace);
    let mut idents = IdentifierDictionary::new(&config, &constant);
    for (name, is_str, lengths) in [
        ("COLS", true, vec![5]),
        ("KEYS", false, vec![4]),
        ("SHORT", false, vec![1]),
        ("MAT", false, vec![4, 2]),
        ("CUBE", true, vec![4, 2, 2]),
    ] {
        idents.add_user_var(UserDefinedVarDef {
            name: name.into(), is_str, is_savedata: false, is_global: false,
            is_const: false, is_ref: false, chara_data: false, scope: UserDefScope::Static,
            lengths, default_int: vec![], default_str: vec![],
        }, &mut vars).unwrap();
    }
    test(&mut EvalContext {
        config: &config, replace: &replace, constant: &constant, vars: VarsRef::ReadWrite(&mut vars),
        rng: &mut Sfmt19937::from_seed(1), idents: &idents, diag: &mut DiagnosticSink::default(),
        console: &mut HeadlessConsoleQuery::default(), user_methods: None,
        current_function_key: None, private_var_defs: None, game_dir: None, position: None,
    });
}

fn evaluate(src: &str, ctx: &mut EvalContext<'_>) -> Value {
    let expr = parse_expression_str(src, &mut ParseContext {
        config: ctx.config, constant: ctx.constant, idents: ctx.idents, diag: ctx.diag,
        allow_private_vars: None, position: None,
    }).unwrap_or_else(|err| panic!("{src}: {err}"));
    eval_expr(&expr, ctx).unwrap_or_else(|err| panic!("{src}: {err}"))
}

fn ints(ctx: &mut EvalContext<'_>, cases: &[(&str, i64)]) {
    for &(src, expected) in cases {
        assert_eq!(evaluate(src, ctx), Value::Int(expected), "{src}");
    }
}

fn string(ctx: &mut EvalContext<'_>, src: &str, expected: &str) {
    assert_eq!(evaluate(src, ctx), Value::Str(expected.into()), "{src}");
}

fn statement(ctx: &mut EvalContext<'_>, src: &str) {
    let InstructionArg::MethodExpr(expr) =
        build_instruction_arg(FunctionCode::Method, src, ctx, false).unwrap()
    else { panic!("expected method expression"); };
    match eval_expr(&expr, ctx).unwrap() {
        Value::Int(n) => ctx.vars.as_mut().unwrap().set_result(n),
        Value::Str(s) => ctx.vars.as_mut().unwrap().set_results(s),
    }
}

#[test]
fn xml_store_select_and_edit() {
    run(|ctx| {
        ints(ctx, &[
            (r#"XML_DOCUMENT(1,"<r><a>x</a><a>y</a></r>")"#, 1),
            (r#"XML_DOCUMENT("1","invalid")"#, 0),
            (r#"XML_EXIST("1")"#, 1),
            (r#"XML_GET(1,"/r/a",1,1)"#, 2),
        ]);
        string(ctx, "RESULTS:1", "y");
        ints(ctx, &[(r#"XML_GET_BYNAME("1","/r",COLS,2)"#, 1)]);
        string(ctx, "COLS:0", "<a>x</a><a>y</a>");
        ints(ctx, &[(r#"XML_GET(1,"/r/a",COLS,3)"#, 2)]);
        string(ctx, "COLS:1", "<a>y</a>");
        ints(ctx, &[(r#"XML_GET("<r/>","/r",COLS,4)"#, 1)]);
        string(ctx, "COLS:0", "r");
        statement(ctx, r#"XML_SET 1,"/r/a","z",0,1"#);
        string(ctx, "XML_TOSTR(1)", "<r><a>x</a><a>y</a></r>");
        ints(ctx, &[
            (r#"XML_SET_BYNAME("1","/r/a","z",1,1)"#, 2),
            (r#"XML_ADDNODE(1,"/r","<b/>","p","v",0)"#, 1),
            (r#"XML_ADDNODE_BYNAME("1","/r/b","<c/>",1)"#, 1),
            (r#"XML_ADDNODE(1,"/r/b","<d/>",2)"#, 1),
            (r#"XML_ADDATTRIBUTE(1,"/r/b","q","w")"#, 1),
            (r#"XML_ADDATTRIBUTE_BYNAME("1","/r/b/@q","p2","v2",1)"#, 1),
            (r#"XML_ADDATTRIBUTE(1,"/r/b/@q","p3","v3",2)"#, 1),
            (r#"XML_REMOVEATTRIBUTE(1,"/r/b/@p")"#, 1),
            (r#"XML_REMOVEATTRIBUTE_BYNAME("1","/r/b/@q")"#, 1),
            (r#"XML_REMOVENODE(1,"/r/c")"#, 1),
            (r#"XML_REMOVENODE_BYNAME("1","/r/d")"#, 1),
            (r#"XML_REPLACE_BYNAME("1","/r/b","<e/>")"#, 1),
            (r#"XML_REPLACE(1,"<fresh><a/></fresh>")"#, 1),
        ]);
        ctx.vars.as_mut().unwrap().set_results("<r><a/></r>");
        ints(ctx, &[
            (r#"XML_REPLACE(RESULTS:0,"/r/a","<b/>")"#, 1),
            (r#"XML_GET(RESULTS:0,"/r/b")"#, 1),
            ("XML_RELEASE(1)", 1),
            ("XML_RELEASE(1)", 1),
            ("XML_EXIST(1)", 0),
            (r#"XML_GET(1,"/r")"#, -1),
        ]);
        string(ctx, "XML_TOSTR(1)", "");
    });
}

#[test]
fn map_order_counts_and_xml() {
    run(|ctx| {
        ints(ctx, &[
            (r#"MAP_CREATE("m")"#, 1), (r#"MAP_CREATE("m")"#, 0),
            (r#"MAP_EXIST("m")"#, 1), (r#"MAP_HAS("missing","a")"#, -1),
            (r#"MAP_SET("m","a","one")"#, 1), (r#"MAP_SET("m","b","two")"#, 1),
            (r#"MAP_HAS("m","a")"#, 1), (r#"MAP_SIZE("m")"#, 2),
        ]);
        string(ctx, r#"MAP_GET("m","b")"#, "two");
        string(ctx, r#"MAP_GETKEYS("m")"#, "a,b");
        statement(ctx, r#"MAP_GETKEYS("m",1)"#);
        string(ctx, "RESULTS:0", "a");
        string(ctx, "RESULTS:1", "b");
        string(ctx, r#"MAP_GETKEYS("m",COLS,1)"#, "");
        string(ctx, "COLS:1", "b");
        ints(ctx, &[("RESULT:0", 2)]);
        statement(ctx, r#"MAP_TOXML("m")"#);
        ints(ctx, &[
            (r#"MAP_REMOVE("m","a")"#, 1), (r#"MAP_CLEAR("m")"#, 1),
            (r#"MAP_FROMXML("m",RESULTS:0)"#, 1), (r#"MAP_SIZE("m")"#, 2),
            (r#"MAP_RELEASE("m")"#, 1), (r#"MAP_EXIST("m")"#, 0),
            (r#"MAP_FROMXML("m","invalid")"#, 0),
        ]);
    });
}

#[test]
fn table_schema_cells_rows_and_xml() {
    run(|ctx| {
        ints(ctx, &[
            (r#"DT_CREATE("t")"#, 1), (r#"DT_CREATE("t")"#, 0), (r#"DT_EXIST("t")"#, 1),
            (r#"DT_NOCASE("t",1)"#, 1),
            (r#"DT_COLUMN_ADD("t","small",1)"#, 1),
            (r#"DT_COLUMN_ADD("t","n","int16",0)"#, 1),
            (r#"DT_COLUMN_ADD("t","i",3)"#, 1),
            (r#"DT_COLUMN_ADD("t","s","string")"#, 1),
            (r#"DT_COLUMN_ADD("t","id",99)"#, 0),
            (r#"DT_COLUMN_EXIST("t","small")"#, 1),
            (r#"DT_COLUMN_EXIST("t","n")"#, 2),
            (r#"DT_COLUMN_EXIST("t","i")"#, 3),
            (r#"DT_COLUMN_EXIST("t","id")"#, 4),
            (r#"DT_COLUMN_EXIST("t","s")"#, 5),
            (r#"DT_COLUMN_LENGTH("t")"#, 5),
            (r#"DT_COLUMN_NAMES("t",COLS)"#, 5),
        ]);
        string(ctx, "COLS:2", "n");
        assert!(!ctx.vars.em_ext.data_tables["t"].columns()[2].allow_null);
        statement(ctx, r#"DT_ROW_ADD "t","n",12,"s","value""#);
        ints(ctx, &[
            (r#"DT_ROW_LENGTH("t")"#, 1),
            (r#"DT_CELL_GET("t",0,"n")"#, 12),
            (r#"DT_CELL_ISNULL("t",0,"n")"#, 0),
            (r#"DT_CELL_ISNULL("t",0,"small")"#, 1),
            (r#"DT_CELL_ISNULL("t",1,"small")"#, -2),
            (r#"DT_CELL_ISNULL("missing",0,"small")"#, -1),
            (r#"DT_CELL_SET("t",0,"n","bad")"#, -2),
            ("DT_CELL_SET(\"t\",0,\"s\",\"bad\x01\")", -2),
            (r#"DT_CELL_SET("t",0,"id",0)"#, 0),
            (r#"DT_CELL_SET("t",9,"n",0)"#, -3),
            (r#"DT_CELL_SET("missing",0,"n",0)"#, -1),
            (r#"DT_CELL_SET("t",0,"s")"#, 1),
            (r#"DT_ROW_SET("t",RESULT:0,"s","new")"#, 1),
        ]);
        string(ctx, r#"DT_CELL_GETS("t",0,"s")"#, "new");
        string(ctx, r#"DT_CELL_GETS("t",0,"n")"#, "12");
        let id = evaluate("RESULT:0", ctx);
        statement(ctx, r#"DT_SELECT "t","n = 12""#);
        ints(ctx, &[("RESULT:0", 1)]);
        assert_eq!(evaluate("RESULT:1", ctx), id);
        ints(ctx, &[(r#"DT_SELECT("t",,,KEYS)"#, 1)]);
        assert_eq!(evaluate("KEYS:0", ctx), id);
        statement(ctx, r#"DT_TOXML "t",COLS:0"#);
        ints(ctx, &[(r#"DT_FROMXML("copy",COLS:0,RESULTS:0)"#, 1)]);
        statement(ctx, r#"DT_TOXML "t""#);
        ints(ctx, &[
            (r#"DT_FROMXML("copy",RESULTS:1,RESULTS:0)"#, 1),
            (r#"DT_FROMXML("copy","bad","bad")"#, 0),
            (r#"DT_ROW_REMOVE("copy",KEYS,1)"#, 1),
            (r#"DT_ROW_REMOVE("t",RESULT:1)"#, 1),
            (r#"DT_COLUMN_REMOVE("t","i")"#, 1),
        ]);
        ctx.vars.as_mut().unwrap().set_results("n");
        ctx.vars.as_mut().unwrap().set_result(7);
        statement(ctx, r#"DT_ROW_ADD "t",RESULTS,RESULT,1"#);
        ints(ctx, &[
            (r#"DT_CELL_GET("t",0,"n")"#, 7),
            (r#"DT_ROW_SET("t",RESULT:0,RESULTS,KEYS,1)"#, 1),
            (r#"DT_CLEAR("t")"#, 1), (r#"DT_ROW_LENGTH("t")"#, 0),
            (r#"DT_ROW_ADD("t","ID",12345,"n",9)"#, 12345),
            (r#"DT_CELL_GET("t",12345,"n",1)"#, 9),
            (r#"DT_CELL_SET("t",12345,"ID",99,1)"#, 0),
            (r#"DT_RELEASE("t")"#, 1), (r#"DT_EXIST("t")"#, 0),
        ]);
    });
}

#[test]
fn array_sort_permutation_and_atomic_validation() {
    use emuera_data::VariableCode;
    run(|ctx| {
        ctx.vars.as_mut().unwrap().set_result_x(&[2, 1, 1, 0]);
        ctx.vars.as_mut().unwrap().set_results_x(&["RESULT".into(), "MAT".into(), "CUBE".into()]);
        use emuera_script::{Expr, var_eval::{set_var_int_at, set_var_str_at}};
        let variable = |name| {
            let Expr::Var(var) = parse_expression_str(name, &mut ParseContext {
                config: ctx.config, constant: ctx.constant, idents: ctx.idents,
                diag: &mut DiagnosticSink::default(), allow_private_vars: None, position: None,
            }).unwrap() else { panic!("expected variable"); };
            var
        };
        let mat = variable("MAT");
        let cube = variable("CUBE");
        for i in 0..4 {
            set_var_int_at(&mat, &[i, 1], 10 + i, ctx).unwrap();
            set_var_str_at(&cube, &[i, 1, 1], i.to_string(), ctx).unwrap();
        }
        statement(ctx, r#"ARRAYMSORTEX "RESULT",RESULTS"#);
        ints(ctx, &[("RESULT:0", 1), ("RESULT:1", 1), ("RESULT:2", 2),
            ("MAT:0:1", 11), ("MAT:1:1", 12), ("MAT:2:1", 10), ("MAT:3:1", 13)]);
        string(ctx, "CUBE:0:1:1", "1");
        string(ctx, "CUBE:1:1:1", "2");
        string(ctx, "CUBE:2:1:1", "0");
        ctx.vars.as_mut().unwrap().set_results_x(&["MAT".into(), "".into()]);
        ctx.vars.as_mut().unwrap().set_result_x(&[3, 2, 1, 0]);
        ints(ctx, &[
            ("ARRAYMSORTEX(RESULT,RESULTS)", 1),
            ("RESULT:0", 3), ("RESULT:1", 2), ("RESULT:2", 1),
            ("MAT:0:1", 10), ("MAT:2:1", 11),
        ]);
        ctx.vars.as_mut().unwrap().set_result_x(&[2, 1, 0, 3]);
        ctx.vars.as_mut().unwrap().set_results_x(&["RESULT".into(), "SHORT".into(), "".into()]);
        ints(ctx, &[
            (r#"ARRAYMSORTEX(RESULT,RESULTS,0,4)"#, 0),
            ("RESULT:0", 2), ("RESULT:1", 1), ("RESULT:3", 3),
        ]);
        ctx.vars.as_mut().unwrap().str_1d_mut(VariableCode::RESULTS)[1] = Some(String::new());
        ints(ctx, &[
            ("ARRAYMSORTEX(RESULT,RESULTS,0,4)", 1),
            ("RESULT:0", 3), ("RESULT:1", 2), ("RESULT:2", 1), ("RESULT:3", 0),
        ]);
        ctx.vars.as_mut().unwrap().set_result_x(&[2, 1, 0, 3]);
        ctx.vars.as_mut().unwrap().set_results_x(&["RESULT".into(), "MAT".into(), "".into()]);
        let cols = variable("COLS");
        set_var_str_at(&cols, &[0], "RESULT".into(), ctx).unwrap();
        assert!(matches!(evaluate(r#"COLS:0"#, ctx), Value::Str(ref s) if s == "RESULT"));
        ints(ctx, &[
            ("ARRAYMSORTEX(COLS:0,RESULTS,1,4)", 1),
            ("RESULT:0", 0), ("RESULT:1", 1), ("RESULT:2", 2), ("RESULT:3", 3),
        ]);
        ctx.vars.as_mut().unwrap().set_results_x(&["MAT:0".into(), "".into()]);
        ints(ctx, &[("ARRAYMSORTEX(COLS:0,RESULTS,1,4)", 0)]);
    });
}

#[test]
fn column_options_keyword_and_values() {
    run(|ctx| {
        let code = FunctionCode::DT_COLUMN_OPTIONS;
        assert!(matches!(
            build_instruction_arg(code, r#""t","n",default,3,DEFAULT,4"#, ctx, false).unwrap(),
            InstructionArg::DtColumnOptions(opts) if opts.options.len() == 2
        ));
        for input in [r#""t","n""#, r#""t","n",UNKNOWN,1"#, r#""t","n",DEFAULT,"#] {
            assert!(build_instruction_arg(code, input, ctx, false).is_err(), "{input}");
        }
    });
}

#[test]
fn survey_native_limit_replace_and_maxarray_edges() {
    // Emuera Compatibility Survey 1.3.0 (Native 1824+v24): AUTO_V2_EXPR_010_LIMIT,
    // AUTO_V2_EXPR_027_REPLACE, CMDMAXARREMPTY / CMDMAXARRREVERSE.
    run(|ctx| {
        let flag = ctx.vars.as_mut().unwrap().int_1d_mut(emuera_data::VariableCode::FLAG);
        flag[..3].copy_from_slice(&[5, 2, 8]);
        ints(ctx, &[
            ("LIMIT(6, 8, 4)", 8),
            ("LIMIT(9, 8, 4)", 4),
            ("LIMIT(3, 4, 8)", 4),
            ("MAXARRAY(FLAG, 1, 1)", 2),
            ("MAXARRAY(FLAG, 2, 1)", 8),
            ("MINARRAY(FLAG, 1, 1)", 2),
        ]);
        string(ctx, r#"REPLACE("aba", "(a)", "$1X")"#, "aXbaX");
        string(ctx, r#"REPLACE("aba", "(a)", "[$&]")"#, "[a]b[a]");
        string(ctx, r#"REPLACE("aba", "a", "$$x$z")"#, "$x$zb$x$z");
    });
}
