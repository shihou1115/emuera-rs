//! Checks the edits an LLM proposes for an ERB diagnostic against the real source files (no LLM),
//! renders them as a unified diff, and composes the diagnostic context sent to the LLM.
//!
//! Everything here is pure except the TEMP `read_game_source_file` at the bottom.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path};

use emuera_core::{ScriptPosition, decode_era_bytes};
use serde::{Deserialize, Serialize};

use crate::session::AppSession;

/// How far (in lines) an edit's `original` may have drifted from the stated position and still be found.
pub const RELOCATE_RADIUS: usize = 30;
/// At most this many related diagnostics are sent with one explanation request.
pub const MAX_RELATED: usize = 10;
/// Context lines around each hunk of [`unified_diff`].
const DIFF_CONTEXT: usize = 3;

/// One replacement proposed by the LLM. `original` must be the exact current lines (`\n`-joined).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchEdit {
    /// Game-relative path (e.g. `ERB/SHOP.ERB`).
    #[serde(default)]
    pub file: String,
    /// 1-based, inclusive.
    #[serde(default)]
    pub line_start: usize,
    #[serde(default)]
    pub line_end: usize,
    #[serde(default)]
    pub original: String,
    #[serde(default)]
    pub replacement: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditStatus {
    /// `original` is at the stated lines.
    Matched,
    /// `original` was found once within ±[`RELOCATE_RADIUS`] lines; the line numbers are corrected.
    Relocated,
    /// `original` is not at the stated lines nor uniquely near them.
    Mismatch,
    /// The file could not be resolved or read.
    Unreadable,
}

/// A [`PatchEdit`] checked against the file. Filled by the backend, never by the LLM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedEdit {
    /// Normalized game-relative path when the file was read, otherwise the path as given.
    pub file: String,
    /// Where `original` really is (the stated lines when it was not found).
    pub line_start: usize,
    pub line_end: usize,
    /// The lines the LLM stated.
    pub stated_line_start: usize,
    pub stated_line_end: usize,
    pub original: String,
    pub replacement: String,
    pub status: EditStatus,
}

impl VerifiedEdit {
    pub fn is_applicable(&self) -> bool {
        matches!(self.status, EditStatus::Matched | EditStatus::Relocated)
    }
}

/// Reads each file at most once per verification.
struct SourceCache<F> {
    read: F,
    files: HashMap<String, Option<(String, String)>>,
}

impl<F: Fn(&str) -> Option<(String, String)>> SourceCache<F> {
    fn new(read: F) -> Self { Self { read, files: HashMap::new() } }

    fn get(&mut self, file: &str) -> Option<&(String, String)> {
        let read = &self.read;
        self.files.entry(file.to_owned()).or_insert_with(|| read(file)).as_ref()
    }
}

/// Lines of `text` without line terminators (CRLF, LF) or a leading BOM.
fn source_lines(text: &str) -> Vec<&str> {
    text.strip_prefix('\u{feff}').unwrap_or(text).lines().collect()
}

