use crate::ast::{
    Align, CaseExpr, Expr, StrFormExpr, StrFormPart, TernaryExpr, TripleSymbolKind, VarTarget,
    VariableRef,
};
use crate::methods;
use crate::parser::make_binary_expr;
use crate::value::{EvalContext, UserCallArg, Value, ValueType};
use crate::var_eval;
use emuera_core::{EmueraError, OperatorCode, PositionRef, strlen_lang};
use emuera_data::VariableCode;

pub fn eval_expr(expr: &Expr, ctx: &mut EvalContext<'_>) -> Result<Value, EmueraError> {
    match expr.value_type() {
        ValueType::Int => Ok(Value::Int(eval_int(expr, ctx)?)),
        ValueType::Str => Ok(Value::Str(eval_str(expr, ctx)?)),
    }
}

pub fn eval_int(expr: &Expr, ctx: &mut EvalContext<'_>) -> Result<i64, EmueraError> {
    match expr {
        Expr::Int(v) => Ok(*v),
        Expr::Null => Ok(0),
        Expr::Var(v) => var_eval::get_var_int(v, ctx),
        Expr::VarStrArg {
            parent_code,
            arg_index,
            str_expr,
        } => {
            let key = eval_str(str_expr, ctx)?;
            ctx.constant.keyword_to_int(*parent_code, &key, *arg_index)
        }
        Expr::ErdStrArg(e) => {
            let key = eval_str(&e.str_expr, ctx)?;
            erd_subscript(&e.var_name, e.dim, &key, ctx)
        }
        Expr::Unary { op, operand, .. } => match op {
            OperatorCode::Plus => eval_int(operand, ctx),
            OperatorCode::Minus => {
                // C# MinusInt: evaluates the operand, prints a system line for long.MinValue,
                // then negates a second evaluation of the operand.
                if eval_int(operand, ctx)? == i64::MIN {
                    ctx.console.emit_print_single_line(
                        "整数型最小値(-9223372036854775808)は-を取っても値は変化しません",
                    );
                }
                Ok(eval_int(operand, ctx)?.wrapping_neg())
            }
            OperatorCode::BitNot => Ok(!eval_int(operand, ctx)?),
            OperatorCode::Not => Ok(i64::from(eval_int(operand, ctx)? == 0)),
            OperatorCode::Increment => {
                let Expr::Var(v) = operand.as_ref() else {
                    return Err(EmueraError::exe("++オペランドが変数ではありません"));
                };
                var_eval::plus_var_int(v, 1, ctx)
            }
            OperatorCode::Decrement => {
                let Expr::Var(v) = operand.as_ref() else {
                    return Err(EmueraError::exe("--オペランドが変数ではありません"));
                };
                var_eval::plus_var_int(v, -1, ctx)
            }
            _ => Err(EmueraError::exe(format!("不正な単項演算子: {}", op.as_str()))),
        },
        Expr::UnaryAfter { op, operand } => {
            let Expr::Var(v) = operand.as_ref() else {
                return Err(EmueraError::exe("後置演算子のオペランドが変数ではありません"));
            };
            match op {
                OperatorCode::Increment => {
                    let after = var_eval::plus_var_int(v, 1, ctx)?;
                    Ok(after.wrapping_sub(1))
                }
                OperatorCode::Decrement => {
                    let after = var_eval::plus_var_int(v, -1, ctx)?;
                    Ok(after.wrapping_add(1))
                }
                _ => Err(EmueraError::exe(format!("不正な後置演算子: {}", op.as_str()))),
            }
        }
        Expr::Binary { op, lhs, rhs, ty } => {
            if *ty != ValueType::Int {
                return Err(EmueraError::code("文字列式を整数として使用することはできません"));
            }
            eval_binary_int(*op, lhs, rhs, ctx)
        }
        Expr::Ternary(t) => {
            if eval_int(&t.cond, ctx)? != 0 {
                eval_int(&t.then_expr, ctx)
            } else {
                eval_int(&t.else_expr, ctx)
            }
        }
        Expr::BuiltinCall { id, args, .. } => match methods::eval_builtin(*id, args, ctx)? {
            Value::Int(v) => Ok(v),
            Value::Str(_) => Err(EmueraError::exe("組み込み関数の戻り値型不整合")),
        },
        Expr::UserCall(u) => eval_user_call(&u.name, &u.args, ctx)?.as_int(),
        Expr::Str(_) | Expr::StrForm(_) => {
            Err(EmueraError::code("文字列式を整数として使用することはできません"))
        }
    }
}

