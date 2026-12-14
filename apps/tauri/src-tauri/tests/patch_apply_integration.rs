//! v0.1.8 Track B tests (docs/V0_1_8_CONTRACTS.md §7 B): direct patch apply / undo / history,
//! path rejection, encoding preservation, crash recovery, batch analysis parity and the editor opener.

// `IpcError` is the contract envelope (docs/V0_1_8_CONTRACTS.md §0); its size is fixed by that contract.
#![allow(clippy::result_large_err)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use emuera_core::{ScriptPosition, UseLanguage};
use emuera_tauri::diag_batch::{self, BatchItemStatus, DiagnosticBatchItem, DiagnosticBatchRequest};
use emuera_tauri::diag_patch::{EditStatus, PatchEdit, VerifiedEdit};
use emuera_tauri::editor_open::{
    self, EditorSettings, Launcher, OpenSourceLocationRequest, OpenerKind, Substitutions,
};
use emuera_tauri::erb_reload::ReloadErbMode;
use emuera_tauri::patch_apply::{
    self, ApplyPatchRequest, ApplyPatchResult, LineEnding, PatchEntryState, PatchOrigin, PatchPreview,
    PatchPreviewRequest, PatchStore, SourceEncoding, UndoPatchRequest,
};
use emuera_tauri::session::{AppSession, SessionSnapshot};
use emuera_tauri::ui_error::IpcError;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target");
        fs::create_dir_all(&root).unwrap();
        loop {
            let path = root.join(format!("patch-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn path(&self, rel: &str) -> PathBuf { self.0.join(rel) }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn read(&self, rel: &str) -> Vec<u8> { fs::read(self.path(rel)).unwrap() }
}

impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

/// A loadable game whose `erb/test.erb` is `script` (UTF-8 with BOM, CRLF).
fn game(script: &str) -> TempDir {
    let game = TempDir::new("game");
    game.write("csv/GAMEBASE.CSV", "\u{feff}コード,12345\r\nバージョン,1000\r\n".as_bytes());
    game.write("erb/test.erb", format!("\u{feff}@SYSTEM_TITLE\r\n{}\r\n", script.replace('\n', "\r\n")).as_bytes());
    game
}

fn assert_loaded(snapshot: &SessionSnapshot) {
    assert!(snapshot.loaded && snapshot.error.is_none(), "{:?}\n{:?}", snapshot.error, snapshot.warnings);
}

fn load(game: &TempDir) -> AppSession {
    let mut session = AppSession::new();
    assert_loaded(&session.load_game(game.0.clone(), None, false));
    session
}

fn edit(file: &str, line: usize, original: &str, replacement: &str) -> PatchEdit {
    PatchEdit {
        file: file.into(), line_start: line, line_end: line + original.lines().count().max(1) - 1,
        original: original.into(), replacement: replacement.into(),
    }
}

fn preview(session: &AppSession, edits: &[PatchEdit]) -> Result<PatchPreview, IpcError> {
    patch_apply::preview_patch(session, &PatchPreviewRequest {
        epoch: session.session_epoch(), origin: PatchOrigin::QuickFix, edits: edits.to_vec(),
    })
}

fn apply(session: &mut AppSession, store: &PatchStore, edits: &[PatchEdit]) -> Result<ApplyPatchResult, IpcError> {
    let preview = preview(session, edits)?;
    patch_apply::apply_patch(session, store, &ApplyPatchRequest {
        epoch: session.session_epoch(), origin: PatchOrigin::QuickFix, edits: edits.to_vec(),
        bases: preview.bases, label: "テスト".into(),
    })
}

fn code(result: Result<impl std::fmt::Debug, IpcError>) -> String {
    match result {
        Ok(value) => panic!("expected an error, got {value:?}"),
        Err(error) => {
            assert_eq!(error.code, error.message.code, "message.code equals code");
            error.code
        }
    }
}

fn verified(line: usize, original: &str, replacement: &str) -> VerifiedEdit {
    let n = original.lines().count().max(1);
    VerifiedEdit {
        file: "erb/a.erb".into(), line_start: line, line_end: line + n - 1, stated_line_start: line, stated_line_end: line + n - 1,
        original: original.into(), replacement: replacement.into(), status: EditStatus::Matched,
    }
}

// ------------------------------------------------------------------------------------------------
// §1.5 encoding and line endings

fn sjis(text: &str) -> Vec<u8> {
    let (bytes, _, unmappable) = encoding_rs::SHIFT_JIS.encode(text);
    assert!(!unmappable);
    bytes.into_owned()
}

#[test]
fn shift_jis_crlf_keeps_untouched_bytes_and_terminators() {
    let before = sjis("@関数\r\nPRINTL 前の行\r\nPRINTL 直す行\r\nPRINTL 後の行\r\n");
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(3, "PRINTL 直す行", "PRINTL 直した行")]).unwrap();
    assert_eq!(out.encoding, SourceEncoding::Legacy);
    assert_eq!(out.codepage.name(), "Shift_JIS");
    assert_eq!(out.line_ending, LineEnding::Crlf);
    assert_eq!(out.bytes, sjis("@関数\r\nPRINTL 前の行\r\nPRINTL 直した行\r\nPRINTL 後の行\r\n"));
    let prefix = sjis("@関数\r\nPRINTL 前の行\r\n");
    assert_eq!(&out.bytes[..prefix.len()], &prefix[..], "untouched prefix is byte-identical");
}

