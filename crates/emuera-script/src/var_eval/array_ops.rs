use crate::ast::{VarTarget, VariableRef};
use crate::regex_util::{self, Regex};
use crate::value::{EvalContext, Value};
use emuera_core::EmueraError;
use emuera_data::{CsvNameTable, UserDefCharaArray, UserDefinedVarStorage};
use super::*;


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