/// Evaluates a user-defined expression-function call, passing `REF` parameters as unevaluated variables.
pub(crate) fn eval_user_call(
    name: &str,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    let idents = ctx.idents;
    let sig_params = std::cell::LazyCell::new(|| {
        idents.get_user_method_sig(name).map(|sig| sig.params.as_slice())
    });
    let mut inline = [const { None }; 4];
    let mut overflow;
    let eval_args = if args.len() <= inline.len() {
        &mut inline[..args.len()]
    } else {
        overflow = Vec::with_capacity(args.len());
        overflow.resize_with(args.len(), || None);
        overflow.as_mut_slice()
    };
    for (i, a) in args.iter().enumerate() {
        eval_args[i] = match a {
            Some(Expr::Var(v)) if sig_params.and_then(|p| p.get(i)).is_some_and(|p| p.is_ref) => {
                Some(UserCallArg::Ref((**v).clone()))
            }
            Some(e) => Some(UserCallArg::Val(eval_expr(e, ctx)?)),
            None => None,
        };
    }
    let Some((invoker, mut env)) = ctx.split_user() else {
        return Err(EmueraError::NotImpl {
            message: format!("ユーザー定義式中関数{name}()はこのコンテキストでは呼び出せません"),
            position: ctx.position.map(PositionRef::to_owned),
        });
    };
    invoker.call_user_method(name, eval_args, &mut env)
}
pub fn eval_str(expr: &Expr, ctx: &mut EvalContext<'_>) -> Result<String, EmueraError> {
    match expr {
        Expr::Str(s) => Ok(s.to_string()),
        Expr::Null => Ok(String::new()),
        Expr::Var(v) => var_eval::get_var_str(v, ctx),
        Expr::StrForm(sf) => eval_str_form(sf, ctx),
        Expr::Binary { op, lhs, rhs, ty } => {
            if *ty != ValueType::Str {
                return Err(EmueraError::code("数値式を文字列として使用することはできません"));
            }
            match op {
                OperatorCode::Plus => {
                    let mut a = eval_str(lhs, ctx)?;
                    let b = eval_str(rhs, ctx)?;
                    a.push_str(&b);
                    Ok(a)
                }
                OperatorCode::Mult => {
                    let (s, count) = if lhs.value_type() == ValueType::Str {
                        (eval_str(lhs, ctx)?, eval_int(rhs, ctx)?)
                    } else {
                        let c = eval_int(lhs, ctx)?;
                        (eval_str(rhs, ctx)?, c)
                    };
                    // C# OperatorMethod string multiplication wording.
                    if count < 0 {
                        return Err(EmueraError::code(format!("文字列に負の値({count})を乗算しようとしました")));
                    }
                    if count >= 10000 {
                        return Err(EmueraError::code(format!(
                            "文字列に10000以上の値({count})を乗算しようとしました"
                        )));
                    }
                    Ok(s.repeat(count as usize))
                }
                _ => Err(EmueraError::exe(format!("不正な文字列演算子: {}", op.as_str()))),
            }
        }
        Expr::Ternary(t) => {
            if eval_int(&t.cond, ctx)? != 0 {
                eval_str(&t.then_expr, ctx)
            } else {
                eval_str(&t.else_expr, ctx)
            }
        }
        Expr::BuiltinCall { id, args, .. } => match methods::eval_builtin(*id, args, ctx)? {
            Value::Str(s) => Ok(s),
            Value::Int(_) => Err(EmueraError::exe("組み込み関数の戻り値型不整合")),
        },
        Expr::UserCall(u) => eval_user_call(&u.name, &u.args, ctx)?.into_str(),
        _ => Err(EmueraError::code("数値式を文字列として使用することはできません")),
    }
}

