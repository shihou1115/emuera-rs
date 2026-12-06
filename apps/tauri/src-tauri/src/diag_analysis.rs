//! Deterministic ERB diagnostic context for the UI and optional LLM explanation.

use std::{collections::{BTreeMap, HashSet}, fmt::Write, fs, path::{Path, PathBuf}};

use emuera_core::ScriptPosition;
use emuera_data::VariableCode;
use emuera_llm::{estimate_tokens, trim_head_to_token_budget, trim_to_token_budget};
use emuera_runtime::{DefinedNameType, RuntimeGame};
use serde::{Deserialize, Serialize};

const MAX_EXCERPT_LINES: usize = 120;
const MAX_EXCERPT_CHARS: usize = 6_000;
const MAX_LLM_CHARS: usize = 8_000;
const MAX_LLM_TOKENS: usize = 2_600;
const MAX_LLM_EXCERPT_TOKENS: usize = 1_800;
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
    Syntax,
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
            let file = file.replace('\\', "/");
            let line = self.line.unwrap_or_default();
            let _ = writeln!(text, "Source: {file}:{line}");
        }
        if let (Some(function), Some(line_no)) = (&self.function, self.line)
            && let Some(diag_line) = find_numbered_line(&function.text, line_no)
        {
            let bounded = trim_head_to_token_budget(diag_line, 600);
            let _ = writeln!(
                text,
                "Diagnostic line (exact line reported by the error; leading \"N: \" is the line number):\n{bounded}"
            );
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
            if text.chars().count() >= 1_900 || estimate_tokens(&text) >= 1_400 {
                break;
            }
        }
        if !self.quick_fixes.is_empty() {
            text.push_str("Static analysis hints / quick fixes:\n");
            let mut hint_chars = 0usize;
            for fix in self.quick_fixes.iter().take(5) {
                let mut entry = format!("- {}", truncate_chars(&fix.label, 128));
                if let Some(edit) = &fix.edit {
                    let _ = write!(entry, " -> {}", truncate_chars(&edit.replacement, 200));
                }
                entry.push('\n');
                let len = entry.chars().count();
                if hint_chars + len > 600 && hint_chars > 0 {
                    break;
                }
                text.push_str(&entry);
                hint_chars += len;
            }
        }
        let excerpt = self.function.as_ref().map_or_else(String::new, |function| {
            let prefix_tokens = estimate_tokens(text.trim_end());
            let header = format!("\nEnclosing function: @{} (lines {}–{})\n",
                truncate_chars(&function.name, 48), function.start_line, function.end_line);
            let excerpt_budget = MAX_LLM_TOKENS
                .saturating_sub(prefix_tokens + estimate_tokens(&header))
                .min(MAX_LLM_EXCERPT_TOKENS);
            let window = focused_function_excerpt(function, self.line, self.category, excerpt_budget);
            if window.is_empty() {
                String::new()
            } else {
                format!("{header}{window}")
            }
        });
        let excerpt = truncate_chars(&excerpt, MAX_LLM_CHARS);
        let prefix_budget = MAX_LLM_CHARS - excerpt.chars().count();
        let mut out = truncate_chars(text.trim_end(), prefix_budget).to_owned();
        out.push_str(excerpt);
        if estimate_tokens(&out) > MAX_LLM_TOKENS {
            out = trim_to_token_budget(&out, MAX_LLM_TOKENS);
        }
        out
    }
}

fn is_numbered_line(entry: &str, line_no: usize) -> bool {
    let digits = entry.split_once(':').map(|(n, _)| n).unwrap_or("");
    digits.parse::<usize>().ok() == Some(line_no)
}

fn find_numbered_line(text: &str, line_no: usize) -> Option<&str> {
    text.lines().find(|entry| is_numbered_line(entry, line_no))
}

