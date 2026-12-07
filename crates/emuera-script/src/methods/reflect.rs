//! EM+EE reflection / dynamic-variable / file / regex / memory / display-line methods (Phase 2).
//!
//! Spec source: EM+EE reference pages (EXISTFUNCTION, EXISTMETH, GETMETH, EXISTVAR, ENUMFUNC,
//! ENUMVAR, ENUMMACRO, ISDEFINED, GETVAR/SETVAR, VARSETEX, REGEXPMATCH, ENUMFILES, EXISTFILE,
//! GETMEMORYUSAGE, CLEARMEMORY, GETDOINGFUNCTION, GETDISPLAYLINE, HTML_STRINGLEN/LINES/SUBSTRING).

use std::path::{Component, Path, PathBuf};

use emuera_core::{DiagnosticSink, EmueraError};

use crate::ast::{Expr, VariableRef};
use crate::eval::{eval_expr, eval_int, eval_str};
use crate::methods::id::BuiltinMethodId as M;
use crate::methods::{check_min_max, optional_arg, require_arg};
use crate::parser::{ParseContext, parse_expression_str};
use crate::value::{EvalContext, Value, ValueType};
use crate::var_eval::{eval_var_indices, set_var_int, set_var_int_at, set_var_str, set_var_str_at, var_lengths};

pub fn handles(id: M) -> bool {
    matches!(
        id,
        M::ExistFunction | M::ExistMeth | M::GetMeth | M::GetMethS | M::ExistVar
            | M::EnumFuncBeginsWith | M::EnumFuncEndsWith | M::EnumFuncWith
            | M::EnumVarBeginsWith | M::EnumVarEndsWith | M::EnumVarWith
            | M::EnumMacroBeginsWith | M::EnumMacroEndsWith | M::EnumMacroWith
            | M::IsDefined | M::GetVar | M::GetVarS | M::SetVar | M::VarSetEx
            | M::RegExpMatch | M::EnumFiles | M::ExistFile | M::GetMemoryUsage | M::ClearMemory
            | M::GetDoingFunction | M::GetDisplayLine | M::HtmlStringLen | M::HtmlStringLines
            | M::HtmlSubString | M::ArrayMSortEx | M::MoveTextBox | M::ResumeTextBox
    )
}

