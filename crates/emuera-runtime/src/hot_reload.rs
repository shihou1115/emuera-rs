//! Differential ERB hot reload (docs/V0_1_8_CONTRACTS.md §3.3 / §3.4).
//!
//! [`SourceFingerprint`] records the bytes a game was loaded from. A reload hashes them again;
//! when only existing `.ERB` files changed, the whole ERB program is rebuilt next to the running
//! one and swapped in only if every `LabelId`, `LineId` and private slot held by the interpreter
//! stays meaningful. A rejected candidate has no side effect.

use crate::process::RuntimeGame;
use crate::state::{CallFrame, ProcessState};
use emuera_core::{
    DiagnosticSink, EmueraError, RenameMap, ScriptPosition, Warning, WarningLevel, ci_join,
    discover_files, discover_files_prioritized,
};
use emuera_data::VariableData;
use emuera_script::{
    DeclarationDiff, ErbLoadOptions, ErbLoader, ErbSourceFile, FunctionLabel, HeaderFileLoader,
    IdentifierDictionary, InstructionNode, LabelId, LineKind, LogicalLine, Program,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Erb,
    Erh,
    /// Game data: `.CSV`, `.ALS`, `.ERD`.
    Csv,
    /// `*.config`, `setting.json` and `_Replace.csv`.
    Config,
}

type SourceHash = [u8; 32];

/// SHA-256 of every file the loader read, keyed by `/`-separated game-relative path, plus the
/// diagnostics of that load.
#[derive(Debug, Clone)]
pub struct SourceFingerprint {
    files: BTreeMap<String, (SourceKind, SourceHash)>,
    load_warnings: Vec<Warning>,
}

struct SourceEntry {
    key: String,
    kind: SourceKind,
    path: PathBuf,
}

struct SourceChange {
    key: String,
    kind: SourceKind,
    /// Added or removed, as opposed to edited.
    set_changed: bool,
}

impl SourceFingerprint {
    pub fn capture(game: &RuntimeGame, load_warnings: Vec<Warning>) -> Result<Self, EmueraError> {
        let entries = source_entries(game)?;
        let hashes = emuera_core::parallel::map_ordered(&entries, |entry| {
            std::fs::read(&entry.path)
                .map(|bytes| SourceHash::from(Sha256::digest(&bytes)))
                .map_err(|e| EmueraError::exe(format!("{}: {e}", entry.path.display())))
        });
        let mut files = BTreeMap::new();
        for (entry, hash) in entries.into_iter().zip(hashes) {
            files.insert(entry.key, (entry.kind, hash?));
        }
        Ok(Self { files, load_warnings })
    }

    /// Diagnostics of the load this fingerprint describes.
    pub fn load_warnings(&self) -> &[Warning] {
        &self.load_warnings
    }

    fn changes_to(&self, newer: &Self) -> Vec<SourceChange> {
        let keys: BTreeSet<&String> = self.files.keys().chain(newer.files.keys()).collect();
        keys.into_iter()
            .filter_map(|key| {
                let (old, new) = (self.files.get(key), newer.files.get(key));
                if old.map(|f| f.1) == new.map(|f| f.1) {
                    return None;
                }
                let kind = new.or(old)?.0;
                Some(SourceChange { key: key.clone(), kind, set_changed: old.is_none() || new.is_none() })
            })
            .collect()
    }
}

fn relative_key(game: &RuntimeGame, path: &Path) -> String {
    match path.strip_prefix(&game.game_dir) {
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        // A config file in a separate save folder.
        Err(_) => format!("save:{}", path.file_name().unwrap_or_default().to_string_lossy()),
    }
}

