use crate::ast::Expr;
use crate::eval::{eval_int, eval_str};
use crate::methods::id::BuiltinMethodId;
use crate::methods::{check_fixed_types, check_min_max, require_arg};
use crate::value::{EvalContext, Value, ValueType};
use chrono::{Datelike, Local, NaiveDate, Timelike};
use emuera_core::{EmueraError, ErbConfigValue, UseLanguage, encode_era_str};
use std::path::PathBuf;

pub fn check_args(
    id: BuiltinMethodId,
    name: &str,
    args: &[Option<Expr>],
) -> Result<(), EmueraError> {
    match id {
        BuiltinMethodId::PrintCPerLine
        | BuiltinMethodId::PrintCLength
        | BuiltinMethodId::SaveNos
        | BuiltinMethodId::GetTime
        | BuiltinMethodId::GetTimes
        | BuiltinMethodId::GetMillisecond
        | BuiltinMethodId::GetSecond => check_fixed_types(name, args, &[]),

        BuiltinMethodId::GetConfig
        | BuiltinMethodId::GetConfigS
        | BuiltinMethodId::ColorFromName => check_fixed_types(name, args, &[ValueType::Str]),

        BuiltinMethodId::ColorFromRgb => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int, ValueType::Int])
        }

        BuiltinMethodId::SaveText => {
            check_min_max(name, args, 2, 4)?;
            require_arg(name, args, 0, ValueType::Str)?;
            require_file_arg(name, args, 1)?;
            for i in 2..args.len() {
                require_arg(name, args, i, ValueType::Int)?;
            }
            Ok(())
        }
        BuiltinMethodId::LoadText => {
            check_min_max(name, args, 1, 3)?;
            require_file_arg(name, args, 0)?;
            for i in 1..args.len() {
                require_arg(name, args, i, ValueType::Int)?;
            }
            Ok(())
        }

        _ => Err(EmueraError::exe(format!(
            "system::check_args called with non-system method {name}"
        ))),
    }
}

/// SAVETEXT/LOADTEXT file argument: a text-file number, or (EM+EE) a path string.
fn require_file_arg(name: &str, args: &[Option<Expr>], idx: usize) -> Result<(), EmueraError> {
    match args.get(idx).and_then(Option::as_ref).map(Expr::value_type) {
        Some(ValueType::Str) => Ok(()),
        _ => require_arg(name, args, idx, ValueType::Int),
    }
}

/// Resolves the SAVETEXT/LOADTEXT target: `textXX.txt` for a number, or a path relative to the game
/// folder for a string (EM+EE). Paths with `..`, absolute paths and extensions outside
/// `ValidExtension` (default `txt`) are refused (`None`).
fn text_file_target(
    args: &[Option<Expr>],
    idx: usize,
    force_savdir: bool,
    ctx: &mut EvalContext<'_>,
) -> Result<Option<PathBuf>, EmueraError> {
    let expr = args[idx].as_ref().unwrap();
    if expr.value_type() == ValueType::Str {
        let rel = eval_str(expr, ctx)?;
        let ext = std::path::Path::new(&rel)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !ctx.config.valid_extensions().contains(&ext) {
            return Ok(None);
        }
        return Ok(crate::methods::reflect::game_relative_path(ctx, &rel));
    }
    let no = eval_int(expr, ctx)?;
    if !(0..=i64::from(i32::MAX)).contains(&no) {
        return Ok(None);
    }
    resolve_text_file_path(no, force_savdir, ctx).map(Some)
}