pub fn check_args(id: M, name: &str, args: &[Option<Expr>]) -> Result<(), EmueraError> {
    use ValueType::{Int, Str};
    match id {
        M::ArrayMSortEx => {
            check_min_max(name, args, 2, 4)?;
            let key = super::em_args::arg(args, 0);
            if !key.is_some_and(|expr| expr.value_type() == Str) {
                super::em_args::array(key, Some(Int), false)?;
            }
            super::em_args::array(super::em_args::arg(args, 1), Some(Str), false)?;
            optional_arg(name, args, 2, Int)?;
            optional_arg(name, args, 3, Int)
        }
        M::GetMemoryUsage | M::ClearMemory | M::GetDoingFunction | M::ResumeTextBox => check_min_max(name, args, 0, 0),
        M::MoveTextBox => {
            check_min_max(name, args, 3, 3)?;
            (0..3).try_for_each(|i| require_arg(name, args, i, Int))
        }
        M::ExistMeth | M::ExistVar | M::IsDefined | M::GetVar | M::GetVarS | M::ExistFile
        | M::EnumFuncBeginsWith | M::EnumFuncEndsWith | M::EnumFuncWith
        | M::EnumVarBeginsWith | M::EnumVarEndsWith | M::EnumVarWith
        | M::EnumMacroBeginsWith | M::EnumMacroEndsWith | M::EnumMacroWith => {
            check_min_max(name, args, 1, 1)?;
            require_arg(name, args, 0, Str)
        }
        M::ExistFunction => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, Str)?;
            optional_arg(name, args, 1, Int)
        }
        M::GetMeth | M::GetMethS => {
            check_min_max(name, args, 1, usize::MAX)?;
            require_arg(name, args, 0, Str)?;
            optional_arg(name, args, 1, if id == M::GetMeth { Int } else { Str })
        }
        M::SetVar => {
            check_min_max(name, args, 2, 2)?;
            require_arg(name, args, 0, Str)?;
            if args[1].is_none() {
                return Err(EmueraError::code(format!("{name}関数の2番目の引数は省略できません")));
            }
            Ok(())
        }
        M::VarSetEx => {
            check_min_max(name, args, 2, 5)?;
            require_arg(name, args, 0, Str)?;
            if args[1].is_none() {
                return Err(EmueraError::code(format!("{name}関数の2番目の引数は省略できません")));
            }
            (2..5).try_for_each(|i| optional_arg(name, args, i, Int))
        }
        M::RegExpMatch => {
            check_min_max(name, args, 2, 4)?;
            require_arg(name, args, 0, Str)?;
            require_arg(name, args, 1, Str)?;
            match args.len() {
                3 => optional_arg(name, args, 2, Int),
                4 => match (&args[2], &args[3]) {
                    (Some(Expr::Var(g)), Some(Expr::Var(m)))
                        if g.value_type == Int
                            && !g.is_const
                            && !g.is_calc
                            && m.value_type == Str
                            && !m.is_const
                            && !m.is_calc
                            && !m.is_chara
                            && m.dimensions == 1 =>
                    {
                        Ok(())
                    }
                    _ => Err(EmueraError::code(format!(
                        "{name}関数の3番目と4番目の引数には書き込み可能な整数型変数と文字列型1次元配列変数を指定してください"
                    ))),
                },
                _ => Ok(()),
            }
        }
        M::EnumFiles => {
            check_min_max(name, args, 1, 3)?;
            require_arg(name, args, 0, Str)?;
            optional_arg(name, args, 1, Str)?;
            optional_arg(name, args, 2, Int)
        }
        M::GetDisplayLine => {
            check_min_max(name, args, 1, 1)?;
            require_arg(name, args, 0, Int)
        }
        M::HtmlStringLen => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, Str)?;
            optional_arg(name, args, 1, Int)
        }
        M::HtmlStringLines | M::HtmlSubString => {
            check_min_max(name, args, 2, 2)?;
            require_arg(name, args, 0, Str)?;
            require_arg(name, args, 1, Int)
        }
        _ => Err(EmueraError::exe("reflect::check_args called with a foreign method")),
    }
}

pub(super) fn str_arg(args: &[Option<Expr>], i: usize, ctx: &mut EvalContext<'_>) -> Result<String, EmueraError> {
    eval_str(args[i].as_ref().expect("checked"), ctx)
}

pub(super) fn int_arg(args: &[Option<Expr>], i: usize, default: i64, ctx: &mut EvalContext<'_>) -> Result<i64, EmueraError> {
    match args.get(i).and_then(Option::as_ref) {
        Some(e) => eval_int(e, ctx),
        None => Ok(default),
    }
}

/// Parses `text` as a variable term (`FLAG`, `CFLAG:1:2`, a `#DIM` name, ...). `None` when it is
/// not a variable. Parser diagnostics go to a scratch sink so probing never adds warnings.
fn parse_var(text: &str, ctx: &EvalContext<'_>) -> Option<VariableRef> {
    let mut scratch = DiagnosticSink::new(i32::MAX, false);
    let mut pctx = ParseContext {
        config: ctx.config,
        constant: ctx.constant,
        idents: ctx.idents,
        diag: &mut scratch,
        allow_private_vars: ctx.private_var_defs,
        position: ctx.position.map(emuera_core::PositionRef::to_owned),
    };
    match parse_expression_str(text.trim(), &mut pctx) {
        Ok(Expr::Var(v)) => Some(*v),
        _ => None,
    }
}

fn require_var(text: &str, ctx: &EvalContext<'_>) -> Result<VariableRef, EmueraError> {
    parse_var(text, ctx).ok_or_else(|| EmueraError::code(format!("\"{text}\"は解釈できない識別子です")))
}

/// `*` / `?` wildcard match (Directory.EnumerateFiles semantics, case-insensitive like Windows).
pub(crate) fn wildcard_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Resolves a script-supplied path relative to the game folder. `..` is rejected (EM+EE: "..は無効").
pub(crate) fn game_relative_path(ctx: &EvalContext<'_>, rel: &str) -> Option<PathBuf> {
    // Scripts write `\` separators (Windows); normalise so `..\x` is refused on every platform.
    let normalized = rel.replace('\\', "/");
    let rel_path = Path::new(&normalized);
    if rel.is_empty()
        || rel_path.is_absolute()
        || rel_path.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    // (Emuera runs on Windows: `csv\\x.csv` names `CSV/X.CSV` too)
    Some(emuera_core::ci_path(&exe_dir(ctx), rel_path))
}

