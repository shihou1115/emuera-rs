use crate::ast::{VarTarget, VariableRef};
use crate::value::{EvalContext, Value};
use emuera_core::{EmueraError, PositionRef};
use emuera_data::{CsvNameTable, LocalStore, UserDefCharaArray, UserDefinedVarStorage, VariableCode};
use super::*;


pub fn get_var_value(var: &VariableRef, ctx: &mut EvalContext<'_>) -> Result<Value, EmueraError> {
    match var.value_type {
        crate::value::ValueType::Int => Ok(Value::Int(get_var_int(var, ctx)?)),
        crate::value::ValueType::Str => Ok(Value::Str(get_var_str(var, ctx)?)),
    }
}

pub fn get_var_int(var: &VariableRef, ctx: &mut EvalContext<'_>) -> Result<i64, EmueraError> {
    if let VarTarget::UserPrivate { name, slot } = &var.target
        && !var.is_no_arg
        && matches!(var.args.as_ref(), [crate::Expr::Int(0)])
        && let Some(n) = ctx.user_methods.as_deref().and_then(|inv| inv.private_int_at_zero(name, *slot))
    {
        return Ok(n);
    }
    let indices = eval_var_indices(var, ctx)?;
    get_var_int_at(var, &indices, ctx)
}

pub fn get_var_int_at(
    var: &VariableRef,
    indices: &[i64],
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    match &var.target {
        VarTarget::Builtin(code) => get_builtin_int(*code, indices, ctx),
        VarTarget::Local { code, sub_key, slot } => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let row = ctx.vars.local_ints.row(key.0, key.1, key.2);
            let len = row.map_or_else(
                || ctx.constant.variable_int_array_length[code.slot_index()],
                Vec::len,
            );
            let idx = check_bound_as(ArrayKind::Plain, indices[0], len, var.name(), 1)?;
            Ok(row.and_then(|v| v.get(idx)).copied().unwrap_or(0))
        }
        VarTarget::UserGlobal { name, slot } => {
            let storage = match ctx.vars.user_def_storage.read_slot(*slot, name, false) {
                Some(Ok(storage)) => storage,
                Some(Err(len)) => {
                    check_bound_as(ArrayKind::UserDefined, indices[0], len, name, 1)?;
                    return Ok(0);
                }
                None => return Err(EmueraError::exe(format!("未登録変数: {name}"))),
            };
            match storage {
                UserDefinedVarStorage::Int1D(v) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], v.len(), name, 1)?;
                    Ok(v[i0])
                }
                UserDefinedVarStorage::Int2D(a) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    Ok(*a.get(i0, i1).unwrap())
                }
                UserDefinedVarStorage::Int3D(a) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::UserDefined, indices[2], a.d2, name, 3)?;
                    Ok(*a.get(i0, i1, i2).unwrap())
                }
                _ => Err(EmueraError::code(format!(
                    "整数型でない変数{name}を整数型として呼び出しました"
                ))),
            }
        }
        VarTarget::UserChara { name, slot } => {
            let cidx = check_chara_bound(indices[0], ctx.vars.characters.len(), name)?;
            let ch = &ctx.vars.characters[cidx];
            match ch.user_def_vars.get(*slot as usize) {
                Some(UserDefCharaArray::Int1D(v)) => {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], v.len(), name, 2)?;
                    Ok(v[i1])
                }
                Some(UserDefCharaArray::Int2D(a)) => {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
                    Ok(*a.get(i1, i2).unwrap())
                }
                _ => Err(EmueraError::code(format!(
                    "整数型でない変数{name}を整数型として呼び出しました"
                ))),
            }
        }
        VarTarget::UserPrivate { name, slot } => {
            {
                let (invoker, env) = ctx.split_user_ref();
                if let Some(invoker) = invoker {
                    return invoker.get_private_var_at(name, *slot, indices, &env)?.as_int();
                }
            }
            if let Some(def) = find_private_def(name, *slot, ctx)
                && def.is_const
                && !def.is_str
            {
                let len = def.lengths.first().copied().unwrap_or(def.default_int.len());
                let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], len, name, 1)?;
                return Ok(def.default_int.get(i0).copied().unwrap_or(0));
            }
            Err(EmueraError::NotImpl {
                message: format!("プライベート変数{name}はこのコンテキストでは参照できません"),
                position: ctx.position.map(PositionRef::to_owned),
            })
        }
    }
}

