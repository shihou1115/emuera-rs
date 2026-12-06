//! Deterministic ERB diagnostic context for the UI and optional LLM explanation.

use std::{collections::{BTreeMap, HashSet}, fmt::Write, fs, path::{Path, PathBuf}};

use emuera_core::ScriptPosition;
use emuera_data::VariableCode;
use emuera_runtime::{DefinedNameType, RuntimeGame};
use serde::{Deserialize, Serialize};

const MAX_EXCERPT_LINES: usize = 120;
const MAX_EXCERPT_CHARS: usize = 6_000;
const MAX_LLM_CHARS: usize = 8_000;
const MAX_IDENTIFIERS: usize = 32;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DiagnosticAnalysis {
    pub category: DiagnosticCategory,
    pub resolved_file: Option<String>,
    pub line: Option<usize>,
    pub function: Option<FunctionExcerpt>,
    pub identifiers: Vec<IdentifierInfo>,
    pub signature: Option<BuiltinSignature>,
    pub quick_fixes: Vec<QuickFix>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCategory {
    UnknownFunction,
    UnknownIdentifier,
    ArgumentCount,
    ExpressionError,
    NameConflict,
    #[default]
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FunctionExcerpt {
    pub name: String,
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IdentifierInfo {
    pub name: String,
    pub kind: IdentifierKind,
    pub definition: Option<SourceRef>,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IdentifierKind {
    BuiltinVariable,
    BuiltinFunction,
    BuiltinInstruction,
    UserFunction,
    UserVariable,
    CsvName,
    Macro,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceRef {
    pub file: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BuiltinSignature {
    pub name: String,
    pub min_args: usize,
    pub max_args: Option<usize>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuickFix {
    pub kind: QuickFixKind,
    pub label: String,
    pub edit: Option<QuickFixEdit>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QuickFixKind {
    Rename,
    ShowDefinition,
    Signature,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuickFixEdit {
    pub file: String,
    pub line: usize,
    pub original: String,
    pub replacement: String,
}

impl DiagnosticAnalysis {
    pub fn format_for_llm(&self) -> String {
        let mut text = format!("Diagnostic category: {:?}\n", self.category);
        if let Some(file) = &self.resolved_file {
            let line = self.line.unwrap_or_default();
            let _ = writeln!(text, "Source: {file}:{line}");
        }
        if let Some(sig) = &self.signature {
            let max = sig.max_args.map_or_else(|| "unbounded".into(), |n| n.to_string());
            let _ = writeln!(text, "Signature: {} ({}..{max}) {}", sig.name, sig.min_args, sig.summary);
        }
        if !self.identifiers.is_empty() {
            text.push_str("Identifiers (name | kind | definition | candidates):\n");
        }
        for ident in &self.identifiers {
            let _ = write!(text, "{} | {:?} | ", truncate_chars(&ident.name, 128), ident.kind);
            if let Some(def) = &ident.definition {
                let _ = write!(text, "{}:{} {}", def.file, def.line, truncate_chars(&def.text, 96));
            }
            let _ = writeln!(text, " | {}", truncate_chars(&ident.candidates.join(", "), 96));
            if text.chars().count() >= 1_900 {
                break;
            }
        }
        let excerpt = self.function.as_ref().map_or_else(String::new, |function| {
            format!("\nEnclosing function: @{} (lines {}–{})\n{}",
                truncate_chars(&function.name, 48), function.start_line, function.end_line, function.text)
        });
        let excerpt = truncate_chars(&excerpt, MAX_LLM_CHARS);
        let prefix_budget = MAX_LLM_CHARS - excerpt.chars().count();
        let mut text = truncate_chars(text.trim_end(), prefix_budget).to_owned();
        text.push_str(excerpt);
        text
    }
}

fn truncate_chars(text: &str, limit: usize) -> &str {
    text.char_indices().nth(limit).map_or(text, |(index, _)| &text[..index])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Usage {
    Value,
    Call,
    Instruction,
}

struct MessageDetail<'a> {
    category: DiagnosticCategory,
    name: Option<&'a str>,
    usage: Usage,
}

fn classify_message(message: &str) -> MessageDetail<'_> {
    use DiagnosticCategory::*;
    let message = message.trim();
    let (category, name, usage) = if let Some(name) = message
        .strip_prefix("呼び出し先関数@")
        .and_then(|s| s.strip_suffix("が見つかりません"))
        .or_else(|| message.strip_prefix("関数\"@").or_else(|| message.strip_prefix("式中関数\"@"))
            .and_then(|s| s.strip_suffix("\"が見つかりません")))
        .or_else(|| message.strip_prefix('"').and_then(|s| s.strip_suffix("\"は定義された関数ではありません")))
    {
        (UnknownFunction, Some(name), Usage::Call)
    } else if let Some((name, _)) = [
        "\"は解釈できない識別子です", "\"は解釈できない命令または識別子です",
        "\"はこの関数中では定義されていません",
    ].iter().find_map(|suffix| message.split_once(suffix)) {
        (UnknownIdentifier, name.split_once('"').map(|(_, name)| name), Usage::Value)
    } else if let Some((name, _)) = [" の定義が見つかりません", "の定義が見つかりません"]
        .iter().find_map(|suffix| message.strip_prefix("プライベート変数")?.split_once(suffix))
    {
        (UnknownIdentifier, Some(name.trim()), Usage::Value)
    } else if message.contains("引数") && [
        "が多すぎます", "が少なすぎます", "引数の数が正しくありません", "引数が必要です",
        "個でなければなりません", "引数が不足しています", "余分な引数があります",
    ].iter().any(|part| message.contains(part)) {
        if let Some((name, _)) = message.split_once("関数の引数")
            .or_else(|| message.split_once("関数には少なくとも")) {
            (ArgumentCount, Some(name), Usage::Call)
        } else if let Some(name) = message.strip_prefix("関数@")
            .and_then(|s| s.split_once("に指定された引数").map(|(name, _)| name))
        {
            (ArgumentCount, Some(name), Usage::Call)
        } else {
            let name = message.split_once("の引数").or_else(|| message.split_once("に余分な引数"))
                .map(|(name, _)| name.trim_end_matches("命令"));
            (ArgumentCount, name, Usage::Instruction)
        }
    } else if let Some(name) = ["関数名", "変数名", "マクロ名"].iter()
        .find_map(|prefix| message.strip_prefix(prefix))
        .and_then(|s| ["はユーザー定義の広域変数名に使用されています",
            "はEmueraの予約語です", "はEmueraの命令名として使われています",
            "はEmueraの変数名として使われています", "はマクロに使用されています",
            "は既にマクロ名に使用されています", "は参照型関数名に使用されています",
            "は参照型関数の名称に使用されています",
        ].iter().find_map(|suffix| s.strip_suffix(suffix)))
    {
        (NameConflict, Some(name), Usage::Value)
    } else if let Some(name) = message.strip_prefix("プライベート変数")
        .and_then(|s| s.strip_suffix("は既に定義されています"))
    {
        (NameConflict, Some(name), Usage::Value)
    } else if ["式が異常です", "式が不正です", "式が空", "式ではありません",
        "比較演算子が連続", "に対応する')'が見つかりません", "に対応する']'が見つかりません",
    ].iter().any(|part| message.contains(part)) {
        (ExpressionError, None, Usage::Value)
    } else {
        (Other, None, Usage::Value)
    };
    MessageDetail { category, name: name.filter(|name| is_identifier(name)), usage }
}

fn identifier_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_identifier(name: &str) -> bool {
    name.chars().next().is_some_and(|c| !c.is_ascii_digit())
        && name.chars().all(identifier_char)
}

struct Token<'a> {
    name: &'a str,
    offset: usize,
    usage: Usage,
}

fn line_tokens(line: &str) -> Vec<Token<'_>> {
    let mut tokens: Vec<Token<'_>> = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        if ch == ';' {
            break;
        }
        if ch == '"' {
            while let Some((_, quoted)) = chars.next() {
                if quoted == '\\' {
                    chars.next();
                } else if quoted == '"' {
                    break;
                }
            }
        } else if identifier_char(ch) {
            while chars.next_if(|&(_, ch)| identifier_char(ch)).is_some() {}
            let end = chars.peek().map_or(line.len(), |&(i, _)| i);
            let name = &line[offset..end];
            if !is_identifier(name) {
                continue;
            }
            let usage = if tokens.is_empty() && line[..offset].trim().is_empty() {
                Usage::Instruction
            } else if line[..offset].trim() == "@"
                || (tokens.len() == 1 && tokens[0].usage == Usage::Instruction
                && is_static_call(tokens[0].name) && line[tokens[0].offset + tokens[0].name.len()..offset].trim().is_empty())
                || line[end..].trim_start().starts_with('(')
            {
                Usage::Call
            } else {
                Usage::Value
            };
            tokens.push(Token { name, offset, usage });
        }
    }
    tokens
}

fn is_static_call(name: &str) -> bool {
    ["CALL", "JUMP", "TRYCALL", "TRYJUMP", "TRYCCALL", "TRYCJUMP", "CALLF", "TRYCALLF"].iter()
        .any(|instruction| name.eq_ignore_ascii_case(instruction))
}

fn label_name(line: &str) -> Option<&str> {
    let name = line.trim_start().strip_prefix('@')?.trim_start()
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | ',' | ';' | ':')).next()?;
    (!name.is_empty()).then_some(name)
}

fn function_span<'a>(lines: &[&'a str], index: usize) -> Option<(usize, usize, &'a str)> {
    let (start, name) = lines.get(..=index)?.iter().enumerate().rev()
        .find_map(|(i, line)| label_name(line).map(|name| (i, name)))?;
    let end = lines[index + 1..].iter().position(|line| label_name(line).is_some())
        .map_or(lines.len(), |i| index + 1 + i);
    Some((start, end, name))
}

