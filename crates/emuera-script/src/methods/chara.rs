use crate::VarLengths;
use crate::ast::{Expr, VariableRef};
use crate::eval::{eval_int, eval_str};
use crate::ident::{IdentifierDictionary, ResolvedVariable};
use crate::methods::id::BuiltinMethodId;
use crate::methods::math::{eval_elem_for_chara, eval_prefix_checked};
use crate::methods::{check_fixed_types, check_min_max, optional_arg, require_arg};
use crate::value::{EvalContext, Value, ValueType};
use crate::var_eval::{self, CsvIntField, CsvStrField};
use emuera_core::EmueraError;
use crate::regex_util;

pub fn check_args(
    id: BuiltinMethodId,
    name: &str,
    args: &[Option<Expr>],
    _idents: &IdentifierDictionary,
) -> Result<(), EmueraError> {
    match id {
        BuiltinMethodId::ExistCsv => {
            check_min_max(name, args, 1, 2)?;
            csv_int_arg(name, args, 0, true)?;
            csv_int_arg(name, args, 1, false)
        }
        BuiltinMethodId::GetChara => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Int)?;
            optional_arg(name, args, 1, ValueType::Int)
        }
        BuiltinMethodId::GetSpChara => check_fixed_types(name, args, &[ValueType::Int]),
        BuiltinMethodId::GetCsvNoByName
        | BuiltinMethodId::GetCsvNoByCallName
        | BuiltinMethodId::GetCsvNoByNickName
        | BuiltinMethodId::GetCsvNoByMasterName => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::CsvName
        | BuiltinMethodId::CsvCallName
        | BuiltinMethodId::CsvNickName
        | BuiltinMethodId::CsvMasterName => {
            check_min_max(name, args, 1, 2)?;
            csv_int_arg(name, args, 0, true)?;
            csv_int_arg(name, args, 1, false)
        }
        BuiltinMethodId::CsvCStr
        | BuiltinMethodId::CsvBase
        | BuiltinMethodId::CsvAbl
        | BuiltinMethodId::CsvMark
        | BuiltinMethodId::CsvExp
        | BuiltinMethodId::CsvRelation
        | BuiltinMethodId::CsvTalent
        | BuiltinMethodId::CsvCFlag
        | BuiltinMethodId::CsvEquip
        | BuiltinMethodId::CsvJuel => {
            check_min_max(name, args, 2, 3)?;
            csv_int_arg(name, args, 0, true)?;
            csv_int_arg(name, args, 1, true)?;
            csv_int_arg(name, args, 2, false)
        }
        BuiltinMethodId::FindChara | BuiltinMethodId::FindLastChara => {
            check_min_max(name, args, 2, 4)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if v.is_calc {
                return Err(EmueraError::code(format!(
                    "{name}関数に擬似変数{}は使用できません",
                    v.name()
                )));
            }
            if !v.is_chara {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数がキャラクタ変数ではありません"
                )));
            }
            if v.dimensions > 0 && v.is_no_arg {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の配列変数{}に引数が指定されていません",
                    v.name()
                )));
            }
            require_arg(name, args, 1, v.value_type)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            optional_arg(name, args, 3, ValueType::Int)
        }
        BuiltinMethodId::VarSize => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Str)?;
            optional_arg(name, args, 1, ValueType::Int)
        }
        BuiltinMethodId::FindElement | BuiltinMethodId::FindLastElement => {
            check_min_max(name, args, 2, 5)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if v.is_calc {
                return Err(EmueraError::code(format!(
                    "{name}関数に擬似変数{}は使用できません",
                    v.name()
                )));
            }
            if v.dimensions == 0 {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が配列変数ではありません"
                )));
            }
            // C# `FindElementMethod.CheckArgumentType` accepts up to 5 args (optional int 5th arg)
            // for both integer and string arrays.
            require_arg(name, args, 1, v.value_type)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            optional_arg(name, args, 3, ValueType::Int)?;
            optional_arg(name, args, 4, ValueType::Int)
        }
        BuiltinMethodId::ArrayMSort => {
            check_min_max(name, args, 1, usize::MAX)?;
            for (i, arg) in args.iter().enumerate() {
                let Some(Expr::Var(v)) = arg.as_ref() else {
                    return Err(EmueraError::code(format!(
                        "{name}関数の{}番目の引数が変数ではありません",
                        i + 1
                    )));
                };
                if v.is_calc || v.is_chara || v.dimensions == 0 || (i == 0 && v.dimensions != 1) || v.is_const {
                    return Err(EmueraError::code(format!(
                        "{name}関数の{}番目の引数にソートできない変数が指定されました",
                        i + 1
                    )));
                }
            }
            Ok(())
        }
        _ => Err(EmueraError::exe(format!(
            "chara::check_args called with non-chara method {name}"
        ))),
    }
}