pub fn get_var_str(var: &VariableRef, ctx: &mut EvalContext<'_>) -> Result<String, EmueraError> {
    let indices = eval_var_indices(var, ctx)?;
    get_var_str_at(var, &indices, ctx)
}

/// Every element of a user global array inside `lengths` (one extent per dimension), in
/// row-major order: what `get_var_int_at` / `get_var_str_at` read index by index, with one
/// lookup. `None` for other targets, shapes or storage kinds (read those one at a time).
pub fn user_global_block(var: &VariableRef, lengths: &[usize], ctx: &EvalContext<'_>) -> Option<Vec<Value>> {
    let VarTarget::UserGlobal { name, slot } = &var.target else { return None };
    let string = var.value_type == crate::value::ValueType::Str;
    let text = |s: &Option<String>| Value::Str(s.clone().unwrap_or_default());
    let fits = |dims: &[usize]| dims.len() == lengths.len() && lengths.iter().zip(dims).all(|(n, d)| n <= d);
    let mut out = Vec::with_capacity(lengths.iter().product());
    match ctx.vars.user_def_storage.read_slot(*slot, name, string)? {
        Err(len) => {
            let &[n] = lengths else { return None };
            if n > len { return None; }
            out.resize(n, if string { Value::Str(String::new()) } else { Value::Int(0) });
        }
        Ok(storage) => match storage {
            UserDefinedVarStorage::Int1D(v) if !string && fits(&[v.len()]) => out.extend(v[..lengths[0]].iter().map(|&n| Value::Int(n))),
            UserDefinedVarStorage::Str1D(v) if string && fits(&[v.len()]) => out.extend(v[..lengths[0]].iter().map(text)),
            UserDefinedVarStorage::Int2D(a) if !string && fits(&[a.d0, a.d1]) => {
                for i0 in 0..lengths[0] {
                    out.extend((0..lengths[1]).map(|i1| Value::Int(*a.get(i0, i1).unwrap())));
                }
            }
            UserDefinedVarStorage::Str2D(a) if string && fits(&[a.d0, a.d1]) => {
                for i0 in 0..lengths[0] {
                    out.extend((0..lengths[1]).map(|i1| text(a.get(i0, i1).unwrap())));
                }
            }
            UserDefinedVarStorage::Int3D(a) if !string && fits(&[a.d0, a.d1, a.d2]) => {
                for i0 in 0..lengths[0] {
                    for i1 in 0..lengths[1] {
                        out.extend((0..lengths[2]).map(|i2| Value::Int(*a.get(i0, i1, i2).unwrap())));
                    }
                }
            }
            UserDefinedVarStorage::Str3D(a) if string && fits(&[a.d0, a.d1, a.d2]) => {
                for i0 in 0..lengths[0] {
                    for i1 in 0..lengths[1] {
                        out.extend((0..lengths[2]).map(|i2| text(a.get(i0, i1, i2).unwrap())));
                    }
                }
            }
            _ => return None,
        },
    }
    Some(out)
}