/// `original` as comparable lines: trailing whitespace removed, trailing blank lines dropped.
fn comparable_lines(original: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = original.lines().map(str::trim_end).collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// Finds `original` at `stated` (1-based) or uniquely within ±[`RELOCATE_RADIUS`] lines.
fn locate(file_lines: &[&str], original: &[&str], stated: usize) -> Option<(usize, EditStatus)> {
    let n = original.len();
    if n == 0 || n > file_lines.len() {
        return None;
    }
    let matches_at = |start: usize| {
        file_lines[start - 1..start - 1 + n].iter().zip(original).all(|(line, want)| line.trim_end() == *want)
    };
    let last_start = file_lines.len() - n + 1;
    if (1..=last_start).contains(&stated) && matches_at(stated) {
        return Some((stated, EditStatus::Matched));
    }
    let low = stated.saturating_sub(RELOCATE_RADIUS).max(1);
    let high = stated.saturating_add(RELOCATE_RADIUS).min(last_start);
    let mut found = (low..=high).filter(|&start| matches_at(start));
    match (found.next(), found.next()) {
        (Some(start), None) => Some((start, EditStatus::Relocated)),
        _ => None,
    }
}

fn verify_one(edit: &PatchEdit, source: Option<&(String, String)>) -> VerifiedEdit {
    let mut verified = VerifiedEdit {
        file: edit.file.clone(), line_start: edit.line_start, line_end: edit.line_end,
        stated_line_start: edit.line_start, stated_line_end: edit.line_end,
        original: edit.original.clone(), replacement: edit.replacement.clone(), status: EditStatus::Unreadable,
    };
    let Some((path, text)) = source else { return verified };
    verified.file = path.clone();
    let original = comparable_lines(&edit.original);
    match locate(&source_lines(text), &original, edit.line_start) {
        Some((start, status)) => {
            verified.line_start = start;
            verified.line_end = start + original.len() - 1;
            verified.status = status;
        }
        None => verified.status = EditStatus::Mismatch,
    }
    verified
}

fn verify_cached<F: Fn(&str) -> Option<(String, String)>>(edits: &[PatchEdit], cache: &mut SourceCache<F>) -> Vec<VerifiedEdit> {
    edits.iter().map(|edit| verify_one(edit, cache.get(&edit.file))).collect()
}

/// Checks each edit's `original` against the file `read` returns (`(normalized path, text)`).
/// Lines are compared ignoring CRLF/LF and trailing whitespace.
pub fn verify_edits(edits: &[PatchEdit], read: impl Fn(&str) -> Option<(String, String)>) -> Vec<VerifiedEdit> {
    verify_cached(edits, &mut SourceCache::new(read))
}

/// Verifies the edits and renders the applicable ones as a unified diff, reading each file once.
pub fn verify_with_diff(edits: &[PatchEdit], read: impl Fn(&str) -> Option<(String, String)>) -> (Vec<VerifiedEdit>, String) {
    let mut cache = SourceCache::new(read);
    let verified = verify_cached(edits, &mut cache);
    let diff = diff_cached(&verified, &mut cache);
    (verified, diff)
}

fn replacement_lines(replacement: &str) -> impl Iterator<Item = &str> {
    replacement.lines()
}

fn hunk_range(start: usize, len: usize) -> String {
    // A zero-length range names the line before it (diff convention).
    format!("{},{len}", if len == 0 { start.saturating_sub(1) } else { start })
}

/// The hunks of one file. `edits` are applicable, sorted by line and do not overlap.
fn file_diff(path: &str, lines: &[&str], edits: &[&VerifiedEdit]) -> String {
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    let mut delta: isize = 0;
    let mut i = 0;
    while i < edits.len() {
        let start = edits[i].line_start.saturating_sub(DIFF_CONTEXT).max(1);
        let mut end = (edits[i].line_end + DIFF_CONTEXT).min(lines.len());
        let mut j = i;
        while j + 1 < edits.len() && edits[j + 1].line_start.saturating_sub(DIFF_CONTEXT).max(1) <= end + 1 {
            j += 1;
            end = (edits[j].line_end + DIFF_CONTEXT).min(lines.len());
        }
        let mut body = String::new();
        let (mut old_len, mut new_len) = (0usize, 0usize);
        let mut line = start;
        let context_to = |line: &mut usize, to: usize, body: &mut String, old_len: &mut usize, new_len: &mut usize| {
            while *line < to {
                body.push_str(&format!(" {}\n", lines[*line - 1]));
                *line += 1;
                *old_len += 1;
                *new_len += 1;
            }
        };
        for edit in &edits[i..=j] {
            context_to(&mut line, edit.line_start, &mut body, &mut old_len, &mut new_len);
            for removed in &lines[edit.line_start - 1..edit.line_end] {
                body.push_str(&format!("-{removed}\n"));
                old_len += 1;
            }
            for added in replacement_lines(&edit.replacement) {
                body.push_str(&format!("+{added}\n"));
                new_len += 1;
            }
            line = edit.line_end + 1;
        }
        context_to(&mut line, end + 1, &mut body, &mut old_len, &mut new_len);
        let new_start = (start as isize + delta).max(0) as usize;
        out.push_str(&format!("@@ -{} +{} @@\n", hunk_range(start, old_len), hunk_range(new_start, new_len)));
        out.push_str(&body);
        delta += new_len as isize - old_len as isize;
        i = j + 1;
    }
    out
}

fn diff_cached<F: Fn(&str) -> Option<(String, String)>>(verified: &[VerifiedEdit], cache: &mut SourceCache<F>) -> String {
    let mut files: Vec<(&str, Vec<&VerifiedEdit>)> = Vec::new();
    for edit in verified.iter().filter(|edit| edit.is_applicable()) {
        match files.iter_mut().find(|(file, _)| *file == edit.file) {
            Some((_, edits)) => edits.push(edit),
            None => files.push((&edit.file, vec![edit])),
        }
    }
    let mut out = String::new();
    for (file, mut edits) in files {
        let Some((_, text)) = cache.get(file) else { continue };
        let lines = source_lines(text);
        edits.sort_by_key(|edit| edit.line_start);
        // Overlapping edits cannot both apply: keep the first.
        let mut kept: Vec<&VerifiedEdit> = Vec::new();
        for edit in edits {
            if edit.line_end > lines.len() || kept.last().is_some_and(|last| edit.line_start <= last.line_end) {
                continue;
            }
            kept.push(edit);
        }
        if !kept.is_empty() {
            out.push_str(&file_diff(file, &lines, &kept));
        }
    }
    out
}

/// Unified diff (3 context lines) of the applicable (matched / relocated) edits, for "copy patch".
/// Removed lines are taken from the file itself, so the patch applies to it as it is.
pub fn unified_diff(verified: &[VerifiedEdit], read: impl Fn(&str) -> Option<(String, String)>) -> String {
    diff_cached(verified, &mut SourceCache::new(read))
}

/// The edits as stated by the LLM, as a zero-context diff (no file access). This is what
/// `patch_snippet` becomes when the answer has edits.
pub fn edits_snippet(edits: &[PatchEdit]) -> String {
    let mut out = String::new();
    for edit in edits {
        let file = edit.file.trim().replace('\\', "/");
        let original = comparable_lines(&edit.original);
        let replacement: Vec<_> = replacement_lines(&edit.replacement).collect();
        out.push_str(&format!("--- a/{file}\n+++ b/{file}\n@@ -{} +{} @@\n",
            hunk_range(edit.line_start, original.len()), hunk_range(edit.line_start, replacement.len())));
        for line in original {
            out.push_str(&format!("-{line}\n"));
        }
        for line in replacement {
            out.push_str(&format!("+{line}\n"));
        }
    }
    out
}

/// Another diagnostic that looks like the same cause, explained in the same request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedDiagnostic {
    pub message: String,
    #[serde(default)]
    pub position: Option<ScriptPosition>,
}

