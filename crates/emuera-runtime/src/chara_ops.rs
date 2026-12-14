//! Character and array manipulation instructions.

use crate::exec_ops::{ints, position};
use crate::process::{ExecEnv, StepResult};
use crate::state::{PrivateSlot, ResolvedRefTarget};
use emuera_core::EmueraError;
use emuera_data::{CsvNameTable, VariableCode};
use emuera_script::var_eval::{get_var_int_at, get_var_str_at, user_global_block, var_lengths};
use emuera_script::{
    EvalContext, VarLengths,
    eval_expr, eval_int, eval_str, set_var_int_at, set_var_str_at, Expr, FunctionCode,
    InstructionArg, ResolvedVariable, SortOrder, Value, ValueType, VarTarget, VariableRef,
};

pub(crate) struct Operand {
    var: VariableRef,
    indices: Vec<i64>,
    private: Option<ResolvedRefTarget>,
}

impl Operand {
    pub(crate) fn resolve(env: &mut ExecEnv<'_>, var: &VariableRef) -> Result<Self, EmueraError> {
        let mut indices = env.with_eval_ctx(position(env), |ctx| {
            var.args.iter().map(|arg| eval_int(arg, ctx)).collect::<Result<Vec<_>, _>>()
        })?;
        let expected = usize::from(var.dimensions) + usize::from(var.is_chara);
        if var.is_chara && indices.is_empty() {
            indices.push(env.vars.target());
        }
        indices.resize(indices.len().max(expected), 0);
        let mut var = var.clone();
        var.args = indices.iter().copied().map(Expr::Int).collect();
        var.is_no_arg = false;
        let resolved = env.resolve_operand_ref_target(&var)?;
        let mut private = None;
        var.target = match resolved {
            ResolvedRefTarget::Builtin { code, chara } => {
                if code.is_chara() && !var.is_chara {
                    indices.insert(0, chara.map_or_else(|| env.vars.target(), |chara| chara as i64));
                }
                var.is_chara = code.is_chara();
                VarTarget::Builtin(code)
            }
            ResolvedRefTarget::Local { code, key } => {
                VarTarget::Local { code, slot: u32::MAX, sub_key: Some(key.into_boxed_str()) }
            }
            ResolvedRefTarget::UserGlobal { name } => {
                VarTarget::UserGlobal { slot: env.idents.user_global_slot(&name), name: name.into_boxed_str() }
            }
            ResolvedRefTarget::UserChara { name, slot, chara } => {
                if !var.is_chara {
                    let chara_idx = if chara == usize::MAX {
                        env.vars.target()
                    } else {
                        chara as i64
                    };
                    indices.insert(0, chara_idx);
                }
                var.is_chara = true;
                VarTarget::UserChara {
                    name: name.into_boxed_str(),
                    slot: slot as u32,
                }
            }
            target => {
                private = Some(target);
                var.target
            }
        };
        Ok(Self { var, indices, private })
    }

    pub(crate) fn lengths(&self, env: &mut ExecEnv<'_>) -> Result<VarLengths, EmueraError> {
        match &self.private {
            Some(ResolvedRefTarget::StaticPrivate { label, name }) => {
                Ok(VarLengths::from_slice(&env.ensure_static_private_slot(*label, name)?.lengths))
            }
            Some(ResolvedRefTarget::UserPrivate { frame_depth, name }) => Ok(VarLengths::from_slice(&env
                .get_private_slot(*frame_depth, name)
                .ok_or_else(missing_private)?
                .lengths)),
            _ => env.with_eval_ctx(position(env), |ctx| var_lengths(&self.var, ctx)),
        }
    }

    pub(crate) fn read(&self, env: &mut ExecEnv<'_>) -> Result<Value, EmueraError> {
        self.read_at(env, &self.indices)
    }

    fn read_at(&self, env: &mut ExecEnv<'_>, indices: &[i64]) -> Result<Value, EmueraError> {
        match &self.private {
            Some(ResolvedRefTarget::StaticPrivate { label, name }) => {
                env.ensure_static_private_slot(*label, name)?.get(indices)
            }
            Some(ResolvedRefTarget::UserPrivate { frame_depth, name }) => env
                .get_private_slot(*frame_depth, name)
                .ok_or_else(missing_private)?
                .get(indices),
            _ => env.with_eval_ctx(position(env), |ctx| match self.var.value_type {
                ValueType::Int => Ok(Value::Int(get_var_int_at(&self.var, indices, ctx)?)),
                ValueType::Str => Ok(Value::Str(get_var_str_at(&self.var, indices, ctx)?)),
            }),
        }
    }

    pub(crate) fn validate(&self, env: &mut ExecEnv<'_>, value: &Value) -> Result<(), EmueraError> {
        self.validate_write(value)?;
        self.read(env)?;
        Ok(())
    }

    fn validate_write(&self, value: &Value) -> Result<(), EmueraError> {
        let window_title = self.var.var_code() == Some(VariableCode::WINDOW_TITLE);
        if (!window_title && (self.var.is_const || self.var.is_calc))
            || value.value_type() != self.var.value_type
        {
            return Err(EmueraError::code(format!("Invalid write to {}", self.var.name())));
        }
        Ok(())
    }

    pub(crate) fn write(&self, env: &mut ExecEnv<'_>, value: Value) -> Result<(), EmueraError> {
        self.write_at(env, &self.indices, value)
    }