fn focused_function_excerpt(
    function: &FunctionExcerpt,
    line: Option<usize>,
    category: DiagnosticCategory,
    token_budget: usize,
) -> String {
    if token_budget < 16 {
        return String::new();
    }
    let lines: Vec<&str> = function.text.lines().collect();
    if lines.is_empty() {
        return String::new();
    }
    let Some(idx) = line.and_then(|line_no| lines.iter().position(|entry| is_numbered_line(entry, line_no))) else {
        return trim_to_token_budget(&function.text, token_budget);
    };
    let radius = if category == DiagnosticCategory::ExpressionError { 12 } else { 20 };
    let center = trim_head_to_token_budget(lines[idx], token_budget);
    let mut tokens_left = token_budget.saturating_sub(estimate_tokens(&center));
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut left = idx.saturating_sub(radius)..idx;
    let mut right = (idx + 1)..(idx + 1 + radius).min(lines.len());
    for side in [true, false].into_iter().cycle() {
        let next = if side { left.next_back().or_else(|| right.next()) }
            else { right.next().or_else(|| left.next_back()) };
        let Some(i) = next else { break };
        let cost = estimate_tokens(lines[i]) + 1;
        if cost > tokens_left {
            if i < idx { left = 0..0; } else { right = 0..0; }
            continue;
        }
        tokens_left -= cost;
        if i < idx { before.push(lines[i]); } else { after.push(lines[i]); }
    }
    before.into_iter().rev().chain([center.as_str()]).chain(after).collect::<Vec<_>>().join("\n")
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
        (UnknownIdentifier, name.rsplit_once('"').map(|(_, name)| name), Usage::Value)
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
        "対応する'%'が見つかりません", "対応する'}'が見つかりません", "エスケープ文字\\の後に文字がありません",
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

fn is_form_str_instruction(name: &str) -> bool {
    [
        "PRINTFORM", "PRINTFORML", "PRINTFORMW", "PRINTFORMN",
        "PRINTFORMK", "PRINTFORMKL", "PRINTFORMKW",
        "PRINTFORMD", "PRINTFORMDL", "PRINTFORMDW",
        "PRINTSINGLEFORM", "PRINTSINGLEFORMK", "PRINTSINGLEFORMD",
        "PRINTFORMC", "PRINTFORMLC", "PRINTFORMCK", "PRINTFORMLCK", "PRINTFORMCD", "PRINTFORMLCD",
        "PRINTPLAINFORM", "REUSELASTLINE", "PUTFORM", "STRLENFORM", "STRLENFORMU",
        "DRAWLINEFORM", "DATAFORM", "DEBUGPRINTFORM", "DEBUGPRINTFORML", "THROW", "ENCODETOUNI",
    ].iter().any(|instruction| name.eq_ignore_ascii_case(instruction))
}

fn is_raw_str_instruction(name: &str) -> bool {
    [
        "PRINT", "PRINTL", "PRINTW", "PRINTN",
        "PRINTK", "PRINTKL", "PRINTKW",
        "PRINTD", "PRINTDL", "PRINTDW",
        "PRINTSINGLE", "PRINTSINGLEK", "PRINTSINGLED",
        "PRINTC", "PRINTLC", "PRINTCK", "PRINTLCK", "PRINTCD", "PRINTLCD",
        "PRINTPLAIN", "CUSTOMDRAWLINE", "DATA", "DEBUGPRINT", "DEBUGPRINTL",
    ].iter().any(|instruction| name.eq_ignore_ascii_case(instruction))
}

fn leading_instruction(line: &str) -> Option<(Token<'_>, usize)> {
    let mut chars = line.char_indices().peekable();
    while let Some(&(offset, ch)) = chars.peek() {
        if !ch.is_whitespace() {
            if !identifier_char(ch) {
                return None;
            }
            while chars.next_if(|&(_, ch)| identifier_char(ch)).is_some() {}
            let end = chars.peek().map_or(line.len(), |&(i, _)| i);
            let name = &line[offset..end];
            return is_identifier(name)
                .then_some((Token { name, offset, usage: Usage::Instruction }, end));
        }
        chars.next();
    }
    None
}

fn skip_quoted_string_in(slice: &str, start_after_quote: usize) -> usize {
    let mut chars = slice[start_after_quote..].char_indices();
    while let Some((offset, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == '"' {
            return start_after_quote + offset + '"'.len_utf8();
        }
    }
    slice.len()
}

fn scan_delimited_span(slice: &str, start_after_open: usize, close: char) -> Option<usize> {
    let mut index = start_after_open;
    while index < slice.len() {
        let ch = slice[index..].chars().next()?;
        let next = index + ch.len_utf8();
        if ch == '"' {
            index = skip_quoted_string_in(slice, next);
        } else if ch == close {
            return Some(index);
        } else {
            index = next;
        }
    }
    None
}

fn scan_yen_at_cond(slice: &str, start_after_at: usize) -> Option<usize> {
    let mut index = start_after_at;
    while index < slice.len() {
        let ch = slice[index..].chars().next()?;
        let next = index + ch.len_utf8();
        if ch == '"' {
            index = skip_quoted_string_in(slice, next);
        } else if ch == '?' {
            return Some(index);
        } else {
            index = next;
        }
    }
    None
}

enum FormEvent<'a> {
    Expr(&'a str, usize),
    Unclosed(char, usize),
}

fn visit_form_slice<'a>(
    slice: &'a str,
    base: usize,
    stop_at_quote: bool,
    mut on_event: impl FnMut(FormEvent<'a>),
) -> usize {
    let mut in_yen_at = false;
    let mut index = 0usize;
    while index < slice.len() {
        let Some(ch) = slice[index..].chars().next() else { break };
        let next = index + ch.len_utf8();
        match ch {
            '"' if stop_at_quote => return next,
            '\\' => match slice[next..].chars().next() {
                Some('@') => {
                    let after_at = next + '@'.len_utf8();
                    if in_yen_at {
                        in_yen_at = false;
                        index = after_at;
                    } else if let Some(q_idx) = scan_yen_at_cond(slice, after_at) {
                        on_event(FormEvent::Expr(&slice[after_at..q_idx], base + after_at));
                        in_yen_at = true;
                        index = q_idx + '?'.len_utf8();
                    } else {
                        index = after_at;
                    }
                }
                Some(esc) => index = next + esc.len_utf8(),
                None => return slice.len(),
            },
            '%' => {
                if let Some(close_idx) = scan_delimited_span(slice, next, '%') {
                    on_event(FormEvent::Expr(&slice[next..close_idx], base + next));
                    index = close_idx + '%'.len_utf8();
                } else {
                    on_event(FormEvent::Unclosed('%', base + index));
                    return slice.len();
                }
            }
            '{' => {
                if let Some(close_idx) = scan_delimited_span(slice, next, '}') {
                    on_event(FormEvent::Expr(&slice[next..close_idx], base + next));
                    index = close_idx + '}'.len_utf8();
                } else {
                    on_event(FormEvent::Unclosed('{', base + index));
                    return slice.len();
                }
            }
            _ => index = next,
        }
    }
    slice.len()
}

fn find_unclosed_form_delimiter(line: &str, open: char) -> Option<usize> {
    if let Some((first, first_end)) = leading_instruction(line)
        && is_form_str_instruction(first.name)
    {
        let mut found = None;
        visit_form_slice(&line[first_end..], first_end, false, |event| {
            if let FormEvent::Unclosed(ch, offset) = event
                && ch == open
                && found.is_none()
            {
                found = Some(offset);
            }
        });
        return found;
    }
    let mut index = 0usize;
    while index < line.len() {
        if line[index..].starts_with("@\"") {
            let start = index + 2;
            let mut found = None;
            let consumed = visit_form_slice(&line[start..], start, true, |event| {
                if let FormEvent::Unclosed(ch, offset) = event
                    && ch == open
                    && found.is_none()
                {
                    found = Some(offset);
                }
            });
            if found.is_some() {
                return found;
            }
            index = start + consumed;
            continue;
        }
        let Some(ch) = line[index..].chars().next() else { break };
        let next = index + ch.len_utf8();
        if ch == ';' {
            break;
        }
        index = if ch == '"' { skip_quoted_string_in(line, next) } else { next };
    }
    None
}

fn tokenize_expr_slice<'a>(slice: &'a str, base_offset: usize, line: &'a str, tokens: &mut Vec<Token<'a>>) {
    let mut chars = slice.char_indices().peekable();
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
            let end = chars.peek().map_or(slice.len(), |&(i, _)| i);
            let name = &slice[offset..end];
            if !is_identifier(name) {
                continue;
            }
            let full_offset = base_offset + offset;
            let full_end = base_offset + end;
            let usage = if tokens.is_empty() && line[..full_offset].trim().is_empty() {
                Usage::Instruction
            } else if line[..full_offset].trim() == "@"
                || (tokens.len() == 1 && tokens[0].usage == Usage::Instruction
                && is_static_call(tokens[0].name) && line[tokens[0].offset + tokens[0].name.len()..full_offset].trim().is_empty())
                || line[full_end..].trim_start().starts_with('(')
            {
                Usage::Call
            } else {
                Usage::Value
            };
            tokens.push(Token { name, offset: full_offset, usage });
        }
    }
}

