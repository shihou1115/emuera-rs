use crate::ast::{
    Align, CaseExpr, ErdStrArgExpr, Expr, StrFormExpr, StrFormPart, TernaryExpr, TripleSymbolKind,
    UserCallExpr, VarTarget, VariableRef,
};
use crate::ident::{IdentifierDictionary, ResolvedVariable};
use crate::methods;
use crate::value::ValueType;
use bitflags::bitflags;
use emuera_core::{
    Config, DiagnosticSink, EmueraError, FormStrEndWith, LexAnalyzeFlag, LexEndWith, LexOptions,
    LexicalAnalyzer, OperatorCode, ScriptPosition, StrFormWord, StringStream, SubWord,
    WarningLevel, Word, WordCollection,
};
use emuera_data::{ConstantData, VariableCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgsEndWith {
    EoL,
    RightParenthesis,
    RightBracket,
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TermEndWith: u8 {
        const NONE             = 0x00;
        const EOL              = 0x01;
        const COMMA            = 0x02;
        const RIGHT_PAREN      = 0x04;
        const RIGHT_BRACKET    = 0x08;
        const ASSIGNMENT       = 0x10;
        const RIGHT_PAREN_COMMA            = Self::RIGHT_PAREN.bits() | Self::COMMA.bits();
        const RIGHT_BRACKET_COMMA          = Self::RIGHT_BRACKET.bits() | Self::COMMA.bits();
        const COMMA_ASSIGNMENT             = Self::COMMA.bits() | Self::ASSIGNMENT.bits();
        const RIGHT_PAREN_COMMA_ASSIGNMENT = Self::RIGHT_PAREN.bits() | Self::COMMA.bits() | Self::ASSIGNMENT.bits();
        const RIGHT_BRACKET_COMMA_ASSIGN   = Self::RIGHT_BRACKET.bits() | Self::COMMA.bits() | Self::ASSIGNMENT.bits();
    }
}

pub struct ParseContext<'a> {
    pub config: &'a Config,
    pub constant: &'a ConstantData,
    pub idents: &'a IdentifierDictionary,
    pub diag: &'a mut DiagnosticSink,
    pub allow_private_vars: Option<&'a crate::program::PrivateVarDefs>,
    pub position: Option<ScriptPosition>,
}

impl<'a> ParseContext<'a> {
    pub fn lex_options(&self) -> LexOptions {
        LexOptions {
            system_allow_full_space: self.config.system_allow_full_space,
            system_ignore_triple_symbol: self.config.system_ignore_triple_symbol,
            debug_mode: false,
            use_macro: self.idents.use_macro(),
            has_rename_dic: false,
        }
    }
}

/// Convenience parser for a standalone Emuera expression string.
pub fn parse_expression_str(input: &str, ctx: &mut ParseContext<'_>) -> Result<Expr, EmueraError> {
    let mut st = StringStream::new(input);
    let opts = ctx.lex_options();
    let mut wc = LexicalAnalyzer::analyse(
        &mut st,
        LexEndWith::EoL,
        LexAnalyzeFlag::NONE,
        &opts,
        ctx.idents,
        Some((ctx.diag, ctx.position.as_ref())),
    )?;
    let expr = parse_expression(&mut wc, TermEndWith::EOL, ctx)?
        .ok_or_else(|| EmueraError::code("構文を式として解釈できません"))?;
    if !wc.eol() {
        return Err(EmueraError::code("式の後ろに余分な文字があります"));
    }
    Ok(expr)
}

/// Convenience parser for a standalone FORM string (without `@"..."` quotes).
pub fn parse_str_form_str(
    input: &str,
    ctx: &mut ParseContext<'_>,
) -> Result<StrFormExpr, EmueraError> {
    let mut st = StringStream::new(input);
    let opts = ctx.lex_options();
    let word = LexicalAnalyzer::analyse_formatted_string(
        &mut st,
        FormStrEndWith::EoL,
        false,
        &opts,
        ctx.idents,
        Some((ctx.diag, ctx.position.as_ref())),
    )?;
    parse_str_form_word(&word, ctx)
}

