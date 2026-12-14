use super::*;
use emuera_core::same_name;

// =====================================================================================
// REF resolution & private variable storage
// =====================================================================================

/// `(slot index, key, definition)` of private `name` in `label`.
pub(super) fn find_private<'p>(
    program: &'p Program,
    idents: &IdentifierDictionary,
    label: LabelId,
    name: &str,
) -> Option<(usize, &'p str, &'p UserDefinedVarDef)> {
    // 性能: 変数アクセスのたびに呼ばれるため、まず生の名前で引き (キーは正規化済みで冪等なので
    // 一致すれば同じ変数)、外れた時だけ正規化した名前を作る。キーは定義表から借用する。
    let defs = program.get_label(label).private_vars();
    // Most functions declare a handful of privates: comparing the few keys (length first) beats
    // hashing the name.
    if defs.len() <= 8 {
        if let Some((i, (k, d))) = defs.iter().enumerate().find(|(_, (k, _))| k.as_str() == name) {
            return Some((i, k.as_str(), d));
        }
    } else if let Some((i, k, d)) = defs.get_full(name) {
        return Some((i, k.as_str(), d));
    }
    defs.get_full(idents.norm_var(name).as_str()).map(|(i, k, d)| (i, k.as_str(), d))
}

/// Slot index of the private `name` (a normalized key) in `label`.
pub(super) fn private_index(program: &Program, label: LabelId, name: &str) -> Option<usize> {
    program.get_label(label).private_vars().get_index_of(name)
}

/// Dynamic private `name` of the frame at `depth` (indexed by that frame's current label).
pub(super) fn frame_private<'s>(state: &'s ProcessState, program: &Program, depth: usize, name: &str) -> Option<&'s PrivateSlot> {
    let frame = state.frames().get(depth)?;
    frame.privates.get(private_index(program, frame.current_label, name)?)
}

pub(super) fn frame_private_mut<'s>(
    state: &'s mut ProcessState,
    program: &Program,
    depth: usize,
    name: &str,
) -> Option<&'s mut PrivateSlot> {
    let frame = state.frames_mut().get_mut(depth)?;
    let index = private_index(program, frame.current_label, name)?;
    frame.privates.get_mut(index)
}

/// Target a `REF` private is bound to in `frame` (`REF` statement or `REF` parameter).
pub(super) fn bound_ref<'s>(
    frame: &'s CallFrame,
    label: &FunctionLabel,
    idents: &IdentifierDictionary,
    key: &str,
) -> Option<&'s ResolvedRefTarget> {
    if let Some(bind) = frame.ref_binds.get(key) {
        return bind.as_ref();
    }
    for (i, p) in label.params.iter().enumerate() {
        if p.is_ref
            && let VarTarget::UserPrivate { name: n, .. } = &p.var.target
            && idents.norm_var(n) == key
            && let Some(Some(t)) = frame.ref_args.get(i)
        {
            return Some(t);
        }
    }
    None
}

/// Current frame, its label, normalized key and definition of private `name`.
pub(super) fn private_ctx<'s, 'p>(
    state: &'s ProcessState,
    program: &'p Program,
    idents: &IdentifierDictionary,
    name: &str,
    slot: u32,
) -> Result<(&'s CallFrame, LabelId, usize, &'p str, &'p UserDefinedVarDef), EmueraError> {
    let frame = state.current_frame().ok_or_else(|| {
        EmueraError::code(format!(
            "実行中の関数が存在しないためプライベート変数{name}を参照できません"
        ))
    })?;
    let label = frame.current_label;
    let linked = program.get_label(label).private_vars().get_index(slot as usize)
        .filter(|(key, def)| {
            if program.generation() == 0 {
                debug_assert!(same_name(&def.name, name) || same_name(key, name));
                true
            } else {
                same_name(&def.name, name) || same_name(key, name)
            }
        })
        .map(|(key, def)| (slot as usize, key.as_str(), def));
    let (index, key, def) = linked.or_else(|| find_private(program, idents, label, name)).ok_or_else(|| {
        EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
    })?;
    Ok((frame, label, index, key, def))
}

