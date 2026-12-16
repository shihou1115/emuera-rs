use crate::value::EvalContext;
use emuera_core::EmueraError;
use emuera_data::game_base::EMUERA_INTERNAL_VERSION;
use emuera_data::{CompactIndexMap, CsvNameTable, VariableCode};
use super::*;


pub(super) fn get_builtin_int(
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

pub(super) fn get_builtin_str(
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

pub(super) fn set_builtin_int(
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

pub(super) fn set_builtin_str(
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
pub(super) fn level_from_table(pl: i64, max_lv: i64, table: &[i64]) -> Result<i64, EmueraError> {
    for i in 0..(max_lv as i32).max(0) as usize {
        let Some(&threshold) = table.get(i + 1) else {
            return Err(EmueraError::index_out_of_range());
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
    let lengths = &ctx.constant.character_int_array_length;
    let mut len = lengths[var_code.slot_index()];
    if var_code == VariableCode::BASE {
        // C# CharacterTemplate.ArrayLength(BASE): the larger of BASE and MAXBASE.
        len = len.max(lengths[VariableCode::MAXBASE.slot_index()]);
    }
    if arg2 < 0 || (arg2 as usize) >= len {
        return Err(EmueraError::code("参照可能範囲外を参照しました"));
    }
    Ok(map.get(&(arg2 as usize)).copied().unwrap_or(0))
}