fn comparison_str<'a>(
    expr: &'a Expr,
    ctx: &mut EvalContext<'_>,
) -> Result<std::borrow::Cow<'a, str>, EmueraError> {
    use std::borrow::Cow;
    match expr {
        Expr::Str(s) => Ok(Cow::Borrowed(s)),
        Expr::Null => Ok(Cow::Borrowed("")),
        Expr::Ternary(t) => {
            let branch = if eval_int(&t.cond, ctx)? != 0 { &t.then_expr } else { &t.else_expr };
            comparison_str(branch, ctx)
        }
        _ => eval_str(expr, ctx).map(Cow::Owned),
    }
}

/// A literal or a stored string with constant subscripts needs only a shared context.
fn stored_operand<'a>(
    expr: &'a Expr,
    ctx: &'a EvalContext<'_>,
) -> Option<Result<&'a str, EmueraError>> {
    match expr {
        Expr::Str(s) => Some(Ok(s)),
        Expr::Null => Some(Ok("")),
        Expr::Var(v) => {
            if v.is_no_arg || v.args.len() > 4 {
                return None;
            }
            let mut indices = [0; 4];
            for (slot, arg) in indices.iter_mut().zip(&v.args) {
                let Expr::Int(index) = arg else { return None };
                *slot = *index;
            }
            var_eval::stored_str_at(v, &indices[..v.args.len()], ctx)
        }
        _ => None,
    }
}

#[inline]
fn stored_literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Str(s) => Some(s),
        Expr::Null => Some(""),
        _ => None,
    }
}

fn string_order(
    lhs: &Expr,
    rhs: &Expr,
    ctx: &mut EvalContext<'_>,
) -> Result<std::cmp::Ordering, EmueraError> {
    if let Some(left) = stored_operand(lhs, ctx) {
        let left = left?;
        if let Some(right) = stored_operand(rhs, ctx) {
            return Ok(left.cmp(right?));
        }
        if let Expr::Var(v) = rhs
            && !v.is_no_arg
            && let Some(lit) = stored_literal(lhs)
        {
            let indices = var_eval::eval_var_indices(v, ctx)?;
            return if let Some(right) = var_eval::stored_str_at(v, &indices, ctx) {
                Ok(lit.cmp(right?))
            } else {
                Ok(lit.cmp(var_eval::get_var_str_at(v, &indices, ctx)?.as_str()))
            };
        }
    }
    if let Expr::Var(v) = lhs
        && !v.is_no_arg
        && matches!(rhs, Expr::Str(_) | Expr::Null)
    {
        let indices = var_eval::eval_var_indices(v, ctx)?;
        let right = stored_literal(rhs).unwrap();
        return if let Some(left) = var_eval::stored_str_at(v, &indices, ctx) {
            Ok(left?.cmp(right))
        } else {
            Ok(var_eval::get_var_str_at(v, &indices, ctx)?.as_str().cmp(right))
        };
    }
    // Evaluating the right operand can mutate the variable on the left.
    let left = comparison_str(lhs, ctx)?;
    if let Some(right) = stored_operand(rhs, ctx) {
        return Ok(left.as_ref().cmp(right?));
    }
    if let Expr::Var(v) = rhs && !v.is_no_arg {
        let indices = var_eval::eval_var_indices(v, ctx)?;
        return if let Some(right) = var_eval::stored_str_at(v, &indices, ctx) {
            Ok(left.as_ref().cmp(right?))
        } else {
            Ok(left.as_ref().cmp(var_eval::get_var_str_at(v, &indices, ctx)?.as_str()))
        };
    }
    Ok(left.cmp(&comparison_str(rhs, ctx)?))
}