    fn write_at(&self, env: &mut ExecEnv<'_>, indices: &[i64], value: Value) -> Result<(), EmueraError> {
        self.validate_write(&value)?;
        if self.var.var_code() == Some(VariableCode::WINDOW_TITLE) {
            env.console.set_window_title(value.as_str()?);
            return Ok(());
        }
        match &self.private {
            Some(ResolvedRefTarget::StaticPrivate { label, name }) => {
                env.ensure_static_private_slot(*label, name)?.set(indices, value)
            }
            Some(ResolvedRefTarget::UserPrivate { frame_depth, name }) => env
                .get_private_slot_mut(*frame_depth, name)
                .ok_or_else(missing_private)?
                .set(indices, value),
            _ => env.with_eval_ctx(position(env), |ctx| match value {
                Value::Int(n) => set_var_int_at(&self.var, indices, n, ctx),
                Value::Str(s) => set_var_str_at(&self.var, indices, s, ctx),
            }),
        }
    }

    /// Runs `f` with access to the elements of this operand's storage, which is looked up once
    /// for the whole loop instead of once per element. Writes through it skip [`Self::write_at`]'s
    /// `WINDOW_TITLE` case, which is a scalar and has no elements to loop over.
    fn with_elements<R>(
        &self,
        env: &mut ExecEnv<'_>,
        f: impl FnOnce(&mut Elements<'_, '_>) -> Result<R, EmueraError>,
    ) -> Result<R, EmueraError> {
        match &self.private {
            Some(ResolvedRefTarget::StaticPrivate { label, name }) => {
                f(&mut Elements::Private(env.ensure_static_private_slot(*label, name)?))
            }
            Some(ResolvedRefTarget::UserPrivate { frame_depth, name }) => {
                f(&mut Elements::Private(env.get_private_slot_mut(*frame_depth, name).ok_or_else(missing_private)?))
            }
            _ => env.with_eval_ctx(position(env), |ctx| f(&mut Elements::Var(&self.var, ctx))),
        }
    }

    /// The elements of `range` in the row of [`Self::indices`].
    fn read_row(&self, env: &mut ExecEnv<'_>, range: std::ops::Range<usize>) -> Result<Vec<Value>, EmueraError> {
        let mut indices = self.indices.clone();
        self.with_elements(env, |elements| {
            range
                .map(|index| {
                    *indices.last_mut().expect("array has an index") = index as i64;
                    elements.get(&indices)
                })
                .collect()
        })
    }

    fn default_value(&self) -> Value {
        match self.var.value_type {
            ValueType::Int => Value::Int(0),
            ValueType::Str => Value::Str(String::new()),
        }
    }

    fn row_len(&self, env: &mut ExecEnv<'_>) -> Result<usize, EmueraError> {
        self.lengths(env)?.last().copied().ok_or_else(|| EmueraError::code("Expected an array"))
    }

    pub(crate) fn write_consecutive(&self, env: &mut ExecEnv<'_>, values: Vec<Value>) -> Result<(), EmueraError> {
        let start = self.indices.last().copied().unwrap_or(0);
        // C# VariableTerm.SetValue(array): the start element is checked first (normal
        // out-of-range error), then an overflowing tail is rejected as a whole.
        let len = self.row_len(env)?;
        let Some(first) = usize::try_from(start).ok().filter(|s| *s < len) else {
            self.read(env)?;
            return self.write_row(env, start, values);
        };
        if first + values.len() > len {
            return Err(EmueraError::code(format!("配列変数{}の要素数を超えて代入しようとしました", self.var.name())));
        }
        self.write_row(env, start, values)
    }

    fn write_row(&self, env: &mut ExecEnv<'_>, start: i64, values: Vec<Value>) -> Result<(), EmueraError> {
        let range = range(start, Some(values.len() as i64), self.row_len(env)?)?;
        let mut indices = self.indices.clone();
        self.with_elements(env, |elements| {
            for (index, value) in range.clone().zip(&values) {
                self.validate_write(value)?;
                *indices.last_mut().expect("array has an index") = index as i64;
                elements.get(&indices)?;
            }
            for (index, value) in range.zip(values) {
                *indices.last_mut().expect("array has an index") = index as i64;
                elements.set(&indices, value)?;
            }
            Ok(())
        })
    }
}