/// Emuera.exe's folder (the runtime's game folder); falls back to the context's data folder.
pub(crate) fn exe_dir(ctx: &EvalContext<'_>) -> PathBuf {
    ctx.user_methods
        .as_deref()
        .and_then(|u| u.exe_dir())
        .or(ctx.game_dir)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn enum_files(dir: &Path, pattern: &str, recursive: bool, root: &Path, out: &mut Vec<String>) {
    enum_files_at(dir, pattern, recursive, root, out, 0);
}

/// Depth-capped walk that never follows symlinks / junctions (a self-referencing link would
/// otherwise recurse forever).
fn enum_files_at(dir: &Path, pattern: &str, recursive: bool, root: &Path, out: &mut Vec<String>, depth: usize) {
    const MAX_DEPTH: usize = 64;
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if recursive && depth < MAX_DEPTH {
                enum_files_at(&path, pattern, true, root, out, depth + 1);
            }
        } else if wildcard_match(pattern, &entry.file_name().to_string_lossy()) {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            out.push(rel.to_string_lossy().replace('/', "\\"));
        }
    }
}

fn filter_names(names: Vec<String>, keyword: &str, id: M) -> Vec<String> {
    let key = keyword.to_uppercase();
    names.into_iter().filter(|n| name_matches(n, &key, id)).collect()
}

/// [`filter_names`] の借用版: 一致した名前だけを複製する。
fn filter_name_refs(names: &[String], keyword: &str, id: M) -> Vec<String> {
    let key = keyword.to_uppercase();
    names.iter().filter(|n| name_matches(n, &key, id)).cloned().collect()
}

/// EM+EE `EnumNameMethod`: both sides are compared upper-cased (`ToUpper()`), and an empty
/// keyword matches nothing. `upper_key` must already be upper-cased.
fn name_matches(name: &str, upper_key: &str, id: M) -> bool {
    if upper_key.is_empty() {
        return false;
    }
    match id {
        M::EnumFuncBeginsWith | M::EnumVarBeginsWith | M::EnumMacroBeginsWith => {
            let mut upper = name.chars().flat_map(char::to_uppercase);
            upper_key.chars().all(|k| upper.next() == Some(k))
        }
        M::EnumFuncEndsWith | M::EnumVarEndsWith | M::EnumMacroEndsWith => {
            let mut upper = name.chars().rev().flat_map(|c| c.to_uppercase().rev());
            upper_key.chars().rev().all(|k| upper.next() == Some(k))
        }
        _ => name.to_uppercase().contains(upper_key),
    }
}

fn return_list(names: &[String], ctx: &mut EvalContext<'_>) -> Result<Value, EmueraError> {
    ctx.vars.as_mut()?.set_results_x(names);
    Ok(Value::Int(names.len() as i64))
}

/// Process working set in bytes (0 where it cannot be read).
fn memory_usage() -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set: usize,
            working_set: usize,
            quota_peak_paged: usize,
            quota_paged: usize,
            quota_peak_nonpaged: usize,
            quota_nonpaged: usize,
            pagefile: usize,
            peak_pagefile: usize,
        }
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
        }
        let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
        // SAFETY: plain Win32 calls with a correctly sized, zero-initialised out struct.
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
            return c.working_set as i64;
        }
        0
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// EXISTVAR bits: int 1, str 2, const 4, 2-D 8, 3-D 16 (`BIT:1..BIT:5` in the reference sample).
fn exist_var_bits(v: &VariableRef) -> i64 {
    let mut bits = if v.value_type == ValueType::Int { 1 } else { 2 };
    if v.is_const {
        bits |= 4;
    }
    match v.dimensions {
        2 => bits |= 8,
        3 => bits |= 16,
        _ => {}
    }
    bits
}

