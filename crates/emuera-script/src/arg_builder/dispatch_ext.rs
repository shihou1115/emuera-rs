use crate::argument::{
    InstructionArg, LlmHistoryAddArg, LlmHistoryClearArg, LlmHistoryPopArg, LlmMemAddArg,
    LlmMemClearArg, LlmMemDeleteArg, LlmMemSearchArg, LlmRequestArg, StrOptIntArg,
};
use crate::ast::Expr;
use crate::eval::restructure;
use crate::instruction::{ArgKind, FunctionCode};
use crate::parser::{ArgsEndWith, ParseContext, TermEndWith, parse_expression};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, LexAnalyzeFlag, LexEndWith, LexicalAnalyzer, PositionRef, StringStream,
};
use super::call_set::*;
use super::parse::*;

/// LLM, assignment, output-log and method instruction arms.
pub(super) fn build_ext_arg(
    kind: ArgKind,
    code: FunctionCode,
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    let fn_name = code.canonical_name();
    match kind {
        ArgKind::SpLlm => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = if wc.eol() { Vec::new() } else { parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)? };
            match code {
                FunctionCode::LLM_HISTORY_ADD => {
                    check_len_range(&args, 3, 3, fn_name)?;
                    Ok(InstructionArg::LlmHistoryAdd(Box::new(LlmHistoryAddArg {
                        thread: require_str_at(&args, 0, fn_name)?,
                        role: require_str_at(&args, 1, fn_name)?,
                        text: require_str_at(&args, 2, fn_name)?,
                    })))
                }
                FunctionCode::LLM_HISTORY_CLEAR => {
                    check_len_range(&args, 0, 1, fn_name)?;
                    Ok(InstructionArg::LlmHistoryClear(Box::new(LlmHistoryClearArg {
                        thread: opt_str_at(&args, 0, fn_name)?,
                    })))
                }
                FunctionCode::LLM_HISTORY_POP => {
                    check_len_range(&args, 1, 2, fn_name)?;
                    Ok(InstructionArg::LlmHistoryPop(Box::new(LlmHistoryPopArg {
                        thread: require_str_at(&args, 0, fn_name)?,
                        count: opt_int_at(&args, 1, fn_name)?,
                    })))
                }
                FunctionCode::LLM_MEM_ADD => {
                    check_len_range(&args, 2, 3, fn_name)?;
                    Ok(InstructionArg::LlmMemAdd(Box::new(LlmMemAddArg {
                        key: require_str_at(&args, 0, fn_name)?,
                        text: require_str_at(&args, 1, fn_name)?,
                        importance: opt_int_at(&args, 2, fn_name)?,
                    })))
                }
                FunctionCode::LLM_MEM_DELETE => {
                    check_len_range(&args, 1, 1, fn_name)?;
                    Ok(InstructionArg::LlmMemDelete(Box::new(LlmMemDeleteArg {
                        key: require_str_at(&args, 0, fn_name)?,
                    })))
                }
                FunctionCode::LLM_MEM_CLEAR => {
                    check_len_range(&args, 0, 1, fn_name)?;
                    Ok(InstructionArg::LlmMemClear(Box::new(LlmMemClearArg {
                        scope: opt_str_at(&args, 0, fn_name)?,
                    })))
                }
                FunctionCode::LLM_MEM_SEARCH => {
                    check_len_range(&args, 1, 3, fn_name)?;
                    Ok(InstructionArg::LlmMemSearch(Box::new(LlmMemSearchArg {
                        query: require_str_at(&args, 0, fn_name)?,
                        top_k: opt_int_at(&args, 1, fn_name)?,
                        scope: opt_str_at(&args, 2, fn_name)?,
                    })))
                }
                FunctionCode::LLM_CHAT | FunctionCode::LLM_STREAM | FunctionCode::LLM_JSON => {
                    let has_schema = code == FunctionCode::LLM_JSON;
                    let required = if has_schema { 2 } else { 1 };
                    check_len_range(&args, required, required + 4, fn_name)?;
                    Ok(InstructionArg::LlmRequest(Box::new(LlmRequestArg {
                        prompt: require_str_at(&args, 0, fn_name)?,
                        schema: if has_schema {
                            Some(require_str_at(&args, 1, fn_name)?)
                        } else {
                            None
                        },
                        system: opt_str_at(&args, required, fn_name)?,
                        max_tokens: opt_int_at(&args, required + 1, fn_name)?,
                        profile: opt_str_at(&args, required + 2, fn_name)?,
                        thread: opt_str_at(&args, required + 3, fn_name)?,
                    })))
                }
                FunctionCode::LLM_IMAGE => {
                    check_len_range(&args, 2, 7, fn_name)?;
                    Ok(InstructionArg::LlmImage(Box::new(crate::argument::LlmImageArg {
                        prompt: require_str_at(&args, 0, fn_name)?,
                        gid: require_int_at(&args, 1, fn_name)?,
                        sprite_name: opt_str_at(&args, 2, fn_name)?,
                        negative: opt_str_at(&args, 3, fn_name)?,
                        width: opt_int_at(&args, 4, fn_name)?,
                        height: opt_int_at(&args, 5, fn_name)?,
                        seed: opt_int_at(&args, 6, fn_name)?,
                    })))
                }
                _ => unreachable!("invalid LLM argument kind for {fn_name}"),
            }
        }
        ArgKind::SpSet => build_set_arg(raw_arg, ctx, debug_mode),
        ArgKind::SpOutputLog => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            let pos = ctx.position.map(PositionRef::to_owned);
            let mut wc = LexicalAnalyzer::analyse(
                &mut st,
                LexEndWith::EoL,
                LexAnalyzeFlag::NONE,
                &opts,
                ctx.idents,
                Some((ctx.diag, pos.as_ref())),
            )?;
            let mut args = if wc.eol() { Vec::new() } else { parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)? };
            if args.len() > 2 {
                return Err(EmueraError::code(format!("{}の引数が多すぎます", code.canonical_name())));
            }
            let hide_info = if args.len() == 2 { args.pop().flatten() } else { None };
            let file = args.pop().flatten();
            if file.as_ref().is_some_and(|e| e.value_type() != ValueType::Str) {
                return Err(EmueraError::code(format!("{}の1番目の引数は文字列でなければなりません", code.canonical_name())));
            }
            if hide_info.as_ref().is_some_and(|e| e.value_type() != ValueType::Int) {
                return Err(EmueraError::code(format!("{}の2番目の引数は整数でなければなりません", code.canonical_name())));
            }
            Ok(InstructionArg::StrOptInt(Box::new(StrOptIntArg {
                text: file,
                int: hide_info,
            })))
        }
        ArgKind::SpMethod => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let method_name = LexicalAnalyzer::read_first_identifier(&mut st, &opts)?;
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let parenthesized = st.current() == '(';
            let mut wc = if parenthesized {
                analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?
            } else {
                let pos = ctx.position.map(PositionRef::to_owned);
                LexicalAnalyzer::analyse(
                    &mut st,
                    LexEndWith::EoL,
                    LexAnalyzeFlag::NONE,
                    &opts,
                    ctx.idents,
                    Some((ctx.diag, pos.as_ref())),
                )?
            };
            if parenthesized && !has_top_level_comma(&wc) {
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
                        .ok_or_else(|| EmueraError::code("メソッド呼び出し式が不正です"))?
                };
                if !wc.eol() {
                    return Err(EmueraError::code("メソッド呼び出しの後に余分な文字があります"));
                }
                let expr = restructure(expr, ctx)?;
                Ok(InstructionArg::MethodExpr(expr))
            } else {
                if parenthesized {
                    wc.shift_next(); // skip the method name
                }
                let Some(method_id) = ctx.idents.get_builtin_method(&method_name) else {
                    return Err(EmueraError::code(format!(
                        "\"{method_name}\"は定義された関数ではありません"
                    )));
                };
                let args = if wc.eol() {
                    Vec::new()
                } else {
                    parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?
                };
                crate::methods::check_builtin_args(method_id, &method_name, &args, ctx.idents)?;
                let call = Expr::BuiltinCall {
                    id: method_id,
                    args: args.into_boxed_slice(),
                    return_type: method_id.return_type(),
                };
                let expr = restructure(call, ctx)?;
                Ok(InstructionArg::MethodExpr(expr))
            }
        }
        _ => unreachable!("arg kind routed to the wrong builder group"),
    }
}
