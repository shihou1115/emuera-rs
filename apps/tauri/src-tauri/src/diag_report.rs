//! v0.1.9 Track 1B: redacted crash logs and copy-paste diagnostic reports.
//!
//! Everything written or returned by this module goes through [`redact_diagnostic_text`], so a
//! crash log or a report can be attached to a public issue without leaking API keys, bearer
//! tokens, the game directory or the user's home directory name.
//!
//! Typical wiring (done in `commands.rs` / `lib.rs`):
//!
//! ```ignore
//! let summary = session.diagnostic_summary();
//! let game_dir = summary.game_dir_secret.as_ref().map(|p| p.to_string_lossy().into_owned());
//! let mut secrets: Vec<&str> = vec![api_key.as_str()];
//! secrets.extend(game_dir.as_deref());
//! let excerpt = diag_report::latest_crash_log_excerpt(&app_data_dir, 4000);
//! let mut input = diag_report::DiagnosticReportInput::from_summary(&summary, &secrets);
//! input.latest_crash_excerpt = excerpt.as_deref();
//! let text = diag_report::build_diagnostic_report(&input);
//! ```

use std::{
    any::Any,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::session::DiagnosticSessionSummary;

/// Replacement for secrets, bearer tokens and `sk-` keys.
pub const REDACTED: &str = "<REDACTED>";
/// Replacement for a user home directory prefix (`C:\Users\name`, `/Users/name`, `/home/name`).
pub const USER_HOME: &str = "<USER_HOME>";
/// Crash logs kept in `<app_data_dir>/logs/` after a write.
pub const MAX_CRASH_LOGS: usize = 20;
/// Longest panic message kept after redaction (in chars).
pub const MAX_PANIC_MESSAGE_CHARS: usize = 4000;
/// Longest warning / error line kept in [`build_diagnostic_report`] after redaction (in chars).
pub const DIAG_REPORT_LINE_MAX_CHARS: usize = 300;
/// Shortest run after `sk-` treated as an API key.
const MIN_SK_KEY_CHARS: usize = 8;

// ------------------------------------------------------------------------------------------------
// Panic payloads

/// The raw, untruncated message of a `catch_unwind` / panic-hook payload (`&'static str` and
/// `String` payloads as-is, anything else as `"panic (non-string payload)"`). Prefer redacting
/// this before truncating so a secret spanning [`MAX_PANIC_MESSAGE_CHARS`] is never left partial.
pub fn extract_panic_message_raw(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic (non-string payload)".to_owned()
    }
}

/// The message of a `catch_unwind` / panic-hook payload truncated to [`MAX_PANIC_MESSAGE_CHARS`].
pub fn extract_panic_message(payload: &(dyn Any + Send)) -> String {
    truncate_chars(&extract_panic_message_raw(payload), MAX_PANIC_MESSAGE_CHARS)
}

/// `text` cut to at most `max` chars, with `…` appended when something was cut.
fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

// ------------------------------------------------------------------------------------------------
// Redaction

fn current_user_home_dir() -> Option<String> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
}

fn redact_home_prefix(text: &str, home: &str) -> String {
    let trimmed = home.trim().trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return text.to_owned();
    }
    let mut variants = Vec::new();
    for v in [trimmed.to_owned(), trimmed.replace('\\', "/"), trimmed.replace('/', "\\")] {
        if !v.is_empty() && !variants.contains(&v) {
            variants.push(v);
        }
    }
    let mut out = text.to_owned();
    for variant in variants {
        let needle = variant.as_bytes();
        let bytes = out.as_bytes();
        let mut next = String::with_capacity(out.len());
        let mut copied = 0;
        let mut i = 0;
        while i + needle.len() <= bytes.len() {
            let start_ok = out.is_char_boundary(i) && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric());
            let end = i + needle.len();
            let end_ok = out.is_char_boundary(end) && bytes.get(end).copied().is_none_or(ends_user_name);
            let matched = start_ok && end_ok && if cfg!(windows) {
                bytes[i..end].eq_ignore_ascii_case(needle)
            } else {
                &bytes[i..end] == needle
            };
            if matched {
                next.push_str(&out[copied..i]);
                next.push_str(USER_HOME);
                copied = end;
                i = end;
            } else {
                i += 1;
            }
        }
        next.push_str(&out[copied..]);
        out = next;
    }
    out
}