/// VARSETEX: fills `var` (whose explicit indices fix the leading dimensions) over `[from, to)` of the
/// last dimension; with `set_all_dim` the free leading dimensions are iterated too.
fn var_set_ex(
    var: &VariableRef,
    value: &Value,
    set_all_dim: bool,
    from: i64,
    to: Option<i64>,
    ctx: &mut EvalContext<'_>,
) -> Result<(), EmueraError> {
    if var.is_const || var.is_calc {
        return Err(EmueraError::code(format!("読み取り専用の変数{}に代入しようとしました", var.name())));
    }
    let lengths = var_lengths(var, ctx)?;
    let explicit = if var.is_no_arg { crate::VarIndices::Inline { data: [0; 4], len: 0 } } else { eval_var_indices(var, ctx)? };
    let dims = lengths.len().max(1);
    let chara_prefix = usize::from(var.is_chara);
    // Explicit indices beyond the character index fix leading dimensions; the last one is the fill range.
    let fixed: Vec<i64> = explicit.iter().skip(chara_prefix).copied().take(dims.saturating_sub(1)).collect();
    let last_len = *lengths.last().unwrap_or(&1) as i64;
    let end = to.unwrap_or(last_len).min(last_len);
    let start = from.max(0);
    let free_dims: Vec<usize> = if set_all_dim { lengths[fixed.len()..dims - 1].to_vec() } else { Vec::new() };
    let mut prefix_sets: Vec<Vec<i64>> = vec![fixed.clone()];
    if !set_all_dim {
        // Only the lowest dimension: missing leading indices default to 0.
        let mut p = fixed;
        p.resize(dims - 1, 0);
        prefix_sets = vec![p];
    } else {
        for len in free_dims {
            prefix_sets = prefix_sets
                .into_iter()
                .flat_map(|p| (0..len as i64).map(move |i| [p.clone(), vec![i]].concat()))
                .collect();
        }
    }
    // An omitted character index means TARGET (the usual Emuera default); the
    // "set all dimensions" flag only widens the element dimensions, not the character.
    let chara_list: Vec<Vec<i64>> = if var.is_chara {
        if explicit.is_empty() {
            let target = ctx
                .vars
                .int_1d(emuera_data::VariableCode::TARGET)
                .first()
                .copied()
                .unwrap_or(0);
            vec![vec![target]]
        } else {
            vec![vec![explicit[0]]]
        }
    } else {
        vec![Vec::new()]
    };
    for chara in &chara_list {
        for prefix in &prefix_sets {
            for i in start..end {
                let idx: Vec<i64> = chara.iter().chain(prefix.iter()).copied().chain(std::iter::once(i)).collect();
                match value {
                    Value::Int(n) => set_var_int_at(var, &idx, *n, ctx)?,
                    Value::Str(s) => set_var_str_at(var, &idx, s.clone(), ctx)?,
                }
            }
        }
    }
    Ok(())
}

