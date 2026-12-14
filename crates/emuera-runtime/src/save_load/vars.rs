use super::*;

// variable <-> SaveVal / LoadTarget bridges
// ---------------------------------------------------------------------------------------------

pub(super) fn builtin_save_val(vars: &VariableData, code: VariableCode) -> Option<SaveVal<'_>> {
    let slot = code.slot_index();
    match (code.is_int(), code.dimensions()) {
        (true, 0) => vars.data_integer.get(slot).map(|v| SaveVal::Int(*v)),
        (false, 0) => vars
            .data_string
            .get(slot)?
            .as_deref()
            .map(SaveVal::Str),
        (true, 1) => vars.data_integer_array.get(slot).map(|a| SaveVal::I1(a)),
        (false, 1) => vars.data_string_array.get(slot).map(|a| SaveVal::S1(a)),
        (true, 2) => vars
            .data_integer_array_2d
            .get(slot)
            .map(|a| SaveVal::I2(a.d0, a.d1, a.as_raw_slice())),
        (false, 2) => vars
            .data_string_array_2d
            .get(slot)
            .map(|a| SaveVal::S2(a.d0, a.d1, a.as_raw_slice())),
        (true, 3) => vars
            .data_integer_array_3d
            .get(slot)
            .map(|a| SaveVal::I3(a.d0, a.d1, a.d2, a.as_raw_slice())),
        (false, 3) => vars
            .data_string_array_3d
            .get(slot)
            .map(|a| SaveVal::S3(a.d0, a.d1, a.d2, a.as_raw_slice())),
        _ => None,
    }
}

pub(super) fn builtin_target(vars: &mut VariableData, code: VariableCode) -> Option<LoadTarget<'_>> {
    let slot = code.slot_index();
    match (code.is_int(), code.dimensions()) {
        (true, 0) => vars.data_integer.get_mut(slot).map(LoadTarget::Int),
        (false, 0) => vars.data_string.get_mut(slot).map(LoadTarget::Str),
        (true, 1) => vars
            .data_integer_array
            .get_mut(slot)
            .map(|a| LoadTarget::I1(a.as_mut_slice())),
        (false, 1) => vars
            .data_string_array
            .get_mut(slot)
            .map(|a| LoadTarget::S1(a.as_mut_slice())),
        (true, 2) => vars.data_integer_array_2d.get_mut(slot).map(LoadTarget::I2),
        (false, 2) => vars.data_string_array_2d.get_mut(slot).map(LoadTarget::S2),
        (true, 3) => vars.data_integer_array_3d.get_mut(slot).map(LoadTarget::I3),
        (false, 3) => vars.data_string_array_3d.get_mut(slot).map(LoadTarget::S3),
        _ => None,
    }
}

pub(super) fn chara_save_val(ch: &CharacterData, code: VariableCode) -> Option<SaveVal<'_>> {
    let slot = code.slot_index();
    match (code.is_int(), code.dimensions()) {
        (true, 0) => ch.data_integer.get(slot).map(|v| SaveVal::Int(*v)),
        (false, 0) => ch.data_string.get(slot)?.as_deref().map(SaveVal::Str),
        (true, 1) => ch.data_integer_array.get(slot).map(|a| SaveVal::I1(a)),
        (false, 1) => ch.data_string_array.get(slot).map(|a| SaveVal::S1(a)),
        (true, 2) => ch
            .data_integer_array_2d
            .get(slot)
            .map(|a| SaveVal::I2(a.d0, a.d1, a.as_raw_slice())),
        (false, 2) => ch
            .data_string_array_2d
            .get(slot)
            .map(|a| SaveVal::S2(a.d0, a.d1, a.as_raw_slice())),
        _ => None,
    }
}

pub(super) fn chara_target(ch: &mut CharacterData, code: VariableCode) -> Option<LoadTarget<'_>> {
    let slot = code.slot_index();
    match (code.is_int(), code.dimensions()) {
        (true, 0) => ch.data_integer.get_mut(slot).map(LoadTarget::Int),
        (false, 0) => ch.data_string.get_mut(slot).map(LoadTarget::Str),
        (true, 1) => ch
            .data_integer_array
            .get_mut(slot)
            .map(|a| LoadTarget::I1(a.as_mut_slice())),
        (false, 1) => ch
            .data_string_array
            .get_mut(slot)
            .map(|a| LoadTarget::S1(a.as_mut_slice())),
        (true, 2) => ch.data_integer_array_2d.get_mut(slot).map(LoadTarget::I2),
        (false, 2) => ch.data_string_array_2d.get_mut(slot).map(LoadTarget::S2),
        _ => None,
    }
}