pub fn parse_arguments(
    wc: &mut WordCollection,
    end_with: ArgsEndWith,
    is_define: bool,
    ctx: &mut ParseContext<'_>,
) -> Result<Vec<Option<Expr>>, EmueraError> {
    let mut terms = Vec::new();
    let mut term_end_with = match end_with {
        ArgsEndWith::EoL => TermEndWith::COMMA,
        ArgsEndWith::RightParenthesis => TermEndWith::RIGHT_PAREN_COMMA,
        ArgsEndWith::RightBracket => TermEndWith::RIGHT_BRACKET_COMMA,
    };
    if !is_define && end_with == ArgsEndWith::EoL {
        term_end_with |= TermEndWith::EOL;
    }
    let term_end_assign = term_end_with | TermEndWith::ASSIGNMENT;

    loop {
        match wc.current_word().word_type() {
            '\0' => {
                if end_with == ArgsEndWith::RightBracket {
                    return Err(EmueraError::code("'['に対応する']'が見つかりません"));
                }
                if end_with == ArgsEndWith::RightParenthesis {
                    return Err(EmueraError::code("'('に対応する')'が見つかりません"));
                }
                break;
            }
            ')' => {
                if end_with == ArgsEndWith::RightParenthesis {
                    wc.shift_next();
                    break;
                }
                return Err(EmueraError::code("構文解析中に予期しない')'を発見しました"));
            }
            ']' => {
                if end_with == ArgsEndWith::RightBracket {
                    wc.shift_next();
                    break;
                }
                return Err(EmueraError::code("構文解析中に予期しない']'を発見しました"));
            }
            _ => {}
        }

        if !is_define {
            terms.push(parse_expression(wc, term_end_with, ctx)?);
        } else {
            let arg_expr = parse_expression(wc, term_end_assign, ctx)?
                .ok_or_else(|| EmueraError::code("関数定義の引数は省略できません"))?;
            let ty = arg_expr.value_type();
            terms.push(Some(arg_expr));
            if matches!(wc.current_word(), Word::Operator(_)) {
                wc.shift_next();
                let def_expr = reduce_term(wc, false, term_end_with, None, false, ctx)?
                    .ok_or_else(|| EmueraError::code("'='の後に式がありません"))?;
                if def_expr.value_type() != ty {
                    return Err(EmueraError::code("'='の前後で型が一致しません"));
                }
                terms.push(Some(def_expr));
            } else {
                terms.push(Some(Expr::Null));
            }
        }

        if wc.current_word().word_type() == ',' {
            wc.shift_next();
        }
    }
    Ok(terms)
}

pub fn parse_expression(
    wc: &mut WordCollection,
    end_with: TermEndWith,
    ctx: &mut ParseContext<'_>,
) -> Result<Option<Expr>, EmueraError> {
    reduce_term(wc, false, end_with, None, false, ctx)
}

pub fn parse_integer_expression(
    wc: &mut WordCollection,
    end_with: TermEndWith,
    ctx: &mut ParseContext<'_>,
) -> Result<Expr, EmueraError> {
    let expr = reduce_term(wc, false, end_with, None, false, ctx)?
        .ok_or_else(|| EmueraError::code("構文を式として解釈できません"))?;
    if expr.value_type() != ValueType::Int {
        return Err(EmueraError::code("式の結果が数値ではありません"));
    }
    Ok(expr)
}

pub fn parse_case_expressions(
    wc: &mut WordCollection,
    ctx: &mut ParseContext<'_>,
) -> Result<Vec<CaseExpr>, EmueraError> {
    let mut out = Vec::new();
    while !wc.eol() {
        out.push(reduce_case_expression(wc, ctx)?);
        wc.shift_next();
    }
    Ok(out)
}

pub fn parse_str_form_word(
    wt: &StrFormWord,
    ctx: &mut ParseContext<'_>,
) -> Result<StrFormExpr, EmueraError> {
    let mut parts = Vec::with_capacity(wt.sub_words.len());
    for sw in &wt.sub_words {
        match sw {
            SubWord::TripleSymbol { code, .. } => {
                let kind = match *code {
                    '*' => TripleSymbolKind::NameTarget,
                    '+' => TripleSymbolKind::CallnameMaster,
                    '=' => TripleSymbolKind::CallnamePlayer,
                    '/' => TripleSymbolKind::NameAssi,
                    '$' => TripleSymbolKind::CallnameTarget,
                    _ => return Err(EmueraError::exe("不正な三連記号")),
                };
                parts.push(StrFormPart::TripleSymbol(kind));
            }
            SubWord::YenAt {
                cond, left, right, ..
            } => {
                let mut cond_wc = cond.clone();
                let cond_expr = if cond_wc.collection.is_empty() {
                    Expr::Int(0)
                } else {
                    let e = parse_integer_expression(&mut cond_wc, TermEndWith::EOL, ctx)?;
                    if !cond_wc.eol() {
                        return Err(EmueraError::code(
                            "三項演算子\\@の第一オペランドが異常です",
                        ));
                    }
                    e
                };
                let left_sf = parse_str_form_word(left, ctx)?;
                let right_sf = match right {
                    Some(r) => parse_str_form_word(r, ctx)?,
                    None => StrFormExpr {
                        literals: Box::new([Box::from("")]),
                        parts: Box::new([]),
                    },
                };
                parts.push(StrFormPart::Ternary {
                    cond: Box::new(cond_expr),
                    left: left_sf,
                    right: right_sf,
                });
            }
            SubWord::CurlyBrace { words, .. } | SubWord::Percent { words, .. } => {
                let is_curly = matches!(sw, SubWord::CurlyBrace { .. });
                let mut sub_wc = words.clone();
                let operand = parse_expression(&mut sub_wc, TermEndWith::COMMA, ctx)?
                    .ok_or_else(|| {
                        EmueraError::code(if is_curly {
                            "{}の中に式が存在しません"
                        } else {
                            "%%の中に式が存在しません"
                        })
                    })?;
                let mut width: Option<Box<Expr>> = None;
                let mut align = Align::Right;
                sub_wc.shift_next();
                if !sub_wc.eol() {
                    width = Some(Box::new(parse_integer_expression(
                        &mut sub_wc,
                        TermEndWith::COMMA,
                        ctx,
                    )?));
                    sub_wc.shift_next();
                    if !sub_wc.eol() {
                        let Word::Identifier(id) = sub_wc.current_word() else {
                            return Err(EmueraError::code("','の後にRIGHT又はLEFTがありません"));
                        };
                        if eq_var_name(id, "LEFT", ctx.config) {
                            align = Align::Left;
                        } else if !eq_var_name(id, "RIGHT", ctx.config) {
                            return Err(EmueraError::code(
                                "','の後にRIGHT又はLEFT以外の単語があります",
                            ));
                        }
                        sub_wc.shift_next();
                    }
                    if !sub_wc.eol() {
                        return Err(EmueraError::code("RIGHT又はLEFTの後に余分な文字があります"));
                    }
                }
                if is_curly {
                    if operand.value_type() != ValueType::Int {
                        return Err(EmueraError::code("{}の中の式が数式ではありません"));
                    }
                    parts.push(StrFormPart::IntExpr {
                        expr: Box::new(operand),
                        width,
                        align,
                    });
                } else {
                    if operand.value_type() != ValueType::Str {
                        return Err(EmueraError::code("%%の中の式が文字列式ではありません"));
                    }
                    parts.push(StrFormPart::StrExpr {
                        expr: Box::new(operand),
                        width,
                        align,
                    });
                }
            }
        }
    }

    Ok(StrFormExpr {
        literals: wt.strs.iter().map(|s| s.as_str().into()).collect(),
        parts: parts.into_boxed_slice(),
    })
}

