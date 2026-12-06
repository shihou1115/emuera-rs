# emuera-rs v0.1.8 Wave 2/3 contracts

Status: **binding for Wave 2 and Wave 3** (roadmap: [ROADMAP_V0_1_8.md](ROADMAP_V0_1_8.md) Wave 1 item 3).
Baseline: `2f14d16` (after the Wave 1 splits of `process/`, `save_load/` and `erb_loader/`).
Performance baseline: [BENCHMARK_V0_1_7_LARGE.md](BENCHMARK_V0_1_7_LARGE.md).

This document fixes the IPC types, Tauri command names, error codes, safety invariants and
file ownership for every Wave 2/3 track. A track may add private helpers freely. It must not
change a type, command name, error code or invariant listed here without updating this document
in the same PR and getting sign-off from the owners of every track that consumes it.

Conventions:

- JSON field names are `snake_case` (every command uses `#[tauri::command(rename_all = "snake_case")]`, matching the existing commands).
- Enums serialize `#[serde(rename_all = "snake_case")]`.
- "Game-relative path" means a `/`-separated path relative to the session's resolved game directory (`AppSession::game_dir`, after `emuera_core::resolve_game_dir`). `\` is accepted on input and normalized to `/` on output.
- `epoch` is `AppSession::session_epoch`. A request carrying an `epoch` that no longer matches is rejected with `*.epoch_mismatch` and has no side effect.
- New user-visible strings are written in Japanese (the i18n key is the Japanese text, see `i18n.mjs::t`). Wave 2 tracks **do not** edit `i18n-*.mjs`; Track E adds all translations in Wave 3.

---

## 0. Shared error envelope

The existing commands return `SessionResult<T> = Result<T, String>`. They stay unchanged. **New**
commands in this document return `Result<T, IpcError>` so the frontend can branch on a stable code.

```rust
// apps/tauri/src-tauri/src/ui_error.rs (appended by Track B, see §5)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcError {
    /// Stable machine code, e.g. "patch.mismatch". Never localized.
    pub code: String,
    /// Localizable message (same shape as the existing `UiMessage`).
    pub message: UiMessage,
    /// Optional game-relative file the error is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// True when retrying the same request can succeed without user action (I/O lock, busy).
    #[serde(default)]
    pub retryable: bool,
}
impl From<String> for IpcError { /* code = "internal", fallback_ja = the string */ }
```

JSON (as received by `invoke(...).catch(e => ...)`):

```json
{ "code": "patch.mismatch", "message": { "code": "patch.mismatch", "params": ["ERB/SHOP.ERB", "120"], "fallback_ja": "…" }, "file": "ERB/SHOP.ERB", "retryable": false }
```

`IpcError::message.code` equals `IpcError::code`. All codes are listed in §6.

---

## 1. Direct patch application, undo and history (Track B)

### 1.1 Commands (`lib.rs` `generate_handler!`)

| Command | Arguments | Returns |
|---|---|---|
| `preview_diagnostic_patch` | `request: PatchPreviewRequest` | `Result<PatchPreview, IpcError>` |
| `apply_diagnostic_patch` | `request: ApplyPatchRequest` | `Result<ApplyPatchResult, IpcError>` |
| `undo_diagnostic_patch` | `request: UndoPatchRequest` | `Result<UndoPatchResult, IpcError>` |
| `list_patch_history` | `limit: Option<u32>` (default 50, max 500) | `Result<PatchHistory, IpcError>` |

`preview_diagnostic_patch` is required because `apply` needs the base hashes a preview returns.
For LLM answers, `explain_diagnostic` keeps returning `verified_edits` / `unified_diff`. The UI
calls `preview_diagnostic_patch` with the same edits when the user opens the "apply" confirmation
and gets the hashes then. That keeps `DiagnosticExplanation` (owned by `ai.rs`) unchanged.

### 1.2 Types (`apps/tauri/src-tauri/src/patch_apply.rs`, new)

```rust
use crate::diag_patch::{PatchEdit, VerifiedEdit};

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
    /// The `UseLanguage` code page (`emuera_core::encoding::default_encoding`): Shift_JIS for Japanese,
    /// GBK / Big5 / EUC-KR for the other languages. The `encoding_rs` name is in `PatchFileResult::codepage`.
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
    /// `Differential` when every touched file is `.ERB`, otherwise `Full` (see §3.3).
    pub suggested_reload_mode: crate::erb_reload::ReloadErbMode,
    /// `AppSession::source_revision` after the write (§1.7).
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
    /// Journal written, files not yet all renamed (only visible after a crash; see §1.6).
    Pending,
    Applied,
    Undone,
    /// A file changed after apply, so undo was refused. Only `Applied` entries can become this, and only at undo time.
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
```

### 1.3 Path resolution and rejection (write side)

All writes go through `patch_apply::resolve_writable(game_dir, save_dir, relative) -> Result<PathBuf, IpcError>`.
It is stricter than `AppSession::read_game_source_file` and is the only function allowed to produce a path that is opened for writing.