/// Drops entries identical to the primary diagnostic or to each other and keeps at most
/// [`MAX_RELATED`]. Returns the kept entries and how many distinct ones were left out.
pub fn select_related<'a>(
    message: &str, position: Option<&ScriptPosition>, related: &'a [RelatedDiagnostic],
) -> (Vec<&'a RelatedDiagnostic>, usize) {
    let mut kept: Vec<&RelatedDiagnostic> = Vec::new();
    let mut omitted = 0;
    for item in related {
        let same_as_primary = item.message.trim() == message.trim() && item.position.as_ref() == position;
        if item.message.trim().is_empty() || same_as_primary || kept.contains(&item) {
            continue;
        }
        if kept.len() < MAX_RELATED { kept.push(item) } else { omitted += 1 }
    }
    (kept, omitted)
}

/// A related diagnostic with its source line, as read by the session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelatedSource {
    pub message: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    /// `N: text` of the diagnostic's line, empty when unknown.
    pub source_line: String,
}

/// Inputs of the `explain_diagnostic` context.
#[derive(Debug, Clone, Default)]
pub struct DiagnosticPrompt<'a> {
    pub title: &'a str,
    pub level: &'a str,
    pub message: &'a str,
    pub file: Option<&'a str>,
    /// ±N lines around the diagnostic (`N: text`), the fallback when there is no function excerpt.
    pub excerpt: &'a str,
    /// `DiagnosticAnalysis::format_for_llm()`.
    pub analysis: &'a str,
    pub has_function_excerpt: bool,
    pub related: &'a [RelatedSource],
    pub related_omitted: usize,
}

