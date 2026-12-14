use crate::ast::{Expr, VarTarget, VariableRef};
use crate::eval::eval_int;
use crate::value::{EvalContext, Value};
use emuera_core::{EmueraError, PositionRef};
use emuera_data::game_base::EMUERA_INTERNAL_VERSION;
use emuera_data::{
    CharacterData, CompactIndexMap, CsvNameTable, LocalStore, UserDefCharaArray,
    UserDefinedVarStorage, VariableCode,
};
use crate::regex_util::{self, Regex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvStrField {
    Name,
    CallName,
    NickName,
    MasterName,
    CStr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvIntField {
    Base,
    Mark,
    Abl,
    Exp,
    Relation,
    Talent,
    CFlag,
    Equip,
    Juel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarIndices {
    Inline { data: [i64; 4], len: u8 },
    Heap(Vec<i64>),
}

impl VarIndices {
    pub fn to_vec(&self) -> Vec<i64> {
        self.as_ref().to_vec()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarLengths {
    Inline { data: [usize; 3], len: u8 },
    Heap(Vec<usize>),
}

impl VarLengths {
    pub const fn from_1(a: usize) -> Self {
        Self::Inline { data: [a, 0, 0], len: 1 }
    }

    pub const fn from_2(a: usize, b: usize) -> Self {
        Self::Inline { data: [a, b, 0], len: 2 }
    }

    pub const fn from_3(a: usize, b: usize, c: usize) -> Self {
        Self::Inline { data: [a, b, c], len: 3 }
    }

    pub fn from_slice(s: &[usize]) -> Self {
        match *s {
            [] => Self::Inline { data: [0; 3], len: 0 },
            [a] => Self::from_1(a),
            [a, b] => Self::from_2(a, b),
            [a, b, c] => Self::from_3(a, b, c),
            _ => Self::Heap(s.to_vec()),
        }
    }
}

impl From<&[usize]> for VarLengths {
    fn from(s: &[usize]) -> Self {
        Self::from_slice(s)
    }
}

impl From<Vec<usize>> for VarLengths {
    fn from(lengths: Vec<usize>) -> Self {
        if lengths.len() <= 3 {
            Self::from_slice(&lengths)
        } else {
            Self::Heap(lengths)
        }
    }
}

impl std::ops::Deref for VarIndices {
    type Target = [i64];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline { data, len } => &data[..usize::from(*len)],
            Self::Heap(values) => values,
        }
    }
}

impl AsRef<[i64]> for VarIndices {
    fn as_ref(&self) -> &[i64] {
        self
    }
}

impl std::ops::Deref for VarLengths {
    type Target = [usize];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline { data, len } => &data[..usize::from(*len)],
            Self::Heap(values) => values,
        }
    }
}

impl AsRef<[usize]> for VarLengths {
    fn as_ref(&self) -> &[usize] {
        self
    }
}

pub fn eval_var_indices(var: &VariableRef, ctx: &mut EvalContext<'_>) -> Result<VarIndices, EmueraError> {
    if var.is_no_arg {
        return Err(EmueraError::code(format!(
            "変数{}に必要な引数が不足しています",
            var.name()
        )));
    }
    match var.args.as_ref() {
        [] => Ok(VarIndices::Inline { data: [0; 4], len: 0 }),
        [Expr::Int(a)] => Ok(VarIndices::Inline { data: [*a, 0, 0, 0], len: 1 }),
        [Expr::Int(a), Expr::Int(b)] => Ok(VarIndices::Inline { data: [*a, *b, 0, 0], len: 2 }),
        [a] => Ok(VarIndices::Inline { data: [eval_int(a, ctx)?, 0, 0, 0], len: 1 }),
        [a, b] => {
            let i0 = eval_int(a, ctx)?;
            let i1 = eval_int(b, ctx)?;
            Ok(VarIndices::Inline { data: [i0, i1, 0, 0], len: 2 })
        }
        args if args.len() <= 4 => {
            let mut data = [0; 4];
            for (slot, arg) in data.iter_mut().zip(args) {
                *slot = eval_int(arg, ctx)?;
            }
            Ok(VarIndices::Inline { data, len: args.len() as u8 })
        }
        args => {
            let mut indices = Vec::with_capacity(args.len());
            for arg in args {
                indices.push(eval_int(arg, ctx)?);
            }
            Ok(VarIndices::Heap(indices))
        }
    }
}

pub fn check_single_index(
    var: &VariableRef,
    arg_pos: usize,
    val: i64,
    ctx: &EvalContext<'_>,
) -> Result<(), EmueraError> {
    if var.is_calc || var.is_ref {
        return Ok(());
    }
    if arg_pos == 0 && var.is_chara {
        if val < 0 || (val as usize) >= ctx.vars.characters.len() {
            return Err(EmueraError::code(format!(
                "キャラクタ配列変数{}の第１引数({val})はキャラ登録番号の範囲外です",
                var.name()
            )));
        }
        return Ok(());
    }
    let lengths = var_lengths(var, ctx)?;
    let dim_idx = if var.is_chara {
        arg_pos.saturating_sub(1)
    } else {
        arg_pos
    };
    if let Some(&len) = lengths.get(dim_idx)
        && (val < 0 || (val as usize) >= len)
    {
        return Err(EmueraError::code(out_of_range_message(
            array_kind(var),
            var.name(),
            arg_pos + 1,
            val,
        )));
    }
    Ok(())
}

pub fn var_lengths(var: &VariableRef, ctx: &EvalContext<'_>) -> Result<VarLengths, EmueraError> {
    match &var.target {
        VarTarget::Builtin(code) => builtin_var_lengths(*code, ctx),
        VarTarget::Local { code, sub_key, slot } => {
            Ok(local_var_lengths(*code, sub_key.as_deref(), *slot, ctx))
        }
        VarTarget::UserGlobal { name, slot } => {
            let def = ctx
                .vars
                .user_def_defs.get(*slot as usize).filter(|d| d.name == name.as_ref())
                .or_else(|| ctx.vars.user_def_defs.iter().find(|d| d.name == name.as_ref()))
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            Ok(VarLengths::from_slice(&def.lengths))
        }
        VarTarget::UserChara { slot, .. } => {
            let def = ctx
                .vars
                .user_def_chara_defs
                .get(*slot as usize)
                .ok_or_else(|| EmueraError::exe("未登録キャラ変数"))?;
            Ok(VarLengths::from_slice(&def.lengths))
        }
        VarTarget::UserPrivate { name, slot } => {
            let (invoker, env) = ctx.split_user_ref();
            if let Some(invoker) = invoker {
                invoker.private_var_lengths_at(name, *slot, &env)
            } else if let Some(def) = find_private_def(name, *slot, ctx) {
                Ok(VarLengths::from_slice(&def.lengths))
            } else {
                Err(EmueraError::NotImpl {
                    message: format!("プライベート変数{name}はこのコンテキストでは参照できません"),
                    position: ctx.position.map(PositionRef::to_owned),
                })
            }
        }
    }
}

pub fn local_var_lengths(
    code: VariableCode,
    sub_key: Option<&str>,
    slot: u32,
    ctx: &EvalContext<'_>,
) -> VarLengths {
    if let Ok(key) = resolve_local_key(code, sub_key, slot, ctx) {
        if code.is_int() {
            if let Some(v) = ctx.vars.local_ints.row(key.0, key.1, key.2) {
                return VarLengths::from_1(v.len());
            }
        } else if let Some(v) = ctx.vars.local_strs.row(key.0, key.1, key.2) {
            return VarLengths::from_1(v.len());
        }
    }
    if code.is_int() {
        VarLengths::from_1(ctx.constant.variable_int_array_length[code.slot_index()])
    } else {
        VarLengths::from_1(ctx.constant.variable_str_array_length[code.slot_index()])
    }
}

pub fn var_last_length(var: &VariableRef, ctx: &EvalContext<'_>) -> Result<usize, EmueraError> {
    let lens = var_lengths(var, ctx)?;
    lens.last()
        .copied()
        .ok_or_else(|| EmueraError::code(format!("配列型でない変数{}の長さを取得しようとしました", var.name())))
}

pub fn builtin_var_lengths(
    code: VariableCode,
    ctx: &EvalContext<'_>,
) -> Result<VarLengths, EmueraError> {
    if let Some(table) = CsvNameTable::from_var_code(code) {
        return Ok(VarLengths::from_1(ctx.constant.csv_name_list(table).len()));
    }
    if code.is_calc() {
        return Err(EmueraError::code(format!(
            "擬似変数{}の長さを取得しようとしました",
            code.canonical_name()
        )));
    }
    if code.is_chara() {
        if code.is_array_2d() {
            let (d0, d1) = if code.is_int() {
                ctx.constant.character_int_array_2d_length[code.slot_index()]
            } else {
                ctx.constant.character_str_array_2d_length[code.slot_index()]
            };
            return Ok(VarLengths::from_2(d0, d1));
        }
        if code.is_array_1d() {
            let d0 = if code.is_int() {
                ctx.constant.character_int_array_length[code.slot_index()]
            } else {
                ctx.constant.character_str_array_length[code.slot_index()]
            };
            return Ok(VarLengths::from_1(d0));
        }
        return Err(EmueraError::code(format!(
            "非配列型のキャラ変数{}の長さを取得しようとしました",
            code.canonical_name()
        )));
    }
    if code.is_array_3d() {
        let (d0, d1, d2) = if code.is_int() {
            ctx.constant.variable_int_array_3d_length[code.slot_index()]
        } else {
            ctx.constant.variable_str_array_3d_length[code.slot_index()]
        };
        return Ok(VarLengths::from_3(d0, d1, d2));
    }
    if code.is_array_2d() {
        let (d0, d1) = if code.is_int() {
            ctx.constant.variable_int_array_2d_length[code.slot_index()]
        } else {
            ctx.constant.variable_str_array_2d_length[code.slot_index()]
        };
        return Ok(VarLengths::from_2(d0, d1));
    }
    if code.is_array_1d() {
        let d0 = if code.is_int() {
            ctx.constant.variable_int_array_length[code.slot_index()]
        } else {
            ctx.constant.variable_str_array_length[code.slot_index()]
        };
        return Ok(VarLengths::from_1(d0));
    }
    Err(EmueraError::code(format!(
        "配列型でない変数{}の長さを取得しようとしました",
        code.canonical_name()
    )))
}

#[allow(clippy::too_many_arguments)]
pub fn check_array_range(
    var: &VariableRef,
    indices: &[i64],
    start: i64,
    end: i64,
    func_name: &str,
    i1: i32,
    i2: i32,
    ctx: &EvalContext<'_>,
) -> Result<(), EmueraError> {
    if var.is_chara {
        let cidx = indices.first().copied().unwrap_or(-1);
        check_single_index(var, 0, cidx, ctx)?;
        if var.dimensions == 2 {
            check_single_index(var, 1, indices[1], ctx)?;
        }
    } else if var.dimensions == 2 {
        check_single_index(var, 0, indices[0], ctx)?;
    } else if var.dimensions == 3 {
        check_single_index(var, 0, indices[0], ctx)?;
        check_single_index(var, 1, indices[1], ctx)?;
    }
    let last_len = var_last_length(var, ctx)? as i64;
    if start < 0 || start > last_len {
        return Err(EmueraError::code(format!(
            "{func_name}命令の第{i1}引数({start})は配列{}の範囲外です",
            var.name()
        )));
    }
    if end < 0 || end > last_len {
        return Err(EmueraError::code(format!(
            "{func_name}命令の第{i2}引数({end})は配列{}の範囲外です",
            var.name()
        )));
    }
    Ok(())
}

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
fn set_local<T: Clone>(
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
fn resolve_local_key<'k, 'env: 'k>(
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

fn local_int_len(code: VariableCode, key: &(VariableCode, &str, u32), ctx: &EvalContext<'_>) -> usize {
    ctx.vars
        .local_ints
        .row(key.0, key.1, key.2)
        .map(|v| v.len())
        .unwrap_or_else(|| ctx.constant.variable_int_array_length[code.slot_index()])
}

fn local_str_len(code: VariableCode, key: &(VariableCode, &str, u32), ctx: &EvalContext<'_>) -> usize {
    ctx.vars
        .local_strs
        .row(key.0, key.1, key.2)
        .map(|v| v.len())
        .unwrap_or_else(|| ctx.constant.variable_str_array_length[code.slot_index()])
}

fn find_private_def<'a>(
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

/// Which C# `VariableToken.CheckElement` wording an out-of-range index uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArrayKind {
    /// Built-in 1D arrays and LOCAL/ARG (`Int1DVariableToken`, `LocalVariableToken`).
    Plain,
    /// Built-in 2D arrays (`Int2DVariableToken`).
    Dim2,
    /// Built-in 3D arrays (`Int3DVariableToken`).
    Dim3,
    /// `#DIM` / private / REF arrays (`UserDefinedVariableToken`).
    UserDefined,
    /// Character arrays (`CharaVariableToken`), indices after the character number.
    Chara,
}

/// The C# token class behind `var` (see [`ArrayKind`]).
pub fn array_kind(var: &VariableRef) -> ArrayKind {
    match &var.target {
        _ if var.is_chara => ArrayKind::Chara,
        VarTarget::UserGlobal { .. } | VarTarget::UserPrivate { .. } => ArrayKind::UserDefined,
        VarTarget::Builtin(_) if var.dimensions == 3 => ArrayKind::Dim3,
        VarTarget::Builtin(_) if var.dimensions == 2 => ArrayKind::Dim2,
        _ => ArrayKind::Plain,
    }
}

/// C# `CheckElement` message: `{kind}{name}の第{N}引数({val})は配列の範囲外です` (N fullwidth).
pub fn out_of_range_message(kind: ArrayKind, name: &str, arg_no: usize, val: i64) -> String {
    let kind = match kind {
        ArrayKind::Plain => "配列変数",
        ArrayKind::Dim2 => "二次元配列",
        ArrayKind::Dim3 => "三次元配列",
        ArrayKind::UserDefined => "配列型変数",
        ArrayKind::Chara => "キャラクタ配列変数",
    };
    let n = match arg_no {
        1 => "１",
        2 => "２",
        3 => "３",
        _ => "?",
    };
    format!("{kind}{name}の第{n}引数({val})は配列の範囲外です")
}

fn check_bound_as(
    kind: ArrayKind,
    val: i64,
    len: usize,
    name: &str,
    arg_no: usize,
) -> Result<usize, EmueraError> {
    if val < 0 || (val as usize) >= len {
        return Err(EmueraError::code(out_of_range_message(kind, name, arg_no, val)));
    }
    Ok(val as usize)
}

fn check_chara_bound(val: i64, len: usize, name: &str) -> Result<usize, EmueraError> {
    if val < 0 || (val as usize) >= len {
        return Err(EmueraError::code(format!(
            "キャラクタ配列変数{name}の第１引数({val})はキャラ登録番号の範囲外です"
        )));
    }
    Ok(val as usize)
}

fn get_builtin_int(
    code: VariableCode,
    indices: &[i64],
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if code.is_calc() {
        return Ok(match code {
            VariableCode::RAND => {
                let i = indices.first().copied().unwrap_or(0);
                if ctx.config.compati_rand {
                    if i == 0 {
                        return Ok(0);
                    }
                    let abs_i = i.unsigned_abs() as i64;
                    ctx.rng.next_i64_max(32768)? % abs_i
                } else {
                    if i <= 0 {
                        return Err(EmueraError::code(format!(
                            "RANDの引数に0以下の値({i})が指定されました"
                        )));
                    }
                    ctx.rng.next_i64_max(i)?
                }
            }
            VariableCode::CHARANUM => ctx.vars.characters.len() as i64,
            VariableCode::GAMEBASE_GAMECODE => ctx.vars.game_base.unique_code,
            VariableCode::GAMEBASE_VERSION => ctx.vars.game_base.version,
            VariableCode::GAMEBASE_ALLOWVERSION => ctx.vars.game_base.compatible_min_version,
            VariableCode::GAMEBASE_DEFAULTCHARA => ctx.vars.game_base.default_character,
            VariableCode::GAMEBASE_NOITEM => ctx.vars.game_base.default_no_item,
            VariableCode::LASTLOAD_VERSION => ctx.vars.last_load_version,
            VariableCode::LASTLOAD_NO => ctx.vars.last_load_no,
            VariableCode::__LINE__ => ctx.console.current_line(),
            VariableCode::LINECOUNT => ctx.console.line_count(),
            VariableCode::ISTIMEOUT => ctx.console.is_timeout(),
            VariableCode::__INT_MAX__ => i64::MAX,
            VariableCode::__INT_MIN__ => i64::MIN,
            _ => {
                return Err(EmueraError::code(format!(
                    "整数型でない変数{}を整数型として呼び出しました",
                    code.canonical_name()
                )));
            }
        });
    }

    if code.is_chara() {
        let name = code.canonical_name();
        let cidx = check_chara_bound(indices[0], ctx.vars.characters.len(), name)?;
        let ch = &ctx.vars.characters[cidx];
        return if code.is_array_2d() {
            let a = &ch.data_integer_array_2d[code.slot_index()];
            let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
            let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
            Ok(*a.get(i1, i2).unwrap())
        } else if code.is_array_1d() {
            let (len, value) = ch.data_integer_array.element_1d(code.slot_index(), indices[1] as usize);
            check_bound_as(ArrayKind::Chara, indices[1], len, name, 2)?;
            Ok(value.copied().unwrap_or_default())
        } else {
            Ok(ch.data_integer[code.slot_index()])
        };
    }

    let name = code.canonical_name();
    if code.is_array_3d() {
        let a = &ctx.vars.data_integer_array_3d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim3, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim3, indices[1], a.d1, name, 2)?;
        let i2 = check_bound_as(ArrayKind::Dim3, indices[2], a.d2, name, 3)?;
        Ok(*a.get(i0, i1, i2).unwrap())
    } else if code.is_array_2d() {
        let a = &ctx.vars.data_integer_array_2d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim2, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim2, indices[1], a.d1, name, 2)?;
        Ok(*a.get(i0, i1).unwrap())
    } else if code.is_array_1d() {
        let (len, value) = ctx.vars.data_integer_array.element_1d(code.slot_index(), indices[0] as usize);
        check_bound_as(ArrayKind::Plain, indices[0], len, name, 1)?;
        Ok(value.copied().unwrap_or(0))
    } else {
        Ok(ctx.vars.data_integer[code.slot_index()])
    }
}