/// Removes secrets from diagnostic text:
///
/// 1. every non-empty entry of `secrets` (also with `\` and `/` swapped, so a game directory —
///    even inside the OS home folder — is caught whole in either spelling) becomes `<REDACTED>`;
/// 2. the current OS user home directory (`USERPROFILE` / `HOME`, including names with spaces)
///    becomes `<USER_HOME>`;
/// 3. `Bearer <token>` keeps the word and replaces the token, `sk-…` keys become `<REDACTED>`;
/// 4. generic `X:\Users\<name>` (any drive, case-insensitive, either separator), `/Users/<name>`
///    and `/home/<name>` patterns become `<USER_HOME>`.
pub fn redact_diagnostic_text(text: &str, secrets: &[&str]) -> String {
    let home = current_user_home_dir();
    redact_diagnostic_text_with_home(text, secrets, home.as_deref())
}

/// Redacts explicit secrets, URL credentials (`scheme://user:pass@host`), `Bearer <token>`, and
/// common API key prefixes without touching unrelated local paths.
pub(crate) fn redact_credentials(text: &str, secrets: &[&str]) -> String {
    let out = redact_secrets(text, secrets);
    let out = redact_url_credentials(&out);
    let out = redact_bearer(&out);
    redact_api_keys(&out)
}

fn redact_diagnostic_text_with_home(text: &str, secrets: &[&str], home: Option<&str>) -> String {
    let mut out = redact_secrets(text, secrets);
    if let Some(home) = home {
        out = redact_home_prefix(&out, home);
    }
    out = redact_url_credentials(&out);
    out = redact_bearer(&out);
    out = redact_api_keys(&out);
    redact_user_home(&out)
}

fn is_path_like_secret(secret: &str) -> bool {
    secret.contains('/')
        || secret.contains('\\')
        || (secret.len() >= 2
            && secret.as_bytes()[0].is_ascii_alphabetic()
            && secret.as_bytes()[1] == b':')
}

fn replace_ascii_case_insensitive(text: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || needle.len() > text.len() {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let needle_bytes = needle.as_bytes();
    let nlen = needle_bytes.len();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i + nlen <= bytes.len() {
        if text.is_char_boundary(i)
            && text.is_char_boundary(i + nlen)
            && bytes[i..i + nlen].eq_ignore_ascii_case(needle_bytes)
        {
            out.push_str(&text[copied..i]);
            out.push_str(replacement);
            i += nlen;
            copied = i;
        } else {
            i += 1;
        }
    }
    if copied == 0 {
        return text.to_owned();
    }
    out.push_str(&text[copied..]);
    out
}

fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    let mut needles: Vec<String> = Vec::new();
    for secret in secrets.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let trimmed_sep = secret.trim_end_matches(['/', '\\']);
        let bases: [&str; 2] = [secret, trimmed_sep];
        for base in bases {
            if base.is_empty() {
                continue;
            }
            for variant in [base.to_owned(), base.replace('\\', "/"), base.replace('/', "\\")] {
                if !needles.contains(&variant) {
                    needles.push(variant);
                }
            }
        }
    }
    // Longest first, so a secret that contains another is replaced whole.
    needles.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut out = text.to_owned();
    for needle in &needles {
        if is_path_like_secret(needle) {
            out = replace_ascii_case_insensitive(&out, needle.as_str(), REDACTED);
        } else if out.contains(needle.as_str()) {
            out = out.replace(needle.as_str(), REDACTED);
        }
    }
    out
}

fn redact_url_credentials(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i + 3 < bytes.len() {
        if &bytes[i..i + 3] == b"://" {
            let auth_start = i + 3;
            let mut j = auth_start;
            let mut last_at = None;
            while j < bytes.len() {
                let b = bytes[j];
                if b == b'@' {
                    last_at = Some(j);
                } else if b.is_ascii_whitespace()
                    // `'` and `)` are RFC 3986 userinfo sub-delims, so they must not end the scan
                    // before the `@` (a trailing `)` after the host is harmless: no `@` follows).
                    || matches!(b, b'/' | b'?' | b'#' | b'"' | b']' | b'>' | b'}')
                {
                    break;
                }
                j += 1;
            }
            if let Some(at_pos) = last_at
                && at_pos > auth_start
                && &text[auth_start..at_pos] != REDACTED
            {
                out.push_str(&text[copied..auth_start]);
                out.push_str(REDACTED);
                copied = at_pos;
                i = at_pos + 1;
                continue;
            }
            i = auth_start;
            continue;
        }
        i += 1;
    }
    if copied == 0 {
        return text.to_owned();
    }
    out.push_str(&text[copied..]);
    out
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
}

