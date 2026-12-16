use std::{fs, time::{SystemTime, UNIX_EPOCH}};

use emuera_runtime::{InputRequest, InputResponse, InputType};

use super::*;

pub(super) fn parse_single_response(request: &InputRequest, text: String) -> SessionResult<InputResponse> {
    let parsed = text.trim().parse::<i64>();
    Ok(match request.input_type {
        InputType::EnterKey | InputType::Void => InputResponse::Enter,
        InputType::AnyKey => InputResponse::AnyKey,
        InputType::IntValue | InputType::IntButton => match parsed {
            Ok(value) => InputResponse::Int(value),
            Err(_) if text.trim().is_empty() && request.has_def_value => InputResponse::Int(request.def_int_value),
            Err(_) => return Err("整数を入力してください。".into()),
        },
        InputType::StrValue | InputType::StrButton => InputResponse::Str(text),
        InputType::AnyValue => parsed.map(InputResponse::Int).unwrap_or(InputResponse::Str(text)),
        InputType::PrimitiveMouseKey => return Err("プリミティブ入力待ちです。".into()),
    })
}

pub(super) fn split_macro_pieces(input: &str) -> Vec<String> {
    // C# EmueraConsole.cs:740 spliter = { "\\n", "\r\n", "\n", "\r" }
    let mut out = Vec::new();
    let mut rest = input;
    loop {
        let next = ["\\n", "\r\n", "\n", "\r"]
            .into_iter()
            .filter_map(|sep| rest.find(sep).map(|idx| (idx, sep.len())))
            .min_by_key(|&(idx, _)| idx);
        match next {
            Some((idx, len)) => {
                out.push(rest[..idx].to_owned());
                rest = &rest[idx + len..];
            }
            None => {
                out.push(rest.to_owned());
                return out;
            }
        }
    }
}

pub(super) const MAX_MACRO_NEST_DEPTH: usize = 32;
pub(super) const MAX_MACRO_OUTPUT_BYTES: usize = 1024 * 1024;

pub(super) fn push_bounded_char(sb: &mut String, ch: char, remaining: &mut usize) -> bool {
    let len = ch.len_utf8();
    if len > *remaining {
        *remaining = 0;
        return false;
    }
    *remaining -= len;
    sb.push(ch);
    true
}

pub(super) fn push_bounded_str(sb: &mut String, text: &str, remaining: &mut usize) -> bool {
    if text.len() > *remaining {
        *remaining = 0;
        return false;
    }
    *remaining -= text.len();
    sb.push_str(text);
    true
}

pub(super) fn parse_input_str(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut pos = 0usize;
    let mut remaining = MAX_MACRO_OUTPUT_BYTES;
    parse_input_inner(&chars, &mut pos, false, 0, &mut remaining)
}

pub(super) fn parse_input_inner(
    chars: &[char],
    pos: &mut usize,
    is_nest: bool,
    depth: usize,
    remaining: &mut usize,
) -> String {
    let mut sb = String::new();
    let mut has_ret = false;
    while *pos < chars.len() && *remaining > 0 && (!is_nest || chars[*pos] != ')') {
        match chars[*pos] {
            '(' => {
                if depth >= MAX_MACRO_NEST_DEPTH {
                    if !push_bounded_char(&mut sb, '(', remaining) {
                        break;
                    }
                    *pos += 1;
                    continue;
                }
                *pos += 1;
                // `inner`'s bytes were already charged against `remaining` while it was built, so
                // moving one copy up a level is free; only extra repeat copies cost budget.
                let inner = parse_input_inner(chars, pos, true, depth + 1, remaining);
                if *pos < chars.len() && chars[*pos] == ')' {
                    *pos += 1; // consume ')'
                    if *pos < chars.len() && chars[*pos] == '*' {
                        *pos += 1;
                        let start = *pos;
                        while *pos < chars.len() && chars[*pos].is_ascii_digit() {
                            *pos += 1;
                        }
                        let count = (*pos > start)
                            .then(|| chars[start..*pos].iter().collect::<String>().parse::<usize>().ok())
                            .flatten()
                            .map_or(0, |count| count.min(1000));
                        if count == 0 {
                            // Dropped: refund the bytes charged for it.
                            *remaining += inner.len();
                        } else {
                            sb.push_str(&inner);
                            for _ in 1..count {
                                if !push_bounded_str(&mut sb, &inner, remaining) {
                                    break;
                                }
                            }
                        }
                    } else {
                        sb.push_str(&inner);
                    }
                    continue;
                }
                sb.push_str(&inner);
                break;
            }
            '\\' => {
                *pos += 1;
                if *pos >= chars.len() {
                    break;
                }
                match chars[*pos] {
                    'n' => {
                        if !has_ret {
                            if !push_bounded_char(&mut sb, '\n', remaining) {
                                break;
                            }
                        } else {
                            has_ret = false;
                        }
                    }
                    'r' => {
                        if !push_bounded_char(&mut sb, '\r', remaining) {
                            break;
                        }
                    }
                    'e' => {
                        if !push_bounded_str(&mut sb, "\\e\n", remaining) {
                            break;
                        }
                        has_ret = true;
                    }
                    '\n' => {}
                    other => {
                        if !push_bounded_char(&mut sb, other, remaining) {
                            break;
                        }
                    }
                }
                *pos += 1;
            }
            other => {
                if !push_bounded_char(&mut sb, other, remaining) {
                    break;
                }
                *pos += 1;
            }
        }
    }
    sb
}