pub fn eval(id: M, args: &[Option<Expr>], ctx: &mut EvalContext<'_>) -> Result<Value, EmueraError> {
    match id {
        M::ArrayMSortEx => Ok(Value::Int(array_msort_ex(args, ctx)?)),
        M::ExistFunction => {
            let name = str_arg(args, 0, ctx)?;
            let ignore_case = int_arg(args, 1, 0, ctx)? != 0;
            // System built-in expression functions report 0 (reference table).
            if ctx.idents.get_builtin_method(&name).is_some() {
                return Ok(Value::Int(0));
            }
            Ok(Value::Int(ctx.user_methods.as_deref().map_or(0, |u| u.function_kind(&name, ignore_case))))
        }
        M::ExistMeth => {
            let name = str_arg(args, 0, ctx)?;
            let kind = ctx.user_methods.as_deref().map_or(0, |u| u.function_kind(&name, false));
            Ok(Value::Int(match kind {
                2 => 1,
                3 => 2,
                _ => 0,
            }))
        }
        M::GetMeth | M::GetMethS => {
            let name = str_arg(args, 0, ctx)?;
            let want = if id == M::GetMeth { 2 } else { 3 };
            let kind = ctx.user_methods.as_deref().map_or(0, |u| u.function_kind(&name, false));
            if kind == want {
                let call_args = args.get(2..).unwrap_or(&[]);
                return crate::eval::eval_user_call(&name, call_args, ctx);
            }
            Ok(match (id, args.get(1).and_then(Option::as_ref)) {
                (M::GetMeth, Some(e)) => Value::Int(eval_int(e, ctx)?),
                (M::GetMeth, None) => Value::Int(0),
                (_, Some(e)) => Value::Str(eval_str(e, ctx)?),
                (_, None) => Value::Str(String::new()),
            })
        }
        M::ExistVar => {
            let name = str_arg(args, 0, ctx)?;
            Ok(Value::Int(parse_var(&name, ctx).map_or(0, |v| exist_var_bits(&v))))
        }
        M::EnumFuncBeginsWith | M::EnumFuncEndsWith | M::EnumFuncWith => {
            let key = str_arg(args, 0, ctx)?;
            let hits: Vec<String> = ctx
                .user_methods
                .as_deref()
                .map(|u| filter_name_refs(u.function_names(), &key, id))
                .unwrap_or_default();
            return_list(&hits, ctx)
        }
        M::EnumVarBeginsWith | M::EnumVarEndsWith | M::EnumVarWith => {
            let key = str_arg(args, 0, ctx)?;
            let hits = filter_names(ctx.idents.user_var_names(), &key, id);
            return_list(&hits, ctx)
        }
        M::EnumMacroBeginsWith | M::EnumMacroEndsWith | M::EnumMacroWith => {
            let key = str_arg(args, 0, ctx)?;
            let hits = filter_names(ctx.idents.macro_names(), &key, id);
            return_list(&hits, ctx)
        }
        M::IsDefined => {
            let name = str_arg(args, 0, ctx)?;
            Ok(Value::Int(i64::from(ctx.idents.has_macro(name.trim()))))
        }
        M::GetVar | M::GetVarS => {
            let name = str_arg(args, 0, ctx)?;
            let var = require_var(&name, ctx)?;
            let want = if id == M::GetVar { ValueType::Int } else { ValueType::Str };
            if var.value_type != want {
                return Err(EmueraError::code(format!(
                    "\"{name}\"は{}型ではありません",
                    want.display_name()
                )));
            }
            eval_expr(&Expr::Var(Box::new(var)), ctx)
        }
        M::SetVar => {
            let name = str_arg(args, 0, ctx)?;
            let var = require_var(&name, ctx)?;
            if var.is_const
                || (var.is_calc && var.var_code() != Some(emuera_data::VariableCode::WINDOW_TITLE))
            {
                return Err(EmueraError::code(format!("\"{name}\"が変数ではありません")));
            }
            let value = eval_expr(args[1].as_ref().expect("checked"), ctx)?;
            match (var.value_type, value) {
                (ValueType::Int, Value::Int(n)) => set_var_int(&var, n, ctx)?,
                (ValueType::Str, Value::Str(s)) => set_var_str(&var, s, ctx)?,
                (ty, _) => {
                    return Err(EmueraError::code(format!("\"{name}\"が{}型ではありません", ty.display_name())));
                }
            }
            Ok(Value::Int(1))
        }
        M::VarSetEx => {
            let name = str_arg(args, 0, ctx)?;
            let var = require_var(&name, ctx)?;
            let value = eval_expr(args[1].as_ref().expect("checked"), ctx)?;
            if (value.value_type()) != var.value_type {
                return Err(EmueraError::code(format!("\"{name}\"が{}型ではありません", var.value_type.display_name())));
            }
            let set_all = int_arg(args, 2, 1, ctx)? != 0;
            let from = int_arg(args, 3, 0, ctx)?;
            let to = match args.get(4).and_then(Option::as_ref) {
                Some(e) => Some(eval_int(e, ctx)?),
                None => None,
            };
            var_set_ex(&var, &value, set_all, from, to, ctx)?;
            Ok(Value::Int(1))
        }
        M::RegExpMatch => {
            let text = str_arg(args, 0, ctx)?;
            let pattern = str_arg(args, 1, ctx)?;
            let re = crate::regex_util::compile(&pattern, "REGEXPMATCH: ")?;
            let captures: Vec<fancy_regex::Captures<'_, str>> = re
                .captures_iter(text.as_str())
                .collect::<Result<_, _>>()
                .map_err(|e| crate::regex_util::runtime_err("REGEXPMATCH: ", e))?;
            let count = captures.len() as i64;
            let groups = re.captures_len();
            let flat = || -> Vec<String> {
                captures
                    .iter()
                    .flat_map(|c| (0..groups).map(|g| c.get(g).map_or(String::new(), |m| m.as_str().to_owned())))
                    .collect()
            };
            match args.len() {
                3 if int_arg(args, 2, 0, ctx)? != 0 => {
                    let vars = ctx.vars.as_mut()?;
                    vars.set_result_x(&[count, groups as i64]);
                    vars.set_results_x(&flat());
                }
                4 => {
                    let (Some(Expr::Var(gvar)), Some(Expr::Var(mvar))) = (&args[2], &args[3]) else {
                        unreachable!("checked")
                    };
                    set_var_int(gvar, groups as i64, ctx)?;
                    let len = var_lengths(mvar, ctx)?.last().copied().unwrap_or(0);
                    for (i, s) in flat().into_iter().enumerate().take(len) {
                        set_var_str_at(mvar, &[i as i64], s, ctx)?;
                    }
                }
                _ => {}
            }
            Ok(Value::Int(count))
        }
        M::EnumFiles => {
            let dir = str_arg(args, 0, ctx)?;
            let pattern = match args.get(1).and_then(Option::as_ref) {
                Some(e) => eval_str(e, ctx)?,
                None => "*".to_owned(),
            };
            let recursive = int_arg(args, 2, 0, ctx)? != 0;
            let mut found = Vec::new();
            let root = exe_dir(ctx);
            if let Some(path) = game_relative_path(ctx, &dir).filter(|p| p.is_dir()) {
                enum_files(&path, &pattern, recursive, &root, &mut found);
            }
            return_list(&found, ctx)
        }
        M::ExistFile => {
            let rel = str_arg(args, 0, ctx)?;
            Ok(Value::Int(i64::from(game_relative_path(ctx, &rel).is_some_and(|p| p.is_file()))))
        }
        M::GetMemoryUsage => Ok(Value::Int(memory_usage())),
        // Rust frees memory deterministically; there is no GC heap to compact, so nothing is released.
        M::ClearMemory => Ok(Value::Int(0)),
        M::GetDoingFunction => Ok(Value::Str(
            ctx.user_methods.as_deref().map(|u| u.doing_function()).unwrap_or_default(),
        )),
        M::GetDisplayLine => {
            let n = int_arg(args, 0, 0, ctx)?;
            Ok(Value::Str(ctx.console.display_line(n)))
        }
        M::HtmlStringLen => {
            let html = str_arg(args, 0, ctx)?;
            let pixel = int_arg(args, 1, 0, ctx)? != 0;
            Ok(Value::Int(ctx.console.html_string_len(&html, pixel, ctx.config)))
        }
        M::HtmlStringLines => {
            let html = str_arg(args, 0, ctx)?;
            let width = int_arg(args, 1, 0, ctx)?;
            Ok(Value::Int(ctx.console.html_string_lines(&html, width, ctx.config)))
        }
        M::HtmlSubString => {
            let html = str_arg(args, 0, ctx)?;
            let width = int_arg(args, 1, 0, ctx)?;
            let (head, tail) = ctx.console.html_substring(&html, width, ctx.config);
            ctx.vars.as_mut()?.set_results_x(&[head.clone(), tail]);
            Ok(Value::Str(head))
        }
        M::MoveTextBox => {
            let place = (int_arg(args, 0, 0, ctx)?, int_arg(args, 1, 0, ctx)?, int_arg(args, 2, 0, ctx)?);
            ctx.console.emit_move_text_box(Some(place));
            Ok(Value::Int(1))
        }
        M::ResumeTextBox => {
            ctx.console.emit_move_text_box(None);
            Ok(Value::Int(1))
        }
        _ => Err(EmueraError::exe("reflect::eval called with a foreign method")),
    }
}

