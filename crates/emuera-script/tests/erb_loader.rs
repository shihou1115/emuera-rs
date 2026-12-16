use emuera_core::{
    Config, DefineMacro, DiagnosticSink, DisplayWarningFlag, OperatorCode, RenameMap,
    ReplaceConfig, WarningLevel, Word, WordCollection,
};
use emuera_data::{ConstantData, GameBase, VariableCode, VariableData};
use emuera_script::{
    CallArgValue, ErbLoadOptions, ErbLoader, ErbSourceFile, Expr, FunctionCode,
    IdentifierDictionary, InstructionArg, LineKind, Program, SortOrder, TextAlignment, Value,
    ValueType,
};

struct Harness {
    config: Config,
    replace: ReplaceConfig,
    rename: RenameMap,
    constant: ConstantData,
    var_data: VariableData,
    idents: IdentifierDictionary,
    diag: DiagnosticSink,
}

impl Harness {
    fn new() -> Self {
        let config = Config {
            ignore_case: true,
            use_rename_file: true,
            ..Config::default()
        };
        let replace = ReplaceConfig::default();
        let rename = RenameMap::default();
        let constant = ConstantData::new();
        let var_data = VariableData::new(GameBase::default(), &constant, &replace);
        let idents = IdentifierDictionary::new(&config, &constant);
        let diag = DiagnosticSink::new(0, false);
        Self {
            config,
            replace,
            rename,
            constant,
            var_data,
            idents,
            diag,
        }
    }

    fn load_sources(&mut self, files: &[(&str, &str)], opts: ErbLoadOptions) -> Program {
        let sources: Vec<ErbSourceFile> = files
            .iter()
            .map(|(f, c)| ErbSourceFile {
                filename: (*f).to_string(),
                content: (*c).to_string(),
            })
            .collect();
        ErbLoader::load_erb_sources(
            &sources,
            &self.config,
            &self.replace,
            &self.rename,
            &self.constant,
            &mut self.var_data,
            &mut self.idents,
            &mut self.diag,
            opts,
        )
        .unwrap()
    }
}

fn reduce_all() -> ErbLoadOptions {
    ErbLoadOptions {
        debug_mode: false,
        analysis_mode: false,
        force_reduce_all: true,
        // These tests read the parsed arguments, which packing would drop.
        keep_bodies_unpacked: true,
    }
}

