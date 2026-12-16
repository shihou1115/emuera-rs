use crate::ast::{Expr, VarTarget, VariableRef};
use crate::eval::eval_int;
use crate::value::EvalContext;
use emuera_core::{EmueraError, PositionRef};
use emuera_data::{CsvNameTable, VariableCode};
use super::*;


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

pub(super) fn check_bound_as(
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

pub(super) fn check_chara_bound(val: i64, len: usize, name: &str) -> Result<usize, EmueraError> {
    if val < 0 || (val as usize) >= len {
        return Err(EmueraError::code(format!(
            "キャラクタ配列変数{name}の第１引数({val})はキャラ登録番号の範囲外です"
        )));
    }
    Ok(val as usize)
}