/// A linked slot may be stale after reload. Only use it if the definition still matches.
pub(super) fn linked_int_scope(
    program: &Program, label: LabelId, name: &str, index: usize,
) -> Option<UserDefScope> {
    let (key, def) = program.get_label(label).private_vars().get_index(index)?;
    if def.is_ref || def.is_const || def.is_str {
        return None;
    }
    if program.generation() == 0 {
        debug_assert!(same_name(&def.name, name) || same_name(key, name));
    } else if !same_name(&def.name, name) && !same_name(key, name) {
        return None;
    }
    Some(def.scope)
}

pub(super) fn set_private_impl(
    state: &mut ProcessState,
    program: &Program,
    env: &mut EvalEnv<'_>,
    name: &str,
    slot: u32,
    indices: &[i64],
    value: Value,
) -> Result<(), EmueraError> {
    let (label_id, index, key, def) = {
        let (_, label_id, index, key, def) = private_ctx(state, program, env.idents, name, slot)?;
        (label_id, index, key, def)
    };
    if def.is_const {
        return Err(EmueraError::code(format!(
            "読み取り専用の変数{name}に代入しようとしました"
        )));
    }
    if def.is_ref {
        let target = {
            let frame = state.current_frame().expect("checked by private_ctx");
            bound_ref(frame, program.get_label(label_id), env.idents, key)
                .cloned()
                .ok_or_else(|| EmueraError::code(format!("参照型変数{name}は何も参照していません")))?
        };
        return ref_set(&target, indices, value, env.vars, env.constant, state, program);
    }
    if def.scope == UserDefScope::PrivateDynamic {
        let frame = state.current_frame_mut().expect("checked by private_ctx");
        frame.privates.get_or_insert_with(index, || slot_from_def(def)).set(indices, value)
    } else {
        state
            .static_privates
            .get_or_insert_with(label_id, index, || slot_from_def(def))
            .set(indices, value)
    }
}

/// Resolves `var` to the storage it designates in the current frame.
/// When `allow_const` is `false` (for `REF` bindings and `REF` parameters), read-only
/// targets (`#DIM CONST`, global constants, built-in constants/calc vars) are rejected.
pub(super) fn resolve_ref_core(
    state: &ProcessState,
    program: &Program,
    idents: &IdentifierDictionary,
    vars: &VariableData,
    var: &VariableRef,
    evaluated_chara: Option<usize>,
    allow_const: bool,
) -> Result<ResolvedRefTarget, EmueraError> {
    Ok(match &var.target {
        VarTarget::Builtin(code) => {
            if !allow_const && (code.is_const() || code.is_calc() || code.is_unchangeable()) {
                return Err(EmueraError::code(format!(
                    "読み取り専用の変数{}は参照型変数に指定できません",
                    code.canonical_name()
                )));
            }
            ResolvedRefTarget::Builtin {
                code: *code,
                chara: if code.is_chara() { evaluated_chara } else { None },
            }
        }
        VarTarget::Local { code, sub_key, .. } => {
            let key = match sub_key {
                Some(k) if !k.is_empty() => k.to_string(),
                _ => state
                    .current_frame()
                    .map(|f| f.local_key.clone())
                    .ok_or_else(|| {
                        EmueraError::code(format!(
                            "実行中の関数が存在しないため{}を参照できません",
                            code.canonical_name()
                        ))
                    })?,
            };
            ResolvedRefTarget::Local { code: *code, key }
        }
        VarTarget::UserGlobal { name, .. } => {
            if !allow_const
                && (var.is_const
                    || vars
                        .user_def_defs
                        .iter()
                        .any(|d| d.name.as_str() == name.as_ref() && d.is_const))
            {
                return Err(EmueraError::code(format!(
                    "定数{name}は参照型変数に指定できません"
                )));
            }
            ResolvedRefTarget::UserGlobal { name: name.to_string() }
        }
        VarTarget::UserChara { name, slot } => {
            if !allow_const
                && (var.is_const
                    || vars
                        .user_def_chara_defs
                        .get(*slot as usize)
                        .is_some_and(|d| d.is_const))
            {
                return Err(EmueraError::code(format!(
                    "定数{name}は参照型変数に指定できません"
                )));
            }
            ResolvedRefTarget::UserChara {
                name: name.to_string(),
                slot: *slot as usize,
                chara: evaluated_chara.unwrap_or(usize::MAX),
            }
        }
        VarTarget::UserPrivate { name, slot } => {
            let (frame, label_id, _, key, def) = private_ctx(state, program, idents, name, *slot)?;
            if !allow_const && def.is_const {
                return Err(EmueraError::code(format!(
                    "定数{name}は参照型変数に指定できません"
                )));
            }
            if def.is_ref {
                bound_ref(frame, program.get_label(label_id), idents, key)
                    .cloned()
                    .ok_or_else(|| {
                        EmueraError::code(format!("参照型変数{name}は何も参照していません"))
                    })?
            } else if def.scope == UserDefScope::PrivateDynamic && !def.is_const {
                ResolvedRefTarget::UserPrivate {
                    frame_depth: state.frames().len() - 1,
                    name: key.to_owned(),
                }
            } else {
                ResolvedRefTarget::StaticPrivate {
                    label: label_id,
                    name: key.to_owned(),
                }
            }
        }
    })
}