#[derive(Clone, Copy)]
enum VarArgParent<'a> {
    Builtin(VariableCode),
    Erd { var_name: &'a str },
}

pub fn reduce_variable_argument(
    wc: &mut WordCollection,
    var_code: Option<VariableCode>,
    ctx: &mut ParseContext<'_>,
) -> Result<Expr, EmueraError> {
    reduce_subscript(wc, var_code.map(VarArgParent::Builtin), ctx)
}

fn reduce_subscript(
    wc: &mut WordCollection,
    parent: Option<VarArgParent<'_>>,
    ctx: &mut ParseContext<'_>,
) -> Result<Expr, EmueraError> {
    reduce_term(wc, false, TermEndWith::EOL, parent, true, ctx)?
        .ok_or_else(|| EmueraError::code("変数の:の後に引数がありません"))
}

fn reduce_case_expression(
    wc: &mut WordCollection,
    ctx: &mut ParseContext<'_>,
) -> Result<CaseExpr, EmueraError> {
    if let Word::Identifier(id) = wc.current_word().clone()
        && eq_var_name(&id, "IS", ctx.config)
    {
        wc.shift_next();
        let Word::Operator(op) = wc.current_word().clone() else {
            return Err(EmueraError::code("ISキーワードの後に演算子がありません"));
        };
        if !op.is_binary() {
            return Err(EmueraError::code(
                "ISキーワードの後の演算子が2項演算子ではありません",
            ));
        }
        wc.shift_next();
        let rhs = reduce_term(wc, false, TermEndWith::COMMA, None, false, ctx)?
            .ok_or_else(|| EmueraError::code("ISキーワードの後に式がありません"))?;
        return Ok(CaseExpr::Is { op, rhs });
    }

    let left = reduce_term(wc, true, TermEndWith::COMMA, None, false, ctx)?
        .ok_or_else(|| EmueraError::code("CASEの引数は省略できません"))?;
    if let Word::Identifier(id) = wc.current_word().clone()
        && eq_var_name(&id, "TO", ctx.config)
    {
        wc.shift_next();
        let right = reduce_term(wc, true, TermEndWith::COMMA, None, false, ctx)?
            .ok_or_else(|| EmueraError::code("TOキーワードの後に式がありません"))?;
        if let Word::Identifier(id2) = wc.current_word()
            && eq_var_name(id2, "TO", ctx.config)
        {
            return Err(EmueraError::code("TOキーワードが2度使われています"));
        }
        if left.value_type() != right.value_type() {
            return Err(EmueraError::code("TOキーワードの前後の型が一致していません"));
        }
        return Ok(CaseExpr::To { left, right });
    }
    Ok(CaseExpr::Normal(left))
}

fn reduce_identifier(
    wc: &mut WordCollection,
    id_str: &str,
    parent: Option<VarArgParent<'_>>,
    is_var_arg: bool,
    ctx: &mut ParseContext<'_>,
) -> Result<Expr, EmueraError> {
    wc.shift_next();
    let sym = match wc.current_word() {
        Word::Symbol(c) => Some(*c),
        _ => None,
    };
    if sym == Some('.') {
        return Err(EmueraError::NotImpl {
            message: "名前空間指定は未実装です".to_string(),
            position: ctx.position.clone(),
        });
    }
    if matches!(sym, Some('(' | '[')) {
        wc.shift_next();
        if sym == Some('[') {
            return Err(EmueraError::code("[]を使った機能はまだ実装されていません"));
        }
        let args = parse_arguments(wc, ArgsEndWith::RightParenthesis, false, ctx)?;
        return resolve_method_call(id_str, args, ctx);
    }

    let mut sub_key: Option<String> = None;
    if wc.current_word().word_type() == '@' {
        wc.shift_next();
        let Word::Identifier(sub_id) = wc.current_word().clone() else {
            return Err(EmueraError::code("@の使い方が不正です"));
        };
        wc.shift_next();
        sub_key = Some(sub_id);
    }

    if let Some(resolved) =
        ctx.idents
            .resolve_variable(id_str, sub_key.as_deref(), ctx.allow_private_vars)?
    {
        let vref = if is_var_arg {
            build_variable_ref(id_str, resolved, sub_key, Vec::new(), ctx)?
        } else {
            parse_variable_subscripts(id_str, resolved, sub_key, wc, ctx)?
        };
        return Ok(Expr::Var(Box::new(vref)));
    }

    let is_keyword = match parent {
        Some(VarArgParent::Builtin(code)) => ctx.constant.is_defined(code, id_str),
        Some(VarArgParent::Erd { var_name }) => ctx.constant.is_erd_defined(var_name, id_str),
        None => false,
    };
    if is_keyword {
        return Ok(Expr::Str(id_str.into()));
    }

    Err(ctx
        .idents
        .throw_unknown_identifier(id_str, false, ctx.position.as_ref()))
}

