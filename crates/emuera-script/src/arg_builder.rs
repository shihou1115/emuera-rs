use crate::argument::{
    ArrayCopyArg, ArrayRemoveArg, ArrayShiftArg, ArraySortArg, BarArg, BgImageArg, BitOpArg,
    CVarSetArg, CallArg, DtColumnOptionsArg, ForArg, HtmlPrintArg, HtmlTagSplitArg, InputArg,
    InstructionArg, LlmHistoryAddArg, LlmHistoryClearArg, LlmHistoryPopArg, LlmMemAddArg,
    LlmMemSearchArg, LlmRequestArg, MatchAllArg, PowerArg, PrintButtonArg, PrintImgArg,
    PrintVItem, RefArg, RefSource, SaveCharaArg, SaveDataArg, SaveVarArg, SetArg, SortCharaArg,
    SortOrder, SplitArg, StrOptIntArg, SwapArg, TInputArg, TWaitArg, TextAlignment, TimesArg,
    TooltipColorArg, VarSetArg, match_ref_type,
};
use crate::ast::{ErdStrArgExpr, Expr, StrFormExpr, StrFormPart, VarTarget, VariableRef};
use crate::eval::restructure;
use crate::instruction::{ArgKind, FunctionCode};
use crate::parser::{
    ArgsEndWith, ParseContext, TermEndWith, parse_arguments, parse_case_expressions,
    parse_expression, parse_str_form_word,
};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, FormStrEndWith, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer,
    OperatorCode, PositionRef, StringStream, WarningLevel, Word, WordCollection,
};

