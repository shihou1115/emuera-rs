//! v0.1.8 Track B: direct application of verified diagnostic patches, undo and history
//! (`docs/V0_1_8_CONTRACTS.md` §1).
//!
//! Every write goes through [`resolve_writable`]. Files are only ever replaced through a sibling temp
//! file + rename, after the raw bytes were backed up under `<app_data>/patch_backups/<game_key>/`.

// `IpcError` is the contract envelope (docs/V0_1_8_CONTRACTS.md §0); its size is fixed by that contract.
#![allow(clippy::result_large_err)]

use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::{Mutex, RwLock, atomic::{AtomicU64, Ordering}},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use emuera_core::UseLanguage;
use encoding_rs::{Encoding, UTF_8};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};

use crate::commands::SessionHost;
use crate::diag_patch::{self, EditStatus, PatchEdit, VerifiedEdit};
use crate::session::AppSession;
use crate::ui_error::IpcError;

/// Longest accepted game-relative path, in bytes.
pub const MAX_PATH_BYTES: usize = 1024;
/// Largest file a patch may touch.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Most edits in one request.
pub const MAX_EDITS: usize = 64;
/// History retention per game.
pub const MAX_HISTORY_ENTRIES: usize = 200;
pub const MAX_BACKUP_BYTES: u64 = 64 * 1024 * 1024;
/// `history.json` / `manifest.json` larger than this are treated as corrupt.
pub const MAX_JOURNAL_BYTES: u64 = 1024 * 1024;
const MAX_LABEL_CHARS: usize = 200;
const DEFAULT_HISTORY_LIMIT: u32 = 50;
const MAX_HISTORY_LIMIT: u32 = 500;
const RENAME_RETRIES: usize = 3;
const RENAME_RETRY_DELAY: Duration = Duration::from_millis(50);
const JOURNAL_VERSION: u32 = 1;
const TEMP_MARKER: &str = ".emuera-patch-";