#[test]
fn preprocessor_line_continuation_and_rename_expansion() {
    let mut h = Harness::new();
    h.rename.insert("[[FLAG_HP]]".to_string(), "BASE:0".to_string());
    let mut wc = WordCollection::new();
    wc.add(Word::LiteralInt(1));
    h.idents
        .add_macro(DefineMacro::new("ENABLE_FEATURE", wc, 0))
        .unwrap();

    let src = r#"
@SYSTEM_TITLE
[SKIPSTART] ; comment after directive
THIS WOULD BE AN INVALID LINE IF PARSED
{
    unfinished block inside skipstart is ignored
}
[SKIPEND]
[IF ENABLE_FEATURE]
    LOCAL = 10
[ELSEIF DISABLED]
    LOCAL = 20
[ELSE]
    LOCAL = 30
[ENDIF]
[IF_DEBUG]
    DEBUGPRINTL debug only
[ENDIF]
[IF_NDEBUG]
    {
        [[FLAG_HP]] =
        10 +
        20
    }
[ENDIF]
    RETURN
"#;
    let prog = h.load_sources(&[("MAIN.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(
        diags.iter().all(|w| w.level < WarningLevel::Error),
        "unexpected errors: {diags:?}"
    );
    let fl = &prog.labels[0];
    assert_eq!(fl.lines().len(), 3); // LOCAL = 10, BASE:0 = 30, RETURN
    let assign = fl.lines()[1].as_instruction().unwrap();
    assert_eq!(assign.code, FunctionCode::Set);
    match assign.arg.get().unwrap() {
        InstructionArg::Set(set) => {
            assert_eq!(set.lhs.name(), "BASE");
            assert_eq!(set.rhs.as_ref(), &[Expr::Int(30)]);
        }
        other => panic!("expected Set, got {other:?}"),
    }
}

#[test]
fn event_buckets_pri_later_only_local_unification_and_duplicate_dollar() {
    let mut h = Harness::new();
    let f1 = r#"
@EVENTTRAIN
#PRI
#LATER
#LOCALSIZE 5
    LOCAL:4 = 1
    RETURN
"#;
    let f2 = r#"
@EVENTTRAIN
#LOCALSIZE 12
    LOCAL:10 = 2
$LOOP
$LOOP
    RETURN
"#;
    let f3 = r#"
@EVENTSHOP
#ONLY
    RETURN
@EVENTSHOP
    RETURN
"#;
    let prog = h.load_sources(&[("A.ERB", f1), ("B.ERB", f2), ("C.ERB", f3)], reduce_all());
    let diags = h.diag.drain();
    assert!(
        diags
            .iter()
            .any(|w| w.level >= WarningLevel::Error && w.message.contains("既に")),
        "expected duplicate $LOOP error, got {diags:?}"
    );

    let bucket = prog.event_bucket("EVENTTRAIN").unwrap();
    // f1 has BOTH #PRI and #LATER so it appears in pri_labels and later_labels.
    assert_eq!(bucket.pri_labels, vec![prog.labels[0].id]);
    assert_eq!(bucket.normal_labels, vec![prog.labels[1].id]);
    assert_eq!(bucket.later_labels, vec![prog.labels[0].id]);
    // Both EVENTTRAIN functions get max #LOCALSIZE (12).
    assert_eq!(prog.labels[0].local_length(), Some(12));
    assert_eq!(prog.labels[1].local_length(), Some(12));
    assert_eq!(
        h.var_data
            .local_ints
            .get(&(VariableCode::LOCAL, "EVENTTRAIN"))
            .map(|v| v.len()),
        Some(12)
    );

    let shop_bucket = prog.event_bucket("EVENTSHOP").unwrap();
    assert_eq!(shop_bucket.ordered_labels(), vec![prog.labels[2].id]);
}

#[test]
fn formal_params_defaults_private_dim_const_ref_and_function_validation() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
#DIM MY_ARR, 5
    MY_ARR:0 = ADD_MUL(2, , MY_ARR)
    CALL DO_WORK, 10, , MY_ARR
    IF MY_UNSAFE()
        RETURN
    ENDIF
    RETURN

@ADD_MUL(PX, PY = 5, PARR)
#FUNCTION
#DIM PX
#DIM CONST MULTIPLIER = 3
#DIM PY
#DIM REF PARR
    LOCAL = PX + PY * MULTIPLIER
    PARR:0 = LOCAL
    RETURNF LOCAL

@MY_UNSAFE
#FUNCTION
    SETCOLOR 0xFFFFFF
    PRINTFORML safe print in method
    WAIT
    RETURNF 0

@DO_WORK[1](ARG, ARGS = "hi", PREF, LOCAL)
#DIM REF PREF
    RETURN

@NEED_LOCAL(LOCAL)
    RETURN
"#;
    let prog = h.load_sources(&[("FUNC.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(
        diags
            .iter()
            .any(|w| w.message.contains("#FUNCTION") && w.message.contains("WAIT")),
        "expected #FUNCTION WAIT error, got {diags:?}"
    );
    // Notice errors in other lines are isolated to that instruction / function without aborting rest.
    let add_mul_id = prog
        .resolve_non_event("ADD_MUL")
        .unwrap_or_else(|| panic!("ADD_MUL missing; diags={diags:?}"));
    let add_mul = prog.get_label(add_mul_id);
    assert_eq!(add_mul.method_return_type, Some(ValueType::Int));
    assert_eq!(add_mul.params.len(), 3);
    assert_eq!(add_mul.params[0].default_val, Some(Value::Int(0)));
    assert_eq!(add_mul.params[1].default_val, Some(Value::Int(5)));
    assert!(add_mul.params[2].is_ref);
    assert!(
        !prog.labels[0].lines()[0].is_error(),
        "MY_ARR:0 = ADD_MUL(...) failed: {:?}",
        prog.labels[0].lines()[0]
    );

    // Check NEED_LOCAL(LOCAL) has no automatic default (only ARG/ARGS/private #DIM do)
    let need_local = prog.get_label(prog.resolve_non_event("NEED_LOCAL").unwrap());
    assert_eq!(need_local.params[0].default_val, None);

    // Check DO_WORK[1](...) parsed `[1]` + 4 params cleanly
    let do_work = prog.get_label(prog.resolve_non_event("DO_WORK").unwrap());
    assert_eq!(do_work.params.len(), 4);
    assert_eq!(do_work.params[0].default_val, Some(Value::Int(0)));
    assert_eq!(do_work.params[1].default_val, Some(Value::Str("hi".to_string())));
    assert!(do_work.params[2].is_ref);
    assert_eq!(do_work.params[3].default_val, None);

    // Check CALL DO_WORK with omitted LOCAL triggers error
    let call_do_work = prog.labels[0].lines()[1].as_instruction().unwrap();
    assert!(call_do_work.is_error);
    // Test passing wrong type or literal to REF fails cleanly
    let mut h2 = Harness::new();
    let src2 = r#"
@SYSTEM_TITLE
    CALL TAKE_REF(123)
    RETURN
@TAKE_REF(REF_ARG)
#DIM REF REF_ARG
    RETURN
"#;
    let _p2 = h2.load_sources(&[("REF_ERR.ERB", src2)], reduce_all());
    let d2 = h2.diag.drain();
    assert!(d2.iter().any(|w| w.level >= WarningLevel::Error && w.message.contains("参照")));

    // Check ADD_MUL(2, , MY_ARR) materialized default PY=5 and REF MY_ARR
    let call_mul = prog.labels[0].lines()[0].as_instruction().unwrap();
    match call_mul.arg.get().unwrap() {
        InstructionArg::Set(set) => match &set.rhs[0] {
            Expr::UserCall(u) => {
                assert_eq!(u.name.as_ref(), "ADD_MUL");
                assert_eq!(u.args[0], Some(Expr::Int(2)));
                assert_eq!(u.args[1], Some(Expr::Int(5))); // default PY=5 materialized
                assert!(matches!(u.args[2], Some(Expr::Var(_))));
            }
            other => panic!("expected UserCall, got {other:?}"),
        },
        other => panic!("expected Set, got {other:?}"),
    }
}

#[test]
fn set_modes_and_representative_instructions() {
    let mut h = Harness::new();
    h.config.system_ignore_string_set = false;
    let src = r#"
@SYSTEM_TITLE
#DIM ARR, 5
#DIMS SARR, 5
#DIM REF RARR
    SET LOCAL = 1, 2, 3
    LOCALS = raw string %RESULTS:0%
    LOCALS '= "expr " + RESULTS:0
    LOCAL += 4
    ++LOCAL
    LOCAL--
    LOCAL == 5
    PRINTL   indented raw text ; not a comment
    PRINTV 'hello, 1 + 2, LOCALS
    TIMES LOCAL, 0.25
    VARSET ARR, 7, 0, 5
    CVARSET CFLAG, , 1, 0, 1
    SPLIT "a,b,c", ",", SARR, LOCAL:1
    HTML_PRINT "<p>hi</p>", 1
    REF RARR, ARR
    SORTCHARA BASE:0, DESC
    ARRAYSORT ARR, BACK, 0, 3
    ALIGNMENT CENTER
    REPLACE LOCALS, "a", "b"
    TOINT RESULTS
    LOCAL = RAND:(CHARANUM - 1) + 1
    STRDATA
        DATA default_results
    ENDDATA
    RETURN
"#;
    let prog = h.load_sources(&[("INST.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(
        diags.iter().any(|w| w.level == WarningLevel::Info && w.message.contains("==")),
        "expected Info warning on `==` assignment, got {diags:?}"
    );
    assert!(
        diags.iter().all(|w| w.level < WarningLevel::Error),
        "unexpected errors: {diags:?}"
    );

    let lines = prog.labels[0].lines();
    // PRINTL preserves leading 2 spaces after single separator AND semicolon
    match lines[7].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::RawStr(s) => assert_eq!(s.as_ref(), "  indented raw text ; not a comment"),
        other => panic!("expected RawStr, got {other:?}"),
    }
    match lines[17].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::Alignment(al) => assert_eq!(*al, TextAlignment::Center),
        other => panic!("expected Alignment, got {other:?}"),
    }
    match lines[16].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::ArraySort(sort_arg) => assert_eq!(sort_arg.order, SortOrder::Descending),
        other => panic!("expected ArraySort, got {other:?}"),
    }
    match lines[18].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::MethodExpr(Expr::BuiltinCall { id, args, .. }) => {
            assert_eq!(id.canonical_name(), "REPLACE");
            assert_eq!(args.len(), 3);
        }
        other => panic!("expected REPLACE MethodExpr, got {other:?}"),
    }
    match lines[19].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::MethodExpr(Expr::BuiltinCall { id, args, .. }) => {
            assert_eq!(id.canonical_name(), "TOINT");
            assert_eq!(args.len(), 1);
        }
        other => panic!("expected TOINT MethodExpr, got {other:?}"),
    }
    match lines[21].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::StrData(v) => assert_eq!(v.name(), "RESULTS"),
        other => panic!("expected StrData defaulting to RESULTS, got {other:?}"),
    }
    match lines[3].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::Set(set) => {
            assert_eq!(set.op, OperatorCode::Plus);
            assert_eq!(set.rhs.as_ref(), &[Expr::Int(4)]);
        }
        other => panic!("expected Set +=, got {other:?}"),
    }

    // Verify SystemIgnoreStringSet = true rejects unquoted LOCALS = foo
    let mut h2 = Harness::new();
    h2.config.system_ignore_string_set = true;
    let _p2 = h2.load_sources(
        &[(
            "STRICT_STR.ERB",
            "@SYSTEM_TITLE\n    LOCALS = unquoted\n    RETURN\n",
        )],
        reduce_all(),
    );
    assert!(h2.diag.drain().iter().any(|w| w.level >= WarningLevel::Error));
}