fn get_builtin_str(
    code: VariableCode,
    indices: &[i64],
    ctx: &EvalContext<'_>,
) -> Result<String, EmueraError> {
    if let Some(table) = CsvNameTable::from_var_code(code) {
        let list = ctx.constant.csv_name_list(table);
        let i0 = check_bound_as(ArrayKind::Plain, indices[0], list.len(), code.canonical_name(), 1)?;
        return Ok(list[i0].clone().unwrap_or_default());
    }
    if code.is_calc() {
        return Ok(match code {
            VariableCode::GAMEBASE_AUTHOR | VariableCode::GAMEBASE_AUTHER => {
                ctx.vars.game_base.author.clone()
            }
            VariableCode::GAMEBASE_INFO => ctx.vars.game_base.detail.clone(),
            VariableCode::GAMEBASE_YEAR => ctx.vars.game_base.year.clone(),
            VariableCode::GAMEBASE_TITLE => ctx.vars.game_base.title.clone(),
            VariableCode::GAMEBASE_VERSIONNAME => ctx.vars.game_base.version_name.clone(),
            VariableCode::GAMEBASE_URL => ctx.vars.game_base.url.clone(),
            VariableCode::WINDOW_TITLE => ctx
                .console
                .window_title()
                .unwrap_or(&ctx.vars.game_base.window_title)
                .to_string(),
            VariableCode::__FILE__ => ctx.console.current_file().to_string(),
            VariableCode::__FUNCTION__ => ctx.console.current_function().to_string(),
            VariableCode::MONEYLABEL => ctx.replace.money_label.clone(),
            VariableCode::DRAWLINESTR => ctx
                .console
                .draw_line_str()
                .unwrap_or(&ctx.replace.draw_line_string)
                .to_string(),
            VariableCode::EMUERA_VERSION => format!(
                "{}.{}.{}.{}",
                EMUERA_INTERNAL_VERSION.0,
                EMUERA_INTERNAL_VERSION.1,
                EMUERA_INTERNAL_VERSION.2,
                EMUERA_INTERNAL_VERSION.3
            ),
            VariableCode::LASTLOAD_TEXT => ctx.vars.last_load_text.clone(),
            _ => {
                return Err(EmueraError::code(format!(
                    "文字列型でない変数{}を文字列型として呼び出しました",
                    code.canonical_name()
                )));
            }
        });
    }

    stored_builtin_str(code, indices, ctx).map(str::to_owned)
}