fn signature(name: &str, usage: Usage) -> Option<BuiltinSignature> {
    let name = name.to_ascii_uppercase();
    // Curated from methods/{chara,math,string}.rs::check_args and arg_builder.rs.
    // These are the bounds across supported argument types. The summary records
    // type-dependent restrictions, and methods without a verified spec are omitted.
    let (min_args, max_args, summary) = match (usage, name.as_str()) {
        (Usage::Call, "FINDELEMENT" | "FINDLASTELEMENT") => (2, Some(5),
            "配列, 検索値[, 開始位置[, 終了位置[, 完全一致フラグ]]]。整数配列では最大4引数、文字列配列では最大5引数。"),
        (Usage::Call, "FINDCHARA" | "FINDLASTCHARA") => (2, Some(4), "キャラクタ変数, 検索値[, 開始位置[, 終了位置]]"),
        (Usage::Call, "ARRAYMSORT") => (1, None, "ソートキー配列[, 連動して並べ替える配列, …]"),
        (Usage::Call, "VARSIZE") => (1, Some(2), "変数名の文字列[, 次元]"),
        (Usage::Call, "SUMARRAY" | "MINARRAY" | "MAXARRAY") => (1, Some(3), "整数配列[, 開始位置[, 終了位置]]"),
        (Usage::Call, "MATCH") => (2, Some(4), "一次元配列, 検索値[, 開始位置[, 終了位置]]"),
        (Usage::Call, "STRLENS" | "STRLENSU" | "TOINT" | "TOUPPER" | "TOLOWER" | "ISNUMERIC") => (1, Some(1), "文字列"),
        (Usage::Call, "TOSTR") => (1, Some(2), "整数[, 書式]"),
        (Usage::Call, "REPLACE") => (3, Some(4), "文字列, 検索パターン, 置換文字列または配列[, モード]"),
        (Usage::Call, "SUBSTRING" | "SUBSTRINGU") => (1, Some(3), "文字列[, 開始位置[, 長さ]]"),
        (Usage::Call, "STRFIND" | "STRFINDU") => (2, Some(3), "文字列, 検索文字列[, 開始位置]"),
        (Usage::Call, "STRCOUNT") => (2, Some(2), "文字列, 検索文字列"),
        (Usage::Call, "STRJOIN") => (1, Some(4), "配列[, 区切り文字[, 開始位置[, 個数]]]"),
        (Usage::Instruction, "SPLIT") => (3, Some(4), "文字列, 区切り文字, 出力先配列[, 個数の出力先]"),
        (Usage::Instruction, "ARRAYSHIFT") => (3, Some(5), "配列, シフト量, 補充値[, 開始位置[, 個数]]"),
        (Usage::Instruction, "ARRAYREMOVE") => (3, Some(3), "配列, 開始位置, 個数"),
        (Usage::Instruction, "RETURNF") => (1, Some(1), "戻り値"),
        _ => return None,
    };
    Some(BuiltinSignature { name, min_args, max_args, summary: summary.into() })
}