pub fn eval(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    match id {
        BuiltinMethodId::GetChara => {
            // C# GetcharaMethod: without CompatiSPChara the second argument is not evaluated.
            // With it, only non-SP characters match unless the flag allows an SP fallback.
            let no = eval_int_arg(args, 0, ctx)?;
            if !ctx.config.compati_sp_chara {
                return Ok(Value::Int(var_eval::get_chara(no, ctx)));
            }
            let check_sp = opt_int(args, 1, ctx)?.unwrap_or(0) != 0;
            let mut idx = var_eval::get_chara_use_sp(no, false, ctx);
            if idx == -1 && check_sp {
                idx = var_eval::get_chara_use_sp(no, true, ctx);
            }
            Ok(Value::Int(idx))
        }
        BuiltinMethodId::GetSpChara => {
            sp_guard(true, ctx)?;
            let no = eval_int_arg(args, 0, ctx)?;
            Ok(Value::Int(var_eval::get_chara_use_sp(no, true, ctx)))
        }
        BuiltinMethodId::ExistCsv => {
            let no = eval_int_arg(args, 0, ctx)?;
            let sp = opt_int(args, 1, ctx)?.unwrap_or(0) != 0;
            sp_guard(sp, ctx)?;
            Ok(Value::Int(var_eval::exist_csv(no, sp, ctx)))
        }
        BuiltinMethodId::GetCsvNoByName
        | BuiltinMethodId::GetCsvNoByCallName
        | BuiltinMethodId::GetCsvNoByNickName
        | BuiltinMethodId::GetCsvNoByMasterName => {
            let target = eval_str_arg(args, 0, ctx)?;
            // Emuera.NET は番号順に並べたテンプレートを逆順に辞書へ入れるため、同名なら最小の番号が残る。
            let no = ctx
                .constant
                .character_templates
                .iter()
                .filter(|tmpl| {
                    let field = match id {
                        BuiltinMethodId::GetCsvNoByName => &tmpl.name,
                        BuiltinMethodId::GetCsvNoByCallName => &tmpl.callname,
                        BuiltinMethodId::GetCsvNoByNickName => &tmpl.nickname,
                        _ => &tmpl.mastername,
                    };
                    field.as_deref() == Some(target.as_str())
                })
                .map(|tmpl| tmpl.no)
                .min()
                .unwrap_or(-1);
            Ok(Value::Int(no))
        }
        BuiltinMethodId::CsvName
        | BuiltinMethodId::CsvCallName
        | BuiltinMethodId::CsvNickName
        | BuiltinMethodId::CsvMasterName => {
            let field = match id {
                BuiltinMethodId::CsvName => CsvStrField::Name,
                BuiltinMethodId::CsvCallName => CsvStrField::CallName,
                BuiltinMethodId::CsvNickName => CsvStrField::NickName,
                BuiltinMethodId::CsvMasterName => CsvStrField::MasterName,
                _ => unreachable!(),
            };
            let no = eval_int_arg(args, 0, ctx)?;
            let sp = opt_int(args, 1, ctx)?.unwrap_or(0) != 0;
            sp_guard(sp, ctx)?;
            Ok(Value::Str(var_eval::csv_str(no, field, sp, 0, ctx)?))
        }
        BuiltinMethodId::CsvCStr => {
            let no = eval_int_arg(args, 0, ctx)?;
            let idx = eval_int_arg(args, 1, ctx)?;
            let sp = opt_int(args, 2, ctx)?.unwrap_or(0) != 0;
            sp_guard(sp, ctx)?;
            Ok(Value::Str(var_eval::csv_str(
                no,
                CsvStrField::CStr,
                sp,
                idx,
                ctx,
            )?))
        }
        BuiltinMethodId::CsvBase
        | BuiltinMethodId::CsvAbl
        | BuiltinMethodId::CsvMark
        | BuiltinMethodId::CsvExp
        | BuiltinMethodId::CsvRelation
        | BuiltinMethodId::CsvTalent
        | BuiltinMethodId::CsvCFlag
        | BuiltinMethodId::CsvEquip
        | BuiltinMethodId::CsvJuel => {
            let field = match id {
                BuiltinMethodId::CsvBase => CsvIntField::Base,
                BuiltinMethodId::CsvAbl => CsvIntField::Abl,
                BuiltinMethodId::CsvMark => CsvIntField::Mark,
                BuiltinMethodId::CsvExp => CsvIntField::Exp,
                BuiltinMethodId::CsvRelation => CsvIntField::Relation,
                BuiltinMethodId::CsvTalent => CsvIntField::Talent,
                BuiltinMethodId::CsvCFlag => CsvIntField::CFlag,
                BuiltinMethodId::CsvEquip => CsvIntField::Equip,
                BuiltinMethodId::CsvJuel => CsvIntField::Juel,
                _ => unreachable!(),
            };
            let no = eval_int_arg(args, 0, ctx)?;
            let idx = eval_int_arg(args, 1, ctx)?;
            let sp = opt_int(args, 2, ctx)?.unwrap_or(0) != 0;
            sp_guard(sp, ctx)?;
            Ok(Value::Int(var_eval::csv_int(no, field, sp, idx, ctx)?))
        }
        BuiltinMethodId::FindChara | BuiltinMethodId::FindLastChara => {
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::exe("FINDCHARAの変数引数が不正です"));
            };
            // C# FindcharaMethod: element, start, end, range check, then the target. The C#
            // message drops the function name ("関数の第3引数…").
            let elem = eval_elem_for_chara(v, ctx)?;
            let chara_len = ctx.vars.characters.len() as i64;
            let start = opt_int(args, 2, ctx)?.unwrap_or(0);
            let end = opt_int(args, 3, ctx)?.unwrap_or(chara_len);
            if start < 0 || start >= chara_len {
                return Err(EmueraError::code(format!(
                    "関数の第3引数({start})はキャラクタ位置の範囲外です"
                )));
            }
            if end < 0 || end > chara_len {
                return Err(EmueraError::code(format!(
                    "関数の第4引数({end})はキャラクタ位置の範囲外です"
                )));
            }
            let target = match v.value_type {
                ValueType::Int => Value::Int(eval_int_arg(args, 1, ctx)?),
                ValueType::Str => Value::Str(eval_str_arg(args, 1, ctx)?),
            };
            let is_last = id == BuiltinMethodId::FindLastChara;
            let found = var_eval::find_chara(v, &elem, &target, start, end, is_last, ctx)?;
            Ok(Value::Int(found))
        }
        BuiltinMethodId::VarSize => {
            let var_name = eval_str_arg(args, 0, ctx)?;
            let first_dim = i64::from(ctx.config.varsize_dim_config);
            // C# resolves the variable before it evaluates the dimension argument, and its
            // "not a variable name" message evaluates the first argument once more.
            let lens = match resolve_var_lengths(&var_name, ctx) {
                Err(e) if e.to_string().starts_with("VARSIZEの1番目の引数(") => {
                    let again = eval_str_arg(args, 0, ctx)?;
                    return Err(EmueraError::code(format!("VARSIZEの1番目の引数(\"{again}\")が変数名ではありません")));
                }
                r => r?,
            };
            let dim = opt_int(args, 1, ctx)?.unwrap_or(first_dim);
            if lens.is_empty() {
                return Err(EmueraError::code(format!(
                    "配列型でない変数{var_name}にVARSIZEを使用しました"
                )));
            }
            // C# casts the dimension with `(int)` before VariableToken.GetLength(dimension).
            let index = (dim.wrapping_sub(first_dim)) as i32;
            if index < 0 || index as usize >= lens.len() {
                let resolved = ctx.idents.resolve_variable(&var_name, None, ctx.private_var_defs);
                let is_chara = matches!(resolved, Ok(Some(ResolvedVariable::UserChara { .. })))
                    || matches!(resolved, Ok(Some(ResolvedVariable::Builtin(code))) if code.is_chara());
                // Character and user-defined variables index their size array directly
                // (`dimension < sizes.Length`), so a negative dimension throws
                // IndexOutOfRangeException; built-in and local arrays compare with `==`.
                let is_user = !matches!(resolved, Ok(Some(ResolvedVariable::Builtin(_) | ResolvedVariable::Local(_))));
                if index < 0 && (is_chara || is_user) {
                    return Err(EmueraError::index_out_of_range());
                }
                let kind = if is_chara { "配列型変数のキャラ変数" } else { "配列型変数" };
                return Err(EmueraError::code(format!(
                    "{kind}{var_name}の存在しない次元の長さを取得しようとしました"
                )));
            }
            Ok(Value::Int(lens[index as usize] as i64))
        }
        BuiltinMethodId::FindElement | BuiltinMethodId::FindLastElement => {
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::exe("FINDELEMENTの変数引数が不正です"));
            };
            // C# FindElementMethod: start, end, exact flag, then the variable's indices.
            let last_len = var_eval::var_last_length(v, ctx)? as i64;
            let start = opt_int(args, 2, ctx)?.unwrap_or(0);
            let end = opt_int(args, 3, ctx)?.unwrap_or(last_len);
            let is_exact = opt_int(args, 4, ctx)?.unwrap_or(0) != 0;
            let prefix = eval_prefix_checked(v, ctx)?;
            let fn_name = id.canonical_name();
            var_eval::check_array_range(v, &prefix, start, end, fn_name, 3, 4, ctx)?;
            let is_last = id == BuiltinMethodId::FindLastElement;
            let found = match v.value_type {
                ValueType::Int => {
                    let target = eval_int_arg(args, 1, ctx)?;
                    var_eval::find_element_int(v, &prefix, target, start, end, is_last, ctx)?
                }
                ValueType::Str => {
                    let pattern = eval_str_arg(args, 1, ctx)?;
                    // C# FindElementMethod drops the .NET detail.
                    let re = regex_util::compile_with(&pattern, |_, _| {
                        "第2引数が正規表現として不正です".to_owned()
                    })?;
                    var_eval::find_element_regex(
                        v, &prefix, &re, start, end, is_exact, is_last, ctx,
                    )?
                }
            };
            Ok(Value::Int(found))
        }
        BuiltinMethodId::ArrayMSort => {
            let mut vars: Vec<&VariableRef> = Vec::with_capacity(args.len());
            for arg in args {
                let Some(Expr::Var(v)) = arg.as_ref() else {
                    return Err(EmueraError::exe("ARRAYMSORTの変数引数が不正です"));
                };
                vars.push(v);
            }
            Ok(Value::Int(var_eval::array_msort(&vars, ctx)?))
        }
        _ => Err(EmueraError::exe("chara::eval called with non-chara method")),
    }
}