/// Direct string storage for a non-calculated, non-CSV builtin.
pub(crate) fn stored_builtin_str<'a>(
    code: VariableCode,
    indices: &[i64],
    ctx: &'a EvalContext<'_>,
) -> Result<&'a str, EmueraError> {
    let name = code.canonical_name();
    if code.is_chara() {
        let cidx = check_chara_bound(indices[0], ctx.vars.characters.len(), name)?;
        let ch = &ctx.vars.characters[cidx];
        return if code.is_array_2d() {
            let a = &ch.data_string_array_2d[code.slot_index()];
            let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
            let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
            Ok(a.get(i1, i2).unwrap().as_deref().unwrap_or_default())
        } else if code.is_array_1d() {
            let (len, value) = ch.data_string_array.element_1d(code.slot_index(), indices[1] as usize);
            check_bound_as(ArrayKind::Chara, indices[1], len, name, 2)?;
            Ok(value.and_then(Option::as_deref).unwrap_or_default())
        } else {
            Ok(ch.data_string[code.slot_index()].as_deref().unwrap_or_default())
        };
    }

    if code.is_array_3d() {
        let a = &ctx.vars.data_string_array_3d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim3, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim3, indices[1], a.d1, name, 2)?;
        let i2 = check_bound_as(ArrayKind::Dim3, indices[2], a.d2, name, 3)?;
        Ok(a.get(i0, i1, i2).unwrap().as_deref().unwrap_or_default())
    } else if code.is_array_2d() {
        let a = &ctx.vars.data_string_array_2d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim2, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim2, indices[1], a.d1, name, 2)?;
        Ok(a.get(i0, i1).unwrap().as_deref().unwrap_or_default())
    } else if code.is_array_1d() {
        let (len, value) = ctx.vars.data_string_array.element_1d(code.slot_index(), indices[0] as usize);
        check_bound_as(ArrayKind::Plain, indices[0], len, name, 1)?;
        Ok(value.and_then(Option::as_deref).unwrap_or_default())
    } else {
        Ok(ctx.vars.data_string[code.slot_index()]
            .as_deref()
            .unwrap_or_default())
    }
}