/// Borrows direct string storage at `indices` without allocating a `String`.
/// Returns `None` for calculated built-in pseudo-variables and user privates.
pub(crate) fn stored_str_at<'a>(
    var: &VariableRef,
    indices: &[i64],
    ctx: &'a EvalContext<'_>,
) -> Option<Result<&'a str, EmueraError>> {
    match &var.target {
        VarTarget::Builtin(code) => {
            if !code.is_str() || code.is_calc() {
                return None;
            }
            if let Some(table) = CsvNameTable::from_var_code(*code) {
                let list = ctx.constant.csv_name_list(table);
                return Some(
                    check_bound_as(ArrayKind::Plain, indices[0], list.len(), code.canonical_name(), 1)
                        .map(|i0| list[i0].as_deref().unwrap_or_default()),
                );
            }
            Some(stored_builtin_str(*code, indices, ctx))
        }
        VarTarget::Local { code, sub_key, slot } => {
            if !code.is_str() {
                return None;
            }
            let key = match resolve_local_key(*code, sub_key.as_deref(), *slot, ctx) {
                Ok(k) => k,
                Err(e) => return Some(Err(e)),
            };
            let row = ctx.vars.local_strs.row(key.0, key.1, key.2);
            let len = row.map_or_else(
                || ctx.constant.variable_str_array_length[code.slot_index()],
                Vec::len,
            );
            Some(check_bound_as(ArrayKind::Plain, indices[0], len, var.name(), 1).map(|idx| {
                row.and_then(|v| v.get(idx))
                    .and_then(|o| o.as_deref())
                    .unwrap_or("")
            }))
        }
        VarTarget::UserGlobal { name, slot } => {
            let storage = match ctx.vars.user_def_storage.read_slot(*slot, name, true) {
                Some(Ok(storage)) => storage,
                Some(Err(len)) => {
                    return Some(check_bound_as(ArrayKind::UserDefined, indices[0], len, name, 1).map(|_| ""));
                }
                None => return Some(Err(EmueraError::exe(format!("未登録変数: {name}")))),
            };
            Some(match storage {
                UserDefinedVarStorage::Str1D(v) => check_bound_as(ArrayKind::UserDefined, indices[0], v.len(), name, 1)
                    .map(|i0| v[i0].as_deref().unwrap_or_default()),
                UserDefinedVarStorage::Str2D(a) => (|| {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    Ok(a.get(i0, i1).unwrap().as_deref().unwrap_or_default())
                })(),
                UserDefinedVarStorage::Str3D(a) => (|| {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::UserDefined, indices[2], a.d2, name, 3)?;
                    Ok(a.get(i0, i1, i2).unwrap().as_deref().unwrap_or_default())
                })(),
                _ => Err(EmueraError::code(format!(
                    "文字列型でない変数{name}を文字列型として呼び出しました"
                ))),
            })
        }
        VarTarget::UserChara { name, slot } => {
            let cidx = match check_chara_bound(indices[0], ctx.vars.characters.len(), name) {
                Ok(c) => c,
                Err(e) => return Some(Err(e)),
            };
            let ch = &ctx.vars.characters[cidx];
            Some(match ch.user_def_vars.get(*slot as usize) {
                Some(UserDefCharaArray::Str1D(v)) => check_bound_as(ArrayKind::Chara, indices[1], v.len(), name, 2)
                    .map(|i1| v[i1].as_deref().unwrap_or_default()),
                Some(UserDefCharaArray::Str2D(a)) => (|| {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
                    Ok(a.get(i1, i2).unwrap().as_deref().unwrap_or_default())
                })(),
                _ => Err(EmueraError::code(format!(
                    "文字列型でない変数{name}を文字列型として呼び出しました"
                ))),
            })
        }
        VarTarget::UserPrivate { .. } => None,
    }
}

pub fn get_var_str_at(
    var: &VariableRef,
    indices: &[i64],
    ctx: &mut EvalContext<'_>,
) -> Result<String, EmueraError> {
    if let Some(res) = stored_str_at(var, indices, ctx) {
        return res.map(str::to_owned);
    }
    match &var.target {
        VarTarget::Builtin(code) => get_builtin_str(*code, indices, ctx),
        VarTarget::Local { code, sub_key, slot } => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let row = ctx.vars.local_strs.row(key.0, key.1, key.2);
            let len = row.map_or_else(
                || ctx.constant.variable_str_array_length[code.slot_index()],
                Vec::len,
            );
            let idx = check_bound_as(ArrayKind::Plain, indices[0], len, var.name(), 1)?;
            Ok(row
                .and_then(|v| v.get(idx))
                .and_then(|o| o.as_deref())
                .unwrap_or("")
                .to_string())
        }
        VarTarget::UserPrivate { name, slot } => {
            {
                let (invoker, env) = ctx.split_user_ref();
                if let Some(invoker) = invoker {
                    return invoker.get_private_var_at(name, *slot, indices, &env)?.into_str();
                }
            }
            if let Some(def) = find_private_def(name, *slot, ctx)
                && def.is_const
                && def.is_str
            {
                let len = def.lengths.first().copied().unwrap_or(def.default_str.len());
                let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], len, name, 1)?;
                return Ok(def.default_str.get(i0).cloned().unwrap_or_default());
            }
            Err(EmueraError::NotImpl {
                message: format!("プライベート変数{name}はこのコンテキストでは参照できません"),
                position: ctx.position.map(PositionRef::to_owned),
            })
        }
        VarTarget::UserGlobal { .. } | VarTarget::UserChara { .. } => unreachable!(),
    }
}