#[test]
fn utf8_bom_lf_and_plain_utf8_are_preserved() {
    let before = "\u{feff}@A\nPRINTL あ\nPRINTL い\n".as_bytes().to_vec();
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(2, "PRINTL あ", "PRINTL う")]).unwrap();
    assert_eq!(out.encoding, SourceEncoding::Utf8Bom);
    assert_eq!(out.bytes, "\u{feff}@A\nPRINTL う\nPRINTL い\n".as_bytes());
    assert_eq!(out.line_ending, LineEnding::Lf);

    let before = "@A\r\nPRINTL あ\r\n".as_bytes().to_vec();
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(2, "PRINTL あ", "PRINTL え")]).unwrap();
    assert_eq!(out.encoding, SourceEncoding::Utf8);
    assert!(!out.bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "no BOM is added");
    assert_eq!(out.bytes, "@A\r\nPRINTL え\r\n".as_bytes());
}

#[test]
fn mixed_endings_no_final_newline_deletion_and_insertion() {
    // Mixed: each untouched terminator stays as it was; inserted lines take the first replaced span's.
    let before = b"A\r\nB\nC\r\nD\n".to_vec();
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(3, "C", "C1\nC2")]).unwrap();
    assert_eq!(out.bytes, b"A\r\nB\nC1\r\nC2\r\nD\n");
    assert_eq!(out.line_ending, LineEnding::Mixed);

    // No final newline: the last line stays unterminated; inner inserted lines use the dominant ending.
    let before = b"A\r\nB\r\nC".to_vec();
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(3, "C", "X\nY")]).unwrap();
    assert_eq!(out.bytes, b"A\r\nB\r\nX\r\nY");
    assert!(!out.has_final_newline);

    // Deletion (empty replacement) removes the spans and nothing else.
    let before = b"A\nB\nC\n".to_vec();
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(2, "B", "")]).unwrap();
    assert_eq!(out.bytes, b"A\nC\n");

    // Insertion (one line becomes three) and two edits in one file.
    let before = b"A\nB\nC\nD\n".to_vec();
    let out = patch_apply::encode_patched(&before, UseLanguage::Japanese,
        &[verified(1, "A", "A\nA2\nA3"), verified(4, "D", "E")]).unwrap();
    assert_eq!(out.bytes, b"A\nA2\nA3\nB\nC\nE\n");
}

#[test]
fn encoding_guards_reject_unsupported_lossy_and_unencodable() {
    assert_eq!(code(patch_apply::encode_patched(&[0xFF, 0xFE, b'A', 0], UseLanguage::Japanese, &[])), "patch.unsupported_encoding");
    // 0x81 0x20 is not valid Shift_JIS and not UTF-8: it cannot round-trip.
    assert_eq!(code(patch_apply::encode_patched(b"A\x81\x20\n", UseLanguage::Japanese, &[])), "patch.encoding_roundtrip_failed");
    let before = sjis("@関数\r\nPRINTL あ\r\n");
    let error = patch_apply::encode_patched(&before, UseLanguage::Japanese, &[verified(2, "PRINTL あ", "PRINTL 😀")]).unwrap_err();
    assert_eq!(error.code, "patch.unencodable");
    assert_eq!(error.message.params, ["😀"]);
    // Pure ASCII that gains Japanese text is written in the game's code page.
    let out = patch_apply::encode_patched(b"A\r\nB\r\n", UseLanguage::Japanese, &[verified(2, "B", "あ")]).unwrap();
    assert_eq!(out.encoding, SourceEncoding::Legacy);
    assert_eq!(out.bytes, [b"A\r\n".as_slice(), &sjis("あ"), b"\r\n"].concat());
}

// ------------------------------------------------------------------------------------------------
// §1.3 path rules

#[test]
fn path_rules_reject_every_unsafe_target() {
    let game = game("WAIT");
    game.write("erb/data.txt", b"x");
    game.write("sav/save.erb", b"x");
    game.write("erb/lock.erb", b"x");
    let root = game.0.clone();
    let check = |rel: &str| code(patch_apply::resolve_writable(&root, None, rel));
    for rel in ["", "   ", "/etc/passwd", "\\\\server\\share\\a.erb", "C:\\a.erb", "C:a.erb", "\\\\?\\C:\\a.erb",
        "../a.erb", "erb/../csv/GAMEBASE.CSV", "./erb/test.erb", "erb//test.erb", "CON", "erb/nul.erb", "erb/COM1.erb",
        "erb/test.erb:stream", "erb/te\u{7}st.erb"]
    {
        assert_eq!(check(rel), "patch.path_rejected", "{rel:?}");
    }
    assert_eq!(check(&"a/".repeat(600)), "patch.path_rejected", "too long");
    assert_eq!(check("erb/missing.erb"), "patch.not_found");
    assert_eq!(check("erb"), "patch.not_found", "directories are not files");
    assert_eq!(check("erb/data.txt"), "patch.extension_rejected");
    assert_eq!(check("sav/save.erb"), "patch.save_dir_rejected");
    let save_dir = game.path("erb/saves");
    game.write("erb/saves/x.erb", b"x");
    assert_eq!(code(patch_apply::resolve_writable(&root, Some(&save_dir), "erb/saves/x.erb")), "patch.save_dir_rejected");

    let lock = game.path("erb/lock.erb");
    let mut permissions = fs::metadata(&lock).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&lock, permissions.clone()).unwrap();
    assert_eq!(check("erb/lock.erb"), "patch.read_only");
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&lock, permissions).unwrap();

    let big = fs::File::create(game.path("erb/big.erb")).unwrap();
    big.set_len(patch_apply::MAX_FILE_BYTES + 1).unwrap();
    drop(big);
    assert_eq!(check("erb/big.erb"), "patch.too_large");

    // Allowed: case-insensitive extension, `\` separators and the erb/csv fallbacks of the read side.
    assert!(patch_apply::resolve_writable(&root, None, "erb\\test.erb").is_ok());
    assert!(patch_apply::resolve_writable(&root, None, "test.erb").is_ok());
    assert!(patch_apply::resolve_writable(&root, None, "GAMEBASE.CSV").is_ok());
}