pub(super) fn chk(v: i64, len: usize, name: &str, arg_no: usize) -> Result<usize, EmueraError> {
    if v < 0 || (v as usize) >= len {
        return Err(EmueraError::code(emuera_script::var_eval::out_of_range_message(
            emuera_script::var_eval::ArrayKind::Plain,
            name,
            arg_no,
            v,
        )));
    }
    Ok(v as usize)
}

pub(super) fn chk_chara(v: i64, len: usize, name: &str) -> Result<usize, EmueraError> {
    if v < 0 || (v as usize) >= len {
        return Err(EmueraError::code(format!(
            "キャラクタ配列変数{name}の第１引数({v})はキャラ登録番号の範囲外です"
        )));
    }
    Ok(v as usize)
}

pub(super) fn ix(indices: &[i64], k: usize) -> i64 {
    indices.get(k).copied().unwrap_or(0)
}

/// Splits a character-variable access into (character index, element indices).
/// `fixed == None` (or `usize::MAX`) means the character index is the first element of `indices`.
pub(super) fn split_chara<'i>(
    fixed: Option<usize>,
    indices: &'i [i64],
    elem_dims: usize,
    chara_count: usize,
    name: &str,
) -> Result<(usize, &'i [i64]), EmueraError> {
    match fixed {
        Some(c) if c != usize::MAX => {
            if c >= chara_count {
                return Err(chk_chara(c as i64, chara_count, name).unwrap_err());
            }
            let rest = if indices.len() > elem_dims {
                &indices[indices.len() - elem_dims..]
            } else {
                indices
            };
            Ok((c, rest))
        }
        _ => {
            let c = chk_chara(ix(indices, 0), chara_count, name)?;
            Ok((c, indices.get(1..).unwrap_or(&[])))
        }
    }
}

pub(super) fn builtin_elem_dims(code: VariableCode) -> usize {
    if code.is_array_3d() {
        3
    } else if code.is_array_2d() {
        2
    } else if code.is_array_1d() {
        1
    } else {
        0
    }
}

pub(super) fn type_mismatch(name: &str) -> EmueraError {
    EmueraError::code(format!("変数{name}に型の異なる値を代入しようとしました"))
}

