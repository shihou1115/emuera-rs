use crate::argument::{CallArg, InstructionArg, SetArg};
use crate::ast::{Expr, StrFormExpr};
use crate::eval::restructure;
use crate::parser::{ArgsEndWith, ParseContext};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, FormStrEndWith, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer,
    OperatorCode, PositionRef, StringStream, WarningLevel, Word,
};
use super::parse::*;

pub(super) fn read_target_ident(st: &mut StringStream, opts: &LexOptions) -> String {
    let mut out = String::new();
    while !st.eos() {
        let c = st.current();
        if matches!(c, '(' | '[' | ',' | ';' | ' ' | '\t' | '\n' | '\0')
            || (c == '　' && opts.system_allow_full_space)
        {
            break;
        }
        out.push(c);
        st.shift_next();
    }
    out
}

pub(super) fn parse_call_like_arg(
    raw_arg: &str,
    is_form: bool,
    is_func_item: bool,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    let mut st = StringStream::new(raw_arg);
    let opts = lex_opts(ctx, debug_mode);
    LexicalAnalyzer::skip_white_space(&mut st, &opts);
    if st.eos() || st.current() == ';' {
        return Err(EmueraError::code(if is_func_item {
            "FUNCに呼び出し先関数名が指定されていません"
        } else {
            "呼び出し先関数名が指定されていません"
        }));
    }

    let name_expr = if is_form {
        let sf = parse_form_str_stream(
            &mut st,
            FormStrEndWith::LeftParenthesisBracketCommaSemicolon,
            ctx,
            debug_mode,
        )?;
        // Emuera trims trailing spaces/tabs of the name whatever ends it: '(', ',', ';' (comment)
        // or end of line. `CALLFORM FOO_{X}\t;comment` must call FOO_n, not "FOO_n\t".
        let mut sf = sf;
        trim_form_name_end(&mut sf);
        if sf.parts.is_empty() && sf.literals.iter().all(|s| s.is_empty()) {
            return Err(EmueraError::code("呼び出し先関数名が空です"));
        }
        Expr::StrForm(Box::new(sf))
    } else {
        let id = read_target_ident(&mut st, &opts);
        if id.is_empty() {
            return Err(EmueraError::code("呼び出し先関数名が指定されていません"));
        }
        Expr::Str(id.into_boxed_str())
    };

    LexicalAnalyzer::skip_white_space(&mut st, &opts);
    let mut args = Vec::new();
    let pos = ctx.position.map(PositionRef::to_owned);
    match st.current() {
        '\0' | '\n' | ';' => {}
        '(' => {
            let mut wc = LexicalAnalyzer::analyse(
                &mut st,
                LexEndWith::EoL,
                LexAnalyzeFlag::NONE,
                &opts,
                ctx.idents,
                Some((ctx.diag, pos.as_ref())),
            )?;
            wc.shift_next();
            args = parse_and_fold_args(&mut wc, ArgsEndWith::RightParenthesis, true, ctx)?;
            if !wc.eol() {
                return Err(EmueraError::code("')'の後に余分な文字があります"));
            }
        }
        ',' => {
            st.shift_next();
            let mut wc = LexicalAnalyzer::analyse(
                &mut st,
                LexEndWith::EoL,
                LexAnalyzeFlag::NONE,
                &opts,
                ctx.idents,
                Some((ctx.diag, pos.as_ref())),
            )?;
            if !wc.eol() {
                args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            }
        }
        other => {
            return Err(EmueraError::code(format!(
                "引数の前に予期しない文字'{other}'があります"
            )));
        }
    }

    Ok(InstructionArg::Call(Box::new(CallArg {
        name: name_expr,
        args: args.into_boxed_slice(),
        is_form,
        converted: None,
    })))
}