fn redact_bearer(text: &str) -> String {
    const WORD: &[u8] = b"bearer";
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i + WORD.len() < bytes.len() {
        let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if boundary && bytes[i..i + WORD.len()].eq_ignore_ascii_case(WORD) {
            let mut j = i + WORD.len();
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            let token_start = j;
            while j < bytes.len() && is_token_byte(bytes[j]) {
                j += 1;
            }
            if token_start > i + WORD.len() && j > token_start && &text[token_start..j] != REDACTED {
                out.push_str(&text[copied..token_start]);
                out.push_str(REDACTED);
                copied = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&text[copied..]);
    out
}

const API_KEY_PREFIXES: &[(&[u8], usize)] = &[
    (b"sk-", MIN_SK_KEY_CHARS),
    (b"AIza", 16),
    (b"gsk_", 12),
    (b"xai-", 12),
    (b"hf_", 12),
    (b"github_pat_", 16),
    (b"ghp_", 16),
    (b"gho_", 16),
    (b"ghu_", 16),
    (b"ghs_", 16),
    (b"ghr_", 16),
    (b"AKIA", 12),
    (b"r8_", 12),
    (b"csk-", 12),
    (b"tvly-", 12),
];

fn redact_api_keys(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        let boundary = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_' || bytes[i - 1] == b'-');
        let matched = if boundary {
            API_KEY_PREFIXES.iter().find(|&&(prefix, _)| {
                i + prefix.len() <= bytes.len() && &bytes[i..i + prefix.len()] == prefix
            })
        } else {
            None
        };
        if let Some(&(prefix, min_rest)) = matched {
            let mut j = i + prefix.len();
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-') {
                j += 1;
            }
            if j - (i + prefix.len()) >= min_rest {
                out.push_str(&text[copied..i]);
                out.push_str(REDACTED);
                copied = j;
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&text[copied..]);
    out
}

/// Bytes that end a user name in a home path.
fn ends_user_name(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'/' | b'\\' | b'"' | b'\'' | b'<' | b'>' | b':' | b';' | b',' | b')' | b']' | b'}' | b'|' | b'`')
}

/// End of the user name starting at `start`, or `None` when it is empty.
fn user_name_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start;
    while j < bytes.len() && !ends_user_name(bytes[j]) {
        j += 1;
    }
    (j > start).then_some(j)
}

/// Length of a home-path prefix starting at `i` (drive or leading `/` through the user name).
fn home_prefix_len(bytes: &[u8], i: usize) -> Option<usize> {
    let rest = &bytes[i..];
    // Windows: `C:\Users\name` / `c:/users/name`.
    if rest.len() > 9 && rest[0].is_ascii_alphabetic() && rest[1] == b':' && matches!(rest[2], b'\\' | b'/')
        && rest[3..8].eq_ignore_ascii_case(b"users") && matches!(rest[8], b'\\' | b'/')
        && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
    {
        return user_name_end(bytes, i + 9).map(|end| end - i);
    }
    // Unix: `/Users/name`, `/home/name`.
    if rest.first() == Some(&b'/') && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || matches!(bytes[i - 1], b'_' | b'.' | b'-'))) {
        for prefix in [&b"/Users/"[..], &b"/home/"[..]] {
            if rest.starts_with(prefix) {
                return user_name_end(bytes, i + prefix.len()).map(|end| end - i);
            }
        }
    }
    None
}

fn redact_user_home(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(len) = home_prefix_len(bytes, i) {
            out.push_str(&text[copied..i]);
            out.push_str(USER_HOME);
            i += len;
            copied = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// `scheme://host[:port]` of an endpoint URL, dropping credentials, path, query and fragment.
/// A value without a scheme is treated as a bare host. `None` when nothing host-like remains.
pub fn sanitize_endpoint_host(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) if !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) => {
            (Some(scheme.to_ascii_lowercase()), rest)
        }
        _ => (None, url),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']' | b'_')) {
        return None;
    }
    Some(match scheme {
        Some(scheme) => format!("{scheme}://{host}"),
        None => host.to_owned(),
    })
}

// ------------------------------------------------------------------------------------------------
// Crash logs

fn unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `YYYY-MM-DDTHH:MM:SSZ` for UNIX seconds (proleptic Gregorian, UTC).
pub fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

/// Sort key of a `crash-<secs>-<pid>[-<seq>].log` file: older first. `None` for other files.
fn crash_log_key(path: &Path) -> Option<(u64, SystemTime, u32)> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_prefix("crash-")?.strip_suffix(".log")?;
    let mut parts = stem.split('-');
    let secs = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let _pid = parts.next();
    let seq = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let modified = fs::metadata(path).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    Some((secs, modified, seq))
}