fn make_dir_symlink(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    { std::os::windows::fs::symlink_dir(target, link).is_ok() }
    #[cfg(unix)]
    { std::os::unix::fs::symlink(target, link).is_ok() }
}

#[test]
fn symlinked_directories_are_rejected() {
    let game = game("WAIT");
    let outside = TempDir::new("outside");
    outside.write("evil.erb", b"x");
    game.write("csv/inner/ok.erb", b"x");
    if !make_dir_symlink(&game.path("csv/inner"), &game.path("erb/linked")) {
        eprintln!("symlinks unavailable here; skipping");
        return;
    }
    assert_eq!(code(patch_apply::resolve_writable(&game.0, None, "erb/linked/ok.erb")), "patch.symlink_rejected");
    assert!(make_dir_symlink(&outside.0, &game.path("erb/out")));
    assert_eq!(code(patch_apply::resolve_writable(&game.0, None, "erb/out/evil.erb")), "patch.out_of_tree");
}

// ------------------------------------------------------------------------------------------------
// §1.4 / §1.6 apply, undo and history

#[test]
fn apply_and_undo_round_trip_with_history() {
    let game = game("PRINTL OLD\nWAIT");
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    let mut session = load(&game);
    let original = game.read("erb/test.erb");

    let p = preview(&session, &[edit("erb\\test.erb", 2, "PRINTL OLD", "PRINTL NEW")]).unwrap();
    assert!(p.applicable && p.overlapping.is_empty());
    assert_eq!(p.bases.len(), 1);
    assert_eq!(p.bases[0].file, "erb/test.erb");
    assert_eq!(p.bases[0].encoding, SourceEncoding::Utf8Bom);
    assert_eq!(p.bases[0].line_ending, LineEnding::Crlf);
    assert!(p.unified_diff.contains("-PRINTL OLD\n+PRINTL NEW"));

    let result = apply(&mut session, &store, &[edit("erb\\test.erb", 2, "PRINTL OLD", "PRINTL NEW")]).unwrap();
    assert!(result.reload_recommended);
    assert_eq!(result.suggested_reload_mode, ReloadErbMode::Differential);
    assert_eq!(result.source_revision, 1);
    assert_eq!(result.entry.state, PatchEntryState::Applied);
    assert_eq!(result.files[0].codepage, "UTF-8");
    assert_eq!(game.read("erb/test.erb"), "\u{feff}@SYSTEM_TITLE\r\nPRINTL NEW\r\nWAIT\r\n".as_bytes());
    assert!(session.dirty_sources().contains("erb/test.erb"));
    assert_eq!(session.get_session_state().source_revision, 1);
    assert_eq!(session.get_session_state().dirty_sources, ["erb/test.erb"]);
    let id = &result.entry.id;
    assert!(id.len() == 18 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'), "{id}");
    let backups = store.game_root(session.game_dir().unwrap()).join(id);
    assert_eq!(fs::read(backups.join("0.orig")).unwrap(), original);
    assert!(backups.join("manifest.json").is_file());
    let leftovers: Vec<_> = fs::read_dir(game.path("erb")).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
    assert!(leftovers.is_empty(), "no temp files remain");

    let history = patch_apply::patch_history(&session, &store, None).unwrap();
    assert_eq!(history.undo_target.as_deref(), Some(id.as_str()));
    assert_eq!(history.entries[0].label, "テスト");

    let undo_epoch = session.session_epoch();
    let undone = patch_apply::undo_patch(&mut session, &store, &UndoPatchRequest { epoch: undo_epoch, entry_id: None }).unwrap();
    assert_eq!(undone.entry.state, PatchEntryState::Undone);
    assert!(undone.entry.undone_unix_ms.is_some());
    assert_eq!(undone.source_revision, 2);
    assert_eq!(game.read("erb/test.erb"), original, "undo restores the exact bytes");
    let undo_epoch = session.session_epoch();
    assert_eq!(code(patch_apply::undo_patch(&mut session, &store, &UndoPatchRequest { epoch: undo_epoch, entry_id: Some(id.clone()) })),
        "patch.undo_not_applicable");
    let undo_epoch = session.session_epoch();
    assert_eq!(code(patch_apply::undo_patch(&mut session, &store, &UndoPatchRequest { epoch: undo_epoch, entry_id: None })),
        "patch.undo_not_applicable");
    assert!(patch_apply::patch_history(&session, &store, Some(1)).unwrap().undo_target.is_none());

    // load_game resets the revision and the dirty set.
    let state = session.load_game(game.0.clone(), None, false);
    assert_eq!((state.source_revision, state.dirty_sources.len()), (0, 0));
}

#[test]
fn verification_errors_are_all_or_nothing() {
    let game = game("PRINTL A\nPRINTL B\nWAIT");
    game.write("erb/other.erb", b"@OTHER\r\nRETURN\r\n");
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    let mut session = load(&game);
    let before = game.read("erb/test.erb");
    let epoch = session.session_epoch();

    assert_eq!(code(preview(&AppSession::new(), &[edit("erb/test.erb", 2, "PRINTL A", "X")])), "patch.no_game");
    assert_eq!(code(patch_apply::preview_patch(&session, &PatchPreviewRequest {
        epoch: epoch + 1, origin: PatchOrigin::Manual, edits: vec![edit("erb/test.erb", 2, "PRINTL A", "X")] })), "patch.epoch_mismatch");
    assert_eq!(code(preview(&session, &[])), "patch.invalid_request");
    assert_eq!(code(preview(&session, &vec![edit("erb/test.erb", 2, "PRINTL A", "X"); 65])), "patch.invalid_request");

    // A good edit plus a mismatching one: nothing is written.
    let good = edit("erb/test.erb", 2, "PRINTL A", "PRINTL Z");
    let p = preview(&session, std::slice::from_ref(&good)).unwrap();
    let request = |edits: Vec<PatchEdit>, bases| ApplyPatchRequest { epoch, origin: PatchOrigin::LlmExplanation, edits, bases, label: String::new() };
    assert_eq!(code(patch_apply::apply_patch(&mut session, &store, &request(
        vec![good.clone(), edit("erb/test.erb", 3, "PRINTL NOPE", "")], p.bases.clone()))), "patch.mismatch");
    assert_eq!(game.read("erb/test.erb"), before);
    // Overlapping edits: preview reports them, apply refuses.
    let overlap = vec![good.clone(), edit("erb/test.erb", 2, "PRINTL A\nPRINTL B", "X")];
    let p2 = preview(&session, &overlap).unwrap();
    assert_eq!(p2.overlapping, [1]);
    assert!(!p2.applicable);
    assert_eq!(code(patch_apply::apply_patch(&mut session, &store, &request(overlap, p.bases.clone()))), "patch.overlap");
    // A touched file without a base.
    assert_eq!(code(patch_apply::apply_patch(&mut session, &store, &request(
        vec![good.clone(), edit("erb/other.erb", 2, "RETURN", "RETURN 0")], p.bases.clone()))), "patch.invalid_request");
    // The file changed after the preview.
    game.write("erb/test.erb", &[before.as_slice(), b";\r\n"].concat());
    assert_eq!(code(patch_apply::apply_patch(&mut session, &store, &request(vec![good.clone()], p.bases.clone()))), "patch.stale_preview");
    // Unreadable files never become applicable.
    let p3 = preview(&session, &[edit("erb/missing.erb", 1, "x", "y")]).unwrap();
    assert_eq!(p3.verified_edits[0].status, EditStatus::Unreadable);
    assert!(!p3.applicable);
    // Path rules apply on the write side.
    assert_eq!(code(patch_apply::apply_patch(&mut session, &store, &request(vec![edit("../x.erb", 1, "x", "y")], Vec::new()))), "patch.path_rejected");
    assert!(patch_apply::patch_history(&session, &store, None).unwrap().entries.is_empty(), "no journal entry");
    assert_eq!(session.source_revision(), 0);
}

#[test]
fn undo_conflicts_when_the_file_changed_after_apply() {
    let game = game("PRINTL A\nWAIT");
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    let mut session = load(&game);
    let result = apply(&mut session, &store, &[edit("erb/test.erb", 2, "PRINTL A", "PRINTL B")]).unwrap();
    let edited = [game.read("erb/test.erb").as_slice(), b"; user edit\r\n"].concat();
    game.write("erb/test.erb", &edited);
    let undo_epoch = session.session_epoch();
    let error = patch_apply::undo_patch(&mut session, &store, &UndoPatchRequest { epoch: undo_epoch, entry_id: None }).unwrap_err();
    assert_eq!((error.code.as_str(), error.file.as_deref()), ("patch.undo_conflict", Some("erb/test.erb")));
    assert_eq!(game.read("erb/test.erb"), edited, "no partial undo");
    let history = patch_apply::patch_history(&session, &store, None).unwrap();
    assert_eq!(history.entries[0].id, result.entry.id);
    assert_eq!(history.entries[0].state, PatchEntryState::Conflicted);
}

#[test]
fn a_failed_rename_rolls_back_every_file() {
    let game = game("PRINTL A\nWAIT");
    game.write("erb/b.erb", b"@B\r\nPRINTL B\r\n");
    game.write("erb/vars.ERH", b"#DIM MYVAR\r\n");
    let app_data = TempDir::new("appdata");
    let mut store = PatchStore::new(&app_data.0);
    store.fail_rename_at = Some(1);
    let mut session = load(&game);
    let (a, b) = (game.read("erb/test.erb"), game.read("erb/b.erb"));
    let error = apply(&mut session, &store, &[
        edit("erb/test.erb", 2, "PRINTL A", "PRINTL AA"), edit("erb/b.erb", 2, "PRINTL B", "PRINTL BB"),
    ]).unwrap_err();
    assert_eq!(error.code, "patch.io");
    assert!(error.retryable);
    assert_eq!((game.read("erb/test.erb"), game.read("erb/b.erb")), (a, b), "file 0 was restored");
    let history = patch_apply::patch_history(&session, &store, None).unwrap();
    assert_eq!(history.entries[0].state, PatchEntryState::RolledBack);
    assert!(history.undo_target.is_none());
    assert_eq!(session.source_revision(), 0);
    let temps = fs::read_dir(game.path("erb")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).count();
    assert_eq!(temps, 0);

    // ERH changes suggest a full reload.
    store.fail_rename_at = None;
    let result = apply(&mut session, &store, &[edit("erb/vars.ERH", 1, "#DIM MYVAR", "#DIM MYVAR2")]).unwrap();
    assert_eq!(result.suggested_reload_mode, ReloadErbMode::Full);
}

fn set_state(store: &PatchStore, game_dir: &Path, id: &str, state: &str) {
    let path = store.game_root(game_dir).join("history.json");
    let mut journal: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for entry in journal["entries"].as_array_mut().unwrap() {
        if entry["id"] == id {
            entry["state"] = state.into();
        }
    }
    fs::write(path, serde_json::to_vec(&journal).unwrap()).unwrap();
}

#[test]
fn crash_recovery_resolves_pending_entries() {
    let game = game("PRINTL A\nWAIT");
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    let mut session = load(&game);
    let game_dir = session.game_dir().unwrap().to_owned();
    let original = game.read("erb/test.erb");

    // Crash after every rename: the file matches after_sha256 → Applied. A stray temp file is removed.
    let first = apply(&mut session, &store, &[edit("erb/test.erb", 2, "PRINTL A", "PRINTL B")]).unwrap();
    set_state(&store, &game_dir, &first.entry.id, "pending");
    game.write("erb/.test.erb.emuera-patch-1-1.tmp", b"stray");
    let report = store.recover_pending(&game_dir).unwrap();
    assert_eq!((report.applied, report.removed, report.conflicted, report.temps_removed), (1, 0, 0, 1));
    assert!(!game.path("erb/.test.erb.emuera-patch-1-1.tmp").exists());
    let history = patch_apply::patch_history(&session, &store, None).unwrap();
    assert_eq!(history.entries[0].state, PatchEntryState::Applied);

    // Crash before any rename: the file still has before_sha256 → the entry and its folder disappear.
    let undo_epoch = session.session_epoch();
    patch_apply::undo_patch(&mut session, &store, &UndoPatchRequest { epoch: undo_epoch, entry_id: None }).unwrap();
    let second = apply(&mut session, &store, &[edit("erb/test.erb", 2, "PRINTL A", "PRINTL C")]).unwrap();
    game.write("erb/test.erb", &original);
    set_state(&store, &game_dir, &second.entry.id, "pending");
    let report = store.recover_pending(&game_dir).unwrap();
    assert_eq!((report.applied, report.removed, report.conflicted), (0, 1, 0));
    assert!(!store.game_root(&game_dir).join(&second.entry.id).exists());

    // Anything else → Conflicted.
    let third = apply(&mut session, &store, &[edit("erb/test.erb", 2, "PRINTL A", "PRINTL D")]).unwrap();
    game.write("erb/test.erb", b"@SYSTEM_TITLE\r\nPRINTL elsewhere\r\n");
    set_state(&store, &game_dir, &third.entry.id, "pending");
    assert_eq!(store.recover_pending(&game_dir).unwrap().conflicted, 1);
    let history = patch_apply::patch_history(&session, &store, None).unwrap();
    assert_eq!(history.entries.iter().find(|e| e.id == third.entry.id).unwrap().state, PatchEntryState::Conflicted);

    // A corrupt journal is set aside instead of breaking the history.
    fs::write(store.game_root(&game_dir).join("history.json"), b"{not json").unwrap();
    assert!(patch_apply::patch_history(&session, &store, None).unwrap().entries.is_empty());
    assert!(fs::read_dir(store.game_root(&game_dir)).unwrap().flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("history.json.corrupt-")));
}

