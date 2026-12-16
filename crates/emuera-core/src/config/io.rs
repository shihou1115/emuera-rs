use crate::encoding::{decode_era_bytes, encode_era_str};
use crate::error::EmueraError;
use crate::stream::split_era_lines;
use std::path::{Path, PathBuf};
use super::codes::*;

/// ゲームのデータフォルダ (csv / erb / resources / sav などの基準) を返す。
/// Emuera.NET は実行ファイルの隣に `Data/erb` があれば `Data` をデータフォルダとして使う
/// (SinEraTenseiP など)。`dir` 自体が `Data` を指している場合や通常の配置ではそのまま返す。
pub fn resolve_game_dir(dir: &Path) -> PathBuf {
    let data = ci_join(dir, "Data");
    if ci_join(&data, "erb").is_dir() {
        return data;
    }
    dir.to_path_buf()
}

/// `dir.join(name)`, but if that path does not exist, an entry of `dir` whose
/// name matches `name` ignoring ASCII case. Emuera runs on Windows, where file
/// names are case-insensitive, so games mix `CSV`/`csv`, `GameBase.csv`/`GAMEBASE.CSV`;
/// on case-sensitive file systems (Linux) the exact name would not be found.
pub fn ci_join(dir: &Path, name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        // Windows filesystems are case-insensitive; skip `exists()`/`read_dir()` probes on misses.
        dir.join(name)
    }
    #[cfg(not(windows))]
    {
        let direct = dir.join(name);
        if direct.exists() {
            return direct;
        }
        std::fs::read_dir(dir)
            .ok()
            .and_then(|entries| {
                entries.flatten().find(|entry| entry.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            })
            .map_or(direct, |entry| entry.path())
    }
}

/// `base.join(rel)` with each component resolved by [`ci_join`], so a script's
/// `csv\\Chara0.csv` finds `CSV/CHARA0.CSV` on a case-sensitive file system.
pub fn ci_path(base: &Path, rel: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let mut out = PathBuf::with_capacity(base.as_os_str().len() + 1 + rel.as_os_str().len());
        out.push(base);
        for c in rel.components() {
            match c {
                std::path::Component::Normal(name) => out.push(name),
                std::path::Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        // When a path of plain names exists as written, so does each of its prefixes, and every
        // component would resolve to itself: one existence check instead of one per component.
        if rel.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
            // Callers keep the result (every resource image's path): size it once, not by doubling.
            let mut direct = PathBuf::with_capacity(base.as_os_str().len() + 1 + rel.as_os_str().len());
            direct.push(base);
            direct.extend(rel.components().filter(|c| matches!(c, std::path::Component::Normal(_))));
            if direct.exists() {
                return direct;
            }
        }
        let mut out = base.to_path_buf();
        let mut parent_exists = true;
        for c in rel.components() {
            match c {
                std::path::Component::Normal(name) => match name.to_str() {
                    Some(name) if parent_exists => {
                        out = ci_join(&out, name);
                        if !out.exists() {
                            parent_exists = false;
                        }
                    }
                    _ => out.push(name),
                },
                std::path::Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    }
}

pub(super) fn find_ci_file(dir: &Path, target: &str) -> Option<PathBuf> {
    let direct = dir.join(target);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(target))
            && path.is_file()
        {
            return Some(path);
        }
    }
    None
}

pub(super) fn has_unicode_bom(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
        || bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
}

pub(super) fn count_recognized_keys(text: &str, allow_comma: bool) -> usize {
    split_era_lines(text)
        .into_iter()
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .filter(|line| {
            let sep = if allow_comma {
                line.find([',', ':'])
            } else {
                line.find(':')
            };
            sep.and_then(|pos| ConfigCode::from_key(line[..pos].trim()))
                .is_some()
        })
        .count()
}

/// Encodes a config-style text file (`emuera.config`, `debug.config`, `macro.txt`). Japanese keeps the
/// Shift_JIS bytes Emuera writes; other languages use UTF-8 with a BOM so the Japanese keys survive a
/// round trip instead of being replaced by `?` in EUC-KR/GBK/Big5 (the BOM is honoured by both loaders).
pub(crate) fn encode_config_str(text: &str, lang: UseLanguage) -> Vec<u8> {
    if lang == UseLanguage::Japanese {
        encode_era_str(text, false, lang)
    } else {
        let mut bytes = Vec::with_capacity(3 + text.len());
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }
}

pub(super) fn decode_config_bytes(bytes: &[u8], default_lang: UseLanguage, allow_comma: bool) -> String {
    if has_unicode_bom(bytes) {
        return decode_era_bytes(bytes, default_lang);
    }
    let default_decoded = decode_era_bytes(bytes, default_lang);
    if bytes.iter().any(|&b| b >= 0x80)
        && let Ok(utf8_str) = std::str::from_utf8(bytes)
        && count_recognized_keys(utf8_str, allow_comma)
            > count_recognized_keys(&default_decoded, allow_comma)
    {
        return utf8_str.to_owned();
    }
    default_decoded
}

pub(super) fn bool_to_str(b: bool) -> &'static str {
    if b { "YES" } else { "NO" }
}

pub(super) fn parse_bool(s: &str) -> Result<bool, EmueraError> {
    if let Ok(n) = s.parse::<i32>() {
        return Ok(n != 0);
    }
    let up = s.to_ascii_uppercase();
    match up.as_str() {
        "NO" | "FALSE" | "後" => Ok(false),
        "YES" | "TRUE" | "前" => Ok(true),
        _ => Err(EmueraError::code("不正な指定です")),
    }
}

pub(super) fn parse_i32(s: &str) -> Result<i32, EmueraError> {
    s.parse::<i32>()
        .map_err(|_| EmueraError::code("数字でない文字が含まれています"))
}

pub(super) fn parse_i64(s: &str) -> Result<i64, EmueraError> {
    s.parse::<i64>()
        .map_err(|_| EmueraError::code("数字でない文字が含まれています"))
}

pub(super) fn parse_single_char(s: &str) -> Result<char, EmueraError> {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(EmueraError::code("不正な指定です")),
    }
}

pub(super) fn parse_color(s: &str) -> Result<RgbColor, EmueraError> {
    let tokens: Vec<&str> = s.split(',').collect();
    if tokens.len() < 3 {
        return Err(EmueraError::code("値をColor指定子として認識できません"));
    }
    let parse_u8 = |part: &str| -> Result<u8, EmueraError> {
        let v: i32 = part
            .trim()
            .parse()
            .map_err(|_| EmueraError::code("値をColor指定子として認識できません"))?;
        if !(0..=255).contains(&v) {
            return Err(EmueraError::code("値をColor指定子として認識できません"));
        }
        Ok(v as u8)
    };
    Ok(RgbColor::new(
        parse_u8(tokens[0])?,
        parse_u8(tokens[1])?,
        parse_u8(tokens[2])?,
    ))
}

pub(super) fn parse_i64_slash_list(s: &str) -> Result<Vec<i64>, EmueraError> {
    s.split('/')
        .map(|part| parse_i64(part.trim()))
        .collect()
}

pub(super) fn parse_warning_flag(s: &str) -> Result<DisplayWarningFlag, EmueraError> {
    match s.to_ascii_uppercase().as_str() {
        "IGNORE" => Ok(DisplayWarningFlag::Ignore),
        "LATER" => Ok(DisplayWarningFlag::Later),
        "ONCE" => Ok(DisplayWarningFlag::Once),
        "DISPLAY" => Ok(DisplayWarningFlag::Display),
        _ => Err(EmueraError::code("不正な指定です")),
    }
}