/// Elements of one operand's storage (see [`Operand::with_elements`]).
enum Elements<'a, 'c> {
    Private(&'a mut PrivateSlot),
    Var(&'a VariableRef, &'a mut EvalContext<'c>),
}

impl Elements<'_, '_> {
    fn get(&mut self, indices: &[i64]) -> Result<Value, EmueraError> {
        match self {
            Self::Private(slot) => slot.get(indices),
            Self::Var(var, ctx) => match var.value_type {
                ValueType::Int => Ok(Value::Int(get_var_int_at(var, indices, ctx)?)),
                ValueType::Str => Ok(Value::Str(get_var_str_at(var, indices, ctx)?)),
            },
        }
    }

    fn set(&mut self, indices: &[i64], value: Value) -> Result<(), EmueraError> {
        match self {
            Self::Private(slot) => slot.set(indices, value),
            Self::Var(var, ctx) => match value {
                Value::Int(n) => set_var_int_at(var, indices, n, ctx),
                Value::Str(s) => set_var_str_at(var, indices, s, ctx),
            },
        }
    }

    /// The elements inside `lengths` in row-major order, as [`Self::get`] reads them one by one;
    /// `None` when there is no shortcut for this storage.
    fn block(&mut self, lengths: &[usize]) -> Option<Vec<Value>> {
        match self {
            Self::Private(slot) => {
                let n = private_prefix(slot, lengths)?;
                Some(if slot.is_str {
                    slot.strs[..n].iter().map(|s| Value::Str(s.clone().unwrap_or_default())).collect()
                } else {
                    slot.ints[..n].iter().map(|&v| Value::Int(v)).collect()
                })
            }
            Self::Var(var, ctx) => user_global_block(var, lengths, ctx),
        }
    }

    /// Stores `values` over the elements inside `lengths` (row-major) when every one would pass
    /// `valid` and [`Self::set`] would take it; otherwise hands them back untouched.
    fn set_block(&mut self, lengths: &[usize], values: Vec<Value>, valid: impl Fn(&Value) -> bool) -> Result<(), Vec<Value>> {
        let Self::Private(slot) = self else { return Err(values) };
        let Some(n) = private_prefix(slot, lengths) else { return Err(values) };
        let is_str = slot.is_str;
        if values.len() != n || !values.iter().all(|v| valid(v) && matches!(v, Value::Str(_)) == is_str) {
            return Err(values);
        }
        for (i, value) in values.into_iter().enumerate() {
            match value {
                Value::Int(v) => slot.ints[i] = v,
                Value::Str(s) => slot.strs[i] = Some(s),
            }
        }
        Ok(())
    }
}

/// How many leading flat elements of `slot` the region `lengths` covers, when that region is a
/// row-major prefix of the slot (same shape except a shorter or equal first extent).
fn private_prefix(slot: &PrivateSlot, lengths: &[usize]) -> Option<usize> {
    let [first, rest @ ..] = lengths else { return None };
    let [slot_first, slot_rest @ ..] = slot.lengths.as_slice() else { return None };
    (first <= slot_first && rest == slot_rest).then(|| lengths.iter().product())
}

fn missing_private() -> EmueraError {
    EmueraError::code("Private variable is unavailable")
}

pub(crate) fn named_var(env: &mut ExecEnv<'_>, name: &str) -> Result<VariableRef, EmueraError> {
    let (name, key) = name.split_once('@').map_or((name, None), |(name, key)| (name, Some(key)));
    let resolved = env.with_eval_ctx(position(env), |ctx| ctx.idents.resolve_variable(name, key, ctx.private_var_defs))?
        .ok_or_else(|| EmueraError::code(format!("Unknown variable {name}")))?;
    let (target, is_str, is_const, is_calc, is_chara, is_ref, dims) = match resolved {
        ResolvedVariable::Builtin(code) => (VarTarget::Builtin(code), code.is_str(), code.is_unchangeable(), code.is_calc(), code.is_chara(), false, code.dimensions()),
        ResolvedVariable::Local(code) => (VarTarget::Local { code, slot: u32::MAX, sub_key: key.map(Into::into) }, code.is_str(), false, false, false, false, 1),
        ResolvedVariable::UserGlobal(def) => (VarTarget::UserGlobal { slot: env.idents.user_global_slot(&def.name), name: def.name.into_boxed_str() }, def.is_str, def.is_const, false, false, def.is_ref, def.lengths.len() as u8),
        ResolvedVariable::UserChara { slot, def } => (VarTarget::UserChara { name: def.name.into_boxed_str(), slot: slot as u32 }, def.is_str, def.is_const, false, true, def.is_ref, def.lengths.len() as u8),
        ResolvedVariable::UserPrivate(def) => (VarTarget::UserPrivate { name: def.name.into_boxed_str(), slot: u32::MAX }, def.is_str, def.is_const, false, def.chara_data, def.is_ref, def.lengths.len() as u8),
    };
    Ok(VariableRef {
        target,
        args: Box::new([]),
        is_no_arg: true,
        value_type: if is_str { ValueType::Str } else { ValueType::Int },
        is_const,
        is_calc,
        is_chara,
        is_ref,
        dimensions: dims,
    })
}

/// C# `IsArray1D` guard shared by ARRAYSHIFT / ARRAYREMOVE / ARRAYSORT.
fn require_array_1d(var: &VariableRef, name: &str) -> Result<(), EmueraError> {
    if var.dimensions == 1 {
        Ok(())
    } else {
        Err(EmueraError::code(format!("{name}は1次元配列および配列型キャラクタ変数のみに対応しています")))
    }
}

fn range(start: i64, count: Option<i64>, len: usize) -> Result<std::ops::Range<usize>, EmueraError> {
    let start = usize::try_from(start).ok().filter(|x| *x <= len).ok_or_else(|| EmueraError::code("Array start out of range"))?;
    let count = count.unwrap_or((len - start) as i64);
    let count = usize::try_from(count).ok().filter(|x| *x <= len - start).ok_or_else(|| EmueraError::code("Array range out of bounds"))?;
    Ok(start..start + count)
}

/// ARRAYSORTLOCALE が受け付ける言語名 (.NET の定義済みカルチャ名の主なもの)。
fn check_sort_locale(name: &str) -> Result<(), EmueraError> {
    let lang = name.split(['-', '_']).next().unwrap_or_default();
    let valid = !lang.is_empty() && lang.len() <= 3 && lang.chars().all(|c| c.is_ascii_alphabetic());
    if valid {
        Ok(())
    } else {
        Err(EmueraError::code(format!(
            "ARRAYSORTLOCALEの第2引数 \"{name}\" は使用できる言語名ではありません（例: \"ja-JP\"、\"zh-CN\"）"
        )))
    }
}

/// 照合順の近似 (.NET `CompareInfo.Compare(IgnoreKanaType | IgnoreWidth)`、同順なら序数比較)。
/// カタカナはひらがなに、全角英数は半角にそろえ、濁点・半濁点の有無は清音の次に比べる。
fn compare_locale(a: &str, b: &str) -> std::cmp::Ordering {
    let (pa, sa) = collation_key(a);
    let (pb, sb) = collation_key(b);
    pa.cmp(&pb).then_with(|| sa.cmp(&sb)).then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
}

fn collation_key(s: &str) -> (Vec<u32>, Vec<u8>) {
    let mut primary = Vec::with_capacity(s.len());
    let mut secondary = Vec::with_capacity(s.len());
    for c in s.chars() {
        let mut c = c as u32;
        // 全角英数・記号 → 半角
        if (0xFF01..=0xFF5E).contains(&c) {
            c -= 0xFEE0;
        }
        // 英字は大文字小文字を区別しない (小文字が先)
        if (b'A' as u32..=b'Z' as u32).contains(&c) {
            c += 0x20;
        }
        // カタカナ → ひらがな
        if (0x30A1..=0x30F6).contains(&c) {
            c -= 0x60;
        }
        // 濁音・半濁音 → 清音 + 区別
        let (base, mark) = match c {
            0x304C..=0x3062 if (c - 0x304B) % 2 == 1 => (c - 1, 1),
            0x3065..=0x3069 if (c - 0x3064) % 2 == 1 => (c - 1, 1),
            0x3070..=0x307D => match (c - 0x306F) % 3 { 1 => (c - 1, 1), 2 => (c - 2, 2), _ => (c, 0) },
            0x3094 => (0x3046, 1),
            _ => (c, 0),
        };
        primary.push(base);
        secondary.push(mark);
    }
    (primary, secondary)
}

fn compare(a: &Value, b: &Value, order: SortOrder) -> std::cmp::Ordering {
    let cmp = match (a, b) {
        (Value::Int(a), Value::Int(b)) => a.cmp(b),
        (Value::Str(a), Value::Str(b)) => a.encode_utf16().cmp(b.encode_utf16()),
        _ => unreachable!("sort keys have the same type"),
    };
    if order == SortOrder::Descending { cmp.reverse() } else { cmp }
}

pub(crate) fn exec_chara_or_array_instruction(
    env: &mut ExecEnv<'_>,
    code: FunctionCode,
    arg: &InstructionArg,
) -> Result<StepResult, EmueraError> {
    use FunctionCode::*;
    match code {
        ADDCHARA | ADDSPCHARA => {
            // C# AddCharaInstruction.DoInstruction checks before evaluating the arguments.
            if code == ADDSPCHARA && !env.config.compati_sp_chara {
                return Err(EmueraError::code(emuera_script::methods::chara::SP_CHARA_DISABLED));
            }
            // C# ADDCHARA_Instruction: each argument is evaluated and its character added before
            // the next argument is read.
            for_each_int_arg(env, arg, |env, no| {
                env.vars.add_character_use_sp(no, code == ADDSPCHARA, env.constant, env.replace, env.config.compati_sp_chara).map(drop)
            })?;
        }
        ADDDEFCHARA => {
            if env.state.current_frame().is_some_and(|frame| env.program.get_label(frame.top_label).name.as_ref() != "SYSTEM_TITLE") {
                return Err(EmueraError::code("@SYSTEM_TITLE以外でこの命令を使うことはできません"));
            }
            // C# ADDDEFCHARA: character 0, then GameBase's default character when it is > 0.
            env.vars.add_character_from_csv_no(0, env.constant, env.replace);
            let default_character = env.vars.game_base.default_character;
            if default_character > 0 {
                env.vars.add_character_from_csv_no(default_character, env.constant, env.replace);
            }
        }
        ADDVOIDCHARA => { env.vars.add_pseudo_character(env.constant, env.replace); }
        DELCHARA => {
            let chars = ints(env, arg)?;
            env.vars.del_characters(&chars)?;
        }
        DELALLCHARA => env.vars.del_all_characters(),
        PICKUPCHARA => {
            let len = env.vars.characters.len() as i64;
            let chars = ints(env, arg)?;
            if let InstructionArg::IntVec(exprs) = arg {
                for (i, (expr, index)) in exprs.iter().zip(&chars).enumerate() {
                    let optional = matches!(expr, Expr::Var(var) if matches!(
                        var.var_code(), Some(VariableCode::MASTER | VariableCode::TARGET | VariableCode::ASSI)
                    ));
                    if !optional && !(0..len).contains(index) {
                        return Err(EmueraError::code(format!(
                            "命令PICKUPCHARAの第{}引数にキャラリストの範囲外の値({index})が与えられました",
                            i + 1
                        )));
                    }
                }
            }
            reorder_characters(env, &chars)?;
        }
        SWAPCHARA | COPYCHARA => {
            let chars = ints(env, arg)?;
            let a = chars
                .first()
                .copied()
                .ok_or_else(|| EmueraError::code("キャラクタ番号の引数が不足しています"))?;
            let b = chars
                .get(1)
                .copied()
                .ok_or_else(|| EmueraError::code("キャラクタ番号の引数が不足しています"))?;
            if code == SWAPCHARA { env.vars.swap_chara(a, b)?; }
            else { env.vars.copy_chara(a, b)?; }
        }
        ADDCOPYCHARA => {
            // C# ADDCOPYCHARA_Instruction copies each character before reading the next argument.
            for_each_int_arg(env, arg, |env, index| env.vars.add_copy_chara(index, env.constant, env.replace).map(drop))?;
        }
        RESET_STAIN => {
            let chars = ints(env, arg)?;
            let raw = chars
                .first()
                .copied()
                .ok_or_else(|| EmueraError::code("RESET_STAINの引数が不足しています"))?;
            let chara = usize::try_from(raw)
                .map_err(|_| EmueraError::code("RESET_STAINのキャラクタ番号が範囲外です"))?;
            env.vars.set_default_stain(chara, env.replace)?;
        }
        UPCHECK | CUPCHECK => {
            let target = if code == UPCHECK {
                env.vars.target()
            } else {
                ints(env, arg)?
                    .first()
                    .copied()
                    .ok_or_else(|| EmueraError::code("CUPCHECKの引数が不足しています"))?
            };
            upcheck(env, target, code == CUPCHECK);
        }
        SORTCHARA => {
            if let InstructionArg::SortChara(sort) = arg {
                sort_characters(env, sort.sort_key.as_ref(), sort.order)?;
            }
        }
        VARSET | CVARSET | ARRAYSHIFT | ARRAYREMOVE | ARRAYSORT | ARRAYSORTLOCALE | MATCHALL | ARRAYCOPY | SPLIT | HTML_TAGSPLIT => array(env, arg)?,
        _ => return Err(EmueraError::code("Expected a character or array instruction")),
    }
    Ok(StepResult::Continue)
}

fn array(env: &mut ExecEnv<'_>, arg: &InstructionArg) -> Result<(), EmueraError> {
    use InstructionArg::*;
    let pos = position(env);
    match arg {
        VarSet(vs) => {
            let dst = Operand::resolve(env, &vs.var)?;
            // C# VARSET_Instruction: end, then start, then the value.
            let (value, start, end) = env.with_eval_ctx(pos, |ctx| {
                let end = vs.end.as_ref().map(|e| eval_int(e, ctx)).transpose()?;
                let start = vs.start.as_ref().map(|e| eval_int(e, ctx)).transpose()?.unwrap_or(0);
                let value = vs.val.as_ref().map(|e| eval_expr(e, ctx)).transpose()?.unwrap_or_else(|| dst.default_value());
                Ok::<_, EmueraError>((value, start, end))
            })?;
            let lengths = dst.lengths(env)?;
            if lengths.is_empty() { return dst.write(env, value); }
            let len = *lengths.last().unwrap();
            let (start, end) = ordered_bounds(start, end, len);
            let count = Some(end.saturating_sub(start));
            let bounds = range(start, count, len)?;
            if lengths.len() == 1 {
                // 高速経路: 1 次元の行はストレージを直接埋める (RESULTS 10000 要素などで要素ごとの
                // 書き込みが重かった)。直接書けない形 (プライベート等) は従来の経路。
                dst.validate_write(&value)?;
                let filled = dst.private.is_none() && {
                    let prefix = &dst.indices[..dst.indices.len().saturating_sub(1)];
                    let (s, e) = (bounds.start, bounds.end);
                    env.with_eval_ctx(position(env), |ctx| emuera_script::var_eval::fill_var_row(&dst.var, prefix, s, e, &value, ctx))?
                };
                if !filled {
                    dst.write_row(env, start, vec![value; bounds.len()])?;
                }
            } else {
                let offset = usize::from(dst.var.is_chara);
                let mut indices = dst.indices.clone();
                dst.with_elements(env, |elements| {
                    for_each_index(&lengths[..lengths.len() - 1], |prefix| {
                        indices[offset..offset + prefix.len()].copy_from_slice(prefix);
                        for i in bounds.clone() {
                            *indices.last_mut().unwrap() = i as i64;
                            dst.validate_write(&value)?;
                            elements.set(&indices, value.clone())?;
                        }
                        Ok(())
                    })
                })?;
            }
        }
        CVarSet(cvs) => {
            let dst = Operand::resolve(env, &cvs.var)?;
            let (index, start, end, value) = env.with_eval_ctx(pos, |ctx| {
                Ok::<_, EmueraError>((
                    match cvs.index.as_ref().map(|e| eval_expr(e, ctx)).transpose()? {
                        Some(Value::Int(index)) => index,
                        Some(Value::Str(keyword)) => {
                            let code = dst.var.var_code().ok_or_else(|| EmueraError::code("No keyword table for this array"))?;
                            ctx.constant.keyword_to_int(code, &keyword, 1)?
                        }
                        None => 0,
                    },
                    // C# CVARSET_Instruction: index, start, end, then the value.
                    cvs.start.as_ref().map(|e| eval_int(e, ctx)).transpose()?.unwrap_or(0),
                    cvs.end.as_ref().map(|e| eval_int(e, ctx)).transpose()?,
                    cvs.val.as_ref().map(|e| eval_expr(e, ctx)).transpose()?.unwrap_or_else(|| dst.default_value()),
                ))
            })?;
            let len = env.vars.characters.len();
            let (start, end) = ordered_bounds(start, end, len);
            let bounds = range(start, Some(end.saturating_sub(start)), len)?;
            let mut indices = dst.indices.clone();
            if indices.len() > 1 { indices[1] = index; }
            dst.with_elements(env, |elements| {
                for i in bounds {
                    indices[0] = i as i64;
                    dst.validate_write(&value)?;
                    elements.set(&indices, value.clone())?;
                }
                Ok(())
            })?;
        }
        ArrayShift(ash) => {
            // C# Process.ScriptProc ARRAYSHIFT: shift, start, count, then the fill value;
            // shift == 0 or count == 0 return before the remaining arguments are evaluated.
            require_array_1d(&ash.var, "ARRAYSHIFT")?;
            let dst = Operand::resolve(env, &ash.var)?;
            let shift = env.with_eval_ctx(pos, |ctx| eval_int(&ash.shift, ctx))? as i32;
            if shift == 0 {
                return Ok(());
            }
            let start = match &ash.start {
                Some(e) => env.with_eval_ctx(pos, |ctx| eval_int(e, ctx))? as i32,
                None => 0,
            };
            if start < 0 {
                return Err(EmueraError::code(format!("ARRAYSHIFTの第４引数が負の値({start})です")));
            }
            let count = match &ash.count {
                Some(e) => {
                    let n = env.with_eval_ctx(pos, |ctx| eval_int(e, ctx))? as i32;
                    if n < 0 {
                        return Err(EmueraError::code(format!("ARRAYSHIFTの第５引数が負の値({n})です")));
                    }
                    if n == 0 {
                        return Ok(());
                    }
                    Some(n)
                }
                None => None,
            };
            let fill = env.with_eval_ctx(pos, |ctx| eval_expr(&ash.fill, ctx))?;
            let len = dst.row_len(env)?;
            let start = start as usize;
            if start >= len {
                return Err(EmueraError::code(format!(
                    "命令ARRAYSHIFTの第４引数({start})が配列{}の範囲を超えています",
                    ash.var.name()
                )));
            }
            let count = count.map_or(len - start, |n| (n as usize).min(len - start));
            let bounds = start..start + count;
            let start = start as i64;
            let mut values = dst.read_row(env, bounds.clone())?;
            let amount = usize::try_from(shift.unsigned_abs()).unwrap_or(usize::MAX).min(values.len());
            let len = values.len();
            if shift < 0 {
                values.rotate_left(amount);
                values[len - amount..].fill(fill);
            } else {
                values.rotate_right(amount);
                values[..amount].fill(fill);
            }
            dst.write_row(env, start, values)?;
        }
        ArrayRemove(ar) => {
            // C# Process.ScriptProc ARRAYREMOVE + VariableEvaluator.RemoveArray. The C# message
            // for a negative count prints the start value; kept for parity.
            require_array_1d(&ar.var, "ARRAYREMOVE")?;
            let dst = Operand::resolve(env, &ar.var)?;
            let (start, count) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((eval_int(&ar.start, ctx)? as i32, eval_int(&ar.count, ctx)? as i32)))?;
            if start < 0 {
                return Err(EmueraError::code(format!("ARRAYREMOVEの第２引数が負の値({start})です")));
            }
            if count < 0 {
                return Err(EmueraError::code(format!("ARRAYREMOVEの第３引数が負の値({start})です")));
            }
            if count == 0 {
                return Ok(());
            }
            let len = dst.row_len(env)?;
            let start = start as usize;
            if start >= len {
                return Err(EmueraError::code(format!(
                    "命令ARRAYREMOVEの第２引数({start})が配列{}の範囲を超えています",
                    ar.var.name()
                )));
            }
            let end = start.saturating_add(count as usize).min(len);
            let mut values = dst.read_row(env, end..len)?;
            values.resize(len - start, dst.default_value());
            dst.write_row(env, start as i64, values)?;
        }
        ArraySort(asort) => {
            // C# Process.ScriptProc ARRAYSORT + VariableEvaluator.SortArray ("ARRAYRESORT" and the
            // start value in the negative-count message are C#'s own wording).
            require_array_1d(&asort.var, "ARRAYRESORT")?;
            let dst = Operand::resolve(env, &asort.var)?;
            let start = match &asort.start {
                Some(e) => env.with_eval_ctx(pos, |ctx| eval_int(e, ctx))? as i32,
                None => 0,
            };
            if start < 0 {
                return Err(EmueraError::code(format!("ARRAYSORTの第３引数が負の値({start})です")));
            }
            let count = match &asort.count {
                Some(e) => {
                    let n = env.with_eval_ctx(pos, |ctx| eval_int(e, ctx))? as i32;
                    if n < 0 {
                        return Err(EmueraError::code(format!("ARRAYSORTの第４引数が負の値({start})です")));
                    }
                    if n == 0 {
                        return Ok(());
                    }
                    n
                }
                None => -1,
            };
            let locale = asort.locale.as_ref().map(|e| env.with_eval_ctx(pos, |ctx| eval_str(e, ctx))).transpose()?;
            if let Some(name) = &locale {
                check_sort_locale(name)?;
            }
            let len = dst.row_len(env)?;
            let name = asort.var.name();
            if start as usize >= len {
                return Err(EmueraError::code(format!("命令ARRAYSORTの第３引数({start})が配列{name}の範囲を超えています")));
            }
            if i64::from(start) + i64::from(count) > len as i64 {
                return Err(EmueraError::code(format!(
                    "命令ARRAYSORTの第３引数({start})と第4変数({count})の和が配列{name}の範囲を超えています"
                )));
            }
            let start = start as i64;
            let count = if count <= 0 { len as i64 - start } else { i64::from(count) };
            let bounds = range(start, Some(count), len)?;
            let mut values = dst.read_row(env, bounds)?;
            if locale.is_some() {
                values.sort_by(|a, b| {
                    let cmp = match (a, b) {
                        (Value::Str(a), Value::Str(b)) => compare_locale(a, b),
                        _ => compare(a, b, SortOrder::Ascending),
                    };
                    if asort.order == SortOrder::Descending { cmp.reverse() } else { cmp }
                });
            } else {
                values.sort_by(|a, b| compare(a, b, asort.order));
            }
            dst.write_row(env, start, values)?;
        }
        MatchAll(ma) => {
            let op = Operand::resolve(env, &ma.var)?;
            let (value, start, end) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((
                emuera_script::eval_expr(&ma.value, ctx)?,
                ma.start.as_ref().map(|e| eval_int(e, ctx)).transpose()?.unwrap_or(0),
                ma.end.as_ref().map(|e| eval_int(e, ctx)).transpose()?,
            )))?;
            // キャラクタ変数はキャラ番号を、それ以外は配列の添字を走査する。
            let total = if op.var.is_chara { env.vars.characters.len() } else { op.row_len(env)? } as i64;
            let end = end.unwrap_or(total);
            if start < 0 || end < 0 {
                return Err(EmueraError::code("検索範囲に負の値が渡されました"));
            }
            if start > end {
                return Err(EmueraError::code("検索範囲の指定が不正です"));
            }
            if end > total {
                return Err(EmueraError::code("検索範囲が変数のサイズを超えています"));
            }
            let mut indices = op.indices.clone();
            if op.var.is_chara && indices.len() > 1 {
                indices[1] = ma.index.unwrap_or(0);
            }
            let mut found = vec![0];
            op.with_elements(env, |elements| {
                for i in start..end {
                    if op.var.is_chara {
                        indices[0] = i;
                    } else if let Some(last) = indices.last_mut() {
                        *last = i;
                    }
                    if elements.get(&indices)? == value {
                        found.push(i);
                    }
                }
                Ok(())
            })?;
            let count = found.len() as i64 - 1;
            found[0] = count;
            // RESULT に入りきらない分は件数だけ数える。
            env.vars.set_result_x(&found);
            env.vars.set_result(count);
        }
        ArrayCopy(ac) => {
            let (src, dst) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((eval_str(&ac.src, ctx)?, eval_str(&ac.dst, ctx)?)))?;
            let src = named_var(env, &src)?;
            let dst = named_var(env, &dst)?;
            let src = Operand::resolve(env, &src)?;
            let dst = Operand::resolve(env, &dst)?;
            let a = src.lengths(env)?;
            let b = dst.lengths(env)?;
            if a.is_empty() || a.len() != b.len() || src.var.is_chara || dst.var.is_chara || src.var.value_type != dst.var.value_type {
                return Err(EmueraError::code("ARRAYCOPY requires compatible non-character arrays"));
            }
            let overlap: Vec<_> = a.iter().zip(b.iter()).map(|(&a, &b)| a.min(b)).collect();
            let mut values = Vec::new();
            src.with_elements(env, |elements| {
                if overlap.contains(&0) {
                    return Ok(());
                }
                if let Some(block) = elements.block(&overlap) {
                    values = block;
                    return Ok(());
                }
                for_each_index(&overlap, |idx| {
                    values.push(elements.get(idx)?);
                    Ok(())
                })
            })?;
            dst.with_elements(env, |elements| {
                let Err(values) = elements.set_block(&overlap, values, |value| dst.validate_write(value).is_ok()) else {
                    return Ok(());
                };
                let mut values = values.into_iter();
                for_each_index(&overlap, |idx| {
                    let value = values.next().expect("one value per index");
                    dst.validate_write(&value)?;
                    elements.set(idx, value)
                })
            })?;
        }
        Split(sp) => {
            let (src, sep) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((eval_str(&sp.src, ctx)?, eval_str(&sp.sep, ctx)?)))?;
            let parts = if sep.is_empty() { vec![src.as_str()] } else { src.split(&sep).collect() };
            write_parts(env, &sp.dst, sp.count_var.as_ref(), parts)?;
        }
        HtmlTagSplit(hts) => {
            let src = env.with_eval_ctx(pos, |ctx| eval_str(&hts.src, ctx))?;
            if let Some(parts) = emuera_console::html::html_tag_split(&src) {
                // C# HTML_TAGSPLIT_Instruction: the count is written first, then the parts are
                // copied into the whole array from index 0 (`Var.GetArray()`), so the
                // destination's subscript is never evaluated.
                let total = parts.len() as i64;
                if let Some(var) = &hts.count_var {
                    Operand::resolve(env, var)?.write(env, Value::Int(total))?;
                } else {
                    env.vars.set_result(total);
                }
                let mut dst = match &hts.dst {
                    Some(dst) => dst.clone(),
                    None => named_var(env, "RESULTS")?,
                };
                dst.args = Box::default();
                let dst = Operand::resolve(env, &dst)?;
                let len = dst.row_len(env)?;
                dst.write_row(env, 0, parts.into_iter().take(len).map(Value::Str).collect())?;
            } else if let Some(var) = &hts.count_var {
                Operand::resolve(env, var)?.write(env, Value::Int(-1))?;
            } else {
                env.vars.set_result(-1);
            }
        }
        _ => return Err(EmueraError::code("Invalid array arguments")),
    }
    Ok(())
}