fn source_entries(game: &RuntimeGame) -> Result<Vec<SourceEntry>, EmueraError> {
    let config = &game.config;
    let csv_dir = ci_join(&game.game_dir, "csv");
    let erb_dir = ci_join(&game.game_dir, "erb");
    let mut found: Vec<(PathBuf, SourceKind)> = Vec::new();

    for path in ErbLoader::collect_erb_paths(&erb_dir, config.search_subdirectory, config.sort_with_filename)? {
        found.push((path, SourceKind::Erb));
    }
    let headers = discover_files_prioritized(
        &erb_dir, "ERH", None, config.search_subdirectory, config.sort_with_filename, true,
    )?;
    found.extend(headers.into_iter().map(|(_, path)| (path, SourceKind::Erh)));
    let erd = discover_files(&erb_dir, "ERD", None, config.search_subdirectory, true)?;
    found.extend(erd.into_iter().map(|(_, path)| (path, SourceKind::Csv)));

    let replace_csv = ci_join(&csv_dir, "_Replace.csv");
    for extension in ["CSV", "ALS", "ERD"] {
        for (_, path) in discover_files(&csv_dir, extension, None, true, true)? {
            let kind = if path == replace_csv { SourceKind::Config } else { SourceKind::Csv };
            found.push((path, kind));
        }
    }
    let resources = ci_join(&game.game_dir, "resources");
    if resources.is_dir() {
        let csv = discover_files(&resources, "CSV", None, true, true)?;
        found.extend(csv.into_iter().map(|(_, path)| (path, SourceKind::Csv)));
    }

    // Every place `Config::load_from_dir` / `SettingJson` may read from.
    let mut config_files = vec![ci_join(&game.game_dir, "setting.json")];
    let config_dirs = [Some(game.game_dir.as_path()), Some(csv_dir.as_path()), game.save_dir.as_deref()];
    for dir in config_dirs.into_iter().flatten() {
        for name in ["emuera.config", "_default.config", "default.config", "_fixed.config", "fixed.config"] {
            config_files.push(ci_join(dir, name));
        }
    }
    found.extend(config_files.into_iter().filter(|p| p.is_file()).map(|p| (p, SourceKind::Config)));

    Ok(found
        .into_iter()
        .map(|(path, kind)| SourceEntry { key: relative_key(game, &path), kind, path })
        .collect())
}

/// Why a differential reload cannot be applied to the running game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapRejection {
    ErhChanged,
    CsvChanged,
    ConfigChanged,
    FileSetChanged,
    DeclarationChanged,
    CharaDataChanged,
    SignatureChanged,
    PrivateDimChanged,
    ActiveFrame,
    Internal,
}

#[derive(Debug)]
pub enum HotReloadOutcome {
    /// No source byte changed.
    NoChanges,
    /// The new program is running.
    Swapped {
        fingerprint: SourceFingerprint,
        /// Names of the labels whose bodies were replaced.
        swapped_functions: Vec<String>,
        /// Diagnostics of the new program's load.
        warnings: Vec<Warning>,
    },
    /// The new sources have new load errors; the old program is still running.
    ParseError { new_warnings: Vec<Warning> },
    /// The change needs a full reboot. Nothing was modified.
    Rejected {
        reason: SwapRejection,
        blocking_functions: Vec<String>,
        /// Cause of [`SwapRejection::Internal`].
        detail: Option<String>,
    },
}

#[derive(Debug)]
pub struct HotReload {
    /// Changed source files (game data and scripts, not config files), sorted.
    pub changed_files: Vec<String>,
    pub outcome: HotReloadOutcome,
}

/// A program built from the current sources, not yet running.
pub struct Candidate {
    program: Program,
    idents: IdentifierDictionary,
    warnings: Vec<Warning>,
}

/// Result of checking a [`Candidate`] against the running game (§3.4 rules 1–5).
#[derive(Debug)]
pub enum Verdict {
    /// Safe to swap; the labels whose bodies differ.
    Swap(Vec<LabelId>),
    ParseError(Vec<Warning>),
    Reject {
        reason: SwapRejection,
        blocking_functions: Vec<String>,
    },
}

fn rejected(reason: SwapRejection) -> HotReloadOutcome {
    HotReloadOutcome::Rejected { reason, blocking_functions: Vec::new(), detail: None }
}

fn internal(detail: impl ToString) -> HotReloadOutcome {
    HotReloadOutcome::Rejected {
        reason: SwapRejection::Internal,
        blocking_functions: Vec::new(),
        detail: Some(detail.to_string()),
    }
}