pub(super) fn ref_get(
    target: &ResolvedRefTarget,
    indices: &[i64],
    vars: &VariableData,
    constant: &ConstantData,
    state: &ProcessState,
    program: &Program,
) -> Result<Value, EmueraError> {
    match target {
        ResolvedRefTarget::Builtin { code, chara } => {
            let code = *code;
            let name = code.canonical_name();
            let s = code.slot_index();
            if code.is_chara() {
                let (c, r) =
                    split_chara(*chara, indices, builtin_elem_dims(code), vars.characters.len(), name)?;
                let ch = &vars.characters[c];
                return Ok(if code.is_int() {
                    Value::Int(if code.is_array_2d() {
                        let a = &ch.data_integer_array_2d[s];
                        let (i, j) = (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                        a.get(i, j).copied().unwrap_or(0)
                    } else if code.is_array_1d() {
                        let (len, value) = ch.data_integer_array.element_1d(s, ix(r, 0) as usize);
                        chk(ix(r, 0), len, name, 2)?;
                        value.copied().unwrap_or(0)
                    } else {
                        ch.data_integer[s]
                    })
                } else {
                    Value::Str(if code.is_array_2d() {
                        let a = &ch.data_string_array_2d[s];
                        let (i, j) = (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                        a.get(i, j).cloned().flatten().unwrap_or_default()
                    } else if code.is_array_1d() {
                        let a = &ch.data_string_array[s];
                        a[chk(ix(r, 0), a.len(), name, 2)?].clone().unwrap_or_default()
                    } else {
                        ch.data_string[s].clone().unwrap_or_default()
                    })
                });
            }
            let r = indices;
            Ok(if code.is_int() {
                Value::Int(if code.is_array_3d() {
                    let a = &vars.data_integer_array_3d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.get(i, j, k).copied().unwrap_or(0)
                } else if code.is_array_2d() {
                    let a = &vars.data_integer_array_2d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.get(i, j).copied().unwrap_or(0)
                } else if code.is_array_1d() {
                    let (len, value) = vars.data_integer_array.element_1d(s, ix(r, 0) as usize);
                    chk(ix(r, 0), len, name, 1)?;
                    value.copied().unwrap_or(0)
                } else {
                    vars.data_integer[s]
                })
            } else {
                Value::Str(if code.is_array_3d() {
                    let a = &vars.data_string_array_3d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.get(i, j, k).cloned().flatten().unwrap_or_default()
                } else if code.is_array_2d() {
                    let a = &vars.data_string_array_2d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.get(i, j).cloned().flatten().unwrap_or_default()
                } else if code.is_array_1d() {
                    let a = &vars.data_string_array[s];
                    a[chk(ix(r, 0), a.len(), name, 1)?].clone().unwrap_or_default()
                } else {
                    vars.data_string[s].clone().unwrap_or_default()
                })
            })
        }
        ResolvedRefTarget::Local { code, key } => {
            let name = code.canonical_name();
            let k = (*code, key.clone());
            if code.is_int() {
                let len = vars
                    .local_ints
                    .get(&k)
                    .map_or(constant.variable_int_array_length[code.slot_index()], Vec::len);
                let i = chk(ix(indices, 0), len, name, 1)?;
                Ok(Value::Int(
                    vars.local_ints.get(&k).and_then(|v| v.get(i)).copied().unwrap_or(0),
                ))
            } else {
                let len = vars
                    .local_strs
                    .get(&k)
                    .map_or(constant.variable_str_array_length[code.slot_index()], Vec::len);
                let i = chk(ix(indices, 0), len, name, 1)?;
                Ok(Value::Str(
                    vars.local_strs
                        .get(&k)
                        .and_then(|v| v.get(i))
                        .cloned()
                        .flatten()
                        .unwrap_or_default(),
                ))
            }
        }
        ResolvedRefTarget::UserGlobal { name } => {
            let storage = vars
                .user_def_storage
                .get(name)
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            let r = indices;
            Ok(match storage {
                UserDefinedVarStorage::Int1D(v) => Value::Int(v[chk(ix(r, 0), v.len(), name, 1)?]),
                UserDefinedVarStorage::Int2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    Value::Int(a.get(i, j).copied().unwrap_or(0))
                }
                UserDefinedVarStorage::Int3D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    Value::Int(a.get(i, j, k).copied().unwrap_or(0))
                }
                UserDefinedVarStorage::Str1D(v) => Value::Str(
                    v[chk(ix(r, 0), v.len(), name, 1)?].clone().unwrap_or_default(),
                ),
                UserDefinedVarStorage::Str2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    Value::Str(a.get(i, j).cloned().flatten().unwrap_or_default())
                }
                UserDefinedVarStorage::Str3D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    Value::Str(a.get(i, j, k).cloned().flatten().unwrap_or_default())
                }
            })
        }
        ResolvedRefTarget::UserChara { name, slot, chara } => {
            let dims = vars
                .user_def_chara_defs
                .get(*slot)
                .map_or(1, |d| d.lengths.len());
            let (c, r) = split_chara(Some(*chara), indices, dims, vars.characters.len(), name)?;
            let arr = vars.characters[c]
                .user_def_vars
                .get(*slot)
                .ok_or_else(|| EmueraError::exe("未登録キャラ変数"))?;
            Ok(match arr {
                UserDefCharaArray::Int1D(v) => Value::Int(v[chk(ix(r, 0), v.len(), name, 2)?]),
                UserDefCharaArray::Int2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    Value::Int(a.get(i, j).copied().unwrap_or(0))
                }
                UserDefCharaArray::Str1D(v) => Value::Str(
                    v[chk(ix(r, 0), v.len(), name, 2)?].clone().unwrap_or_default(),
                ),
                UserDefCharaArray::Str2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    Value::Str(a.get(i, j).cloned().flatten().unwrap_or_default())
                }
            })
        }
        ResolvedRefTarget::StaticPrivate { label, name } => {
            let (index, _, def) = program.get_label(*label).private_vars().get_full(name).ok_or_else(|| {
                EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
            })?;
            match state.static_privates.get(*label, index) {
                Some(slot) => slot.get(indices),
                None => def_default_get(def, indices),
            }
        }
        ResolvedRefTarget::UserPrivate { frame_depth, name } => frame_private(state, program, *frame_depth, name)
            .ok_or_else(|| EmueraError::code(format!("参照先の変数{name}は既に解放されています")))?
            .get(indices),
    }
}