pub fn set_var_int(
    var: &VariableRef,
    value: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    let indices = eval_var_indices(var, ctx)?;
    set_var_int_at(var, &indices, value, ctx)
}

/// Assigns an integer to `var` at pre-evaluated `indices` (Builtin/Local/UserGlobal/UserChara/UserPrivate).
pub fn set_var_int_at(
    var: &VariableRef,
    indices: &[i64],
    value: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    if var.is_const || var.is_calc {
        return Err(EmueraError::code(format!(
            "読み取り専用の変数{}に代入しようとしました",
            var.name()
        )));
    }
    match &var.target {
        VarTarget::Builtin(code) => set_builtin_int(*code, value, indices, ctx),
        VarTarget::Local { code, sub_key, slot } => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let default_len = ctx.constant.variable_int_array_length[code.slot_index()];
            let local_ints = &mut ctx.vars.as_mut()?.local_ints;
            set_local(local_ints, &key, default_len, 0i64, indices[0], var.name(), value)?;
            Ok(())
        }
        VarTarget::UserGlobal { name, slot } => {
            let storage = ctx
                .vars
                .as_mut()?
                .user_def_storage
                .get_slot_mut(*slot, name)
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            match storage {
                UserDefinedVarStorage::Int1D(v) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], v.len(), name, 1)?;
                    v[i0] = value;
                    Ok(())
                }
                UserDefinedVarStorage::Int2D(a) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    a.set(i0, i1, value);
                    Ok(())
                }
                UserDefinedVarStorage::Int3D(a) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::UserDefined, indices[2], a.d2, name, 3)?;
                    a.set(i0, i1, i2, value);
                    Ok(())
                }
                _ => Err(EmueraError::code(format!(
                    "整数型でない変数{name}に整数値を代入しようとしました"
                ))),
            }
        }
        VarTarget::UserChara { name, slot } => {
            let cidx = check_chara_bound(indices[0], ctx.vars.characters.len(), name)?;
            let ch = &mut ctx.vars.as_mut()?.characters[cidx];
            match ch.user_def_vars.get_mut(*slot as usize) {
                Some(UserDefCharaArray::Int1D(v)) => {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], v.len(), name, 2)?;
                    v[i1] = value;
                    Ok(())
                }
                Some(UserDefCharaArray::Int2D(a)) => {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
                    a.set(i1, i2, value);
                    Ok(())
                }
                _ => Err(EmueraError::code(format!(
                    "整数型でない変数{name}に整数値を代入しようとしました"
                ))),
            }
        }
        VarTarget::UserPrivate { name, slot } => {
            let pos = ctx.position;
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(EmueraError::NotImpl {
                    message: format!("プライベート変数{name}はこのコンテキストでは変更できません"),
                    position: pos.map(PositionRef::to_owned),
                });
            };
            invoker.set_private_var_at(name, *slot, indices, Value::Int(value), &mut env)
        }
    }
}

