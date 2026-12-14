use crate::ast::{Expr, VarTarget};
use crate::eval::eval_int;
use crate::eval::eval_str;
use crate::ident::{IdentifierDictionary, ResolvedVariable};
use crate::methods::id::BuiltinMethodId;
use crate::methods::{check_fixed_types, check_min_max, optional_arg, require_arg};
use crate::value::{EvalContext, Value, ValueType};
use crate::var_eval;
use emuera_core::EmueraError;
use emuera_data::VariableCode;
use std::collections::HashSet;

pub fn check_args(
    id: BuiltinMethodId,
    name: &str,
    args: &[Option<Expr>],
    idents: &IdentifierDictionary,
) -> Result<(), EmueraError> {
    match id {
        BuiltinMethodId::Abs | BuiltinMethodId::Sqrt | BuiltinMethodId::Cbrt
        | BuiltinMethodId::Log | BuiltinMethodId::Log10 | BuiltinMethodId::Exponent
        | BuiltinMethodId::Sign => check_fixed_types(name, args, &[ValueType::Int]),

        BuiltinMethodId::Power => check_fixed_types(name, args, &[ValueType::Int, ValueType::Int]),
        BuiltinMethodId::Limit | BuiltinMethodId::InRange => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GetBit => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int])?;
            // C# checks only an unreduced SingleTerm here; `-1` is a unary-minus term, so
            // negative bits are reported at run time after the first argument is evaluated.
            if let Some(Some(Expr::Int(bit))) = args.get(1)
                && *bit > 63
            {
                return Err(EmueraError::code(format!(
                    "GETBIT関数の第２引数({bit})が範囲(０～６３)を超えています"
                )));
            }
            Ok(())
        }
        BuiltinMethodId::Rand => {
            check_min_max(name, args, 1, 2)?;
            if args.len() == 1 {
                require_arg(name, args, 0, ValueType::Int)?;
            } else {
                optional_arg(name, args, 0, ValueType::Int)?;
                require_arg(name, args, 1, ValueType::Int)?;
            }
            Ok(())
        }
        BuiltinMethodId::Min | BuiltinMethodId::Max => {
            if args.is_empty() {
                return Err(EmueraError::code(format!(
                    "{name}関数には少なくとも1つの引数が必要です"
                )));
            }
            for i in 0..args.len() {
                require_arg(name, args, i, ValueType::Int)?;
            }
            Ok(())
        }
        BuiltinMethodId::GroupMatch | BuiltinMethodId::NoSames | BuiltinMethodId::AllSames => {
            if args.len() < 2 {
                return Err(EmueraError::code(format!(
                    "{name}関数には少なくとも2つの引数が必要です"
                )));
            }
            let Some(first) = args[0].as_ref() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数は省略できません"
                )));
            };
            let base_ty = first.value_type();
            for i in 1..args.len() {
                require_arg(name, args, i, base_ty)?;
            }
            Ok(())
        }
        BuiltinMethodId::SumArray | BuiltinMethodId::SumCArray => {
            let is_chara_range = id == BuiltinMethodId::SumCArray;
            check_min_max(name, args, 1, 3)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if v.value_type != ValueType::Int {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が数値変数ではありません"
                )));
            }
            if is_chara_range && !v.is_chara {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数がキャラクタ変数ではありません"
                )));
            }
            if !is_chara_range && v.dimensions == 0 {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が配列変数ではありません"
                )));
            }
            optional_arg(name, args, 1, ValueType::Int)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            Ok(())
        }
        BuiltinMethodId::Match | BuiltinMethodId::CMatch => {
            let is_chara_range = id == BuiltinMethodId::CMatch;
            check_min_max(name, args, 2, 4)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if is_chara_range && !v.is_chara {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数がキャラクタ変数ではありません"
                )));
            }
            if !is_chara_range && v.dimensions > 1 {
                return Err(EmueraError::code(format!(
                    "{name}関数は二重配列・三重配列には対応していません"
                )));
            }
            if !is_chara_range && v.dimensions == 0 {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が配列変数ではありません"
                )));
            }
            require_arg(name, args, 1, v.value_type)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            optional_arg(name, args, 3, ValueType::Int)?;
            Ok(())
        }
        BuiltinMethodId::MaxArray
        | BuiltinMethodId::MaxCArray
        | BuiltinMethodId::MinArray
        | BuiltinMethodId::MinCArray => {
            let is_chara_range =
                matches!(id, BuiltinMethodId::MaxCArray | BuiltinMethodId::MinCArray);
            check_min_max(name, args, 1, 3)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if is_chara_range && !v.is_chara {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数がキャラクタ変数ではありません"
                )));
            }
            if v.value_type != ValueType::Int {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が数値変数ではありません"
                )));
            }
            if !is_chara_range && v.dimensions > 1 {
                return Err(EmueraError::code(format!(
                    "{name}関数は二重配列・三重配列には対応していません"
                )));
            }
            if !is_chara_range && v.dimensions != 1 {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が配列変数ではありません"
                )));
            }
            optional_arg(name, args, 1, ValueType::Int)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            Ok(())
        }
        BuiltinMethodId::InRangeArray | BuiltinMethodId::InRangeCArray => {
            let is_chara_range = id == BuiltinMethodId::InRangeCArray;
            check_min_max(name, args, 3, 5)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if is_chara_range && !v.is_chara {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数がキャラクタ変数ではありません"
                )));
            }
            if !is_chara_range && v.dimensions > 1 {
                return Err(EmueraError::code(format!(
                    "{name}関数は二重配列・三重配列には対応していません"
                )));
            }
            if !is_chara_range && v.dimensions != 1 {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が配列変数ではありません"
                )));
            }
            if v.value_type != ValueType::Int {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が数値型変数ではありません"
                )));
            }
            require_arg(name, args, 1, ValueType::Int)?;
            require_arg(name, args, 2, ValueType::Int)?;
            optional_arg(name, args, 3, ValueType::Int)?;
            optional_arg(name, args, 4, ValueType::Int)?;
            Ok(())
        }
        BuiltinMethodId::GetPalamLv | BuiltinMethodId::GetExpLv => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GetNum | BuiltinMethodId::ErdName => {
            check_min_max(name, args, 2, 3)?;
            if !matches!(args.first(), Some(Some(Expr::Var(_)))) {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数の型が正しくありません"
                )));
            }
            let key_type = if id == BuiltinMethodId::ErdName { ValueType::Int } else { ValueType::Str };
            require_arg(name, args, 1, key_type)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            Ok(())
        }
        BuiltinMethodId::GetNumB => {
            check_min_max(name, args, 2, 3)?;
            require_arg(name, args, 0, ValueType::Str)?;
            require_arg(name, args, 1, ValueType::Str)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            if let Some(Some(Expr::Str(var_name))) = args.first()
                && idents.resolve_variable(var_name, None, None)?.is_none()
            {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数名ではありません"
                )));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub fn eval(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    let val = match id {
        BuiltinMethodId::Abs => {
            let v = eval_arg_int(args, 0, ctx)?;
            if v == i64::MIN {
                return Err(EmueraError::code(format!(
                    "符号付き64bit整数の最小値({})に対して絶対値を取ることはできません",
                    i64::MIN
                )));
            }
            v.abs()
        }
        BuiltinMethodId::Sign => eval_arg_int(args, 0, ctx)?.signum(),
        BuiltinMethodId::Min => {
            let mut best = eval_arg_int(args, 0, ctx)?;
            for a in args.iter().skip(1).flatten() {
                best = best.min(eval_int(a, ctx)?);
            }
            best
        }
        BuiltinMethodId::Max => {
            let mut best = eval_arg_int(args, 0, ctx)?;
            for a in args.iter().skip(1).flatten() {
                best = best.max(eval_int(a, ctx)?);
            }
            best
        }
        BuiltinMethodId::Limit => {
            let v = eval_arg_int(args, 0, ctx)?;
            let min = eval_arg_int(args, 1, ctx)?;
            let max = eval_arg_int(args, 2, ctx)?;
            // C# GetLimitMethod checks `< min` first, so min wins when min > max.
            if v < min { min } else if v > max { max } else { v }
        }
        BuiltinMethodId::InRange => {
            let v = eval_arg_int(args, 0, ctx)?;
            let min = eval_arg_int(args, 1, ctx)?;
            let max = eval_arg_int(args, 2, ctx)?;
            i64::from(v >= min && v <= max)
        }
        BuiltinMethodId::Sqrt => {
            let v = eval_arg_int(args, 0, ctx)?;
            if v < 0 {
                return Err(EmueraError::code("SQRT関数の引数に負の値が指定されました"));
            }
            (v as f64).sqrt() as i64
        }
        BuiltinMethodId::Cbrt => {
            let v = eval_arg_int(args, 0, ctx)?;
            if v < 0 {
                return Err(EmueraError::code("CBRT関数の引数に負の値が指定されました"));
            }
            // C# CbrtMethod: (Int64)Math.Pow(v, 1.0 / 3.0), so CBRT(64) is 3.
            (v as f64).powf(1.0 / 3.0) as i64
        }
        BuiltinMethodId::Power => {
            let x = eval_arg_int(args, 0, ctx)?;
            let y = eval_arg_int(args, 1, ctx)?;
            checked_f64_to_i64((x as f64).powf(y as f64), "累乗")?
        }
        BuiltinMethodId::Log | BuiltinMethodId::Log10 => {
            let v = eval_arg_int(args, 0, ctx)?;
            if v <= 0 {
                return Err(EmueraError::code(
                    "対数関数の引数に0以下の値が指定されました",
                ));
            }
            let d = if id == BuiltinMethodId::Log {
                (v as f64).ln()
            } else {
                (v as f64).log10()
            };
            checked_f64_to_i64(d, "計算")?
        }
        BuiltinMethodId::Exponent => {
            let v = eval_arg_int(args, 0, ctx)?;
            checked_f64_to_i64((v as f64).exp(), "計算")?
        }
        BuiltinMethodId::GetBit => {
            let n = eval_arg_int(args, 0, ctx)?;
            let m = eval_arg_int(args, 1, ctx)?;
            if !(0..=63).contains(&m) {
                return Err(EmueraError::code(format!(
                    "GETBIT関数の第２引数({m})が範囲(０～６３)を超えています"
                )));
            }
            (n >> (m as u32)) & 1
        }
        BuiltinMethodId::Rand => {
            let (min, max) = if args.len() == 1 {
                (0, eval_arg_int(args, 0, ctx)?)
            } else {
                let min = match args[0].as_ref() {
                    Some(e) => eval_int(e, ctx)?,
                    None => 0,
                };
                let max = eval_arg_int(args, 1, ctx)?;
                (min, max)
            };
            if max <= min {
                return Err(EmueraError::code(if min == 0 {
                    format!("RANDの最大値に0以下の値({max})が指定されました")
                } else {
                    format!("RANDの最大値に最小値以下の値({max})が指定されました")
                }));
            }
            let span = (max as i128 - min as i128) as u64;
            let offset = ctx.rng.next_u64() % span;
            (min as i128 + offset as i128) as i64
        }
        BuiltinMethodId::GroupMatch => {
            let mut count = 0i64;
            let first = args[0].as_ref().unwrap();
            if first.value_type() == ValueType::Int {
                let base = eval_int(first, ctx)?;
                for a in args.iter().skip(1).flatten() {
                    if eval_int(a, ctx)? == base {
                        count += 1;
                    }
                }
            } else {
                let base = eval_str(first, ctx)?;
                for a in args.iter().skip(1).flatten() {
                    if eval_str(a, ctx)? == base {
                        count += 1;
                    }
                }
            }
            count
        }
        // C# NosamesMethod evaluates every argument before checking for duplicates.
        BuiltinMethodId::NoSames => {
            let first = args[0].as_ref().unwrap();
            let mut distinct = true;
            if first.value_type() == ValueType::Int {
                let mut seen = HashSet::with_capacity(args.len());
                for a in args.iter().flatten() {
                    distinct &= seen.insert(eval_int(a, ctx)?);
                }
            } else {
                let mut seen = HashSet::with_capacity(args.len());
                for a in args.iter().flatten() {
                    distinct &= seen.insert(eval_str(a, ctx)?);
                }
            }
            i64::from(distinct)
        }
        BuiltinMethodId::AllSames => {
            let first = args[0].as_ref().unwrap();
            if first.value_type() == ValueType::Int {
                let base = eval_int(first, ctx)?;
                for a in args.iter().skip(1).flatten() {
                    if eval_int(a, ctx)? != base {
                        return Ok(Value::Int(0));
                    }
                }
            } else {
                let base = eval_str(first, ctx)?;
                for a in args.iter().skip(1).flatten() {
                    if eval_str(a, ctx)? != base {
                        return Ok(Value::Int(0));
                    }
                }
            }
            1
        }
        BuiltinMethodId::SumArray => {
            let vref = expect_var(args[0].as_ref())?;
            let start = opt_int(args, 1, ctx)?.unwrap_or(0);
            let end = match opt_int(args, 2, ctx)? {
                Some(v) => v,
                None => var_eval::var_last_length(vref, ctx)? as i64,
            };
            let prefix = eval_prefix_checked(vref, ctx)?;
            var_eval::check_array_range(vref, &prefix, start, end, "SUMARRAY", 2, 3, ctx)?;
            var_eval::sum_array(vref, &prefix, start, end, ctx)?
        }
        BuiltinMethodId::SumCArray => {
            let vref = expect_var(args[0].as_ref())?;
            let start = opt_int(args, 1, ctx)?.unwrap_or(0);
            let chara_num = ctx.vars.characters.len() as i64;
            let end = opt_int(args, 2, ctx)?.unwrap_or(chara_num);
            let elem = eval_elem_for_chara(vref, ctx)?;
            if start >= chara_num || start < 0 || end > chara_num || end < 0 {
                return Err(EmueraError::code(format!(
                    "SUMCARRAY関数の範囲指定がキャラクタ配列の範囲を超えています({start}～{end})"
                )));
            }
            var_eval::sum_carray(vref, &elem, start, end, ctx)?
        }
        // C# MatchMethod: start, end, the variable's indices, the range check, then the target.
        BuiltinMethodId::Match => {
            let vref = expect_var(args[0].as_ref())?;
            let start = opt_int(args, 2, ctx)?.unwrap_or(0);
            let end = match opt_int(args, 3, ctx)? {
                Some(v) => v,
                None => var_eval::var_last_length(vref, ctx)? as i64,
            };
            let prefix = eval_prefix_checked(vref, ctx)?;
            var_eval::check_array_range(vref, &prefix, start, end, "MATCH", 3, 4, ctx)?;
            let target = crate::eval::eval_expr(args[1].as_ref().unwrap(), ctx)?;
            var_eval::match_array(vref, &prefix, &target, start, end, ctx)?
        }
        BuiltinMethodId::CMatch => {
            let vref = expect_var(args[0].as_ref())?;
            let start = opt_int(args, 2, ctx)?.unwrap_or(0);
            let chara_num = ctx.vars.characters.len() as i64;
            let end = opt_int(args, 3, ctx)?.unwrap_or(chara_num);
            let elem = eval_elem_for_chara(vref, ctx)?;
            if start >= chara_num || start < 0 || end > chara_num || end < 0 {
                return Err(EmueraError::code(format!(
                    "CMATCH関数の範囲指定がキャラクタ配列の範囲を超えています({start}～{end})"
                )));
            }
            let target = crate::eval::eval_expr(args[1].as_ref().unwrap(), ctx)?;
            var_eval::cmatch(vref, &elem, &target, start, end, ctx)?
        }
        BuiltinMethodId::MaxArray | BuiltinMethodId::MinArray => {
            let is_max = id == BuiltinMethodId::MaxArray;
            let fname = if is_max { "MAXARRAY" } else { "MINARRAY" };
            let vref = expect_var(args[0].as_ref())?;
            let start = opt_int(args, 1, ctx)?.unwrap_or(0);
            let end = match opt_int(args, 2, ctx)? {
                Some(v) => v,
                None => var_eval::var_last_length(vref, ctx)? as i64,
            };
            let prefix = eval_prefix_checked(vref, ctx)?;
            var_eval::check_array_range(vref, &prefix, start, end, fname, 2, 3, ctx)?;
            var_eval::max_min_array(vref, &prefix, start, end, is_max, ctx)?
        }
        BuiltinMethodId::MaxCArray | BuiltinMethodId::MinCArray => {
            let is_max = id == BuiltinMethodId::MaxCArray;
            let fname = if is_max { "MAXCARRAY" } else { "MINCARRAY" };
            let vref = expect_var(args[0].as_ref())?;
            let start = opt_int(args, 1, ctx)?.unwrap_or(0);
            let chara_num = ctx.vars.characters.len() as i64;
            let end = opt_int(args, 2, ctx)?.unwrap_or(chara_num);
            let elem = eval_elem_for_chara(vref, ctx)?;
            if start >= chara_num || start < 0 || end > chara_num || end < 0 {
                return Err(EmueraError::code(format!(
                    "{fname}関数の範囲指定がキャラクタ配列の範囲を超えています({start}～{end})"
                )));
            }
            var_eval::max_min_carray(vref, &elem, start, end, is_max, ctx)?
        }
        BuiltinMethodId::InRangeArray => {
            let vref = expect_var(args[0].as_ref())?;
            let min = eval_arg_int(args, 1, ctx)?;
            let max = eval_arg_int(args, 2, ctx)?;
            let start = opt_int(args, 3, ctx)?.unwrap_or(0);
            let end = match opt_int(args, 4, ctx)? {
                Some(v) => v,
                None => var_eval::var_last_length(vref, ctx)? as i64,
            };
            let prefix = eval_prefix_checked(vref, ctx)?;
            var_eval::check_array_range(vref, &prefix, start, end, "INRANGEARRAY", 4, 5, ctx)?;
            var_eval::in_range_array(vref, &prefix, min, max, start, end, ctx)?
        }
        BuiltinMethodId::InRangeCArray => {
            let vref = expect_var(args[0].as_ref())?;
            let min = eval_arg_int(args, 1, ctx)?;
            let max = eval_arg_int(args, 2, ctx)?;
            let start = opt_int(args, 3, ctx)?.unwrap_or(0);
            let chara_num = ctx.vars.characters.len() as i64;
            let end = opt_int(args, 4, ctx)?.unwrap_or(chara_num);
            let elem = eval_elem_for_chara(vref, ctx)?;
            if start >= chara_num || start < 0 || end > chara_num || end < 0 {
                return Err(EmueraError::code(format!(
                    "INRANGECARRAY関数の範囲指定がキャラクタ配列の範囲を超えています({start}～{end})"
                )));
            }
            var_eval::in_range_carray(vref, &elem, min, max, start, end, ctx)?
        }
        BuiltinMethodId::GetPalamLv => {
            let v = eval_arg_int(args, 0, ctx)?;
            let max_lv = eval_arg_int(args, 1, ctx)?;
            var_eval::get_palam_lv(v, max_lv, ctx)?
        }
        BuiltinMethodId::GetExpLv => {
            let v = eval_arg_int(args, 0, ctx)?;
            let max_lv = eval_arg_int(args, 1, ctx)?;
            var_eval::get_exp_lv(v, max_lv, ctx)?
        }
        BuiltinMethodId::GetNum => {
            let vref = expect_var(args[0].as_ref())?;
            let key = eval_str(args[1].as_ref().unwrap(), ctx)?;
            let dim = opt_int(args, 2, ctx)?;
            match &vref.target {
                VarTarget::Builtin(code) | VarTarget::Local { code, .. } => {
                    builtin_keyword(*code, &key, dim, ctx)
                }
                VarTarget::UserGlobal { name, .. } | VarTarget::UserChara { name, .. } => {
                    erd_keyword(name, vref.dimensions, &key, dim, ctx)
                }
                VarTarget::UserPrivate { .. } => -1,
            }
        }
        BuiltinMethodId::GetNumB => {
            // C# GetnumBMethod resolves the variable before reading the key, and its error
            // message evaluates the first argument a second time.
            let var_name = eval_str(args[0].as_ref().unwrap(), ctx)?;
            let resolved = ctx.idents.resolve_variable(&var_name, None, None)?;
            if resolved.is_none() {
                let again = eval_str(args[0].as_ref().unwrap(), ctx)?;
                return Err(EmueraError::code(format!(
                    "GETNUMBの1番目の引数(\"{again}\")が変数名ではありません"
                )));
            }
            let key = eval_str(args[1].as_ref().unwrap(), ctx)?;
            let dim = opt_int(args, 2, ctx)?;
            match resolved {
                Some(ResolvedVariable::Builtin(code) | ResolvedVariable::Local(code)) => {
                    builtin_keyword(code, &key, dim, ctx)
                }
                Some(ResolvedVariable::UserGlobal(def) | ResolvedVariable::UserChara { def, .. }) => {
                    erd_keyword(&def.name, def.lengths.len() as u8, &key, dim, ctx)
                }
                Some(ResolvedVariable::UserPrivate(_)) => -1,
                None => {
                    return Err(EmueraError::code(format!(
                        "GETNUMBの1番目の引数(\"{var_name}\")が変数名ではありません"
                    )));
                }
            }
        }
        BuiltinMethodId::ErdName => {
            let var = expect_var(args[0].as_ref())?;
            let index = usize::try_from(eval_arg_int(args, 1, ctx)?).ok();
            let dim = opt_int(args, 2, ctx)?;
            let name = match &var.target {
                VarTarget::UserGlobal { name, .. } | VarTarget::UserChara { name, .. }
                    if ctx.config.use_erd =>
                {
                    index.zip(erd_dimension(var.dimensions, dim))
                        .and_then(|(index, dim)| ctx.constant.erd_int_to_name(name, dim, index))
                        .unwrap_or_default()
                }
                _ => "",
            };
            return Ok(Value::Str(name.to_owned()));
        }
        _ => return Err(EmueraError::exe("math::eval called with non-math method")),
    };
    Ok(Value::Int(val))
}