#[test]
fn shift_jis_game_file_is_patched_in_place() {
    let game = game("WAIT");
    game.write("erb/kojo.erb", &sjis("@KOJO\r\nPRINTFORML %CALLNAME:TARGETは笑った\r\nRETURN\r\n"));
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    let mut session = load(&game);
    let result = apply(&mut session, &store, &[edit("erb/kojo.erb", 2,
        "PRINTFORML %CALLNAME:TARGETは笑った", "PRINTFORML %CALLNAME:TARGET%は笑った")]).unwrap();
    assert_eq!(result.files[0].encoding, SourceEncoding::Legacy);
    assert_eq!(result.files[0].codepage, "Shift_JIS");
    assert_eq!(game.read("erb/kojo.erb"), sjis("@KOJO\r\nPRINTFORML %CALLNAME:TARGET%は笑った\r\nRETURN\r\n"));
    let error = apply(&mut session, &store, &[edit("erb/kojo.erb", 3, "RETURN", "PRINTL 😀")]).unwrap_err();
    assert_eq!((error.code.as_str(), error.file.as_deref()), ("patch.unencodable", Some("erb/kojo.erb")));
    let p = preview(&session, &[edit("erb/kojo.erb", 3, "RETURN", "PRINTL 😀")]).unwrap();
    assert!(!p.applicable, "encoding check fails at preview time");
}

