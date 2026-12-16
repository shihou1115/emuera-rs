use crate::argument::{ForArg, InstructionArg, PrintButtonArg, PrintVItem};
use crate::ast::{Expr, StrFormExpr};
use crate::eval::restructure;
use crate::instruction::{ArgKind, FunctionCode};
use crate::parser::{
    ArgsEndWith, ParseContext, TermEndWith, parse_case_expressions,
    parse_expression,
};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, FormStrEndWith, LexAnalyzeFlag, LexicalAnalyzer, PositionRef, StringStream,
    WarningLevel,
};
use super::dispatch_data::build_data_arg;
use super::dispatch_ext::build_ext_arg;
use super::dispatch_io::build_io_arg;
use super::parse::*;

/// Parses and validates arguments for a single ERB instruction (`ArgumentBuilder.cs`).
pub fn build_instruction_arg(
    code: FunctionCode,
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    build_instruction_arg_inner(code, raw_arg, ctx, debug_mode).map_err(|e| {
        let msg = e.to_string();
        if is_builder_warn_message(&msg) && code != FunctionCode::CUSTOMDRAWLINE {
            EmueraError::code(format!("{}命令:{msg}", code.canonical_name()))
        } else {
            e
        }
    })
}

/// Messages that C# `ArgumentBuilder.warn` emits, which it prefixes with `"{name}命令:"`.
fn is_builder_warn_message(msg: &str) -> bool {
    if msg.contains("命令:") {
        return false;
    }
    if matches!(msg, "引数がありません" | "引数が足りません" | "引数が設定されていません" | "引数が多すぎます") {
        return true;
    }
    // Every "第N引数..." message comes from a builder `warn`.
    msg.strip_prefix('第').is_some_and(|rest| rest.contains("引数"))
}