pub fn plus_var_int(
    var: &VariableRef,
    delta: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    let indices = eval_var_indices(var, ctx)?;
    if var.is_const || var.is_calc {
        return Err(EmueraError::code(format!(
            "読み取り専用の変数{}に代入しようとしました",
            var.name()
        )));
    }
    // プライベート変数は invoker が読み書きを 1 回で行うので、先に値を読む必要はない
    // (FOR/NEXT のカウンタ更新で毎周回通るため、無駄な取得を避ける)。
    if let VarTarget::UserPrivate { name, slot } = &var.target {
        let pos = ctx.position;
        let Some((invoker, mut env)) = ctx.split_user() else {
            return Err(EmueraError::NotImpl {
                message: format!("プライベート変数{name}はこのコンテキストでは変更できません"),
                position: pos.map(PositionRef::to_owned),
            });
        };
        return invoker.plus_private_var_at(name, *slot, &indices, delta, &mut env);
    }
    // Loop counters usually already have a row. Resolve and bounds-check it once.
    if let VarTarget::Local { code, sub_key, slot } = &var.target {
        let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
        if let Ok(vars) = ctx.vars.as_mut()
            && let Some(row) = vars.local_ints.existing_row_mut(key.0, key.1, key.2)
        {
            let idx = check_bound_as(ArrayKind::Plain, indices[0], row.len(), var.name(), 1)?;
            row[idx] = row[idx].wrapping_add(delta);
            return Ok(row[idx]);
        }
    }
    let cur = get_var_int_at(var, &indices, ctx)?;
    let next = cur.wrapping_add(delta);
    match &var.target {
        VarTarget::Builtin(code) => set_builtin_int(*code, next, &indices, ctx)?,
        VarTarget::Local { code, sub_key, slot } => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let default_len = ctx.constant.variable_int_array_length[code.slot_index()];
            let local_ints = &mut ctx.vars.as_mut()?.local_ints;
            set_local(local_ints, &key, default_len, 0i64, indices[0], var.name(), next)?;
        }
        VarTarget::UserGlobal { name, slot } => {
            let storage = ctx.vars.as_mut()?.user_def_storage.get_slot_mut(*slot, name).unwrap();
            match storage {
                UserDefinedVarStorage::Int1D(v) => v[indices[0] as usize] = next,
                UserDefinedVarStorage::Int2D(a) => {
                    a.set(indices[0] as usize, indices[1] as usize, next);
                }
                UserDefinedVarStorage::Int3D(a) => {
                    a.set(
                        indices[0] as usize,
                        indices[1] as usize,
                        indices[2] as usize,
                        next,
                    );
                }
                _ => unreachable!(),
            }
        }
        VarTarget::UserChara { slot, .. } => {
            let ch = &mut ctx.vars.as_mut()?.characters[indices[0] as usize];
            match ch.user_def_vars.get_mut(*slot as usize).unwrap() {
                UserDefCharaArray::Int1D(v) => v[indices[1] as usize] = next,
                UserDefCharaArray::Int2D(a) => {
                    a.set(indices[1] as usize, indices[2] as usize, next);
                }
                _ => unreachable!(),
            }
        }
        VarTarget::UserPrivate { .. } => unreachable!("handled before reading the value"),
    }
    Ok(next)
}

pub fn set_var_str(
    var: &VariableRef,
    value: String,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    let indices = eval_var_indices(var, ctx)?;
    if matches!(var.target, VarTarget::Builtin(VariableCode::WINDOW_TITLE)) {
        ctx.console.set_window_title(&value);
        return Ok(());
    }
    set_var_str_at(var, &indices, value, ctx)
}

/// Assigns a string to `var` at pre-evaluated `indices` (Builtin/Local/UserGlobal/UserChara/UserPrivate).
pub fn set_var_str_at(
    var: &VariableRef,
    indices: &[i64],
    value: String,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    if var.is_const || var.is_calc {
        return Err(EmueraError::code(format!(
            "読み取り専用の変数{}に代入しようとしました",
            var.name()
        )));
    }
    match &var.target {
        VarTarget::Builtin(code) => set_builtin_str(*code, value, indices, ctx),
        VarTarget::Local { code, sub_key, slot } => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let default_len = ctx.constant.variable_str_array_length[code.slot_index()];
            let local_strs = &mut ctx.vars.as_mut()?.local_strs;
            set_local(local_strs, &key, default_len, None, indices[0], var.name(), Some(value))?;
            Ok(())
        }
        VarTarget::UserGlobal { name, slot } => {
            let storage = ctx
                .vars
                .as_mut()?
                .user_def_storage
                .get_slot_mut(*slot, name)
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            match storage {
                UserDefinedVarStorage::Str1D(v) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], v.len(), name, 1)?;
                    v[i0] = Some(value);
                    Ok(())
                }
                UserDefinedVarStorage::Str2D(a) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    a.set(i0, i1, Some(value));
                    Ok(())
                }
                UserDefinedVarStorage::Str3D(a) => {
                    let i0 = check_bound_as(ArrayKind::UserDefined, indices[0], a.d0, name, 1)?;
                    let i1 = check_bound_as(ArrayKind::UserDefined, indices[1], a.d1, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::UserDefined, indices[2], a.d2, name, 3)?;
                    a.set(i0, i1, i2, Some(value));
                    Ok(())
                }
                _ => Err(EmueraError::code(format!(
                    "文字列型でない変数{name}に文字列を代入しようとしました"
                ))),
            }
        }
        VarTarget::UserChara { name, slot } => {
            let cidx = check_chara_bound(indices[0], ctx.vars.characters.len(), name)?;
            let ch = &mut ctx.vars.as_mut()?.characters[cidx];
            match ch.user_def_vars.get_mut(*slot as usize) {
                Some(UserDefCharaArray::Str1D(v)) => {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], v.len(), name, 2)?;
                    v[i1] = Some(value);
                    Ok(())
                }
                Some(UserDefCharaArray::Str2D(a)) => {
                    let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
                    let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
                    a.set(i1, i2, Some(value));
                    Ok(())
                }
                _ => Err(EmueraError::code(format!(
                    "文字列型でない変数{name}に文字列を代入しようとしました"
                ))),
            }
        }
        VarTarget::UserPrivate { name, slot } => {
            let pos = ctx.position;
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(EmueraError::NotImpl {
                    message: format!("プライベート変数{name}はこのコンテキストでは変更できません"),
                    position: pos.map(PositionRef::to_owned),
                });
            };
            invoker.set_private_var_at(name, *slot, indices, Value::Str(value), &mut env)
        }
    }
}