fn set_builtin_int(
    code: VariableCode,
    value: i64,
    indices: &[i64],
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    let name = code.canonical_name();
    let vars = ctx.vars.as_mut()?;
    if code.is_chara() {
        let cidx = check_chara_bound(indices[0], vars.characters.len(), name)?;
        let ch = &mut vars.characters[cidx];
        if code.is_array_2d() {
            let a = &mut ch.data_integer_array_2d[code.slot_index()];
            let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
            let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
            a.set(i1, i2, value);
        } else if code.is_array_1d() {
            let a = &mut ch.data_integer_array;
            let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.element_1d(code.slot_index(), 0).0, name, 2)?;
            a.set_element_1d(code.slot_index(), i1, value);
        } else {
            ch.data_integer[code.slot_index()] = value;
        }
        return Ok(());
    }

    if code.is_array_3d() {
        let a = &mut vars.data_integer_array_3d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim3, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim3, indices[1], a.d1, name, 2)?;
        let i2 = check_bound_as(ArrayKind::Dim3, indices[2], a.d2, name, 3)?;
        a.set(i0, i1, i2, value);
    } else if code.is_array_2d() {
        let a = &mut vars.data_integer_array_2d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim2, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim2, indices[1], a.d1, name, 2)?;
        a.set(i0, i1, value);
    } else if code.is_array_1d() {
        let a = &mut vars.data_integer_array;
        let i0 = check_bound_as(ArrayKind::Plain, indices[0], a.element_1d(code.slot_index(), 0).0, name, 1)?;
        a.set_element_1d(code.slot_index(), i0, value);
    } else {
        vars.data_integer[code.slot_index()] = value;
    }
    Ok(())
}

fn set_builtin_str(
    code: VariableCode,
    value: String,
    indices: &[i64],
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    let name = code.canonical_name();
    let vars = ctx.vars.as_mut()?;
    if code.is_chara() {
        let cidx = check_chara_bound(indices[0], vars.characters.len(), name)?;
        let ch = &mut vars.characters[cidx];
        if code.is_array_2d() {
            let a = &mut ch.data_string_array_2d[code.slot_index()];
            let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.d0, name, 2)?;
            let i2 = check_bound_as(ArrayKind::Chara, indices[2], a.d1, name, 3)?;
            a.set(i1, i2, Some(value));
        } else if code.is_array_1d() {
            let a = &mut ch.data_string_array[code.slot_index()];
            let i1 = check_bound_as(ArrayKind::Chara, indices[1], a.len(), name, 2)?;
            a[i1] = Some(value);
        } else {
            ch.data_string[code.slot_index()] = Some(value);
        }
        return Ok(());
    }

    if code.is_array_3d() {
        let a = &mut vars.data_string_array_3d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim3, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim3, indices[1], a.d1, name, 2)?;
        let i2 = check_bound_as(ArrayKind::Dim3, indices[2], a.d2, name, 3)?;
        a.set(i0, i1, i2, Some(value));
    } else if code.is_array_2d() {
        let a = &mut vars.data_string_array_2d[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Dim2, indices[0], a.d0, name, 1)?;
        let i1 = check_bound_as(ArrayKind::Dim2, indices[1], a.d1, name, 2)?;
        a.set(i0, i1, Some(value));
    } else if code.is_array_1d() {
        let a = &mut vars.data_string_array[code.slot_index()];
        let i0 = check_bound_as(ArrayKind::Plain, indices[0], a.len(), name, 1)?;
        a[i0] = Some(value);
    } else {
        vars.data_string[code.slot_index()] = Some(value);
    }
    Ok(())
}

// =========================================================================
// VariableEvaluator operations (`VariableEvaluator.cs`)
// =========================================================================

/// C# VariableEvaluator.getPalamLv/getExpLv: loops `(int)maxlv` times over table[i + 1] and
/// returns `maxlv` itself when nothing matches, so a negative max comes back unchanged and a max
/// past the table end throws (IndexOutOfRangeException) once the loop reaches it.
fn level_from_table(pl: i64, max_lv: i64, table: &[i64]) -> Result<i64, EmueraError> {
    for i in 0..(max_lv as i32).max(0) as usize {
        let Some(&threshold) = table.get(i + 1) else {
            return Err(EmueraError::code("インデックスが配列の境界外です。"));
        };
        if pl < threshold {
            return Ok(i as i64);
        }
    }
    Ok(max_lv)
}

pub fn get_palam_lv(pl: i64, max_lv: i64, ctx: &EvalContext<'_>) -> Result<i64, EmueraError> {
    level_from_table(pl, max_lv, ctx.vars.int_1d(VariableCode::PALAMLV))
}

pub fn get_exp_lv(pl: i64, max_lv: i64, ctx: &EvalContext<'_>) -> Result<i64, EmueraError> {
    level_from_table(pl, max_lv, ctx.vars.int_1d(VariableCode::EXPLV))
}

pub fn get_chara(no: i64, ctx: &EvalContext<'_>) -> i64 {
    for (i, ch) in ctx.vars.characters.iter().enumerate() {
        if ch.no() == no {
            return i as i64;
        }
    }
    -1
}

pub fn get_chara_use_sp(no: i64, get_sp: bool, ctx: &EvalContext<'_>) -> i64 {
    let cflag_slot = VariableCode::CFLAG.slot_index();
    for (i, ch) in ctx.vars.characters.iter().enumerate() {
        if ch.no() == no {
            let is_sp = ch.data_integer_array.element_1d(cflag_slot, 0).1.copied().unwrap_or(0) != 0;
            if is_sp == get_sp {
                return i as i64;
            }
        }
    }
    -1
}

pub fn exist_csv(no: i64, sp: bool, ctx: &EvalContext<'_>) -> i64 {
    if ctx
        .constant
        .get_character_template_use_sp(no, sp, ctx.config.compati_sp_chara)
        .is_some()
    {
        1
    } else {
        0
    }
}