/// `crash-*.log` files in `logs_dir`, oldest first.
fn crash_logs(logs_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(logs_dir) else { return Vec::new(); };
    let mut logs: Vec<_> = entries.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| { let path = e.path(); crash_log_key(&path).map(|key| (key, path)) })
        .collect();
    logs.sort();
    logs.into_iter().map(|(_, path)| path).collect()
}

// Rotation leaves gaps. Reusing one can make a new log sort before older logs
// when the filesystem gives multiple writes the same modification time.
fn next_crash_seq(logs_dir: &Path, secs: u64, pid: u32) -> u32 {
    let prefix = format!("crash-{secs}-{pid}");
    crash_logs(logs_dir).iter().filter_map(|path| {
        let suffix = path.file_stem()?.to_str()?.strip_prefix(&prefix)?;
        if suffix.is_empty() { Some(0u32) } else { suffix.strip_prefix('-')?.parse().ok() }
    }).max().map_or(0, |seq| seq.saturating_add(1))
}

/// Deletes the oldest `crash-*.log` files so at most [`MAX_CRASH_LOGS`] remain.
fn rotate_crash_logs(logs_dir: &Path) {
    let logs = crash_logs(logs_dir);
    let excess = logs.len().saturating_sub(MAX_CRASH_LOGS);
    for path in &logs[..excess] {
        let _ = fs::remove_file(path);
    }
}

/// Writes `<app_data_dir>/logs/crash-<unix_secs>-<pid>.log` (with a `-<seq>` suffix when that
/// name is taken) holding the app version, OS/arch, timestamp, and the redacted `context` and
/// `panic_msg`, then keeps only the newest [`MAX_CRASH_LOGS`] crash logs.
pub fn write_crash_log(app_data_dir: &Path, context: &str, panic_msg: &str, secrets: &[&str]) -> io::Result<PathBuf> {
    let logs_dir = app_data_dir.join("logs");
    fs::create_dir_all(&logs_dir)?;
    let secs = unix_secs();
    let pid = std::process::id();
    let mut text = String::new();
    let _ = writeln!(text, "emuera-rs crash log");
    let _ = writeln!(text, "version: {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(text, "os: {} / {}", std::env::consts::OS, std::env::consts::ARCH);
    let _ = writeln!(text, "timestamp: {} ({secs})", format_utc(secs));
    let _ = writeln!(text, "context: {}", redact_diagnostic_text(context, secrets));
    let redacted_panic = redact_diagnostic_text(panic_msg, secrets);
    let _ = writeln!(text, "panic: {}", truncate_chars(&redacted_panic, MAX_PANIC_MESSAGE_CHARS));

    let mut seq = next_crash_seq(&logs_dir, secs, pid);
    let path = loop {
        let name = if seq == 0 { format!("crash-{secs}-{pid}.log") } else { format!("crash-{secs}-{pid}-{seq}.log") };
        let path = logs_dir.join(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                io::Write::write_all(&mut file, text.as_bytes())?;
                break path;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && seq < u32::MAX => seq += 1,
            Err(error) => return Err(error),
        }
    };
    rotate_crash_logs(&logs_dir);
    Ok(path)
}

/// The first `max_chars` chars of the newest crash log (with `…` when cut), or `None` when
/// there is no readable crash log. Crash logs are already redacted when written.
pub fn latest_crash_log_excerpt(app_data_dir: &Path, max_chars: usize) -> Option<String> {
    let newest = crash_logs(&app_data_dir.join("logs")).pop()?;
    let bytes = fs::read(newest).ok()?;
    Some(truncate_chars(String::from_utf8_lossy(&bytes).trim_end(), max_chars))
}

// ------------------------------------------------------------------------------------------------
// Diagnostic report

/// Everything [`build_diagnostic_report`] prints. All text is redacted with `secrets` again
/// when the report is built, so callers may pass raw values.
#[derive(Debug, Clone)]
pub struct DiagnosticReportInput<'a> {
    pub version: &'a str,
    pub os: &'a str,
    pub arch: &'a str,
    pub loaded: bool,
    pub title: &'a str,
    pub epoch: u64,
    pub warning_count: usize,
    pub recent_warnings: &'a [String],
    pub last_error: Option<&'a str>,
    pub llm_enabled: bool,
    /// Endpoint URL or host; only `scheme://host[:port]` is printed.
    pub llm_endpoint_host: Option<&'a str>,
    pub latest_crash_excerpt: Option<&'a str>,
    /// API keys, the raw game directory, and anything else that must never appear.
    pub secrets: &'a [&'a str],
}