type ReadSource<'a> = dyn Fn(&str) -> Option<(String, String)> + 'a;

struct SourceLookup<'a> {
    diagnostic: Option<(&'a str, &'a str)>,
    loaded: BTreeMap<String, Option<(String, String)>>,
    read: &'a ReadSource<'a>,
    erb: Option<PathBuf>,
}

impl SourceLookup<'_> {
    fn definition(&mut self, pos: &ScriptPosition, name: &str, ignore_case: bool) -> Option<SourceRef> {
        let index = usize::try_from(pos.line_no).ok()?.checked_sub(1)?;
        let (file, text) = match self.diagnostic.filter(|(file, _)| matches_filename(file, &pos.filename)) {
            Some(source) => source,
            None => {
                if self.loaded.len() >= 16 && !self.loaded.contains_key(&*pos.filename) {
                    return None;
                }
                let erb = self.erb.as_ref().map(|dir| dir.join(&*pos.filename));
                let (file, text) = self.loaded.entry(pos.filename.to_string())
                    .or_insert_with(|| {
                        erb.as_deref().and_then(Path::to_str).and_then(self.read)
                            .or_else(|| (self.read)(&pos.filename))
                    }).as_ref()?;
                (file.as_str(), text.as_str())
            }
        };
        let text = text.lines().nth(index)?;
        same_name(label_name(text)?, name, ignore_case).then(|| source_ref(file, index + 1, text))
    }
}