fn builtin_keyword(code: VariableCode, key: &str, dim: Option<i64>, ctx: &EvalContext<'_>) -> i64 {
    let index = match (code, dim) {
        (VariableCode::CDFLAG, Some(dim @ 1..=2)) => dim as i32,
        (VariableCode::CDFLAG, _) | (_, Some(_)) => return -1,
        (_, None) => -1,
    };
    ctx.constant.try_keyword_to_int(code, key, index).unwrap_or(-1)
}

fn erd_dimension(dimensions: u8, dim: Option<i64>) -> Option<u8> {
    match (dimensions, dim) {
        (1, None) => Some(1),
        (2..=3, Some(dim)) if (1..=i64::from(dimensions)).contains(&dim) => Some(dim as u8),
        _ => None,
    }
}

fn erd_keyword(name: &str, dimensions: u8, key: &str, dim: Option<i64>, ctx: &EvalContext<'_>) -> i64 {
    if !ctx.config.use_erd {
        return -1;
    }
    erd_dimension(dimensions, dim)
        .and_then(|dim| ctx.constant.erd_keyword_to_int(name, dim, key))
        .unwrap_or(-1)
}

fn eval_arg_int(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    eval_int(args[idx].as_ref().unwrap(), ctx)
}

fn opt_int(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<Option<i64>, EmueraError> {
    match args.get(idx).and_then(|a| a.as_ref()) {
        Some(e) => Ok(Some(eval_int(e, ctx)?)),
        None => Ok(None),
    }
}

fn expect_var(opt: Option<&Expr>) -> Result<&crate::ast::VariableRef, EmueraError> {
    match opt {
        Some(Expr::Var(v)) => Ok(v),
        _ => Err(EmueraError::exe("変数引数が期待されました")),
    }
}

/// C# PowerMethod ("累乗結果…") and LOG/EXPONENT ("計算値…" / "計算結果(…)…"), with the
/// value printed by .NET `double.ToString()`.
pub fn checked_f64_to_i64(d: f64, label: &str) -> Result<i64, EmueraError> {
    let head = if label == "累乗" { "累乗結果" } else { "計算値" };
    if d.is_nan() {
        return Err(EmueraError::code(format!("{head}が非数値です")));
    }
    if d.is_infinite() {
        return Err(EmueraError::code(format!("{head}が無限大です")));
    }
    if d >= (i64::MAX as f64) || d <= (i64::MIN as f64) {
        return Err(EmueraError::code(format!(
            "{label}結果({})が64ビット符号付き整数の範囲外です",
            emuera_core::dotnet_double_to_string(d)
        )));
    }
    Ok(d as i64)
}

pub(crate) fn eval_prefix_for_array(
    vref: &crate::ast::VariableRef,
    ctx: &mut EvalContext<'_>,
) -> Result<Vec<i64>, EmueraError> {
    if vref.is_no_arg {
        return Err(EmueraError::code(format!(
            "変数{}に必要な引数が不足しています",
            vref.name()
        )));
    }
    let keep = match (vref.is_chara, vref.dimensions) {
        (true, 1) => 1,
        (true, 2) => 2,
        (false, 1) => 0,
        (false, 2) => 1,
        (false, 3) => 2,
        _ => 0,
    };
    let mut out = Vec::with_capacity(keep);
    for arg in vref.args.iter().take(keep) {
        out.push(eval_int(arg, ctx)?);
    }
    Ok(out)
}

/// C# `VariableTerm.GetFixedVariableTerm` + `CheckElement` for the array functions
/// (SUMARRAY / MATCH / MAXARRAY / MINARRAY / INRANGEARRAY / FINDELEMENT): every index is
/// evaluated in order (including the iterated one) and validated; returns the fixed prefix.
pub(crate) fn eval_prefix_checked(
    vref: &crate::ast::VariableRef,
    ctx: &mut EvalContext<'_>,
) -> Result<Vec<i64>, EmueraError> {
    let mut prefix = eval_prefix_for_array(vref, ctx)?;
    let keep = prefix.len();
    for (pos, arg) in vref.args.iter().enumerate().skip(keep) {
        let v = eval_int(arg, ctx)?;
        var_eval::check_single_index(vref, pos, v, ctx)?;
    }
    prefix.truncate(keep);
    Ok(prefix)
}

pub(crate) fn eval_elem_for_chara(
    vref: &crate::ast::VariableRef,
    ctx: &mut EvalContext<'_>,
) -> Result<Vec<i64>, EmueraError> {
    match vref.dimensions {
        0 => Ok(Vec::new()),
        1 => {
            if vref.is_no_arg {
                Ok(vec![0])
            } else {
                // C# GetFixedVariableTerm also evaluates the (ignored) character index.
                eval_int(&vref.args[0], ctx)?;
                Ok(vec![eval_int(&vref.args[1], ctx)?])
            }
        }
        2 => {
            if vref.is_no_arg {
                Ok(vec![0, 0])
            } else {
                eval_int(&vref.args[0], ctx)?;
                Ok(vec![
                    eval_int(&vref.args[1], ctx)?,
                    eval_int(&vref.args[2], ctx)?,
                ])
            }
        }
        _ => Ok(Vec::new()),
    }
}