fn for_each_index(lengths: &[usize], mut f: impl FnMut(&[i64]) -> Result<(), EmueraError>) -> Result<(), EmueraError> {
    if lengths.contains(&0) { return Ok(()); }
    let mut indices = vec![0; lengths.len()];
    loop {
        f(&indices)?;
        let Some(axis) = (0..lengths.len()).rev().find(|&i| indices[i] as usize + 1 < lengths[i]) else { return Ok(()); };
        indices[axis] += 1;
        indices[axis + 1..].fill(0);
    }
}

fn write_parts(env: &mut ExecEnv<'_>, dst: &VariableRef, count: Option<&VariableRef>, parts: Vec<impl Into<String>>) -> Result<(), EmueraError> {
    // C# SPLIT (Process.ScriptProc.cs): the destination is a bare VariableToken written from
    // index 0, so its subscript is never evaluated.
    let mut dst = dst.clone();
    dst.args = Box::default();
    let dst = Operand::resolve(env, &dst)?;
    let count = count.map(|var| Operand::resolve(env, var)).transpose()?;
    let total = parts.len() as i64;
    let len = dst.row_len(env)?;
    if let Some(ref count) = count {
        count.validate(env, &Value::Int(total))?;
    }
    dst.write_row(env, 0, parts.into_iter().take(len).map(|s| Value::Str(s.into())).collect())?;
    if let Some(count) = count {
        count.write(env, Value::Int(total))?;
    } else {
        env.vars.set_result(total);
    }
    Ok(())
}