fn eval_binary_int(
    op: OperatorCode,
    lhs: &Expr,
    rhs: &Expr,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if matches!(
        op,
        OperatorCode::Equal
            | OperatorCode::NotEqual
            | OperatorCode::Less
            | OperatorCode::Greater
            | OperatorCode::LessEqual
            | OperatorCode::GreaterEqual
    ) && lhs.value_type() == ValueType::Str
    {
        let order = string_order(lhs, rhs, ctx)?;
        // C# OperatorMethod.cs:487,518: GreaterEqualStrStr and LessEqualStrStr both return
        // `Compare(..) < 0`, so string `>=` and `<=` behave as `<` (kept for compatibility).
        let res = match op {
            OperatorCode::Equal => order.is_eq(),
            OperatorCode::NotEqual => order.is_ne(),
            OperatorCode::Less => order.is_lt(),
            OperatorCode::Greater => order.is_gt(),
            OperatorCode::LessEqual => order.is_lt(),
            OperatorCode::GreaterEqual => order.is_lt(),
            _ => unreachable!(),
        };
        return Ok(i64::from(res));
    }

    // Short-circuit logical operators
    match op {
        OperatorCode::And => {
            return Ok(i64::from(eval_int(lhs, ctx)? != 0 && eval_int(rhs, ctx)? != 0));
        }
        OperatorCode::Or => {
            return Ok(i64::from(eval_int(lhs, ctx)? != 0 || eval_int(rhs, ctx)? != 0));
        }
        OperatorCode::Nand => {
            if eval_int(lhs, ctx)? == 0 {
                return Ok(1);
            }
            return Ok(i64::from(eval_int(rhs, ctx)? == 0));
        }
        OperatorCode::Nor => {
            if eval_int(lhs, ctx)? != 0 {
                return Ok(0);
            }
            return Ok(i64::from(eval_int(rhs, ctx)? == 0));
        }
        _ => {}
    }

    // C# DivIntInt/ModIntInt evaluate the divisor first and fail on zero before reading the
    // dividend; every other operator evaluates left to right.
    let (a, b) = if matches!(op, OperatorCode::Div | OperatorCode::Mod) {
        let b = eval_int(rhs, ctx)?;
        if b == 0 {
            return Err(EmueraError::code("0による除算が行なわれました"));
        }
        (eval_int(lhs, ctx)?, b)
    } else {
        (eval_int(lhs, ctx)?, eval_int(rhs, ctx)?)
    };
    Ok(match op {
        OperatorCode::Plus => a.wrapping_add(b),
        OperatorCode::Minus => a.wrapping_sub(b),
        OperatorCode::Mult => a.wrapping_mul(b),
        OperatorCode::Div => {
            if b == 0 {
                return Err(EmueraError::code("0による除算が行なわれました"));
            }
            // .NET throws OverflowException for i64::MIN / -1.
            a.checked_div(b).ok_or_else(|| EmueraError::code(DOTNET_OVERFLOW))?
        }
        OperatorCode::Mod => {
            if b == 0 {
                return Err(EmueraError::code("0による除算が行なわれました"));
            }
            // .NET throws OverflowException for i64::MIN % -1.
            a.checked_rem(b).ok_or_else(|| EmueraError::code(DOTNET_OVERFLOW))?
        }
        OperatorCode::LeftShift => a.wrapping_shl(b as u32),
        OperatorCode::RightShift => a.wrapping_shr(b as u32),
        OperatorCode::BitAnd => a & b,
        OperatorCode::BitOr => a | b,
        OperatorCode::BitXor => a ^ b,
        OperatorCode::Xor => i64::from((a != 0) ^ (b != 0)),
        OperatorCode::Equal => i64::from(a == b),
        OperatorCode::NotEqual => i64::from(a != b),
        OperatorCode::Less => i64::from(a < b),
        OperatorCode::Greater => i64::from(a > b),
        OperatorCode::LessEqual => i64::from(a <= b),
        OperatorCode::GreaterEqual => i64::from(a >= b),
        _ => return Err(EmueraError::exe(format!("不正な整数二項演算子: {}", op.as_str()))),
    })
}

pub fn eval_str_form(sf: &StrFormExpr, ctx: &mut EvalContext<'_>) -> Result<String, EmueraError> {
    if sf.parts.is_empty() {
        return Ok(sf.literals.first().map(|s| s.to_string()).unwrap_or_default());
    }
    let capacity = sf.literals.iter().map(|lit| lit.len()).sum();
    if capacity == 0 {
        match sf.parts.as_ref() {
            [StrFormPart::StrExpr { expr, width: None, .. }] => return eval_str(expr, ctx),
            [StrFormPart::IntExpr { expr, width: None, .. }] => {
                return Ok(eval_int(expr, ctx)?.to_string());
            }
            [StrFormPart::Ternary { cond, left, right }] => {
                return eval_str_form(if eval_int(cond, ctx)? != 0 { left } else { right }, ctx);
            }
            [StrFormPart::TripleSymbol(kind)] => return eval_triple_symbol(*kind, ctx),
            _ => {}
        }
    }
    let mut out = String::with_capacity(capacity);
    append_str_form(&mut out, sf, ctx)?;
    Ok(out)
}

