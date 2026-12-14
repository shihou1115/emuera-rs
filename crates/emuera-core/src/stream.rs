use std::borrow::Cow;
use crate::config::UseLanguage;
use crate::encoding::decode_era_bytes;
use crate::error::{EmueraError, ScriptPosition};
use crate::lexer::{LexOptions, LexicalAnalyzer};
use crate::rename::RenameMap;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// Split text on `\r\n`, `\n`, or standalone `\r`, matching .NET `StreamReader.ReadLine`.
pub fn split_era_lines(text: &str) -> Vec<String> {
    era_line_ranges(text).into_iter().map(|(s, e)| text[s..e].to_owned()).collect()
}

fn era_line_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            lines.push((start, i));
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
            start = i;
        } else if bytes[i] == b'\n' {
            lines.push((start, i));
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        lines.push((start, bytes.len()));
    }
    lines
}

/// Character-indexed cursor over a line, mirroring `MinorShift.Emuera.Sub.StringStream`.
#[derive(Debug, Clone)]
pub struct StringStream {
    chars: Vec<char>,
    pointer: usize,
}

impl StringStream {
    pub fn new(s: &str) -> Self {
        Self {
            chars: s.chars().collect(),
            pointer: 0,
        }
    }

    pub fn row_string(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn position(&self) -> usize {
        self.pointer
    }

    pub fn set_position(&mut self, pos: usize) {
        self.pointer = pos;
    }

    pub fn current(&self) -> char {
        self.chars.get(self.pointer).copied().unwrap_or('\0')
    }

    pub fn next(&self) -> char {
        self.chars.get(self.pointer + 1).copied().unwrap_or('\0')
    }

    pub fn eos(&self) -> bool {
        self.pointer >= self.chars.len()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn shift_next(&mut self) {
        self.pointer += 1;
    }

    pub fn jump(&mut self, skip: usize) {
        self.pointer += skip;
    }

    pub fn seek_end(&mut self) {
        self.pointer = self.chars.len();
    }

    pub fn substring_from_current(&self) -> String {
        if self.pointer >= self.chars.len() {
            return String::new();
        }
        self.chars[self.pointer..].iter().collect()
    }

    pub fn substring(&self, start: usize, length: usize) -> String {
        if start >= self.chars.len() || length == 0 {
            return String::new();
        }
        let end = start.saturating_add(length).min(self.chars.len());
        self.chars[start..end].iter().collect()
    }

    /// Relative character offset of `needle` from current pointer, or `None`.
    pub fn find_str(&self, needle: &str) -> Option<usize> {
        if needle.is_empty() {
            return Some(0);
        }
        self.chars.get(self.pointer..)?
            .windows(needle.chars().count())
            .position(|window| window.iter().copied().eq(needle.chars()))
    }

    pub fn find_char(&self, c: char) -> Option<usize> {
        if self.pointer >= self.chars.len() {
            return None;
        }
        self.chars[self.pointer..].iter().position(|&ch| ch == c)
    }

    pub fn current_equal_to(&self, other: &str) -> bool {
        self.chars.get(self.pointer..).is_some_and(|rest| {
            rest.iter().copied().take(other.chars().count()).eq(other.chars())
        })
    }

    pub fn current_equal_to_ignore_case(&self, other: &str) -> bool {
        let count = other.chars().count();
        self.chars.get(self.pointer..).and_then(|rest| rest.get(..count))
            .is_some_and(|prefix| prefix.iter().zip(other.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b)))
    }

    pub fn triple_symbol(&self) -> bool {
        if self.pointer + 3 > self.chars.len() {
            return false;
        }
        let c0 = self.chars[self.pointer];
        c0 == self.chars[self.pointer + 1] && c0 == self.chars[self.pointer + 2]
    }
}

/// Line reader supporting `EraStreamReader` semantics: BOM/Shift_JIS decoding,
/// `_Rename.csv` replacement, comment/whitespace skipping, and `{ ... }` line continuation.
#[derive(Debug, Clone)]
pub struct EraStreamReader {
    filename: String,
    use_rename: bool,
    content: String,
    line_ranges: Vec<(usize, usize)>,
    cursor: usize,
    cur_no: i32,
    next_no: i32,
    replace_continuation_br: String,
}

impl EraStreamReader {
    pub fn open(
        path: &Path,
        display_name: Option<&str>,
        lang: UseLanguage,
        use_rename: bool,
    ) -> Result<Self, EmueraError> {
        let bytes = std::fs::read(path)?;
        let text = decode_era_bytes(&bytes, lang);
        let filename = display_name
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string()
            });
        Ok(Self::from_owned(text, filename, use_rename))
    }

    pub fn from_str(content: &str, filename: impl Into<String>, use_rename: bool) -> Self {
        Self::from_owned(content.to_owned(), filename, use_rename)
    }

    pub fn from_owned(content: String, filename: impl Into<String>, use_rename: bool) -> Self {
        Self {
            filename: filename.into(),
            use_rename,
            line_ranges: era_line_ranges(&content),
            content,
            cursor: 0,
            cur_no: 0,
            next_no: 0,
            replace_continuation_br: " ".to_string(),
        }
    }

    pub fn set_replace_continuation_br(&mut self, s: impl Into<String>) {
        self.replace_continuation_br = s.into();
    }

    pub fn filename(&self) -> &str {
        &self.filename
    }

    pub fn line_no(&self) -> i32 {
        self.cur_no
    }

    pub fn read_line(&mut self) -> Option<String> {
        let (start, end) = self.read_line_span()?;
        self.next_no += 1;
        self.cur_no = self.next_no;
        Some(self.content[start..end].to_owned())
    }

    pub fn read_enabled_line(
        &mut self,
        disabled: bool,
        rename: Option<&RenameMap>,
        lex_opts: &LexOptions,
    ) -> Result<Option<StringStream>, EmueraError> {
        Ok(self.read_enabled_line_str(disabled, rename, lex_opts)?.map(|line| {
            let mut st = StringStream::new(&line);
            LexicalAnalyzer::skip_white_space(&mut st, lex_opts);
            st
        }))
    }

    pub fn read_enabled_line_str(
        &mut self,
        disabled: bool,
        rename: Option<&RenameMap>,
        lex_opts: &LexOptions,
    ) -> Result<Option<Cow<'_, str>>, EmueraError> {
        Ok(self.read_enabled_line_numbered(disabled, rename, lex_opts)?.map(|(_, line)| line))
    }

    /// Returns the opening physical line number along with the borrowed or joined line.
    pub fn read_enabled_line_numbered(
        &mut self,
        disabled: bool,
        rename: Option<&RenameMap>,
        lex_opts: &LexOptions,
    ) -> Result<Option<(i32, Cow<'_, str>)>, EmueraError> {
        enum ReadyLine {
            Span(usize, usize),
            Owned(String),
        }
        let rename = rename.filter(|_| self.use_rename);
        self.cur_no = self.next_no;
        let ready = loop {
            let Some((start, end)) = self.read_line_span() else {
                return Ok(None);
            };
            self.cur_no += 1;
            self.next_no += 1;
            if start == end {
                continue;
            }
            let raw = &self.content[start..end];
            let line = rename.map_or(Cow::Borrowed(raw), |map| map.apply_cow(raw));
            let Some(first) = skip_line_white_space(&line, lex_opts).chars().next() else {
                continue;
            };
            // Private mod v13: ignore `{` / `}` inside [SKIPSTART]..[SKIPEND] (disabled = true).
            if !disabled {
                if first == '}' {
                    return Err(EmueraError::code_at(
                        "予期しない行連結終端記号'}'が見つかりました",
                        ScriptPosition::new(self.filename.clone(), self.cur_no),
                    ));
                }
                if first == '{' {
                    if line.trim() != "{" {
                        return Err(EmueraError::code_at(
                            "行連結始端記号'{'の行に'{'以外の文字を含めることはできません",
                            ScriptPosition::new(self.filename.clone(), self.cur_no),
                        ));
                    }
                    break ReadyLine::Owned(self.read_continuation(rename)?);
                }
            }
            break match line {
                Cow::Borrowed(_) => ReadyLine::Span(start, end),
                Cow::Owned(line) => ReadyLine::Owned(line),
            };
        };
        let line = match ready {
            ReadyLine::Span(start, end) => Cow::Borrowed(&self.content[start..end]),
            ReadyLine::Owned(line) => Cow::Owned(line),
        };
        Ok(Some((self.cur_no, line)))
    }

    fn read_continuation(&mut self, rename: Option<&RenameMap>) -> Result<String, EmueraError> {

        // Line continuation block `{ ... }` keeping `cur_no` on the opening `{` line.
        let mut buf = String::new();
        loop {
            let Some((start, end)) = self.read_line_span() else {
                return Err(EmueraError::code_at(
                    "行連結始端記号'{'が使われましたが終端記号'}'が見つかりません",
                    ScriptPosition::new(self.filename.clone(), self.cur_no),
                ));
            };
            self.next_no += 1;
            let raw = &self.content[start..end];
            let line = rename.map_or(Cow::Borrowed(raw), |map| map.apply_cow(raw));
            let test = line.trim_start();
            if let Some(first) = test.chars().next() {
                if first == '}' {
                    if test.trim() != "}" {
                        return Err(EmueraError::code_at(
                            "行連結終端記号'}'の行に'}'以外の文字を含めることはできません",
                            ScriptPosition::new(self.filename.clone(), self.next_no),
                        ));
                    }
                    break;
                }
                // Private mod v3: only a standalone `{` on its line is a nested opener, avoiding `{VAR}` false positives.
                if test == "{" {
                    return Err(EmueraError::code_at(
                        "予期しない行連結始端記号'{'が見つかりました",
                        ScriptPosition::new(self.filename.clone(), self.next_no),
                    ));
                }
            }
            buf.push_str(&line);
            buf.push_str(&self.replace_continuation_br);
        }
        Ok(buf)
    }

    fn read_line_span(&mut self) -> Option<(usize, usize)> {
        let span = *self.line_ranges.get(self.cursor)?;
        self.cursor += 1;
        Some(span)
    }
}