// ------------------------------------------------------------------------------------------------
// IPC types (§1.2)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchOrigin { LlmExplanation, QuickFix, Manual }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchPreviewRequest {
    pub epoch: u64,
    pub origin: PatchOrigin,
    /// A `QuickFixEdit { file, line, original, replacement }` is sent as
    /// `PatchEdit { file, line_start: line, line_end: line + original.lines().count() - 1, original, replacement }`.
    pub edits: Vec<PatchEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchFileBase {
    /// Normalized game-relative path.
    pub file: String,
    /// Lowercase hex SHA-256 of the file's raw bytes at preview time.
    pub sha256: String,
    pub encoding: SourceEncoding,
    pub line_ending: LineEnding,
    pub has_final_newline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchPreview {
    pub epoch: u64,
    pub verified_edits: Vec<VerifiedEdit>,
    /// `diag_patch::unified_diff` of the applicable edits.
    pub unified_diff: String,
    /// One per distinct file among the applicable edits.
    pub bases: Vec<PatchFileBase>,
    /// True when at least one edit is `Matched`/`Relocated`, no two applicable edits overlap,
    /// and every file passed the encoding checks in §1.5.
    pub applicable: bool,
    /// Edits dropped because they overlap an earlier edit in the same file (indices into `edits`).
    pub overlapping: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPatchRequest {
    pub epoch: u64,
    pub origin: PatchOrigin,
    pub edits: Vec<PatchEdit>,
    /// `PatchPreview::bases` as returned. Every file touched by an applicable edit must appear.
    pub bases: Vec<PatchFileBase>,
    /// Free text shown in history (diagnostic message, ≤ 200 chars, truncated by the backend).
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceEncoding {
    Utf8,
    Utf8Bom,
    /// The `UseLanguage` code page (`emuera_core::encoding::default_encoding`).
    Legacy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineEnding { Crlf, Lf, Mixed }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchFileResult {
    pub file: String,
    pub encoding: SourceEncoding,
    /// `encoding_rs::Encoding::name()`, e.g. "Shift_JIS", "UTF-8".
    pub codepage: String,
    pub line_ending: LineEnding,
    pub before_sha256: String,
    pub after_sha256: String,
    /// Applied edits with their final positions (`status` is `Matched` or `Relocated`).
    pub edits: Vec<VerifiedEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyPatchResult {
    pub entry: PatchHistoryEntry,
    pub files: Vec<PatchFileResult>,
    /// Always true after a successful write: the loaded program no longer matches the files.
    pub reload_recommended: bool,
    /// `Differential` when every touched file is `.ERB`, otherwise `Full`.
    pub suggested_reload_mode: crate::erb_reload::ReloadErbMode,
    /// `AppSession::source_revision` after the write.
    pub source_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoPatchRequest {
    pub epoch: u64,
    /// `None` = undo the newest entry whose state is `Applied` for the current game.
    #[serde(default)]
    pub entry_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoPatchResult {
    pub entry: PatchHistoryEntry,
    pub reload_recommended: bool,
    pub suggested_reload_mode: crate::erb_reload::ReloadErbMode,
    pub source_revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchEntryState {
    /// Journal written, files not yet all renamed (only visible after a crash).
    Pending,
    Applied,
    Undone,
    /// A file changed after apply, so undo was refused.
    Conflicted,
    /// Rolled back because a later file in the same request failed to write.
    RolledBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchHistoryFile {
    pub file: String,
    pub before_sha256: String,
    pub after_sha256: String,
    pub encoding: SourceEncoding,
    pub line_ending: LineEnding,
    /// Number of edits applied to this file.
    pub edit_count: u32,
    /// First edited line (1-based, post-relocation).
    pub first_line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchHistoryEntry {
    /// `"{unix_ms:013}-{seq:04x}"`. Sortable, unique per game, and `[0-9a-f-]` only.
    pub id: String,
    pub created_unix_ms: u64,
    #[serde(default)]
    pub undone_unix_ms: Option<u64>,
    pub origin: PatchOrigin,
    pub label: String,
    pub state: PatchEntryState,
    pub files: Vec<PatchHistoryFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchHistory {
    /// `sidecar::game_key(game_dir)`.
    pub game_key: String,
    /// Newest first.
    pub entries: Vec<PatchHistoryEntry>,
    /// The entry `undo_diagnostic_patch { entry_id: None }` would undo.
    pub undo_target: Option<String>,
}

// ------------------------------------------------------------------------------------------------
// Errors

fn patch_error(code: &str, params: Vec<String>, fallback_ja: impl Into<String>) -> IpcError {
    IpcError::new(code, params, fallback_ja)
}

fn io_error(file: Option<&str>, error: &io::Error) -> IpcError {
    let mut out = patch_error("patch.io", vec![file.unwrap_or_default().to_owned(), error.to_string()],
        format!("ファイルの書き込みに失敗しました: {error}")).retryable();
    out.file = file.map(str::to_owned);
    out
}

fn no_game() -> IpcError {
    patch_error("patch.no_game", Vec::new(), "ゲームが読み込まれていません")
}

fn epoch_mismatch(prefix: &str) -> IpcError {
    IpcError::new(format!("{prefix}.epoch_mismatch"), Vec::new(),
        "ゲームが再読込または切り替えられたため、この操作は無効です")
}

// ------------------------------------------------------------------------------------------------
// Path resolution (§1.3)

/// Which rule set [`resolve_source_path`] applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveMode {
    /// All rules 1–10 (`patch.*` codes).
    Write,
    /// Rules 1–6 plus the read extension allow-list (`editor.*` codes), for `open_source_location`.
    Read,
}

impl ResolveMode {
    fn prefix(self) -> &'static str {
        match self { Self::Write => "patch", Self::Read => "editor" }
    }
}

/// A resolved source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    /// Canonical absolute path.
    pub path: PathBuf,
    /// Normalized `/`-separated path relative to the canonical game directory.
    pub relative: String,
}

const WRITE_EXTENSIONS: &[&str] = &["erb", "erh", "csv"];
const READ_EXTENSIONS: &[&str] = &["erb", "erh", "csv", "txt", "json", "config"];

/// The only function that produces a path opened for writing (§1.3 rules 1–10).
pub fn resolve_writable(game_dir: &Path, save_dir: Option<&Path>, relative: &str) -> Result<PathBuf, IpcError> {
    resolve_source_path(game_dir, save_dir, relative, ResolveMode::Write).map(|resolved| resolved.path)
}

fn is_reserved_stem(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or(component).trim_end_matches([' ', '.']).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4 && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

/// Splits and validates `relative` (rules 1–3). Returns the normal components.
fn validated_components(relative: &str, prefix: &str) -> Result<Vec<String>, IpcError> {
    let rejected = |reason: &str| IpcError::new(format!("{prefix}.path_rejected"), vec![relative.to_owned(), reason.to_owned()],
        format!("このパスは使用できません（{reason}）: {relative}")).with_file(relative.to_owned());
    let trimmed = relative.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PATH_BYTES {
        return Err(rejected("空または長すぎるパス"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(rejected("制御文字"));
    }
    let path = Path::new(trimmed);
    let bytes = trimmed.as_bytes();
    let drive = bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic();
    if path.is_absolute() || path.has_root() || trimmed.starts_with(['/', '\\']) || drive
        || path.components().any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return Err(rejected("絶対パス"));
    }
    let mut out = Vec::new();
    for part in trimmed.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return Err(rejected("相対指定 . / .. または空の要素"));
        }
        if part.contains(':') {
            return Err(rejected("代替データストリーム"));
        }
        if is_reserved_stem(part) {
            return Err(rejected("予約済みのデバイス名"));
        }
        out.push(part.to_owned());
    }
    Ok(out)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool { false }

/// Resolves a game-relative source path with the §1.3 rules for `mode`.
pub fn resolve_source_path(
    game_dir: &Path, save_dir: Option<&Path>, relative: &str, mode: ResolveMode,
) -> Result<ResolvedSource, IpcError> {
    let prefix = mode.prefix();
    let code = |name: &str| format!("{prefix}.{name}");
    let parts = validated_components(relative, prefix)?;
    let shown = parts.join("/");
    let not_found = || IpcError::new(code("not_found"), vec![shown.clone()], format!("ファイルが見つかりません: {shown}"))
        .with_file(shown.clone());
    let root = game_dir.canonicalize().map_err(|_| not_found())?;
    // Rule 4: same lookup order as `AppSession::read_game_source_file`.
    let rel: PathBuf = parts.iter().collect();
    let candidate = ["", "erb", "csv"].iter().find_map(|subdir| {
        let base = if subdir.is_empty() { root.clone() } else { emuera_core::ci_join(&root, subdir) };
        let path = emuera_core::ci_path(&base, &rel);
        fs::symlink_metadata(&path).is_ok().then_some(path)
    }).ok_or_else(not_found)?;
    let canonical = candidate.canonicalize().map_err(|_| not_found())?;
    let Ok(inside) = canonical.strip_prefix(&root) else {
        return Err(IpcError::new(code("out_of_tree"), vec![shown.clone()],
            format!("ゲームフォルダの外を指しています: {shown}")).with_file(shown.clone()));
    };
    let relative_out = inside.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
    // Rule 5: no symlink / reparse point anywhere between the root and the file.
    if let Ok(below_root) = candidate.strip_prefix(&root) {
        let mut current = root.clone();
        for component in below_root.components() {
            current.push(component);
            let metadata = fs::symlink_metadata(&current).map_err(|_| not_found())?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err(IpcError::new(code("symlink_rejected"), vec![shown.clone()],
                    format!("シンボリックリンクを含むパスは使用できません: {shown}")).with_file(relative_out.clone()));
            }
        }
    }
    // Rule 6.
    let metadata = fs::metadata(&canonical).map_err(|_| not_found())?;
    if !metadata.is_file() {
        return Err(not_found());
    }
    let extension = canonical.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
    match mode {
        ResolveMode::Read => {
            if !READ_EXTENSIONS.contains(&extension.as_str()) {
                return Err(IpcError::new(code("path_rejected"), vec![relative_out.clone(), extension],
                    format!("この種類のファイルは開けません: {relative_out}")).with_file(relative_out));
            }
        }
        ResolveMode::Write => {
            // Rule 7.
            if !WRITE_EXTENSIONS.contains(&extension.as_str()) {
                return Err(patch_error("patch.extension_rejected", vec![relative_out.clone(), extension],
                    format!("ERB / ERH / CSV 以外のファイルは書き換えられません: {relative_out}")).with_file(relative_out));
            }
            // Rule 8.
            let in_game_sav = inside.components().next()
                .is_some_and(|first| first.as_os_str().to_string_lossy().eq_ignore_ascii_case("sav"));
            let in_save_dir = save_dir.and_then(|dir| dir.canonicalize().ok()).is_some_and(|dir| canonical.starts_with(dir));
            if in_game_sav || in_save_dir {
                return Err(patch_error("patch.save_dir_rejected", vec![relative_out.clone()],
                    format!("セーブデータのフォルダ内のファイルは書き換えられません: {relative_out}")).with_file(relative_out));
            }
            // Rule 9.
            if metadata.permissions().readonly() {
                return Err(patch_error("patch.read_only", vec![relative_out.clone()],
                    format!("読み取り専用のファイルは書き換えられません: {relative_out}")).with_file(relative_out));
            }
            // Rule 10.
            if metadata.len() > MAX_FILE_BYTES {
                return Err(patch_error("patch.too_large", vec![relative_out.clone()],
                    format!("16 MiB を超えるファイルは書き換えられません: {relative_out}")).with_file(relative_out));
            }
        }
    }
    Ok(ResolvedSource { path: canonical, relative: relative_out })
}

// ------------------------------------------------------------------------------------------------
// Encoding and line endings (§1.5)

/// A decoded source file and its byte-level format.
#[derive(Debug, Clone)]
pub struct DecodedSource {
    pub encoding: SourceEncoding,
    pub codepage: &'static Encoding,
    /// Pure ASCII (reported as `Utf8`).
    pub ascii_only: bool,
    /// Text without the BOM.
    pub text: String,
    pub line_ending: LineEnding,
    pub has_final_newline: bool,
}

/// Encodes `text` without replacement characters; the first unmappable character is returned as the error.
pub fn encode_strict(text: &str, encoding: &'static Encoding) -> Result<Vec<u8>, char> {
    if encoding == UTF_8 {
        return Ok(text.as_bytes().to_vec());
    }
    let mut encoder = encoding.new_encoder();
    let mut out = Vec::with_capacity(text.len());
    let mut buf = [0u8; 1024];
    let mut src = text;
    loop {
        let (result, read, written) = encoder.encode_from_utf8_without_replacement(src, &mut buf, true);
        out.extend_from_slice(&buf[..written]);
        src = &src[read..];
        match result {
            encoding_rs::EncoderResult::InputEmpty => return Ok(out),
            encoding_rs::EncoderResult::OutputFull => {}
            encoding_rs::EncoderResult::Unmappable(ch) => return Err(ch),
        }
    }
}

fn roundtrip_failed() -> IpcError {
    patch_error("patch.encoding_roundtrip_failed", Vec::new(),
        "ファイルの文字コードを正しく読み書きできないため、書き換えられません")
}

fn line_format(body: &[u8]) -> (LineEnding, bool, bool) {
    let (mut crlf, mut lf) = (0usize, 0usize);
    for (i, &byte) in body.iter().enumerate() {
        if byte == b'\n' {
            if i > 0 && body[i - 1] == b'\r' { crlf += 1 } else { lf += 1 }
        }
    }
    let ending = match (crlf, lf) {
        (0, 0) => LineEnding::Crlf,
        (_, 0) => LineEnding::Crlf,
        (0, _) => LineEnding::Lf,
        _ => LineEnding::Mixed,
    };
    (ending, body.last() == Some(&b'\n'), crlf >= lf)
}

/// Detects the encoding as `emuera_core::decode_era_bytes` does and checks the byte round trip.
pub fn decode_source(bytes: &[u8], language: UseLanguage) -> Result<DecodedSource, IpcError> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) || bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return Err(patch_error("patch.unsupported_encoding", Vec::new(), "UTF-16 / UTF-32 のファイルは書き換えられません"));
    }
    let (encoding, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (SourceEncoding::Utf8Bom, rest),
        None => (SourceEncoding::Utf8, bytes),
    };
    let (line_ending, has_final_newline, _) = line_format(body);
    let ascii_only = body.is_ascii();
    if encoding == SourceEncoding::Utf8Bom {
        let text = std::str::from_utf8(body).map_err(|_| roundtrip_failed())?;
        return Ok(DecodedSource { encoding, codepage: UTF_8, ascii_only, text: text.to_owned(), line_ending, has_final_newline });
    }
    if let Ok(text) = std::str::from_utf8(body)
        && (ascii_only || !text.chars().any(|ch| ('\u{0080}'..='\u{009F}').contains(&ch)))
    {
        return Ok(DecodedSource { encoding, codepage: UTF_8, ascii_only, text: text.to_owned(), line_ending, has_final_newline });
    }
    let codepage = emuera_core::encoding::default_encoding(language);
    let text = codepage.decode_without_bom_handling_and_without_replacement(body).ok_or_else(roundtrip_failed)?.into_owned();
    if encode_strict(&text, codepage).ok().as_deref() != Some(body) {
        return Err(roundtrip_failed());
    }
    Ok(DecodedSource { encoding: SourceEncoding::Legacy, codepage, ascii_only, text, line_ending, has_final_newline })
}

/// Byte span of one line: `start..content_end` is the text, `content_end..end` the terminator.
#[derive(Debug, Clone, Copy)]
struct LineSpan { start: usize, content_end: usize, end: usize }

fn line_spans(body: &[u8]) -> Vec<LineSpan> {
    let mut spans = Vec::new();
    let mut start = 0;
    for (i, &byte) in body.iter().enumerate() {
        if byte == b'\n' {
            let content_end = if i > start && body[i - 1] == b'\r' { i - 1 } else { i };
            spans.push(LineSpan { start, content_end, end: i + 1 });
            start = i + 1;
        }
    }
    if start < body.len() {
        spans.push(LineSpan { start, content_end: body.len(), end: body.len() });
    }
    spans
}

/// The patched bytes of one file.
#[derive(Debug, Clone)]
pub struct PatchedFile {
    pub bytes: Vec<u8>,
    /// Encoding written (a pure-ASCII file that gained non-ASCII text becomes `Legacy`).
    pub encoding: SourceEncoding,
    pub codepage: &'static Encoding,
    pub line_ending: LineEnding,
    pub has_final_newline: bool,
}

fn unencodable(ch: char) -> IpcError {
    patch_error("patch.unencodable", vec![ch.to_string()],
        format!("ファイルの文字コードで表せない文字が含まれています: {ch}"))
}

/// Applies `edits` (applicable, sorted by line, non-overlapping) to the raw `bytes`. Untouched lines,
/// the BOM and every terminator outside the replaced spans are copied byte for byte.
pub fn encode_patched(bytes: &[u8], language: UseLanguage, edits: &[VerifiedEdit]) -> Result<PatchedFile, IpcError> {
    let decoded = decode_source(bytes, language)?;
    let adds_non_ascii = edits.iter().any(|edit| !edit.replacement.is_ascii());
    let (encoding, codepage) = if decoded.encoding == SourceEncoding::Utf8 && decoded.ascii_only && adds_non_ascii {
        // No `UseLanguage` prefers UTF-8, so the game keeps decoding the file with its code page.
        (SourceEncoding::Legacy, emuera_core::encoding::default_encoding(language))
    } else {
        (decoded.encoding, decoded.codepage)
    };
    let bom_len = if decoded.encoding == SourceEncoding::Utf8Bom { 3 } else { 0 };
    let body = &bytes[bom_len..];
    let spans = line_spans(body);
    let (_, _, crlf_dominant) = line_format(body);
    let dominant: &[u8] = if crlf_dominant { b"\r\n" } else { b"\n" };
    let mut out = bytes[..bom_len].to_vec();
    out.reserve(body.len() + 256);
    let mut cursor = 0usize;
    let mut previous_end = 0usize;
    for edit in edits {
        let (first, last) = (edit.line_start.wrapping_sub(1), edit.line_end.wrapping_sub(1));
        if edit.line_start == 0 || last < first || last >= spans.len() || first < previous_end {
            return Err(IpcError::from(format!("invalid edit range {}-{}", edit.line_start, edit.line_end)));
        }
        if cursor < first {
            out.extend_from_slice(&body[spans[cursor].start..spans[first].start]);
        }
        let first_term = &body[spans[first].content_end..spans[first].end];
        let last_term = &body[spans[last].content_end..spans[last].end];
        let inner_term = if first_term.is_empty() { dominant } else { first_term };
        let lines: Vec<&str> = edit.replacement.lines().collect();
        for (k, line) in lines.iter().enumerate() {
            out.extend_from_slice(&encode_strict(line, codepage).map_err(unencodable)?);
            if k + 1 < lines.len() || !last_term.is_empty() {
                out.extend_from_slice(inner_term);
            }
        }
        cursor = last + 1;
        previous_end = last + 1;
    }
    if cursor < spans.len() {
        out.extend_from_slice(&body[spans[cursor].start..]);
    }
    let (line_ending, has_final_newline, _) = line_format(&out[bom_len..]);
    let patched = PatchedFile { bytes: out, encoding, codepage, line_ending, has_final_newline };
    check_landed(&patched, language, edits)?;
    Ok(patched)
}

/// Decodes the result again and checks that every non-blank replacement sits where it should.
fn check_landed(patched: &PatchedFile, language: UseLanguage, edits: &[VerifiedEdit]) -> Result<(), IpcError> {
    let text = decode_source(&patched.bytes, language)?.text;
    let mut delta: isize = 0;
    let mut expected = Vec::new();
    for edit in edits {
        let new_len = edit.replacement.lines().count();
        let start = (edit.line_start as isize + delta) as usize;
        if !edit.replacement.trim().is_empty() {
            expected.push(PatchEdit {
                file: edit.file.clone(), line_start: start, line_end: start + new_len.max(1) - 1,
                original: edit.replacement.clone(), replacement: String::new(),
            });
        }
        delta += new_len as isize - (edit.line_end - edit.line_start + 1) as isize;
    }
    let landed = diag_patch::verify_edits(&expected, |file| Some((file.to_owned(), text.clone())));
    let ok = landed.iter().zip(&expected).all(|(v, e)| v.status == EditStatus::Matched && v.line_start == e.line_start);
    debug_assert!(ok, "patch did not land where expected");
    if ok { Ok(()) } else { Err(IpcError::from("patch landed at an unexpected position".to_owned())) }
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default()
}

fn suggested_mode<'a>(files: impl IntoIterator<Item = &'a str>) -> crate::erb_reload::ReloadErbMode {
    let all_erb = files.into_iter().all(|file| Path::new(file).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("erb")));
    if all_erb { crate::erb_reload::ReloadErbMode::Differential } else { crate::erb_reload::ReloadErbMode::Full }
}

fn normalize_file(file: &str) -> String {
    file.trim().replace('\\', "/")
}

// ------------------------------------------------------------------------------------------------
// Storage (§1.6)

/// `<app_data>/patch_backups`. `fail_rename_at` is a test hook: the apply rename of that file index fails.
#[derive(Debug, Clone)]
pub struct PatchStore {
    root: PathBuf,
    #[doc(hidden)]
    pub fail_rename_at: Option<usize>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PatchJournal {
    version: u32,
    game_dir: String,
    entries: Vec<PatchHistoryEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PatchManifest {
    entry: PatchHistoryEntry,
    /// Absolute canonical path of each file at apply time.
    paths: Vec<String>,
}

/// Outcome of [`PatchStore::recover_pending`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub applied: usize,
    pub removed: usize,
    pub conflicted: usize,
    pub temps_removed: usize,
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(dir)?;
    let (temp, mut file) = loop {
        let temp = dir.join(format!("{name}-{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn read_bounded(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.len() > MAX_JOURNAL_BYTES => Ok(None),
        Ok(_) => fs::read(path).map(Some),
        Err(error) => Err(error),
    }
}

impl PatchStore {
    pub fn new(app_data_dir: &Path) -> Self {
        Self { root: app_data_dir.join("patch_backups"), fail_rename_at: None }
    }

    /// `<root>/<game_key>`.
    pub fn game_root(&self, game_dir: &Path) -> PathBuf {
        self.root.join(crate::sidecar::game_key(game_dir))
    }

    fn load_journal(&self, game_dir: &Path) -> PatchJournal {
        let dir = self.game_root(game_dir);
        let path = dir.join("history.json");
        let fresh = || PatchJournal { version: JOURNAL_VERSION, game_dir: game_dir.to_string_lossy().into_owned(), entries: Vec::new() };
        match read_bounded(&path) {
            Ok(Some(bytes)) => match serde_json::from_slice::<PatchJournal>(&bytes) {
                Ok(journal) if journal.version == JOURNAL_VERSION => journal,
                _ => {
                    let _ = fs::rename(&path, dir.join(format!("history.json.corrupt-{}", unix_ms())));
                    fresh()
                }
            },
            Ok(None) => {
                let _ = fs::rename(&path, dir.join(format!("history.json.corrupt-{}", unix_ms())));
                fresh()
            }
            Err(_) => fresh(),
        }
    }

    fn save_journal(&self, game_dir: &Path, journal: &PatchJournal) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(journal)?;
        write_atomic(&self.game_root(game_dir), "history.json", &bytes)
    }

    fn read_manifest(&self, game_dir: &Path, id: &str) -> Option<PatchManifest> {
        let bytes = read_bounded(&self.game_root(game_dir).join(id).join("manifest.json")).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    fn entry_backup_bytes(&self, game_dir: &Path, entry: &PatchHistoryEntry) -> u64 {
        let dir = self.game_root(game_dir).join(&entry.id);
        (0..entry.files.len()).filter_map(|i| fs::metadata(dir.join(format!("{i}.orig"))).ok()).map(|m| m.len()).sum()
    }

    /// Crash recovery for `Pending` entries (§1.6).
    pub fn recover_pending(&self, game_dir: &Path) -> io::Result<RecoveryReport> {
        let mut report = RecoveryReport::default();
        if !self.game_root(game_dir).join("history.json").exists() {
            return Ok(report);
        }
        let mut journal = self.load_journal(game_dir);
        if !journal.entries.iter().any(|entry| entry.state == PatchEntryState::Pending) {
            return Ok(report);
        }
        let root = game_dir.canonicalize().ok();
        let mut removed = Vec::new();
        for entry in journal.entries.iter_mut().filter(|entry| entry.state == PatchEntryState::Pending) {
            let Some(manifest) = self.read_manifest(game_dir, &entry.id) else {
                entry.state = PatchEntryState::Conflicted;
                report.conflicted += 1;
                continue;
            };
            let hashes: Vec<Option<String>> = manifest.paths.iter().map(|path| fs::read(path).ok().map(|b| sha256_hex(&b))).collect();
            let all = |pick: fn(&PatchHistoryFile) -> &String| entry.files.len() == hashes.len()
                && entry.files.iter().zip(&hashes).all(|(file, hash)| hash.as_ref() == Some(pick(file)));
            if all(|file| &file.after_sha256) {
                entry.state = PatchEntryState::Applied;
                report.applied += 1;
            } else if all(|file| &file.before_sha256) {
                removed.push(entry.id.clone());
                report.removed += 1;
            } else {
                entry.state = PatchEntryState::Conflicted;
                report.conflicted += 1;
            }
            for path in &manifest.paths {
                let path = Path::new(path);
                let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { continue };
                if root.as_ref().is_none_or(|root| !dir.starts_with(root)) {
                    continue;
                }
                let prefix = format!(".{name}{TEMP_MARKER}");
                let Ok(entries) = fs::read_dir(dir) else { continue };
                for item in entries.flatten() {
                    let file_name = item.file_name();
                    let Some(file_name) = file_name.to_str() else { continue };
                    if file_name.starts_with(&prefix) && file_name.ends_with(".tmp") && fs::remove_file(item.path()).is_ok() {
                        report.temps_removed += 1;
                    }
                }
            }
        }
        for id in &removed {
            let _ = fs::remove_dir_all(self.game_root(game_dir).join(id));
        }
        journal.entries.retain(|entry| !removed.contains(&entry.id));
        self.save_journal(game_dir, &journal)?;
        Ok(report)
    }

    /// Drops the oldest finished entries, then the oldest applied ones, beyond 200 entries / 64 MiB.
    fn prune(&self, game_dir: &Path, journal: &mut PatchJournal, keep: &str) {
        let sizes: HashMap<String, u64> = journal.entries.iter().map(|e| (e.id.clone(), self.entry_backup_bytes(game_dir, e))).collect();
        let mut total: u64 = sizes.values().sum();
        let mut count = journal.entries.len();
        if count <= MAX_HISTORY_ENTRIES && total <= MAX_BACKUP_BYTES {
            return;
        }
        let mut order: Vec<&PatchHistoryEntry> = journal.entries.iter()
            .filter(|e| e.id != keep && e.state != PatchEntryState::Pending).collect();
        order.sort_by_key(|e| (e.state == PatchEntryState::Applied, e.id.clone()));
        let mut drop_ids = HashSet::new();
        for entry in order {
            if count <= MAX_HISTORY_ENTRIES && total <= MAX_BACKUP_BYTES {
                break;
            }
            drop_ids.insert(entry.id.clone());
            count -= 1;
            total -= sizes.get(&entry.id).copied().unwrap_or_default();
        }
        for id in &drop_ids {
            let _ = fs::remove_dir_all(self.game_root(game_dir).join(id));
        }
        journal.entries.retain(|e| !drop_ids.contains(&e.id));
    }
}

fn new_entry_id(store_dir: &Path, journal: &PatchJournal) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ms = unix_ms();
    loop {
        let id = format!("{ms:013}-{:04x}", SEQ.fetch_add(1, Ordering::Relaxed) & 0xffff);
        if !journal.entries.iter().any(|e| e.id == id) && !store_dir.join(&id).exists() {
            return id;
        }
    }
}

fn temp_path(target: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}{TEMP_MARKER}{}-{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)))
}

fn write_temp(target: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    loop {
        let temp = temp_path(target);
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(mut file) => {
                let result = file.write_all(bytes).and_then(|()| file.sync_all());
                drop(file);
                return match result {
                    Ok(()) => Ok(temp),
                    Err(error) => {
                        let _ = fs::remove_file(&temp);
                        Err(error)
                    }
                };
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn is_lock_error(error: &io::Error) -> bool {
    // ERROR_ACCESS_DENIED (5) / ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33).
    error.kind() == io::ErrorKind::PermissionDenied || matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn rename_with_retry(temp: &Path, target: &Path) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(temp, target) {
            Ok(()) => return Ok(()),
            Err(error) if is_lock_error(&error) && attempt < RENAME_RETRIES => {
                attempt += 1;
                std::thread::sleep(RENAME_RETRY_DELAY);
            }
            Err(error) => return Err(error),
        }
    }
}

/// Writes `bytes` to `target` via temp + rename (used for rollback and undo).
fn replace_file(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = write_temp(target, bytes)?;
    rename_with_retry(&temp, target).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

// ------------------------------------------------------------------------------------------------
// Recovery bookkeeping: `load_game` runs recovery when the app data directory is known; otherwise the
// first patch command for that game does.

static APP_DATA_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);
static RECOVERED: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// Remembers the app data directory so `load_game` can run crash recovery.
pub fn set_app_data_dir(dir: &Path) {
    if let Ok(mut slot) = APP_DATA_DIR.write()
        && slot.as_deref() != Some(dir)
    {
        *slot = Some(dir.to_owned());
    }
}

fn mark_recovered(store: &PatchStore, game_dir: &Path, recovered: bool) {
    if let Ok(mut guard) = RECOVERED.lock() {
        let set = guard.get_or_insert_with(HashSet::new);
        let key = store.game_root(game_dir);
        if recovered { set.insert(key); } else { set.remove(&key); }
    }
}

fn ensure_recovered(store: &PatchStore, game_dir: &Path) {
    let key = store.game_root(game_dir);
    let done = RECOVERED.lock().ok().is_some_and(|guard| guard.as_ref().is_some_and(|set| set.contains(&key)));
    if !done && store.recover_pending(game_dir).is_ok() {
        mark_recovered(store, game_dir, true);
    }
}

/// `load_game` hook: crash recovery for the game's patch journal (§1.6).
pub fn on_game_loaded(game_dir: &Path) {
    let Some(app_data) = APP_DATA_DIR.read().ok().and_then(|slot| slot.clone()) else { return };
    let store = PatchStore::new(&app_data);
    mark_recovered(&store, game_dir, false);
    ensure_recovered(&store, game_dir);
}

// ------------------------------------------------------------------------------------------------
// Operations

struct LoadedFile {
    resolved: ResolvedSource,
    bytes: Vec<u8>,
    decoded: Result<DecodedSource, IpcError>,
}

fn session_context(session: &AppSession, epoch: u64) -> Result<PathBuf, IpcError> {
    let game_dir = session.game_dir().ok_or_else(no_game)?.to_owned();
    if epoch != session.session_epoch() {
        return Err(epoch_mismatch("patch"));
    }
    Ok(game_dir)
}

fn check_edit_count(edits: &[PatchEdit]) -> Result<(), IpcError> {
    if edits.is_empty() || edits.len() > MAX_EDITS {
        return Err(patch_error("patch.invalid_request", vec![edits.len().to_string()],
            format!("修正の数が不正です（1〜{MAX_EDITS} 件）")));
    }
    Ok(())
}

fn load_file(session: &AppSession, game_dir: &Path, file: &str) -> Result<LoadedFile, IpcError> {
    let resolved = resolve_source_path(game_dir, session.save_dir(), file, ResolveMode::Write)?;
    let bytes = fs::read(&resolved.path).map_err(|error| io_error(Some(&resolved.relative), &error))?;
    let decoded = decode_source(&bytes, session.use_language()).map_err(|error| error.with_file(resolved.relative.clone()));
    Ok(LoadedFile { resolved, bytes, decoded })
}

fn overlaps(a: &VerifiedEdit, b: &VerifiedEdit) -> bool {
    a.file == b.file && a.line_start <= b.line_end && b.line_start <= a.line_end
}

/// Indices of applicable edits that overlap an earlier applicable edit of the same file.
fn overlapping_indices(verified: &[VerifiedEdit]) -> Vec<usize> {
    let mut kept: Vec<&VerifiedEdit> = Vec::new();
    let mut out = Vec::new();
    for (i, edit) in verified.iter().enumerate().filter(|(_, e)| e.is_applicable()) {
        if kept.iter().any(|k| overlaps(k, edit)) { out.push(i) } else { kept.push(edit) }
    }
    out
}

/// `preview_diagnostic_patch`: verify, diff and hash (no writes).
pub fn preview_patch(session: &AppSession, request: &PatchPreviewRequest) -> Result<PatchPreview, IpcError> {
    let game_dir = session_context(session, request.epoch)?;
    check_edit_count(&request.edits)?;
    let mut files: HashMap<String, Option<LoadedFile>> = HashMap::new();
    for edit in &request.edits {
        files.entry(edit.file.clone()).or_insert_with(|| load_file(session, &game_dir, &edit.file).ok());
    }
    // Looked up by the edit's path (verification) or by the normalized path (diff of verified edits).
    let read = |file: &str| {
        let loaded = match files.get(file) {
            Some(loaded) => loaded.as_ref()?,
            None => files.values().flatten().find(|f| f.resolved.relative == file)?,
        };
        Some((loaded.resolved.relative.clone(), loaded.decoded.as_ref().ok()?.text.clone()))
    };
    let verified = diag_patch::verify_edits(&request.edits, read);
    let overlapping = overlapping_indices(&verified);
    let kept: Vec<VerifiedEdit> = verified.iter().enumerate()
        .filter(|(i, e)| e.is_applicable() && !overlapping.contains(i)).map(|(_, e)| e.clone()).collect();
    let unified_diff = diag_patch::unified_diff(&kept, read);
    let by_relative: HashMap<&str, &LoadedFile> = files.values().flatten().map(|f| (f.resolved.relative.as_str(), f)).collect();
    let mut bases = Vec::new();
    let mut encodings_ok = true;
    let mut seen = Vec::new();
    for edit in &kept {
        if seen.contains(&edit.file) {
            continue;
        }
        seen.push(edit.file.clone());
        let Some(loaded) = by_relative.get(edit.file.as_str()) else { continue };
        let Ok(decoded) = &loaded.decoded else { encodings_ok = false; continue };
        let mut file_edits: Vec<VerifiedEdit> = kept.iter().filter(|e| e.file == edit.file).cloned().collect();
        file_edits.sort_by_key(|e| e.line_start);
        if encode_patched(&loaded.bytes, session.use_language(), &file_edits).is_err() {
            encodings_ok = false;
        }
        bases.push(PatchFileBase {
            file: edit.file.clone(), sha256: sha256_hex(&loaded.bytes), encoding: decoded.encoding,
            line_ending: decoded.line_ending, has_final_newline: decoded.has_final_newline,
        });
    }
    let applicable = !kept.is_empty() && overlapping.is_empty() && encodings_ok;
    Ok(PatchPreview { epoch: request.epoch, verified_edits: verified, unified_diff, bases, applicable, overlapping })
}

struct PreparedFile {
    path: PathBuf,
    relative: String,
    before: Vec<u8>,
    after: PatchedFile,
    before_sha: String,
    after_sha: String,
    edits: Vec<VerifiedEdit>,
}

fn verify_status(verified: &VerifiedEdit) -> Result<(), IpcError> {
    match verified.status {
        EditStatus::Matched | EditStatus::Relocated => Ok(()),
        EditStatus::Mismatch => Err(patch_error("patch.mismatch", vec![verified.file.clone(), verified.stated_line_start.to_string()],
            format!("修正対象の行がファイルの内容と一致しません: {}:{}", verified.file, verified.stated_line_start)).with_file(verified.file.clone())),
        EditStatus::Unreadable => Err(patch_error("patch.unreadable", vec![verified.file.clone()],
            format!("ファイルを読み込めません: {}", verified.file)).with_file(verified.file.clone())),
    }
}

fn prepare(session: &AppSession, game_dir: &Path, request: &ApplyPatchRequest) -> Result<Vec<PreparedFile>, IpcError> {
    // Group the edits by resolved file, keeping request order.
    let mut groups: Vec<(LoadedFile, Vec<&PatchEdit>)> = Vec::new();
    for edit in &request.edits {
        let resolved = resolve_source_path(game_dir, session.save_dir(), &edit.file, ResolveMode::Write)?;
        match groups.iter_mut().find(|(file, _)| file.resolved.path == resolved.path) {
            Some((_, edits)) => edits.push(edit),
            None => groups.push((load_file(session, game_dir, &edit.file)?, vec![edit])),
        }
    }
    let mut prepared = Vec::new();
    for (loaded, edits) in groups {
        let relative = loaded.resolved.relative.clone();
        let base = request.bases.iter().find(|b| normalize_file(&b.file) == relative)
            .or_else(|| request.bases.iter().find(|b| normalize_file(&b.file).eq_ignore_ascii_case(&relative)))
            .ok_or_else(|| patch_error("patch.invalid_request", vec![relative.clone()],
                format!("プレビューの基準情報がありません: {relative}")).with_file(relative.clone()))?;
        let before_sha = sha256_hex(&loaded.bytes);
        if before_sha != base.sha256 {
            return Err(patch_error("patch.stale_preview", vec![relative.clone()],
                format!("プレビュー後にファイルが変更されました。もう一度プレビューしてください: {relative}")).with_file(relative));
        }
        let decoded = loaded.decoded?;
        let owned: Vec<PatchEdit> = edits.into_iter().cloned().collect();
        let text = decoded.text.clone();
        let rel = relative.clone();
        let mut verified = diag_patch::verify_edits(&owned, move |_| Some((rel.clone(), text.clone())));
        for edit in &verified {
            verify_status(edit)?;
        }
        verified.sort_by_key(|e| e.line_start);
        if verified.windows(2).any(|pair| overlaps(&pair[0], &pair[1])) {
            return Err(patch_error("patch.overlap", vec![relative.clone()],
                format!("同じ行を書き換える修正が重複しています: {relative}")).with_file(relative));
        }
        let after = encode_patched(&loaded.bytes, session.use_language(), &verified).map_err(|e| e.with_file(relative.clone()))?;
        let after_sha = sha256_hex(&after.bytes);
        prepared.push(PreparedFile { path: loaded.resolved.path, relative, before: loaded.bytes, after, before_sha, after_sha, edits: verified });
    }
    Ok(prepared)
}

fn truncate_label(label: &str) -> String {
    label.trim().chars().take(MAX_LABEL_CHARS).collect()
}

fn set_state(store: &PatchStore, game_dir: &Path, journal: &mut PatchJournal, id: &str, state: PatchEntryState) {
    if let Some(entry) = journal.entries.iter_mut().find(|e| e.id == id) {
        entry.state = state;
    }
    let _ = store.save_journal(game_dir, journal);
}

/// Restores `files[..count]` from their pre-patch bytes.
fn restore(prepared: &[PreparedFile], count: usize) {
    for file in prepared[..count].iter().rev() {
        let _ = replace_file(&file.path, &file.before);
    }
}

/// `apply_diagnostic_patch` (§1.4–§1.6).
pub fn apply_patch(session: &mut AppSession, store: &PatchStore, request: &ApplyPatchRequest) -> Result<ApplyPatchResult, IpcError> {
    let game_dir = session_context(session, request.epoch)?;
    check_edit_count(&request.edits)?;
    ensure_recovered(store, &game_dir);
    let prepared = prepare(session, &game_dir, request)?;

    // Backups + Pending journal entry.
    let mut journal = store.load_journal(&game_dir);
    let store_dir = store.game_root(&game_dir);
    let id = new_entry_id(&store_dir, &journal);
    let entry = PatchHistoryEntry {
        id: id.clone(), created_unix_ms: unix_ms(), undone_unix_ms: None, origin: request.origin,
        label: truncate_label(&request.label), state: PatchEntryState::Pending,
        files: prepared.iter().map(|f| PatchHistoryFile {
            file: f.relative.clone(), before_sha256: f.before_sha.clone(), after_sha256: f.after_sha.clone(),
            encoding: f.after.encoding, line_ending: f.after.line_ending, edit_count: f.edits.len() as u32,
            first_line: f.edits.iter().map(|e| e.line_start).min().unwrap_or(1) as u32,
        }).collect(),
    };
    let entry_dir = store_dir.join(&id);
    let backup = (|| -> io::Result<()> {
        fs::create_dir_all(&entry_dir)?;
        for (i, file) in prepared.iter().enumerate() {
            let mut out = OpenOptions::new().write(true).create_new(true).open(entry_dir.join(format!("{i}.orig")))?;
            out.write_all(&file.before)?;
            out.sync_all()?;
        }
        let manifest = PatchManifest { entry: entry.clone(), paths: prepared.iter().map(|f| f.path.to_string_lossy().into_owned()).collect() };
        let mut out = OpenOptions::new().write(true).create_new(true).open(entry_dir.join("manifest.json"))?;
        out.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        out.sync_all()?;
        journal.entries.push(entry.clone());
        store.save_journal(&game_dir, &journal)
    })();
    if let Err(error) = backup {
        journal.entries.retain(|e| e.id != id);
        let _ = fs::remove_dir_all(&entry_dir);
        return Err(io_error(None, &error));
    }

    // Temp files next to each target.
    let mut temps: Vec<PathBuf> = Vec::new();
    for file in &prepared {
        match write_temp(&file.path, &file.after.bytes) {
            Ok(temp) => temps.push(temp),
            Err(error) => {
                for temp in &temps {
                    let _ = fs::remove_file(temp);
                }
                set_state(store, &game_dir, &mut journal, &id, PatchEntryState::RolledBack);
                return Err(io_error(Some(&file.relative), &error));
            }
        }
    }

    // Rename in order; roll back the renamed ones on failure.
    for (k, (file, temp)) in prepared.iter().zip(&temps).enumerate() {
        let failure = match fs::read(&file.path).map(|bytes| sha256_hex(&bytes)) {
            Ok(current) if current != file.before_sha => Some(patch_error("patch.concurrent_modification", vec![file.relative.clone()],
                format!("適用中にファイルが外部で変更されました: {}", file.relative)).with_file(file.relative.clone()).retryable()),
            Err(error) => Some(io_error(Some(&file.relative), &error)),
            Ok(_) => {
                let renamed = if store.fail_rename_at == Some(k) {
                    Err(io::Error::other("injected rename failure"))
                } else {
                    rename_with_retry(temp, &file.path)
                };
                renamed.err().map(|error| io_error(Some(&file.relative), &error))
            }
        };
        if let Some(error) = failure {
            for temp in &temps[k..] {
                let _ = fs::remove_file(temp);
            }
            restore(&prepared, k);
            set_state(store, &game_dir, &mut journal, &id, PatchEntryState::RolledBack);
            return Err(error);
        }
    }

    if let Some(stored) = journal.entries.iter_mut().find(|e| e.id == id) {
        stored.state = PatchEntryState::Applied;
    }
    if let Err(error) = store.save_journal(&game_dir, &journal) {
        restore(&prepared, prepared.len());
        set_state(store, &game_dir, &mut journal, &id, PatchEntryState::RolledBack);
        return Err(io_error(None, &error));
    }
    store.prune(&game_dir, &mut journal, &id);
    let _ = store.save_journal(&game_dir, &journal);
    let revision = session.note_sources_written(prepared.iter().map(|f| f.relative.clone()));
    let mut entry = entry;
    entry.state = PatchEntryState::Applied;
    Ok(ApplyPatchResult {
        suggested_reload_mode: suggested_mode(prepared.iter().map(|f| f.relative.as_str())),
        files: prepared.into_iter().map(|f| PatchFileResult {
            file: f.relative, encoding: f.after.encoding, codepage: f.after.codepage.name().to_owned(),
            line_ending: f.after.line_ending, before_sha256: f.before_sha, after_sha256: f.after_sha, edits: f.edits,
        }).collect(),
        entry, reload_recommended: true, source_revision: revision,
    })
}

fn undo_not_applicable(id: &str) -> IpcError {
    patch_error("patch.undo_not_applicable", vec![id.to_owned()], "元に戻せる適用履歴がありません")
}

/// `undo_diagnostic_patch` (§1.6).
pub fn undo_patch(session: &mut AppSession, store: &PatchStore, request: &UndoPatchRequest) -> Result<UndoPatchResult, IpcError> {
    let game_dir = session_context(session, request.epoch)?;
    ensure_recovered(store, &game_dir);
    let mut journal = store.load_journal(&game_dir);
    let target = match &request.entry_id {
        Some(id) => journal.entries.iter().find(|e| &e.id == id),
        None => journal.entries.iter().rev().find(|e| e.state == PatchEntryState::Applied),
    }.cloned();
    let Some(entry) = target else { return Err(undo_not_applicable(request.entry_id.as_deref().unwrap_or_default())) };
    if entry.state != PatchEntryState::Applied {
        return Err(undo_not_applicable(&entry.id));
    }
    let entry_dir = store.game_root(&game_dir).join(&entry.id);
    let mut files = Vec::new();
    for (i, file) in entry.files.iter().enumerate() {
        let path = resolve_writable(&game_dir, session.save_dir(), &file.file)?;
        let current = fs::read(&path).map_err(|error| io_error(Some(&file.file), &error))?;
        if sha256_hex(&current) != file.after_sha256 {
            set_state(store, &game_dir, &mut journal, &entry.id, PatchEntryState::Conflicted);
            return Err(patch_error("patch.undo_conflict", vec![file.file.clone()],
                format!("適用後にファイルが変更されたため元に戻せません: {}", file.file)).with_file(file.file.clone()));
        }
        let original = fs::read(entry_dir.join(format!("{i}.orig"))).map_err(|error| io_error(Some(&file.file), &error))?;
        files.push((path, file.file.clone(), current, original));
    }
    for (k, (path, relative, _, original)) in files.iter().enumerate() {
        if let Err(error) = replace_file(path, original) {
            for (path, _, current, _) in files[..k].iter().rev() {
                let _ = replace_file(path, current);
            }
            return Err(io_error(Some(relative), &error));
        }
    }
    let now = unix_ms();
    let mut updated = entry.clone();
    updated.state = PatchEntryState::Undone;
    updated.undone_unix_ms = Some(now);
    if let Some(stored) = journal.entries.iter_mut().find(|e| e.id == entry.id) {
        *stored = updated.clone();
    }
    if let Err(error) = store.save_journal(&game_dir, &journal) {
        for (path, _, current, _) in files.iter().rev() {
            let _ = replace_file(path, current);
        }
        return Err(io_error(None, &error));
    }
    let revision = session.note_sources_written(entry.files.iter().map(|f| f.file.clone()));
    Ok(UndoPatchResult {
        suggested_reload_mode: suggested_mode(entry.files.iter().map(|f| f.file.as_str())),
        entry: updated, reload_recommended: true, source_revision: revision,
    })
}

/// `list_patch_history`.
pub fn patch_history(session: &AppSession, store: &PatchStore, limit: Option<u32>) -> Result<PatchHistory, IpcError> {
    let game_dir = session.game_dir().ok_or_else(no_game)?.to_owned();
    ensure_recovered(store, &game_dir);
    let journal = store.load_journal(&game_dir);
    let limit = limit.unwrap_or(DEFAULT_HISTORY_LIMIT).clamp(1, MAX_HISTORY_LIMIT) as usize;
    let undo_target = journal.entries.iter().rev().find(|e| e.state == PatchEntryState::Applied).map(|e| e.id.clone());
    Ok(PatchHistory {
        game_key: crate::sidecar::game_key(&game_dir),
        entries: journal.entries.into_iter().rev().take(limit).collect(),
        undo_target,
    })
}

// ------------------------------------------------------------------------------------------------
// Tauri commands

fn app_store(app: &AppHandle) -> Result<PatchStore, IpcError> {
    let dir = app.path().app_data_dir().map_err(|error| IpcError::from(error.to_string()))?;
    set_app_data_dir(&dir);
    Ok(PatchStore::new(&dir))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn preview_diagnostic_patch(host: State<'_, SessionHost>, request: PatchPreviewRequest) -> Result<PatchPreview, IpcError> {
    host.call_await(move |session| Ok(preview_patch(session, &request))).await.map_err(IpcError::from)?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn apply_diagnostic_patch(app: AppHandle, host: State<'_, SessionHost>, request: ApplyPatchRequest) -> Result<ApplyPatchResult, IpcError> {
    let store = app_store(&app)?;
    host.call_await(move |session| Ok(apply_patch(session, &store, &request))).await.map_err(IpcError::from)?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn undo_diagnostic_patch(app: AppHandle, host: State<'_, SessionHost>, request: UndoPatchRequest) -> Result<UndoPatchResult, IpcError> {
    let store = app_store(&app)?;
    host.call_await(move |session| Ok(undo_patch(session, &store, &request))).await.map_err(IpcError::from)?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_patch_history(app: AppHandle, host: State<'_, SessionHost>, limit: Option<u32>) -> Result<PatchHistory, IpcError> {
    let store = app_store(&app)?;
    host.call_await(move |session| Ok(patch_history(session, &store, limit))).await.map_err(IpcError::from)?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(line: usize, original: &str, replacement: &str) -> VerifiedEdit {
        let n = original.lines().count().max(1);
        VerifiedEdit {
            file: "ERB/A.ERB".into(), line_start: line, line_end: line + n - 1, stated_line_start: line,
            stated_line_end: line + n - 1, original: original.into(), replacement: replacement.into(), status: EditStatus::Matched,
        }
    }

    #[test]
    fn reserved_names_and_ads_are_detected() {
        for bad in ["CON", "con.erb", "Lpt1.csv", "COM9", "aux ", "NUL.txt"] {
            assert!(is_reserved_stem(bad), "{bad}");
        }
        for ok in ["CONSOLE.ERB", "COM10.erb", "LPT0", "a.erb"] {
            assert!(!is_reserved_stem(ok), "{ok}");
        }
    }

    #[test]
    fn spans_keep_terminators() {
        let spans = line_spans(b"a\r\nb\nc");
        assert_eq!(spans.len(), 3);
        assert_eq!((spans[0].content_end, spans[0].end), (1, 3));
        assert_eq!((spans[2].start, spans[2].content_end, spans[2].end), (5, 6, 6));
    }

    #[test]
    fn replacement_in_the_middle_keeps_neighbours() {
        let bytes = b"L1\r\nL2\nL3\r\n";
        let out = encode_patched(bytes, UseLanguage::Japanese, &[edit(2, "L2", "X\nY")]).unwrap();
        assert_eq!(out.bytes, b"L1\r\nX\nY\nL3\r\n");
        assert_eq!(out.line_ending, LineEnding::Mixed);
    }
}