pub(super) fn storage_save_val(st: &UserDefinedVarStorage) -> SaveVal<'_> {
    match st {
        UserDefinedVarStorage::Int1D(a) => SaveVal::I1(a),
        UserDefinedVarStorage::Int2D(a) => SaveVal::I2(a.d0, a.d1, a.as_raw_slice()),
        UserDefinedVarStorage::Int3D(a) => SaveVal::I3(a.d0, a.d1, a.d2, a.as_raw_slice()),
        UserDefinedVarStorage::Str1D(a) => SaveVal::S1(a),
        UserDefinedVarStorage::Str2D(a) => SaveVal::S2(a.d0, a.d1, a.as_raw_slice()),
        UserDefinedVarStorage::Str3D(a) => SaveVal::S3(a.d0, a.d1, a.d2, a.as_raw_slice()),
    }
}

pub(super) fn storage_target(st: &mut UserDefinedVarStorage) -> LoadTarget<'_> {
    match st {
        UserDefinedVarStorage::Int1D(a) => LoadTarget::I1(a.as_mut_slice()),
        UserDefinedVarStorage::Int2D(a) => LoadTarget::I2(a),
        UserDefinedVarStorage::Int3D(a) => LoadTarget::I3(a),
        UserDefinedVarStorage::Str1D(a) => LoadTarget::S1(a.as_mut_slice()),
        UserDefinedVarStorage::Str2D(a) => LoadTarget::S2(a),
        UserDefinedVarStorage::Str3D(a) => LoadTarget::S3(a),
    }
}

pub(super) fn chara_arr_save_val(arr: &UserDefCharaArray) -> SaveVal<'_> {
    match arr {
        UserDefCharaArray::Int1D(a) => SaveVal::I1(a),
        UserDefCharaArray::Int2D(a) => SaveVal::I2(a.d0, a.d1, a.as_raw_slice()),
        UserDefCharaArray::Str1D(a) => SaveVal::S1(a),
        UserDefCharaArray::Str2D(a) => SaveVal::S2(a.d0, a.d1, a.as_raw_slice()),
    }
}

pub(super) fn chara_arr_target(arr: &mut UserDefCharaArray) -> LoadTarget<'_> {
    match arr {
        UserDefCharaArray::Int1D(a) => LoadTarget::I1(a.as_mut_slice()),
        UserDefCharaArray::Int2D(a) => LoadTarget::I2(a),
        UserDefCharaArray::Str1D(a) => LoadTarget::S1(a.as_mut_slice()),
        UserDefCharaArray::Str2D(a) => LoadTarget::S2(a),
    }
}

pub(super) fn user_var_saved(def: &UserDefinedVarDef, global: bool) -> bool {
    def.is_savedata && !def.chara_data && def.is_global == global && !def.is_const && !def.is_ref
}

/// Non-character savedata variables in file order (`SaveToStreamBinary` / `SaveGlobalToStreamBinary`).
pub(super) fn write_vars_binary(w: &mut BinWriter, vars: &VariableData, global: bool) {
    for code in VariableCode::all_defined() {
        if !code.is_savedata() || code.is_chara() || code.is_global() != global {
            continue;
        }
        if let Some(v) = builtin_save_val(vars, code) {
            w.with_key(code.canonical_name(), &v);
        }
    }
    for def in &vars.user_def_defs {
        if !user_var_saved(def, global) {
            continue;
        }
        if let Some(len) = vars.user_def_storage.untouched_default_len(u32::MAX, &def.name, def.is_str) {
            w.default_arr1_with_key(&def.name, !def.is_str, len);
        } else if let Some(st) = vars.user_def_storage.get(&def.name) {
            w.with_key(&def.name, &storage_save_val(st));
        }
    }
}

fn implicit_chara_len(ch: &CharacterData, code: VariableCode) -> Option<usize> {
    if code.dimensions() != 1 {
        return None;
    }
    if code.is_int() {
        ch.data_integer_array.unallocated_len_1d(code.slot_index())
    } else {
        ch.data_string_array.unallocated_len_1d(code.slot_index())
    }
}