pub(super) fn build_set_arg(
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    let mut st = StringStream::new(raw_arg);
    let opts = lex_opts(ctx, debug_mode);
    LexicalAnalyzer::skip_white_space(&mut st, &opts);

    if st.current_equal_to("++") || st.current_equal_to("--") {
        let op = if st.current() == '+' {
            OperatorCode::Increment
        } else {
            OperatorCode::Decrement
        };
        st.jump(2);
        let pos = ctx.position.map(PositionRef::to_owned);
        let mut wc = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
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
            parse_assignment_dest(&mut wc, &mut pctx)?
        };
        let lhs = expect_writable_var(lhs_expr, false, Some(ValueType::Int), "代入文の左辺", ctx)?;
        return Ok(InstructionArg::Set(Box::new(SetArg {
            lhs,
            op,
            rhs: Box::new([]),
            raw_str: None,
            is_array_set: false,
        })));
    }

    let pos = ctx.position.map(PositionRef::to_owned);
    let mut lhs_wc = LexicalAnalyzer::analyse(
        &mut st,
        LexEndWith::Operator,
        LexAnalyzeFlag::NONE,
        &opts,
        ctx.idents,
        Some((ctx.diag, pos.as_ref())),
    )?;
    if lhs_wc.eol() {
        return Err(EmueraError::code("左辺の変数が指定されていません"));
    }

    // Notice if the line had no assignment operator (e.g. a bare unknown command `FOOBAR`),
    // `analyse(LexEndWith::Operator)` stops at EOL after lexing `FOOBAR`.
    // Checking assignment operator FIRST gives a clearer diagnostic on typos/unknown instructions
    // before variable resolution if `FOOBAR` isn't a variable!
    if st.eos() || st.current() == ';' {
        if let Word::Identifier(ident) = lhs_wc.current_word() {
            return Err(EmueraError::code(format!(
                "\"{ident}\"は解釈できない命令または識別子です"
            )));
        }
        return Err(EmueraError::code("代入演算子が見つかりません"));
    }

    let mut op = LexicalAnalyzer::read_assignment_operator(&mut st)?;
    if op == OperatorCode::Equal {
        ctx.diag.warn(
            "代入演算子に\"==\"が使われています",
            pos.clone(),
            WarningLevel::Info,
        );
        op = OperatorCode::Assignment;
    }

    let lhs_expr = {
        let mut pctx = ParseContext {
            config: ctx.config,
            constant: ctx.constant,
            idents: ctx.idents,
            diag: ctx.diag,
            allow_private_vars: ctx.private_var_defs,
            position: pos.clone(),
        };
        parse_assignment_dest(&mut lhs_wc, &mut pctx)?
    };
    let lhs = expect_writable_var(lhs_expr, true, None, "代入文の左辺", ctx)?;

    if op == OperatorCode::Assignment && lhs.value_type == ValueType::Str && !ctx.config.system_ignore_string_set {
        // C# `SkipHalfSpace`: a string assignment skips only half-width spaces, so
        // `RESULTS = 　` keeps its full-width space (SinEraTenseiP blank map tiles).
        while st.current() == ' ' {
            st.shift_next();
        }
    } else {
        LexicalAnalyzer::skip_white_space(&mut st, &opts);
    }

    if matches!(op, OperatorCode::Increment | OperatorCode::Decrement) {
        if lhs.value_type != ValueType::Int {
            return Err(EmueraError::code(format!(
                "文字列型変数{}に演算子\"{}\"は使用できません",
                lhs.name(),
                op.as_str()
            )));
        }
        if lhs.is_no_arg && (lhs.dimensions > 1 || lhs.is_chara) {
            return Err(EmueraError::code(format!(
                "配列変数{}の引数が省略されています",
                lhs.name()
            )));
        }
        if !st.eos() && st.current() != ';' {
            return Err(EmueraError::code("後置演算子の後に余分な文字があります"));
        }
        return Ok(InstructionArg::Set(Box::new(SetArg {
            lhs,
            op,
            rhs: Box::new([]),
            raw_str: None,
            is_array_set: false,
        })));
    }

    if op == OperatorCode::AssignmentStr {
        if lhs.value_type != ValueType::Str {
            return Err(EmueraError::code("整数型の代入に演算子'=は使用できません"));
        }
        let mut rhs_wc = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::NONE,
            &opts,
            ctx.idents,
            Some((ctx.diag, pos.as_ref())),
        )?;
        let raw_rhs = parse_assignment_src(&mut rhs_wc, ctx)?;
        let mut rhs = Vec::with_capacity(raw_rhs.len());
        for e in raw_rhs {
            if e.value_type() != ValueType::Str {
                return Err(EmueraError::code("文字列変数に数値型は代入できません"));
            }
            rhs.push(e);
        }
        let is_array_set = rhs.len() > 1;
        if !is_array_set && lhs.is_no_arg && (lhs.dimensions > 1 || lhs.is_chara) {
            return Err(EmueraError::code(format!(
                "配列変数{}の引数が省略されています",
                lhs.name()
            )));
        }
        if is_array_set && lhs.dimensions == 0 {
            return Err(EmueraError::code(format!(
                "配列でない変数{}に複数値を代入しようとしました",
                lhs.name()
            )));
        }
        return Ok(InstructionArg::Set(Box::new(SetArg {
            lhs,
            op,
            rhs: rhs.into_boxed_slice(),
            raw_str: None,
            is_array_set,
        })));
    }

    if op == OperatorCode::Assignment && lhs.value_type == ValueType::Str && !ctx.config.system_ignore_string_set {
        if lhs.is_no_arg && (lhs.dimensions > 1 || lhs.is_chara) {
            return Err(EmueraError::code(format!(
                "配列変数{}の引数が省略されています",
                lhs.name()
            )));
        }
        let sf = parse_form_str_stream_inner(&mut st, FormStrEndWith::EoL, true, ctx, debug_mode)?;
        return Ok(InstructionArg::Set(Box::new(SetArg {
            lhs,
            op,
            rhs: Box::new([]),
            raw_str: Some(sf),
            is_array_set: false,
        })));
    }

    // Standard `=` (int, or str with SystemIgnoreStringSet=true) or compound assignment (`+=`, `-=`, etc.)
    if op == OperatorCode::Assignment {
        let mut rhs_wc = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::NONE,
            &opts,
            ctx.idents,
            Some((ctx.diag, pos.as_ref())),
        )?;
        let raw_rhs = parse_assignment_src(&mut rhs_wc, ctx)?;
        let mut rhs = Vec::with_capacity(raw_rhs.len());
        for e in raw_rhs {
            if e.value_type() != lhs.value_type {
                return Err(EmueraError::code(if lhs.value_type == ValueType::Int {
                    "数値型変数に文字列は代入できません"
                } else {
                    "文字列変数に数値型は代入できません"
                }));
            }
            rhs.push(e);
        }
        let is_array_set = rhs.len() > 1;
        if !is_array_set && lhs.is_no_arg && (lhs.dimensions > 1 || lhs.is_chara) {
            return Err(EmueraError::code(format!(
                "配列変数{}の引数が省略されています",
                lhs.name()
            )));
        }
        if is_array_set && lhs.dimensions == 0 {
            return Err(EmueraError::code(format!(
                "配列でない変数{}に複数値を代入しようとしました",
                lhs.name()
            )));
        }
        return Ok(InstructionArg::Set(Box::new(SetArg {
            lhs,
            op,
            rhs: rhs.into_boxed_slice(),
            raw_str: None,
            is_array_set,
        })));
    }

    // Compound assignment (`+=`, `-=`, etc.)
    if lhs.value_type == ValueType::Str && !matches!(op, OperatorCode::Plus | OperatorCode::Mult) {
        return Err(EmueraError::code("代入式に使用できない演算子が使われました"));
    }
    if lhs.is_no_arg && (lhs.dimensions > 1 || lhs.is_chara) {
        return Err(EmueraError::code(format!(
            "配列変数{}の引数が省略されています",
            lhs.name()
        )));
    }
    let mut rhs_wc = LexicalAnalyzer::analyse(
        &mut st,
        LexEndWith::EoL,
        LexAnalyzeFlag::NONE,
        &opts,
        ctx.idents,
        Some((ctx.diag, pos.as_ref())),
    )?;
    let mut srcs = parse_assignment_src(&mut rhs_wc, ctx)?;
    if srcs.len() != 1 {
        return Err(EmueraError::code(if lhs.value_type == ValueType::Int {
            "複合代入演算では右辺に複数の値を含めることはできません"
        } else {
            "代入文の右辺に余分な','があります"
        }));
    }
    let expr = srcs.pop().expect("one source");
    if lhs.value_type == ValueType::Int && expr.value_type() != ValueType::Int {
        return Err(EmueraError::code("数値型変数に文字列は代入できません"));
    }
    let valid = match (lhs.value_type, op) {
        (ValueType::Str, OperatorCode::Mult) => expr.value_type() == ValueType::Int,
        (ValueType::Str, _) => expr.value_type() == ValueType::Str,
        _ => true,
    };
    if !valid {
        return Err(crate::parser::binary_type_error(op, lhs.value_type, expr.value_type()));
    }
    let rhs_folded = restructure(expr, ctx)?;
    Ok(InstructionArg::Set(Box::new(SetArg {
        lhs,
        op,
        rhs: Box::new([rhs_folded]),
        raw_str: None,
        is_array_set: false,
    })))
}

/// Trailing spaces/tabs after a formatted function/label name are never part of the name.
pub(super) fn trim_form_name_end(sf: &mut StrFormExpr) {
    if let Some(last) = sf.literals.last_mut() {
        *last = last.trim_end_matches([' ', '\t']).into();
    }
}