// ------------------------------------------------------------------------------------------------
// §2.2 batch analysis

#[test]
fn batch_counts_equal_analyze_diagnostic() {
    let game = game(concat!(
        "WAIT\n",
        "@CHECK\n",
        "#DIMS NAMES, 4\n",
        "CALL HELPEER\n",
        "PRINTFORML %CALLNAME:TARGETの番\n",
        "RESULT = FINDELEMENT(FLAG, 0, 1, 2, 3, 4)\n",
        "IF RESULT\n",
        "\tPRINTL x\n",
        "RETURN\n",
        "@HELPER\n",
        "RETURN",
    ));
    let mut session = load(&game);
    let state = session.get_session_state();
    let mut items: Vec<DiagnosticBatchItem> = state.warnings.iter().enumerate().map(|(i, w)| DiagnosticBatchItem {
        key: format!("w{i}"), level: format!("{:?}", w.level), message: w.message.clone(), position: w.position.clone(),
    }).collect();
    let at = |line| Some(ScriptPosition::new("test.erb", line));
    items.push(DiagnosticBatchItem { key: "args".into(), level: "Error".into(), message: "FINDELEMENT関数の引数が多すぎます".into(), position: at(7) });
    items.push(DiagnosticBatchItem { key: "fn".into(), level: "Warn".into(), message: "呼び出し先関数@HELPEERが見つかりません".into(), position: at(5) });
    items.push(DiagnosticBatchItem { key: "none".into(), level: "Warn".into(), message: "その他".into(), position: None });
    let request = DiagnosticBatchRequest { epoch: session.session_epoch(), items: items.clone() };
    let result = diag_batch::analyze_batch(&session, &request).unwrap();
    assert!(!result.truncated);
    assert_eq!(result.source_revision, 0);
    assert_eq!(result.entries.len(), items.len());
    let mut with_fixes = 0;
    for (item, entry) in items.iter().zip(&result.entries) {
        assert_eq!(entry.key, item.key);
        assert_eq!(entry.status, BatchItemStatus::Done);
        let analysis = session.analyze_diagnostic(&item.level, &item.message, item.position.as_ref());
        let (fixes, hints) = diag_batch::quick_fix_counts(&analysis);
        assert_eq!((entry.quick_fix_count, entry.hint_count), (fixes, hints), "{}", item.message);
        assert_eq!(entry.category, analysis.category);
        assert_eq!((&entry.resolved_file, entry.line), (&analysis.resolved_file, analysis.line));
        with_fixes += usize::from(fixes > 0);
    }
    assert!(with_fixes >= 2, "the fixture has quick fixes: {:?}", result.entries);
    // Memoized: a second run gives the same counts.
    let again = diag_batch::analyze_batch(&session, &request).unwrap();
    assert!(again.entries.iter().zip(&result.entries).all(|(a, b)| a.quick_fix_count == b.quick_fix_count));

    assert_eq!(code(diag_batch::analyze_batch(&session, &DiagnosticBatchRequest { epoch: request.epoch + 1, items: Vec::new() })),
        "analysis.epoch_mismatch");
    assert_eq!(code(diag_batch::analyze_batch(&session, &DiagnosticBatchRequest {
        epoch: request.epoch, items: vec![items[0].clone(); diag_batch::MAX_BATCH_ITEMS + 1] })), "analysis.too_many_items");

    // A spent budget skips the rest (a fresh session so nothing is memoized).
    let other = crate::game("WAIT\nCALL NOPE_FN");
    let session2 = load(&other);
    let items2 = vec![DiagnosticBatchItem { key: "k".into(), level: "Warn".into(),
        message: "呼び出し先関数@NOPE_FNが見つかりません".into(), position: at(3) }];
    let skipped = diag_batch::analyze_batch_with_budget(&session2,
        &DiagnosticBatchRequest { epoch: session2.session_epoch(), items: items2 }, Duration::ZERO).unwrap();
    assert!(skipped.truncated);
    assert!(skipped.entries.iter().all(|e| e.status == BatchItemStatus::Skipped && e.quick_fix_count == 0));

    // Apply bumps the revision the batch results are tagged with.
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    apply(&mut session, &store, &[edit("erb/test.erb", 5, "CALL HELPEER", "CALL HELPER")]).unwrap();
    let after = diag_batch::analyze_batch(&session, &request).unwrap();
    assert_eq!(after.source_revision, 1);
}