pub(super) fn write_chara_binary(w: &mut BinWriter, ch: &CharacterData, vars: &VariableData) {
    for code in VariableCode::all_defined() {
        if !code.is_savedata() || !code.is_chara() || code.is_global() {
            continue;
        }
        if code.is_int() && code.dimensions() == 1
            && let Some((prefix, len)) = ch.data_integer_array.compact_prefix(code.slot_index())
        {
            w.u8(T_INT_ARRAY);
            w.string(code.canonical_name());
            w.arr1_prefix(prefix, len);
        } else if let Some(len) = implicit_chara_len(ch, code) {
            w.default_arr1_with_key(code.canonical_name(), code.is_int(), len);
        } else if let Some(v) = chara_save_val(ch, code) {
            w.with_key(code.canonical_name(), &v);
        }
    }
    if !ch.user_def_vars.is_empty() {
        w.u8(T_SEPARATOR);
        for (slot, def) in vars.user_def_chara_defs.iter().enumerate() {
            if !def.is_savedata || !def.chara_data || def.is_global {
                continue;
            }
            if let Some(len) = ch.user_def_vars.unallocated_len_1d(slot) {
                w.default_arr1_with_key(&def.name, !def.is_str, len);
            } else if let Some(arr) = ch.user_def_vars.get(slot) {
                w.with_key(&def.name, &chara_arr_save_val(arr));
            }
        }
    }
    w.u8(T_EOC);
}

pub(super) fn resolve(idents: &IdentifierDictionary, name: &str) -> Option<ResolvedVariable> {
    idents.resolve_variable(name, None, None).ok().flatten()
}

/// `LoadVariableBinary`: reads one non-character variable; `false` at the file terminator.
pub(super) fn load_variable_binary(
    r: &mut BinReader<'_>,
    idents: &IdentifierDictionary,
    vars: &mut VariableData,
    global: bool,
) -> Result<bool, EmueraError> {
    let (key, ty) = r.variable_code()?;
    if ty == T_EOF {
        return Ok(false);
    }
    if key.is_none() {
        // separator / end-of-character marker inside non-character data
        return Err(file_err("データ異常"));
    }
    let resolved = key.as_deref().and_then(|k| resolve(idents, k));
    match resolved {
        Some(ResolvedVariable::Builtin(code))
            if !code.is_chara()
                && !code.is_const()
                && !code.is_local()
                && !code.is_calc()
                && code.is_savedata()
                && code.is_global() == global =>
        {
            let target = builtin_target(vars, code);
            r.read_value(ty, target)?;
        }
        Some(ResolvedVariable::UserGlobal(def))
            if !def.is_const
                && !def.is_ref
                && !def.chara_data
                && def.is_savedata
                && def.is_global == global =>
        {
            let target = if r.is_default_arr1(ty)
                && vars.user_def_storage.untouched_default_len(u32::MAX, &def.name, def.is_str).is_some()
            {
                None
            } else {
                vars.user_def_storage.get_mut(&def.name).map(storage_target)
            };
            r.read_value(ty, target)?;
        }
        _ => r.read_value(ty, None)?,
    }
    Ok(true)
}

pub(super) fn load_chara_binary(
    r: &mut BinReader<'_>,
    idents: &IdentifierDictionary,
    ch: &mut CharacterData,
) -> Result<(), EmueraError> {
    let mut user_section = false;
    loop {
        let (key, ty) = r.variable_code()?;
        match ty {
            T_SEPARATOR => {
                user_section = true;
                continue;
            }
            T_EOF | T_EOC => {
                ch.data_integer_array.compact_zero_tails();
                return Ok(());
            }
            T_INT_ARRAY_3D | T_STR_ARRAY_3D => return Err(file_err("データ異常")),
            _ => {}
        }
        let resolved = key.as_deref().and_then(|k| resolve(idents, k));
        if user_section {
            let slot = match resolved {
                Some(ResolvedVariable::UserChara { slot, def })
                    if def.is_savedata && !def.is_global =>
                {
                    Some(slot)
                }
                _ => None,
            };
            let target = slot
                .filter(|&s| !r.is_default_arr1(ty) || ch.user_def_vars.unallocated_len_1d(s).is_none())
                .and_then(|s| ch.user_def_vars.get_mut(s))
                .map(chara_arr_target);
            r.read_value(ty, target)?;
        } else {
            let target = match resolved {
                Some(ResolvedVariable::Builtin(code)) if code.is_chara() => {
                    // A repeated key may need to clear an earlier non-default value.
                    if r.is_default_arr1(ty) && implicit_chara_len(ch, code).is_some() {
                        None
                    } else {
                        chara_target(ch, code)
                    }
                }
                _ => None,
            };
            r.read_value(ty, target)?;
        }
    }
}

// ---------------------------------------------------------------------------------------------