fn append_str_form(
    out: &mut String,
    sf: &StrFormExpr,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    use std::fmt::Write as _;

    if sf.parts.is_empty() {
        if let Some(lit) = sf.literals.first() {
            out.push_str(lit);
        }
        return Ok(());
    }
    for (idx, part) in sf.parts.iter().enumerate() {
        if let Some(lit) = sf.literals.get(idx) {
            out.push_str(lit);
        }
        match part {
            StrFormPart::IntExpr { expr, width, align } => {
                let value = eval_int(expr, ctx)?;
                let result = if let Some(width) = width {
                    let width = eval_int(width, ctx)?.max(0) as usize;
                    match align {
                        Align::Left => write!(out, "{value:<width$}"),
                        Align::Right => write!(out, "{value:>width$}"),
                    }
                } else {
                    write!(out, "{value}")
                };
                result.expect("writing to String is infallible");
            }
            StrFormPart::StrExpr { expr, width, align } => {
                let value = eval_str(expr, ctx)?;
                let pad = if let Some(width) = width {
                    let width = eval_int(width, ctx)?.max(0) as usize;
                    width.saturating_sub(strlen_lang(&value, ctx.config.use_language))
                } else {
                    0
                };
                if *align == Align::Right {
                    out.extend(std::iter::repeat_n(' ', pad));
                }
                out.push_str(&value);
                if *align == Align::Left {
                    out.extend(std::iter::repeat_n(' ', pad));
                }
            }
            StrFormPart::Ternary { cond, left, right } => {
                let branch = if eval_int(cond, ctx)? != 0 { left } else { right };
                append_str_form(out, branch, ctx)?;
            }
            StrFormPart::TripleSymbol(kind) => out.push_str(&eval_triple_symbol(*kind, ctx)?),
        }
    }
    if let Some(tail) = sf.literals.last() {
        out.push_str(tail);
    }
    Ok(())
}

fn eval_triple_symbol(
    kind: TripleSymbolKind,
    ctx: &mut EvalContext<'_>,
) -> Result<String, EmueraError> {
    let (str_var, idx_var) = match kind {
        TripleSymbolKind::NameTarget => (VariableCode::NAME, VariableCode::TARGET),
        TripleSymbolKind::CallnameMaster => (VariableCode::CALLNAME, VariableCode::MASTER),
        TripleSymbolKind::CallnamePlayer => (VariableCode::CALLNAME, VariableCode::PLAYER),
        TripleSymbolKind::NameAssi => (VariableCode::NAME, VariableCode::ASSI),
        TripleSymbolKind::CallnameTarget => (VariableCode::CALLNAME, VariableCode::TARGET),
    };
    let chara_idx = ctx.vars.int_1d(idx_var).first().copied().unwrap_or(0);
    let vref = VariableRef {
        target: VarTarget::Builtin(str_var),
        args: Box::new([Expr::Int(chara_idx)]),
        is_no_arg: false,
        value_type: ValueType::Str,
        is_const: false,
        is_calc: false,
        is_chara: true,
        is_ref: false,
        dimensions: 0,
    };
    var_eval::get_var_str(&vref, ctx)
}

pub fn eval_case_match(
    target: &Value,
    case_expr: &CaseExpr,
    ctx: &mut EvalContext<'_>,
) -> Result<bool, EmueraError> {
    match (target, case_expr) {
        (Value::Int(v), CaseExpr::Normal(e)) => Ok(*v == eval_int(e, ctx)?),
        // C# CaseExpression.GetBool uses `&&`: the upper bound is skipped when the lower fails.
        (Value::Int(v), CaseExpr::To { left, right }) => {
            Ok(eval_int(left, ctx)? <= *v && *v <= eval_int(right, ctx)?)
        }
        (Value::Int(v), CaseExpr::Is { op, rhs }) => {
            let cmp = make_binary_expr(*op, Expr::Int(*v), rhs.clone())?;
            Ok(eval_int(&cmp, ctx)? != 0)
        }
        (Value::Str(s), CaseExpr::Normal(e)) => Ok(s.as_str() == comparison_str(e, ctx)?),
        (Value::Str(s), CaseExpr::To { left, right }) => {
            if comparison_str(left, ctx)?.as_ref() > s.as_str() {
                return Ok(false);
            }
            Ok(s.as_str() <= comparison_str(right, ctx)?.as_ref())
        }
        (Value::Str(s), CaseExpr::Is { op, rhs }) => {
            let cmp = make_binary_expr(*op, Expr::Str(s.as_str().into()), rhs.clone())?;
            Ok(eval_int(&cmp, ctx)? != 0)
        }
    }
}