fn resolve_method_call(
    id_str: &str,
    args: Vec<Option<Expr>>,
    ctx: &ParseContext<'_>,
) -> Result<Expr, EmueraError> {
    if let Some(sig) = ctx.idents.get_user_method_sig(id_str).cloned() {
        let checked_args = if sig.unchecked_args {
            args.into_boxed_slice()
        } else {
            crate::argument::convert_user_method_args(&sig, &args, id_str, ctx.config)?
                .into_iter()
                .map(Some)
                .collect()
        };
        return Ok(Expr::UserCall(Box::new(UserCallExpr {
            name: ctx.idents.norm_func(id_str).into_boxed_str(),
            args: checked_args,
            return_type: sig.ret_type,
        })));
    }
    if let Some(id) = ctx.idents.get_builtin_method(id_str) {
        methods::check_builtin_args(id, id_str, &args, ctx.idents)?;
        return Ok(Expr::BuiltinCall {
            id,
            args: args.into_boxed_slice(),
            return_type: id.return_type(),
        });
    }
    Err(ctx
        .idents
        .throw_unknown_identifier(id_str, true, ctx.position.as_ref()))
}

fn parse_variable_subscripts(
    raw_name: &str,
    resolved: ResolvedVariable,
    sub_key: Option<String>,
    wc: &mut WordCollection,
    ctx: &mut ParseContext<'_>,
) -> Result<VariableRef, EmueraError> {
    let parent = match &resolved {
        ResolvedVariable::Builtin(code) | ResolvedVariable::Local(code) => {
            Some(VarArgParent::Builtin(*code))
        }
        ResolvedVariable::UserGlobal(def) | ResolvedVariable::UserChara { def, .. }
            if ctx.config.use_erd && !def.lengths.is_empty() =>
        {
            Some(VarArgParent::Erd { var_name: &def.name })
        }
        _ => None,
    };
    let mut raw_args = Vec::new();
    while wc.current_word().word_type() == ':' {
        if raw_args.len() >= 3 {
            return Err(EmueraError::code(format!(
                "{raw_name}の引数が多すぎます"
            )));
        }
        wc.shift_next();
        raw_args.push(reduce_subscript(wc, parent, ctx)?);
    }
    build_variable_ref(raw_name, resolved, sub_key, raw_args, ctx)
}