fn source_ref(file: &str, line: usize, text: &str) -> SourceRef {
    SourceRef { file: file.into(), line, text: text.into() }
}

fn same_name(a: &str, b: &str, ignore_case: bool) -> bool {
    a == b || (ignore_case && a.eq_ignore_ascii_case(b))
}

fn matches_filename(file: &str, loader_filename: &str) -> bool {
    let file = Path::new(file);
    let mut parts = file.components();
    let erb_relative = parts.next().filter(|part| part.as_os_str().eq_ignore_ascii_case("erb"))
        .map(|_| parts.as_path());
    erb_relative == Some(Path::new(loader_filename))
        || (Path::new(loader_filename).has_root() && file == Path::new(loader_filename))
}

fn declaration(line: &str) -> Option<(&str, IdentifierKind)> {
    let line = line.split_once(';').map_or(line, |(code, _)| code);
    let mut words = line.trim_start().strip_prefix('#')?.split(|c: char| c.is_whitespace()
        || matches!(c, ',' | '=' | '(')).filter(|word| !word.is_empty());
    let directive = words.next()?.to_ascii_uppercase();
    match directive.as_str() {
        "DIM" | "DIMS" => {
            let name = words.find(|word| !["CONST", "REF", "STATIC", "DYNAMIC", "GLOBAL", "SAVEDATA", "CHARADATA"]
                .iter().any(|kw| word.eq_ignore_ascii_case(kw)))?;
            Some((name, IdentifierKind::UserVariable))
        }
        "DEFINE" => Some((words.next()?, IdentifierKind::Macro)),
        _ => None,
    }
}