fn erd_subscript(
    var_name: &str,
    dim: u8,
    key: &str,
    ctx: &EvalContext<'_>,
) -> Result<i64, EmueraError> {
    ctx.constant.erd_keyword_to_int(var_name, dim, key).ok_or_else(|| {
        EmueraError::code(format!("ERD変数{var_name}に\"{key}\"の定義がありません"))
    })
}

/// Constant-folds pure subexpressions (`IOperandTerm.Restructure`).
pub fn restructure(expr: Expr, ctx: &mut EvalContext<'_>) -> Result<Expr, EmueraError> {
    match expr {
        Expr::Int(_) | Expr::Str(_) | Expr::Null => Ok(expr),
        Expr::ErdStrArg(mut e) => {
            let inner = restructure(e.str_expr, ctx)?;
            if let Expr::Str(ref key) = inner {
                return Ok(Expr::Int(erd_subscript(&e.var_name, e.dim, key, ctx)?));
            }
            e.str_expr = inner;
            Ok(Expr::ErdStrArg(e))
        }
        Expr::VarStrArg {
            parent_code,
            arg_index,
            str_expr,
        } => {
            let inner = restructure(*str_expr, ctx)?;
            if let Expr::Str(ref key) = inner {
                let resolved = ctx.constant.keyword_to_int(parent_code, key, arg_index)?;
                return Ok(Expr::Int(resolved));
            }
            Ok(Expr::VarStrArg {
                parent_code,
                arg_index,
                str_expr: Box::new(inner),
            })
        }
        Expr::Var(mut v) => {
            let mut all_const = true;
            for i in 0..v.args.len() {
                let taken = std::mem::replace(&mut v.args[i], Expr::Null);
                let folded = restructure(taken, ctx)?;
                if let Expr::Int(val) = folded {
                    let check = !(i == 0 && v.is_chara)
                        && !matches!(
                            v.target,
                            VarTarget::Local {
                                code: VariableCode::ARG | VariableCode::ARGS,
                                ..
                            }
                        );
                    if check {
                        var_eval::check_single_index(&v, i, val, ctx)?;
                    }
                } else {
                    all_const = false;
                }
                v.args[i] = folded;
            }
            // C# __INT_MAX__Token / __INT_MIN__Token は CanRestructure = true (定数畳み込み対象)。
            // これを畳まないと `#DIM CONST X, 2 = 0, __INT_MAX__` が「配列の初期値には定数のみ」になる。
            match v.target {
                VarTarget::Builtin(VariableCode::__INT_MAX__) => return Ok(Expr::Int(i64::MAX)),
                VarTarget::Builtin(VariableCode::__INT_MIN__) => return Ok(Expr::Int(i64::MIN)),
                _ => {}
            }
            if v.is_const && !v.is_calc && all_const && !v.is_no_arg {
                return Ok(value_to_literal(var_eval::get_var_value(&v, ctx)?));
            }
            Ok(Expr::Var(v))
        }
        Expr::Unary { op, operand, ty } => {
            let inner = restructure(*operand, ctx)?;
            if !matches!(op, OperatorCode::Increment | OperatorCode::Decrement)
                && inner.is_const_literal()
            {
                let folded = Expr::Unary {
                    op,
                    operand: Box::new(inner),
                    ty,
                };
                return Ok(Expr::Int(eval_int(&folded, ctx)?));
            }
            Ok(Expr::Unary {
                op,
                operand: Box::new(inner),
                ty,
            })
        }
        Expr::UnaryAfter { op, operand } => {
            let inner = restructure(*operand, ctx)?;
            Ok(Expr::UnaryAfter {
                op,
                operand: Box::new(inner),
            })
        }
        Expr::Binary { op, lhs, rhs, ty } => {
            let l = restructure(*lhs, ctx)?;
            let r = restructure(*rhs, ctx)?;
            if l.is_const_literal() && r.is_const_literal() {
                let rebuilt = Expr::Binary {
                    op,
                    lhs: Box::new(l),
                    rhs: Box::new(r),
                    ty,
                };
                return Ok(value_to_literal(eval_expr(&rebuilt, ctx)?));
            }
            Ok(Expr::Binary {
                op,
                lhs: Box::new(l),
                rhs: Box::new(r),
                ty,
            })
        }
        Expr::Ternary(t) => {
            let c = restructure(t.cond, ctx)?;
            let th = restructure(t.then_expr, ctx)?;
            let el = restructure(t.else_expr, ctx)?;
            if let Expr::Int(cv) = c {
                return Ok(if cv != 0 { th } else { el });
            }
            Ok(Expr::Ternary(Box::new(TernaryExpr {
                cond: c,
                then_expr: th,
                else_expr: el,
                ty: t.ty,
            })))
        }
        Expr::StrForm(sf) => {
            let folded_sf = restructure_str_form(*sf, ctx)?;
            if let Some(s) = folded_sf.as_const_str() {
                Ok(Expr::Str(s.into()))
            } else {
                Ok(Expr::StrForm(Box::new(folded_sf)))
            }
        }
        Expr::BuiltinCall {
            id,
            mut args,
            return_type,
        } => {
            let can_fold = if id.has_unique_restructure() {
                methods::unique_restructure_builtin(id, &mut args, ctx)?
            } else {
                let mut all_const = id.can_restructure();
                for arg in &mut args {
                    if let Some(inner) = arg.take() {
                        let folded = restructure(inner, ctx)?;
                        if !folded.is_const_literal() {
                            all_const = false;
                        }
                        *arg = Some(folded);
                    }
                }
                all_const
            };
            if can_fold {
                return Ok(value_to_literal(methods::eval_builtin(id, &args, ctx)?));
            }
            Ok(Expr::BuiltinCall {
                id,
                args,
                return_type,
            })
        }
        Expr::UserCall(mut u) => {
            for arg in &mut u.args {
                if let Some(inner) = arg.take() {
                    *arg = Some(restructure(inner, ctx)?);
                }
            }
            Ok(Expr::UserCall(u))
        }
    }
}