fn build_variable_ref(
    _raw_name: &str,
    resolved: ResolvedVariable,
    sub_key: Option<String>,
    mut raw_args: Vec<Expr>,
    ctx: &ParseContext<'_>,
) -> Result<VariableRef, EmueraError> {
    let (target, name, value_type, is_const, is_calc, is_chara, is_ref, dimensions) = match resolved {
        ResolvedVariable::Builtin(code) => (
            VarTarget::Builtin(code),
            code.canonical_name(),
            if code.is_int() {
                ValueType::Int
            } else {
                ValueType::Str
            },
            code.flags().contains(emuera_data::VarFlags::UNCHANGEABLE),
            code.is_calc(),
            code.is_chara(),
            false,
            if code.is_array_3d() {
                3
            } else if code.is_array_2d() {
                2
            } else if code.is_array_1d() {
                1
            } else {
                0
            },
        ),
        ResolvedVariable::Local(code) => {
            let norm_sub = sub_key.map(|k| ctx.idents.norm_func(&k).into_boxed_str());
            (
                VarTarget::Local {
                    code,
                    slot: norm_sub.as_deref().map_or(u32::MAX, |key| ctx.idents.local_slot(key)),
                    sub_key: norm_sub,
                },
                code.canonical_name(),
                if code.is_int() {
                    ValueType::Int
                } else {
                    ValueType::Str
                },
                false,
                false,
                false,
                false,
                1,
            )
        }
        ResolvedVariable::UserGlobal(def) => (
            VarTarget::UserGlobal { slot: ctx.idents.user_global_slot(&def.name), name: def.name.into_boxed_str() },
            "",
            if def.is_str {
                ValueType::Str
            } else {
                ValueType::Int
            },
            def.is_const,
            false,
            false,
            false,
            def.lengths.len() as u8,
        ),
        ResolvedVariable::UserChara { slot, def } => (
            VarTarget::UserChara {
                name: def.name.into_boxed_str(),
                slot: u32::try_from(slot).expect("chara var slot overflow"),
            },
            "",
            if def.is_str {
                ValueType::Str
            } else {
                ValueType::Int
            },
            def.is_const,
            false,
            true,
            false,
            def.lengths.len() as u8,
        ),
        ResolvedVariable::UserPrivate(def) => (
            VarTarget::UserPrivate {
                slot: ctx.allow_private_vars
                    .and_then(|defs| defs.get_index_of(&ctx.idents.norm_var(&def.name)))
                    .and_then(|index| u32::try_from(index).ok())
                    .unwrap_or(u32::MAX),
                name: def.name.into_boxed_str(),
            },
            "",
            if def.is_str {
                ValueType::Str
            } else {
                ValueType::Int
            },
            def.is_const,
            false,
            def.chara_data,
            def.is_ref,
            def.lengths.len() as u8,
        ),
    };
    let name: &str = match &target {
        VarTarget::Builtin(_) | VarTarget::Local { .. } => name,
        VarTarget::UserGlobal { name: n, .. } | VarTarget::UserChara { name: n, .. } | VarTarget::UserPrivate { name: n, .. } => n,
    };

    let target_var_expr = || {
        Expr::Var(Box::new(VariableRef {
            target: VarTarget::Builtin(VariableCode::TARGET),
            args: Box::new([Expr::Int(0)]),
            is_no_arg: false,
            value_type: ValueType::Int,
            is_const: false,
            is_calc: false,
            is_chara: false,
            is_ref: false,
            dimensions: 1,
        }))
    };

    let mut is_no_arg = false;
    let mut final_args: Vec<Expr> = Vec::new();
    let op1 = raw_args.first().cloned();
    let op2 = raw_args.get(1).cloned();
    let op3 = raw_args.get(2).cloned();
    raw_args.clear();

    if is_chara {
        match dimensions {
            2 => {
                if op1.is_none() && op2.is_none() && op3.is_none() {
                    is_no_arg = true;
                } else if let (Some(a), Some(b), Some(c)) = (op1, op2, op3) {
                    final_args = vec![a, b, c];
                } else {
                    return Err(EmueraError::code(format!(
                        "キャラクタ二次元配列変数{name}の引数は省略できません"
                    )));
                }
            }
            1 => {
                if op3.is_some() {
                    return Err(EmueraError::code(format!(
                        "キャラクタ変数{name}の引数が多すぎます"
                    )));
                }
                if op1.is_none() && op2.is_none() && ctx.config.system_no_target {
                    is_no_arg = true;
                } else if op2.is_none() {
                    if ctx.config.system_no_target {
                        return Err(EmueraError::code(format!(
                            "キャラクタ配列変数{name}の引数は省略できません(コンフィグにより禁止が選択されています)"
                        )));
                    }
                    let idx2 = op1.unwrap_or(Expr::Int(0));
                    final_args = vec![target_var_expr(), idx2];
                } else {
                    final_args = vec![op1.unwrap(), op2.unwrap()];
                }
            }
            _ => {
                if op2.is_some() {
                    return Err(EmueraError::code(format!(
                        "キャラクタ変数{name}の引数が多すぎます"
                    )));
                }
                if op1.is_none() && ctx.config.system_no_target {
                    is_no_arg = true;
                } else if let Some(a) = op1 {
                    final_args = vec![a];
                } else {
                    final_args = vec![target_var_expr()];
                }
            }
        }
    } else {
        match dimensions {
            3 => {
                if op1.is_none() && op2.is_none() && op3.is_none() {
                    is_no_arg = true;
                } else if let (Some(a), Some(b), Some(c)) = (op1, op2, op3) {
                    final_args = vec![a, b, c];
                } else {
                    return Err(EmueraError::code(format!(
                        "三次元配列変数{name}の引数は省略できません"
                    )));
                }
            }
            2 => {
                if op1.is_none() && op2.is_none() && op3.is_none() {
                    is_no_arg = true;
                } else if op3.is_some() {
                    return Err(EmueraError::code(format!(
                        "二次元配列{name}の引数が多すぎます"
                    )));
                } else if let (Some(a), Some(b)) = (op1, op2) {
                    final_args = vec![a, b];
                } else {
                    return Err(EmueraError::code(format!(
                        "二次元配列変数{name}の引数は省略できません"
                    )));
                }
            }
            1 => {
                if op2.is_some() {
                    return Err(EmueraError::code(format!(
                        "一次元配列変数{name}の引数が多すぎます"
                    )));
                }
                let is_rand = matches!(target, VarTarget::Builtin(VariableCode::RAND));
                let a = match op1 {
                    Some(v) => v,
                    None => {
                        if !ctx.config.compati_rand && is_rand {
                            return Err(EmueraError::code("RANDの引数が省略されています"));
                        }
                        Expr::Int(0)
                    }
                };
                if !ctx.config.compati_rand
                    && is_rand
                    && matches!(a, Expr::Int(0))
                {
                    return Err(EmueraError::code("RANDの引数に0が与えられています"));
                }
                final_args = vec![a];
            }
            _ => {
                if op1.is_some() {
                    return Err(EmueraError::code(format!(
                        "配列でない変数{name}を引数付きで呼び出しています"
                    )));
                }
            }
        }
    }

    let parent_code = match target {
        VarTarget::Builtin(c) | VarTarget::Local { code: c, .. } => Some(c),
        _ => None,
    };
    for (idx, arg) in final_args.iter_mut().enumerate() {
        if arg.value_type() == ValueType::Str {
            if let Some(code) = parent_code {
                let inner = std::mem::replace(arg, Expr::Null);
                *arg = Expr::VarStrArg {
                    parent_code: code,
                    arg_index: idx as i32,
                    str_expr: Box::new(inner),
                };
            } else if ctx.config.use_erd
                && let VarTarget::UserGlobal { name: var_name, .. } | VarTarget::UserChara { name: var_name, .. } = &target
            {
                if is_chara && idx == 0 {
                    return Err(EmueraError::code(format!(
                        "キャラクタ変数{name}の登録番号を文字列で指定することはできません"
                    )));
                }
                let dim = match (is_chara, idx) {
                    (true, 1) => ctx.constant.erd_chara_first_axis(var_name),
                    (true, _) => idx as u8,
                    _ => (idx + 1) as u8,
                };
                let inner = std::mem::replace(arg, Expr::Null);
                *arg = Expr::ErdStrArg(Box::new(ErdStrArgExpr {
                    var_name: var_name.clone(),
                    dim,
                    str_expr: inner,
                }));
            } else {
                return Err(EmueraError::code(format!(
                    "変数{name}の要素を文字列で指定することはできません"
                )));
            }
        }
    }

    Ok(VariableRef {
        target,
        args: final_args.into_boxed_slice(),
        is_no_arg,
        value_type,
        is_const,
        is_calc,
        is_chara,
        is_ref,
        dimensions,
    })
}