impl<'a> DiagnosticReportInput<'a> {
    /// Input from a session summary with this build's version/OS/arch, LLM disabled and no
    /// crash excerpt. `secrets` should include `summary.game_dir_secret` (as a string).
    pub fn from_summary(summary: &'a DiagnosticSessionSummary, secrets: &'a [&'a str]) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            loaded: summary.loaded,
            title: &summary.title,
            epoch: summary.epoch,
            warning_count: summary.warning_count,
            recent_warnings: &summary.recent_warnings,
            last_error: summary.last_error.as_deref(),
            llm_enabled: false,
            llm_endpoint_host: None,
            latest_crash_excerpt: None,
            secrets,
        }
    }
}

/// Multi-line, redacted plain text for the clipboard / an issue report.
pub fn build_diagnostic_report(input: &DiagnosticReportInput<'_>) -> String {
    let one_line = |s: &str| s.replace(['\r', '\n'], " ");
    let mut text = String::new();
    let _ = writeln!(text, "### emuera-rs diagnostic report");
    let _ = writeln!(text, "version: {}", input.version);
    let _ = writeln!(text, "os: {} / {}", input.os, input.arch);
    let _ = writeln!(text, "generated: {}", format_utc(unix_secs()));
    let _ = writeln!(text, "game loaded: {}", if input.loaded { "yes" } else { "no" });
    if input.loaded {
        let _ = writeln!(text, "title: {}", one_line(input.title));
    }
    let _ = writeln!(text, "session epoch: {}", input.epoch);
    let _ = writeln!(text, "warnings: {}", input.warning_count);
    if !input.recent_warnings.is_empty() {
        let _ = writeln!(text, "recent warnings:");
        for warning in input.recent_warnings {
            let redacted = redact_diagnostic_text(&one_line(warning), input.secrets);
            let _ = writeln!(text, "  - {}", truncate_chars(&redacted, DIAG_REPORT_LINE_MAX_CHARS));
        }
    }
    let formatted_error = input.last_error.map_or_else(
        || "none".to_owned(),
        |err| truncate_chars(&redact_diagnostic_text(&one_line(err), input.secrets), DIAG_REPORT_LINE_MAX_CHARS),
    );
    let _ = writeln!(text, "last error: {formatted_error}");
    let endpoint = input.llm_endpoint_host.and_then(sanitize_endpoint_host);
    match (input.llm_enabled, endpoint) {
        (false, _) => { let _ = writeln!(text, "llm: disabled"); }
        (true, Some(host)) => { let _ = writeln!(text, "llm: enabled ({host})"); }
        (true, None) => { let _ = writeln!(text, "llm: enabled"); }
    }
    match input.latest_crash_excerpt.map(str::trim_end).filter(|s| !s.is_empty()) {
        None => { let _ = writeln!(text, "latest crash log: none"); }
        Some(excerpt) => {
            let _ = writeln!(text, "latest crash log:");
            for line in excerpt.lines() {
                let _ = writeln!(text, "  | {line}");
            }
        }
    }
    redact_diagnostic_text(&text, input.secrets)
}