fn fill_header_definitions(
    root: &Path,
    search_subdirectory: bool,
    ignore_case: bool,
    read: &ReadSource<'_>,
    origin: Option<&SourceRef>,
    identifiers: &mut [IdentifierInfo],
) {
    let mut pending: Vec<_> = identifiers.iter_mut().filter(|ident| ident.definition.is_none()
        && matches!(ident.kind, IdentifierKind::UserVariable | IdentifierKind::Macro)).collect();
    if pending.is_empty() {
        return;
    }
    let Ok(root) = root.canonicalize() else { return };
    let Ok(erb) = emuera_core::ci_join(&root, "erb").canonicalize() else { return };
    if !erb.starts_with(&root) {
        return;
    }
    // Globals and macros are loaded from ERH, not function-local ERB #DIM lines.
    // Bound directory work and decoded input independently on large installations.
    let mut dirs = vec![erb];
    let mut entries_left = 8_192;
    let mut bytes_left: u64 = 2 * 1024 * 1024;
    while let Some(dir) = dirs.pop() {
        if entries_left == 0 || bytes_left == 0 {
            break;
        }
        let Ok(entries) = fs::read_dir(dir) else { continue };
        let mut entries: Vec<_> = entries.take(entries_left + 1).filter_map(Result::ok).collect();
        if entries.len() > entries_left {
            break;
        }
        entries_left -= entries.len();
        entries.sort_unstable_by_key(|entry| entry.file_name());
        let mut subdirs = Vec::new();
        for entry in entries {
            let Ok(kind) = entry.file_type() else { continue };
            if search_subdirectory && kind.is_dir() {
                subdirs.push(entry.path());
            }
            if !kind.is_file() || !Path::new(&entry.file_name()).extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("erh"))
            {
                continue;
            }
            let Ok(metadata) = entry.metadata() else { continue };
            if metadata.len() > bytes_left {
                continue;
            }
            bytes_left -= metadata.len();
            let path = entry.path();
            let Some(relative) = path.strip_prefix(&root).ok().and_then(Path::to_str) else { continue };
            let Some((file, text)) = read(relative) else { continue };
            for (i, line) in text.lines().enumerate() {
                if origin.is_some_and(|origin| origin.file == file && origin.line == i + 1) {
                    continue;
                }
                let Some((name, kind)) = declaration(line) else { continue };
                pending.retain_mut(|ident| {
                    if ident.kind == kind && same_name(&ident.name, name, ignore_case) {
                        ident.definition = Some(source_ref(&file, i + 1, line));
                        false
                    } else {
                        true
                    }
                });
                if pending.is_empty() {
                    return;
                }
            }
        }
        dirs.extend(subdirs.into_iter().rev());
    }
}

fn ranked_candidates<'a>(name: &str, names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let query: Vec<_> = name.chars().flat_map(char::to_uppercase).collect();
    if query.len() > 128 {
        return Vec::new();
    }
    let limit = if query.len() <= 2 { 0 } else { query.len().div_ceil(5).min(4) };
    let mut candidate = Vec::new();
    let mut row = Vec::new();
    let mut matches = Vec::new();
    for other in names {
        if name == other || (other.is_ascii() && query.len().abs_diff(other.len()) > limit) {
            continue;
        }
        candidate.clear();
        candidate.extend(other.chars().flat_map(char::to_uppercase).take(query.len() + limit + 1));
        if let Some(distance) = edit_distance(&query, &candidate, limit, &mut row)
            && is_identifier(other)
        {
            matches.push((distance, query.len().abs_diff(candidate.len()), other));
        }
    }
    matches.sort_unstable();
    let mut seen = HashSet::new();
    matches.into_iter().filter_map(|(_, _, name)| seen.insert(name.to_uppercase()).then_some(name))
        .take(5).map(str::to_owned).collect()
}

fn edit_distance(a: &[char], b: &[char], limit: usize, row: &mut Vec<usize>) -> Option<usize> {
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    // Trim the common ends before scoring, especially for long function names with an ID suffix.
    let prefix = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    row.clear();
    row.extend(0..=b.len());
    for (i, a) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        let mut best = row[0];
        for (j, b) in b.iter().enumerate() {
            let old = row[j + 1];
            row[j + 1] = (diagonal + usize::from(a != b)).min(old + 1).min(row[j] + 1);
            diagonal = old;
            best = best.min(row[j + 1]);
        }
        if best > limit {
            return None;
        }
    }
    let distance = row[b.len()];
    (distance <= limit).then_some(distance)
}