/// §3.3: which change forces a full reboot before a candidate is even built.
fn classify(changes: &[SourceChange]) -> Option<SwapRejection> {
    let any = |kind| changes.iter().any(|c| c.kind == kind);
    if any(SourceKind::Csv) {
        Some(SwapRejection::CsvChanged)
    } else if any(SourceKind::Config) {
        Some(SwapRejection::ConfigChanged)
    } else if any(SourceKind::Erh) {
        Some(SwapRejection::ErhChanged)
    } else if changes.iter().any(|c| c.set_changed) {
        Some(SwapRejection::FileSetChanged)
    } else {
        None
    }
}

pub(crate) fn hot_reload(game: &mut RuntimeGame, state: &ProcessState, baseline: &SourceFingerprint) -> HotReload {
    let mut current = match SourceFingerprint::capture(game, Vec::new()) {
        Ok(current) => current,
        Err(e) => return HotReload { changed_files: Vec::new(), outcome: internal(e) },
    };
    let changes = baseline.changes_to(&current);
    let changed_files = changes
        .iter()
        .filter(|c| c.kind != SourceKind::Config || c.key.to_ascii_lowercase().ends_with(".csv"))
        .map(|c| c.key.clone())
        .collect();
    let done = |outcome| HotReload { changed_files, outcome };
    if changes.is_empty() {
        return done(HotReloadOutcome::NoChanges);
    }
    if let Some(reason) = classify(&changes) {
        return done(rejected(reason));
    }

    // The candidate only reads `game`, so a panic inside the loader leaves it intact.
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // Hash exactly the bytes that are parsed, so a save in between is seen by the next reload.
        let (sources, hashes) = read_erb_sources(game)?;
        current.files.extend(hashes.into_iter().map(|(key, hash)| (key, (SourceKind::Erb, hash))));
        build_candidate(game, &sources)
    }));
    let candidate = match built {
        Ok(Ok(candidate)) => candidate,
        Ok(Err(e)) => return done(internal(e)),
        Err(_) => return done(internal("candidate load panicked")),
    };

    match check_candidate(game, state, &baseline.load_warnings, &candidate) {
        Verdict::ParseError(new_warnings) => done(HotReloadOutcome::ParseError { new_warnings }),
        Verdict::Reject { reason, blocking_functions } => {
            done(HotReloadOutcome::Rejected { reason, blocking_functions, detail: None })
        }
        Verdict::Swap(changed) => {
            let mut seen = BTreeSet::new();
            let swapped_functions = changed
                .iter()
                .map(|&id| candidate.program.get_label(id).name.to_string())
                .filter(|name| seen.insert(name.clone()))
                .collect();
            // Data files were not re-read: keep their load diagnostics in the new baseline.
            current.load_warnings =
                baseline.load_warnings.iter().filter(|w| !is_script_warning(w)).cloned().collect();
            current.load_warnings.extend(candidate.warnings.iter().cloned());
            let old = game.swap_program(candidate.program, candidate.idents);
            // Freeing millions of lines takes a while; do it off the session thread.
            std::thread::spawn(move || {
                drop(old);
                emuera_core::reclaim_memory();
            });
            done(HotReloadOutcome::Swapped {
                fingerprint: current,
                swapped_functions,
                warnings: candidate.warnings,
            })
        }
    }
}

/// True for diagnostics that loading the scripts (`.ERB` / `.ERH`) produces again.
pub fn is_script_warning(warning: &Warning) -> bool {
    warning.position.as_ref().is_some_and(|position| {
        let name = position.filename.to_ascii_lowercase();
        name.ends_with(".erb") || name.ends_with(".erh")
    })
}

type ErbSources = (Vec<ErbSourceFile>, Vec<(String, SourceHash)>);