pub(super) fn ref_set(
    target: &ResolvedRefTarget,
    indices: &[i64],
    value: Value,
    vars: &mut VariableData,
    constant: &ConstantData,
    state: &mut ProcessState,
    program: &Program,
) -> Result<(), EmueraError> {
    match target {
        ResolvedRefTarget::Builtin { code, chara } => {
            let code = *code;
            let name = code.canonical_name();
            let s = code.slot_index();
            if code.is_const() || code.is_calc() || code.is_unchangeable() {
                return Err(EmueraError::code(format!(
                    "読み取り専用の変数{name}に代入しようとしました"
                )));
            }
            if code.is_chara() {
                let n = vars.characters.len();
                let (c, r) = split_chara(*chara, indices, builtin_elem_dims(code), n, name)?;
                let ch = &mut vars.characters[c];
                match value {
                    Value::Int(x) if code.is_int() => {
                        if code.is_array_2d() {
                            let a = &mut ch.data_integer_array_2d[s];
                            let (i, j) =
                                (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                            a.set(i, j, x);
                        } else if code.is_array_1d() {
                            let a = &mut ch.data_integer_array;
                            let i = chk(ix(r, 0), a.element_1d(s, 0).0, name, 2)?;
                            a.set_element_1d(s, i, x);
                        } else {
                            ch.data_integer[s] = x;
                        }
                    }
                    Value::Str(x) if code.is_str() => {
                        if code.is_array_2d() {
                            let a = &mut ch.data_string_array_2d[s];
                            let (i, j) =
                                (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                            a.set(i, j, Some(x));
                        } else if code.is_array_1d() {
                            let a = &mut ch.data_string_array[s];
                            let i = chk(ix(r, 0), a.len(), name, 2)?;
                            a[i] = Some(x);
                        } else {
                            ch.data_string[s] = Some(x);
                        }
                    }
                    _ => return Err(type_mismatch(name)),
                }
                return Ok(());
            }
            let r = indices;
            match value {
                Value::Int(x) if code.is_int() => {
                    if code.is_array_3d() {
                        let a = &mut vars.data_integer_array_3d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        let k = chk(ix(r, 2), a.d2, name, 3)?;
                        a.set(i, j, k, x);
                    } else if code.is_array_2d() {
                        let a = &mut vars.data_integer_array_2d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        a.set(i, j, x);
                    } else if code.is_array_1d() {
                        let a = &mut vars.data_integer_array;
                        let i = chk(ix(r, 0), a.element_1d(s, 0).0, name, 1)?;
                        a.set_element_1d(s, i, x);
                    } else {
                        vars.data_integer[s] = x;
                    }
                }
                Value::Str(x) if code.is_str() => {
                    if code.is_array_3d() {
                        let a = &mut vars.data_string_array_3d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        let k = chk(ix(r, 2), a.d2, name, 3)?;
                        a.set(i, j, k, Some(x));
                    } else if code.is_array_2d() {
                        let a = &mut vars.data_string_array_2d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        a.set(i, j, Some(x));
                    } else if code.is_array_1d() {
                        let a = &mut vars.data_string_array[s];
                        let i = chk(ix(r, 0), a.len(), name, 1)?;
                        a[i] = Some(x);
                    } else {
                        vars.data_string[s] = Some(x);
                    }
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::Local { code, key } => {
            let name = code.canonical_name();
            let k = (*code, key.clone());
            match value {
                Value::Int(x) if code.is_int() => {
                    let def_len = constant.variable_int_array_length[code.slot_index()];
                    let v = vars.local_ints.get_or_insert_with(&k, || vec![0; def_len]);
                    let i = chk(ix(indices, 0), v.len(), name, 1)?;
                    v[i] = x;
                }
                Value::Str(x) if code.is_str() => {
                    let def_len = constant.variable_str_array_length[code.slot_index()];
                    let v = vars.local_strs.get_or_insert_with(&k, || vec![None; def_len]);
                    let i = chk(ix(indices, 0), v.len(), name, 1)?;
                    v[i] = Some(x);
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::UserGlobal { name } => {
            if vars.user_def_defs.iter().any(|d| &d.name == name && d.is_const) {
                return Err(EmueraError::code(format!(
                    "読み取り専用の変数{name}に代入しようとしました"
                )));
            }
            let storage = vars
                .user_def_storage
                .get_mut(name)
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            let r = indices;
            match (storage, value) {
                (UserDefinedVarStorage::Int1D(v), Value::Int(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 1)?;
                    v[i] = x;
                }
                (UserDefinedVarStorage::Int2D(a), Value::Int(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.set(i, j, x);
                }
                (UserDefinedVarStorage::Int3D(a), Value::Int(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.set(i, j, k, x);
                }
                (UserDefinedVarStorage::Str1D(v), Value::Str(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 1)?;
                    v[i] = Some(x);
                }
                (UserDefinedVarStorage::Str2D(a), Value::Str(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.set(i, j, Some(x));
                }
                (UserDefinedVarStorage::Str3D(a), Value::Str(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.set(i, j, k, Some(x));
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::UserChara { name, slot, chara } => {
            if vars.user_def_chara_defs.get(*slot).is_some_and(|d| d.is_const) {
                return Err(EmueraError::code(format!(
                    "読み取り専用の変数{name}に代入しようとしました"
                )));
            }
            let dims = vars
                .user_def_chara_defs
                .get(*slot)
                .map_or(1, |d| d.lengths.len());
            let n = vars.characters.len();
            let (c, r) = split_chara(Some(*chara), indices, dims, n, name)?;
            let arr = vars.characters[c]
                .user_def_vars
                .get_mut(*slot)
                .ok_or_else(|| EmueraError::exe("未登録キャラ変数"))?;
            match (arr, value) {
                (UserDefCharaArray::Int1D(v), Value::Int(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 2)?;
                    v[i] = x;
                }
                (UserDefCharaArray::Int2D(a), Value::Int(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    a.set(i, j, x);
                }
                (UserDefCharaArray::Str1D(v), Value::Str(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 2)?;
                    v[i] = Some(x);
                }
                (UserDefCharaArray::Str2D(a), Value::Str(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    a.set(i, j, Some(x));
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::StaticPrivate { label, name } => {
            let (index, _, def) = program.get_label(*label).private_vars().get_full(name).ok_or_else(|| {
                EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
            })?;
            if def.is_const {
                return Err(EmueraError::code(format!(
                    "読み取り専用の変数{name}に代入しようとしました"
                )));
            }
            state
                .static_privates
                .get_or_insert_with(*label, index, || slot_from_def(def))
                .set(indices, value)
        }
        ResolvedRefTarget::UserPrivate { frame_depth, name } => frame_private_mut(state, program, *frame_depth, name)
            .ok_or_else(|| EmueraError::code(format!("参照先の変数{name}は既に解放されています")))?
            .set(indices, value),
    }
}

pub(super) fn ref_lengths(
    target: &ResolvedRefTarget,
    vars: &VariableData,
    constant: &ConstantData,
    state: &ProcessState,
    program: &Program,
) -> Result<VarLengths, EmueraError> {
    match target {
        ResolvedRefTarget::Builtin { code, .. } => {
            let code = *code;
            let s = code.slot_index();
            Ok(if code.is_chara() {
                if code.is_array_2d() {
                    let (a, b) = if code.is_int() {
                        constant.character_int_array_2d_length[s]
                    } else {
                        constant.character_str_array_2d_length[s]
                    };
                    VarLengths::from_2(a, b)
                } else if code.is_array_1d() {
                    VarLengths::from_1(if code.is_int() {
                        constant.character_int_array_length[s]
                    } else {
                        constant.character_str_array_length[s]
                    })
                } else {
                    VarLengths::from_slice(&[])
                }
            } else if code.is_array_3d() {
                if code.is_int() {
                    let a = &vars.data_integer_array_3d[s];
                    VarLengths::from_3(a.d0, a.d1, a.d2)
                } else {
                    let a = &vars.data_string_array_3d[s];
                    VarLengths::from_3(a.d0, a.d1, a.d2)
                }
            } else if code.is_array_2d() {
                if code.is_int() {
                    let a = &vars.data_integer_array_2d[s];
                    VarLengths::from_2(a.d0, a.d1)
                } else {
                    let a = &vars.data_string_array_2d[s];
                    VarLengths::from_2(a.d0, a.d1)
                }
            } else if code.is_array_1d() {
                VarLengths::from_1(if code.is_int() {
                    vars.data_integer_array[s].len()
                } else {
                    vars.data_string_array[s].len()
                })
            } else {
                VarLengths::from_slice(&[])
            })
        }
        ResolvedRefTarget::Local { code, key } => {
            let k = (*code, key.as_str());
            Ok(VarLengths::from_1(if code.is_int() {
                vars.local_ints
                    .get(&k)
                    .map_or(constant.variable_int_array_length[code.slot_index()], Vec::len)
            } else {
                vars.local_strs
                    .get(&k)
                    .map_or(constant.variable_str_array_length[code.slot_index()], Vec::len)
            }))
        }
        ResolvedRefTarget::UserGlobal { name } => vars
            .user_def_defs
            .iter()
            .find(|d| &d.name == name)
            .map(|d| VarLengths::from_slice(&d.lengths))
            .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}"))),
        ResolvedRefTarget::UserChara { slot, .. } => vars
            .user_def_chara_defs
            .get(*slot)
            .map(|d| VarLengths::from_slice(&d.lengths))
            .ok_or_else(|| EmueraError::exe("未登録キャラ変数")),
        ResolvedRefTarget::StaticPrivate { label, name } => {
            let (index, _, def) = program.get_label(*label).private_vars().get_full(name).ok_or_else(|| {
                EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
            })?;
            Ok(state.static_privates.get(*label, index).map_or_else(|| VarLengths::from_slice(&def.lengths), |slot| VarLengths::from_slice(&slot.lengths)))
        }
        ResolvedRefTarget::UserPrivate { frame_depth, name } => frame_private(state, program, *frame_depth, name)
            .map(|s| VarLengths::from_slice(&s.lengths))
            .ok_or_else(|| EmueraError::code(format!("参照先の変数{name}は既に解放されています"))),
    }
}