fn reduce_term(
    wc: &mut WordCollection,
    allow_keyword_to: bool,
    end_with: TermEndWith,
    parent: Option<VarArgParent<'_>>,
    var_arg: bool,
    ctx: &mut ParseContext<'_>,
) -> Result<Option<Expr>, EmueraError> {
    let mut stack = TermStack::default();
    let mut ternary_count = 0usize;
    let mut former_op = OperatorCode::Null;

    loop {
        let word = wc.current_word().clone();
        match word {
            Word::Null => break,
            Word::LiteralStr(s) => stack.push_expr(Expr::Str(s.into_boxed_str()))?,
            Word::LiteralInt(i) => stack.push_expr(Expr::Int(i))?,
            Word::StrForm(sf) => {
                let expr = parse_str_form_word(&sf, ctx)?;
                stack.push_expr(Expr::StrForm(Box::new(expr)))?;
            }
            Word::Identifier(id_str) => {
                if eq_var_name(&id_str, "TO", ctx.config) {
                    if allow_keyword_to {
                        break;
                    }
                    return Err(EmueraError::code("TOキーワードはここでは使用できません"));
                }
                if eq_var_name(&id_str, "IS", ctx.config) {
                    return Err(EmueraError::code("ISキーワードはここでは使用できません"));
                }
                let expr = reduce_identifier(wc, &id_str, parent, var_arg, ctx)?;
                stack.push_expr(expr)?;
                if var_arg {
                    break;
                }
                continue;
            }
            Word::Operator(op) => {
                if var_arg {
                    return Err(EmueraError::code(
                        "変数の引数の読み取り中に予期しない演算子を発見しました",
                    ));
                }
                if op == OperatorCode::Assignment {
                    if end_with.contains(TermEndWith::ASSIGNMENT) {
                        break;
                    }
                    return Err(EmueraError::code(
                        "式中で代入演算子'='が使われています(等価比較には'=='を使用してください)",
                    ));
                }
                if is_comparison_op(former_op) && is_comparison_op(op) {
                    ctx.diag.warn(
                        "（構文上の注意）比較演算子が連続しています。",
                        ctx.position.clone(),
                        WarningLevel::Info,
                    );
                }
                stack.push_op(op)?;
                former_op = op;
                if op == OperatorCode::TernaryA {
                    ternary_count += 1;
                } else if op == OperatorCode::TernaryB {
                    if ternary_count > 0 {
                        ternary_count -= 1;
                    } else {
                        return Err(EmueraError::code("対応する'?'のない'#'です"));
                    }
                }
            }
            Word::Symbol('(') => {
                wc.shift_next();
                let inner = reduce_term(wc, false, TermEndWith::RIGHT_PAREN, None, false, ctx)?
                    .ok_or_else(|| EmueraError::code("かっこ\"(\"～\")\"の中に式が含まれていません"))?;
                stack.push_expr(inner)?;
                if wc.current_word().word_type() != ')' {
                    return Err(EmueraError::code("対応する')'のない'('です"));
                }
                wc.shift_next();
                if var_arg {
                    break;
                }
                continue;
            }
            Word::Symbol(')') => {
                if end_with.contains(TermEndWith::RIGHT_PAREN) {
                    break;
                }
                return Err(EmueraError::code("構文解釈中に予期しない記号')'を発見しました"));
            }
            Word::Symbol(']') => {
                if end_with.contains(TermEndWith::RIGHT_BRACKET) {
                    break;
                }
                return Err(EmueraError::code("構文解釈中に予期しない記号']'を発見しました"));
            }
            Word::Symbol(',') => {
                if end_with.contains(TermEndWith::COMMA) {
                    break;
                }
                return Err(EmueraError::code("構文解釈中に予期しない記号','を発見しました"));
            }
            Word::MacroArg(_) => return Err(EmueraError::exe("マクロ解決失敗")),
            Word::Symbol(c) => {
                return Err(EmueraError::code(format!(
                    "構文解釈中に予期しない記号'{c}'を発見しました"
                )));
            }
        }
        wc.shift_next();
        if var_arg {
            break;
        }
    }

    if ternary_count > 0 {
        return Err(EmueraError::code("'?'と'#'の数が正しく対応していません"));
    }
    stack.reduce_all()
}