/// Reads every ERB file of the game, in loader order, with the hash of the bytes read.
pub fn read_erb_sources(game: &RuntimeGame) -> Result<ErbSources, EmueraError> {
    let config = &game.config;
    let erb_dir = ci_join(&game.game_dir, "erb");
    let paths = ErbLoader::collect_erb_paths(&erb_dir, config.search_subdirectory, config.sort_with_filename)?;
    let mut sources = Vec::with_capacity(paths.len());
    let mut hashes = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = std::fs::read(&path)
            .map_err(|e| EmueraError::exe(format!("ERB読み込み失敗 {}: {e}", path.display())))?;
        hashes.push((relative_key(game, &path), SourceHash::from(Sha256::digest(&bytes))));
        sources.push(ErbSourceFile::from_bytes(&erb_dir, &path, &bytes, config.use_language));
    }
    Ok((sources, hashes))
}

/// Runs the normal ERH + ERB load against a fresh dictionary and variable store. The running
/// game's variables are never handed to the loader.
pub fn build_candidate(game: &RuntimeGame, sources: &[ErbSourceFile]) -> Result<Candidate, EmueraError> {
    let config = &game.config;
    let csv_dir = ci_join(&game.game_dir, "csv");
    let erb_dir = ci_join(&game.game_dir, "erb");
    let rename = if config.use_rename_file {
        RenameMap::load_from_file(&ci_join(&csv_dir, "_Rename.csv"), config.use_language)?
    } else {
        RenameMap::default()
    };
    let mut diag = DiagnosticSink::new(game.diag.min_level, game.diag.analysis_mode);
    let mut vars = VariableData::new(game.var_data.game_base.clone(), &game.constant, &game.replace);
    let mut idents = IdentifierDictionary::new(config, &game.constant);
    let header = HeaderFileLoader::load_header_files(
        &erb_dir, config, &game.replace, &rename, &game.constant, &mut vars, &mut idents, &mut diag,
    )?;
    if header.had_error {
        return Err(EmueraError::exe("script loading reported errors"));
    }
    let options = ErbLoadOptions {
        debug_mode: game.debug_mode,
        analysis_mode: game.diag.analysis_mode,
        force_reduce_all: false,
        keep_bodies_unpacked: false,
    };
    let program = ErbLoader::load_erb_sources(
        sources, config, &game.replace, &rename, &game.constant, &mut vars, &mut idents, &mut diag, options,
    )?;
    Ok(Candidate { program, idents, warnings: diag.drain() })
}

/// Applies §3.4 rules 1–5 in order. The first failure decides.
pub fn check_candidate(
    game: &RuntimeGame, state: &ProcessState, load_warnings: &[Warning], candidate: &Candidate,
) -> Verdict {
    let (old, new) = (&game.program, &candidate.program);
    if let Some(new_warnings) = new_load_errors(old, new, load_warnings, &candidate.warnings) {
        return Verdict::ParseError(new_warnings);
    }
    let reject = |reason, blocking_functions| Verdict::Reject { reason, blocking_functions };
    match game.idents.declaration_diff(&candidate.idents) {
        DeclarationDiff::Same => {}
        DeclarationDiff::CharaDataOnly => return reject(SwapRejection::CharaDataChanged, Vec::new()),
        DeclarationDiff::Changed => return reject(SwapRejection::DeclarationChanged, Vec::new()),
    }
    if let Some(names) = signature_changes(old, new) {
        return reject(SwapRejection::SignatureChanged, names);
    }
    let pairs = || old.labels.iter().zip(&new.labels).enumerate();
    let changed: Vec<LabelId> = pairs()
        .filter(|(_, (a, b))| !same_body(a, b))
        .map(|(index, _)| LabelId(index))
        .collect();
    let active = active_labels(state);
    let blocking: Vec<String> = changed
        .iter()
        .filter(|id| active.contains(id))
        .map(|&id| old.get_label(id).name.to_string())
        .collect();
    if !blocking.is_empty() {
        return reject(SwapRejection::ActiveFrame, blocking);
    }
    // Checked for every label: a `#DIM` or `#LOCALSIZE` edit leaves the lines untouched.
    let blocking: Vec<String> = pairs()
        .filter(|(_, (a, b))| !same_private_storage(a, b))
        .map(|(_, (a, _))| a.name.to_string())
        .collect();
    if !blocking.is_empty() {
        return reject(SwapRejection::PrivateDimChanged, blocking);
    }
    Verdict::Swap(changed)
}