/// Skip the same leading whitespace and active comment prefixes as the lexer.
pub fn skip_line_white_space<'a>(mut line: &'a str, opts: &LexOptions) -> &'a str {
    loop {
        match line.chars().next() {
            Some(' ' | '\t') => line = &line[1..],
            Some('　') if opts.system_allow_full_space => line = &line['　'.len_utf8()..],
            Some(';') => {
                if line.starts_with(";!;") || line.starts_with(";^;")
                    || (opts.debug_mode && line.starts_with(";#;"))
                {
                    line = &line[3..];
                } else {
                    return &line[line.len()..];
                }
            }
            _ => return line,
        }
    }
}

/// Discover files matching an extension (and optional filename prefix) mirroring `Config.GetFiles`.
/// Excludes bogus extensions longer than 3 chars (`.` + 3 = 4 chars, private mod v14 fix for `.csvX`).
pub fn discover_files(
    root_dir: &Path,
    ext: &str,
    prefix: Option<&str>,
    search_subdir: bool,
    sort_with_filename: bool,
) -> std::io::Result<Vec<(String, PathBuf)>> {
    discover_files_impl(root_dir, ext, prefix, search_subdir, sort_with_filename, false)
}

pub fn discover_files_prioritized(
    dir: &Path,
    extension: &str,
    prefix: Option<&str>,
    search_subdirectory: bool,
    sort_with_filename: bool,
    prioritize_hash_dirs: bool,
) -> Result<Vec<(String, PathBuf)>, EmueraError> {
    Ok(discover_files_impl(
        dir,
        extension,
        prefix,
        search_subdirectory,
        sort_with_filename,
        prioritize_hash_dirs,
    )?)
}