fn resolve_var_lengths(var_name: &str, ctx: &EvalContext<'_>) -> Result<VarLengths, EmueraError> {
    if let Some(resolved) = ctx
        .idents
        .resolve_variable(var_name, None, ctx.private_var_defs)?
    {
        return match resolved {
            ResolvedVariable::Builtin(code) => var_eval::builtin_var_lengths(code, ctx),
            ResolvedVariable::Local(code) => {
                Ok(var_eval::local_var_lengths(code, None, u32::MAX, ctx))
            }
            ResolvedVariable::UserGlobal(def) | ResolvedVariable::UserChara { def, .. } => {
                Ok(def.lengths.into())
            }
            // A `#DIM(S) REF x, 0` parameter is declared with placeholder sizes; the bound
            // array's real lengths live in the invoker's frame.
            ResolvedVariable::UserPrivate(def) => {
                let (invoker, env) = ctx.split_user_ref();
                Ok(invoker
                    .and_then(|inv| inv.private_var_lengths(var_name, &env).ok())
                    .unwrap_or_else(|| def.lengths.into()))
            }
        };
    }
    {
        let (invoker, env) = ctx.split_user_ref();
        if let Some(invoker) = invoker
            && let Ok(lens) = invoker.private_var_lengths(var_name, &env)
        {
            return Ok(lens);
        }
    }
    Err(EmueraError::code(format!(
        "VARSIZEの1番目の引数(\"{var_name}\")が変数名ではありません"
    )))
}