fn lex_opts(ctx: &EvalContext<'_>, debug_mode: bool) -> LexOptions {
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
fn has_top_level_comma(words: &WordCollection) -> bool {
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

fn analyse_eol(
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

fn fold_var_indices(var: &mut VariableRef, ctx: &mut EvalContext<'_>) -> Result<(), EmueraError> {
    for arg in &mut var.args {
        let taken = std::mem::replace(arg, Expr::Null);
        *arg = restructure(taken, ctx)?;
    }
    Ok(())
}

fn expect_var(expr: Expr, what: &str) -> Result<VariableRef, EmueraError> {
    match expr {
        Expr::Var(v) => Ok(*v),
        _ if what == ASSIGN_DEST => Err(EmueraError::code("代入文の左辺に変数以外を指定することはできません")),
        _ => Err(EmueraError::code(format!("{what}は変数でなければなりません"))),
    }
}

const ASSIGN_DEST: &str = "代入文の左辺";

/// C# SP_SET_ArgumentBuilder right-hand side: an argument list whose first value must exist and
/// whose later values cannot be omitted.
fn parse_assignment_src(wc: &mut WordCollection, ctx: &mut EvalContext<'_>) -> Result<Vec<Expr>, EmueraError> {
    let src = parse_and_fold_args(wc, ArgsEndWith::EoL, true, ctx)?;
    if src.first().is_none_or(Option::is_none) {
        return Err(EmueraError::code("代入文の右辺の読み取りに失敗しました"));
    }
    src.into_iter()
        .map(|e| e.ok_or_else(|| EmueraError::code("代入式の右辺の値は省略できません")))
        .collect()
}

/// C# SP_SET_ArgumentBuilder: the destination is read as an argument list.
fn parse_assignment_dest(wc: &mut WordCollection, pctx: &mut ParseContext<'_>) -> Result<Expr, EmueraError> {
    let mut dest = parse_arguments(wc, ArgsEndWith::EoL, false, pctx)?;
    if dest.first().is_none_or(Option::is_none) {
        return Err(EmueraError::code("代入文の左辺の読み取りに失敗しました"));
    }
    if dest.len() != 1 {
        return Err(EmueraError::code("代入文の左辺に余分な','があります"));
    }
    Ok(dest.pop().flatten().expect("checked above"))
}

fn expect_writable_var(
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

fn parse_and_fold_args(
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

fn parse_single_int(
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<Expr, EmueraError> {
    parse_int_expression_arg(raw_arg, ctx, debug_mode)?
        .ok_or_else(|| EmueraError::code("引数が指定されていません"))
}

fn parse_opt_int(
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
fn parse_int_expression_arg(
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

fn parse_single_str(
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

fn parse_form_str_stream(
    st: &mut StringStream,
    end_with: FormStrEndWith,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<StrFormExpr, EmueraError> {
    parse_form_str_stream_inner(st, end_with, false, ctx, debug_mode)
}

fn parse_form_str_stream_inner(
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
fn parse_form_or_expr(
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

fn fold_str_form(mut sf: StrFormExpr, ctx: &mut EvalContext<'_>) -> Result<StrFormExpr, EmueraError> {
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

fn require_arg_at(args: &[Option<Expr>], idx: usize, name: &str) -> Result<Expr, EmueraError> {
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

fn require_int_at(args: &[Option<Expr>], idx: usize, name: &str) -> Result<Expr, EmueraError> {
    let expr = require_arg_at(args, idx, name)?;
    if expr.value_type() != ValueType::Int {
        return Err(EmueraError::code(format!(
            "{name}命令:第{}引数の型が正しくありません",
            idx + 1
        )));
    }
    Ok(expr)
}

fn require_str_at(args: &[Option<Expr>], idx: usize, name: &str) -> Result<Expr, EmueraError> {
    let expr = require_arg_at(args, idx, name)?;
    if expr.value_type() != ValueType::Str {
        return Err(EmueraError::code(format!(
            "{name}命令:第{}引数の型が正しくありません",
            idx + 1
        )));
    }
    Ok(expr)
}

fn opt_int_at(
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

fn opt_str_at(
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
fn check_arg_count(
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

fn check_len_range(args: &[Option<Expr>], min: usize, max: usize, name: &str) -> Result<(), EmueraError> {
    if args.len() < min {
        return Err(EmueraError::code(format!("{name}の引数が不足しています")));
    }
    if args.len() > max {
        return Err(EmueraError::code(format!("{name}の引数が多すぎます")));
    }
    Ok(())
}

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
        ArgKind::SpReturn => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::Return(Box::new([])));
            }
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            let mut out = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                out.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::Return(out.into_boxed_slice()))
        }
        ArgKind::SpReturnForm => {
            if raw_arg.is_empty() {
                return Ok(InstructionArg::ReturnForm(Box::new([])));
            }
            let mut st = StringStream::new(raw_arg);
            let mut forms = Vec::new();
            loop {
                let sf = parse_form_str_stream(&mut st, FormStrEndWith::Comma, ctx, debug_mode)?;
                forms.push(sf);
                if st.current() == ',' {
                    st.shift_next();
                    continue;
                }
                break;
            }
            Ok(InstructionArg::ReturnForm(forms.into_boxed_slice()))
        }
        ArgKind::SpReturnF => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::ReturnF(None));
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
                    .ok_or_else(|| EmueraError::code("RETURNFの引数が不正です"))?
            };
            if !wc.eol() {
                return Err(EmueraError::code("RETURNFに余分な引数があります"));
            }
            let expr = match expr {
                Expr::Var(mut v) => {
                    fold_var_indices(&mut v, ctx)?;
                    Expr::Var(v)
                }
                other => restructure(other, ctx)?,
            };
            Ok(InstructionArg::ReturnF(Some(expr)))
        }
        ArgKind::SpCall | ArgKind::SpJump | ArgKind::SpCallF => {
            parse_call_like_arg(raw_arg, false, false, ctx, debug_mode)
        }
        ArgKind::SpCallForm | ArgKind::SpJumpForm | ArgKind::SpCallFormF | ArgKind::SpFunc => {
            parse_call_like_arg(raw_arg, true, code == FunctionCode::FUNC, ctx, debug_mode)
        }
        ArgKind::SpGoto => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let id = read_target_ident(&mut st, &opts);
            if id.is_empty() {
                return Err(EmueraError::code(format!(
                    "{fn_name}にジャンプ先ラベル名が指定されていません"
                )));
            }
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code(format!(
                    "{fn_name}の後に余分な文字があります"
                )));
            }
            Ok(InstructionArg::Goto {
                label: Box::new(Expr::Str(id.into_boxed_str())),
                is_form: false,
            })
        }
        ArgKind::SpGotoForm => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let sf = parse_form_str_stream(
                &mut st,
                FormStrEndWith::LeftParenthesisBracketCommaSemicolon,
                ctx,
                debug_mode,
            )?;
            let mut sf = sf;
            trim_form_name_end(&mut sf);
            if sf.literals.iter().all(|s| s.is_empty()) && sf.parts.is_empty() {
                return Err(EmueraError::code(format!(
                    "{fn_name}にジャンプ先ラベルが指定されていません"
                )));
            }
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code(format!(
                    "{fn_name}の後に不正な文字があります"
                )));
            }
            Ok(InstructionArg::Goto {
                label: Box::new(Expr::StrForm(Box::new(sf))),
                is_form: true,
            })
        }
        ArgKind::SpCallEvent => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let id = read_target_ident(&mut st, &opts);
            if id.is_empty() {
                return Err(EmueraError::code("CALLEVENTにイベント名が指定されていません"));
            }
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code("CALLEVENTの後に余分な文字があります"));
            }
            Ok(InstructionArg::CallEvent {
                sub_name: id.into_boxed_str(),
            })
        }
        ArgKind::SpInput => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_len_range(&args, 0, 3, fn_name)?;
            Ok(InstructionArg::Input(Box::new(InputArg {
                default_val: opt_int_at(&args, 0, fn_name)?,
                mouse: opt_int_at(&args, 1, fn_name)?,
                can_skip: opt_int_at(&args, 2, fn_name)?,
                is_str: false,
            })))
        }
        ArgKind::SpInputS => {
            let mut st = StringStream::new(raw_arg.trim());
            let default_val = parse_form_or_expr(&mut st, true, ctx, debug_mode)?;
            let mut args = Vec::new();
            if st.current() == ',' {
                st.shift_next();
                let mut wc = analyse_eol(
                    &st.substring_from_current(), LexAnalyzeFlag::NONE, ctx, debug_mode,
                )?;
                args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
                check_len_range(&args, 0, 2, fn_name)?;
            }
            Ok(InstructionArg::Input(Box::new(InputArg {
                default_val,
                mouse: opt_int_at(&args, 0, fn_name)?,
                can_skip: opt_int_at(&args, 1, fn_name)?,
                is_str: true,
            })))
        }
        ArgKind::SpSetBgImage | ArgKind::SpRemoveBgImage => {
            let max_args = if code.arg_kind() == ArgKind::SpSetBgImage { 3 } else { 1 };
            let mut st = StringStream::new(raw_arg.trim());
            let mut args = Vec::new();
            loop {
                let arg = parse_form_or_expr(&mut st, false, ctx, debug_mode)?;
                args.push(arg);
                check_len_range(&args, 1, max_args, fn_name)?;
                if st.current() != ',' {
                    break;
                }
                st.shift_next();
            }
            let mut args = args.into_iter();
            let sprite = args.next().flatten()
                .ok_or_else(|| EmueraError::code(format!("{fn_name} requires a sprite")))?;
            Ok(InstructionArg::BgImage(Box::new(BgImageArg {
                sprite,
                depth: args.next().flatten(),
                opacity: args.next().flatten(),
            })))
        }
        ArgKind::SpTInput => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_len_range(&args, 2, 6, fn_name)?;
            let timeout = require_int_at(&args, 0, fn_name)?;
            let default_val = require_int_at(&args, 1, fn_name)?;
            let disp_time = opt_int_at(&args, 2, fn_name)?.unwrap_or(Expr::Int(1));
            let timeout_msg = opt_str_at(&args, 3, fn_name)?;
            Ok(InstructionArg::TInput(Box::new(TInputArg {
                timeout,
                default_val,
                disp_time,
                timeout_msg,
                mouse: opt_int_at(&args, 4, fn_name)?,
                can_skip: opt_int_at(&args, 5, fn_name)?,
                is_str: false,
            })))
        }
        ArgKind::SpTInputS => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_len_range(&args, 2, 6, fn_name)?;
            let timeout = require_int_at(&args, 0, fn_name)?;
            let default_val = require_str_at(&args, 1, fn_name)?;
            let disp_time = opt_int_at(&args, 2, fn_name)?.unwrap_or(Expr::Int(1));
            let timeout_msg = opt_str_at(&args, 3, fn_name)?;
            Ok(InstructionArg::TInput(Box::new(TInputArg {
                timeout,
                default_val,
                disp_time,
                timeout_msg,
                mouse: opt_int_at(&args, 4, fn_name)?,
                can_skip: opt_int_at(&args, 5, fn_name)?,
                is_str: true,
            })))
        }
        ArgKind::SpTWait => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            Ok(InstructionArg::TWait(Box::new(TWaitArg {
                time: require_int_at(&args, 0, fn_name)?,
                force: require_int_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpSaveData => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 2, 2, fn_name, ctx)?;
            Ok(InstructionArg::SaveData(Box::new(SaveDataArg {
                slot: require_int_at(&args, 0, fn_name)?,
                desc: require_str_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpSaveChara => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 3, usize::MAX, fn_name)?;
            let filename = require_str_at(&args, 0, fn_name)?;
            let desc = require_str_at(&args, 1, fn_name)?;
            let mut charas = Vec::with_capacity(args.len() - 2);
            for i in 2..args.len() {
                charas.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::SaveChara(Box::new(SaveCharaArg {
                filename,
                desc,
                charas: charas.into_boxed_slice(),
            })))
        }
        ArgKind::SpSaveVar => {
            // C# SP_SAVEVAR_ArgumentBuilder: checkArgumentType (string, string, any...) and then
            // getChangeableVariable plus the save-specific variable checks.
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            if args.len() < 3 {
                return Err(EmueraError::code("引数が足りません"));
            }
            for (i, arg) in args.iter().enumerate() {
                let Some(e) = arg else {
                    return Err(EmueraError::code(format!("第{}引数を認識できません", i + 1)));
                };
                if i < 2 && e.value_type() != ValueType::Str {
                    return Err(EmueraError::code(format!("第{}引数の型が正しくありません", i + 1)));
                }
            }
            let filename = require_str_at(&args, 0, fn_name)?;
            let desc = require_str_at(&args, 1, fn_name)?;
            let mut vars: Vec<VariableRef> = Vec::with_capacity(args.len() - 2);
            for (i, arg) in args.into_iter().enumerate().skip(2) {
                let n = i + 1;
                let var = match arg.expect("checked above") {
                    // A `#DIM CONST` reference folds to its value, so C# sees no variable.
                    Expr::Var(v) if !(v.is_const && !v.is_calc) => *v,
                    _ => return Err(EmueraError::code(format!("第{n}引数に変数以外を指定することはできません"))),
                };
                let message = if var.is_const {
                    format!("第{n}引数に変更できない変数を指定することはできません")
                } else if var.is_chara {
                    format!("キャラクタ変数{}はセーブできません(キャラクタ変数のSAVEにはSAVECHARAを使用します)", var.name())
                } else if matches!(var.target, VarTarget::UserPrivate { .. }) {
                    format!("プライベート変数{}はセーブできません", var.name())
                } else if var.var_code().is_some_and(|c| c.is_local()) {
                    format!("ローカル変数{}はセーブできません", var.name())
                } else if var.is_calc {
                    "疑似変数はセーブできません".to_owned()
                } else if var.is_ref {
                    "参照型変数はセーブできません".to_owned()
                } else {
                    vars.push(var);
                    continue;
                };
                return Err(EmueraError::code(format!("{fn_name}命令:{message}")));
            }
            for (i, a) in vars.iter().enumerate() {
                if vars[i + 1..].iter().any(|b| b.target == a.target) {
                    ctx.diag.warn(
                        format!("{fn_name}命令:変数{}を二度以上保存しようとしています", a.name()),
                        ctx.position.map(PositionRef::to_owned),
                        WarningLevel::Warn,
                    );
                    return Err(EmueraError::code("命令の引数解析中に特定できないエラーが発生"));
                }
            }
            Ok(InstructionArg::SaveVar(Box::new(SaveVarArg {
                filename,
                desc,
                vars: vars.into_boxed_slice(),
            })))
        }
        ArgKind::SpRef => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            let dst = expect_var(require_arg_at(&args, 0, fn_name)?, "REFの第1引数")?;
            if !dst.is_ref {
                return Err(EmueraError::code(format!(
                    "REFの第1引数{}は参照型変数(REF)でなければなりません",
                    dst.name()
                )));
            }
            let src = expect_var(require_arg_at(&args, 1, fn_name)?, "REFの第2引数")?;
            match_ref_type(dst.value_type, dst.dimensions, dst.is_chara, &src)?;
            Ok(InstructionArg::Ref(Box::new(RefArg {
                dst,
                src: RefSource::Var(src),
            })))
        }
        ArgKind::SpRefByName => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            let dst = expect_var(require_arg_at(&args, 0, fn_name)?, "REFBYNAMEの第1引数")?;
            if !dst.is_ref {
                return Err(EmueraError::code(format!(
                    "REFBYNAMEの第1引数{}は参照型変数(REF)でなければなりません",
                    dst.name()
                )));
            }
            let name = require_str_at(&args, 1, fn_name)?;
            Ok(InstructionArg::Ref(Box::new(RefArg {
                dst,
                src: RefSource::Name(name),
            })))
        }
        ArgKind::SpAlignment => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let kw = LexicalAnalyzer::read_first_identifier(&mut st, &opts)?;
            let align = match kw.to_ascii_uppercase().as_str() {
                "LEFT" => TextAlignment::Left,
                "CENTER" => TextAlignment::Center,
                "RIGHT" => TextAlignment::Right,
                _ => {
                    return Err(EmueraError::code(format!(
                        "ALIGNMENTのキーワード\"{kw}\"は未定義です"
                    )));
                }
            };
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code("ALIGNMENTの後に余分な文字があります"));
            }
            Ok(InstructionArg::Alignment(align))
        }
        ArgKind::SpPrintRect => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 1, 4, fn_name)?;
            let mut ints = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                ints.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::IntVec(ints.into_boxed_slice()))
        }
        ArgKind::SpPrintImg => {
            // EM+EE: PRINT_IMG src / src, w, h, ypos / src, srcb, w, h, ypos / src, srcb, srcm, w, h, ypos
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 1, 6, fn_name)?;
            let n_str = args
                .iter()
                .take(3)
                .take_while(|a| a.as_ref().is_some_and(|e| e.value_type() == ValueType::Str))
                .count()
                .max(1);
            let mut srcs = Vec::with_capacity(n_str);
            for i in 0..n_str {
                srcs.push(require_str_at(&args, i, fn_name)?);
            }
            if args.len() - n_str > 3 {
                return Err(EmueraError::code(format!("{fn_name}の引数が多すぎます")));
            }
            let mut dims = Vec::with_capacity(args.len() - n_str);
            for i in n_str..args.len() {
                dims.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::PrintImg(Box::new(PrintImgArg {
                srcs: srcs.into_boxed_slice(),
                dims: dims.into_boxed_slice(),
            })))
        }
        ArgKind::SpVarSize => {
            // SP_VAR: 変数名をそのまま読む (式として評価しない)。参照型・プライベート変数も可。
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let name = LexicalAnalyzer::read_single_identifier(&mut st, &opts)?;
            if name.is_empty() {
                return Err(EmueraError::code("第１引数を読み取ることができません"));
            }
            let resolved = ctx.idents.resolve_variable(&name, None, ctx.private_var_defs)?;
            let not_array = match resolved {
                None => return Err(EmueraError::code("第１引数に変数以外を指定することはできません")),
                Some(crate::ResolvedVariable::Builtin(code) | crate::ResolvedVariable::Local(code)) => {
                    !(code.is_array_1d() || code.is_array_2d() || code.is_array_3d())
                        || code == emuera_data::VariableCode::RAND
                }
                Some(_) => false,
            };
            if not_array {
                return Err(EmueraError::code("第１引数に配列でない変数を指定することはできません"));
            }
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() {
                ctx.diag.warn(
                    format!("{fn_name}命令:引数の後に余分な文字があります"),
                    ctx.position.map(PositionRef::to_owned),
                    WarningLevel::Warn,
                );
            }
            Ok(InstructionArg::RawStr(name.into_boxed_str()))
        }
        ArgKind::SpPower => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 3, 3, fn_name, ctx)?;
            let dst = expect_writable_var(
                require_arg_at(&args, 0, fn_name)?,
                false,
                Some(ValueType::Int),
                "POWERの第1引数",
                ctx,
            )?;
            let base = require_int_at(&args, 1, fn_name)?;
            let exp = require_int_at(&args, 2, fn_name)?;
            Ok(InstructionArg::Power(Box::new(PowerArg { dst, base, exp })))
        }
        ArgKind::SpDtColumnOptions => {
            use crate::instruction::DtColumnOption;
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut pctx = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: ctx.private_var_defs,
                position: ctx.position.map(PositionRef::to_owned),
            };
            let missing = || EmueraError::code("DT_COLUMN_OPTIONS requires a table, column, and option/value pairs");
            let mut expression = |wc: &mut _| {
                parse_expression(wc, TermEndWith::COMMA, &mut pctx)?.ok_or_else(missing)
            };
            let comma = |wc: &mut emuera_core::WordCollection| {
                if wc.current_word().word_type() != ',' {
                    return Err(missing());
                }
                wc.shift_next();
                Ok(())
            };
            let dt = expression(&mut wc)?;
            comma(&mut wc)?;
            let column = expression(&mut wc)?;
            if dt.value_type() != ValueType::Str || column.value_type() != ValueType::Str {
                return Err(EmueraError::code("DT_COLUMN_OPTIONS expects string table and column names"));
            }
            let mut options = Vec::new();
            loop {
                comma(&mut wc)?;
                let option = match wc.current_word() {
                    emuera_core::Word::Identifier(id) if id.eq_ignore_ascii_case("DEFAULT") => DtColumnOption::Default,
                    _ => return Err(EmueraError::code("Unknown DT_COLUMN_OPTIONS keyword")),
                };
                wc.shift_next();
                comma(&mut wc)?;
                options.push((option, expression(&mut wc)?));
                if wc.eol() { break; }
            }
            Ok(InstructionArg::DtColumnOptions(Box::new(DtColumnOptionsArg {
                dt,
                column,
                options: options.into_boxed_slice(),
            })))
        }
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
    }
}

fn read_target_ident(st: &mut StringStream, opts: &LexOptions) -> String {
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

fn parse_call_like_arg(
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

fn build_set_arg(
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
fn trim_form_name_end(sf: &mut StrFormExpr) {
    if let Some(last) = sf.literals.last_mut() {
        *last = last.trim_end_matches([' ', '\t']).into();
    }
}