fn discover_files_impl(
    root_dir: &Path,
    ext: &str,
    prefix: Option<&str>,
    search_subdir: bool,
    sort_with_filename: bool,
    prioritize_hash_dirs: bool,
) -> std::io::Result<Vec<(String, PathBuf)>> {
    if !root_dir.is_dir() {
        return Ok(Vec::new());
    }
    let ext_upper = ext.trim_start_matches('.').to_ascii_uppercase();
    let prefix_upper = prefix.map(|p| p.to_ascii_uppercase());
    let mut out = Vec::new();
    collect_files(
        root_dir,
        "",
        &ext_upper,
        prefix_upper.as_deref(),
        search_subdir,
        (sort_with_filename, prioritize_hash_dirs),
        &mut out,
    )?;
    Ok(out)
}

fn collect_files(
    dir: &Path,
    rel_prefix: &str,
    ext_upper: &str,
    prefix_upper: Option<&str>,
    search_subdir: bool,
    ordering: (bool, bool),
    out: &mut Vec<(String, PathBuf)>,
) -> std::io::Result<()> {
    let mut subdirs = Vec::new();
    let mut files = Vec::new();

    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let (is_dir, is_file) = entry_kind(&entry, &path)?;
        if is_dir {
            if search_subdir {
                subdirs.push((name, path));
            }
        } else if is_file {
            files.push((name, path));
        }
    }

    let (sort, prioritize_hash_dirs) = ordering;
    if sort {
        subdirs.sort_by_key(|a| a.0.to_ascii_lowercase());
        files.sort_by_key(|a| a.0.to_ascii_lowercase());
    }

    if prioritize_hash_dirs {
        subdirs.sort_by_key(|(name, _)| !name.contains('#'));
    }

    if search_subdir {
        for (name, path) in subdirs {
            let next_rel = if rel_prefix.is_empty() {
                format!("{name}\\")
            } else {
                format!("{rel_prefix}{name}\\")
            };
            collect_files(
                &path,
                &next_rel,
                ext_upper,
                prefix_upper,
                search_subdir,
                ordering,
                out,
            )?;
        }
    }

    for (name, path) in files {
        let Some(file_ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        // Private mod v14: `.ext` total length <= 4 (i.e. ext <= 3 chars) and exact case-insensitive match.
        if file_ext.len() > 3 || !file_ext.eq_ignore_ascii_case(ext_upper) {
            continue;
        }
        if let Some(pref) = prefix_upper
            && !name.to_ascii_uppercase().starts_with(pref)
        {
            continue;
        }
        out.push((format!("{rel_prefix}{name}"), path));
    }
    Ok(())
}