/// Drops line numbers from a message, so an error that only moved is not a new one.
fn without_line_numbers(message: &str) -> String {
    const MARK: &str = "行目";
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = rest.find(MARK) {
        out.push_str(rest[..at].trim_end_matches(|c: char| c.is_ascii_digit()));
        out.push_str(MARK);
        rest = &rest[at + MARK.len()..];
    }
    out.push_str(rest);
    out
}

/// Items of `new` whose key `old` does not have, counting duplicates.
fn added<'a, T, K: Hash + Eq>(old: &[T], new: &'a [T], key: impl Fn(&T) -> K) -> Vec<&'a T> {
    let mut counts: HashMap<K, usize> = HashMap::new();
    for item in old {
        *counts.entry(key(item)).or_default() += 1;
    }
    new.iter()
        .filter(|item| match counts.get_mut(&key(item)) {
            Some(n) if *n > 0 => {
                *n -= 1;
                false
            }
            _ => true,
        })
        .collect()
}

struct BrokenLine {
    label: String,
    message: String,
    position: ScriptPosition,
}

/// Labels and lines the loader marked as broken. Catches errors hidden by `DisplayWarningLevel`.
fn broken_lines(program: &Program) -> Vec<BrokenLine> {
    let mut out = Vec::new();
    let mut push = |label: &FunctionLabel, message: &str, position: ScriptPosition| {
        out.push(BrokenLine { label: label.key.to_string(), message: without_line_numbers(message), position });
    };
    for label in &program.labels {
        if label.is_error {
            push(label, label.err_message().unwrap_or_default(), label.position.to_position());
        }
        // Checked without decoding packed bodies, which mostly have no broken line.
        if !label.has_error_lines() {
            continue;
        }
        for (index, line) in label.lines().iter().enumerate() {
            if line.is_error() {
                let message = match &line.kind {
                    LineKind::Instruction(node) => node.err_message().unwrap_or_default(),
                    LineKind::Invalid(invalid) => &invalid.message,
                    LineKind::GotoLabel(goto) => &goto.name,
                };
                push(label, message, label.line_position(index));
            }
        }
    }
    out
}

/// `Some(new diagnostics)` when the candidate has an error the running load did not have.
fn new_load_errors(
    old: &Program, new: &Program, old_warnings: &[Warning], new_warnings: &[Warning],
) -> Option<Vec<Warning>> {
    let warning_key = |w: &Warning| {
        (w.position.as_ref().map(|p| p.filename.to_string()), w.level, without_line_numbers(&w.message))
    };
    let (old_broken, new_broken) = (broken_lines(old), broken_lines(new));
    let broken = added(&old_broken, &new_broken, |b| (b.label.clone(), b.message.clone()));
    let mut fresh: Vec<Warning> =
        added(old_warnings, new_warnings, warning_key).into_iter().cloned().collect();
    let has_error = fresh.iter().any(|w| w.level >= WarningLevel::Error);
    if !has_error && broken.is_empty() {
        return None;
    }
    if !has_error {
        fresh.extend(broken.into_iter().map(|b| Warning {
            message: b.message.clone(),
            position: Some(b.position.clone()),
            level: WarningLevel::Error,
        }));
    }
    Some(fresh)
}

fn same_signature(a: &FunctionLabel, b: &FunctionLabel) -> bool {
    a.name == b.name
        && a.key == b.key
        && a.params == b.params
        && a.method_return_type == b.method_return_type
        && a.is_event == b.is_event
        && a.is_system == b.is_system
        && a.is_only == b.is_only
        && a.is_pri == b.is_pri
        && a.is_later == b.is_later
        && a.is_single == b.is_single
        && a.is_overloaded == b.is_overloaded
        && a.is_error == b.is_error
        && a.is_invalid_label == b.is_invalid_label
        && a.file_order == b.file_order
}