// ------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir()
                .join(format!("emuera-diag-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn panic_messages() {
        let s: Box<dyn Any + Send> = Box::new("static msg");
        assert_eq!(extract_panic_message(s.as_ref()), "static msg");
        let s: Box<dyn Any + Send> = Box::new(String::from("owned msg"));
        assert_eq!(extract_panic_message(s.as_ref()), "owned msg");
        let s: Box<dyn Any + Send> = Box::new(42u32);
        assert_eq!(extract_panic_message(s.as_ref()), "panic (non-string payload)");
        let s: Box<dyn Any + Send> = Box::new("あ".repeat(MAX_PANIC_MESSAGE_CHARS + 10));
        let msg = extract_panic_message(s.as_ref());
        assert_eq!(msg.chars().count(), MAX_PANIC_MESSAGE_CHARS + 1);
        assert!(msg.ends_with('…'));

        let caught = std::panic::catch_unwind(|| panic!("boom {}", 7)).unwrap_err();
        assert_eq!(extract_panic_message(caught.as_ref()), "boom 7");
    }

    #[test]
    fn windows_home_paths() {
        let cases = [
            (r"at C:\Users\Alice\game\erb\a.erb:3", r"at <USER_HOME>\game\erb\a.erb:3"),
            (r"d:\users\bob.smith\x", r"<USER_HOME>\x"),
            ("C:/Users/Carol/AppData", "<USER_HOME>/AppData"),
            (r#""C:\USERS\dave""#, r#""<USER_HOME>""#),
            (r"\\?\C:\Users\eve\f", r"\\?\<USER_HOME>\f"),
        ];
        for (input, expected) in cases {
            assert_eq!(redact_diagnostic_text(input, &[]), expected, "{input}");
        }
        // Not a home path.
        assert_eq!(redact_diagnostic_text(r"C:\Users\ alone", &[]), r"C:\Users\ alone");
        assert_eq!(redact_diagnostic_text(r"XC:\Users\x", &[]), r"XC:\Users\x");
        assert_eq!(redact_diagnostic_text(r"C:\Program Files\x", &[]), r"C:\Program Files\x");
    }

    #[test]
    fn unix_home_paths() {
        let cases = [
            ("/Users/alice/Games/era", "<USER_HOME>/Games/era"),
            ("open /home/bob: denied", "open <USER_HOME>: denied"),
            ("file:///home/carol/x", "file://<USER_HOME>/x"),
            ("two /home/a /Users/b", "two <USER_HOME> <USER_HOME>"),
        ];
        for (input, expected) in cases {
            assert_eq!(redact_diagnostic_text(input, &[]), expected, "{input}");
        }
        assert_eq!(redact_diagnostic_text("/opt/home/x", &[]), "/opt/home/x");
        assert_eq!(redact_diagnostic_text("/var/lib/home", &[]), "/var/lib/home");
    }

    #[test]
    fn tokens_and_keys() {
        assert_eq!(
            redact_diagnostic_text("Authorization: Bearer abc.DEF-123_x=", &[]),
            "Authorization: Bearer <REDACTED>"
        );
        assert_eq!(redact_diagnostic_text("bearer\ttok", &[]), "bearer\t<REDACTED>");
        assert_eq!(redact_diagnostic_text("key sk-proj-AbCdEf0123456789 end", &[]), "key <REDACTED> end");
        assert_eq!(redact_diagnostic_text("\"sk-ant-api03-zzzzzzzz\"", &[]), "\"<REDACTED>\"");
        // Too short, or part of a word: left alone.
        assert_eq!(redact_diagnostic_text("sk-short", &[]), "sk-short");
        assert_eq!(redact_diagnostic_text("task-abcdefghijkl", &[]), "task-abcdefghijkl");
        assert_eq!(redact_diagnostic_text("the bearer", &[]), "the bearer");
    }

    #[test]
    fn explicit_secrets_and_separators() {
        let text = r"loaded D:\Games\MyEra\erb (also D:/Games/MyEra) key=XyZ-secret-42";
        let out = redact_diagnostic_text(text, &[r"D:\Games\MyEra", "XyZ-secret-42", "", "  "]);
        assert_eq!(out, r"loaded <REDACTED>\erb (also <REDACTED>) key=<REDACTED>");
        // Longest secret wins over a contained one.
        assert_eq!(redact_diagnostic_text("abcdef", &["abc", "abcdef"]), REDACTED);
        // Idempotent.
        assert_eq!(redact_diagnostic_text(&out, &[]), out);
    }

    #[test]
    fn url_credentials_and_extra_api_key_prefixes() {
        assert_eq!(
            redact_diagnostic_text("GET https://bob:pa55@api.example.com/v1 failed", &[]),
            "GET https://<REDACTED>@api.example.com/v1 failed"
        );
        assert_eq!(redact_diagnostic_text("http://localhost:8188/prompt", &[]), "http://localhost:8188/prompt");
        assert_eq!(redact_diagnostic_text("mail me@example.com", &[]), "mail me@example.com");
        assert_eq!(redact_diagnostic_text("key ghp_0123456789abcdefXYZ end", &[]), "key <REDACTED> end");
        assert_eq!(redact_diagnostic_text("AIzaSyA0123456789abcdefgh", &[]), REDACTED);
        assert_eq!(redact_diagnostic_text("gsk_short", &[]), "gsk_short");
        // `'` and `)` are valid userinfo characters and must not leak the rest of the password.
        assert_eq!(
            redact_credentials("GET https://user:p'a)ss@api.example.com/v1 failed", &[]),
            "GET https://<REDACTED>@api.example.com/v1 failed"
        );
        assert_eq!(redact_credentials("see (https://u:p@host) now", &[]), "see (https://<REDACTED>@host) now");
        assert_eq!(redact_credentials("(https://example.com) user@host", &[]), "(https://example.com) user@host");
        assert_eq!(redact_credentials("'https://example.com/x' mail@host", &[]), "'https://example.com/x' mail@host");
        // Idempotent.
        let once = redact_diagnostic_text("https://u:p@h/x", &[]);
        assert_eq!(redact_diagnostic_text(&once, &[]), once);
        // The credentials-only variant leaves local paths alone.
        assert_eq!(
            redact_credentials("C:/Users/alice/x https://u:p@h Bearer abc key=XyZ-secret", &["XyZ-secret"]),
            "C:/Users/alice/x https://<REDACTED>@h Bearer <REDACTED> key=<REDACTED>"
        );
    }

    #[test]
    fn path_secrets_match_case_insensitively_and_without_trailing_separator() {
        let out = redact_diagnostic_text(r"open d:\games\myera\ERB\a.erb", &[r"D:\Games\MyEra\"]);
        assert_eq!(out, r"open <REDACTED>ERB\a.erb");
        let out = redact_diagnostic_text(r"open d:\games\myera", &[r"D:\Games\MyEra\"]);
        assert_eq!(out, "open <REDACTED>");
        // v0.1.9 invariant: explicit secrets nested in the home dir are redacted before the home prefix.
        let out = redact_diagnostic_text_with_home(
            "/home/runner/work/game_dir_secret/erb",
            &["/home/runner/work/game_dir_secret"],
            Some("/home/runner"),
        );
        assert_eq!(out, "<REDACTED>/erb");
    }

    #[test]
    fn endpoint_host_sanitizing() {
        assert_eq!(sanitize_endpoint_host("http://user:pw@localhost:1234/v1/chat?key=x").as_deref(), Some("http://localhost:1234"));
        assert_eq!(sanitize_endpoint_host("HTTPS://api.example.com/v1").as_deref(), Some("https://api.example.com"));
        assert_eq!(sanitize_endpoint_host("127.0.0.1:8080/x").as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(sanitize_endpoint_host("http://[::1]:11434").as_deref(), Some("http://[::1]:11434"));
        assert_eq!(sanitize_endpoint_host("").as_deref(), None);
        assert_eq!(sanitize_endpoint_host("http:///path").as_deref(), None);
    }

    #[test]
    fn utc_formatting() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn rotated_log_names_do_not_reuse_gaps() {
        let dir = TempDir::new("sequence");
        for name in ["crash-1-7-9.log", "crash-1-7-10.log", "crash-1-70-99.log", "crash-2-7-30.log"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        assert_eq!(next_crash_seq(&dir.0, 1, 7), 11);
        assert_eq!(next_crash_seq(&dir.0, 3, 7), 0);
    }

    #[test]
    fn crash_log_write_redacts_and_rotates() {
        let dir = TempDir::new("rotate");
        let home = r"C:\Users\Tester\era";
        let path = write_crash_log(&dir.0, &format!("command load_game {home}"), "panicked: Bearer tok123 sk-abcdefghijkl", &["APIKEY-777"]).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("crash-") && name.ends_with(".log"), "{name}");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(env!("CARGO_PKG_VERSION")) && text.contains(std::env::consts::OS) && text.contains(std::env::consts::ARCH));
        assert!(text.contains("<USER_HOME>") && !text.contains("Tester"), "{text}");
        assert!(!text.contains("tok123") && !text.contains("sk-abcdefghijkl"), "{text}");

        // Unrelated files survive rotation.
        fs::write(dir.0.join("logs/other.txt"), "keep").unwrap();
        for i in 0..(MAX_CRASH_LOGS + 7) {
            write_crash_log(&dir.0, &format!("ctx {i}"), "msg", &[]).unwrap();
        }
        let logs = crash_logs(&dir.0.join("logs"));
        assert_eq!(logs.len(), MAX_CRASH_LOGS);
        assert!(dir.0.join("logs/other.txt").exists());
        let excerpt = latest_crash_log_excerpt(&dir.0, 10_000).unwrap();
        assert!(excerpt.contains(&format!("ctx {}", MAX_CRASH_LOGS + 6)), "{excerpt}");
        let short = latest_crash_log_excerpt(&dir.0, 10).unwrap();
        assert_eq!(short.chars().count(), 11);
    }

    #[test]
    fn excerpt_without_logs_is_none() {
        let dir = TempDir::new("none");
        assert!(latest_crash_log_excerpt(&dir.0, 100).is_none());
    }

    #[test]
    fn report_never_leaks_secrets() {
        let warnings = vec![
            r"[Warn] C:\Users\Alice\MyEra\ERB\A.ERB:3: undefined".to_owned(),
            "[Warn] /home/alice/era/erb/b.erb:1: key sk-live-0123456789abcdef".to_owned(),
        ];
        let input = DiagnosticReportInput {
            version: "0.1.9",
            os: "windows",
            arch: "x86_64",
            loaded: true,
            title: "My\nGame",
            epoch: 12,
            warning_count: 40,
            recent_warnings: &warnings,
            last_error: Some(r"failed reading E:\Private\Era\save00.sav with key MYKEY-1"),
            llm_enabled: true,
            llm_endpoint_host: Some("https://admin:hunter2@api.example.com/v1/chat?token=abc"),
            latest_crash_excerpt: Some("panic: Bearer zzz.yyy\ncontext: /Users/alice/x"),
            secrets: &[r"E:\Private\Era", "MYKEY-1"],
        };
        let report = build_diagnostic_report(&input);
        for leak in ["Alice", "alice", "Private", "MYKEY-1", "hunter2", "admin", "token=abc", "zzz.yyy", "sk-live", "/v1/chat"] {
            assert!(!report.contains(leak), "leaked {leak:?}:\n{report}");
        }
        for expected in ["version: 0.1.9", "os: windows / x86_64", "title: My Game", "session epoch: 12", "warnings: 40",
            "llm: enabled (https://api.example.com)", "  | panic: Bearer <REDACTED>", "last error: failed reading <REDACTED>\\save00.sav"] {
            assert!(report.contains(expected), "missing {expected:?}:\n{report}");
        }

        let summary = crate::session::AppSession::new().diagnostic_summary();
        let report = build_diagnostic_report(&DiagnosticReportInput::from_summary(&summary, &[]));
        assert!(report.contains("game loaded: no") && report.contains("llm: disabled") && report.contains("latest crash log: none"), "{report}");
    }

    #[test]
    fn redacts_secrets_straddling_truncation_and_home_with_spaces() {
        let dir = TempDir::new("truncate-redact");
        let long_prefix = "a".repeat(MAX_PANIC_MESSAGE_CHARS - 4);
        let spanning_secret = "SECRET-TOKEN-SPANNING-BOUNDARY";
        let panic_raw = format!("{long_prefix}{spanning_secret} tail");
        let path = write_crash_log(&dir.0, "panic-test", &panic_raw, &[spanning_secret]).unwrap();
        let written = fs::read_to_string(path).unwrap();
        assert!(!written.contains("SECRET-TOKEN") && !written.contains("SPANNING"), "{written}");

        let warn_prefix = "w".repeat(DIAG_REPORT_LINE_MAX_CHARS - 3);
        let warn_secret = "KEY-ACROSS-REPORT-300-BOUNDARY";
        let warnings = vec![format!("{warn_prefix}{warn_secret}")];
        let err_msg = format!("{warn_prefix}{warn_secret}");
        let input = DiagnosticReportInput {
            version: "0.1.9",
            os: "windows",
            arch: "x86_64",
            loaded: true,
            title: "Test",
            epoch: 1,
            warning_count: 1,
            recent_warnings: &warnings,
            last_error: Some(&err_msg),
            llm_enabled: false,
            llm_endpoint_host: None,
            latest_crash_excerpt: None,
            secrets: &[warn_secret],
        };
        let report = build_diagnostic_report(&input);
        assert!(!report.contains("KEY-ACROSS") && !report.contains("BOUNDARY"), "{report}");

        let spaced_home = redact_home_prefix(r"failed at C:\Users\Jane Doe\MyEra\save00.sav", r"C:\Users\Jane Doe");
        assert_eq!(spaced_home, r"failed at <USER_HOME>\MyEra\save00.sav");
        assert_eq!(redact_home_prefix("/home/Jane Doe/era/a.erb", "/home/Jane Doe"), "<USER_HOME>/era/a.erb");

        // Explicit secret nested inside user home must become <REDACTED> as a whole, not leak its suffix.
        let win_nested = redact_diagnostic_text_with_home(
            r"missing C:\Users\Jane Doe\SecretGame\csv while log is C:\Users\Jane Doe\logs\app.log",
            &[r"C:\Users\Jane Doe\SecretGame"],
            Some(r"C:\Users\Jane Doe"),
        );
        assert_eq!(win_nested, r"missing <REDACTED>\csv while log is <USER_HOME>\logs\app.log");

        let unix_nested = redact_diagnostic_text_with_home(
            "csv folder not found: /home/runner/work/emuera-rs/target/missing/csv",
            &["/home/runner/work/emuera-rs/target/missing"],
            Some("/home/runner"),
        );
        assert_eq!(unix_nested, "csv folder not found: <REDACTED>/csv");
    }
}