fn ordered_bounds(start: i64, end: Option<i64>, len: usize) -> (i64, i64) {
    let end = end.unwrap_or(len as i64);
    (start.min(end), start.max(end))
}

fn sort_characters(env: &mut ExecEnv<'_>, sort_key: Option<&(VariableRef, bool)>, order: SortOrder) -> Result<(), EmueraError> {
    // C# SORTCHARA_Instruction + VariableEvaluator.SortChara(fixMaster: true): the key element is
    // evaluated first, then the list is sorted in place (ties keep the current order) with MASTER
    // pinned at its index; TARGET/ASSI follow their characters.
    let var = if let Some((var, _is_str)) = sort_key {
        var.clone()
    } else {
        named_var(env, "NO")?
    };
    let mut dst = Operand::resolve(env, &var)?;
    let count = env.vars.characters.len();
    if count <= 1 {
        return Ok(());
    }
    let mut keys = Vec::with_capacity(count);
    for i in 0..count {
        dst.indices[0] = i as i64;
        keys.push((i, dst.read(env)?));
    }
    let in_range = |v: i64| usize::try_from(v).ok().filter(|&i| i < count);
    let master = in_range(env.vars.master());
    let target = in_range(env.vars.target());
    let assi = in_range(env.vars.assi());
    if let Some(master) = master {
        if count <= 2 {
            return Ok(());
        }
        keys.remove(master);
    }
    keys.sort_by(|(_, a), (_, b)| {
        let cmp = match (a, b) {
            (Value::Str(a), Value::Str(b)) => compare_locale(a, b),
            _ => compare(a, b, SortOrder::Ascending),
        };
        if order == SortOrder::Descending { cmp.reverse() } else { cmp }
    });
    let mut permutation: Vec<usize> = keys.into_iter().map(|(i, _)| i).collect();
    if let Some(master) = master {
        permutation.insert(master, master);
    }
    let mut old: Vec<Option<_>> = std::mem::take(&mut *env.vars.characters).into_iter().map(Some).collect();
    let reordered: Vec<_> = permutation.iter().map(|&i| old[i].take().expect("permutation")).collect();
    env.vars.characters.extend(reordered);
    let new_pos = |old: usize| permutation.iter().position(|&i| i == old).expect("permutation") as i64;
    if let Some(target) = target {
        env.vars.set_target(new_pos(target));
    }
    if let Some(assi) = assi {
        env.vars.set_assi(new_pos(assi));
    }
    Ok(())
}

