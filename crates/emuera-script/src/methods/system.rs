use crate::ast::Expr;
use crate::eval::{eval_int, eval_str};
use crate::methods::id::BuiltinMethodId;
use crate::methods::{check_fixed_types, check_min_max, require_arg};
use crate::value::{EvalContext, Value, ValueType};
use chrono::{Datelike, Local, Timelike};
use emuera_core::{EmueraError, ErbConfigValue, UseLanguage, encode_era_str};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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
enum TextFileKey {
    Path(String),
    Index(i64),
}

/// Evaluates the file argument first, like C# SAVETEXT/LOADTEXT; `None` means an index outside
/// 0..=int.MaxValue, for which C# returns before reading the flag arguments.
fn text_file_key(args: &[Option<Expr>], idx: usize, ctx: &mut EvalContext<'_>) -> Result<Option<TextFileKey>, EmueraError> {
    let expr = args[idx].as_ref().unwrap();
    if expr.value_type() == ValueType::Str {
        return Ok(Some(TextFileKey::Path(eval_str(expr, ctx)?)));
    }
    let no = eval_int(expr, ctx)?;
    Ok((0..=i64::from(i32::MAX)).contains(&no).then_some(TextFileKey::Index(no)))
}

fn text_file_target(key: TextFileKey, force_savdir: bool, ctx: &mut EvalContext<'_>) -> Result<Option<PathBuf>, EmueraError> {
    match key {
        TextFileKey::Path(rel) => {
            let ext = std::path::Path::new(&rel)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !ctx.config.valid_extensions().contains(&ext) {
                return Ok(None);
            }
            Ok(crate::methods::reflect::game_relative_path(ctx, &rel))
        }
        TextFileKey::Index(no) => resolve_text_file_path(no, force_savdir, ctx).map(Some),
    }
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
        BuiltinMethodId::GetMillisecond => Ok(Value::Int(ticks_since_0001_ms())),
        BuiltinMethodId::GetSecond => Ok(Value::Int(ticks_since_0001_ms().div_euclid(1000))),
        // C# GetConfigMethod: empty name, "{func}関数:{errMes}" and the type-mismatch wording.
        BuiltinMethodId::GetConfig => match get_config_term("GETCONFIG", args, ctx)? {
            ErbConfigValue::Int(v) => Ok(Value::Int(v)),
            ErbConfigValue::Str(_) => Err(EmueraError::code(
                "GETCONFIG関数:型が違います（GETCONFIGS関数を使用してください）",
            )),
        },
        BuiltinMethodId::GetConfigS => match get_config_term("GETCONFIGS", args, ctx)? {
            ErbConfigValue::Str(s) => Ok(Value::Str(s)),
            ErbConfigValue::Int(_) => Err(EmueraError::code(
                "GETCONFIGS関数:型が違います（GETCONFIG関数を使用してください）",
            )),
        },
        BuiltinMethodId::ColorFromRgb => {
            // C# ColorFromRGBMethod checks each component right after reading it.
            let mut rgb = [0_i64; 3];
            for (i, label) in ["第１", "第２", "第３"].into_iter().enumerate() {
                let v = eval_int(args[i].as_ref().unwrap(), ctx)?;
                if !(0..=255).contains(&v) {
                    return Err(EmueraError::code(format!("{label}引数が0から255の範囲外です")));
                }
                rgb[i] = v;
            }
            Ok(Value::Int((rgb[0] << 16) | (rgb[1] << 8) | rgb[2]))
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
            let Some(key) = text_file_key(args, 1, ctx)? else {
                return Ok(Value::Int(0));
            };
            let force_savdir = opt_int(args, 2, ctx)?.unwrap_or(0) != 0;
            let force_utf8 = opt_int(args, 3, ctx)?.unwrap_or(0) != 0;
            let Some(path) = text_file_target(key, force_savdir, ctx)? else {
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
            let Some(key) = text_file_key(args, 0, ctx)? else {
                return Ok(Value::Str(String::new()));
            };
            let force_savdir = opt_int(args, 1, ctx)?.unwrap_or(0) != 0;
            let force_utf8 = opt_int(args, 2, ctx)?.unwrap_or(0) != 0;
            let Some(path) = text_file_target(key, force_savdir, ctx)? else {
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

const EPOCH_0001_TO_1970_MS: i64 = 62_135_596_800_000;
const OFFSET_BITS: u32 = 24;
const SECS_BITS: u32 = 39;
const OFFSET_MIN: i64 = -(1 << (OFFSET_BITS - 1));
const OFFSET_MAX: i64 = (1 << (OFFSET_BITS - 1)) - 1;
const SECS_MIN: i64 = -(1 << (SECS_BITS - 1));
const SECS_MAX: i64 = (1 << (SECS_BITS - 1)) - 1;
const OFFSET_MASK: u64 = (1u64 << OFFSET_BITS) - 1;
const SECS_MASK: u64 = (1u64 << SECS_BITS) - 1;
const VALID_BIT: u64 = 1u64 << 63;

// Cache local UTC offset per second: bit 63 = valid, bits 62..24 = unix_secs, bits 23..0 = offset_secs.
static LOCAL_OFFSET_CACHE: AtomicU64 = AtomicU64::new(0);

fn pack_offset_cache(unix_secs: i64, offset_secs: i64) -> Option<u64> {
    if !(SECS_MIN..=SECS_MAX).contains(&unix_secs) || !(OFFSET_MIN..=OFFSET_MAX).contains(&offset_secs) {
        return None;
    }
    Some(
        VALID_BIT
            | (((unix_secs as u64) & SECS_MASK) << OFFSET_BITS)
            | ((offset_secs as u64) & OFFSET_MASK),
    )
}

fn unpack_offset_cache(raw: u64) -> Option<(i64, i64)> {
    if raw & VALID_BIT == 0 {
        return None;
    }
    let unix_secs = ((raw << 1) as i64) >> (1 + OFFSET_BITS);
    let offset_secs = ((raw << (64 - OFFSET_BITS)) as i64) >> (64 - OFFSET_BITS);
    Some((unix_secs, offset_secs))
}

fn unix_secs_and_millis_at(now: SystemTime) -> (i64, i64) {
    match now.duration_since(UNIX_EPOCH) {
        Ok(d) => (
            i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
            i64::from(d.subsec_millis()),
        ),
        Err(e) => {
            let d = e.duration();
            let s = i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
            let ms = i64::from(d.subsec_millis());
            if ms == 0 {
                (-s, 0)
            } else {
                (-s.saturating_add(1), 1000 - ms)
            }
        }
    }
}

fn ticks_since_0001_ms() -> i64 {
    let (unix_secs, subsec_millis) = unix_secs_and_millis_at(SystemTime::now());
    let offset_secs = match unpack_offset_cache(LOCAL_OFFSET_CACHE.load(Ordering::Relaxed)) {
        Some((cached_secs, cached_offset)) if cached_secs == unix_secs => cached_offset,
        _ => {
            let offset = i64::from(Local::now().offset().local_minus_utc());
            if let Some(packed) = pack_offset_cache(unix_secs, offset) {
                LOCAL_OFFSET_CACHE.store(packed, Ordering::Relaxed);
            }
            offset
        }
    };
    EPOCH_0001_TO_1970_MS
        .saturating_add(unix_secs.saturating_add(offset_secs).saturating_mul(1000))
        .saturating_add(subsec_millis)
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

fn get_config_term(
    func: &str,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<ErbConfigValue, EmueraError> {
    let key = eval_str(args[0].as_ref().unwrap(), ctx)?;
    if key.is_empty() {
        return Err(EmueraError::code(format!("{func}関数に空文字列が渡されました")));
    }
    ctx.config
        .get_config_in_erb(ctx.replace, &key)
        .map_err(|msg| EmueraError::code(format!("{func}関数:{msg}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::time::Duration;

    #[test]
    fn fast_clock_matches_chrono_local_within_second() {
        let fast_ms = ticks_since_0001_ms();
        let epoch = NaiveDate::from_ymd_opt(1, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let chrono_ms = Local::now()
            .naive_local()
            .signed_duration_since(epoch)
            .num_milliseconds();
        assert!(
            (fast_ms - chrono_ms).abs() < 1000,
            "fast_ms={fast_ms} chrono_ms={chrono_ms}"
        );
    }

    #[test]
    fn fast_clock_is_monotonic_across_rapid_calls() {
        let mut prev = ticks_since_0001_ms();
        for _ in 0..1000 {
            let cur = ticks_since_0001_ms();
            assert!(cur >= prev, "clock went backwards: prev={prev} cur={cur}");
            prev = cur;
        }
    }

    #[test]
    fn offset_cache_bit_pack_round_trips() {
        for &offset in &[-43_200, -1, 0, 32_400, 50_400] {
            for &unix_secs in &[-100_000_000, -1, 0, 1, 1_765_555_200, SECS_MIN, SECS_MAX] {
                let packed = pack_offset_cache(unix_secs, offset).expect("in range");
                assert_eq!(unpack_offset_cache(packed), Some((unix_secs, offset)));
            }
        }
        assert_eq!(unpack_offset_cache(0), None);
        assert_eq!(
            unix_secs_and_millis_at(UNIX_EPOCH - Duration::from_millis(1)),
            (-1, 999)
        );
        assert_eq!(
            unix_secs_and_millis_at(UNIX_EPOCH - Duration::from_millis(1000)),
            (-1, 0)
        );
    }
}