#[test]
fn new_static_analysis_rules_offer_safe_fixes() {
    use emuera_tauri::diag_analysis::{DiagnosticCategory as Category, QuickFixKind as Fix};
    let game = game(concat!(
        "WAIT\n",                                   // 2
        "@FLOW\n",                                  // 3
        "#DIMS NAMES, 4\n",                         // 4
        "IF FLAG:0\n",                              // 5
        "\tPRINTL a\n",                             // 6
        "\tPRINTL b\n",                             // 7
        "PRINTL after\n",                           // 8
        "FOR LOCAL, 0, 3\n",                        // 9
        "\tIF LOCAL\n",                             // 10
        "\t\tPRINTL c\n",                           // 11
        "NEXT\n",                                   // 12
        "ENDIF\n",                                  // 13
        "PRINTFORML %CALLNAME:TARGETの番\n",        // 14
        "PRINTFORML {FLAG:0の値\n",                  // 15
        "RESULT = FINDELEMENT(FLAG, \"x\", 0, 1, 2)\n", // 16
        "RESULT = FINDELEMENT(NAMES, 3)\n",         // 17
        "RETURN\n",                                 // 18
        "@ORPHAN\n",                                // 19
        "PRINTL x\n",                               // 20
        "ENDIF\n",                                  // 21
        "RETURN",                                   // 22
    ));
    let session = load(&game);
    let at = |message: &str, line| session.analyze_diagnostic("error", message, Some(&ScriptPosition::new("test.erb", line)));
    let edits = |a: &emuera_tauri::diag_analysis::DiagnosticAnalysis| a.quick_fixes.iter()
        .filter_map(|f| f.edit.as_ref().map(|e| e.replacement.clone())).collect::<Vec<_>>();

    let unclosed = at("IFに対応するENDIFが見つかりません", 5);
    assert_eq!(unclosed.category, Category::ControlFlow);
    assert_eq!(edits(&unclosed), ["ENDIF\nPRINTL after"], "inserted where the indentation ends");

    let mismatch = at("対応するFORのないNEXTです", 12);
    assert_eq!(mismatch.category, Category::ControlFlow);
    assert!(mismatch.quick_fixes.iter().any(|f| f.kind == Fix::ShowDefinition && f.label.contains("10 行目")));
    assert_eq!(edits(&mismatch), ["\tENDIF\nNEXT"]);

    let orphan = at("対応するIFのないENDIFです", 21);
    assert_eq!(edits(&orphan), [""], "an orphan closer can be deleted");

    let percent = at("'%'が使われましたが対応する'%'が見つかりません", 14);
    assert_eq!(edits(&percent).last().unwrap(), "PRINTFORML %CALLNAME:TARGET%の番");
    let brace = at("'{'が使われましたが対応する'}'が見つかりません", 15);
    assert_eq!(edits(&brace).last().unwrap(), "PRINTFORML {FLAG:0}の値");

    let args = at("FINDELEMENT関数の引数が多すぎます", 16);
    assert_eq!(args.quick_fixes[0].kind, Fix::Signature);
    assert_eq!(edits(&args), ["RESULT = FINDELEMENT(FLAG, \"x\", 0, 1)"]);
    assert!(args.quick_fixes.iter().any(|f| f.label.contains("整数配列ですが、検索値が文字列")));
    let str_search = at("FINDELEMENT関数の引数が多すぎます", 17);
    assert!(str_search.quick_fixes.iter().any(|f| f.label.contains("文字列配列ですが、検索値が数値")));
}

// ------------------------------------------------------------------------------------------------
// §2.4 editor opener