/// The context text of `explain_diagnostic`.
pub fn compose_diagnostic_context(prompt: &DiagnosticPrompt<'_>) -> String {
    let file = prompt.file.map(|file| file.replace('\\', "/")).unwrap_or_default();
    let mut out = format!("Game: {}\n{}: {}\nFile: {file}\n", prompt.title, prompt.level, prompt.message);
    let analysis = prompt.analysis.trim();
    if !analysis.is_empty() {
        out.push_str(analysis);
        out.push('\n');
    }
    if !prompt.has_function_excerpt && !prompt.excerpt.trim().is_empty() {
        out.push_str("Source around the diagnostic (the leading \"N: \" is the line number, not part of the source):\n");
        out.push_str(prompt.excerpt.trim_end());
        out.push('\n');
    }
    if !prompt.related.is_empty() {
        out.push_str(&format!(
            "\nRelated diagnostics that look like the same cause ({} more{}). Explain them together; when a script fix applies, give one edit per location:\n",
            prompt.related.len(),
            if prompt.related_omitted > 0 { format!(", {} further ones omitted", prompt.related_omitted) } else { String::new() },
        ));
        for item in prompt.related {
            out.push_str(&format!("- {}", item.message));
            match (&item.file, item.line) {
                (Some(file), Some(line)) => out.push_str(&format!(" @ {}:{line}", file.replace('\\', "/"))),
                (Some(file), None) => out.push_str(&format!(" @ {}", file.replace('\\', "/"))),
                _ => {}
            }
            out.push('\n');
            if !item.source_line.trim().is_empty() {
                out.push_str(&format!("  {}\n", item.source_line.trim_end()));
            }
        }
    }
    out
}