/// `(is_dir, is_file)` of a directory entry, following symlinks like `Path::is_dir`/`is_file`.
/// Uses the type the directory listing already returned, so plain entries cost no extra `stat`
/// (a large variant has thousands of files and the per-entry `stat`s dominated discovery).
pub fn entry_kind(entry: &std::fs::DirEntry, path: &Path) -> std::io::Result<(bool, bool)> {
    let ft = entry.file_type()?;
    Ok(if ft.is_symlink() {
        (path.is_dir(), path.is_file())
    } else {
        (ft.is_dir(), ft.is_file())
    })
}

/// Precomputable sort key matching [`compare_erb_paths_hash_priority`].
pub fn erb_path_sort_key(path: &Path, base_dir: &Path) -> Vec<(bool, bool, String)> {
    let mut comps = path.strip_prefix(base_dir).unwrap_or(path).components().peekable();
    let mut key = Vec::new();
    while let Some(comp) = comps.next() {
        let is_dir = comps.peek().is_some();
        let s = comp.as_os_str().to_string_lossy();
        key.push((!is_dir, is_dir && !s.contains('#'), s.to_ascii_lowercase()));
    }
    key
}

/// Compare files in sorted, subdirectory-first discovery order with hash directory priority.
pub fn compare_erb_paths_hash_priority(a: &Path, b: &Path, base_dir: &Path) -> Ordering {
    let mut a = a.strip_prefix(base_dir).unwrap_or(a).components().peekable();
    let mut b = b.strip_prefix(base_dir).unwrap_or(b).components().peekable();
    loop {
        match (a.next(), b.next()) {
            (Some(left), Some(right)) => {
                let left_is_dir = a.peek().is_some();
                let right_is_dir = b.peek().is_some();
                let left = left.as_os_str().to_string_lossy();
                let right = right.as_os_str().to_string_lossy();
                let order = right_is_dir
                    .cmp(&left_is_dir)
                    .then_with(|| {
                        if left_is_dir && right_is_dir {
                            right.contains('#').cmp(&left.contains('#'))
                        } else {
                            Ordering::Equal
                        }
                    })
                    .then_with(|| left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (left, right) => return left.is_some().cmp(&right.is_some()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emee_active_comment_and_continuation_separator() {
        let opts = LexOptions::default();
        let mut reader = EraStreamReader::from_str("  ;^; PRINT hello", "test.erb", false);
        let line = reader.read_enabled_line(false, None, &opts).unwrap().unwrap();
        assert_eq!(line.substring_from_current(), "PRINT hello");
        for (separator, expected) in [("", "ab"), (" ", "a b "), (",", "a,b,")] {
            let mut reader = EraStreamReader::from_str("{\na\nb\n}", "test.erb", false);
            reader.set_replace_continuation_br(separator);
            let line = reader.read_enabled_line(false, None, &opts).unwrap().unwrap();
            assert_eq!(line.substring_from_current(), expected);
        }
    }

    #[test]
    fn hash_directory_discovery_matches_path_order() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("emuera_hash_dirs_{nanos}"));
        let paths = ["z#/z.erb", "z#/a.ERB", "a/y#/z.erb", "a/b/z.erb", "a/a.erb", "A.erb"];
        let expected: Vec<_> = paths.into_iter().map(|path| dir.join(path)).collect();
        for path in &expected {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let original = discover_files(&dir, "erb", None, true, true).unwrap();
        assert_eq!(original, discover_files_prioritized(&dir, "erb", None, true, true, false).unwrap());
        let mut sorted: Vec<_> = original.into_iter().map(|(_, path)| path).collect();
        sorted.sort_by(|a, b| compare_erb_paths_hash_priority(a, b, &dir));
        let discovered: Vec<_> = discover_files_prioritized(&dir, "erb", None, true, true, true)
            .unwrap().into_iter().map(|(_, path)| path).collect();
        let mut expected = expected;
        expected.swap(0, 1);
        assert_eq!(discovered, expected);
        assert_eq!(sorted, expected);
        std::fs::remove_dir_all(dir).unwrap();
    }
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn hash_priority_compare_is_a_total_order_for_prefix_paths() {
        let base = Path::new("base");
        let (a, b) = (base.join("x"), base.join("x").join("y"));
        // A path that is a strict component prefix of another no longer compares Equal.
        assert_ne!(compare_erb_paths_hash_priority(&a, &b, base), Ordering::Equal);
        assert_eq!(
            compare_erb_paths_hash_priority(&a, &b, base),
            compare_erb_paths_hash_priority(&b, &a, base).reverse()
        );
        assert_eq!(compare_erb_paths_hash_priority(&a, &a, base), Ordering::Equal);
    }

    #[test]
    fn erb_path_sort_key_matches_compare_erb_paths_hash_priority() {
        let base = Path::new("erb");
        let paths: Vec<PathBuf> = [
            "a.erb",
            "Z.ERB",
            "dir#/z.erb",
            "dir#/A.erb",
            "alpha/file.erb",
            "alpha/beta#/inner.erb",
            "alpha/beta/inner.erb",
            "alpha/beta",
            "alpha/beta/sub/deep.erb",
        ]
        .into_iter()
        .map(|p| base.join(p))
        .collect();
        for a in &paths {
            for b in &paths {
                assert_eq!(
                    erb_path_sort_key(a, base).cmp(&erb_path_sort_key(b, base)),
                    compare_erb_paths_hash_priority(a, b, base),
                    "{a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn line_continuation_and_v3_v13_fixes() {
        let opts = LexOptions::default();
        // v3: `{VAR}` inside continuation block must NOT trigger nested `{` error
        let src = "{\n{HOGE} +\n1\n}\n";
        let mut r = EraStreamReader::from_str(src, "test.erb", false);
        let st = r.read_enabled_line(false, None, &opts).unwrap().unwrap();
        assert_eq!(r.line_no(), 1);
        assert_eq!(st.substring_from_current(), "{HOGE} + 1 ");

        // v13: inside [SKIPSTART]..[SKIPEND] (`disabled = true`), `{` and `}` are ignored
        let skip_src = "{\nfoo\n}\n";
        let mut r2 = EraStreamReader::from_str(skip_src, "skip.erb", false);
        assert_eq!(
            r2.read_enabled_line(true, None, &opts)
                .unwrap()
                .unwrap()
                .substring_from_current(),
            "{"
        );
        assert_eq!(
            r2.read_enabled_line(true, None, &opts)
                .unwrap()
                .unwrap()
                .substring_from_current(),
            "foo"
        );
        assert_eq!(
            r2.read_enabled_line(true, None, &opts)
                .unwrap()
                .unwrap()
                .substring_from_current(),
            "}"
        );
    }

    #[test]
    fn discover_files_filters_extension_and_sorts() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("emuera_disc_{nanos}"));
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join("Chara2.csv"), b"").unwrap();
        std::fs::write(dir.join("Chara1.csv"), b"").unwrap();
        std::fs::write(dir.join("Chara3.csvX"), b"").unwrap();
        std::fs::write(sub.join("Chara0.CSV"), b"").unwrap();

        let found = discover_files(&dir, "CSV", Some("CHARA"), true, true).unwrap();
        let rels: Vec<&str> = found.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(rels, vec!["sub\\Chara0.CSV", "Chara1.csv", "Chara2.csv"]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[test]
fn enabled_line_str_matches_stream() {
    let opts = LexOptions::default();
    for separator in ["", ",", " "] {
        for (source, disabled) in [
            ("\r\n ;comment\r  ;^; PRINT 日本語\n", false),
            (";!;{", false),
            ("{\r\n{VAR}\r日本語\n}\n", false),
            ("{\n {\n}", false),
            ("{\n} trailing", false),
            ("{\n日本語", false),
            ("{\n}\n", true),
        ] {
            let mut borrowed = EraStreamReader::from_str(source, "test.erb", false);
            borrowed.set_replace_continuation_br(separator);
            let mut legacy = borrowed.clone();
            let mut seen = Vec::new();
            loop {
                let line = borrowed.read_enabled_line_str(disabled, None, &opts)
                    .map(|line| line.map(Cow::into_owned)).map_err(|e| e.to_string());
                let stream = legacy.read_enabled_line(disabled, None, &opts)
                    .map(|line| line.map(|st| st.row_string())).map_err(|e| e.to_string());
                assert_eq!(line, stream, "{source:?}");
                assert_eq!(borrowed.line_no(), legacy.line_no());
                match &line {
                    Ok(Some(text)) => seen.push((borrowed.line_no(), text.clone())),
                    Ok(None) => break,
                    Err(message) => {
                        match source {
                            ";!;{" => assert!(message.contains(
                                "行連結始端記号'{'の行に'{'以外の文字を含めることはできません"
                            )),
                            "{\n {\n}" => assert!(message.contains(
                                "予期しない行連結始端記号'{'が見つかりました"
                            )),
                            "{\n} trailing" => assert!(message.contains(
                                "行連結終端記号'}'の行に'}'以外の文字を含めることはできません"
                            )),
                            "{\n日本語" => assert!(message.contains(
                                "行連結始端記号'{'が使われましたが終端記号'}'が見つかりません"
                            )),
                            other => panic!("unexpected error on {other:?}: {message}"),
                        }
                        seen.clear();
                        break;
                    }
                }
            }
            match (source, disabled) {
                ("\r\n ;comment\r  ;^; PRINT 日本語\n", false) => {
                    assert_eq!(seen, vec![(3, "  ;^; PRINT 日本語".to_owned())]);
                }
                ("{\r\n{VAR}\r日本語\n}\n", false) => {
                    assert_eq!(seen, vec![(1, format!("{{VAR}}{separator}日本語{separator}"))]);
                }
                ("{\n}\n", true) => {
                    assert_eq!(seen, vec![(1, "{".to_owned()), (2, "}".to_owned())]);
                }
                (";!;{" | "{\n {\n}" | "{\n} trailing" | "{\n日本語", false) => {
                    assert!(seen.is_empty(), "expected continuation error for {source:?}");
                }
                other => panic!("unhandled test case {other:?}"),
            }
        }
    }
}
