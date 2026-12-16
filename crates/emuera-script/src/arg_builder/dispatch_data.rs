use crate::argument::{
    ArrayCopyArg, ArrayRemoveArg, ArrayShiftArg, ArraySortArg, BarArg, BitOpArg, CVarSetArg,
    HtmlPrintArg, HtmlTagSplitArg, InstructionArg, MatchAllArg, SortCharaArg, SortOrder,
    SplitArg, SwapArg, TimesArg, TooltipColorArg, VarSetArg,
};
use crate::ast::{ErdStrArgExpr, Expr, VarTarget, VariableRef};
use crate::eval::restructure;
use crate::instruction::{ArgKind, FunctionCode};
use crate::parser::{ArgsEndWith, ParseContext, TermEndWith, parse_expression};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, LexAnalyzeFlag, LexEndWith, LexicalAnalyzer, PositionRef, StringStream,
};
use super::parse::*;

/// Data-structure, array, colour and variable-manipulation instruction arms.
pub(super) fn build_data_arg(
    kind: ArgKind,
    code: FunctionCode,
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    let fn_name = code.canonical_name();
    match kind {
        ArgKind::SpColor => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            if args.len() != 1 && args.len() != 3 {
                return Err(EmueraError::code(format!(
                    "{fn_name}の引数は1個または3個でなければなりません"
                )));
            }
            let mut out = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                out.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::Color {
                args: out.into_boxed_slice(),
            })
        }
        ArgKind::SpColorByName => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let color_name: Box<str> = if st.current() == '"' {
                let expr = parse_single_str(raw_arg, false, ctx, debug_mode)?.unwrap();
                match expr {
                    Expr::Str(s) => s,
                    _ => {
                        return Err(EmueraError::code(format!(
                            "{fn_name}には色名の定数文字列を指定してください"
                        )));
                    }
                }
            } else {
                let id = LexicalAnalyzer::read_first_identifier(&mut st, &opts)?;
                if id.is_empty() {
                    return Err(EmueraError::code(format!("{fn_name}に色名が指定されていません")));
                }
                LexicalAnalyzer::skip_white_space(&mut st, &opts);
                if !st.eos() && st.current() != ';' {
                    return Err(EmueraError::code(format!("{fn_name}に余分な引数があります")));
                }
                id.into_boxed_str()
            };
            Ok(InstructionArg::ColorByName(color_name))
        }
        ArgKind::SpTooltipColor => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            Ok(InstructionArg::TooltipColor(Box::new(TooltipColorArg {
                fg: require_int_at(&args, 0, fn_name)?,
                bg: require_int_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpTimes => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            let pos = ctx.position.map(PositionRef::to_owned);
            let mut wc = LexicalAnalyzer::analyse(
                &mut st,
                LexEndWith::Comma,
                LexAnalyzeFlag::NONE,
                &opts,
                ctx.idents,
                Some((ctx.diag, pos.as_ref())),
            )?;
            let lhs_expr = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: pos,
                };
                parse_expression(&mut wc, TermEndWith::EOL, &mut pctx)?
                    .ok_or_else(|| EmueraError::code("TIMESの第1引数がありません"))?
            };
            if !wc.eol() {
                return Err(EmueraError::code("TIMESの第1引数が不正です"));
            }
            let var = expect_writable_var(lhs_expr, false, Some(ValueType::Int), "TIMESの対象変数", ctx)?;
            if st.current() != ',' {
                return Err(EmueraError::code("TIMESに','がありません"));
            }
            st.shift_next();
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let coeff = LexicalAnalyzer::read_double(&mut st)?;
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code("TIMESの後に余分な文字があります"));
            }
            Ok(InstructionArg::Times(Box::new(TimesArg { var, coeff })))
        }
        ArgKind::SpBar => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 3, 3, fn_name, ctx)?;
            Ok(InstructionArg::Bar(Box::new(BarArg {
                val: require_int_at(&args, 0, fn_name)?,
                max: require_int_at(&args, 1, fn_name)?,
                width: require_int_at(&args, 2, fn_name)?,
            })))
        }
        ArgKind::SpSwap => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 2, 2, fn_name, ctx)?;
            let lhs = expect_writable_var(require_arg_at(&args, 0, fn_name)?, false, None, "SWAPの第1引数", ctx)?;
            let rhs = expect_writable_var(
                require_arg_at(&args, 1, fn_name)?,
                false,
                Some(lhs.value_type),
                "SWAPの第2引数",
                ctx,
            )?;
            Ok(InstructionArg::Swap(Box::new(SwapArg { lhs, rhs })))
        }
        ArgKind::SpGetInt => {
            if raw_arg.trim().is_empty() {
                return Ok(InstructionArg::OptionalVar(None));
            }
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            if args.is_empty() {
                return Ok(InstructionArg::OptionalVar(None));
            }
            check_arg_count(&mut args, 0, 1, fn_name, ctx)?;
            // C# checkArgumentType then getChangeableVariable(terms, 1).
            match args.first() {
                Some(Some(e)) if e.value_type() != ValueType::Int => {
                    return Err(EmueraError::code("第1引数の型が正しくありません"));
                }
                Some(Some(Expr::Var(v))) if v.is_const && !v.is_calc => {
                    return Err(EmueraError::code("第1引数に変数以外を指定することはできません"));
                }
                Some(Some(Expr::Var(v))) if v.is_const => {
                    return Err(EmueraError::code("第1引数に変更できない変数を指定することはできません"));
                }
                Some(Some(Expr::Var(_))) | Some(None) | None => {}
                Some(Some(_)) => return Err(EmueraError::code("第1引数に変数以外を指定することはできません")),
            }
            let var = expect_writable_var(
                require_arg_at(&args, 0, fn_name)?,
                false,
                Some(ValueType::Int),
                fn_name,
                ctx,
            )?;
            Ok(InstructionArg::OptionalVar(Some(Box::new(var))))
        }
        ArgKind::SpBit => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, usize::MAX, fn_name)?;
            let var = expect_writable_var(require_arg_at(&args, 0, fn_name)?, false, Some(ValueType::Int), fn_name, ctx)?;
            let mut bits = Vec::with_capacity(args.len() - 1);
            for i in 1..args.len() {
                bits.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::BitOp(Box::new(BitOpArg {
                var,
                bits: bits.into_boxed_slice(),
            })))
        }
        ArgKind::SpVarSet => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_arg_count(&mut args, 1, 4, fn_name, ctx)?;
            let var = expect_writable_var(require_arg_at(&args, 0, fn_name)?, true, None, fn_name, ctx)?;
            let is_no_arg_term = var.is_no_arg && (var.dimensions > 1 || var.is_chara);
            let val = match args.get(1).and_then(|a| a.as_ref()) {
                Some(e) if e.value_type() == var.value_type => Some(e.clone()),
                // C# `SP_VAR_SET_ArgumentBuilder` skips value-type checking for `VariableNoArgTerm`
                // (`ArgumentBuilder.cs:1380`), and `IOperandTerm` defaults mismatched reads to "" / 0.
                Some(_) if is_no_arg_term => None,
                Some(_) => return Err(EmueraError::code("VARSETの第2引数の型が変数と一致しません")),
                None => None,
            };
            let start = opt_int_at(&args, 2, fn_name)?;
            let end = opt_int_at(&args, 3, fn_name)?;
            Ok(InstructionArg::VarSet(Box::new(VarSetArg {
                var,
                val,
                start,
                end,
            })))
        }
        ArgKind::SpCVarSet => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_arg_count(&mut args, 1, 5, fn_name, ctx)?;
            let var = expect_writable_var(require_arg_at(&args, 0, fn_name)?, true, None, fn_name, ctx)?;
            if !var.is_chara {
                return Err(EmueraError::code(format!(
                    "CVARSETの第1引数{}がキャラクタ変数ではありません",
                    var.name()
                )));
            }
            let index = match args.get(1).and_then(|a| a.as_ref()) {
                Some(e) => {
                    if e.value_type() == ValueType::Str {
                        let index = match &var.target {
                            VarTarget::Builtin(code) | VarTarget::Local { code, .. } => Expr::VarStrArg {
                                parent_code: *code,
                                arg_index: 1,
                                str_expr: Box::new(e.clone()),
                            },
                            VarTarget::UserChara { name, .. } if ctx.config.use_erd => {
                                Expr::ErdStrArg(Box::new(ErdStrArgExpr {
                                    var_name: name.clone(),
                                    dim: ctx.constant.erd_chara_first_axis(name),
                                    str_expr: e.clone(),
                                }))
                            }
                            _ => return Err(EmueraError::code(format!(
                                "変数{}の要素を文字列で指定することはできません",
                                var.name()
                            ))),
                        };
                        Some(restructure(index, ctx)?)
                    } else {
                        Some(e.clone())
                    }
                }
                None => None,
            };
            let val = match args.get(2).and_then(|a| a.as_ref()) {
                Some(e) => {
                    if e.value_type() != var.value_type {
                        return Err(EmueraError::code("CVARSETの第3引数の型が変数と一致しません"));
                    }
                    Some(e.clone())
                }
                None => None,
            };
            let start = opt_int_at(&args, 3, fn_name)?;
            let end = opt_int_at(&args, 4, fn_name)?;
            Ok(InstructionArg::CVarSet(Box::new(CVarSetArg {
                var,
                index,
                val,
                start,
                end,
            })))
        }
        ArgKind::SpArrayShift => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_arg_count(&mut args, 3, 5, fn_name, ctx)?;
            let var = expect_writable_var(require_arg_at(&args, 0, fn_name)?, true, None, fn_name, ctx)?;
            // C# SP_SHIFT_ARRAY_ArgumentBuilder: IsArray1D (array-type chara vars included).
            if var.dimensions != 1 {
                return Err(EmueraError::code(format!(
                    "{fn_name}命令:第１引数に１次元配列もしくは配列型キャラクタ変数以外を指定することはできません"
                )));
            }
            let shift = require_int_at(&args, 1, fn_name)?;
            let fill = require_arg_at(&args, 2, fn_name)?;
            if fill.value_type() != var.value_type {
                return Err(EmueraError::code("ARRAYSHIFTの第3引数の型が配列と一致しません"));
            }
            let start = opt_int_at(&args, 3, fn_name)?;
            let count = opt_int_at(&args, 4, fn_name)?;
            Ok(InstructionArg::ArrayShift(Box::new(ArrayShiftArg {
                var,
                shift,
                fill,
                start,
                count,
            })))
        }
        ArgKind::SpArrayRemove => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 3, 3, fn_name, ctx)?;
            // C# SP_CONTROL_ARRAY_ArgumentBuilder has no rank check; ARRAYREMOVE rejects
            // non-1D arrays when executed.
            let var = expect_writable_var(require_arg_at(&args, 0, fn_name)?, true, None, fn_name, ctx)?;
            let start = require_int_at(&args, 1, fn_name)?;
            let count = require_int_at(&args, 2, fn_name)?;
            Ok(InstructionArg::ArrayRemove(Box::new(ArrayRemoveArg { var, start, count })))
        }
        ArgKind::SpArraySort | ArgKind::SpArraySortLocale => {
            let with_locale = code.arg_kind() == ArgKind::SpArraySortLocale;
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
            let first = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: pos.clone(),
                };
                parse_expression(&mut wc, TermEndWith::COMMA, &mut pctx)?
                    .ok_or_else(|| EmueraError::code("ARRAYSORTの第1引数がありません"))?
            };
            // C# SP_SORT_ARRAY_ArgumentBuilder wording.
            if !matches!(first, Expr::Var(_)) {
                return Err(EmueraError::code(format!(
                    "{fn_name}命令:第１引数に変数以外を指定することはできません"
                )));
            }
            let var = expect_writable_var(first, true, None, fn_name, ctx)?;
            if var.dimensions != 1 {
                return Err(EmueraError::code(format!(
                    "{fn_name}命令:第１引数に１次元配列もしくは配列型キャラクタ変数以外を指定することはできません"
                )));
            }
            let mut order = SortOrder::Ascending;
            let mut start = None;
            let mut count = None;
            let mut locale = None;
            if with_locale {
                // 第2引数: 言語名 (文字列式)
                if wc.current_word().word_type() != ',' {
                    return Err(EmueraError::code("第２引数（言語名）が指定されていません"));
                }
                wc.shift_next();
                let expr = {
                    let mut pctx = ParseContext {
                        config: ctx.config,
                        constant: ctx.constant,
                        idents: ctx.idents,
                        diag: ctx.diag,
                        allow_private_vars: ctx.private_var_defs,
                        position: pos,
                    };
                    parse_expression(&mut wc, TermEndWith::COMMA, &mut pctx)?
                        .ok_or_else(|| EmueraError::code("第２引数（言語名）が指定されていません"))?
                };
                if expr.value_type() != ValueType::Str {
                    return Err(EmueraError::code("第２引数（言語名）が文字列ではありません"));
                }
                locale = Some(expr);
            }
            if wc.current_word().word_type() == ',' {
                wc.shift_next();
                if let emuera_core::Word::Identifier(id) = wc.current_word() {
                    let up = id.to_ascii_uppercase();
                    if up == "FORWARD" || up == "ASC" || up == "BACK" || up == "DESC" {
                        order = if up == "FORWARD" || up == "ASC" {
                            SortOrder::Ascending
                        } else {
                            SortOrder::Descending
                        };
                        wc.shift_next();
                        if !wc.eol() {
                            if wc.current_word().word_type() != ',' {
                                return Err(EmueraError::code(format!(
                                    "{fn_name}の引数の区切りが不正です"
                                )));
                            }
                            wc.shift_next();
                        }
                    }
                }
                if !wc.eol() {
                    let rest = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
                    if rest.len() > 2 {
                        return Err(EmueraError::code("ARRAYSORTの引数が多すぎます"));
                    }
                    start = opt_int_at(&rest, 0, fn_name)?;
                    count = opt_int_at(&rest, 1, fn_name)?;
                }
            }
            Ok(InstructionArg::ArraySort(Box::new(ArraySortArg {
                var,
                order,
                start,
                count,
                locale,
            })))
        }
        ArgKind::SpMatchAll => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            let first = require_arg_at(&args, 0, fn_name)?;
            let var = expect_writable_var(first, true, None, "第一引数", ctx)?;
            if var.dimensions > 1 {
                return Err(EmueraError::code("変数の次元が大きすぎます"));
            }
            if !var.is_chara && var.dimensions != 1 {
                return Err(EmueraError::code("非キャラクタ変数が対象の場合は1次元である必要があります"));
            }
            let mut next = 1;
            let index = if var.is_chara && var.dimensions == 1 {
                let Some(Some(Expr::Int(n))) = args.get(next) else {
                    return Err(EmueraError::code("1次元キャラクタ変数に対するインデックス指定は整数定数である必要があります"));
                };
                if *n < 0 {
                    return Err(EmueraError::code("インデックスが負の値です"));
                }
                next += 1;
                Some(*n)
            } else {
                None
            };
            let value = require_arg_at(&args, next, fn_name)?;
            if value.value_type() != var.value_type {
                return Err(EmueraError::code("検索する値と対象変数の型が一致しません"));
            }
            let start = opt_int_at(&args, next + 1, fn_name)?;
            let end = opt_int_at(&args, next + 2, fn_name)?;
            if args.len() > next + 3 {
                return Err(EmueraError::code("引数が多すぎます"));
            }
            Ok(InstructionArg::MatchAll(Box::new(MatchAllArg { var, index, value, start, end })))
        }
        ArgKind::SpArrayCopy => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 2, 2, fn_name, ctx)?;
            Ok(InstructionArg::ArrayCopy(Box::new(ArrayCopyArg {
                src: require_str_at(&args, 0, fn_name)?,
                dst: require_str_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpSplit => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_arg_count(&mut args, 3, 4, fn_name, ctx)?;
            let src = require_str_at(&args, 0, fn_name)?;
            let sep = require_str_at(&args, 1, fn_name)?;
            let dst = expect_writable_var(
                require_arg_at(&args, 2, fn_name)?,
                true,
                Some(ValueType::Str),
                "SPLITの出力先変数",
                ctx,
            )?;
            let count_var = match args.get(3).and_then(|a| a.as_ref()) {
                Some(e) => Some(expect_writable_var(
                    e.clone(),
                    false,
                    Some(ValueType::Int),
                    "SPLITの個数変数",
                    ctx,
                )?),
                None => None,
            };
            Ok(InstructionArg::Split(Box::new(SplitArg {
                src,
                sep,
                dst,
                count_var,
            })))
        }
        ArgKind::SpHtmlTagSplit => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            // Emuera's SP_HTMLSPLIT: only the text is required; the pieces go to RESULTS and
            // the count to RESULT when the variables are omitted.
            check_arg_count(&mut args, 1, 3, fn_name, ctx)?;
            let src = require_str_at(&args, 0, fn_name)?;
            let dst = match args.get(1).and_then(|a| a.as_ref()) {
                Some(e) => Some(expect_writable_var(e.clone(), true, Some(ValueType::Str), "HTML_TAGSPLITの出力先変数", ctx)?),
                None => None,
            };
            let count_var = match args.get(2).and_then(|a| a.as_ref()) {
                Some(e) => Some(expect_writable_var(
                    e.clone(),
                    false,
                    Some(ValueType::Int),
                    "HTML_TAGSPLITの個数変数",
                    ctx,
                )?),
                None => None,
            };
            Ok(InstructionArg::HtmlTagSplit(Box::new(HtmlTagSplitArg {
                src,
                dst,
                count_var,
            })))
        }
        ArgKind::SpHtmlPrint => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 1, 2, fn_name)?;
            Ok(InstructionArg::HtmlPrint(Box::new(HtmlPrintArg {
                html: require_str_at(&args, 0, fn_name)?,
                no_newline: opt_int_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpSortChara => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::SortChara(Box::new(SortCharaArg {
                    sort_key: None,
                    order: SortOrder::Ascending,
                })));
            }
            if let emuera_core::Word::Identifier(id) = wc.current_word() {
                let up = id.to_ascii_uppercase();
                if up == "FORWARD" || up == "ASC" || up == "BACK" || up == "DESC" {
                    let order = if up == "BACK" || up == "DESC" {
                        SortOrder::Descending
                    } else {
                        SortOrder::Ascending
                    };
                    wc.shift_next();
                    if !wc.eol() {
                        return Err(EmueraError::code("SORTCHARAに余分な引数があります"));
                    }
                    return Ok(InstructionArg::SortChara(Box::new(SortCharaArg {
                        sort_key: None,
                        order,
                    })));
                }
            }
            let key_expr = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: ctx.position.map(PositionRef::to_owned),
                };
                parse_expression(&mut wc, TermEndWith::COMMA, &mut pctx)?
                    .ok_or_else(|| EmueraError::code("SORTCHARAのキー変数が不正です"))?
            };
            let mut key_var = expect_var(key_expr, "SORTCHARAの第1引数")?;
            if !key_var.is_chara {
                return Err(EmueraError::code("SORTCHARA命令:第１引数はキャラクタ変数でなければなりません"));
            }
            fold_var_indices(&mut key_var, ctx)?;
            let is_str = key_var.value_type == ValueType::Str;
            let mut order = SortOrder::Ascending;
            if wc.current_word().word_type() == ',' {
                wc.shift_next();
                if let emuera_core::Word::Identifier(id) = wc.current_word() {
                    let up = id.to_ascii_uppercase();
                    if up == "BACK" || up == "DESC" {
                        order = SortOrder::Descending;
                    } else if up != "FORWARD" && up != "ASC" {
                        return Err(EmueraError::code(format!(
                            "SORTCHARAの第2引数\"{id}\"が解釈できません"
                        )));
                    }
                    wc.shift_next();
                } else {
                    return Err(EmueraError::code("SORTCHARAの第2引数が不正です"));
                }
            }
            if !wc.eol() {
                return Err(EmueraError::code("SORTCHARAに余分な引数があります"));
            }
            Ok(InstructionArg::SortChara(Box::new(SortCharaArg {
                sort_key: Some((key_var, is_str)),
                order,
            })))
        }
        ArgKind::SpPrintData => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::PrintData(None));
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
                    .ok_or_else(|| EmueraError::code("PRINTDATAの引数が不正です"))?
            };
            if !wc.eol() {
                return Err(EmueraError::code("PRINTDATAに余分な引数があります"));
            }
            let var = expect_writable_var(expr, false, Some(ValueType::Int), fn_name, ctx)?;
            Ok(InstructionArg::PrintData(Some(Box::new(var))))
        }
        ArgKind::SpStrData => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::StrData(Box::new(VariableRef {
                    target: VarTarget::Builtin(emuera_data::VariableCode::RESULTS),
                    args: Box::new([Expr::Int(0)]),
                    is_no_arg: false,
                    value_type: ValueType::Str,
                    is_const: false,
                    is_calc: false,
                    is_chara: false,
                    is_ref: false,
                    dimensions: 1,
                })));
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
                    .ok_or_else(|| EmueraError::code("STRDATAの引数が不正です"))?
            };
            if !wc.eol() {
                return Err(EmueraError::code("STRDATAに余分な引数があります"));
            }
            let var = expect_writable_var(expr, false, Some(ValueType::Str), fn_name, ctx)?;
            Ok(InstructionArg::StrData(Box::new(var)))
        }
        _ => unreachable!("arg kind routed to the wrong builder group"),
    }
}