// TEMP: replaced by session.rs version at integration
impl AppSession {
    /// Reads an ERB/ERH/CSV/TXT file under the game folder (path relative to it, `erb/` or `csv/`)
    /// in the game's encoding. Returns `(normalized relative path, text)`; `None` for `..`,
    /// absolute paths, other extensions or files outside the game folder.
    pub fn read_game_source_file(&self, relative: &str) -> Option<(String, String)> {
        let (_, game_dir, _) = self.variant_context();
        let root = game_dir?.canonicalize().ok()?;
        let normalized = relative.trim().replace('\\', "/");
        let rel = Path::new(&normalized);
        if normalized.is_empty() || rel.components().any(|part| !matches!(part, Component::Normal(_) | Component::CurDir)) {
            return None;
        }
        for subdir in ["", "erb", "csv"] {
            let Ok(path) = root.join(subdir).join(rel).canonicalize() else { continue };
            let Ok(found) = path.strip_prefix(&root) else { continue };
            if !path.is_file() || !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext|
                ["erb", "erh", "csv", "txt"].iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
            {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else { continue };
            let text = decode_era_bytes(&bytes, self.get_config().config.use_language);
            return Some((found.to_string_lossy().replace('\\', "/"), text));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "@SHOP\r\nPRINTL A\r\nPRINTL B   \r\nPRINTL C\r\nRETURN 0\r\n";

    fn reader(path: &'static str, text: &'static str) -> impl Fn(&str) -> Option<(String, String)> {
        move |file: &str| (file.replace('\\', "/") == path).then(|| (path.to_owned(), text.to_owned()))
    }

    fn edit(line: usize, original: &str, replacement: &str) -> PatchEdit {
        PatchEdit { file: "ERB/SHOP.ERB".into(), line_start: line, line_end: line + original.lines().count().max(1) - 1,
            original: original.into(), replacement: replacement.into() }
    }

    #[test]
    fn verify_matches_at_the_stated_lines_ignoring_crlf_and_trailing_spaces() {
        let verified = verify_edits(&[edit(2, "PRINTL A\nPRINTL B", "PRINTL X")], reader("ERB/SHOP.ERB", FILE));
        assert_eq!(verified[0].status, EditStatus::Matched);
        assert_eq!((verified[0].line_start, verified[0].line_end), (2, 3));
        // CRLF in the model's original is fine too.
        let verified = verify_edits(&[edit(3, "PRINTL B\r\n", "PRINTL X")], reader("ERB/SHOP.ERB", FILE));
        assert_eq!(verified[0].status, EditStatus::Matched);
    }

    #[test]
    fn verify_relocates_a_unique_nearby_match_and_rejects_others() {
        let verified = verify_edits(&[edit(10, "PRINTL C", "PRINTL Z")], reader("ERB/SHOP.ERB", FILE));
        assert_eq!(verified[0].status, EditStatus::Relocated);
        assert_eq!((verified[0].line_start, verified[0].line_end, verified[0].stated_line_start), (4, 4, 10));

        let far = format!("{}PRINTL C\n", "\n".repeat(40));
        let verified = verify_edits(&[edit(1, "PRINTL C", "")], move |_: &str| Some(("a.erb".into(), far.clone())));
        assert_eq!(verified[0].status, EditStatus::Mismatch, "beyond ±30 lines");

        let twice = "PRINTL C\nPRINTL C\n";
        let verified = verify_edits(&[edit(9, "PRINTL C", "")], reader("ERB/SHOP.ERB", twice));
        assert_eq!(verified[0].status, EditStatus::Mismatch, "ambiguous");

        let verified = verify_edits(&[edit(2, "PRINTL NOPE", "")], reader("ERB/SHOP.ERB", FILE));
        assert_eq!((verified[0].status, verified[0].line_start), (EditStatus::Mismatch, 2));
        let verified = verify_edits(&[edit(2, "", "x")], reader("ERB/SHOP.ERB", FILE));
        assert_eq!(verified[0].status, EditStatus::Mismatch, "empty original");
    }

    #[test]
    fn verify_reports_unreadable_files_and_normalizes_paths() {
        let mut missing = edit(2, "PRINTL A", "");
        missing.file = "ERB/OTHER.ERB".into();
        let mut backslash = edit(2, "PRINTL A", "");
        backslash.file = "ERB\\SHOP.ERB".into();
        let verified = verify_edits(&[missing, backslash], reader("ERB/SHOP.ERB", FILE));
        assert_eq!(verified[0].status, EditStatus::Unreadable);
        assert_eq!(verified[0].file, "ERB/OTHER.ERB");
        assert_eq!((verified[1].status, verified[1].file.as_str()), (EditStatus::Matched, "ERB/SHOP.ERB"));
    }

    #[test]
    fn unified_diff_uses_file_lines_context_and_offsets() {
        let text = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n17\n18\n19\n20\n";
        let edits = [edit(2, "2", "2a\n2b"), edit(15, "15", ""), edit(16, "nope", "x")];
        let (verified, diff) = verify_with_diff(&edits, reader("ERB/SHOP.ERB", text));
        assert_eq!(verified[2].status, EditStatus::Mismatch);
        assert_eq!(diff, "--- a/ERB/SHOP.ERB\n+++ b/ERB/SHOP.ERB\n\
            @@ -1,5 +1,6 @@\n 1\n-2\n+2a\n+2b\n 3\n 4\n 5\n\
            @@ -12,7 +13,6 @@\n 12\n 13\n 14\n-15\n 16\n 17\n 18\n");
        // Hunks whose context touches are merged; trailing spaces of the file are kept on '-' lines.
        let verified = verify_edits(&[edit(2, "PRINTL A", "PRINTL X"), edit(4, "PRINTL C", "PRINTL Y")], reader("ERB/SHOP.ERB", FILE));
        let diff = unified_diff(&verified, reader("ERB/SHOP.ERB", FILE));
        assert_eq!(diff, "--- a/ERB/SHOP.ERB\n+++ b/ERB/SHOP.ERB\n\
            @@ -1,5 +1,5 @@\n @SHOP\n-PRINTL A\n+PRINTL X\n PRINTL B   \n-PRINTL C\n+PRINTL Y\n RETURN 0\n");
        assert_eq!(unified_diff(&verified[..0], reader("ERB/SHOP.ERB", FILE)), "");
    }

    #[test]
    fn edits_snippet_is_a_zero_context_diff_of_the_stated_edits() {
        assert_eq!(edits_snippet(&[edit(3, "PRINTL B", "PRINTL X\nPRINTL Y")]),
            "--- a/ERB/SHOP.ERB\n+++ b/ERB/SHOP.ERB\n@@ -3,1 +3,2 @@\n-PRINTL B\n+PRINTL X\n+PRINTL Y\n");
    }

    #[test]
    fn related_diagnostics_are_deduplicated_capped_and_composed_into_the_context() {
        let pos = |line| Some(ScriptPosition::new("ERB/SHOP.ERB", line));
        let mut related = vec![
            RelatedDiagnostic { message: "未定義の関数 FOO".into(), position: pos(2) },
            RelatedDiagnostic { message: "未定義の関数 FOO".into(), position: pos(9) },
            RelatedDiagnostic { message: "未定義の関数 FOO".into(), position: pos(9) },
        ];
        related.extend((0..12).map(|i| RelatedDiagnostic { message: format!("未定義の関数 BAR{i}"), position: None }));
        let (kept, omitted) = select_related("未定義の関数 FOO", pos(2).as_ref(), &related);
        assert_eq!(kept.len(), MAX_RELATED);
        assert_eq!(kept[0].position, pos(9));
        assert_eq!(omitted, 3);

        let sources = [
            RelatedSource { message: "未定義の関数 FOO".into(), file: Some("ERB\\SHOP.ERB".into()), line: Some(9), source_line: "9: CALL FOO".into() },
            RelatedSource { message: "未定義の関数 BAR0".into(), ..Default::default() },
        ];
        let context = compose_diagnostic_context(&DiagnosticPrompt {
            title: "Game", level: "Warn", message: "未定義の関数 FOO", file: Some("ERB\\SHOP.ERB"),
            excerpt: "1: @SHOP\n2: CALL FOO", analysis: "Category: unknown_function", has_function_excerpt: false,
            related: &sources, related_omitted: 3,
        });
        assert!(context.starts_with("Game: Game\nWarn: 未定義の関数 FOO\nFile: ERB/SHOP.ERB\nCategory: unknown_function\n"), "{context}");
        assert!(context.contains("2: CALL FOO\n"));
        assert!(context.contains("(2 more, 3 further ones omitted)"));
        assert!(context.contains("- 未定義の関数 FOO @ ERB/SHOP.ERB:9\n  9: CALL FOO\n"));
        assert!(context.contains("- 未定義の関数 BAR0\n"));

        // With a function excerpt in the analysis, the ±8 lines are not repeated; no related section.
        let context = compose_diagnostic_context(&DiagnosticPrompt {
            title: "Game", level: "Warn", message: "m", excerpt: "1: @SHOP", analysis: "Function:\n@SHOP",
            has_function_excerpt: true, ..Default::default()
        });
        assert!(!context.contains("1: @SHOP") && !context.contains("Related"), "{context}");
    }
}