pub fn eval(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    match id {
        BuiltinMethodId::PrintCPerLine => Ok(Value::Int(i64::from(ctx.config.print_c_per_line))),
        BuiltinMethodId::PrintCLength => Ok(Value::Int(i64::from(ctx.config.print_c_length))),
        BuiltinMethodId::SaveNos => Ok(Value::Int(i64::from(ctx.config.save_data_nos))),
        BuiltinMethodId::GetTime => {
            let now = Local::now();
            let packed = i64::from(now.year()) * 10_000_000_000_000
                + i64::from(now.month()) * 100_000_000_000
                + i64::from(now.day()) * 1_000_000_000
                + i64::from(now.hour()) * 10_000_000
                + i64::from(now.minute()) * 100_000
                + i64::from(now.second()) * 1000
                + i64::from(now.timestamp_subsec_millis().min(999));
            Ok(Value::Int(packed))
        }
        BuiltinMethodId::GetTimes => {
            let now = Local::now();
            Ok(Value::Str(format!(
                "{:04}/{:02}/{:02} {:02}:{:02}:{:02}",
                now.year(),
                now.month(),
                now.day(),
                now.hour(),
                now.minute(),
                now.second()
            )))
        }
        BuiltinMethodId::GetMillisecond => Ok(Value::Int(ticks_since_0001().num_milliseconds())),
        BuiltinMethodId::GetSecond => Ok(Value::Int(ticks_since_0001().num_seconds())),
        BuiltinMethodId::GetConfig => {
            let key = eval_str(args[0].as_ref().unwrap(), ctx)?;
            match ctx.config.get_config_in_erb(ctx.replace, &key) {
                Ok(ErbConfigValue::Int(v)) => Ok(Value::Int(v)),
                Ok(ErbConfigValue::Str(_)) => Err(EmueraError::code(format!(
                    "コンフィグ\"{key}\"は整数型ではありません"
                ))),
                Err(msg) => Err(EmueraError::code(msg)),
            }
        }
        BuiltinMethodId::GetConfigS => {
            let key = eval_str(args[0].as_ref().unwrap(), ctx)?;
            match ctx.config.get_config_in_erb(ctx.replace, &key) {
                Ok(ErbConfigValue::Str(s)) => Ok(Value::Str(s)),
                Ok(ErbConfigValue::Int(_)) => Err(EmueraError::code(format!(
                    "コンフィグ\"{key}\"は文字列型ではありません"
                ))),
                Err(msg) => Err(EmueraError::code(msg)),
            }
        }
        BuiltinMethodId::ColorFromRgb => {
            let r = eval_int(args[0].as_ref().unwrap(), ctx)?;
            let g = eval_int(args[1].as_ref().unwrap(), ctx)?;
            let b = eval_int(args[2].as_ref().unwrap(), ctx)?;
            if !(0..=255).contains(&r) || !(0..=255).contains(&g) || !(0..=255).contains(&b) {
                return Err(EmueraError::code(
                    "COLOR_FROMRGB関数の引数は0から255の間で指定してください",
                ));
            }
            Ok(Value::Int((r << 16) | (g << 8) | b))
        }
        BuiltinMethodId::ColorFromName => {
            let name = eval_str(args[0].as_ref().unwrap(), ctx)?;
            if name.eq_ignore_ascii_case("transparent") {
                return Err(EmueraError::code(
                    "COLOR_FROMNAME関数にTransparentを指定することはできません",
                ));
            }
            // C# ColorFromNameMethod: unknown names return -1 (the throwing line is commented out).
            Ok(Value::Int(emuera_core::lookup_named_color(&name).map_or(-1, i64::from)))
        }
        BuiltinMethodId::SaveText => {
            let text = eval_str(args[0].as_ref().unwrap(), ctx)?;
            let force_savdir = opt_int(args, 2, ctx)?.unwrap_or(0) != 0;
            let force_utf8 = opt_int(args, 3, ctx)?.unwrap_or(0) != 0;
            let Some(path) = text_file_target(args, 1, force_savdir, ctx)? else {
                return Ok(Value::Int(0));
            };
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let bytes = if force_utf8 || ctx.config.system_save_in_utf8 {
                let mut b = vec![0xEF, 0xBB, 0xBF];
                b.extend_from_slice(text.as_bytes());
                b
            } else {
                encode_era_str(&text, false, UseLanguage::Japanese)
            };
            match std::fs::write(&path, bytes) {
                Ok(()) => Ok(Value::Int(1)),
                Err(_) => Ok(Value::Int(0)),
            }
        }
        BuiltinMethodId::LoadText => {
            let force_savdir = opt_int(args, 1, ctx)?.unwrap_or(0) != 0;
            let force_utf8 = opt_int(args, 2, ctx)?.unwrap_or(0) != 0;
            let Some(path) = text_file_target(args, 0, force_savdir, ctx)? else {
                return Ok(Value::Str(String::new()));
            };
            if !path.is_file() {
                return Ok(Value::Str(String::new()));
            }
            let Ok(bytes) = std::fs::read(&path) else {
                return Ok(Value::Str(String::new()));
            };
            let has_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF])
                || bytes.starts_with(&[0xFF, 0xFE])
                || bytes.starts_with(&[0xFE, 0xFF])
                || bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]);
            let text = if !has_bom && (force_utf8 || ctx.config.system_save_in_utf8) {
                String::from_utf8_lossy(&bytes).into_owned()
            } else {
                emuera_core::decode_era_bytes(&bytes, UseLanguage::Japanese)
            };
            // Private mod v15: normalize CRLF to LF on LOADTEXT
            Ok(Value::Str(text.replace('\r', "")))
        }
        _ => Err(EmueraError::exe("system::eval called with non-system method")),
    }
}

fn ticks_since_0001() -> chrono::TimeDelta {
    let now = Local::now().naive_local();
    let epoch = NaiveDate::from_ymd_opt(1, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    now.signed_duration_since(epoch)
}

fn resolve_text_file_path(
    no: i64,
    force_savdir: bool,
    ctx: &EvalContext<'_>,
) -> Result<PathBuf, EmueraError> {
    if no < 0 {
        return Err(EmueraError::code(format!(
            "テキストファイル番号に負の値({no})は指定できません"
        )));
    }
    let Some(game_dir) = ctx.game_dir else {
        return Err(EmueraError::exe(
            "ゲームディレクトリが指定されていないためテキストファイルにアクセスできません",
        ));
    };
    let dir = if force_savdir || ctx.config.use_save_folder {
        emuera_core::ci_join(game_dir, "sav")
    } else {
        game_dir.to_path_buf()
    };
    Ok(dir.join(format!("txt{no:02}.txt")))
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