#[test]
fn template_tokens_are_split_before_substitution() {
    let parsed = editor_open::parse_template(r#"code -g "{file}:{line}:{column}" --label "a ""b"" {{x}}""#).unwrap();
    assert_eq!(parsed.program, "code");
    for file in [r"C:\Games\My Game\erb\a b.erb", r#"C:\x\"quoted"\a.erb"#, r"C:\x\a&b|c;d.erb", "/g/$(rm -rf ~)/`x`.erb", "/g/{{line}}/{file}.erb"] {
        let args = parsed.expand(&Substitutions { file: file.into(), line: 12, column: 3, dir: "/g".into() });
        assert_eq!(args, ["-g".to_owned(), format!("{file}:12:3"), "--label".into(), "a \"b\" {x}".into()], "{file}");
    }
    let code_of = |template: &str| editor_open::parse_template(template).unwrap_err().code;
    assert_eq!(code_of(r#"code "{file}"#), "editor.template_invalid", "unbalanced quote");
    assert_eq!(code_of("code {nope}"), "editor.template_invalid", "unknown placeholder");
    assert_eq!(code_of("{file} -g"), "editor.template_invalid", "placeholder in the program");
    assert_eq!(code_of("code }"), "editor.template_invalid");
    assert_eq!(code_of(""), "editor.template_invalid");
    assert_eq!(code_of(&format!("code {}", "x".repeat(1100))), "editor.template_invalid");
    let dir_only = editor_open::parse_template("ed {dir}").unwrap();
    assert_eq!(dir_only.expand(&Substitutions { file: "f".into(), line: 1, column: 1, dir: "/a b".into() }), ["/a b"]);
}

#[test]
fn shells_and_unsafe_batch_arguments_are_refused() {
    for program in ["cmd", "CMD.EXE", r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", "pwsh", "/bin/sh", "bash",
        "wscript", "cscript.exe", "mshta", "rundll32", "regsvr32", "osascript", "/usr/bin/env", "start", "xargs", "zsh", "fish", "dash"]
    {
        assert_eq!(editor_open::check_program_allowed(Path::new(program)).unwrap_err().code, "editor.shell_forbidden", "{program}");
    }
    assert!(editor_open::check_program_allowed(Path::new(r"C:\Program Files\Microsoft VS Code\Code.exe")).is_ok());
    assert!(editor_open::is_batch_program(Path::new(r"C:\x\code.CMD")) && editor_open::is_batch_program(Path::new("x.bat")));
    assert!(!editor_open::is_batch_program(Path::new("code.exe")));
    for arg in ["a&b", "50%", "x!", "a^b", "a|b", "<x>", "q\"", "a\r\nb"] {
        assert_eq!(editor_open::check_batch_args([arg]).unwrap_err().code, "editor.unsafe_argument", "{arg:?}");
    }
    assert!(editor_open::check_batch_args(["-g", r"C:\Games\My Game\a.erb:3:1"]).is_ok());

    // Windows PATH × PATHEXT resolution finds `code.cmd`, never scripts outside the allow-list.
    let bin = TempDir::new("bin");
    bin.write("code.cmd", b"@echo off");
    bin.write("editor.ps1", b"");
    bin.write("vim.exe", b"");
    let path = std::env::join_paths([bin.0.clone()]).unwrap();
    let pathext = ".COM;.EXE;.BAT;.CMD;.PS1;.VBS";
    assert_eq!(editor_open::resolve_program_with("code", Some(&path), Some(pathext), true), Some(bin.path("code.cmd")));
    assert_eq!(editor_open::resolve_program_with("vim", Some(&path), Some(pathext), true), Some(bin.path("vim.exe")));
    assert_eq!(editor_open::resolve_program_with("editor", Some(&path), Some(pathext), true), None);
    assert_eq!(editor_open::resolve_program_with("editor.ps1", Some(&path), Some(pathext), true), None);
    assert_eq!(editor_open::resolve_program_with("missing", Some(&path), Some(pathext), true), None);
    assert_eq!(editor_open::resolve_program_with("sub/code", Some(&path), Some(pathext), true), None);
}

#[derive(Default)]
struct Recorder(Vec<(PathBuf, Vec<String>, PathBuf)>);

impl Launcher for Recorder {
    fn launch(&mut self, program: &Path, args: &[String], cwd: &Path) -> std::io::Result<()> {
        self.0.push((program.to_owned(), args.to_vec(), cwd.to_owned()));
        Ok(())
    }
}

#[test]
fn open_source_location_passes_the_path_as_one_argument() {
    let game = game("WAIT");
    game.write("erb/a b&c $(x).erb", b"@X\r\n");
    game.write("erb/save.sav", b"x");
    let session = load(&game);
    let epoch = session.session_epoch();
    let exe = std::env::current_exe().unwrap();
    let settings = EditorSettings { command_template: Some(format!(r#""{}" --goto "{{file}}:{{line}}:{{column}}""#, exe.display())) };
    let request = |file: &str| OpenSourceLocationRequest { epoch, file: file.into(), line: Some(7), column: None };
    let mut recorder = Recorder::default();
    let result = editor_open::open_location(&session, &settings, &request("erb/a b&c $(x).erb"), &mut recorder).unwrap();
    assert_eq!((result.opener, result.line_honored), (OpenerKind::Template, true));
    let (program, args, cwd) = &recorder.0[0];
    assert_eq!(program, &exe);
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], "--goto");
    assert!(args[1].ends_with("a b&c $(x).erb:7:1"), "{}", args[1]);
    assert!(!args[1].starts_with(r"\\?\"), "verbatim prefix stripped: {}", args[1]);
    assert_eq!(cwd, session.game_dir().unwrap());

    let open_code = |file: &str| editor_open::open_location(&session, &settings, &request(file), &mut Recorder::default()).unwrap_err().code;
    assert_eq!(open_code("../outside.erb"), "editor.path_rejected");
    assert_eq!(open_code("erb/missing.erb"), "editor.not_found");
    assert_eq!(open_code("erb/save.sav"), "editor.path_rejected");
    let stale = OpenSourceLocationRequest { epoch: epoch + 1, file: "erb/test.erb".into(), line: None, column: None };
    assert_eq!(editor_open::open_location(&session, &settings, &stale, &mut Recorder::default()).unwrap_err().code, "editor.epoch_mismatch");
    let shell = EditorSettings { command_template: Some("cmd /C notepad {file}".into()) };
    assert_eq!(editor_open::open_location(&session, &shell, &request("erb/test.erb"), &mut Recorder::default()).unwrap_err().code,
        "editor.shell_forbidden");

    // No template: OS default association, line not honored.
    let mut recorder = Recorder::default();
    match editor_open::open_location(&session, &EditorSettings::default(), &request("erb/test.erb"), &mut recorder) {
        Ok(result) => {
            assert_eq!((result.opener, result.line_honored), (OpenerKind::OsDefault, false));
            assert_eq!(recorder.0[0].1.len(), 1, "only the path");
            if cfg!(windows) {
                assert!(recorder.0[0].0.ends_with("explorer.exe"));
            }
        }
        Err(error) => assert!(!cfg!(windows) && error.code == "editor.program_not_found"),
    }
}

#[test]
fn editor_settings_are_validated_and_persisted() {
    let app_data = TempDir::new("appdata");
    assert_eq!(editor_open::load_settings(&app_data.0), EditorSettings::default());
    let bad = |template: &str| editor_open::store_settings(&app_data.0, &EditorSettings { command_template: Some(template.into()) }).unwrap_err().code;
    assert_eq!(bad(r#"code "{file}"#), "editor.template_invalid");
    assert_eq!(bad("powershell -c {file}"), "editor.shell_forbidden");
    assert_eq!(bad("surely-not-an-installed-editor-xyz {file}"), "editor.program_not_found");
    let exe = std::env::current_exe().unwrap();
    let good = EditorSettings { command_template: Some(format!(r#"  "{}" "{{file}}"  "#, exe.display())) };
    let saved = editor_open::store_settings(&app_data.0, &good).unwrap();
    assert_eq!(saved.command_template.as_deref(), Some(format!(r#""{}" "{{file}}""#, exe.display()).as_str()));
    assert_eq!(editor_open::load_settings(&app_data.0), saved);
    let cleared = editor_open::store_settings(&app_data.0, &EditorSettings { command_template: Some("   ".into()) }).unwrap();
    assert_eq!(cleared, EditorSettings::default());
}

#[test]
fn ipc_error_from_string_is_internal() {
    let error = IpcError::from("boom".to_owned());
    assert_eq!((error.code.as_str(), error.message.code.as_str(), error.message.fallback_ja.as_str(), error.retryable), ("internal", "internal", "boom", false));
    let json = serde_json::to_value(IpcError::new("patch.mismatch", vec!["ERB/A.ERB".into(), "3".into()], "x").with_file("ERB/A.ERB")).unwrap();
    assert_eq!(json["code"], "patch.mismatch");
    assert_eq!(json["message"]["params"][1], "3");
    assert_eq!(json["file"], "ERB/A.ERB");
    assert_eq!(json["retryable"], false);
    assert!(serde_json::to_value(IpcError::from(String::new())).unwrap().get("file").is_none());
}

#[test]
fn patch_apply_then_differential_reload_clears_dirty_sources_and_invalidates_batch_memo() {
    use emuera_tauri::erb_reload::ReloadOutcome;

    let game = game("WAIT\n@HELPER\nRETURN\n@NEXT\nCALL HELPEER\nRETURN");
    let app_data = TempDir::new("appdata");
    let store = PatchStore::new(&app_data.0);
    let mut session = load(&game);
    let initial_epoch = session.session_epoch();
    let initial_generation = session.program_generation();

    let batch_req = DiagnosticBatchRequest {
        epoch: initial_epoch,
        items: vec![DiagnosticBatchItem {
            key: "pre-post-reload".into(),
            level: "Warn".into(),
            message: "呼び出し先関数@HELPEERが見つかりません".into(),
            position: Some(ScriptPosition::new("test.erb", 6)),
        }],
    };
    let before_batch = diag_batch::analyze_batch(&session, &batch_req).unwrap();
    assert_eq!(before_batch.entries.len(), 1);
    assert_eq!(before_batch.entries[0].status, BatchItemStatus::Done);
    assert!(before_batch.entries[0].quick_fix_count >= 1);

    let applied = apply(&mut session, &store, &[edit("erb/test.erb", 6, "CALL HELPEER", "CALL HELPER")]).unwrap();
    assert_eq!(applied.source_revision, 1);
    let mid_snapshot = session.get_session_state();
    assert_eq!(mid_snapshot.source_revision, 1);
    assert_eq!(mid_snapshot.dirty_sources, vec!["erb/test.erb".to_owned()]);

    let reload = session.reload_erb_with(ReloadErbMode::Differential);
    assert_eq!(reload.report.outcome, ReloadOutcome::Differential);
    assert!(reload.snapshot.dirty_sources.is_empty());
    assert!(session.dirty_sources().is_empty());
    assert_eq!(session.session_epoch(), initial_epoch);
    assert!(session.program_generation() > initial_generation);

    let after_batch = diag_batch::analyze_batch(&session, &batch_req).unwrap();
    assert_eq!(after_batch.entries.len(), 1);
    assert_eq!(after_batch.entries[0].status, BatchItemStatus::Done);
    assert_eq!(after_batch.entries[0].quick_fix_count, 0);
}
