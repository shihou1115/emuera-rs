use crate::ast::{Expr, StrFormExpr, StrFormPart, VariableRef};
use crate::eval::restructure;
use crate::parser::{
    ArgsEndWith, ParseContext, TermEndWith, parse_arguments, parse_expression,
    parse_str_form_word,
};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, FormStrEndWith, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer,
    PositionRef, StringStream, WarningLevel, WordCollection,
};

pub(super) fn lex_opts(ctx: &EvalContext<'_>, debug_mode: bool) -> LexOptions {
    LexOptions {
        system_allow_full_space: ctx.config.system_allow_full_space,
        system_ignore_triple_symbol: ctx.config.system_ignore_triple_symbol,
        debug_mode,
        use_macro: ctx.idents.use_macro(),
        has_rename_dic: false,
    }
}

// GETBIT (x), (y) is a statement with two grouped arguments. Commas
// inside calls (or string literals) do not separate statement arguments.
pub(super) fn has_top_level_comma(words: &WordCollection) -> bool {
    let mut depth = 0i32;
    for entry in &words.collection {
        match entry.word.word_type() {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn analyse_eol(
    input: &str,
    flags: LexAnalyzeFlag,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<WordCollection, EmueraError> {
    let mut st = StringStream::new(input);
    let opts = lex_opts(ctx, debug_mode);
    let pos = ctx.position.map(PositionRef::to_owned);
    LexicalAnalyzer::analyse(
        &mut st,
        LexEndWith::EoL,
        flags,
        &opts,
        ctx.idents,
        Some((ctx.diag, pos.as_ref())),
    )
}

pub(super) fn fold_var_indices(var: &mut VariableRef, ctx: &mut EvalContext<'_>) -> Result<(), EmueraError> {
    for arg in &mut var.args {
        let taken = std::mem::replace(arg, Expr::Null);
        *arg = restructure(taken, ctx)?;
    }
    Ok(())
}

pub(super) fn expect_var(expr: Expr, what: &str) -> Result<VariableRef, EmueraError> {
    match expr {
        Expr::Var(v) => Ok(*v),
        _ if what == ASSIGN_DEST => Err(EmueraError::code("代入文の左辺に変数以外を指定することはできません")),
        _ => Err(EmueraError::code(format!("{what}は変数でなければなりません"))),
    }
}

pub(super) const ASSIGN_DEST: &str = "代入文の左辺";

/// C# SP_SET_ArgumentBuilder right-hand side: an argument list whose first value must exist and
/// whose later values cannot be omitted.
pub(super) fn parse_assignment_src(wc: &mut WordCollection, ctx: &mut EvalContext<'_>) -> Result<Vec<Expr>, EmueraError> {
    let src = parse_and_fold_args(wc, ArgsEndWith::EoL, true, ctx)?;
    if src.first().is_none_or(Option::is_none) {
        return Err(EmueraError::code("代入文の右辺の読み取りに失敗しました"));
    }
    src.into_iter()
        .map(|e| e.ok_or_else(|| EmueraError::code("代入式の右辺の値は省略できません")))
        .collect()
}

/// C# SP_SET_ArgumentBuilder: the destination is read as an argument list.
pub(super) fn parse_assignment_dest(wc: &mut WordCollection, pctx: &mut ParseContext<'_>) -> Result<Expr, EmueraError> {
    let mut dest = parse_arguments(wc, ArgsEndWith::EoL, false, pctx)?;
    if dest.first().is_none_or(Option::is_none) {
        return Err(EmueraError::code("代入文の左辺の読み取りに失敗しました"));
    }
    if dest.len() != 1 {
        return Err(EmueraError::code("代入文の左辺に余分な','があります"));
    }
    Ok(dest.pop().flatten().expect("checked above"))
}

pub(super) fn expect_writable_var(
    expr: Expr,
    allow_whole_array: bool,
    expected_type: Option<ValueType>,
    what: &str,
    ctx: &mut EvalContext<'_>,
) -> Result<VariableRef, EmueraError> {
    let mut var = expect_var(expr, what)?;
    // C# getChangeableVariable は IsConst (__UNCHANGEABLE__) しか見ない。
    // __CALC__ だが __UNCHANGEABLE__ でない WINDOW_TITLE は代入可能 (VariableCode.cs: 「変更可能」)。
    if what == ASSIGN_DEST
        && (var.is_const || (var.is_calc && var.var_code() != Some(emuera_data::VariableCode::WINDOW_TITLE)))
    {
        return Err(EmueraError::code("代入文の左辺に変更できない変数を指定することはできません"));
    }
    if var.is_calc && var.var_code() != Some(emuera_data::VariableCode::WINDOW_TITLE) {
        return Err(EmueraError::code(format!(
            "疑似変数{}は変更できません",
            var.name()
        )));
    }
    if var.is_const {
        return Err(EmueraError::code(format!(
            "定数{}は変更できません",
            var.name()
        )));
    }
    if !allow_whole_array && var.is_no_arg && (var.dimensions > 1 || var.is_chara) {
        return Err(EmueraError::code(format!(
            "配列変数{}の引数が省略されています",
            var.name()
        )));
    }
    if let Some(ty) = expected_type
        && var.value_type != ty
    {
        return Err(EmueraError::code(format!(
            "変数{}の型が一致しません",
            var.name()
        )));
    }
    fold_var_indices(&mut var, ctx)?;
    Ok(var)
}

pub(super) fn parse_and_fold_args(
    wc: &mut WordCollection,
    end_with: ArgsEndWith,
    allow_null: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<Vec<Option<Expr>>, EmueraError> {
    let args = {
        let mut pctx = ParseContext {
            config: ctx.config,
            constant: ctx.constant,
            idents: ctx.idents,
            diag: ctx.diag,
            allow_private_vars: ctx.private_var_defs,
            position: ctx.position.map(PositionRef::to_owned),
        };
        // `is_define` in `parse_arguments` must always be `false` here; `allow_null`
        // governs whether omitted `, ,` slots are permitted.
        parse_arguments(wc, end_with, false, &mut pctx)?
    };
    let mut out = Vec::with_capacity(args.len());
    for (idx, opt) in args.into_iter().enumerate() {
        match opt {
            Some(Expr::Var(mut v)) => {
                fold_var_indices(&mut v, ctx)?;
                out.push(Some(Expr::Var(v)));
            }
            Some(e) => out.push(Some(restructure(e, ctx)?)),
            None => {
                if !allow_null {
                    return Err(EmueraError::code(format!(
                        "第{}引数を認識できません",
                        idx + 1
                    )));
                }
                out.push(None);
            }
        }
    }
    Ok(out)
}

pub(super) fn parse_single_int(
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<Expr, EmueraError> {
    parse_int_expression_arg(raw_arg, ctx, debug_mode)?
        .ok_or_else(|| EmueraError::code("引数が指定されていません"))
}

pub(super) fn parse_opt_int(
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<Option<Expr>, EmueraError> {
    parse_int_expression_arg(raw_arg, ctx, debug_mode)
}

/// C# `INT_EXPRESSION_ArgumentBuilder`: `popTerms` (= `ReduceArguments(wc, EoL)`) + `checkArgumentType`.
///
/// - 引数はカンマ区切りで解釈されるため、末尾カンマ (`SIF A && B,`) は黙って無視される。
/// - 2 個以上の引数は警告レベル 1「引数が多すぎます」を出し、第 1 引数だけを使う。
/// - 第 1 引数が省略 (`, X`) なら「第1引数を認識できません」、数値以外なら「第1引数の型が正しくありません」。
pub(super) fn parse_int_expression_arg(
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<Option<Expr>, EmueraError> {
    let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
    if wc.eol() {
        return Ok(None);
    }
    let args = {
        let mut pctx = ParseContext {
            config: ctx.config,
            constant: ctx.constant,
            idents: ctx.idents,
            diag: ctx.diag,
            allow_private_vars: ctx.private_var_defs,
            position: ctx.position.map(PositionRef::to_owned),
        };
        parse_arguments(&mut wc, ArgsEndWith::EoL, false, &mut pctx)?
    };
    if args.len() > 1 {
        ctx.diag.warn("引数が多すぎます", ctx.position.map(PositionRef::to_owned), WarningLevel::Warn);
    }
    let Some(first) = args.into_iter().next() else {
        return Ok(None);
    };
    let expr = first.ok_or_else(|| EmueraError::code("第1引数を認識できません"))?;
    if expr.value_type() != ValueType::Int {
        return Err(EmueraError::code("第1引数の型が正しくありません"));
    }
    Ok(Some(restructure(expr, ctx)?))
}

pub(super) fn parse_single_str(
    raw_arg: &str,
    nullable: bool,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<Option<Expr>, EmueraError> {
    let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
    if wc.eol() {
        if nullable {
            return Ok(None);
        }
        return Err(EmueraError::code("引数が足りません"));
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
            .ok_or_else(|| EmueraError::code("文字列引数が指定されていません"))?
    };
    if !wc.eol() {
        return Err(EmueraError::code("余分な引数が指定されています"));
    }
    if expr.value_type() != ValueType::Str {
        return Err(EmueraError::code("第1引数の型が正しくありません"));
    }
    Ok(Some(restructure(expr, ctx)?))
}

pub(super) fn parse_form_str_stream(
    st: &mut StringStream,
    end_with: FormStrEndWith,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<StrFormExpr, EmueraError> {
    parse_form_str_stream_inner(st, end_with, false, ctx, debug_mode)
}

pub(super) fn parse_form_str_stream_inner(
    st: &mut StringStream,
    end_with: FormStrEndWith,
    trim: bool,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<StrFormExpr, EmueraError> {
    let opts = lex_opts(ctx, debug_mode);
    let pos = ctx.position.map(PositionRef::to_owned);
    let word = LexicalAnalyzer::analyse_formatted_string(
        st,
        end_with,
        trim,
        &opts,
        ctx.idents,
        Some((ctx.diag, pos.as_ref())),
    )?;
    let sf = {
        let mut pctx = ParseContext {
            config: ctx.config,
            constant: ctx.constant,
            idents: ctx.idents,
            diag: ctx.diag,
            allow_private_vars: ctx.private_var_defs,
            position: pos,
        };
        parse_str_form_word(&word, &mut pctx)?
    };
    fold_str_form(sf, ctx)
}

// Prefer script expressions for quoted strings, variables and numeric arguments.
pub(super) fn parse_form_or_expr(
    st: &mut StringStream,
    string_only: bool,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<Option<Expr>, EmueraError> {
    let opts = lex_opts(ctx, debug_mode);
    LexicalAnalyzer::skip_white_space(st, &opts);
    if st.eos() || matches!(st.current(), ',' | ';') {
        return Ok(None);
    }
    let start = st.position();
    let quoted = st.current() == '"' || st.current_equal_to("@\"");
    let expression = (|| {
        let mut words = LexicalAnalyzer::analyse(
            st, LexEndWith::Comma, LexAnalyzeFlag::NONE, &opts, ctx.idents, None,
        )?;
        let expr = {
            let mut pctx = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: ctx.private_var_defs,
                position: ctx.position.map(PositionRef::to_owned),
            };
            parse_expression(&mut words, TermEndWith::EOL, &mut pctx)?
        };
        match expr {
            Some(expr) if words.eol() && (!string_only || expr.value_type() == ValueType::Str) => {
                Ok(expr)
            }
            _ => Err(EmueraError::code("Invalid argument expression")),
        }
    })();
    match expression {
        Ok(expr) => return Ok(Some(restructure(expr, ctx)?)),
        Err(err) if quoted => return Err(err),
        Err(_) => st.set_position(start),
    }
    let form = parse_form_str_stream(st, FormStrEndWith::Comma, ctx, debug_mode)?;
    Ok(Some(Expr::StrForm(Box::new(form))))
}

pub(super) fn fold_str_form(mut sf: StrFormExpr, ctx: &mut EvalContext<'_>) -> Result<StrFormExpr, EmueraError> {
    for part in &mut sf.parts {
        match part {
            StrFormPart::IntExpr { expr, width, .. } => {
                let taken = std::mem::replace(&mut **expr, Expr::Null);
                **expr = restructure(taken, ctx)?;
                if let Some(w) = width {
                    let wt = std::mem::replace(&mut **w, Expr::Null);
                    **w = restructure(wt, ctx)?;
                }
            }
            StrFormPart::StrExpr { expr, width, .. } => {
                let taken = std::mem::replace(&mut **expr, Expr::Null);
                **expr = restructure(taken, ctx)?;
                if let Some(w) = width {
                    let wt = std::mem::replace(&mut **w, Expr::Null);
                    **w = restructure(wt, ctx)?;
                }
            }
            StrFormPart::Ternary { cond, left, right } => {
                let taken = std::mem::replace(&mut **cond, Expr::Null);
                **cond = restructure(taken, ctx)?;
                let empty = StrFormExpr {
                    literals: Box::new([]),
                    parts: Box::new([]),
                };
                let l = std::mem::replace(left, empty.clone());
                *left = fold_str_form(l, ctx)?;
                let r = std::mem::replace(right, empty);
                *right = fold_str_form(r, ctx)?;
            }
            StrFormPart::TripleSymbol(_) => {}
        }
    }
    Ok(sf)
}

pub(super) fn require_arg_at(args: &[Option<Expr>], idx: usize, name: &str) -> Result<Expr, EmueraError> {
    args.get(idx)
        .and_then(|a| a.as_ref())
        .cloned()
        .ok_or_else(|| {
            if idx < args.len() {
                EmueraError::code(format!("{name}命令:第{}引数を認識できません", idx + 1))
            } else {
                EmueraError::code(format!("{name}命令:引数が足りません"))
            }
        })
}

pub(super) fn require_int_at(args: &[Option<Expr>], idx: usize, name: &str) -> Result<Expr, EmueraError> {
    let expr = require_arg_at(args, idx, name)?;
    if expr.value_type() != ValueType::Int {
        return Err(EmueraError::code(format!(
            "{name}命令:第{}引数の型が正しくありません",
            idx + 1
        )));
    }
    Ok(expr)
}

pub(super) fn require_str_at(args: &[Option<Expr>], idx: usize, name: &str) -> Result<Expr, EmueraError> {
    let expr = require_arg_at(args, idx, name)?;
    if expr.value_type() != ValueType::Str {
        return Err(EmueraError::code(format!(
            "{name}命令:第{}引数の型が正しくありません",
            idx + 1
        )));
    }
    Ok(expr)
}

pub(super) fn opt_int_at(
    args: &[Option<Expr>],
    idx: usize,
    name: &str,
) -> Result<Option<Expr>, EmueraError> {
    match args.get(idx).and_then(|a| a.as_ref()) {
        Some(e) => {
            if e.value_type() != ValueType::Int {
                return Err(EmueraError::code(format!(
                    "{name}命令:第{}引数の型が正しくありません",
                    idx + 1
                )));
            }
            Ok(Some(e.clone()))
        }
        None => Ok(None),
    }
}

pub(super) fn opt_str_at(
    args: &[Option<Expr>],
    idx: usize,
    name: &str,
) -> Result<Option<Expr>, EmueraError> {
    match args.get(idx).and_then(|a| a.as_ref()) {
        Some(e) => {
            if e.value_type() != ValueType::Str {
                return Err(EmueraError::code(format!(
                    "{name}命令:第{}引数の型が正しくありません",
                    idx + 1
                )));
            }
            Ok(Some(e.clone()))
        }
        None => Ok(None),
    }
}

/// C# `checkArgumentType` arity rule for builders without `argAny`: extra arguments are a
/// level-1 warning and are ignored (never evaluated); too few is an error.
pub(super) fn check_arg_count(
    args: &mut Vec<Option<Expr>>,
    min: usize,
    max: usize,
    name: &str,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    check_len_range(args, min, usize::MAX, name)?;
    if args.len() > max {
        ctx.diag.warn(
            format!("{name}命令:引数が多すぎます"),
            ctx.position.map(PositionRef::to_owned),
            WarningLevel::Warn,
        );
        args.truncate(max);
    }
    Ok(())
}

pub(super) fn check_len_range(args: &[Option<Expr>], min: usize, max: usize, name: &str) -> Result<(), EmueraError> {
    if args.len() < min {
        return Err(EmueraError::code(format!("{name}の引数が不足しています")));
    }
    if args.len() > max {
        return Err(EmueraError::code(format!("{name}の引数が多すぎます")));
    }
    Ok(())
}