fn is_comparison_op(op: OperatorCode) -> bool {
    matches!(
        op,
        OperatorCode::Equal
            | OperatorCode::Greater
            | OperatorCode::Less
            | OperatorCode::GreaterEqual
            | OperatorCode::LessEqual
            | OperatorCode::NotEqual
    )
}

fn eq_var_name(a: &str, b: &str, cfg: &Config) -> bool {
    if cfg.ignore_case {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

#[derive(Debug, Clone)]
enum StackItem {
    Expr(Expr),
    Op(OperatorCode),
}

#[derive(Default)]
struct TermStack {
    state: u8,
    has_before: bool,
    has_after: bool,
    wait_after: bool,
    stack: Vec<StackItem>,
}

impl TermStack {
    fn push_op(&mut self, op: OperatorCode) -> Result<(), EmueraError> {
        if self.state == 2 || self.state == 3 {
            return Err(EmueraError::code("式が異常です"));
        }
        if self.state == 0 {
            if !op.is_unary() {
                return Err(EmueraError::code("式が異常です"));
            }
            self.stack.push(StackItem::Op(op));
            if matches!(
                op,
                OperatorCode::Plus | OperatorCode::Minus | OperatorCode::BitNot
            ) {
                self.state = 2;
            } else {
                self.state = 3;
            }
            return Ok(());
        }
        if self.state == 1 {
            if op.is_unary_after() {
                if self.has_after {
                    return Err(EmueraError::code("後置の単項演算子が複数存在しています"));
                }
                if self.has_before {
                    return Err(EmueraError::code(
                        "インクリメント・デクリメントを前置・後置両方同時に使うことはできません",
                    ));
                }
                self.stack.push(StackItem::Op(op));
                self.reduce_unary_after()?;
                if self.wait_after {
                    self.reduce_unary()?;
                }
                self.has_before = false;
                self.has_after = true;
                self.wait_after = false;
                return Ok(());
            }
            if !op.is_binary() && !op.is_ternary() {
                return Err(EmueraError::code("式が異常です"));
            }
            if self.wait_after {
                self.reduce_unary()?;
            }
            let priority = op.priority();
            while self.last_priority() >= priority {
                if op == OperatorCode::TernaryA
                    && matches!(
                        self.last_op(),
                        Some(OperatorCode::TernaryA | OperatorCode::TernaryB)
                    )
                {
                    break;
                }
                self.reduce_last_three()?;
            }
            self.stack.push(StackItem::Op(op));
            self.state = 0;
            self.wait_after = false;
            self.has_before = false;
            self.has_after = false;
            return Ok(());
        }
        Err(EmueraError::code("式が異常です"))
    }

    fn push_expr(&mut self, expr: Expr) -> Result<(), EmueraError> {
        self.stack.push(StackItem::Expr(expr));
        if self.state == 1 {
            return Err(EmueraError::code("式が異常です"));
        }
        if self.state == 2 {
            self.wait_after = true;
        }
        if self.state == 3 {
            self.reduce_unary()?;
            self.has_before = true;
        }
        self.state = 1;
        Ok(())
    }

    fn last_op(&self) -> Option<OperatorCode> {
        if self.stack.len() < 3 {
            return None;
        }
        match &self.stack[self.stack.len() - 2] {
            StackItem::Op(op) => Some(*op),
            StackItem::Expr(_) => None,
        }
    }

    fn last_priority(&self) -> i32 {
        self.last_op().map_or(-1, OperatorCode::priority)
    }

    fn reduce_all(mut self) -> Result<Option<Expr>, EmueraError> {
        if self.stack.is_empty() {
            return Ok(None);
        }
        if self.state != 1 {
            return Err(EmueraError::code("式が異常です"));
        }
        if self.wait_after {
            self.reduce_unary()?;
        }
        while self.stack.len() > 1 {
            self.reduce_last_three()?;
        }
        match self.stack.pop() {
            Some(StackItem::Expr(e)) => Ok(Some(e)),
            _ => Err(EmueraError::code("式が異常です")),
        }
    }

    fn pop_expr(&mut self) -> Result<Expr, EmueraError> {
        match self.stack.pop() {
            Some(StackItem::Expr(e)) => Ok(e),
            _ => Err(EmueraError::code("式が異常です")),
        }
    }

    fn pop_op(&mut self) -> Result<OperatorCode, EmueraError> {
        match self.stack.pop() {
            Some(StackItem::Op(op)) => Ok(op),
            _ => Err(EmueraError::code("式が異常です")),
        }
    }

    fn reduce_unary(&mut self) -> Result<(), EmueraError> {
        let operand = self.pop_expr()?;
        let op = self.pop_op()?;
        let expr = make_unary_expr(op, operand)?;
        self.stack.push(StackItem::Expr(expr));
        Ok(())
    }

    fn reduce_unary_after(&mut self) -> Result<(), EmueraError> {
        let op = self.pop_op()?;
        let operand = self.pop_expr()?;
        let expr = make_unary_after_expr(op, operand)?;
        self.stack.push(StackItem::Expr(expr));
        Ok(())
    }

    fn reduce_last_three(&mut self) -> Result<(), EmueraError> {
        let right = self.pop_expr()?;
        let op = self.pop_op()?;
        let left = self.pop_expr()?;
        if op == OperatorCode::TernaryA {
            return Err(EmueraError::code("対応する'#'のない'?'です"));
        }
        if op == OperatorCode::TernaryB {
            if self.stack.len() >= 2 {
                let q_op = self.pop_op()?;
                let cond = self.pop_expr()?;
                if q_op != OperatorCode::TernaryA {
                    return Err(EmueraError::code("対応する'?'のない'#'です"));
                }
                let expr = make_ternary_expr(cond, left, right)?;
                self.stack.push(StackItem::Expr(expr));
                return Ok(());
            }
            return Err(EmueraError::code("対応する'?'のない'#'です"));
        }
        let expr = make_binary_expr(op, left, right)?;
        self.stack.push(StackItem::Expr(expr));
        Ok(())
    }
}

pub fn make_unary_expr(op: OperatorCode, operand: Expr) -> Result<Expr, EmueraError> {
    if matches!(op, OperatorCode::Increment | OperatorCode::Decrement) {
        let Expr::Var(v) = &operand else {
            return Err(EmueraError::code(format!(
                "変数以外に対して単項演算子\"{}\"は使用できません",
                op.as_str()
            )));
        };
        if !v.is_mutable_int() {
            return Err(EmueraError::code(format!(
                "変更できない変数{}に対して単項演算子\"{}\"は使用できません",
                v.name(),
                op.as_str()
            )));
        }
    } else if operand.value_type() != ValueType::Int {
        return Err(EmueraError::code(format!(
            "文字列型に対して単項演算子\"{}\"は使用できません",
            op.as_str()
        )));
    }
    if op == OperatorCode::Plus {
        return Ok(operand);
    }
    Ok(Expr::Unary {
        op,
        operand: Box::new(operand),
        ty: ValueType::Int,
    })
}

pub fn make_unary_after_expr(op: OperatorCode, operand: Expr) -> Result<Expr, EmueraError> {
    let Expr::Var(v) = &operand else {
        return Err(EmueraError::code(format!(
            "変数以外に対して後置演算子\"{}\"は使用できません",
            op.as_str()
        )));
    };
    if !v.is_mutable_int() {
        return Err(EmueraError::code(format!(
            "変更できない変数{}に対して後置演算子\"{}\"は使用できません",
            v.name(),
            op.as_str()
        )));
    }
    Ok(Expr::UnaryAfter {
        op,
        operand: Box::new(operand),
    })
}

pub fn make_binary_expr(op: OperatorCode, lhs: Expr, rhs: Expr) -> Result<Expr, EmueraError> {
    let lt = lhs.value_type();
    let rt = rhs.value_type();
    let ty = match op {
        OperatorCode::Plus => match (lt, rt) {
            (ValueType::Int, ValueType::Int) => ValueType::Int,
            (ValueType::Str, ValueType::Str) => ValueType::Str,
            _ => {
                return Err(EmueraError::code("数値と文字列を加算することはできません"));
            }
        },
        OperatorCode::Mult => match (lt, rt) {
            (ValueType::Int, ValueType::Int) => ValueType::Int,
            (ValueType::Str, ValueType::Int) | (ValueType::Int, ValueType::Str) => ValueType::Str,
            _ => {
                return Err(EmueraError::code(
                    "文字列同士を乗算することはできません",
                ));
            }
        },
        OperatorCode::Equal
        | OperatorCode::NotEqual
        | OperatorCode::Less
        | OperatorCode::Greater
        | OperatorCode::LessEqual
        | OperatorCode::GreaterEqual => {
            if lt != rt {
                return Err(EmueraError::code(format!(
                    "型が異なる値同士を演算子\"{}\"で比較することはできません",
                    op.as_str()
                )));
            }
            ValueType::Int
        }
        OperatorCode::Minus
        | OperatorCode::Div
        | OperatorCode::Mod
        | OperatorCode::LeftShift
        | OperatorCode::RightShift
        | OperatorCode::BitAnd
        | OperatorCode::BitOr
        | OperatorCode::BitXor
        | OperatorCode::And
        | OperatorCode::Or
        | OperatorCode::Xor
        | OperatorCode::Nand
        | OperatorCode::Nor => {
            if lt != ValueType::Int || rt != ValueType::Int {
                return Err(EmueraError::code(format!(
                    "文字列に対して演算子\"{}\"は使用できません",
                    op.as_str()
                )));
            }
            ValueType::Int
        }
        _ => {
            return Err(EmueraError::code(format!(
                "演算子\"{}\"は二項演算子として使用できません",
                op.as_str()
            )));
        }
    };
    Ok(Expr::Binary {
        op,
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
        ty,
    })
}

pub fn make_ternary_expr(
    cond: Expr,
    then_expr: Expr,
    else_expr: Expr,
) -> Result<Expr, EmueraError> {
    if cond.value_type() != ValueType::Int {
        return Err(EmueraError::code("三項演算子の条件式は整数型でなければなりません"));
    }
    let ty = then_expr.value_type();
    if else_expr.value_type() != ty {
        return Err(EmueraError::code(
            "三項演算子の真偽両方の結果型が一致していません",
        ));
    }
    Ok(Expr::Ternary(Box::new(TernaryExpr {
        cond,
        then_expr,
        else_expr,
        ty,
    })))
}