pub struct AssetResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    pub body: Vec<u8>,
}

pub fn handle_emuera_asset_request(session: &mut AppSession, path: &str, now_ms: u64) -> AssetResponse {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let mut versions = query.split('&').filter_map(|field| field.strip_prefix("v="));
    let current = versions.next().and_then(|v| v.parse::<u64>().ok()) == Some(session.current_asset_version())
        && versions.next().is_none();
    // EM+EE sound files: `/sound/<name>` from the game's `sound/` folder (no sub-folders or `..`).
    // Only recognized audio extensions are served; the `sound/` folder itself must be a real
    // directory inside the game folder (not a symlink/junction), and so must every file.
    if let Some(name) = path.strip_prefix("/sound/") {
        let file = decode_sprite_name(name).and_then(|name| {
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.contains(['\\', '/', ':', '\0'])
            {
                return None;
            }
            let content_type = sound_content_type(&name)?;
            let game_dir = session.game_dir.as_ref()?;
            let canonical_game = fs::canonicalize(game_dir).ok()?;
            let dir = emuera_core::ci_join(game_dir, "sound");
            let dir_meta = fs::symlink_metadata(&dir).ok()?;
            if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
                return None;
            }
            let canonical_dir = fs::canonicalize(&dir).ok()?;
            if !canonical_dir.starts_with(&canonical_game) {
                return None;
            }
            let candidate = dir.join(&name);
            let meta = fs::symlink_metadata(&candidate).ok()?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return None;
            }
            let canonical_file = fs::canonicalize(&candidate).ok()?;
            canonical_file.starts_with(&canonical_dir).then_some((canonical_file, content_type))
        });
        return match file.and_then(|(p, content_type)| fs::read(p).ok().map(|body| (body, content_type))) {
            Some((body, content_type)) => AssetResponse { status: 200, content_type, cache_control: "max-age=3600", body },
            None => AssetResponse { status: 404, content_type: "text/plain", cache_control: "no-store", body: b"Not Found".to_vec() },
        };
    }
    let png = session.process_mut().and_then(|process| {
        if let Some(name) = path.strip_prefix("/sprite/") {
            let name = decode_sprite_name(name)?;
            process.contents_mut().render_sprite_asset(&name, now_ms)
        } else {
            let id = path.strip_prefix("/graphics/")?.parse().ok()?;
            Some((process.contents().render_graphics_png(id)?, "image/png", false))
        }
    });
    match png {
        Some((body, content_type, is_static)) => AssetResponse { status: 200, content_type,
            cache_control: if current && is_static { "private, max-age=31536000, immutable" } else { "no-store" }, body },
        None => AssetResponse { status: 404, content_type: "text/plain", cache_control: "no-store", body: b"Not Found".to_vec() },
    }
}

/// MIME type for a `/sound/` asset, or `None` for anything that is not a recognized audio file
/// (so `.sav`, `.txt`, `.json`, ... in `sound/` are never served).
pub(super) fn sound_content_type(name: &str) -> Option<&'static str> {
    let (_, ext) = name.rsplit_once('.')?;
    Some(match ext.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "webm" => "audio/webm",
        "mid" | "midi" => "audio/midi",
        "wma" => "audio/x-ms-wma",
        "aif" | "aiff" => "audio/aiff",
        _ => return None,
    })
}

pub(super) fn decode_sprite_name(name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') { return None; }
    let mut bytes = name.bytes();
    let mut decoded = Vec::with_capacity(name.len());
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else { byte };
        decoded.push(byte);
    }
    String::from_utf8(decoded).ok()
}

pub(super) fn log_filename(now: SystemTime) -> String {
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let days = seconds / 86_400;
    // Gregorian leap years repeat every 400 years.
    let mut year = 1970 + (days / 146_097) * 400;
    let mut day = days % 146_097;
    let leap = |year: u64| year.is_multiple_of(4)
        && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    while day >= 365 + u64::from(leap(year)) {
        day -= 365 + u64::from(leap(year));
        year += 1;
    }
    let months = [31, 28 + u64::from(leap(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 1;
    for days_in_month in months {
        if day < days_in_month {
            break;
        }
        day -= days_in_month;
        month += 1;
    }
    let date = day + 1;
    let hour = seconds / 3600 % 24;
    let minute = seconds / 60 % 60;
    let second = seconds % 60;
    format!("{year:04}{month:02}{date:02}-{hour:02}{minute:02}{second:02}.log")
}