pub fn csv_str(
    no: i64,
    field: CsvStrField,
    sp: bool,
    arg2: i64,
    ctx: &EvalContext<'_>,
) -> Result<String, EmueraError> {
    let tmpl = ctx
        .constant
        .get_character_template_use_sp(no, sp, ctx.config.compati_sp_chara)
        .ok_or_else(|| EmueraError::code("定義していないキャラクタを参照しようとしました"))?;
    Ok(match field {
        CsvStrField::CallName => tmpl.callname.as_deref().unwrap_or("").to_owned(),
        CsvStrField::Name => tmpl.name.as_deref().unwrap_or("").to_owned(),
        CsvStrField::NickName => tmpl.nickname.as_deref().unwrap_or("").to_owned(),
        CsvStrField::MasterName => tmpl.mastername.as_deref().unwrap_or("").to_owned(),
        CsvStrField::CStr => {
            let cstr_len = ctx.constant.character_str_array_length[VariableCode::CSTR.slot_index()];
            if arg2 < 0 || (arg2 as usize) >= cstr_len {
                return Err(EmueraError::code("CSTRの参照可能範囲外を参照しました"));
            }
            tmpl.cstr
                .get(&(arg2 as usize))
                .map(|s| s.as_ref())
                .unwrap_or("")
                .to_owned()
        }
    })
}

pub fn csv_int(
    no: i64,
    field: CsvIntField,
    sp: bool,
    arg2: i64,
    ctx: &EvalContext<'_>,
) -> Result<i64, EmueraError> {
    let tmpl = ctx
        .constant
        .get_character_template_use_sp(no, sp, ctx.config.compati_sp_chara)
        .ok_or_else(|| EmueraError::code("定義していないキャラクタを参照しようとしました"))?;
    let (var_code, map): (VariableCode, &CompactIndexMap<i64>) = match field {
        CsvIntField::Base => (VariableCode::BASE, &tmpl.maxbase),
        CsvIntField::Mark => (VariableCode::MARK, &tmpl.mark),
        CsvIntField::Abl => (VariableCode::ABL, &tmpl.abl),
        CsvIntField::Exp => (VariableCode::EXP, &tmpl.exp),
        CsvIntField::Relation => (VariableCode::RELATION, &tmpl.relation),
        CsvIntField::Talent => (VariableCode::TALENT, &tmpl.talent),
        CsvIntField::CFlag => (VariableCode::CFLAG, &tmpl.cflag),
        CsvIntField::Equip => (VariableCode::EQUIP, &tmpl.equip),
        CsvIntField::Juel => (VariableCode::JUEL, &tmpl.juel),
    };
    let len = ctx.constant.character_int_array_length[var_code.slot_index()];
    if arg2 < 0 || (arg2 as usize) >= len {
        return Err(EmueraError::code("参照可能範囲外を参照しました"));
    }
    Ok(map.get(&(arg2 as usize)).copied().unwrap_or(0))
}

#[inline]
fn with_joined_indices<R>(
    prefix: &[i64],
    suffix: &[i64],
    f: impl FnOnce(&mut [i64]) -> R,
) -> R {
    let total = prefix.len() + suffix.len();
    if total <= 4 {
        let mut stack = [0i64; 4];
        stack[..prefix.len()].copy_from_slice(prefix);
        stack[prefix.len()..total].copy_from_slice(suffix);
        f(&mut stack[..total])
    } else {
        let mut heap = Vec::with_capacity(total);
        heap.extend_from_slice(prefix);
        heap.extend_from_slice(suffix);
        f(&mut heap)
    }
}

#[inline]
fn eq_var_str_at(
    var: &VariableRef,
    indices: &[i64],
    target: &str,
    ctx: &mut EvalContext<'_>,
) -> Result<bool, EmueraError> {
    if let Some(res) = stored_str_at(var, indices, ctx) {
        return Ok(res? == target);
    }
    Ok(get_var_str_at(var, indices, ctx)? == target)
}

pub fn find_chara(
    var: &VariableRef,
    elem_indices: &[i64],
    target: &Value,
    start: i64,
    end: i64,
    is_last: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(-1);
    }
    with_joined_indices(&[0], elem_indices, |full| {
        for step in 0..(end - start) {
            let cidx = if is_last { end - 1 - step } else { start + step };
            full[0] = cidx;
            let matched = match target {
                Value::Int(w) => get_var_int_at(var, full, ctx)? == *w,
                Value::Str(w) => eq_var_str_at(var, full, w, ctx)?,
            };
            if matched {
                return Ok(cidx);
            }
        }
        Ok(-1)
    })
}

pub fn sum_array(
    var: &VariableRef,
    fixed_prefix: &[i64],
    start: i64,
    end: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(0);
    }
    with_joined_indices(fixed_prefix, &[0], |idx| {
        let last = idx.len() - 1;
        let mut sum = 0i64;
        for i in start..end {
            idx[last] = i;
            sum = sum.wrapping_add(get_var_int_at(var, idx, ctx)?);
        }
        Ok(sum)
    })
}

pub fn sum_carray(
    var: &VariableRef,
    elem_indices: &[i64],
    start: i64,
    end: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(0);
    }
    with_joined_indices(&[0], elem_indices, |idx| {
        let mut sum = 0i64;
        for cidx in start..end {
            idx[0] = cidx;
            sum = sum.wrapping_add(get_var_int_at(var, idx, ctx)?);
        }
        Ok(sum)
    })
}

enum StrRowFast<'a> {
    Slice(&'a [Option<String>]),
    AllEmpty(usize),
}