/// Rule 3, `LabelId` isomorphism: `Some(offending names)` when it does not hold.
fn signature_changes(old: &Program, new: &Program) -> Option<Vec<String>> {
    if old.labels.len() == new.labels.len()
        && old.labels.iter().zip(&new.labels).all(|(a, b)| same_signature(a, b))
        && old.event_labels == new.event_labels
        && old.non_event_labels == new.non_event_labels
        && old.overloads == new.overloads
    {
        return None;
    }
    // Added / removed / renamed labels first; otherwise the ones that differ in place.
    let names_of = |p: &Program| p.labels.iter().map(|l| l.name.to_string()).collect::<Vec<_>>();
    let (old_names, new_names) = (names_of(old), names_of(new));
    let mut names: BTreeSet<String> = added(&old_names, &new_names, String::clone)
        .into_iter()
        .chain(added(&new_names, &old_names, String::clone))
        .cloned()
        .collect();
    if names.is_empty() {
        names = old
            .labels
            .iter()
            .zip(&new.labels)
            .filter(|(a, b)| !same_signature(a, b))
            .map(|(a, _)| a.name.to_string())
            .collect();
    }
    Some(names.into_iter().collect())
}

/// Instruction IR equality that ignores source line numbers and lazily parsed argument caches.
fn same_body(a: &FunctionLabel, b: &FunctionLabel) -> bool {
    if a.line_count() != b.line_count() || a.goto_labels() != b.goto_labels() {
        return false;
    }
    // Both still packed: compare the packed forms, which leave line numbers and the arguments
    // parsed since loading out, instead of decoding every body of both programs. Bodies that
    // already ran, and broken lines (their messages hold line numbers), go line by line.
    if let (Some(x), Some(y)) = (a.packed_body(), b.packed_body())
        && !x.has_errors()
        && !y.has_errors()
        && let Some(same) = x.same_instructions(y)
    {
        return same;
    }
    let (a_buf, b_buf) = (a.raw_arg_buf(), b.raw_arg_buf());
    a.lines().iter().zip(b.lines()).all(|(x, y)| same_line(x, a_buf, y, b_buf))
}

fn same_line(a: &LogicalLine, a_buf: &str, b: &LogicalLine, b_buf: &str) -> bool {
    match (&a.kind, &b.kind) {
        (LineKind::Instruction(x), LineKind::Instruction(y)) => same_instruction(x, a_buf, y, b_buf),
        (LineKind::GotoLabel(x), LineKind::GotoLabel(y)) => x == y,
        (LineKind::Invalid(x), LineKind::Invalid(y)) => {
            x.raw == y.raw && without_line_numbers(&x.message) == without_line_numbers(&y.message)
        }
        _ => false,
    }
}

fn same_instruction(a: &InstructionNode, a_buf: &str, b: &InstructionNode, b_buf: &str) -> bool {
    a.code == b.code
        && a.is_error == b.is_error
        && a.jump_to_line() == b.jump_to_line()
        && a.jump_to_end() == b.jump_to_end()
        && a.jump_to_label() == b.jump_to_label()
        && a.jump_to_event() == b.jump_to_event()
        && a.case_jumps() == b.case_jumps()
        && a.err_message().map(without_line_numbers) == b.err_message().map(without_line_numbers)
        && a.raw_arg(a_buf) == b.raw_arg(b_buf)
        // `a` is the running program: it may have parsed a line on first use (including one
        // without argument text, such as `INPUT`) that the fresh candidate has not.
        && match (a.arg.get(), b.arg.get()) {
            (Some(x), Some(y)) => x == y,
            (_, new) => new.is_none(),
        }
}

/// Rule 5: private `#DIM`s (in slot order) and `LOCAL` / `ARG` sizes, which size live storage.
fn same_private_storage(a: &FunctionLabel, b: &FunctionLabel) -> bool {
    a.private_vars().iter().eq(b.private_vars().iter())
        && a.local_length() == b.local_length()
        && a.locals_length() == b.locals_length()
        && a.arg_length() == b.arg_length()
        && a.args_length() == b.args_length()
}