1. `relative` is trimmed and must be non-empty and ≤ 1024 bytes. Reject it if it contains NUL or a control character.
2. Reject absolute paths (`Path::is_absolute`, `Path::has_root`, a drive prefix such as `C:`, UNC `\\`, verbatim `\\?\`), and any component equal to `..` or `.` after splitting on `/` and `\` → `patch.path_rejected`.
3. Reject Windows-reserved stems (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, any case) and alternate-data-stream syntax (`:` in any component) → `patch.path_rejected`.
4. Resolve the same way the read side does (`""`, `erb`, `csv` subdirectories via `emuera_core::ci_join`), then `canonicalize`. The canonical path must `strip_prefix(canonicalize(game_dir))` → else `patch.out_of_tree`.
5. **Symlinks / reparse points:** take `symlink_metadata` of every component from the game root down to the file. If any is a symlink or (Windows) carries `FILE_ATTRIBUTE_REPARSE_POINT` → `patch.symlink_rejected`. Canonicalization alone is not enough, because the target could be re-pointed between the check and the rename.
6. The file must exist and be a regular file. Patches never create or delete files → `patch.not_found`.
7. Extension allow-list, case-insensitive: `erb`, `erh`, `csv`. Everything else is `patch.extension_rejected` (this excludes `.sav`, `.dat`, `.txt`, `.json`, executables and images).
8. **Save storage exclusion:** if `save_dir` is set and the canonical path is inside `canonicalize(save_dir)`, or the path is inside `<game_dir>/sav` (case-insensitive), → `patch.save_dir_rejected`. This holds even for allow-listed extensions.
9. Read-only attribute set → `patch.read_only`. The backend never clears it.
10. Size > 16 MiB → `patch.too_large`.

The same resolver is reused by undo (§1.6), by `open_source_location` (§2.4, read-only variant without rules 7–10) and by differential reload's file hashing (§3).

### 1.4 Pre-write verification

Inside one `SessionHost::call` closure (so no other session job interleaves):

1. `epoch` must equal `session_epoch` → else `patch.epoch_mismatch`.
2. For each file: read the raw bytes and compute SHA-256. If it differs from `bases[file].sha256` → `patch.stale_preview`. The UI must re-preview: the user approved a diff of bytes that no longer exist.
3. Decode and re-run `diag_patch::verify_edits` on the **freshly read** text. Every edit the client sends must come back `Matched` or `Relocated`. `Mismatch` → `patch.mismatch`, `Unreadable` → `patch.unreadable`. The request is all-or-nothing: no file is written if any edit fails.
4. Overlapping applicable edits in one file → `patch.overlap`. (`unified_diff` silently keeps the first one; apply refuses instead.)
5. Empty `edits`, or `edits.len() > 64` → `patch.invalid_request`.

### 1.5 Encoding and line-ending preservation

Byte-level rules (`patch_apply::encode_patched`):

- **Detection** follows `emuera_core::decode_era_bytes`:
  - `EF BB BF` gives `Utf8Bom`. UTF-16/UTF-32 BOMs → `patch.unsupported_encoding`.
  - Valid UTF-8 containing a byte ≥ 0x80 and no C1 chars gives `Utf8`.
  - Pure ASCII gives `Utf8`. Written ASCII bytes are identical either way; if a replacement adds non-ASCII text to a pure-ASCII file, `Legacy` is used when `config.use_language` is not UTF-8-preferring, so the game decodes it as before.
  - Anything else gives `Legacy`, using the `UseLanguage` code page.
- **Round-trip guard:** before editing, `encode(decode(bytes)) == bytes` must hold for the whole file with the detected encoding. Otherwise (invalid sequences, lossy decode) → `patch.encoding_roundtrip_failed`, and the file is not written.
- **Replacement encoding:** replacement text is encoded *without replacement characters*. `encode_era_str` writes `?` for unmappable characters, so apply must not use it. Any unmappable character → `patch.unencodable` with the char in `params`.
- **Untouched bytes stay byte-identical.** The file is split into byte line spans, each with its own terminator (`\r\n`, `\n`, or none on the last line). Only the spans `line_start..=line_end` are replaced; every other span, including the BOM, is copied verbatim.
- **Terminator of inserted lines:** each inserted line takes the terminator of the first replaced span. If that span had none (last line, no final newline), the inserted lines take the file's dominant terminator (CRLF if `\r\n` count ≥ `\n`-only count) and the last inserted line gets none, so `has_final_newline` is preserved. An empty `replacement` deletes the lines.
- `LineEnding::Mixed` is reported when both kinds occur. The rules above already preserve it; there is no normalization.
- After encoding, the result is decoded again and `verify_edits` run on it with `original := replacement` to assert the edit landed (debug assertion plus test, not a user error).

### 1.6 Atomic write, backup layout, journal and undo

Storage root: `app_data_dir()/patch_backups/<game_key>/`, where `game_key = sidecar::game_key(game_dir)` (already used by `ai_sidecars/`). **Nothing is ever written under the game directory except the target file itself and its sibling temp file.** Backups are never written under `save_dir`.

```
<app_data>/patch_backups/<game_key>/
  history.json                  # PatchJournal (atomic temp+rename, like sidecar::save_bookmarks)
  <entry_id>/
    manifest.json               # PatchHistoryEntry + absolute canonical path of each file at apply time
    0.orig                      # raw pre-patch bytes of files[0]
    1.orig                      # …
```

```rust
#[derive(Serialize, Deserialize)]
struct PatchJournal { version: u32 /* = 1 */, game_dir: String, entries: Vec<PatchHistoryEntry> }
```

Apply sequence, per request:

1. Verify (§1.4). Build every patched byte buffer in memory.
2. Create `<entry_id>/`, write each `N.orig` and `manifest.json`, then `sync_all`. Append the entry to `history.json` with `state: Pending` (atomic).
3. For each file, write `<dir>/.<name>.emuera-patch-<pid>-<seq>.tmp` (`create_new`, write, `sync_all`).
4. Re-hash the target immediately before renaming. If it differs from `before_sha256` → abort with `patch.concurrent_modification`.
5. `fs::rename(tmp, target)`, which uses `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` on Windows. On `PermissionDenied` / `ERROR_SHARING_VIOLATION`, retry 3 times 50 ms apart, then fail with `patch.io` (`retryable: true`).
6. If file *k* fails after files `0..k` were renamed, restore those from `N.orig` (same temp+rename path), mark the entry `RolledBack` and return the error.
7. Mark the entry `Applied` in `history.json`. Remove leftover temp files.

Crash recovery runs on `load_game` for that game, before the first `list_patch_history`. For a `Pending` entry, hash each file:

- every file == `after_sha256`: mark `Applied`;
- every file == `before_sha256`: delete the entry and its folder;
- otherwise: mark `Conflicted`.

Stray `.<name>.emuera-patch-*.tmp` files in directories named by a manifest are deleted.

Undo sequence:

1. The entry must be `Applied` (else `patch.undo_not_applicable`).
2. For each file, `resolve_writable` again (the same rejection rules apply on undo), and its current SHA-256 must equal `after_sha256`. Else mark the entry `Conflicted` → `patch.undo_conflict` with the file. No partial undo, and no force flag in v0.1.8.
3. Write the `N.orig` bytes back via temp+rename, roll back on partial failure as in apply, then mark the entry `Undone`.
4. Only the newest `Applied` entry *per file* can be undone. An older entry whose file was touched by a newer `Applied` entry fails the hash check in step 2 (`patch.undo_conflict`), which is the intended guard.

Retention: keep at most 200 entries and 64 MiB of `.orig` data per game. Prune the oldest `Undone` / `RolledBack` / `Conflicted` entries first, then the oldest `Applied` ones. `history.json` and `manifest.json` are bounded at 1 MiB on read; a larger or malformed file is ignored and renamed `history.json.corrupt-<unix_ms>`.

### 1.7 Session state updates (`session.rs`)

`AppSession` gains:

```rust
/// Bumped on every successful apply / undo, and reset to 0 on load_game.
source_revision: u64,
/// Game-relative files written since the last load/reload (normalized, sorted).
dirty_sources: BTreeSet<String>,
```

- `SessionSnapshot` gains `source_revision: u64` and `dirty_sources: Vec<String>` (`#[serde(default)]`).
- `apply` / `undo` do **not** reload ERB. The UI offers "再読込" with `suggested_reload_mode` and calls `reload_erb` (§3).
- `reload_erb` (either mode) and `load_game` clear `dirty_sources`.
- `analyze_diagnostics_batch` results are tagged with `source_revision`. The UI drops badge results whose revision is stale.

---

## 2. Batch static analysis and external editor opener (Track B)

### 2.1 Commands

| Command | Arguments | Returns |
|---|---|---|
| `analyze_diagnostics_batch` | `request: DiagnosticBatchRequest` | `Result<DiagnosticBatchResult, IpcError>` |
| `open_source_location` | `request: OpenSourceLocationRequest` | `Result<OpenSourceLocationResult, IpcError>` |
| `get_editor_settings` | — | `Result<EditorSettings, IpcError>` |
| `save_editor_settings` | `settings: EditorSettings` | `Result<EditorSettings, IpcError>` |

### 2.2 Batch analysis types (`apps/tauri/src-tauri/src/diag_batch.rs`, new)

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchItem {
    /// Opaque client key echoed back (e.g. the warning-group id). ≤ 128 chars.
    pub key: String,
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub position: Option<emuera_core::ScriptPosition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchRequest {
    pub epoch: u64,
    /// At most 500 items. Extra items → `analysis.too_many_items`.
    pub items: Vec<DiagnosticBatchItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchItemStatus { Done, Skipped }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchEntry {
    pub key: String,
    pub status: BatchItemStatus,
    pub category: crate::diag_analysis::DiagnosticCategory,
    pub resolved_file: Option<String>,
    pub line: Option<usize>,
    /// Quick fixes with `edit: Some(_)`. This is the badge number "クイック修正 N 件".
    pub quick_fix_count: u32,
    /// Quick fixes without an edit (show-definition / signature hints).
    pub hint_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBatchResult {
    pub epoch: u64,
    pub source_revision: u64,
    pub entries: Vec<DiagnosticBatchEntry>,
    /// True when the time budget ran out; `Skipped` entries can be re-requested.
    pub truncated: bool,
}
```

Invariants:

- **No LLM, no network, no file writes.** It calls `AppSession::analyze_diagnostic` only, the same pure offline path as the existing `analyze_diagnostic`, so the counts always equal `analyze_diagnostic(...).quick_fixes` for the same item and revision (tested).
- Runs on the session thread in one `call`, with a **150 ms wall-clock budget**. Remaining items return `Skipped`, and the UI re-requests them in a later idle callback. This bounds input latency for large warning lists.
- Memoized per session on `(source_revision, level, message, position)`. The cache holds at most 2,000 entries and is cleared on `load_game` / `reload_erb` / apply / undo.
- Each source file is read at most once per batch (share one `SourceCache`-style map across items).

### 2.3 Editor settings

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorSettings {
    /// e.g. `code -g "{file}:{line}:{column}"`. `None`/empty = OS default (§2.5).
    #[serde(default)]
    pub command_template: Option<String>,
}
```

Persisted in `app_data_dir()/editor.json` (atomic temp+rename). It is **not** per game, and never stored in `emuera.config` or under the game folder. `save_editor_settings` validates the template with the parser in §2.4 and rejects it with the same `editor.*` code `open_source_location` would return, so a bad template is caught at save time. The template is ≤ 1024 bytes.

### 2.4 `open_source_location`

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenSourceLocationRequest {
    pub epoch: u64,
    /// Game-relative path, as shown in `file:line`.
    pub file: String,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenerKind { Template, OsDefault }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenSourceLocationResult {
    pub opener: OpenerKind,
    /// False for `OsDefault`: OS associations cannot jump to a line.
    pub line_honored: bool,
}
```

Resolution uses `resolve_writable` rules 1–6 plus a read extension allow-list (`erb`, `erh`, `csv`, `txt`, `json`, `config`). The canonical path, with any `\\?\` prefix stripped (via `dunce`-style simplification; it must still canonicalize to the same file), is the value substituted for `{file}`.

**Template parsing (`editor_open::parse_template`), zero shell involvement:**

1. Tokenize the *template* (never the substituted text) into argv. Whitespace separates tokens. `"…"` groups a token, and `""` inside quotes is a literal `"`. Unbalanced quotes → `editor.template_invalid`. No other escape, variable or glob syntax exists.
2. Token 0 is the program. It must not contain any placeholder → `editor.template_invalid`.
3. Placeholders are substituted *inside already-split tokens* only: `{file}`, `{line}` (default `1`), `{column}` (default `1`), `{dir}` (the file's parent directory). `{{` and `}}` are literal braces. Unknown `{name}` → `editor.template_invalid`. Substituted values can never create, split or merge tokens, so a path containing spaces, quotes, `&`, `|`, `;`, `$()` or backticks is passed as one literal argument.
4. Program deny-list, by file stem, case-insensitive, after PATH resolution: `cmd`, `powershell`, `pwsh`, `sh`, `bash`, `zsh`, `fish`, `dash`, `wscript`, `cscript`, `mshta`, `rundll32`, `regsvr32`, `osascript`, `env`, `start`, `xargs` → `editor.shell_forbidden`. A template must name the editor itself.
5. Windows PATH resolution: `Command::new("code")` only finds `code.exe`, but VS Code ships `code.cmd`. The backend therefore resolves token 0 itself through `PATH` × `PATHEXT` (only `.exe`, `.com`, `.cmd`, `.bat`) and passes the absolute path to `Command::new`.
   - If the program resolves to `.cmd` / `.bat`, Rust's std passes the arguments through `cmd.exe` batch quoting, and std errors on arguments it cannot quote safely (CVE-2024-24576 fix, Rust ≥ 1.77.2). As defence in depth, the backend rejects any argument containing `"`, `%`, `!`, `^`, `&`, `|`, `<`, `>`, `\r` or `\n` for batch targets → `editor.unsafe_argument`. The UI suggests pointing the template at `Code.exe` directly.
   - Unresolvable program → `editor.program_not_found`.
6. Spawn with `std::process::Command::new(abs_program).args(argv[1..])`:
   - `current_dir(game_dir)`, `stdin`/`stdout`/`stderr` = `Stdio::null()`;
   - Windows: `creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)` for console programs;
   - no environment changes; do not wait. A spawn error → `editor.spawn_failed`.
7. **Forbidden anywhere in this feature:** `cmd /C`, `sh -c`, `ShellExecute` with a composed command line, `format!` of a command line, or `Command::raw_arg`.

### 2.5 OS default fallback (no template configured)

- Windows: `Command::new(<SystemRoot>\explorer.exe).arg(path)`. Explorer opens the file with its association, or shows the "Open with" dialog. Use the absolute `%SystemRoot%` path, not a PATH lookup. The path is canonical and absolute (`C:\…`), so it can never be parsed as an explorer switch (`/select,` and similar).
- macOS: `/usr/bin/open` with `.arg(path)`.
- Linux: `xdg-open` (PATH-resolved, absolute path passed to `Command::new`) with `.arg(path)`.
- Returns `opener: OsDefault, line_honored: false`. The UI shows "行番号へのジャンプにはエディタ設定が必要です" once.

`updater::open_release_page_in_browser` keeps its existing `rundll32 url.dll,FileProtocolHandler` for **URLs**. That code path is not shared with file opening.

---

## 3. Differential ERB hot reload (Track C)

### 3.1 Command

The `reload_erb` name is unchanged; it gains an optional argument and returns a richer result.

```rust
#[tauri::command(rename_all = "snake_case")]
pub async fn reload_erb(window: Window, host: State<'_, SessionHost>, mode: Option<ReloadErbMode>)
    -> SessionResult<ReloadErbResult>;
```

`mode: None` means `Differential`, with automatic fallback. Frontend `session-controller.mjs::reloadErb()` changes to `ctrl.applySnapshot((await invoke("reload_erb", { mode })).snapshot)` and then shows the notification described in §3.5.

### 3.2 Types (`apps/tauri/src-tauri/src/erb_reload.rs`, new; engine pieces in `crates/emuera-runtime/src/hot_reload.rs`, new)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadErbMode {
    /// Swap changed function bodies and keep VM and variable state. Falls back to `Full` if unsafe.
    #[default]
    Differential,
    /// Exactly today's behaviour: `AppSession::reboot_game()`.
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadOutcome {
    /// Bodies swapped and state kept.
    Differential,
    /// No ERB/ERH/CSV byte changed; nothing was done.
    NoChanges,
    /// A full reboot ran (requested, or after fallback).
    FullReboot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadFallbackReason {
    Requested,
    ErhChanged,
    CsvChanged,
    ConfigChanged,
    /// An ERB file was added, removed or renamed.
    FileSetChanged,
    /// Any global `#DIM` / `#DIMS` (including `SAVEDATA` / `GLOBAL` / `CHARADATA`), `#DEFINE`, or `#FUNCTION(S)` flag changed.
    DeclarationChanged,
    CharaDataChanged,
    /// A label was added, removed, renamed or reordered, or its parameters, `#FUNCTION`/`#FUNCTIONS` return type,
    /// `#PRI`/`#LATER`/`#SINGLE`/`#ONLY` flags or event membership changed.
    SignatureChanged,
    /// A function-private `#DIM` (dynamic or static) changed in a function with live state.
    PrivateDimChanged,
    /// A changed label is on the call stack (any `CallFrame::top_label`, `current_label` or `return_address.label`).
    ActiveFrame,
    /// The new sources produced load errors; the old program is kept (see 3.4 rule 9).
    ParseError,
    /// No process is running (title failed, game not loaded).
    NotRunning,
    /// Unexpected internal failure while building the candidate program.
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReloadErbReport {
    pub requested: ReloadErbMode,
    pub outcome: ReloadOutcome,
    /// Set when `outcome == FullReboot` and a differential reload was requested, or when `ParseError` kept the old program.
    pub fallback_reason: Option<ReloadFallbackReason>,
    /// Game-relative files whose bytes changed (ERB/ERH/CSV), sorted. ≤ 200 entries, plus `changed_files_omitted`.
    pub changed_files: Vec<String>,
    pub changed_files_omitted: u32,
    /// Labels whose bodies were replaced (`Differential` only). ≤ 200 entries.
    pub swapped_functions: Vec<String>,
    /// For `ActiveFrame` / `SignatureChanged` / `PrivateDimChanged`: the offending label names (≤ 20).
    pub blocking_functions: Vec<String>,
    /// Warnings produced by the reload's parse (already appended to the session warnings).
    pub warning_count: u32,
    pub elapsed_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReloadErbResult {
    pub snapshot: crate::session::SessionSnapshot,
    pub report: ReloadErbReport,
}
```

The backend also emits the Tauri event **`erb-reloaded`** with `ReloadErbReport` as the payload, so the debug dialog and the patch-history view can refresh without polling.

### 3.3 Change detection

At `load_game` (and after each reload), `AppSession` records `SourceFingerprint`, a SHA-256 of the raw bytes of every file the loader read, keyed by game-relative path:

- every collected ERB/ERH file (`ErbLoader::collect_erb_paths` order);
- every CSV file read by `RuntimeGame::load_with_options`;
- `emuera.config`, `_default.config`, `_fixed.config` and `_replace.csv`, if present.

On `reload_erb(Differential)`, hash again (same resolver, read-only). Then, in order:

| Condition | Result |
|---|---|
| no differences | `NoChanges` (no state touched) |
| any `.csv` changed | fallback `CsvChanged` |
| any `.config` / `_replace.csv` changed | fallback `ConfigChanged` |
| any `.erh` changed | fallback `ErhChanged` |
| ERB file set differs (added, removed, renamed) | fallback `FileSetChanged` |
| only existing `.erb` bytes changed | build the candidate program (§3.4) |

`ApplyPatchResult::suggested_reload_mode` mirrors this: `Differential` if every patched file is `.erb`, otherwise `Full`.

### 3.4 Function-body swap: validity invariants

The candidate is built by re-running the **full** ERB load (all ERB + ERH, unchanged pipeline `ErbLoader::load_erb_sources`) against **clones** of `IdentifierDictionary` and of the definition-only parts of `VariableData` (`user_def_defs`, `user_def_chara_defs`, the CHARADATA tables). Live values (`data_*`, `user_def_storage`, characters, `local_*`) are never passed to the candidate loader, so a rejected candidate leaves zero side effects. Re-linking everything avoids a partial linker; ERB link time is ≈ 2 ms on the large benchmark, so a full re-link is cheap.

A swap is valid only if **all** of the following hold. The first failure determines `fallback_reason`.

1. The candidate loaded with no new *error*-level diagnostics compared to the current load. Otherwise the reason is `ParseError` and **the old program stays active with no reboot**, because rebooting into a broken program would lose state for nothing. The report carries `outcome: NoChanges` and `fallback_reason: Some(ParseError)`, and the new warnings are appended to the session warnings.
2. The identifier dictionary's global declarations are equal: user global variables (name, type, dimensions, `SAVEDATA`/`GLOBAL`/`CONST`/`REF`/`CHARADATA` flags, defaults), `#DEFINE` macros and `#FUNCTION(S)` method signatures. Else `DeclarationChanged` (or `CharaDataChanged` when only `CHARADATA` entries differ).
3. **LabelId isomorphism:** the candidate's `Program::labels` has the same length, and for every index `i` the same `name`, `key`, `params` (count, types, `REF`, defaults), `method_return_type`, `is_event`, `is_system`, `is_only`/`is_pri`/`is_later`/`is_single`, the same `event_labels` bucket membership and order, the same `non_event_labels` and `overloads` maps, and the same `file_order`. Else `SignatureChanged`. This keeps every `LabelId` held by `CallFrame`, `EventCursor`, `StaticPrivates` (keyed by `LabelId`) and any Track A call cache valid.
4. "Changed labels" are those whose `lines` (instruction IR, ignoring `ScriptPosition` line-number shifts only) or `goto_labels` differ. For each changed label `L`, no `CallFrame` in `ProcessState::frames` may have `top_label == L`, `current_label == L` or `return_address.map(|a| a.label) == Some(L)`, and no `EventCursor` may sit inside `L`. Else `ActiveFrame`. `LineId` indices into a replaced body are meaningless, so resuming inside one is never allowed.
5. For each changed label, `private_vars` (names, types, lengths, static/dynamic) are equal. Else `PrivateDimChanged`. Equal definitions keep `StaticPrivates` slot indices valid.
6. Unchanged labels whose positions shifted (edits earlier in the same file) receive the candidate's `ScriptPosition`s so diagnostics show correct lines. Their IR is otherwise identical by construction.

When all checks pass, the swap is **wholesale**: `RuntimeGame::program = candidate.program` and `RuntimeGame::idents = candidate.idents` (equal declarations by rule 2, refreshed positions). `VariableData`, characters, RNG, console, `ProcessState` (frames, loop states, pending input), save-dir state and asset state are untouched.

7. All program-derived caches are reset by construction: `FunctionLookupCache`, `FunctionNameCache`, `LazyArg` and every Track A cache (§4.2 rule A2) live inside `Program` or are keyed by `Program::generation`.
8. `session_epoch` is **not** advanced by a differential reload; in-flight async LLM requests stay valid. A full reboot advances it, as today.
9. Pending input is preserved. If the VM is waiting on input, it keeps waiting with the same `InputRequest` (that frame's label is unchanged by rule 4).
10. The swap runs inside one `SessionHost::call`. Asset requests cannot observe a half-swapped program.

Fallback = `AppSession::reboot_game()` (unchanged), with `outcome: FullReboot` and the reason. The swap is never retried automatically.

### 3.5 UI notification payload

The UI (Track C in Wave 2; translations by Track E) shows a toast from `ReloadErbReport`:

| `outcome` / reason | Japanese text (i18n key) |
|---|---|
| `Differential` | `ERB を差分再読込しました（{n} 関数を更新）` |
| `NoChanges` (no reason) | `変更されたファイルはありません` |
| `NoChanges` + `ParseError` | `再読込を中止しました: 変更後の ERB にエラーがあります（現在の状態を維持）` |
| `FullReboot` + `Requested` | `ゲームを再起動しました` |
| `FullReboot` + other | `差分再読込できないため再起動しました: {reason}` |

`{reason}` texts, one per `ReloadFallbackReason`:

- `ErhChanged`: `ERH が変更されました`
- `CsvChanged`: `CSV が変更されました`
- `ConfigChanged`: `設定ファイルが変更されました`
- `FileSetChanged`: `ERB ファイルが追加・削除されました`
- `DeclarationChanged`: `#DIM などの宣言が変更されました`
- `CharaDataChanged`: `CHARADATA 定義が変更されました`
- `SignatureChanged`: `関数の定義（引数・属性）が変更されました: {fns}`
- `PrivateDimChanged`: `関数内 #DIM が変更されました: {fns}`
- `ActiveFrame`: `実行中の関数が変更されました: {fns}`
- `NotRunning`: `ゲームが実行されていません`
- `Internal`: `内部エラー`

---

## 4. Wave 2 Track A: optimization boundaries and invariants

Global rule for Track A: **behaviour is unchanged**. Every item ships with a test that compares
against the old path, and Wave 4 benchmarks against [BENCHMARK_V0_1_7_LARGE.md](BENCHMARK_V0_1_7_LARGE.md)
(synthetic large: `exec_ms` median 35.51, `after_run_mean_kib` 42,385; llm-demo `load_ms` median 5.39).
Save files (`save_load/`) must stay byte-identical for the same state (golden test on both benchmark games).

### 4.1 Sprite / graphics delivery (`crates/emuera-content/src/resources.rs`, `session.rs::handle_emuera_asset_request` + `AssetResponse`)

- **S1 Zero-alloc lookup:** `ContentStore::sprite` / `sprite_mut` / `remove_sprite` must not allocate when `name` is ASCII. Keys stay stored uppercased. Lookup uses an ASCII-uppercase comparison or a stack buffer, and falls back to `str::to_uppercase()` only for non-ASCII input. The result must equal `self.sprites.get(&name.to_uppercase())` for all inputs (property test including full-width letters such as `ａ` → `Ａ` and `ß`).
- **S2 PNG LRU cache:** cache encoded PNG bytes for **static** sprites only: a sprite whose draw plan does not depend on `now_ms` (no `SpriteAnime` frames) and does not read a mutable `GraphicsImage` (`SpriteG` and any sprite backed by a `GCREATE`d slot are excluded).
  - Key: `(uppercase name, asset_revision)`.
  - Capacity: ≤ 64 MiB of encoded bytes and ≤ 1,024 entries, evicting the least recently used.
  - Cleared on `unload_contents`, `unload_graphic_list` and every `asset_revision` bump.
  - The cache lives in `ContentStore` (so it is dropped with the process) and is excluded from `Clone`/`PartialEq`, the same pattern as `FunctionLookupCache`.
- **S3 Passthrough:** when a static sprite draws a whole source file 1:1 (source rect = full image, dest = `(0,0,w,h)`, no colour matrix, no scaling) and the file is `.png` or `.webp`, serve the file's raw bytes with `image/png` / `image/webp`. A golden test must show the decoded pixels equal the re-encode path for each fixture. Any doubt → re-encode.
- **S4 HTTP caching:**
  - Responses for `/sprite/<name>?t=<tick>&v=<assetVersion>` where the sprite is static **and** `v` equals the current `asset_version` send `Cache-Control: private, max-age=31536000, immutable`.
  - Animated sprites, `/graphics/<id>`, 404s and any request whose `v` is missing or stale keep `no-store`.
  - `AssetResponse::content_type` may become `Cow<'static, str>` or stay `&'static str`, but the `lib.rs` protocol handler's header names must not change.
- **S5** Asset rendering stays on the session thread (single owner of `Process`). No new threads touch `ContentStore`.

### 4.2 VM hot path (`crates/emuera-script/src/{eval.rs,ast.rs,var_eval.rs}`, `crates/emuera-data/src/variable.rs`, `crates/emuera-runtime/src/state.rs` + `process/{calls.rs,invoker.rs,eval_env.rs,refs.rs}`)

- **A1 `LabelId` call cache:** `eval_user_call` resolves `#FUNCTION(S)` names once per call site. Allowed forms are a per-call-site `OnceLock<Option<LabelId>>` in the AST node, or a `Program`-owned map. Overloaded names (`FunctionLabel::is_overloaded`) and event labels are never cached and keep the current dynamic resolution. Resolution semantics (case rules, `non_event_labels` / `overloads` precedence, error messages) are identical.
- **A2 Cache lifetime:** every cache from A1/A3 lives inside `Program` (reset on `Clone` like `FunctionLookupCache`) or is tagged with `Program::generation: u64` (new field, incremented by Track C's swap). No cache may live in a `static`, in `ProcessState` or in `VariableData`. This is what lets Track C replace the program wholesale (§3.4 rule 7).
- **A3 Small-arg inline vec:** argument vectors with ≤ 4 entries do not heap-allocate. Use a hand-rolled inline array or a workspace `smallvec` dependency added by Track A only. `REF` argument handling and evaluation order (left to right, before invocation) are unchanged.
- **A4 Integer slot IDs:**
  - `VarTarget::UserGlobal(Box<str>)` and `VarTarget::UserPrivate(Box<str>)` become `{ name: Box<str>, slot: u32 }`, matching the existing `UserChara { name, slot }`. `slot` indexes a `Vec` built at link time.
  - `Local { code, sub_key }` resolves to a frame-relative slot. `LocalStore` keeps its public `get/get_mut/insert/get_or_insert_with` API as a compatibility shim used by debugger and save code.
  - The `name` stays for diagnostics, `VarTarget::name()`, the debugger and save/load. **Save/load stays keyed by name**, and the save format does not change.
- **A5 `PrivateSlot` inline scalars:** a scalar `#DIM` (empty `lengths`) is stored inline (`i64` / `Option<String>`) without a `Vec`. The `PrivateSlot` public methods (`new`, offset/get/set) keep their signatures. If `PrivateSlot` / `StaticPrivates` reach any serialized form (`SavedProcessState`), serde keeps the old shape via custom (de)serialization (round-trip test with an old JSON fixture). Frame storage may be pooled, but a reused frame must be observably identical to a fresh one (dynamic privates reset per call).
- **A6 Borrowed string compare:** `eval_binary_int` and string comparison paths evaluate operands as `Cow<str>` / `&str` where both sides are already strings. Results are identical, including Emuera's ordinal comparison (`str::cmp`) and case handling.
- **A7 Out of scope for Track A:** `crates/emuera-script/src/erb_loader/**`, parser grammar, `FunctionLabel` signature fields used by §3.4 rule 3 (Track A may add fields but must keep these comparable), and anything in `apps/tauri/src-tauri` except `session.rs::handle_emuera_asset_request` / `AssetResponse`.

### 4.3 Resident memory (`crates/emuera-data/src/{variable.rs,character.rs}`, `crates/emuera-script/src/program.rs`, `crates/emuera-core/src/error.rs`)

- **M1 Lazy global 1D arrays:**
  - `VariableData::data_integer_array` / `data_string_array` entries and `UserDefinedVarStorage::{Int1D, Str1D}` may stay unallocated until first write.
  - Reads of an unallocated array return the declared default: `0` / `None`, or the `#DIM` initializer from `default_int` / `default_str`, which must be materialized on first *read* if non-empty.
  - `VARSIZE`, `ARRAYSHIFT`/`ARRAYREMOVE`/`ARRAYSORT`/`ARRAYCOPY`, `RESETDATA`/`RESETGLOBAL`, debugger dumps and save/load behave exactly as if the array were allocated, and serialized output is identical.
- **M2 `CharacterArrays` shape sharing:** `ArrayShape` moves from each `ArraySlot` into a table shared by all characters (`Arc<[ArrayShape]>` owned by `CharacterData`'s template). Slots that deviate (the `push` path that creates `ArrayShape::Int1D(0)` slots) record an override. The serialized representation ("the same sequence of arrays as before") is unchanged. `ADDCHARA`/`ADDVOIDCHARA`/`DELCHARA`/`COPYCHARA`/`SWAPCHARA`/`SORTCHARA` and save/load are covered by golden tests on the synthetic 256-character game.
- **M3 Filename interning:** `ScriptPosition::filename` is already a per-file `Arc<str>` (16-byte fat pointer). M3 replaces it in `FunctionLabel`, `LogicalLine`, `InstructionNode` and `LazyArg` with a `FileId(u32)` into a `Program`-owned `Box<[Arc<str>]>` file table. Any API that hands out a `ScriptPosition` (diagnostics, debugger, `Warning`, IPC `ScriptPosition` JSON `{ filename, line_no }`) still produces the same values. The file table is rebuilt by every load and by Track C's candidate load; positions are compared by resolved filename, not by `FileId`.

### 4.4 Frontend DOM virtualization (`apps/tauri/frontend/renderer.mjs`; Track A may touch only `runSearch` and the scroll helpers in `app.mjs`)

- **V1 Unit:** the existing `.line-chunk` (`LINE_CHUNK_ROWS = 256`). An offscreen chunk is swapped for a placeholder `<div class="line-chunk line-chunk-virtual" style="height:<measured>px">`. The row elements stay in the JS `rows` array (detached, not destroyed), so `rows()[i].textContent` keeps working for search.
- **V2 Never virtualize** the last 2 chunks, any chunk intersecting `document.getSelection()` (`containsNode(chunk, true)`), the chunk holding `document.activeElement`, a hovered button or `.search-current`, or any chunk while the user is dragging a selection (`pointerdown` until `pointerup`).
- **V3 Restore** chunks within 2 viewport heights of the visible area (IntersectionObserver `rootMargin`), before any `scrollIntoView`, and before `getBoundingClientRect` reads in `updateTicks`.
- **V4 New renderer API (consumed by Track E in Wave 3):**
  - `revealRow(indexOrElement) → Element`: restores the chunk synchronously and returns the attached row.
  - `rowText(index) → string`: `linePlainText(rowLines[index])`, which needs no DOM.
  - `rowCount() → number`.
  - Existing `rows()`, `render()` and `updateTicks()` keep their signatures and semantics.
- **V5 Heights:** placeholder heights are re-measured lazily. All placeholders are invalidated on font, zoom, `lineHeight` or width change (`ResizeObserver` on the container). `dropFront` / `dropBack` (MaxLog trimming) must work on virtual chunks without restoring them. Scroll position is anchored to the first visible row across restores, with no visible jump.
- **V6 Sprites:** a virtualized chunk's `<img data-sprite>` elements are released exactly like `releaseRow` does today and re-observed on restore.
- **V7 Copy/select:** a selection that spans a virtual chunk restores that chunk first (V2/V3), so copied text is never missing rows. `get_plain_log` (backend) is unaffected.

---

## 5. File ownership (non-overlapping)

"Owner" = the only track that may edit the file in that wave. "Anchor" = an edit limited to the named items. Anyone else needing a change asks the owner. A new file is owned by its creator.

### Wave 2

| Path | Track A | Track B | Track C |
|---|---|---|---|
| `crates/emuera-content/src/resources.rs` | **owner** | | |
| `crates/emuera-script/src/{eval.rs,ast.rs,var_eval.rs,arg_builder.rs,parser.rs}` | **owner** | | |
| `crates/emuera-script/src/program.rs` | **owner** (adds `generation`, file table) | | read-only; requests the comparison helpers from A |
| `crates/emuera-script/src/erb_loader/**` | | | **owner** (candidate-load entry point only) |
| `crates/emuera-script/src/ident.rs` | | | **owner** (declaration-equality helper) |
| `crates/emuera-data/src/{variable.rs,character.rs}` | **owner** | | |
| `crates/emuera-core/src/error.rs` (`ScriptPosition`) | **owner** | | |
| `crates/emuera-runtime/src/state.rs`, `process/{calls,invoker,eval_env,refs,exec,data_ref}.rs` | **owner** | | |
| `crates/emuera-runtime/src/hot_reload.rs` (new) + `lib.rs` `mod`/`pub use` line | | | **owner** |
| `crates/emuera-runtime/src/process/{mod.rs,driver.rs}` | anchor: none | | anchor: `RuntimeGame` swap method, `SourceFingerprint` collection |
| `crates/emuera-runtime/src/save_load/**` | read-only (golden tests in `tests/`) | | |
| workspace `Cargo.toml` | **owner** (e.g. `smallvec`) | | |
| `apps/tauri/src-tauri/Cargo.toml` | | **owner** | |
| `apps/tauri/src-tauri/src/session.rs` | anchor: `AssetResponse`, `handle_emuera_asset_request`, `decode_sprite_name` | anchor: new fields `source_revision`, `dirty_sources` and their `SessionSnapshot` fields; one appended `impl AppSession` block marked `// ---- v0.1.8 Track B ----` | anchor: `reload_erb` body, new `source_fingerprint` field, one appended `impl AppSession` block marked `// ---- v0.1.8 Track C ----` |
| `apps/tauri/src-tauri/src/commands.rs` | | | anchor: `reload_erb` command only |
| `apps/tauri/src-tauri/src/lib.rs` | | anchor: `pub mod patch_apply; pub mod diag_batch; pub mod editor_open;` and the 8 command lines after `explain_diagnostic,` | anchor: `pub mod erb_reload;` only (`reload_erb` is already registered) |
| `apps/tauri/src-tauri/src/{diag_patch.rs,diag_analysis.rs,ui_error.rs}` | | **owner** | |
| `apps/tauri/src-tauri/src/{patch_apply.rs,diag_batch.rs,editor_open.rs}` (new) | | **owner** | |
| `apps/tauri/src-tauri/src/sidecar.rs` | | anchor: none (uses `pub fn game_key`) | |
| `apps/tauri/src-tauri/src/erb_reload.rs` (new) | | | **owner** |
| `apps/tauri/src-tauri/tests/ipc_integration.rs` | | append-only section `// v0.1.8 Track B` | append-only section `// v0.1.8 Track C` |
| `apps/tauri/frontend/renderer.mjs` | **owner** | | |
| `apps/tauri/frontend/app.mjs` | anchor: `runSearch` scroll / `scrollIntoView` calls → `revealRow` | anchor: `file:line` click delegation wiring only | anchor: reload menu action → toast only |
| `apps/tauri/frontend/{diag-explain.mjs,ai-panel.mjs,dialogs-debug.mjs}` | | **owner** | |
| `apps/tauri/frontend/session-controller.mjs` | | | **owner** (`reloadErb`, `erb-reloaded` listener) |
| `apps/tauri/frontend/ui.mjs` | | | anchor: toast helper if missing |
| `apps/tauri/frontend/styles.css` | append-only block `/* v0.1.8 A */` | append-only block `/* v0.1.8 B */` | append-only block `/* v0.1.8 C */` |
| `apps/tauri/frontend/i18n*.mjs`, `i18n.test.mjs` | — | — | — (Wave 3 Track E) |
| `crates/emuera-cli/src/bench.rs` | **owner** (new phase metrics, if any) | | |
| new test files | own | own | own |

Rule: Track B adds no AST/VM code. Track C adds no IPC commands besides changing `reload_erb`. Track A adds no IPC commands.

### Wave 3

| Path | Track D | Track E |
|---|---|---|
| `apps/tauri/src-tauri/src/updater.rs`, `frontend/dialogs-updater.mjs`, `scripts/package-release.py` | **owner** | |
| `apps/tauri/src-tauri/tests/ipc_integration.rs` | append-only section `// v0.1.8 Track D` | append-only section `// v0.1.8 Track E` |
| `frontend/app.mjs` (log search, regex toggle, `m / n 件`, Enter/Shift+Enter) | | **owner** (uses `revealRow` / `rowText`) |
| `frontend/dialogs-patch-history.mjs` (new; uses `list_patch_history` / `undo_diagnostic_patch`) | | **owner** |
| `frontend/dialogs-config.mjs` (editor template field → `save_editor_settings`) | | **owner** |
| window geometry / zoom persistence (`app_data_dir()/ui_state.json`, new `ui_state.rs` + 2 commands `get_ui_state` / `save_ui_state` in `lib.rs`) | | **owner** |
| `frontend/i18n*.mjs`, `i18n.test.mjs` | strings for updater only, handed to E | **owner** |

Wave 3 must not change any type or code in §1–§3. Bug fixes there go back through the Wave 2 owner (or this document).

---

## 6. Error code registry

| Code | When | `retryable` |
|---|---|---|
| `internal` | Unexpected failure (wrapped `String`) | false |
| `patch.invalid_request` | empty/too many edits, missing base for a touched file | false |
| `patch.epoch_mismatch` | the game was reloaded or switched since the preview | false |
| `patch.path_rejected` | absolute, `..`, `.`, reserved name, ADS, control characters | false |
| `patch.out_of_tree` | canonical path outside the game directory | false |
| `patch.symlink_rejected` | symlink / reparse point on the path | false |
| `patch.not_found` | file missing or not a regular file | false |
| `patch.extension_rejected` | not `.erb` / `.erh` / `.csv` | false |
| `patch.save_dir_rejected` | inside `save_dir` or `<game>/sav` | false |
| `patch.read_only` | read-only attribute | false |
| `patch.too_large` | > 16 MiB | false |
| `patch.stale_preview` | file hash ≠ preview base hash | false |
| `patch.mismatch` | an edit verified as `Mismatch` | false |
| `patch.unreadable` | an edit verified as `Unreadable` | false |
| `patch.overlap` | two applicable edits overlap | false |
| `patch.unsupported_encoding` | UTF-16/32 BOM | false |
| `patch.encoding_roundtrip_failed` | file does not round-trip in its encoding | false |
| `patch.unencodable` | replacement has characters the file's code page cannot hold | false |
| `patch.concurrent_modification` | file changed between verify and rename | true |
| `patch.io` | write/rename/backup I/O failure (after retries) | true |
| `patch.undo_not_applicable` | entry not `Applied` / unknown id | false |
| `patch.undo_conflict` | file changed since apply | false |
| `patch.no_game` | no game loaded | false |
| `analysis.epoch_mismatch` | batch request for an old session | false |
| `analysis.too_many_items` | > 500 items | false |
| `editor.epoch_mismatch` | open request for an old session | false |
| `editor.path_rejected` / `editor.out_of_tree` / `editor.symlink_rejected` / `editor.not_found` | same rules as `patch.*` (read-only variant) | false |
| `editor.template_invalid` | quote, placeholder or length error | false |
| `editor.shell_forbidden` | program is a shell / script host | false |
| `editor.program_not_found` | program not resolvable via PATH/PATHEXT | false |
| `editor.unsafe_argument` | metacharacter in an argument to a `.cmd`/`.bat` program | false |
| `editor.spawn_failed` | OS refused to start the process | true |

`reload_erb` returns no `IpcError` codes: unsafe states become a `ReloadFallbackReason`, and only "session worker stopped" style failures surface as the existing `String` error.

---

## 7. Required tests (gate for each track's PR)

- **B:**
  - `patch_apply` unit tests covering Shift_JIS+CRLF, UTF-8 BOM+LF, UTF-8 no-BOM, mixed line endings, no final newline, deletion and insertion. Each asserts untouched bytes are byte-identical and that the BOM and terminators are preserved.
  - Rejection tests for every `patch.*` path rule, including a symlinked directory (skipped where symlinks cannot be created) and `sav/`.
  - Crash-recovery test for a `Pending` journal, undo conflict test, and a `RolledBack` multi-file failure test (inject a failing rename).
  - Template tokenizer tests: spaces, quotes, `&`, `$()` and `{{}}` in paths become exactly one argv element; deny-list; `.cmd` metacharacter rejection.
  - A test asserting batch counts equal `analyze_diagnostic`.
- **C:**
  - Body-only change gives `Differential` with variables, characters and frames preserved.
  - One test per `ReloadFallbackReason`.
  - A parse error keeps the old program.
  - A changed function on the stack gives `ActiveFrame`.
  - The swap followed by a save produces a save byte-identical to one written without the reload (same state).
- **A:**
  - Property test for S1.
  - Golden pixel tests for S3; header tests for S4.
  - Save-file golden tests for M1/M2.
  - A1/A4 behaviour tests on overloaded functions and `REF` args.
  - Node tests for V1–V7 (`frontend.test.mjs`), including search hits inside a virtual chunk.
  - Wave 4 benchmark numbers recorded against the v0.1.7 large baseline.