fn str_row_fast<'a>(var: &VariableRef, prefix: &[i64], ctx: &'a EvalContext<'_>) -> Option<StrRowFast<'a>> {
    let chara = |i: usize| -> Option<usize> {
        let c = *prefix.get(i)?;
        (c >= 0 && (c as usize) < ctx.vars.characters.len()).then_some(c as usize)
    };
    match &var.target {
        VarTarget::Builtin(code)
            if code.is_array_1d()
                && !code.is_calc()
                && code.is_str()
                && CsvNameTable::from_var_code(*code).is_none() =>
        {
            if code.is_chara() {
                if prefix.len() != 1 {
                    return None;
                }
                let arr = &ctx.vars.characters[chara(0)?].data_string_array;
                let slot = code.slot_index();
                if let Some(len) = arr.unallocated_len_1d(slot) {
                    return Some(StrRowFast::AllEmpty(len));
                }
                arr.get_loaded(slot).map(|v| StrRowFast::Slice(v))
            } else if prefix.is_empty() {
                Some(StrRowFast::Slice(ctx.vars.str_1d(*code)))
            } else {
                None
            }
        }
        VarTarget::Local { code, sub_key, slot } if code.is_str() && prefix.is_empty() => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx).ok()?;
            match ctx.vars.local_strs.row(key.0, key.1, key.2) {
                Some(v) => Some(StrRowFast::Slice(v)),
                None => Some(StrRowFast::AllEmpty(ctx.constant.variable_str_array_length[code.slot_index()])),
            }
        }
        VarTarget::UserGlobal { name, slot } if prefix.is_empty() => {
            match ctx.vars.user_def_storage.read_slot(*slot, name, true)? {
                Ok(UserDefinedVarStorage::Str1D(v)) => Some(StrRowFast::Slice(v)),
                Err(len) => Some(StrRowFast::AllEmpty(len)),
                _ => None,
            }
        }
        VarTarget::UserChara { slot, .. } if prefix.len() == 1 => {
            match ctx.vars.characters[chara(0)?].user_def_vars.get(*slot as usize)? {
                UserDefCharaArray::Str1D(v) => Some(StrRowFast::Slice(v)),
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn match_array(
    var: &VariableRef,
    fixed_prefix: &[i64],
    target: &Value,
    start: i64,
    end: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(0);
    }
    // 高速経路: 1 次元整数配列は行スライスで数える (範囲は check_array_range で検査済み)。
    if let Value::Int(t) = target
        && let Some(row) = int_row_slice(var, fixed_prefix, ctx)
        && (end as usize) <= row.len()
    {
        return Ok(row[start as usize..end as usize].iter().filter(|&&v| v == *t).count() as i64);
    }
    if let Value::Str(t) = target
        && let Some(fast) = str_row_fast(var, fixed_prefix, ctx)
    {
        match fast {
            StrRowFast::AllEmpty(len) if (end as usize) <= len => {
                return Ok(if t.is_empty() { end - start } else { 0 });
            }
            StrRowFast::Slice(row) if (end as usize) <= row.len() => {
                return Ok(row[start as usize..end as usize]
                    .iter()
                    .filter(|s| s.as_deref().unwrap_or("") == t.as_str())
                    .count() as i64);
            }
            _ => {}
        }
    }
    with_joined_indices(fixed_prefix, &[0], |idx| {
        let last = idx.len() - 1;
        let mut count = 0i64;
        for i in start..end {
            idx[last] = i;
            let matched = match target {
                Value::Int(t) => get_var_int_at(var, idx, ctx)? == *t,
                Value::Str(t) => eq_var_str_at(var, idx, t, ctx)?,
            };
            if matched {
                count += 1;
            }
        }
        Ok(count)
    })
}

pub fn cmatch(
    var: &VariableRef,
    elem_indices: &[i64],
    target: &Value,
    start: i64,
    end: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(0);
    }
    with_joined_indices(&[0], elem_indices, |idx| {
        let mut count = 0i64;
        for cidx in start..end {
            idx[0] = cidx;
            let matched = match target {
                Value::Int(t) => get_var_int_at(var, idx, ctx)? == *t,
                Value::Str(t) => eq_var_str_at(var, idx, t, ctx)?,
            };
            if matched {
                count += 1;
            }
        }
        Ok(count)
    })
}

pub fn max_min_array(
    var: &VariableRef,
    fixed_prefix: &[i64],
    start: i64,
    end: i64,
    is_max: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    // C# VariableEvaluator.GetMaxArray(Chara) seeds with element `start` even when the range
    // is empty or reversed.
    let mut first_idx = fixed_prefix.to_vec();
    first_idx.push(start);
    let mut best = get_var_int_at(var, &first_idx, ctx)?;
    for i in (start + 1)..end {
        let mut idx = fixed_prefix.to_vec();
        idx.push(i);
        let val = get_var_int_at(var, &idx, ctx)?;
        if (is_max && val > best) || (!is_max && val < best) {
            best = val;
        }
    }
    Ok(best)
}

pub fn max_min_carray(
    var: &VariableRef,
    elem_indices: &[i64],
    start: i64,
    end: i64,
    is_max: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    // C# VariableEvaluator.GetMaxArray(Chara) seeds with element `start` even when the range
    // is empty or reversed.
    let mut first_idx = vec![start];
    first_idx.extend_from_slice(elem_indices);
    let mut best = get_var_int_at(var, &first_idx, ctx)?;
    for cidx in (start + 1)..end {
        let mut idx = vec![cidx];
        idx.extend_from_slice(elem_indices);
        let val = get_var_int_at(var, &idx, ctx)?;
        if (is_max && val > best) || (!is_max && val < best) {
            best = val;
        }
    }
    Ok(best)
}

pub fn in_range_array(
    var: &VariableRef,
    fixed_prefix: &[i64],
    min: i64,
    max: i64,
    start: i64,
    end: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    let mut count = 0i64;
    for i in start..end {
        let mut idx = fixed_prefix.to_vec();
        idx.push(i);
        let val = get_var_int_at(var, &idx, ctx)?;
        if val >= min && val < max {
            count += 1;
        }
    }
    Ok(count)
}

pub fn in_range_carray(
    var: &VariableRef,
    elem_indices: &[i64],
    min: i64,
    max: i64,
    start: i64,
    end: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    let mut count = 0i64;
    for cidx in start..end {
        let mut idx = vec![cidx];
        idx.extend_from_slice(elem_indices);
        let val = get_var_int_at(var, &idx, ctx)?;
        if val >= min && val < max {
            count += 1;
        }
    }
    Ok(count)
}

/// 整数 1 次元配列の「行」をスライスで直接返す (FINDELEMENT などの走査高速化用)。
/// `prefix` はキャラ変数ならキャラ番号のみ、非キャラなら空。対応しない形 (2 次元以上・プライベート等)
/// や未確保の LOCAL は `None` (呼び出し側は従来の要素ごとの経路を使う)。範囲検査は呼び出し側で済ませておくこと。
pub fn int_row_slice<'a>(var: &VariableRef, prefix: &[i64], ctx: &'a EvalContext<'_>) -> Option<&'a [i64]> {
    let chara = |i: usize| -> Option<usize> {
        let c = *prefix.get(i)?;
        (c >= 0 && (c as usize) < ctx.vars.characters.len()).then_some(c as usize)
    };
    match &var.target {
        VarTarget::Builtin(code) if code.is_array_1d() && !code.is_calc() && code.is_int() => {
            if code.is_chara() {
                Some(&ctx.vars.characters[chara(0)?].data_integer_array[code.slot_index()])
            } else if prefix.is_empty() {
                Some(ctx.vars.int_1d(*code))
            } else {
                None
            }
        }
        VarTarget::Local { code, sub_key, slot } if prefix.is_empty() => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx).ok()?;
            ctx.vars.local_ints.row(key.0, key.1, key.2).map(Vec::as_slice)
        }
        VarTarget::UserGlobal { name, slot } if prefix.is_empty() => match ctx.vars.user_def_storage.get_slot(*slot, name)? {
            UserDefinedVarStorage::Int1D(v) => Some(v),
            _ => None,
        },
        VarTarget::UserChara { slot, .. } if prefix.len() == 1 => {
            match ctx.vars.characters[chara(0)?].user_def_vars.get(*slot as usize)? {
                UserDefCharaArray::Int1D(v) => Some(v),
                _ => None,
            }
        }
        _ => None,
    }
}