fn eval_int_arg(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    eval_int(args[idx].as_ref().unwrap(), ctx)
}

fn eval_str_arg(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<String, EmueraError> {
    eval_str(args[idx].as_ref().unwrap(), ctx)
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

/// C# Creator.Method.cs (GETSPCHARA, CSV*, EXISTCSV): SP character access needs the
/// CompatiSPChara option ("SPキャラを使用する").
fn sp_guard(sp: bool, ctx: &EvalContext<'_>) -> Result<(), EmueraError> {
    if sp && !ctx.config.compati_sp_chara {
        return Err(EmueraError::code(SP_CHARA_DISABLED));
    }
    Ok(())
}

pub const SP_CHARA_DISABLED: &str =
    "SPキャラ関係の機能は標準では使用できません(互換性オプション「SPキャラを使用する」をONにしてください)";

/// C# CSV* / EXISTCSV CheckArgumentType: the first argument is "引数が数値ではありません", later
/// ones are worded "変数が数値ではありません".
fn csv_int_arg(name: &str, args: &[Option<Expr>], idx: usize, required: bool) -> Result<(), EmueraError> {
    let Some(expr) = args.get(idx).and_then(|a| a.as_ref()) else {
        if required {
            return Err(EmueraError::code(format!("{name}関数の{}番目の引数は省略できません", idx + 1)));
        }
        return Ok(());
    };
    if expr.value_type() != ValueType::Int {
        let what = if idx == 0 { "引数" } else { "変数" };
        return Err(EmueraError::code(format!("{name}関数の{}番目の{what}が数値ではありません", idx + 1)));
    }
    Ok(())
}