/// Every label a call frame (current or backed up) can resume inside.
fn active_labels(state: &ProcessState) -> BTreeSet<LabelId> {
    fn collect(frames: &[CallFrame], out: &mut BTreeSet<LabelId>) {
        for frame in frames {
            out.insert(frame.top_label);
            out.insert(frame.current_label);
            out.extend(frame.return_address.map(|a| a.label));
            out.extend(frame.event.as_ref().and_then(|cursor| cursor.current()));
        }
    }
    let mut out = BTreeSet::new();
    collect(state.frames(), &mut out);
    if !state.frames().is_empty() {
        out.extend(state.current_line().map(|line| line.label));
    }
    // SAVEGAME / LOADGAME screens keep the interrupted stack aside.
    if state.backup_depth() > 0 {
        let mut backups = state.clone();
        while backups.restore_backup() {
            collect(backups.frames(), &mut out);
            out.extend(backups.current_line().map(|line| line.label));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_errors_compare_equal() {
        assert_eq!(
            without_line_numbers("関数@Aは既にa.erb(12行目)で定義されています"),
            without_line_numbers("関数@Aは既にa.erb(40行目)で定義されています"),
        );
        assert_ne!(without_line_numbers("A1行目"), without_line_numbers("B1行目"));
    }

    fn packed_program(source: &str) -> Program {
        let config = emuera_core::Config { ignore_case: true, ..Default::default() };
        let replace = emuera_core::ReplaceConfig::default();
        let constant = emuera_data::ConstantData::new();
        let mut vars = VariableData::new(emuera_data::GameBase::default(), &constant, &replace);
        let mut idents = IdentifierDictionary::new(&config, &constant);
        let sources = [ErbSourceFile { filename: "LONG.ERB".into(), content: source.into() }];
        ErbLoader::load_erb_sources(
            &sources, &config, &replace, &RenameMap::default(), &constant, &mut vars, &mut idents,
            &mut DiagnosticSink::new(0, false), ErbLoadOptions::default(),
        )
        .unwrap()
    }

    #[test]
    fn packed_bodies_that_only_moved_are_unchanged() {
        let body: String = (0..30).map(|i| format!("PRINTFORML {i} {{LOCAL}}\nLOCAL += 1\n")).collect();
        let program = |head: &str, body: &str| packed_program(&format!("{head}@SYSTEM_TITLE\n{body}CALL SUB\n@SUB\nRETURN\n"));
        let old = program("", &body);
        assert!(old.labels[0].packed_body().is_some(), "the long function is packed");
        let same = |new: &Program| same_body(&old.labels[0], &new.labels[0]);
        assert!(same(&program("; moved\n\n", &body)));
        assert!(same(&program("", &body.replacen("LOCAL += 1\n", "LOCAL += 1\n\n", 1))), "blank line inside");
        assert!(!same(&program("", &body.replacen("PRINTFORML 0", "PRINTFORML 00", 1))));
        assert!(old.labels[0].packed_body().is_some_and(|p| !p.is_unpacked()), "compared without decoding");
        // A body that ran is compared line by line: still unchanged when it only moved.
        assert!(!old.labels[0].lines().is_empty());
        assert!(same(&program("; moved\n\n", &body)));
        assert!(!same(&program("", &body.replacen("PRINTFORML 0", "PRINTFORML 00", 1))));
    }

    #[test]
    fn backed_up_stack_counts_as_active() {
        let mut state = ProcessState::new();
        state.push_frame(CallFrame::new_call("F", LabelId(7), "F", None));
        state.save_backup();
        state.clear_function_list();
        assert_eq!(active_labels(&state), BTreeSet::from([LabelId(7)]));
    }

    #[test]
    fn same_signature_detects_is_error_transition() {
        let a = packed_program("@FOO\nRETURN\n").labels[0].clone();
        let mut b = a.clone();
        assert!(same_signature(&a, &b));
        b.is_error = true;
        assert!(!same_signature(&a, &b));
    }
}