fn build_instruction_arg_inner(
    code: FunctionCode,
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    let fn_name = code.canonical_name();
    if code.is_llm_opt_in() && !ctx.idents.llm_enabled() {
        return Err(EmueraError::code(format!(
            "{fn_name}を使うには#LLM_ENABLEが必要です"
        )));
    }
    match code.arg_kind() {
        ArgKind::Void => {
            // Emuera's VOID_ArgumentBuilder: arguments after a statement that takes none are a
            // level-1 warning (ArgIsNotRequired) and ignored, not an error.
            // (emuera-rs's own LLM statements keep rejecting them)
            let wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if !wc.eol() {
                if code.is_llm_opt_in() {
                    return Err(EmueraError::code(format!("{fn_name}に余分な引数が指定されています")));
                }
                ctx.diag.warn("引数は不要です", ctx.position.map(PositionRef::to_owned), WarningLevel::Warn);
            }
            Ok(InstructionArg::Void)
        }
        ArgKind::IntExpression => Ok(InstructionArg::Int(parse_single_int(
            raw_arg,
            ctx,
            debug_mode,
        )?)),
        ArgKind::IntExpressionNullable => Ok(InstructionArg::OptInt(parse_opt_int(
            raw_arg,
            ctx,
            debug_mode,
        )?)),
        ArgKind::IntAny => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            if args.is_empty() {
                return Err(EmueraError::code("引数が設定されていません"));
            }
            let mut ints = Vec::with_capacity(args.len());
            for (i, a) in args.into_iter().enumerate() {
                let expr = a.unwrap();
                if expr.value_type() != ValueType::Int {
                    return Err(EmueraError::code(format!(
                        "第{}引数の型が正しくありません",
                        i + 1
                    )));
                }
                ints.push(expr);
            }
            Ok(InstructionArg::IntVec(ints.into_boxed_slice()))
        }
        ArgKind::StrExpression => Ok(InstructionArg::Str(
            parse_single_str(raw_arg, false, ctx, debug_mode)?.unwrap(),
        )),
        ArgKind::StrExpressionNullable => Ok(InstructionArg::OptStr(parse_single_str(
            raw_arg,
            true,
            ctx,
            debug_mode,
        )?)),
        ArgKind::StrRaw => {
            if code == FunctionCode::CUSTOMDRAWLINE && raw_arg.is_empty() {
                // C# CUSTOMDRAWLINE_Instruction warns through ParserMediator, without a prefix.
                return Err(EmueraError::code("引数が設定されていません"));
            }
            if matches!(code, FunctionCode::BEGIN | FunctionCode::FORCE_BEGIN) {
                let mut st = StringStream::new(raw_arg);
                let opts = lex_opts(ctx, debug_mode);
                LexicalAnalyzer::skip_white_space(&mut st, &opts);
                let kw = LexicalAnalyzer::read_first_identifier(&mut st, &opts)?;
                if kw.is_empty() {
                    return Err(EmueraError::code(format!(
                        "{fn_name}にキーワードが指定されていません"
                    )));
                }
                LexicalAnalyzer::skip_white_space(&mut st, &opts);
                if !st.eos() && st.current() != ';' {
                    return Err(EmueraError::code(format!(
                        "{fn_name}の後に余分な文字があります"
                    )));
                }
                return Ok(InstructionArg::RawStr(kw.into_boxed_str()));
            }
            Ok(InstructionArg::RawStr(raw_arg.into()))
        }
        ArgKind::FormStr => {
            let mut st = StringStream::new(raw_arg);
            Ok(InstructionArg::StrForm(Box::new(parse_form_str_stream(
                &mut st,
                FormStrEndWith::EoL,
                ctx,
                debug_mode,
            )?)))
        }
        ArgKind::FormStrNullable => {
            // DRAWLINEFORM is the only C# FORM_STR (non-nullable) instruction.
            if raw_arg.is_empty() && code == FunctionCode::DRAWLINEFORM {
                return Err(EmueraError::code("引数が設定されていません"));
            }
            if raw_arg.is_empty() {
                return Ok(InstructionArg::StrForm(Box::new(StrFormExpr {
                    literals: Box::new([Box::from("")]),
                    parts: Box::new([]),
                })));
            }
            let mut st = StringStream::new(raw_arg);
            Ok(InstructionArg::StrForm(Box::new(parse_form_str_stream(
                &mut st,
                FormStrEndWith::EoL,
                ctx,
                debug_mode,
            )?)))
        }
        ArgKind::SelectCase => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Err(EmueraError::code("SELECTCASEに比較対象式がありません"));
            }
            let expr = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: ctx.position.map(PositionRef::to_owned),
                };
                parse_expression(&mut wc, TermEndWith::EOL, &mut pctx)?
                    .ok_or_else(|| EmueraError::code("SELECTCASEに比較対象式がありません"))?
            };
            if !wc.eol() {
                return Err(EmueraError::code("SELECTCASEに余分な引数があります"));
            }
            Ok(InstructionArg::SelectCase(restructure(expr, ctx)?))
        }
        ArgKind::Case => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Err(EmueraError::code("CASEに条件がありません"));
            }
            let cases = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: ctx.position.map(PositionRef::to_owned),
                };
                parse_case_expressions(&mut wc, &mut pctx)?
            };
            Ok(InstructionArg::Case(cases.into_boxed_slice()))
        }
        ArgKind::SpForNext => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_arg_count(&mut args, 3, 4, fn_name, ctx)?;
            let raw_var = {
                // Re-parse without folding Var itself out; parse_arguments folded ints inside Var indices already if we avoided folding Expr::Var.
                // Note: parse_and_fold_args intentionally preserves `Expr::Var` unless we didn't want folding; look above: `Some(Expr::Var(mut v))` kept `Expr::Var`!
                require_arg_at(&args, 0, fn_name)?
            };
            let var = expect_writable_var(raw_var, false, Some(ValueType::Int), "FORのカウンタ変数", ctx)?;
            // C# `SP_FOR_NEXT_ArgumentBuilder` allows omitting the 2nd arg (`start`), defaulting to 0.
            let start = opt_int_at(&args, 1, fn_name)?.unwrap_or(Expr::Int(0));
            let end = require_int_at(&args, 2, fn_name)?;
            if matches!(args.get(3), Some(None)) {
                return Err(EmueraError::code(format!("{fn_name}の第4引数は省略できません")));
            }
            let step = opt_int_at(&args, 3, fn_name)?;
            Ok(InstructionArg::For(Box::new(ForArg {
                var,
                start,
                end,
                step,
            })))
        }
        ArgKind::SpPrintV => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::ANALYZE_PRINT_V, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::PrintV(Box::new([])));
            }
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            let items: Vec<_> = args
                .into_iter()
                .filter_map(|opt| opt.map(PrintVItem::Expr))
                .collect();
            Ok(InstructionArg::PrintV(items.into_boxed_slice()))
        }
        ArgKind::SpPrintButton => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 2, 2, fn_name, ctx)?;
            let text = require_str_at(&args, 0, fn_name)?;
            let val = require_arg_at(&args, 1, fn_name)?;
            Ok(InstructionArg::PrintButton(Box::new(PrintButtonArg { text, val })))
        }
        ArgKind::SpColor
        | ArgKind::SpColorByName
        | ArgKind::SpTooltipColor
        | ArgKind::SpTimes
        | ArgKind::SpBar
        | ArgKind::SpSwap
        | ArgKind::SpGetInt
        | ArgKind::SpBit
        | ArgKind::SpVarSet
        | ArgKind::SpCVarSet
        | ArgKind::SpArrayShift
        | ArgKind::SpArrayRemove
        | ArgKind::SpArraySort
        | ArgKind::SpArraySortLocale
        | ArgKind::SpMatchAll
        | ArgKind::SpArrayCopy
        | ArgKind::SpSplit
        | ArgKind::SpHtmlTagSplit
        | ArgKind::SpHtmlPrint
        | ArgKind::SpSortChara
        | ArgKind::SpPrintData
        | ArgKind::SpStrData =>
            build_data_arg(code.arg_kind(), code, raw_arg, ctx, debug_mode),
        ArgKind::SpReturn
        | ArgKind::SpReturnForm
        | ArgKind::SpReturnF
        | ArgKind::SpCall
        | ArgKind::SpJump
        | ArgKind::SpCallF
        | ArgKind::SpCallForm
        | ArgKind::SpJumpForm
        | ArgKind::SpCallFormF
        | ArgKind::SpFunc
        | ArgKind::SpGoto
        | ArgKind::SpGotoForm
        | ArgKind::SpCallEvent
        | ArgKind::SpInput
        | ArgKind::SpInputS
        | ArgKind::SpSetBgImage
        | ArgKind::SpRemoveBgImage
        | ArgKind::SpTInput
        | ArgKind::SpTInputS
        | ArgKind::SpTWait
        | ArgKind::SpSaveData
        | ArgKind::SpSaveChara
        | ArgKind::SpSaveVar
        | ArgKind::SpRef
        | ArgKind::SpRefByName
        | ArgKind::SpAlignment
        | ArgKind::SpPrintRect
        | ArgKind::SpPrintImg
        | ArgKind::SpVarSize
        | ArgKind::SpPower
        | ArgKind::SpDtColumnOptions =>
            build_io_arg(code.arg_kind(), code, raw_arg, ctx, debug_mode),
        ArgKind::SpLlm
        | ArgKind::SpSet
        | ArgKind::SpOutputLog
        | ArgKind::SpMethod =>
            build_ext_arg(code.arg_kind(), code, raw_arg, ctx, debug_mode),
    }
}