fn restructure_str_form(
    sf: StrFormExpr,
    ctx: &mut EvalContext<'_>,
) -> Result<StrFormExpr, EmueraError> {
    if sf.parts.is_empty() {
        return Ok(sf);
    }
    let mut new_literals: Vec<Box<str>> = Vec::with_capacity(sf.literals.len());
    let mut new_parts = Vec::new();
    let mut pending_lit = sf.literals.first().map(|s| s.to_string()).unwrap_or_default();

    for (idx, part) in sf.parts.into_iter().enumerate() {
        let folded_part = match part {
            StrFormPart::IntExpr { expr, width, align } => {
                let e = restructure(*expr, ctx)?;
                let w = match width {
                    Some(we) => Some(Box::new(restructure(*we, ctx)?)),
                    None => None,
                };
                if e.is_const_literal() && w.as_ref().is_none_or(|x| x.is_const_literal()) {
                    let s = eval_str_form(
                        &StrFormExpr {
                            literals: Box::new([Box::from(""), Box::from("")]),
                            parts: Box::new([StrFormPart::IntExpr {
                                expr: Box::new(e),
                                width: w,
                                align,
                            }]),
                        },
                        ctx,
                    )?;
                    pending_lit.push_str(&s);
                    pending_lit.push_str(sf.literals.get(idx + 1).map(AsRef::as_ref).unwrap_or(""));
                    continue;
                }
                StrFormPart::IntExpr {
                    expr: Box::new(e),
                    width: w,
                    align,
                }
            }
            StrFormPart::StrExpr { expr, width, align } => {
                let e = restructure(*expr, ctx)?;
                let w = match width {
                    Some(we) => Some(Box::new(restructure(*we, ctx)?)),
                    None => None,
                };
                if e.is_const_literal() && w.as_ref().is_none_or(|x| x.is_const_literal()) {
                    let s = eval_str_form(
                        &StrFormExpr {
                            literals: Box::new([Box::from(""), Box::from("")]),
                            parts: Box::new([StrFormPart::StrExpr {
                                expr: Box::new(e),
                                width: w,
                                align,
                            }]),
                        },
                        ctx,
                    )?;
                    pending_lit.push_str(&s);
                    pending_lit.push_str(sf.literals.get(idx + 1).map(AsRef::as_ref).unwrap_or(""));
                    continue;
                }
                StrFormPart::StrExpr {
                    expr: Box::new(e),
                    width: w,
                    align,
                }
            }
            StrFormPart::Ternary { cond, left, right } => {
                let c = restructure(*cond, ctx)?;
                let l = restructure_str_form(left, ctx)?;
                let r = restructure_str_form(right, ctx)?;
                if let Expr::Int(cv) = c {
                    let branch = if cv != 0 { l } else { r };
                    if let Some(s) = branch.as_const_str() {
                        pending_lit.push_str(s);
                        pending_lit
                            .push_str(sf.literals.get(idx + 1).map(AsRef::as_ref).unwrap_or(""));
                        continue;
                    }
                    let empty = StrFormExpr {
                        literals: Box::new([Box::from("")]),
                        parts: Box::new([]),
                    };
                    let (left, right) = if cv != 0 {
                        (branch, empty)
                    } else {
                        (empty, branch)
                    };
                    StrFormPart::Ternary {
                        cond: Box::new(Expr::Int(cv)),
                        left,
                        right,
                    }
                } else {
                    StrFormPart::Ternary {
                        cond: Box::new(c),
                        left: l,
                        right: r,
                    }
                }
            }
            StrFormPart::TripleSymbol(k) => StrFormPart::TripleSymbol(k),
        };
        new_literals.push(std::mem::take(&mut pending_lit).into_boxed_str());
        new_parts.push(folded_part);
        pending_lit = sf.literals.get(idx + 1).map(|s| s.to_string()).unwrap_or_default();
    }
    new_literals.push(pending_lit.into_boxed_str());
    Ok(StrFormExpr {
        literals: new_literals.into_boxed_slice(),
        parts: new_parts.into_boxed_slice(),
    })
}