/// Evaluates the integer arguments one at a time, running `f` after each.
fn for_each_int_arg(
    env: &mut ExecEnv<'_>,
    arg: &InstructionArg,
    mut f: impl FnMut(&mut ExecEnv<'_>, i64) -> Result<(), EmueraError>,
) -> Result<(), EmueraError> {
    let exprs: &[Expr] = match arg {
        InstructionArg::Int(expr) | InstructionArg::OptInt(Some(expr)) => std::slice::from_ref(expr),
        InstructionArg::IntVec(exprs) => exprs,
        _ => &[],
    };
    let pos = position(env);
    for expr in exprs {
        let value = env.with_eval_ctx(pos, |ctx| emuera_script::eval_int(expr, ctx))?;
        f(env, value)?;
    }
    Ok(())
}

fn reorder_characters(env: &mut ExecEnv<'_>, indices: &[i64]) -> Result<(), EmueraError> {
    let len = env.vars.characters.len();
    if let Some(&bad) = indices.iter().find(|&&index| index >= 0 && index as usize >= len) {
        return Err(EmueraError::code(format!("Character index out of range ({bad})")));
    }
    // C# VariableEvaluator.PickUpChara: TARGET/ASSI/MASTER are matched against the pick list
    // as it is rewritten by the swaps (`pickList[IndexOf(i)] = pickList[i]`), so a character
    // that was swapped out of its slot before its turn is no longer found.
    let mut pick: Vec<i64> = Vec::new();
    for &index in indices {
        if index >= 0 && !pick.contains(&index) {
            pick.push(index);
        }
    }
    let (old_target, old_assi, old_master) = (env.vars.target(), env.vars.assi(), env.vars.master());
    let (mut target, mut assi, mut master) = (-1_i64, -1_i64, -1_i64);
    for i in 0..pick.len() {
        if pick[i] != i as i64
            && let Some(j) = pick.iter().position(|&x| x == i as i64)
            && j > i
        {
            pick[j] = pick[i];
        }
        if target < 0 && pick[i] == old_target { target = i as i64; }
        if assi < 0 && pick[i] == old_assi { assi = i as i64; }
        if master < 0 && pick[i] == old_master { master = i as i64; }
    }
    env.vars.pickup_chara(indices)?;
    env.vars.set_target(target);
    env.vars.set_master(master);
    env.vars.set_assi(assi);
    Ok(())
}

fn upcheck(env: &mut ExecEnv<'_>, target: i64, character_scoped: bool) {
    let index = target as usize;
    let (up, down) = if character_scoped {
        let Some(chara) = env.vars.characters.get_mut(index) else { return; };
        let up = &mut chara.data_integer_array[VariableCode::CUP.slot_index()];
        let old_up = up.clone();
        up.fill(0);
        let down = &mut chara.data_integer_array[VariableCode::CDOWN.slot_index()];
        let old_down = down.clone();
        down.fill(0);
        (old_up, old_down)
    } else {
        let up = env.vars.int_1d(VariableCode::UP).to_vec();
        let down = env.vars.int_1d(VariableCode::DOWN).to_vec();
        env.vars.int_1d_mut(VariableCode::UP).fill(0);
        env.vars.int_1d_mut(VariableCode::DOWN).fill(0);
        (up, down)
    };
    let skip = env.state.skip_print();
    let Some(chara) = env.vars.characters.get_mut(index) else { return; };
    let names = env.constant.csv_name_list(CsvNameTable::Palam);
    for (i, (param, (up, down))) in chara.data_integer_array[VariableCode::PALAM.slot_index()].iter_mut().zip(up.into_iter().zip(down)).enumerate() {
        if up <= 0 && down <= 0 { continue; }
        let prev = *param;
        *param = prev.wrapping_add(up).wrapping_sub(down);
        if !skip {
            let name = names.get(i).and_then(Option::as_deref).unwrap_or_default();
            let mut line = format!("{name} {prev}");
            if up > 0 { line.push_str(&format!("+{up}")); }
            if down > 0 { line.push_str(&format!("-{down}")); }
            line.push_str(&format!("={param}"));
            env.console.emit_print(&line);
            env.console.emit_new_line();
        }
    }
}
