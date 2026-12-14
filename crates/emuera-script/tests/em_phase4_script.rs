use emuera_core::{Config, DiagnosticSink, ReplaceConfig, Sfmt19937};
use emuera_data::{ConstantData, GameBase, VariableData};
use emuera_script::{
    ArgKind, ConsoleQuery, EvalContext, FunctionCode, IdentifierDictionary, InstructionArg, InstructionFlags,
    ParseContext, Value, VarsRef, build_instruction_arg, eval_expr, parse_expression_str,
};

fn run(console: &mut dyn ConsoleQuery, test: impl FnOnce(&mut EvalContext<'_>)) {
    let config = Config::default();
    let replace = ReplaceConfig::default();
    let constant = ConstantData::default();
    let mut vars = VariableData::new(GameBase::default(), &constant, &replace);
    let idents = IdentifierDictionary::new(&config, &constant);
    test(&mut EvalContext {
        config: &config, replace: &replace, constant: &constant, vars: VarsRef::ReadWrite(&mut vars),
        rng: &mut Sfmt19937::from_seed(1), idents: &idents, diag: &mut DiagnosticSink::default(),
        console, user_methods: None,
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

/// Recorded `FLOWINPUT` arguments: (default, mouse, can_skip, force_skip).
type FlowIntArgs = (i64, Option<bool>, Option<bool>, Option<bool>);

#[derive(Default)]
struct Console {
    text: String,
    flow_int: Option<FlowIntArgs>,
    flow_str: Option<(bool, Option<String>)>,
}

impl ConsoleQuery for Console {
    fn mouse_b(&self) -> String {
        "mouse".into()
    }

    fn get_text_box(&self) -> String {
        self.text.clone()
    }

    fn set_text_box(&mut self, text: &str) {
        self.text = text.into();
    }

    fn set_flow_input(
        &mut self,
        default: i64,
        mouse: Option<bool>,
        can_skip: Option<bool>,
        force_skip: Option<bool>,
    ) {
        self.flow_int = Some((default, mouse, can_skip, force_skip));
    }

    fn set_flow_inputs(&mut self, enable: bool, default: Option<&str>) {
        self.flow_str = Some((enable, default.map(str::to_owned)));
    }
}

#[test]
fn phase4_instruction_registration_and_arguments() {
    use ArgKind::*;

    run(&mut Console::default(), |ctx| {
        for (name, kind, raw, waits, method_safe) in [
            ("PRINTN", StrRaw, "text", false, false),
            ("PRINTVN", SpPrintV, "1", false, false),
            ("PRINTSN", StrExpression, r#""text""#, false, false),
            ("PRINTFORMN", FormStr, "{1}", false, false),
            ("PRINTFORMSN", StrExpression, r#""text""#, false, false),
            ("INPUTANY", Void, "", true, false),
            ("BINPUT", SpInput, ",1,0", true, false),
            ("BINPUTS", SpInputS, "abc,1,0", true, false),
            ("ONEBINPUT", SpInput, "2,1,0", true, false),
            ("ONEBINPUTS", SpInputS, "abc,1,0", true, false),
            ("SKIPLOG", IntExpression, "1", false, true),
            ("HTML_PRINT_ISLAND", SpHtmlPrint, r#""<b>hi</b>",99"#, false, true),
            ("HTML_PRINT_ISLAND_CLEAR", IntExpressionNullable, "99", false, true),
            ("HTML_PRINT_ISLAND_CLEAR", IntExpressionNullable, "", false, true),
            ("TOOLTIP_SETFONT", StrExpression, r#""Arial""#, false, true),
            ("TOOLTIP_SETFONTSIZE", IntExpression, "12", false, true),
            ("TOOLTIP_CUSTOM", IntExpression, "1", false, true),
            ("TOOLTIP_FORMAT", IntExpression, "0", false, true),
            ("TOOLTIP_IMG", IntExpression, "1", false, true),
            ("SETBGIMAGE", SpSetBgImage, "bg0,10,128", false, true),
            ("REMOVEBGIMAGE", SpRemoveBgImage, "bg0", false, true),
            ("CLEARBGIMAGE", Void, "", false, true),
        ] {
            let code = FunctionCode::lookup(name).unwrap();
            assert_eq!(code.canonical_name(), name);
            assert_eq!(code.arg_kind(), kind);
            assert!(code.flags().contains(InstructionFlags::EXTENDED), "{name}");
            assert_eq!(code.is_wait_input(), waits, "{name}");
            assert_eq!(code.is_method_safe(), method_safe, "{name}");
            assert!(ctx.idents.get_defined_name_type(name).is_some(), "{name}");
            build_instruction_arg(code, raw, ctx, false)
                .unwrap_or_else(|err| panic!("{name} {raw}: {err}"));
        }
        assert!(ctx.diag.warnings().is_empty(), "{:?}", ctx.diag.warnings());
    });
}

#[test]
fn input_defaults_and_optional_flags() {
    use FunctionCode::*;

    run(&mut Console::default(), |ctx| {
        ctx.vars.as_mut().unwrap().set_results("abc");
        for (code, raw, expected, flags) in [
            (INPUT, ",1,0", None, (Some(1), Some(0))),
            (INPUT, "2,,1", Some(Value::Int(2)), (None, Some(1))),
            (INPUTS, "  ", None, (None, None)),
            (INPUTS, ",1,0", None, (Some(1), Some(0))),
            (INPUTS, "abc", Some(Value::Str("abc".into())), (None, None)),
            (INPUTS, r#""abc""#, Some(Value::Str("abc".into())), (None, None)),
            (INPUTS, "RESULTS:0", Some(Value::Str("abc".into())), (None, None)),
            (INPUTS, "%RESULTS:0%", Some(Value::Str("abc".into())), (None, None)),
            (INPUTS, r#""a,b",1,0"#, Some(Value::Str("a,b".into())), (Some(1), Some(0))),
            (INPUTS, "%RESULTS:0%,1,0", Some(Value::Str("abc".into())), (Some(1), Some(0))),
        ] {
            let InstructionArg::Input(input_arg) =
                build_instruction_arg(code, raw, ctx, false).unwrap()
            else { panic!("{code:?}"); };
            assert_eq!(input_arg.is_str, code == INPUTS);
            assert_eq!(
                input_arg.default_val.map(|expr| eval_expr(&expr, ctx).unwrap()),
                expected,
                "{raw}"
            );
            assert_flags(ctx, input_arg.mouse, input_arg.can_skip, flags);
        }

        for (code, raw, expected) in [
            (TINPUT, "300,7,,,1,0", Value::Int(7)),
            (TINPUTS, r#"300,"abc",,,1,0"#, Value::Str("abc".into())),
        ] {
            let InstructionArg::TInput(tinput_arg) =
                build_instruction_arg(code, raw, ctx, false).unwrap()
            else { panic!("{code:?}"); };
            assert_eq!(tinput_arg.is_str, code == TINPUTS);
            assert_eq!(eval_expr(&tinput_arg.default_val, ctx).unwrap(), expected);
            assert_eq!(eval_expr(&tinput_arg.disp_time, ctx).unwrap(), Value::Int(1));
            assert_flags(ctx, tinput_arg.mouse, tinput_arg.can_skip, (Some(1), Some(0)));
        }

        for (code, raw) in [
            (INPUT, "1,2,3,4"), (INPUT, r#",1,"x""#),
            (INPUTS, "abc,1,2,3"), (INPUTS, r#"abc,"x""#),
            (TINPUT, "300,1,,,1,0,1"), (TINPUTS, r#"300,"abc",,,1,"x""#),
        ] {
            assert!(build_instruction_arg(code, raw, ctx, false).is_err(), "{code:?} {raw}");
        }
    });
}

fn assert_flags(
    ctx: &mut EvalContext<'_>,
    mouse: Option<emuera_script::Expr>,
    can_skip: Option<emuera_script::Expr>,
    expected: (Option<i64>, Option<i64>),
) {
    assert_eq!(mouse.map(|expr| eval_expr(&expr, ctx).unwrap()), expected.0.map(Value::Int));
    assert_eq!(can_skip.map(|expr| eval_expr(&expr, ctx).unwrap()), expected.1.map(Value::Int));
}

#[test]
fn background_image_forms_and_expressions() {
    use FunctionCode::*;

    run(&mut Console::default(), |ctx| {
        ctx.vars.as_mut().unwrap().set_results("bg0");
        for (code, raw, sprite_name, values) in [
            (SETBGIMAGE, "bg0,10,128", "bg0", (Some(Value::Int(10)), Some(Value::Int(128)))),
            (SETBGIMAGE, r#""bg,0",-5,"10""#, "bg,0", (Some(Value::Int(-5)), Some(Value::Str("10".into())))),
            (SETBGIMAGE, "%RESULTS:0%,{2+3},200", "bg0", (Some(Value::Str("5".into())), Some(Value::Int(200)))),
            (REMOVEBGIMAGE, "bg0", "bg0", (None, None)),
            (REMOVEBGIMAGE, r#""bg0""#, "bg0", (None, None)),
        ] {
            let InstructionArg::BgImage(bg) =
                build_instruction_arg(code, raw, ctx, false).unwrap()
            else { panic!("{raw}"); };
            assert_eq!(eval_expr(&bg.sprite, ctx).unwrap(), Value::Str(sprite_name.into()));
            assert_eq!(bg.depth.map(|expr| eval_expr(&expr, ctx).unwrap()), values.0);
            assert_eq!(bg.opacity.map(|expr| eval_expr(&expr, ctx).unwrap()), values.1);
        }
        for (code, raw) in [(SETBGIMAGE, ""), (SETBGIMAGE, "bg,1,2,3"), (REMOVEBGIMAGE, "bg,1")] {
            assert!(build_instruction_arg(code, raw, ctx, false).is_err(), "{code:?} {raw}");
        }
    });
}

#[test]
fn methods_validate_and_call_console() {
    let mut console = Console::default();
    run(&mut console, |ctx| {
        for (src, expected) in [
            ("MOUSEB()", Value::Str("mouse".into())),
            (r#"SETTEXTBOX("hello")"#, Value::Int(1)),
            ("GETTEXTBOX()", Value::Str("hello".into())),
            ("FLOWINPUT(8)", Value::Int(0)),
            ("FLOWINPUT(7,,0,-1)", Value::Int(0)),
            ("FLOWINPUTS(1)", Value::Int(0)),
            (r#"FLOWINPUTS(0,"default")"#, Value::Int(0)),
        ] {
            assert_eq!(evaluate(src, ctx), expected, "{src}");
        }
        for src in [
            "MOUSEB(1)", "GETTEXTBOX(1)",
            "SETTEXTBOX()", "SETTEXTBOX(1)", r#"SETTEXTBOX("a","b")"#,
            "FLOWINPUT()", "FLOWINPUT(,1)", r#"FLOWINPUT("x")"#,
            r#"FLOWINPUT(1,,"x",1)"#, "FLOWINPUT(1,2,3,4,5)",
            "FLOWINPUTS()", r#"FLOWINPUTS("x")"#, "FLOWINPUTS(1,2)", r#"FLOWINPUTS(1,"x",2)"#,
        ] {
            let result = parse_expression_str(src, &mut ParseContext {
                config: ctx.config, constant: ctx.constant, idents: ctx.idents, diag: ctx.diag,
                allow_private_vars: None, position: None,
            });
            assert!(result.is_err(), "{src}");
        }
    });
    assert_eq!(console.flow_int, Some((7, None, Some(false), Some(true))));
    assert_eq!(console.flow_str, Some((false, Some("default".into()))));
}