/// VARSET などの 1 次元行の一括書き込み。`var` の行 `[start, end)` を `value` で埋める。
/// 直接書けない形 (2 次元以上・プライベート・定数・疑似変数) なら `Ok(false)` を返す。
pub fn fill_var_row(
    var: &VariableRef,
    prefix: &[i64],
    start: usize,
    end: usize,
    value: &Value,
    ctx: &mut EvalContext<'_>,
) -> Result<bool, EmueraError> {
    if var.is_const || var.is_calc || start > end {
        return Ok(false);
    }
    fn fill<T: Clone>(row: &mut [T], start: usize, end: usize, v: T) -> bool {
        if end > row.len() {
            return false;
        }
        row[start..end].fill(v);
        true
    }
    fn fill_str(row: &mut [Option<String>], start: usize, end: usize, s: &str) -> bool {
        if end > row.len() {
            return false;
        }
        if s.is_empty() {
            for slot in &mut row[start..end] {
                if slot.is_some() {
                    *slot = None;
                }
            }
        } else {
            for slot in &mut row[start..end] {
                match slot {
                    Some(cur) => {
                        cur.clear();
                        cur.push_str(s);
                    }
                    None => *slot = Some(s.to_owned()),
                }
            }
        }
        true
    }
    let chara = |ctx: &EvalContext<'_>| -> Option<usize> {
        let c = *prefix.first()?;
        (c >= 0 && (c as usize) < ctx.vars.characters.len()).then_some(c as usize)
    };
    Ok(match (&var.target, value) {
        (VarTarget::Builtin(code), _) if !code.is_array_1d() || code.is_calc() => false,
        (VarTarget::Builtin(code), Value::Int(n)) if code.is_int() => {
            if code.is_chara() {
                let Some(c) = chara(ctx) else { return Ok(false) };
                if *n == 0
                    && ctx.vars.characters[c]
                        .data_integer_array
                        .unallocated_len_1d(code.slot_index())
                        .is_some_and(|len| end <= len)
                {
                    return Ok(true);
                }
                fill(&mut ctx.vars.as_mut()?.characters[c].data_integer_array[code.slot_index()], start, end, *n)
            } else {
                prefix.is_empty() && fill(ctx.vars.as_mut()?.int_1d_mut(*code), start, end, *n)
            }
        }
        (VarTarget::Builtin(code), Value::Str(s)) if code.is_str() => {
            if code.is_chara() {
                let Some(c) = chara(ctx) else { return Ok(false) };
                if s.is_empty()
                    && ctx.vars.characters[c]
                        .data_string_array
                        .unallocated_len_1d(code.slot_index())
                        .is_some_and(|len| end <= len)
                {
                    return Ok(true);
                }
                fill_str(&mut ctx.vars.as_mut()?.characters[c].data_string_array[code.slot_index()], start, end, s)
            } else {
                prefix.is_empty() && fill_str(ctx.vars.as_mut()?.str_1d_mut(*code), start, end, s)
            }
        }
        (VarTarget::Local { code, sub_key, slot }, Value::Int(n)) if prefix.is_empty() => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let len = local_int_len(*code, &key, ctx);
            let row = ctx.vars.as_mut()?.local_ints.row_mut(key.0, key.1, key.2, || vec![0i64; len]);
            fill(row, start, end, *n)
        }
        (VarTarget::Local { code, sub_key, slot }, Value::Str(s)) if prefix.is_empty() => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let len = local_str_len(*code, &key, ctx);
            let row = ctx.vars.as_mut()?.local_strs.row_mut(key.0, key.1, key.2, || vec![None; len]);
            fill_str(row, start, end, s)
        }
        (VarTarget::UserGlobal { name, slot }, _) if prefix.is_empty() => match (ctx.vars.as_mut()?.user_def_storage.get_slot_mut(*slot, name), value) {
            (Some(UserDefinedVarStorage::Int1D(v)), Value::Int(n)) => fill(v, start, end, *n),
            (Some(UserDefinedVarStorage::Str1D(v)), Value::Str(s)) => fill_str(v, start, end, s),
            _ => false,
        },
        (VarTarget::UserChara { slot, .. }, _) if prefix.len() == 1 => {
            let Some(c) = chara(ctx) else { return Ok(false) };
            match (ctx.vars.as_mut()?.characters[c].user_def_vars.get_mut(*slot as usize), value) {
                (Some(UserDefCharaArray::Int1D(v)), Value::Int(n)) => fill(v, start, end, *n),
                (Some(UserDefCharaArray::Str1D(v)), Value::Str(s)) => fill_str(v, start, end, s),
                _ => false,
            }
        }
        _ => false,
    })
}

pub fn find_element_int(
    var: &VariableRef,
    fixed_prefix: &[i64],
    target: i64,
    start: i64,
    end: i64,
    is_last: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(-1);
    }
    // 高速経路: 1 次元整数配列は行スライスを直接走査する (範囲は check_array_range で検査済み)。
    if let Some(row) = int_row_slice(var, fixed_prefix, ctx)
        && (end as usize) <= row.len()
    {
        let row = &row[start as usize..end as usize];
        let hit = if is_last { row.iter().rposition(|&v| v == target) } else { row.iter().position(|&v| v == target) };
        return Ok(hit.map_or(-1, |i| start + i as i64));
    }
    let mut idx = fixed_prefix.to_vec();
    idx.push(0);
    for n in 0..(end - start) {
        let i = if is_last { end - 1 - n } else { start + n };
        *idx.last_mut().unwrap() = i;
        if get_var_int_at(var, &idx, ctx)? == target {
            return Ok(i);
        }
    }
    Ok(-1)
}

#[allow(clippy::too_many_arguments)]
pub fn find_element_regex(
    var: &VariableRef,
    fixed_prefix: &[i64],
    regex: &Regex,
    start: i64,
    end: i64,
    is_exact: bool,
    is_last: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    if start >= end {
        return Ok(-1);
    }
    with_joined_indices(fixed_prefix, &[0], |idx| {
        let last = idx.len() - 1;
        for n in 0..(end - start) {
            let i = if is_last { end - 1 - n } else { start + n };
            idx[last] = i;
            if let Some(res) = stored_str_at(var, idx, ctx) {
                let s = res?;
                if regex_matches_str(regex, s, is_exact)? {
                    return Ok(i);
                }
            } else {
                let s = get_var_str_at(var, idx, ctx)?;
                if regex_matches_str(regex, &s, is_exact)? {
                    return Ok(i);
                }
            }
        }
        Ok(-1)
    })
}

fn regex_matches_str(regex: &Regex, s: &str, is_exact: bool) -> Result<bool, EmueraError> {
    if is_exact {
        Ok(regex
            .find(s)
            .map_err(|e| regex_util::runtime_err("", e))?
            .is_some_and(|m| m.end() - m.start() == s.len()))
    } else {
        regex.is_match(s).map_err(|e| regex_util::runtime_err("", e))
    }
}

pub fn get_joined_str(
    var: &VariableRef,
    fixed_prefix: &[i64],
    delimiter: &str,
    start: i64,
    length: i64,
    ctx: &mut EvalContext<'_>,
) -> Result<String, EmueraError> {
    use std::fmt::Write as _;

    let mut out = String::new();
    if length <= 0 {
        return Ok(out);
    }
    let mut inline = [0; 4];
    let mut heap;
    let last = fixed_prefix.len();
    let idx = if last < inline.len() {
        &mut inline[..=last]
    } else {
        heap = vec![0; last + 1];
        &mut heap
    };
    idx[..last].copy_from_slice(fixed_prefix);
    for offset in 0..length {
        idx[last] = start + offset;
        if offset != 0 {
            out.push_str(delimiter);
        }
        match var.value_type {
            crate::value::ValueType::Str => out.push_str(&get_var_str_at(var, idx, ctx)?),
            crate::value::ValueType::Int => {
                let value = get_var_int_at(var, idx, ctx)?;
                write!(out, "{value}").expect("writing to String is infallible");
            }
        }
    }
    Ok(out)
}