fn array_msort_ex(args: &[Option<Expr>], ctx: &mut EvalContext<'_>) -> Result<i64, EmueraError> {
    use crate::var_eval::{get_var_int_at, get_var_str_at};
    use super::em_args::{arg, array};
    let key = match arg(args, 0).expect("checked") {
        Expr::Var(v) if v.dimensions == 1 && v.value_type == ValueType::Int => (**v).clone(),
        expr => {
            let name = eval_str(expr, ctx)?;
            let Some(v) = parse_var(&name, ctx) else { return Ok(0); };
            v
        }
    };
    let ascending = int_arg(args, 2, 1, ctx)? != 0;
    let size = int_arg(args, 3, -1, ctx)?;
    if key.dimensions != 1 || key.is_chara || key.is_calc {
        return Ok(0);
    }
    let Ok(lengths) = var_lengths(&key, ctx) else { return Ok(0); };
    let key_len = lengths[0];
    let limit = if size < 0 { key_len } else { size as usize };
    if limit > key_len { return Ok(0); }

    let read = |var: &VariableRef, indices: &[i64], ctx: &mut EvalContext<'_>| match var.value_type {
        ValueType::Int => get_var_int_at(var, indices, ctx).map(Value::Int),
        ValueType::Str => get_var_str_at(var, indices, ctx).map(Value::Str),
    };
    let mut keys = Vec::with_capacity(limit);
    for i in 0..limit {
        let value = read(&key, &[i as i64], ctx)?;
        if size < 0 && (matches!(value, Value::Int(0)) || matches!(&value, Value::Str(s) if s.is_empty())) {
            break;
        }
        keys.push(value);
    }
    let mut order: Vec<_> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| {
        let cmp = match (&keys[a], &keys[b]) {
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Str(a), Value::Str(b)) => a.cmp(b),
            _ => unreachable!(),
        };
        if ascending { cmp } else { cmp.reverse() }
    });

    let names = array(arg(args, 1), Some(ValueType::Str), false)?;
    let mut writes = Vec::new();
    for i in 0..var_lengths(names, ctx)?[0] {
        let name = get_var_str_at(names, &[i as i64], ctx)?;
        if name.is_empty() { break; }
        if name.contains(':') { return Ok(0); }
        let Some(var) = parse_var(&name, ctx) else { return Ok(0); };
        if !super::em_args::writable(&var) || var.is_chara || !(1..=3).contains(&var.dimensions) {
            return Ok(0);
        }
        let Ok(lengths) = var_lengths(&var, ctx) else { return Ok(0); };
        if lengths.len() != usize::from(var.dimensions) || lengths[0] < order.len() {
            return Ok(0);
        }
        let columns = lengths.get(1).copied().unwrap_or(1);
        let depth = lengths.get(2).copied().unwrap_or(1);
        let mut cells = Vec::new();
        for (dst, &src) in order.iter().enumerate() {
            for col in 0..columns {
                for plane in 0..depth {
                    let mut indices = [src as i64, col as i64, plane as i64];
                    let Ok(value) = read(&var, &indices[..lengths.len()], ctx) else { return Ok(0); };
                    indices[0] = dst as i64;
                    cells.push((indices, value));
                }
            }
        }
        writes.push((var, lengths.len(), cells));
    }
    for (var, dimensions, cells) in writes {
        for (indices, value) in cells {
            let indices = &indices[..dimensions];
            match value {
                Value::Int(n) => set_var_int_at(&var, indices, n, ctx)?,
                Value::Str(s) => set_var_str_at(&var, indices, s, ctx)?,
            }
        }
    }
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::{M, filter_names, wildcard_match};

    #[test]
    fn enum_name_filters_ignore_case_like_em_ee() {
        let names = || vec!["RINGオプション_Lv1_攻撃力_30".to_string(), "ring_lv2_x".to_string(), "OTHER_LV1".to_string()];
        assert_eq!(filter_names(names(), "RINGオプション_LV1_", M::EnumFuncBeginsWith), ["RINGオプション_Lv1_攻撃力_30"]);
        assert_eq!(filter_names(names(), "_lv1", M::EnumFuncEndsWith), ["OTHER_LV1"]);
        assert_eq!(filter_names(names(), "LV", M::EnumFuncWith).len(), 3);
        assert!(filter_names(names(), "", M::EnumFuncWith).is_empty());
    }

    #[test]
    fn wildcard_matching_is_case_insensitive_with_star_and_question() {
        assert!(wildcard_match("*", "a.txt"));
        assert!(wildcard_match("*.TXT", "save01.txt"));
        assert!(wildcard_match("save??.txt", "save01.txt"));
        assert!(!wildcard_match("save?.txt", "save01.txt"));
        assert!(wildcard_match("a*b*c", "aXXbYYc"));
        assert!(!wildcard_match("a*b*c", "aXXbYY"));
    }
}