#[test]
fn control_flow_nesting_jump_linking_and_sif_rules() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
    IF LOCAL == 0
        LOCAL = 1
    ELSEIF LOCAL == 1
        LOCAL = 2
    ELSE
        LOCAL = 3
    ENDIF

    SELECTCASE LOCAL
        CASE 1 TO 3, IS >= 10
            LOCAL = 9
        CASEELSE
            LOCAL = 0
    ENDSELECT

    REPEAT 3
        CONTINUE
        BREAK
    REND

    FOR LOCAL, 0, 5, 1
        WHILE LOCAL < 3
            DO
                LOCAL++
            LOOP LOCAL < 2
        WEND
    NEXT

    SIF LOCAL == 9
        LOCAL = 10

    TRYCCALL SUB_ROUTINE(42)
        LOCAL = 1
    CATCH
        LOCAL = 2
    ENDCATCH

    PRINTDATA
        DATA plain choice
        DATAFORM formatted %LOCALS%
        DATALIST
            DATA nested 1
            DATAFORM nested 2
        ENDLIST
    ENDDATA

    STRDATA LOCALS
        DATA s1
    ENDDATA

    TRYCALLLIST
        FUNC SUB_ROUTINE(1)
        FUNC DYNAMIC_%LOCALS%
    ENDFUNC

    NOSKIP
        PRINTL inside noskip
    ENDNOSKIP

    GOTO TARGET_END
$TARGET_END
    RETURN

@SUB_ROUTINE(ARG)
    IF ARG == 0
        CALL HELPER_FUNC
    ENDIF
    LOCAL = EXPR_FN(ARG)
    RETURN

@HELPER_FUNC
    RETURN

@EXPR_FN(ARG)
#FUNCTION
    RETURNF ARG + 1