/// Private mod v9: 64-bit safe multi-array lockstep sort.
pub fn array_msort(vars: &[&VariableRef], ctx: &mut EvalContext<'_>) -> Result<i64, EmueraError> {
    let key_var = vars[0];
    if key_var.is_chara || key_var.dimensions != 1 {
        return Err(EmueraError::code(
            "ARRAYMSORT関数の1番目の引数にソートできない変数が指定されました",
        ));
    }
    let key_len = var_lengths(key_var, ctx)?[0];
    let perm: Vec<usize> = match key_var.value_type {
        crate::value::ValueType::Int => {
            let mut items: Vec<(i64, usize)> = Vec::new();
            for i in 0..key_len {
                let v = get_var_int_at(key_var, &[i as i64], ctx)?;
                if v == 0 {
                    break;
                }
                items.push((v, i));
            }
            items.sort_by_key(|a| a.0);
            items.into_iter().map(|(_, i)| i).collect()
        }
        crate::value::ValueType::Str => {
            let mut items: Vec<(String, usize)> = Vec::with_capacity(key_len);
            for i in 0..key_len {
                let s = get_var_str_at(key_var, &[i as i64], ctx)?;
                // C# ArrayMultiSortMethod: any empty string key (not just a trailing one) fails.
                if s.is_empty() {
                    return Ok(0);
                }
                items.push((s, i));
            }
            items.sort_by(|a, b| a.0.cmp(&b.0));
            items.into_iter().map(|(_, i)| i).collect()
        }
    };

    // C# applies the permutation array by array and returns 0 at the first array that is too
    // short, leaving the earlier ones already sorted.
    let n = perm.len();
    for vref in vars {
        if var_lengths(vref, ctx)?[0] < n {
            return Ok(0);
        }
        permute_var_first_dim(vref, &perm, ctx)?;
    }
    Ok(1)
}

fn permute_var_first_dim(
    var: &VariableRef,
    perm: &[usize],
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    let lens = var_lengths(var, ctx)?;
    match (&var.target, lens.as_ref()) {
        (VarTarget::Builtin(code), [_d0]) => {
            let vars = ctx.vars.as_mut()?;
            if code.is_int() {
                let arr = vars.int_1d_mut(*code);
                let orig = arr.to_vec();
                for (dst, &src) in perm.iter().enumerate() {
                    arr[dst] = orig[src];
                }
            } else {
                let arr = vars.str_1d_mut(*code);
                let orig = arr.to_vec();
                for (dst, &src) in perm.iter().enumerate() {
                    arr[dst] = orig[src].clone();
                }
            }
        }
        (VarTarget::Builtin(code), [_d0, _d1]) => {
            let vars = ctx.vars.as_mut()?;
            if code.is_int() {
                vars.data_integer_array_2d[code.slot_index()].permute_first_dim(perm);
            } else {
                vars.data_string_array_2d[code.slot_index()].permute_first_dim(perm);
            }
        }
        (VarTarget::Builtin(code), [_d0, _d1, _d2]) => {
            let vars = ctx.vars.as_mut()?;
            if code.is_int() {
                vars.data_integer_array_3d[code.slot_index()].permute_first_dim(perm);
            } else {
                vars.data_string_array_3d[code.slot_index()].permute_first_dim(perm);
            }
        }
        (VarTarget::Local { code, sub_key, slot }, [_d0]) => {
            let key = resolve_local_key(*code, sub_key.as_deref(), *slot, ctx)?;
            let vars = ctx.vars.as_mut()?;
            if code.is_int() {
                if let Some(arr) = vars.local_ints.get_mut(&(key.0,key.1)) {
                    let orig = arr.clone();
                    for (dst, &src) in perm.iter().enumerate() {
                        arr[dst] = orig[src];
                    }
                }
            } else if let Some(arr) = vars.local_strs.get_mut(&(key.0,key.1)) {
                let orig = arr.clone();
                for (dst, &src) in perm.iter().enumerate() {
                    arr[dst] = orig[src].clone();
                }
            }
        }
        (VarTarget::UserGlobal { name, slot }, _) => {
            let storage = ctx.vars.as_mut()?.user_def_storage.get_slot_mut(*slot, name).unwrap();
            match storage {
                UserDefinedVarStorage::Int1D(v) => {
                    let orig = v.clone();
                    for (dst, &src) in perm.iter().enumerate() {
                        v[dst] = orig[src];
                    }
                }
                UserDefinedVarStorage::Int2D(a) => a.permute_first_dim(perm),
                UserDefinedVarStorage::Int3D(a) => a.permute_first_dim(perm),
                UserDefinedVarStorage::Str1D(v) => {
                    let orig = v.clone();
                    for (dst, &src) in perm.iter().enumerate() {
                        v[dst] = orig[src].clone();
                    }
                }
                UserDefinedVarStorage::Str2D(a) => a.permute_first_dim(perm),
                UserDefinedVarStorage::Str3D(a) => a.permute_first_dim(perm),
            }
        }
        (VarTarget::UserPrivate { .. }, [_, ..]) => permute_first_dim_generic(var, perm, &lens, ctx)?,
        _ => {
            return Err(EmueraError::exe(format!(
                "ARRAYMSORT非対応の変数です: {}",
                var.name()
            )));
        }
    }
    Ok(())
}

/// Element-wise first-dimension permutation through the generic getters/setters
/// (used for function-private `#DIM` arrays, whose storage lives in the invoker).
fn permute_first_dim_generic(
    var: &VariableRef,
    perm: &[usize],
    lens: &[usize],
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    let stride: usize = lens[1..].iter().product();
    let mut idx = vec![0; lens.len()];
    let set_index = |idx: &mut [i64], row: usize, flat: usize| {
        idx[0] = row as i64;
        let mut rest = flat;
        for d in (1..lens.len()).rev() {
            idx[d] = (rest % lens[d]) as i64;
            rest /= lens[d];
        }
    };
    let is_int = var.value_type == crate::value::ValueType::Int;
    let mut ints = Vec::new();
    let mut strs = Vec::new();
    for &src in perm {
        for flat in 0..stride {
            set_index(&mut idx, src, flat);
            if is_int {
                ints.push(get_var_int_at(var, &idx, ctx)?);
            } else {
                strs.push(get_var_str_at(var, &idx, ctx)?);
            }
        }
    }
    let mut ints = ints.into_iter();
    let mut strs = strs.into_iter();
    for dst in 0..perm.len() {
        for flat in 0..stride {
            set_index(&mut idx, dst, flat);
            if is_int {
                set_var_int_at(var, &idx, ints.next().unwrap_or_default(), ctx)?;
            } else {
                set_var_str_at(var, &idx, strs.next().unwrap_or_default(), ctx)?;
            }
        }
    }
    Ok(())
}

/// Ensures at least one pseudo/template helper compiles cleanly if used in future phases.
pub fn add_default_chara(ctx: &mut EvalContext<'_>) {
    let tmpl = ctx.constant.get_character_template(0);
    let ch = match tmpl {
        Some(t) => CharacterData::from_template(
            t,
            ctx.constant,
            ctx.replace,
            &ctx.vars.user_def_chara_defs,
        ),
        None => CharacterData::empty(ctx.constant, &ctx.vars.user_def_chara_defs),
    };
    if let Ok(vars) = ctx.vars.as_mut() {
        vars.characters.push(ch);
    }
}