fn line_tokens(line: &str) -> Vec<Token<'_>> {
    let mut tokens: Vec<Token<'_>> = Vec::new();
    if let Some((first, first_end)) = leading_instruction(line) {
        if is_raw_str_instruction(first.name) {
            tokens.push(first);
            return tokens;
        }
        if is_form_str_instruction(first.name) {
            tokens.push(first);
            visit_form_slice(&line[first_end..], first_end, false, |event| {
                if let FormEvent::Expr(expr, offset) = event {
                    tokenize_expr_slice(expr, offset, line, &mut tokens);
                }
            });
            return tokens;
        }
    }
    tokenize_expr_slice(line, 0, line, &mut tokens);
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
    declaration_with_type(line).map(|(name, kind, _)| (name, kind))
}

fn declaration_with_type(line: &str) -> Option<(&str, IdentifierKind, bool)> {
    let line = line.split_once(';').map_or(line, |(code, _)| code);
    let mut words = line.trim_start().strip_prefix('#')?.split(|c: char| c.is_whitespace()
        || matches!(c, ',' | '=' | '(')).filter(|word| !word.is_empty());
    let directive = words.next()?.to_ascii_uppercase();
    match directive.as_str() {
        "DIM" | "DIMS" => {
            let name = words.find(|word| !["CONST", "REF", "STATIC", "DYNAMIC", "GLOBAL", "SAVEDATA", "CHARADATA"]
                .iter().any(|kw| word.eq_ignore_ascii_case(kw)))?;
            Some((name, IdentifierKind::UserVariable, directive == "DIMS"))
        }
        "DEFINE" => Some((words.next()?, IdentifierKind::Macro, false)),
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
    let mut prev_prev = Vec::new();
    let mut prev = Vec::new();
    let mut curr = Vec::new();
    let mut matches = Vec::new();
    for other in names {
        if name == other || (other.is_ascii() && query.len().abs_diff(other.len()) > limit) {
            continue;
        }
        candidate.clear();
        candidate.extend(other.chars().flat_map(char::to_uppercase).take(query.len() + limit + 1));
        if let Some(distance) = edit_distance(&query, &candidate, limit, &mut prev_prev, &mut prev, &mut curr)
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

/// Optimal String Alignment (Damerau-Levenshtein with adjacent transpositions at cost 1).
fn edit_distance(
    a: &[char],
    b: &[char],
    limit: usize,
    prev_prev: &mut Vec<usize>,
    prev: &mut Vec<usize>,
    curr: &mut Vec<usize>,
) -> Option<usize> {
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    // Trim the common ends before scoring, especially for long function names with an ID suffix.
    let prefix = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    if a.is_empty() {
        return (b.len() <= limit).then_some(b.len());
    }
    if b.is_empty() {
        return (a.len() <= limit).then_some(a.len());
    }
    prev.clear();
    prev.extend(0..=b.len());
    prev_prev.clear();
    prev_prev.extend(0..=b.len());
    curr.resize(b.len() + 1, 0);
    for i in 1..=a.len() {
        curr[0] = i;
        let mut best = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (prev[j - 1] + cost).min(prev[j] + 1).min(curr[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev_prev[j - 2] + 1);
            }
            curr[j] = val;
            best = best.min(val);
        }
        // A transposition on the next row can lower the minimum by 1, so only prune above limit + 1.
        if best > limit + 1 {
            return None;
        }
        std::mem::swap(prev_prev, prev);
        std::mem::swap(prev, curr);
    }
    let distance = prev[b.len()];
    (distance <= limit).then_some(distance)
}

fn first_call_arg_ident<'a>(line: &'a str, tokens: &[Token<'a>], fn_name: &str) -> Option<&'a str> {
    let token = tokens.iter().find(|t| t.usage == Usage::Call && t.name.eq_ignore_ascii_case(fn_name))?;
    let after_paren = line[token.offset + token.name.len()..].trim_start().strip_prefix('(')?.trim_start();
    let end = after_paren.char_indices().find(|&(_, ch)| !identifier_char(ch))
        .map_or(after_paren.len(), |(i, _)| i);
    let arg = &after_paren[..end];
    is_identifier(arg).then_some(arg)
}

fn resolve_var_is_str(
    name: &str,
    game: Option<&RuntimeGame>,
    private_declarations: &[(&str, usize, bool)],
    ic_var: bool,
) -> Option<bool> {
    if let Some(code) = VariableCode::from_name(name, ic_var) {
        return Some(code.is_str());
    }
    if let Some(def) = game.and_then(|game| {
        game.var_data.user_def_defs.iter().chain(&game.var_data.user_def_chara_defs)
            .find(|def| same_name(&def.name, name, ic_var))
    }) {
        return Some(def.is_str);
    }
    private_declarations.iter()
        .find(|(declared, _, _)| same_name(declared, name, ic_var))
        .map(|(_, _, is_str)| *is_str)
}

fn replacement_for(
    original: &str, tokens: &[Token<'_>], name: &str, candidate: &str, usage: Usage, ignore_case: bool,
) -> Option<String> {
    // Formatted text can contain both literal text and identifiers, including inside quotes.
    // On `is_form_str_instruction` lines `tokens` only covers `%...%` / `{...}` / `\@ ... ?`
    // expressions plus the leading instruction, so replacing a non-instruction token is safe.
    let is_form_instr = tokens.first().is_some_and(|token| {
        token.usage == Usage::Instruction && is_form_str_instruction(token.name)
    });
    if original.trim_start().starts_with(['@', '#', '$']) || original.contains("@\"")
        || (!is_form_instr && tokens.first().is_some_and(|token| {
            let instruction = token.name.to_ascii_uppercase();
            instruction.starts_with("PRINT") || instruction.contains("FORM") || instruction.starts_with("DATA")
        }))
    {
        return None;
    }
    let mut matching = tokens.iter().filter(|t| same_name(t.name, name, ignore_case));
    let token = matching.next()?;
    if matching.next().is_some()
        || (is_form_instr && token.usage == Usage::Instruction)
        || (usage == Usage::Call && token.usage != Usage::Call)
    {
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
            let (name, kind, is_str) = declaration_with_type(lines[i])?;
            (kind == IdentifierKind::UserVariable).then_some((name, i, is_str))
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
            let (_, i, _) = private_declarations.iter().find(|(declared, i, _)| {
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
                definition = user_label.and_then(|label| lookup.definition(&label.position.to_position(), name, ic_func));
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

    let mut signature = if detail.category == DiagnosticCategory::ArgumentCount && !message.trim_start().starts_with("関数@") {
        detail.name.map(|name| (name, detail.usage))
            .or_else(|| tokens.first().map(|token| (token.name, Usage::Instruction)))
            .and_then(|(name, usage)| signature(name, usage))
    } else {
        None
    };
    if let Some(sig) = &mut signature
        && matches!(sig.name.as_str(), "FINDELEMENT" | "FINDLASTELEMENT")
        && let Some(arg) = first_call_arg_ident(current, &tokens, &sig.name)
        && let Some(is_str) = resolve_var_is_str(arg, game, &private_declarations, ic_var)
    {
        let note = if is_str {
            format!("（第1引数 {arg} は文字列配列のため最大5引数）")
        } else {
            format!("（第1引数 {arg} は整数配列のため最大4引数）")
        };
        sig.summary.push_str(&note);
    }
    if let Some(sig) = &signature
        && let Some(ident) = identifiers.iter_mut().find(|ident| ident.name.eq_ignore_ascii_case(&sig.name))
        && ident.kind == IdentifierKind::Unknown
    {
        ident.kind = if detail.usage == Usage::Call { IdentifierKind::BuiltinFunction } else { IdentifierKind::BuiltinInstruction };
        ident.candidates.clear();
    }

    let mut quick_fixes = Vec::new();
    let unclosed_delim = if message.contains("対応する'%'が見つかりません") {
        Some('%')
    } else if message.contains("対応する'}'が見つかりません") {
        Some('{')
    } else {
        None
    };
    if let Some(open) = unclosed_delim
        && let Some(offset) = find_unclosed_form_delimiter(current, open)
        && let (Some((file, _)), Some(line_no)) = (&source, line)
    {
        let mut removed = current.to_owned();
        removed.remove(offset);
        // Translation key: 閉じられていない '{0}' を削除
        quick_fixes.push(QuickFix {
            kind: QuickFixKind::Syntax,
            label: format!("閉じられていない '{open}' を削除"),
            edit: Some(QuickFixEdit { file: file.clone(), line: line_no, original: current.into(), replacement: removed }),
        });
        let mut escaped = current.to_owned();
        escaped.insert(offset, '\\');
        // Translation key: 文字として表示するため '\{0}' にエスケープ
        quick_fixes.push(QuickFix {
            kind: QuickFixKind::Syntax,
            label: format!("文字として表示するため '\\{open}' にエスケープ"),
            edit: Some(QuickFixEdit { file: file.clone(), line: line_no, original: current.into(), replacement: escaped }),
        });
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_unclosed_form_delimiters_past_escaped_and_paired_spans() {
        let escaped_and_paired = r#"PRINTFORML 100\%、%CALLNAME%の\@ DAY % 2 == 0 ? 昼 # 夜 \@%男の逸物"#;
        let offset = find_unclosed_form_delimiter(escaped_and_paired, '%').unwrap();
        assert_eq!(&escaped_and_paired[offset..], "%男の逸物");

        let unclosed_brace = "PRINTFORML {STRLENS(\"}\")}%CALLNAME%{FLAG:0";
        let brace_offset = find_unclosed_form_delimiter(unclosed_brace, '{').unwrap();
        assert_eq!(&unclosed_brace[brace_offset..], "{FLAG:0");

        let form_literal = "LOCALS = @\"ok %CALLNAME%\" + @\"bad %oops\"";
        let str_offset = find_unclosed_form_delimiter(form_literal, '%').unwrap();
        assert_eq!(&form_literal[str_offset..], "%oops\"");
    }

    #[test]
    fn line_tokens_ignores_prose_on_form_and_raw_print_lines() {
        let form = "PRINTFORML ぎゅぶぎゅぶと音を立て%CALLNAME:TARGET%{LOCAL + 1}%未閉じ";
        let names: Vec<_> = line_tokens(form).into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["PRINTFORML", "CALLNAME", "TARGET", "LOCAL"]);

        let raw = "PRINTL これはそのまま表示される文章";
        let raw_names: Vec<_> = line_tokens(raw).into_iter().map(|t| t.name).collect();
        assert_eq!(raw_names, ["PRINTL"]);
    }

    #[test]
    fn damerau_levenshtein_ranks_transpositions_ahead_of_two_edits() {
        let candidates = ranked_candidates("TAREGT", ["TALENT", "TARGET"].into_iter());
        assert_eq!(candidates, ["TARGET", "TALENT"]);

        // Ensure multi-edit pruning at `limit + 1` doesn't miss transpositions right at `limit`.
        let mut pp = Vec::new();
        let mut p = Vec::new();
        let mut c = Vec::new();
        let a: Vec<char> = "XBA".chars().collect();
        let b: Vec<char> = "YAB".chars().collect();
        assert_eq!(edit_distance(&a, &b, 2, &mut pp, &mut p, &mut c), Some(2));
    }
}