"#;
    let prog = h.load_sources(&[("CF.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(
        diags.iter().all(|w| w.level < WarningLevel::Error),
        "unexpected errors: {diags:?}"
    );

    let main_lines = prog.labels[0].lines();
    // IF (0) -> ELSEIF (2) -> ELSE (4) -> ENDIF (6)
    let if_node = main_lines[0].as_instruction().unwrap();
    let elseif_node = main_lines[2].as_instruction().unwrap();
    let else_node = main_lines[4].as_instruction().unwrap();
    assert_eq!(if_node.jump_to_line(), Some(2));
    assert_eq!(if_node.jump_to_end(), Some(6));
    assert_eq!(elseif_node.jump_to_line(), Some(4));
    assert_eq!(elseif_node.jump_to_end(), Some(6));
    assert_eq!(else_node.jump_to_line(), Some(6));
    assert_eq!(else_node.jump_to_end(), Some(6));

    // SELECTCASE (7) -> CASE (8), CASEELSE (10), ENDSELECT (12)
    let sel_node = main_lines[7].as_instruction().unwrap();
    assert_eq!(sel_node.case_jumps(), &[8, 10, 12]);
    assert_eq!(sel_node.jump_to_end(), Some(12));

    // GOTO TARGET_END jumps directly to $TARGET_END line index
    let goto_idx = main_lines
        .iter()
        .position(|l| matches!(l.as_instruction().map(|n| n.code), Some(FunctionCode::GOTO)))
        .unwrap();
    let dollar_idx = main_lines
        .iter()
        .position(|l| matches!(l.kind, LineKind::GotoLabel { .. }))
        .unwrap();
    assert_eq!(main_lines[goto_idx].as_instruction().unwrap().jump_to_line(), Some(dollar_idx));

    // Verify BFS call depth: SYSTEM_TITLE(0) -> SUB_ROUTINE(1) -> HELPER_FUNC(2), EXPR_FN(2)
    let sub_id = prog.resolve_non_event("SUB_ROUTINE").unwrap();
    let helper_id = prog.resolve_non_event("HELPER_FUNC").unwrap();
    let expr_id = prog.resolve_non_event("EXPR_FN").unwrap();
    assert_eq!(prog.labels[0].depth(), Some(0));
    assert_eq!(prog.get_label(sub_id).depth(), Some(1));
    assert_eq!(prog.get_label(helper_id).depth(), Some(2));
    assert_eq!(prog.get_label(expr_id).depth(), Some(2));

    // Also verify invalid SIF / unclosed IF / bad GOTO / invalid CALLF diagnostics
    let mut h_bad = Harness::new();
    h_bad.config.ignore_uncalled_function = false;
    h_bad.config.function_not_called_warning = DisplayWarningFlag::Later;
    let bad_src = r#"
@SYSTEM_TITLE
    SIF 1
    IF 1
        GOTO MISSING_LBL
    ENDIF
    CALLF SUB_NOT_METHOD
    SIF 1
@SUB_NOT_METHOD
    RETURN
"#;
    let _bad_prog = h_bad.load_sources(&[("BAD.ERB", bad_src)], reduce_all());
    let bad_diags = h_bad.diag.drain();
    assert!(bad_diags.iter().any(|w| w.message.contains("SIF文")));
    assert!(bad_diags.iter().any(|w| w.message.contains("MISSING_LBL")));
    assert!(bad_diags.iter().any(|w| w.message.contains("CALLF")));
    assert!(bad_diags.iter().any(|w| w.message.contains("SUB_NOT_METHOD") || w.message.contains("一度も呼び出されていません")));

    // Check `CALL` converted args
    let tryc_idx = main_lines
        .iter()
        .position(|l| matches!(l.as_instruction().map(|n| n.code), Some(FunctionCode::TRYCCALL)))
        .unwrap();
    match main_lines[tryc_idx].as_instruction().unwrap().arg.get().unwrap() {
        InstructionArg::Call(call_arg) if call_arg.converted.is_some() => {
            let conv = call_arg.converted.as_ref().unwrap();
            assert_eq!(conv.values.len(), 1);
            assert_eq!(conv.values[0], CallArgValue::Expr(Expr::Int(42)));
        }
        other => panic!("expected linked TRYCCALL args, got {other:?}"),
    }

    // Verify full Program JSON serialization roundtrip!
    let json = serde_json::to_string(&prog).unwrap();
    let roundtrip: Program = serde_json::from_str(&json).unwrap();
    assert_eq!(prog, roundtrip);
}

#[test]
fn savenos_and_printcperline_optional_var_argument() {
    for name in ["SAVENOS", "PRINTCPERLINE"] {
        let mut h = Harness::new();
        let src = format!(
            "@SYSTEM_TITLE\n    {name}\n    {name} LOCAL\n    {name} LOCAL:1\n    RETURN\n"
        );
        let prog = h.load_sources(&[("GETINT.ERB", &src)], reduce_all());
        let diags = h.diag.drain();
        assert!(
            diags.iter().all(|w| w.level < WarningLevel::Error),
            "{name}: {diags:?}"
        );
        let lines = prog.labels[0].lines();
        let arg = |i: usize| lines[i].as_instruction().unwrap().arg.get().unwrap();
        assert!(matches!(arg(0), InstructionArg::OptionalVar(None)), "{name}");
        assert!(matches!(arg(1), InstructionArg::OptionalVar(Some(_))), "{name}");
        assert!(matches!(arg(2), InstructionArg::OptionalVar(Some(_))), "{name}");

        // C# SP_GETINT_ArgumentBuilder: an extra argument is only a level-1 warning.
        let mut h = Harness::new();
        let src = format!("@SYSTEM_TITLE\n    {name} LOCAL, 1\n    RETURN\n");
        h.load_sources(&[("EXTRA.ERB", &src)], reduce_all());
        let diags = h.diag.drain();
        assert!(
            diags.iter().any(|w| w.level == WarningLevel::Warn && w.message == format!("{name}命令:引数が多すぎます")),
            "{name}: {diags:?}"
        );
        assert!(diags.iter().all(|w| w.level < WarningLevel::Error), "{name}: {diags:?}");

        for bad in ["LOCALS", "1", "LOCAL + 1", "\"x\""] {
            let mut h = Harness::new();
            let src = format!("@SYSTEM_TITLE\n    {name} {bad}\n    RETURN\n");
            let sources = [ErbSourceFile {
                filename: "BAD.ERB".to_string(),
                content: src,
            }];
            let res = ErbLoader::load_erb_sources(
                &sources,
                &h.config,
                &h.replace,
                &h.rename,
                &h.constant,
                &mut h.var_data,
                &mut h.idents,
                &mut h.diag,
                reduce_all(),
            );
            let had_error =
                res.is_err() || h.diag.drain().iter().any(|w| w.level >= WarningLevel::Error);
            assert!(had_error, "{name} {bad} should be rejected");
        }
    }
}

#[test]
fn dollar_label_named_like_instruction_is_not_warned() {
    // C# IdentifierDictionary.CheckUserLabelName returns early for `$` labels, so
    // `$LOOP` (era紅魔館protoNTR 子供の訪問関係.ERB) must not produce a warning.
    let h = Harness::new();
    assert_eq!(h.idents.check_user_label_name("LOOP", true), (None, false));
    let (msg, fatal) = h.idents.check_user_label_name("LOOP", false);
    assert!(msg.is_some() && !fatal);
}

#[test]
fn function_label_collisions_follow_csharp_check_user_label_name() {
    // C# IdentifierDictionary.CheckUserLabelName (1824+v24 L207-254): a function named after a
    // user ERH global is never reported (ShinEraTenseiP `@SKILLNUM` vs `#DIM SKILLNUM`), system
    // variable / instruction names are level-1 warnings, and an expression-function name is a
    // level-1 "override" warning while AllowFunctionOverloading is on, a level-2 error when off.
    let mut h = Harness::new();
    h.idents
        .add_user_var(
            emuera_data::UserDefinedVarDef {
                name: "SKILLNUM".into(), is_str: false, is_savedata: false, is_global: false,
                is_const: false, is_ref: false, chara_data: false,
                scope: emuera_data::UserDefScope::Static, lengths: vec![1],
                default_int: vec![], default_str: vec![],
            },
            &mut h.var_data,
        )
        .unwrap();
    assert_eq!(h.idents.check_user_label_name("SKILLNUM", false), (None, false));
    assert_eq!(
        h.idents.check_user_label_name("LOOP", false),
        (Some("関数名LOOPはEmueraの変数もしくは命令で使われています".into()), false)
    );
    assert_eq!(
        h.idents.check_user_label_name("FLAG", false),
        (Some("関数名FLAGはEmueraの変数で使われています".into()), false)
    );
    assert_eq!(
        h.idents.check_user_label_name("TOSTR", false),
        (Some("関数名TOSTRはEmueraの式中関数を上書きします".into()), false)
    );

    let strict = Config { allow_function_overloading: false, ..h.config.clone() };
    let idents = IdentifierDictionary::new(&strict, &h.constant);
    assert_eq!(
        idents.check_user_label_name("TOSTR", false),
        (Some("関数名TOSTRはEmueraの式中関数名として使われています".into()), true)
    );
    let quiet = Config { warn_function_overloading: false, ..h.config.clone() };
    let idents = IdentifierDictionary::new(&quiet, &h.constant);
    assert_eq!(idents.check_user_label_name("TOSTR", false), (None, false));
}

#[test]
fn em_ee_semicolon_caret_uncomments_instructions_and_preprocessor_directives() {
    let mut h = Harness::new();
    let program = h.load_sources(&[("test.erb", "
@TEST
;^; [SKIPSTART]
This must never be parsed.
;^; [SKIPEND]
;^; PRINTL kept
; PRINTL ignored
")], reduce_all());
    let lines = program.labels[0].lines();
    assert_eq!(lines.len(), 1);
    assert!(matches!(
        lines[0].as_instruction().unwrap().arg.get(),
        Some(InstructionArg::RawStr(text)) if text.as_ref() == "kept"
    ));
    assert!(h.diag.warnings().iter().all(|warning| warning.level < WarningLevel::Error));
}

#[test]
fn em_ee_erb_continuations_use_configured_separator() {
    for (separator, expected) in [("", "ab"), (" ", "a b "), (",", "a,b,")] {
        let mut h = Harness::new();
        h.config.replace_continuation_br = separator.to_owned();
        let program = h.load_sources(&[("test.erb", "@TEST\n{\nPRINTL a\nb\n}\n")], reduce_all());
        let arg = program.labels[0].lines()[0].as_instruction().unwrap().arg.get();
        assert!(matches!(arg, Some(InstructionArg::RawStr(text)) if text.as_ref() == expected), "{arg:?}");
    }
}

// ---- Audit areas 03/04 regression tests ----

#[test]
fn audit_loader_arg_limits_ref_subscripts_and_trycallf() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
    TRYCALLF NOT_A_METHOD
    TRYCALLF NO_SUCH_FUNCTION
    RETURN
@BIG_ARG(ARG:1000000)
    RETURN
@NOT_A_METHOD
    RETURN
"#;
    let _ = h.load_sources(&[("AUDIT.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.iter().any(|w| w.message.contains("ARG添え字(1000000)")), "{diags:?}");
    assert!(
        diags.iter().any(|w| w.message.contains("TRYCALLFの対象@NOT_A_METHOD")),
        "{diags:?}"
    );
    // A missing target of a TRY* call is not reported.
    assert!(!diags.iter().any(|w| w.message.contains("NO_SUCH_FUNCTION")), "{diags:?}");
}

#[test]
fn audit_loader_vars_initializer_keeps_semicolons_and_commas_in_strings() {
    let mut h = Harness::new();
    h.config.use_scoped_variable_instruction = true;
    h.idents = IdentifierDictionary::new(&h.config, &h.constant);
    let src = r#"
@SYSTEM_TITLE
    VARS AUDIT_S = "a;b,c" ; trailing comment
    VARI AUDIT_I, 3 = 1 + (2 * 3)
    PRINTSL AUDIT_S
    RETURN
"#;
    let _ = h.load_sources(&[("AUDIT.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.iter().all(|w| w.level < WarningLevel::Error), "{diags:?}");
}

#[test]
fn audit_loader_sif_inside_printdata_is_rejected_and_nested_if_in_skip() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
    PRINTDATA
        SIF 1
        DATA x
    ENDDATA
[SKIPSTART]
[IF_NDEBUG]
    THIS LINE MUST STAY SKIPPED
[ENDIF]
[SKIPEND]
    RETURN
"#;
    let _ = h.load_sources(&[("AUDIT.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.iter().any(|w| w.message.contains("PRINTDATAとENDDATAの間")), "{diags:?}");
    assert!(!diags.iter().any(|w| w.message.contains("THIS")), "{diags:?}");
}

#[test]
fn audit_string_compound_mult_assignment() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
    LOCALS = "ab"
    LOCALS *= 3
    RETURN
"#;
    let _ = h.load_sources(&[("AUDIT.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.iter().all(|w| w.level < WarningLevel::Error), "{diags:?}");
}

#[test]
fn ref_formal_param_accepts_subscript_like_csharp() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
    CALL AFFAIR_DISCLOSURE(1, 0, LOCALS, LOCALS:1)
    RETURN
@AFFAIR_DISCLOSURE(対象キャラ, うふふ終了フラグ, 在室キャラ, 在室キャラ:1)
#DIM 対象キャラ
#DIM うふふ終了フラグ
#DIMS REF 在室キャラ
    RETURN
"#;
    let prog = h.load_sources(&[("INFO.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(
        diags.is_empty(),
        "expected no diagnostics for subscripted REF formal parameter, got {diags:?}"
    );
    let id = prog
        .resolve_non_event("AFFAIR_DISCLOSURE")
        .expect("AFFAIR_DISCLOSURE should stay registered");
    let label = prog.get_label(id);
    assert!(!label.is_error, "{:?}", label.err_message());
    assert_eq!(label.params.len(), 4);
    assert!(label.params[2].is_ref && label.params[3].is_ref);
}

#[test]
fn errored_non_event_label_stays_registered_for_diagnostics() {
    let mut h = Harness::new();
    h.config.function_not_found_warning = DisplayWarningFlag::Display;
    let src = r#"
@SYSTEM_TITLE
    CALL BROKEN_SUB(1)
    LOCAL = BROKEN_FN(1)
    RETURN
@BROKEN_SUB(123)
    RETURN
@BROKEN_FN(123)
#FUNCTION
    RETURNF 1
"#;
    let prog = h.load_sources(&[("BROKEN.ERB", src)], reduce_all());
    let diags = h.diag.drain();

    let sub_id = prog
        .resolve_non_event("BROKEN_SUB")
        .expect("errored @BROKEN_SUB should stay in non_event_labels");
    assert!(prog.get_label(sub_id).is_error);
    let fn_id = prog
        .resolve_non_event("BROKEN_FN")
        .expect("errored @BROKEN_FN should stay in non_event_labels");
    assert!(prog.get_label(fn_id).is_error);

    assert!(
        diags.iter().any(|w| w.message.contains("BROKEN_SUB") && w.message.contains("代入可能な変数")),
        "expected Pass-2 error for BROKEN_SUB, got {diags:?}"
    );
    assert!(
        diags.iter().any(|w| w.message.contains("BROKEN_FN") && w.message.contains("代入可能な変数")),
        "expected Pass-2 error for BROKEN_FN, got {diags:?}"
    );
    assert!(
        !diags.iter().any(|w| {
            (w.message.contains("BROKEN_SUB") || w.message.contains("BROKEN_FN"))
                && (w.message.contains("見つかりません") || w.message.contains("定義されていません"))
        }),
        "should not emit bogus missing/undefined diagnostic for errored labels: {diags:?}"
    );
}

#[test]
fn for_allows_omitted_start_argument_like_csharp() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
    FOR LOCAL, , 5
    NEXT
    RETURN
"#;
    let prog = h.load_sources(&[("FOR_OMIT.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    let node = prog.labels[0].lines()[0].as_instruction().unwrap();
    match node.arg.get() {
        Some(InstructionArg::For(for_arg)) => assert_eq!(for_arg.start, Expr::Int(0)),
        other => panic!("expected InstructionArg::For, got {other:?}"),
    }
}

#[test]
fn findelement_accepts_fifth_arg_on_int_array_like_csharp() {
    let mut h = Harness::new();
    let src = r#"
@SYSTEM_TITLE
#DIM IARR, 10
    LOCAL = FINDELEMENT(IARR, 1, 0, 10, 1)
    LOCAL = FINDLASTELEMENT(IARR, 1, 0, 10, 1)
    RETURN
"#;
    let _ = h.load_sources(&[("FINDELEM5.ERB", src)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
}

#[test]
fn duplicate_non_event_user_functions_respect_warn_normal_not_allow_overload() {
    let f1 = "@DUP\n    RETURN\n@DUP_FN\n#FUNCTION\n    RETURNF 1\n";
    let f2 = "@DUP\n    RETURN\n@DUP_FN\n#FUNCTION\n    RETURNF 2\n";

    let mut h_silent = Harness::new();
    h_silent.config.allow_function_overloading = false;
    h_silent.config.warn_normal_function_overloading = false;
    let prog_silent = h_silent.load_sources(&[("A.ERB", f1), ("B.ERB", f2)], reduce_all());
    let diags_silent = h_silent.diag.drain();
    assert!(
        diags_silent.is_empty(),
        "expected 0 errors and 0 warnings when warn_normal_function_overloading=false, got {diags_silent:?}"
    );
    let overloaded: Vec<_> = prog_silent.labels.iter().filter(|l| l.is_overloaded).collect();
    assert_eq!(overloaded.len(), 2);
    assert!(overloaded.iter().all(|l| !l.is_error));

    let mut h_warn = Harness::new();
    h_warn.config.allow_function_overloading = false;
    h_warn.config.warn_normal_function_overloading = true;
    let prog_warn = h_warn.load_sources(&[("A.ERB", f1), ("B.ERB", f2)], reduce_all());
    let diags_warn = h_warn.diag.drain();
    assert!(
        diags_warn.iter().all(|w| w.level < WarningLevel::Error),
        "expected no Error diagnostics, got {diags_warn:?}"
    );
    assert!(
        diags_warn.iter().any(|w| w.level == WarningLevel::Warn && w.message.contains("@DUP")),
        "expected Warn for duplicate @DUP, got {diags_warn:?}"
    );
    assert!(
        diags_warn.iter().any(|w| w.level == WarningLevel::Warn && w.message.contains("@DUP_FN")),
        "expected Warn for duplicate @DUP_FN, got {diags_warn:?}"
    );
    assert!(prog_warn.labels.iter().filter(|l| l.is_overloaded).all(|l| !l.is_error));
}

#[test]
fn varset_multidim_no_arg_accepts_mismatched_value_like_csharp() {
    let mut h = Harness::new();
    let src_ok = r#"
@SYSTEM_TITLE
#DIMS S2D, 2, 3
    VARSET S2D, -1
    RETURN
"#;
    let prog = h.load_sources(&[("VARSET2D.ERB", src_ok)], reduce_all());
    let diags = h.diag.drain();
    assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    let node = prog.labels[0].lines()[0].as_instruction().unwrap();
    match node.arg.get() {
        Some(InstructionArg::VarSet(vs)) => assert!(vs.val.is_none(), "{vs:?}"),
        other => panic!("expected InstructionArg::VarSet, got {other:?}"),
    }

    let mut h_err = Harness::new();
    let src_err = r#"
@SYSTEM_TITLE
#DIMS S1D, 3
    VARSET S1D, -1
    RETURN
"#;
    let _ = h_err.load_sources(&[("VARSET1D.ERB", src_err)], reduce_all());
    let diags_err = h_err.diag.drain();
    assert!(
        diags_err
            .iter()
            .any(|w| w.level >= WarningLevel::Error && w.message.contains("VARSETの第2引数の型が変数と一致しません")),
        "expected type mismatch error for 1D VARSET, got {diags_err:?}"
    );
}

#[test]
fn event_attribute_lines_follow_csharp_parse_sharp_line() {
    // C# LogicalLineParser.ParseSharpLine: inapplicable attributes are level-1 warnings and are
    // ignored; #ONLY drops earlier #PRI/#LATER/#SINGLE (Survey EVENTDECL_BOUNDARY_20261115_*).
    let mut h = Harness::new();
    let prog = h.load_sources(&[("EV.ERB", "
@EVENTFIRST
#PRI
#PRI
#ONLY
#LATER
RETURN
@HELPER
#PRI
#FUNCTION
#FUNCTION
#SINGLE
RETURNF 1
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| (w.message, w.level)).collect();
    assert_eq!(messages, [
        ("#PRIが重複して使われています".to_owned(), WarningLevel::Warn),
        ("このイベント関数には#PRIが宣言されていますが無視されます".to_owned(), WarningLevel::Warn),
        ("#ONLYが指定されたイベント関数では#LATERは機能しません".to_owned(), WarningLevel::Warn),
        ("イベント関数以外では#PRIは機能しません".to_owned(), WarningLevel::Warn),
        ("関数HELPERにはすでに#FUNCTIONが宣言されています(この行は無視されます)".to_owned(), WarningLevel::Warn),
        ("式中関数では#SINGLEは機能しません".to_owned(), WarningLevel::Warn),
    ]);
    let bucket = prog.event_bucket("EVENTFIRST").unwrap();
    let only = prog.get_label(bucket.only_label.unwrap());
    assert!(only.is_only && !only.is_pri && !only.is_later);
}

#[test]
fn sif_next_line_errors_are_reported_on_the_sif_line() {
    // C# SIF_Instruction.SetJumpTo: the SIF line itself carries the error
    // (Survey PILOTSIF14 / STRUCTURAL_FINITE_20261116_SIF_IF_MIN).
    let mut h = Harness::new();
    h.load_sources(&[("S.ERB", "
@NSA
SIF 1
  IF 1
  ENDIF
RETURN
@NSB
SIF 1
$LBL
RETURN
@C
SIF 1
")], reduce_all());
    let messages: Vec<_> = h
        .diag
        .drain()
        .into_iter()
        .filter(|w| w.message.starts_with("SIF"))
        .map(|w| (w.message, w.position.map(|p| p.line_no)))
        .collect();
    assert_eq!(messages, [
        ("SIF文の次の行をIF文にすることはできません".to_owned(), Some(3)),
        ("SIF文の次の行をラベル行にすることはできません".to_owned(), Some(8)),
        ("SIF文の次の行がありません".to_owned(), Some(12)),
    ]);
}

#[test]
fn noskip_nesting_and_unclosed_blocks_follow_csharp_erb_loader() {
    // C# ErbLoader nest check (Survey NOSKIP_NESTED_REJECTION_20261115, ENDNOSKIP_ORPHAN_20261115,
    // NOSKIPC01): nested NOSKIP and orphan ENDNOSKIP are errors, and unclosed blocks are popped
    // innermost-first with "…が見つかりません".
    let mut h = Harness::new();
    h.load_sources(&[("N.ERB", "
@NSA
NOSKIP
NOSKIP
ENDNOSKIP
ENDNOSKIP
RETURN
@NSB
IF 1
NOSKIP
RETURN
")], reduce_all());
    let messages: Vec<_> = h
        .diag
        .drain()
        .into_iter()
        .map(|w| (w.message, w.position.map(|p| p.line_no)))
        .collect();
    assert_eq!(messages, [
        ("NOSKIP系命令が入れ子にされています".to_owned(), Some(4)),
        ("対応するNOSKIP系命令のないENDNOSKIPです".to_owned(), Some(6)),
        ("NOSKIPに対応するENDNOSKIPが見つかりません".to_owned(), Some(10)),
        ("IFに対応するENDIFが見つかりません".to_owned(), Some(9)),
    ]);
}

#[test]
fn orphan_and_misplaced_block_lines_use_csharp_wording() {
    // C# ErbLoader nest check: orphan closers, branches outside their block, and branches after
    // ELSE/CASEELSE (a Lv1 warning; the branch is still kept).
    let mut h = Harness::new();
    h.load_sources(&[("O.ERB", "
@OBA
ENDIF
ELSE
NEXT
ENDSELECT
CASE 1
ENDCATCH
ENDDATA
DATALIST
RETURN
@OBB
IF 1
ELSE
ELSEIF 1
ENDIF
SELECTCASE 1
CASEELSE
CASE 2
ENDSELECT
RETURN
")], reduce_all());
    let messages: Vec<_> = h
        .diag
        .drain()
        .into_iter()
        .map(|w| (w.message, w.position.map(|p| p.line_no)))
        .collect();
    assert_eq!(messages, [
        ("対応するIFの無いENDIF文です".to_owned(), Some(3)),
        ("IF～ENDIFの外でELSE文が使われました".to_owned(), Some(4)),
        ("対応するFORの無いNEXT文です".to_owned(), Some(5)),
        ("対応するSELECTCASEの無いENDSELECT文です".to_owned(), Some(6)),
        ("SELECTCASE～ENDSELECTの外でCASE文が使われました".to_owned(), Some(7)),
        ("対応するCATCHのないENDCATCHです".to_owned(), Some(8)),
        ("対応するPRINTDATA系命令もしくはSTRDATAのないENDDATAです".to_owned(), Some(9)),
        ("対応するPRINTDATA系命令のないDATALISTです".to_owned(), Some(10)),
        ("ELSE文より後でELSEIF文が使われました".to_owned(), Some(15)),
        ("CASEELSE文より後でCASE文が使われました".to_owned(), Some(19)),
    ]);
}

#[test]
fn argument_check_messages_use_csharp_prefixes() {
    // C# ArgumentBuilder.warn prefixes "{name}命令:", FunctionMethod.CheckArgumentType uses the
    // SyntaxErrMesMethodDefaultArgument* resources, and CSV* methods have their own wording.
    let mut h = Harness::new();
    h.load_sources(&[("A.ERB", "
@ACA
PRINTS 1
SAVEVAR \"a\", 1, LOCAL
SAVEVAR \"a\", \"b\", , LOCAL
PRINTS TOFULL()
PRINTS TOHALF(1)
PRINTS CSVCALLNAME(\"a\")
PRINTS CSVBASE(1, \"a\")
RETURN
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| w.message).collect();
    assert_eq!(messages, [
        "PRINTS命令:第1引数の型が正しくありません",
        "SAVEVAR命令:第2引数の型が正しくありません",
        "SAVEVAR命令:第3引数を認識できません",
        "TOFULL関数:引数の数が間違っています",
        "TOHALF関数:第1引数の型が間違っています",
        "CSVCALLNAME関数の1番目の引数が数値ではありません",
        "CSVBASE関数の2番目の変数が数値ではありません",
    ]);
}

#[test]
fn operator_and_assignment_errors_use_csharp_wording() {
    // C# OperatorMethod.Reduce*Term and SP_SET_ArgumentBuilder (Survey OPISOLATED263/264/265,
    // OPDEC_20261115, ASSIGN_ALIAS281_WARNING).
    let mut h = Harness::new();
    h.load_sources(&[("P.ERB", "
@OPA
#DIM CONST ZZK = 1
#DIM ZZV, 2
A = 1 + \"a\"
A = \"a\" * \"b\"
A = !\"a\"
A = \"a\" ? 1 # 2
A = ++1
A = ++ZZK
A = LOCALS++
--A,1
++ZZK
ZZK = 1
A =
A = 1, , 2
A = \"a\"
LOCALS '= 1
A += 1, 2
LOCALS -= \"a\"
ZZV:0 == 7
RETURN
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| w.message).collect();
    assert_eq!(messages, [
        "数値型と文字列型の演算に二項演算子'+'は適用できません",
        "文字列型と文字列型の演算に二項演算子'*'は適用できません",
        "文字列型に単項演算子'!'は適用できません",
        "三項演算子の使用法が不正です",
        "変数以外をインクリメントすることはできません",
        "変更できない変数をインクリメントすることはできません",
        "文字列型に後置単項演算子'++'は適用できません",
        "代入文の左辺に余分な','があります",
        "代入文の左辺に変更できない変数を指定することはできません",
        "代入文の左辺に変更できない変数を指定することはできません",
        "代入文の右辺の読み取りに失敗しました",
        "代入式の右辺の値は省略できません",
        "数値型変数に文字列は代入できません",
        "文字列変数に数値型は代入できません",
        "複合代入演算では右辺に複数の値を含めることはできません",
        "代入式に使用できない演算子が使われました",
        "代入演算子に\"==\"が使われています",
    ]);
}

#[test]
fn savevar_varsize_sortchara_alignment_and_missing_calls_use_csharp_wording() {
    // C# SP_SAVEVAR / SP_VAR / SP_SORTCHARA builders, ALIGNMENT keyword check and
    // ErbLoader function-not-found handling (Survey SAVEVAR_PARSER_20261115 etc.).
    let mut h = Harness::new();
    h.load_sources(&[("S.ERB", "
@SVA
SAVEVAR \"a\", \"b\"
SAVEVAR \"a\", \"b\", 1 + 1
SAVEVAR \"a\", \"b\", CHARANUM
SAVEVAR \"a\", \"b\", CFLAG
SAVEVAR \"a\", \"b\", LOCAL
SAVEVAR \"a\", \"b\", FLAG, FLAG
VARSIZE RAND
SORTCHARA A
ALIGNMENT INVALID
CALLF ZZNOFUNC
RETURN
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| w.message).collect();
    assert_eq!(messages, [
        "SAVEVAR命令:引数が足りません",
        "SAVEVAR命令:第3引数に変数以外を指定することはできません",
        "SAVEVAR命令:第3引数に変更できない変数を指定することはできません",
        "SAVEVAR命令:キャラクタ変数CFLAGはセーブできません(キャラクタ変数のSAVEにはSAVECHARAを使用します)",
        "SAVEVAR命令:ローカル変数LOCALはセーブできません",
        "SAVEVAR命令:変数FLAGを二度以上保存しようとしています",
        "命令の引数解析中に特定できないエラーが発生",
        "VARSIZE命令:第１引数に配列でない変数を指定することはできません",
        "SORTCHARA命令:第１引数はキャラクタ変数でなければなりません",
        "ALIGNMENTのキーワード\"INVALID\"は未定義です",
        "指定された関数名\"@ZZNOFUNC\"は存在しません",
    ]);
}

#[test]
fn drawline_and_getint_builders_use_csharp_wording() {
    let mut h = Harness::new();
    h.load_sources(&[("D.ERB", "
@DLA
#DIM CONST ZZK = 1
DRAWLINEFORM
CUSTOMDRAWLINE
PRINTCPERLINE ZZK
PRINTCPERLINE 1 + 1
RETURN
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| w.message).collect();
    assert_eq!(messages, [
        "DRAWLINEFORM命令:引数が設定されていません",
        "引数が設定されていません",
        "PRINTCPERLINE命令:第1引数に変数以外を指定することはできません",
        "PRINTCPERLINE命令:第1引数に変数以外を指定することはできません",
    ]);
}

#[test]
fn nested_repeat_and_empty_printdata_give_csharp_level1_warnings() {
    // C# ErbLoader: one Lv1 warning per enclosing REPEAT, and an ENDDATA closing a PRINTDATA
    // with no DATA/DATAFORM/DATALIST (Survey PILOTREPEAT16, PRINTDB15).
    let mut h = Harness::new();
    h.load_sources(&[("R.ERB", "
@RA
REPEAT 2
REPEAT 2
REPEAT 2
REND
REND
REND
PRINTDATA
ENDDATA
PRINTDATA
DATA
ENDDATA
STRDATA
DATALIST
DATA a
ENDLIST
ENDDATA
RETURN
")], reduce_all());
    let messages: Vec<_> = h
        .diag
        .drain()
        .into_iter()
        .map(|w| (w.message, w.position.map(|p| p.line_no), w.level))
        .collect();
    let nest = "REPEAT文が入れ子にされています（無限ループの恐れがあります）".to_owned();
    assert_eq!(messages, [
        (nest.clone(), Some(4), WarningLevel::Warn),
        (nest.clone(), Some(5), WarningLevel::Warn),
        (nest, Some(5), WarningLevel::Warn),
        ("PRINTDATA命令に表示データがありません（この命令は無視されます）".to_owned(), Some(10), WarningLevel::Warn),
    ]);
}

#[test]
fn outputlog_is_not_allowed_in_a_function_method() {
    // C# FunctionIdentifier: OUTPUTLOG has no METHOD_SAFE flag (Survey FUNCTION_METHOD_UNSAFE_OUTPUTLOG).
    let mut h = Harness::new();
    h.load_sources(&[("F.ERB", "
@FA
#FUNCTION
OUTPUTLOG
RETURNF 1
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| (w.message, w.position.map(|p| p.line_no))).collect();
    assert_eq!(messages, [("OUTPUTLOG命令は#FUNCTION中で使うことはできません".to_owned(), Some(4))]);
}

#[test]
fn a_line_that_does_not_start_with_an_identifier_is_invalid() {
    // C# LexicalAnalyzer.ReadFirstIdentifierWord (Survey OPISOLATED265).
    let mut h = Harness::new();
    h.load_sources(&[("P.ERB", "
@PA
(A+1)=7
RETURN
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter().map(|w| (w.message, w.position.map(|p| p.line_no))).collect();
    assert_eq!(messages, [("不正な文字で行が始まっています".to_owned(), Some(3))]);
}

#[test]
fn catch_and_endcatch_pair_through_the_nest_stack_like_csharp() {
    // C# ErbLoader: CATCH replaces the TRYC on the nest stack, ENDCATCH needs a CATCH on top.
    let mut h = Harness::new();
    h.load_sources(&[("C.ERB", "
@CA
TRYCCALL NOWHERE
ENDCATCH
TRYCCALL NOWHERE
CATCH
CATCH
ENDCATCH
RETURN
")], reduce_all());
    let messages: Vec<_> = h.diag.drain().into_iter()
        .filter(|w| w.level == emuera_core::WarningLevel::Error)
        .map(|w| (w.message, w.position.map(|p| p.line_no))).collect();
    assert_eq!(messages, [
        ("対応するCATCHのないENDCATCHです".to_owned(), Some(4)),
        ("対応するTRYC系命令がありません".to_owned(), Some(7)),
        ("TRYCCALLに対応するCATCHが見つかりません".to_owned(), Some(3)),
    ]);
}

#[test]
fn numeric_leading_function_and_dollar_labels_match_csharp_guard() {
    let mut h = Harness::new();
    let prog = h.load_sources(
        &[(
            "NUM_LABEL.ERB",
            "@SYSTEM_TITLE\n$1BADGOTO\nRETURN\n@1BADFUNC()\n#FUNCTION\nRETURNF 1\n@1BADFUNCS()\n#FUNCTIONS\nRETURNF \"1\"\n",
        )],
        reduce_all(),
    );
    assert!(prog.resolve_non_event("1BADFUNC").is_none());
    assert!(prog.resolve_non_event("1BADFUNCS").is_none());
    assert!(h.idents.get_user_method_sig("1BADFUNC").is_none());
    assert!(h.idents.get_user_method_sig("1BADFUNCS").is_none());
    let errors: Vec<_> = h
        .diag
        .drain()
        .into_iter()
        .filter(|w| w.level == WarningLevel::Error)
        .map(|w| (w.message, w.position.map(|p| p.line_no)))
        .collect();
    assert_eq!(
        errors,
        [
            ("関数名が不正であるか存在しません".to_owned(), Some(2)),
            ("関数名が不正であるか存在しません".to_owned(), Some(4)),
            ("関数名が不正であるか存在しません".to_owned(), Some(7)),
        ]
    );
}

#[test]
fn dim_ref_type_and_rank_mismatch_match_csharp_diagnostics() {
    let mut h = Harness::new();
    let _prog = h.load_sources(
        &[(
            "REF_DIAG.ERB",
            "@SYSTEM_TITLE\n#DIMS S_ARR, 2\n#DIM I_2D, 2, 2\nCALL AUD_WORK, S_ARR\nCALL AUD_WORK, I_2D\nQUIT\n@AUD_WORK(AUD_R)\n#DIM REF AUD_R, 0\nRETURN\n",
        )],
        reduce_all(),
    );
    let errors: Vec<_> = h
        .diag
        .drain()
        .into_iter()
        .filter(|w| w.level == WarningLevel::Error)
        .map(|w| w.message)
        .collect();
    assert_eq!(
        errors,
        [
            "\"@AUD_WORK\"の1番目の引数:型が異なる変数は参照できません",
            "\"@AUD_WORK\"の1番目の引数:次元数が異なる変数は参照できません",
        ]
    );
}