/// Writes `value` at index `index` of a `LOCAL`-like array, bound-checked against its current
/// length (the default length when it does not exist yet, in which case it is created).
/// The usual case, an existing array, costs a single lookup.
pub(super) fn set_local<T: Clone>(
    store: &mut LocalStore<T>,
    key: &(VariableCode, &str, u32),
    default_len: usize,
    fill: T,
    index: i64,
    name: &str,
    value: T,
) -> Result<(), EmueraError> {
    if let Some(row) = store.existing_row_mut(key.0, key.1, key.2) {
        let idx = check_bound_as(ArrayKind::Plain, index, row.len(), name, 1)?;
        row[idx] = value;
    } else {
        let idx = check_bound_as(ArrayKind::Plain, index, default_len, name, 1)?;
        let row = store.row_mut(key.0, key.1, key.2, || vec![fill; default_len]);
        row[idx] = value;
    }
    Ok(())
}

/// `(code, function key)` of a `LOCAL`-like variable, borrowing the key (`LOCAL@FUNC` sub key,
/// else the running function). Takes the context's key field so `ctx.vars` stays usable.
pub(super) fn resolve_local_key<'k, 'env: 'k>(
    code: VariableCode,
    sub_key: Option<&'k str>,
    slot: u32,
    ctx: &EvalContext<'env>,
) -> Result<(VariableCode, &'k str, u32), EmueraError> {
    let key = match sub_key {
        Some(k) if !k.is_empty() => (k, slot),
        _ => match ctx.current_function_key {
            Some(f) => (f, ctx.user_methods.as_deref().map_or(u32::MAX, |inv| inv.current_local_slot())),
            None => {
                return Err(EmueraError::code(format!(
                    "実行中の関数が存在しないため{}を取得又は変更できませんでした",
                    code.canonical_name()
                )));
            }
        },
    };
    Ok((code, key.0, key.1))
}

pub(super) fn local_int_len(code: VariableCode, key: &(VariableCode, &str, u32), ctx: &EvalContext<'_>) -> usize {
    ctx.vars
        .local_ints
        .row(key.0, key.1, key.2)
        .map(|v| v.len())
        .unwrap_or_else(|| ctx.constant.variable_int_array_length[code.slot_index()])
}

pub(super) fn local_str_len(code: VariableCode, key: &(VariableCode, &str, u32), ctx: &EvalContext<'_>) -> usize {
    ctx.vars
        .local_strs
        .row(key.0, key.1, key.2)
        .map(|v| v.len())
        .unwrap_or_else(|| ctx.constant.variable_str_array_length[code.slot_index()])
}

pub(super) fn find_private_def<'a>(
    name: &str,
    slot: u32,
    ctx: &'a EvalContext<'_>,
) -> Option<&'a emuera_data::UserDefinedVarDef> {
    let defs = ctx.private_var_defs?;
    if let Some((key, def)) = defs.get_index(slot as usize)
        && (emuera_core::same_name(&def.name, name) || emuera_core::same_name(key, name))
    {
        return Some(def);
    }
    let key = ctx.idents.norm_var(name);
    defs.get(&key).or_else(|| defs.get(name))
}