fn replacement_for(
    original: &str, tokens: &[Token<'_>], name: &str, candidate: &str, usage: Usage, ignore_case: bool,
) -> Option<String> {
    // Formatted text can contain both literal text and identifiers, including inside quotes.
    // Only emit an edit for an ordinary source token in a compatible syntactic position.
    if original.trim_start().starts_with(['@', '#', '$']) || original.contains("@\"")
        || tokens.first().is_some_and(|token| {
            let instruction = token.name.to_ascii_uppercase();
            instruction.starts_with("PRINT") || instruction.contains("FORM") || instruction.starts_with("DATA")
        })
    {
        return None;
    }
    let mut matching = tokens.iter().filter(|t| same_name(t.name, name, ignore_case));
    let token = matching.next()?;
    if matching.next().is_some() || (usage == Usage::Call && token.usage != Usage::Call) {
        return None;
    }
    if usage == Usage::Value && token.usage == Usage::Instruction
        && !original[token.offset + token.name.len()..].trim_start()
            .starts_with(['=', ':', '+', '-', '*', '/', '%', '&', '|', '^'])
    {
        return None;
    }
    let mut replacement = original.to_owned();
    replacement.replace_range(token.offset..token.offset + token.name.len(), candidate);
    Some(replacement)
}

pub(crate) fn analyze<'game>(
    message: &str,
    position: Option<&ScriptPosition>,
    root: Option<&Path>,
    game: Option<&'game RuntimeGame>,
    read: impl Fn(&str) -> Option<(String, String)>,
) -> DiagnosticAnalysis {
    let detail = classify_message(message);
    let source = position.and_then(|pos| read(&pos.filename));
    let line = position.and_then(|pos| usize::try_from(pos.line_no).ok()).filter(|line| *line > 0);
    let index = line.map(|line| line - 1);
    let lines: Vec<_> = source.as_ref().map_or_else(Vec::new, |(_, text)| text.lines().collect());
    let current = index.and_then(|i| lines.get(i).copied()).unwrap_or_default();
    let tokens = line_tokens(current);
    let span = index.and_then(|i| function_span(&lines, i));
    let function = source.as_ref().zip(index).zip(span).map(|(((file, _), i), (start, end, name))|
        function_excerpt(file, &lines, i, start, end, name));
    let private_declarations: Vec<_> = span.into_iter().flat_map(|(start, end, _)| start..end)
        .filter_map(|i| {
            let (name, kind) = declaration(lines[i])?;
            (kind == IdentifierKind::UserVariable).then_some((name, i))
        }).collect();
    let idents = game.map(|game| &game.idents);
    let ic_var = idents.is_none_or(|idents| idents.ic_variable());
    let ic_func = idents.is_none_or(|idents| idents.ic_function());
    let csv = game.into_iter().flat_map(|game| &game.constant.name_to_int_dics);
    let mut lookup = SourceLookup {
        diagnostic: source.as_ref().map(|(file, text)| (file.as_str(), text.as_str())),
        loaded: BTreeMap::new(),
        read: &read,
        erb: root.and_then(|dir| emuera_core::ci_join(dir, "erb").file_name().map(PathBuf::from)),
    };

    let matches_primary = |name| detail.name.is_some_and(|primary|
        same_name(name, primary, if detail.usage == Usage::Call { ic_func } else { ic_var }));
    let primary_usage = detail.name.and_then(|_| tokens.iter().find(|token| matches_primary(token.name)))
        .map_or(detail.usage, |token| {
            if detail.category == DiagnosticCategory::UnknownIdentifier && token.usage == Usage::Call {
                Usage::Call
            } else {
                detail.usage
            }
        });
    let quoted = message.split(['"', '「', '」']).skip(1).step_by(2)
        .map(|name| name.strip_prefix('@').map_or((name, Usage::Value), |name| (name, Usage::Call)))
        .filter(|(name, _)| is_identifier(name) && !matches_primary(name));
    let mut seen = HashSet::new();
    let names = detail.name.map(|name| (name, primary_usage)).into_iter().chain(quoted)
        .chain(tokens.iter().filter(|token| !matches_primary(token.name)).map(|token| (token.name, token.usage)))
        .filter(|(name, _)| seen.insert(*name)).take(MAX_IDENTIFIERS);

    let mut identifiers: Vec<_> = names.map(|(name, usage)| {
        let mut definition = None;
        let mut candidates = Vec::new();
        let primary = matches_primary(name);
        let name_type = idents.and_then(|idents| idents.get_defined_name_type(name));
        let builtin_method = idents.is_some_and(|idents| idents.get_builtin_method(name).is_some());
        let user_label = game.and_then(|game| {
            let key = game.idents.norm_func(name);
            let id = game.program.resolve_non_event(&key).or_else(|| game.program.event_bucket(&key)
                .and_then(|bucket| bucket.ordered_labels().into_iter().next()))?;
            Some(game.program.get_label(id))
        });
        let lexical_declaration = source.as_ref().and_then(|(file, _)| {
            let (_, i) = private_declarations.iter().find(|(declared, i)| {
                same_name(name, declared, ic_var)
                    && !(primary && detail.category == DiagnosticCategory::NameConflict && index == Some(*i))
            })?;
            Some(source_ref(file, i + 1, lines[*i]))
        });
        let unresolved = primary && matches!(detail.category, DiagnosticCategory::UnknownFunction | DiagnosticCategory::UnknownIdentifier);
        let kind = if unresolved {
            IdentifierKind::Unknown
        } else if builtin_method {
            IdentifierKind::BuiltinFunction
        } else if usage == Usage::Call && user_label.is_some() {
            IdentifierKind::UserFunction
        } else if name_type == Some(DefinedNameType::SystemInstruction) {
            IdentifierKind::BuiltinInstruction
        } else if name_type == Some(DefinedNameType::SystemVariable) || VariableCode::from_name(name, ic_var).is_some() {
            IdentifierKind::BuiltinVariable
        } else if primary && detail.category == DiagnosticCategory::NameConflict
            && message.ends_with("ユーザー定義の広域変数名に使用されています")
        {
            IdentifierKind::UserVariable
        } else if idents.is_some_and(|idents| idents.has_macro(name))
            || (primary && detail.category == DiagnosticCategory::NameConflict
                && ["はマクロに使用されています", "は既にマクロ名に使用されています"]
                    .iter().any(|suffix| message.ends_with(suffix)))
        {
            IdentifierKind::Macro
        } else if name_type == Some(DefinedNameType::UserGlobalVariable) || lexical_declaration.is_some() {
            IdentifierKind::UserVariable
        } else if user_label.is_some() || idents.is_some_and(|idents| idents.get_user_method_sig(name).is_some()) {
            IdentifierKind::UserFunction
        } else if csv.clone().any(|table| table.contains_key(name)) {
            IdentifierKind::CsvName
        } else {
            IdentifierKind::Unknown
        };
        match kind {
            IdentifierKind::UserFunction => {
                definition = user_label.and_then(|label| lookup.definition(&label.position, name, ic_func));
            }
            IdentifierKind::UserVariable if name_type != Some(DefinedNameType::UserGlobalVariable)
                && !(primary && message.ends_with("ユーザー定義の広域変数名に使用されています")) =>
            {
                definition = lexical_declaration;
            }
            IdentifierKind::Unknown if name_type != Some(DefinedNameType::Reserved) => {
                candidates = if usage == Usage::Call {
                    ranked_candidates(name, game.into_iter().flat_map(|game| &game.program.labels)
                        .filter(|label| !label.is_error && !label.is_event).map(|label| &*label.name))
                } else {
                    ranked_candidates(name, VariableCode::all_defined()
                        .filter(|code| idents.is_none_or(|idents| !idents.is_forbidden_var(*code)))
                        .map(|code| -> &'game str { code.canonical_name() })
                        .chain(game.into_iter().flat_map(|game|
                            game.var_data.user_def_defs.iter().chain(&game.var_data.user_def_chara_defs)
                                .map(|def| def.name.as_str())))
                        .chain(csv.clone().flatten().map(|(name, _)| name.as_str())))
                };
            }
            _ => {}
        }
        IdentifierInfo { name: name.into(), kind, definition, candidates }
    }).collect();

    let conflict_origin = (detail.category == DiagnosticCategory::NameConflict).then(|| {
        let (file, _) = source.as_ref()?;
        let line = line?;
        let name = detail.name?;
        let declared = label_name(current).or_else(|| declaration(current).map(|(name, _)| name))?;
        same_name(name, declared, ic_var || ic_func).then(|| source_ref(file, line, current))
    }).flatten();
    if let Some(root) = root {
        fill_header_definitions(root, game.is_none_or(|game| game.config.search_subdirectory),
            ic_var, &read, conflict_origin.as_ref(), &mut identifiers);
    }

    let signature = if detail.category == DiagnosticCategory::ArgumentCount && !message.trim_start().starts_with("関数@") {
        detail.name.map(|name| (name, detail.usage))
            .or_else(|| tokens.first().map(|token| (token.name, Usage::Instruction)))
            .and_then(|(name, usage)| signature(name, usage))
    } else {
        None
    };
    if let Some(sig) = &signature
        && let Some(ident) = identifiers.iter_mut().find(|ident| ident.name.eq_ignore_ascii_case(&sig.name))
        && ident.kind == IdentifierKind::Unknown
    {
        ident.kind = if detail.usage == Usage::Call { IdentifierKind::BuiltinFunction } else { IdentifierKind::BuiltinInstruction };
        ident.candidates.clear();
    }

    let mut quick_fixes = Vec::new();
    if let Some(sig) = &signature {
        // Translation key: 「{0}」の引数仕様
        quick_fixes.push(QuickFix { kind: QuickFixKind::Signature, label: format!("「{}」の引数仕様", sig.name), edit: None });
    }
    if let Some(ident) = identifiers.first().filter(|ident| matches_primary(ident.name.as_str())) {
        let name = &ident.name;
        match detail.category {
            DiagnosticCategory::UnknownFunction | DiagnosticCategory::UnknownIdentifier => {
                for candidate in &ident.candidates {
                    // Translation key: 「{0}」の綴り違いの可能性: {1}
                    let edit = source.as_ref().zip(line).and_then(|((file, _), line)| {
                        let replacement = replacement_for(current, &tokens, name, candidate, primary_usage,
                            if primary_usage == Usage::Call { ic_func } else { ic_var })?;
                        Some(QuickFixEdit { file: file.clone(), line, original: current.into(), replacement })
                    });
                    quick_fixes.push(QuickFix { kind: QuickFixKind::Rename,
                        label: format!("「{name}」の綴り違いの可能性: {candidate}"), edit });
                }
            }
            DiagnosticCategory::NameConflict => {
                for def in conflict_origin.iter().chain(ident.definition.as_ref()) {
                    // Translation key: 「{0}」の定義: {1}
                    quick_fixes.push(QuickFix { kind: QuickFixKind::ShowDefinition,
                        label: format!("「{name}」の定義: {}:{}", def.file, def.line), edit: None });
                }
            }
            _ => {}
        }
    }
    if let Some(origin) = conflict_origin {
        let declared = label_name(&origin.text).map(|name| (name, IdentifierKind::UserFunction))
            .or_else(|| declaration(&origin.text));
        if let Some((name, kind)) = declared
            && identifiers.first().and_then(|ident| ident.definition.as_ref()) != Some(&origin)
        {
            identifiers.insert(1, IdentifierInfo {
                name: name.into(), kind, definition: Some(origin), candidates: Vec::new(),
            });
            identifiers.truncate(MAX_IDENTIFIERS);
        }
    }

    DiagnosticAnalysis { category: detail.category, resolved_file: source.map(|(file, _)| file),
        line, function, identifiers, signature, quick_fixes }
}

fn function_excerpt(file: &str, lines: &[&str], index: usize, start: usize, end: usize, name: &str) -> FunctionExcerpt {
    let center = format!("{}: {}", index + 1, truncate_chars(lines[index], MAX_EXCERPT_CHARS - 24));
    let mut chars_left = MAX_EXCERPT_CHARS - center.chars().count();
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut left = start..index;
    let mut right = index + 1..end;
    // Expand around the diagnostic, stopping independently on each side.
    for side in [true, false].into_iter().cycle().take(MAX_EXCERPT_LINES - 1) {
        let next = if side { left.next_back().or_else(|| right.next()) }
            else { right.next().or_else(|| left.next_back()) };
        let Some(i) = next else { break };
        let numbered = format!("{}: {}", i + 1, truncate_chars(lines[i], chars_left));
        let cost = numbered.chars().count() + 1;
        if cost > chars_left {
            if i < index { left = 0..0; } else { right = 0..0; }
            continue;
        }
        chars_left -= cost;
        if i < index { before.push(numbered); } else { after.push(numbered); }
    }
    let text = before.into_iter().rev().chain([center]).chain(after).collect::<Vec<_>>().join("\n");
    FunctionExcerpt { name: name.into(), file: file.into(), start_line: start + 1, end_line: end, text }
}