fn value_to_literal(v: Value) -> Expr {
    match v {
        Value::Int(i) => Expr::Int(i),
        Value::Str(s) => Expr::Str(s.into_boxed_str()),
    }
}

/// Native Emuera reports .NET's OverflowException as `System.OverflowException:{Message}`.
pub(crate) const DOTNET_OVERFLOW: &str = "System.OverflowException:算術演算の結果オーバーフローが発生しました。";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HeadlessConsoleQuery, IdentifierDictionary};
    use emuera_core::{Config, DiagnosticSink, ReplaceConfig, Sfmt19937, UseLanguage};
    use emuera_data::{ConstantData, GameBase, VariableData};

    #[test]
    fn str_form_preserves_sign_padding_and_language_columns() {
        let config = Config { use_language: UseLanguage::Japanese, ..Config::default() };
        let constant = ConstantData::default();
        let replace = ReplaceConfig::default();
        let vars = VariableData::new(GameBase::default(), &constant, &replace);
        let mut ctx = EvalContext {
            config: &config,
            replace: &replace,
            constant: &constant,
            vars: (&vars).into(),
            rng: &mut Sfmt19937::from_seed(0),
            idents: &IdentifierDictionary::new(&config, &constant),
            diag: &mut DiagnosticSink::new(0, false),
            console: &mut HeadlessConsoleQuery::default(),
            user_methods: None,
            current_function_key: None,
            private_var_defs: None,
            game_dir: None,
            position: None,
        };
        let form = StrFormExpr {
            literals: Box::new(["[".into(), "|".into(), "|".into(), "]".into()]),
            parts: Box::new([
                StrFormPart::IntExpr {
                    expr: Box::new(Expr::Int(i64::MIN)),
                    width: Some(Box::new(Expr::Int(22))),
                    align: Align::Right,
                },
                StrFormPart::StrExpr {
                    expr: Box::new(Expr::Str("字".into())),
                    width: Some(Box::new(Expr::Int(4))),
                    align: Align::Left,
                },
                StrFormPart::IntExpr {
                    expr: Box::new(Expr::Int(-7)),
                    width: Some(Box::new(Expr::Int(-2))),
                    align: Align::Left,
                },
            ]),
        };
        assert_eq!(eval_str_form(&form, &mut ctx).unwrap(), "[  -9223372036854775808|字  |-7]");
    }
}
