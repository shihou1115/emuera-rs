use std::{collections::HashSet, fs, path::{Path, PathBuf}};

use emuera_console::DisplayLine;
use emuera_core::{Config, ScriptPosition, decode_era_bytes};
use emuera_runtime::{DefinedNameType, IdentifierDictionary, InputRequest, InputResponse, InputType, Process};
use serde::{Deserialize, Serialize};
use emuera_data::{CsvNameTable, VariableCode};

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticContextSnapshot {
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub resolved_file: Option<String>,
    pub excerpt_start_line: usize,
    pub source_excerpt: String,
    #[serde(default)]
    pub related_definitions: Vec<String>,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharaBriefSnapshot {
    pub name: String,
    pub callname: String,
    pub attributes: Vec<String>,
    /// `player` (MASTER), `target` (TARGET), `companion` (other TARGET:1.. entries),
    /// `assistant` (ASSI), or `other` (filler, not known to be in the scene).
    #[serde(default)]
    pub role: String,
    /// Non-zero TALENT names only (the visual-trait candidates among `attributes`).
    #[serde(default)]
    pub talents: Vec<String>,
    /// The game's own image tags: a CSTR named 画像タグ / 外見タグ / IMAGE_TAGS / APPEARANCE.
    #[serde(default)]
    pub image_tags: String,
}

/// CSTR names a game can define to give a character fixed image-generation tags.
pub const IMAGE_TAG_CSTR_NAMES: [&str; 5] = ["画像タグ", "外見タグ", "外見", "IMAGE_TAGS", "APPEARANCE"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisibleButtonSnapshot {
    pub label: String,
    pub value: String,
    pub is_integer: bool,
    pub tooltip: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerContextSnapshot {
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub plain_tail: String,
    /// The newest story lines only: menus of buttons, separators, gauges and blank lines removed.
    #[serde(default)]
    pub scene_tail: String,
    /// Local dictionary inputs only. Never add button labels to the remote LLM payload.
    #[serde(skip)]
    pub light_action: String,
    #[serde(skip)]
    pub light_tail: String,
    /// Newest clothing list attributable to the selected target.
    #[serde(default)]
    pub outfit_hint: String,
    pub total_lines: usize,
    pub characters: Vec<CharaBriefSnapshot>,
    pub buttons: Vec<VisibleButtonSnapshot>,
    pub pending_input: Option<InputRequest>,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnDeltaSnapshot {
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub new_lines_text: String,
    pub since_line: usize,
    pub total_lines: usize,
    pub glossary_names: Vec<String>,
    pub pending_input: Option<InputRequest>,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebugMetadataSnapshot {
    pub loaded: bool,
    pub debug_mode: bool,
    pub title: String,
    pub trace: String,
    pub var_defs: Vec<String>,
    pub chara_count: usize,
    pub has_target: bool,
    pub has_master: bool,
    pub epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DryRunExprResult {
    pub expr: String,
    pub safe: bool,
    pub ok: bool,
    pub value_or_error: String,
}

pub(super) const SCENE_MAX_LINES: usize = 24;
pub(super) const SCENE_MAX_CHARS: usize = 2400;
/// How far back (logical lines) to look for story text and an outfit line.
pub(super) const SCENE_SCAN_LINES: usize = 400;

/// Remember the last accepted choice across WAITs, without retaining the entire console.
#[derive(Default)]
pub(super) struct LightTurn {
    pub(super) action: String,
    boundary: Option<(i32, String)>,
}

impl LightTurn {
    pub(super) fn capture(display: &[DisplayLine], generation: i64, response: &InputResponse, primitive_button: bool) -> Option<Self> {
        let (number, string) = match response {
            InputResponse::Int(n) | InputResponse::IntMouse { value: n, .. } => (Some(*n), None),
            InputResponse::Str(s) | InputResponse::StrMouse { value: s, .. } => (None, Some(s.as_str())),
            InputResponse::MouseKey { result0: 1, result5, results, .. } if primitive_button =>
                (results.is_none().then_some(*result5), results.as_deref()),
            InputResponse::Timeout => (None, None),
            _ => return None,
        };
        let mut action = String::new();
        // Mirror the active-button generation cutoff used by VirtualConsole.
        for button in display.iter().rev().take(SCENE_SCAN_LINES).flat_map(|line| line.buttons.iter().rev()) {
            if !button.is_button { continue; }
            if button.generation < generation { break; }
            if (button.is_integer && number == Some(button.input_int))
                || (string.is_some() && button.input_str.as_deref() == string)
            {
                let (label, _) = strip_numbered_brackets(&button.to_plain_text());
                action = label.trim().chars().take(128).collect();
                break;
            }
        }
        Some(Self { action, boundary: display.last().map(|line| (line.line_no, line.to_plain_text())) })
    }

    pub(super) fn tail(&self, display: &[DisplayLine]) -> String {
        // CLEARLINE and full redraws can reuse line numbers. Check the content as well.
        let start = self.boundary.as_ref().and_then(|(number, text)| {
            display.iter().rev().take(SCENE_SCAN_LINES).position(|line|
                line.line_no == *number && line.to_plain_text() == *text
            ).map(|offset| display.len() - offset)
        });
        let lines = &display[start.unwrap_or(0)..];
        let story = scene_text_from(&scene_lines(lines, true));
        if start.is_some() { return story; }
        story.lines().skip(story.lines().count().saturating_sub(8)).collect::<Vec<_>>().join("\n")
    }
}

/// One logical console line split into all text and the part outside buttons.
pub(super) struct SceneLine {
    pub(super) text: String,
    pub(super) plain: String,
    pub(super) has_button: bool,
}

pub(super) fn scene_lines(display: &[DisplayLine], plain_only: bool) -> Vec<SceneLine> {
    let mut lines: Vec<SceneLine> = Vec::new();
    let mut current: Option<SceneLine> = None;
    for line in display.iter().rev() {
        let mut part = SceneLine { text: String::new(), plain: String::new(), has_button: false };
        for button in &line.buttons {
            let text = button.to_plain_text();
            if button.is_button { part.has_button = true; } else { part.plain.push_str(&text); }
            if !plain_only || !button.is_button { part.text.push_str(&text); }
        }
        // Walking backwards: continuations come before the logical line that starts them.
        let merged = match current.take() {
            Some(rest) => SceneLine {
                text: part.text + &rest.text, plain: part.plain + &rest.plain, has_button: part.has_button || rest.has_button,
            },
            None => part,
        };
        if line.is_logical_line {
            lines.push(merged);
            if lines.len() >= SCENE_SCAN_LINES { break; }
        } else {
            current = Some(merged);
        }
    }
    lines.reverse();
    lines
}

// Status panels can belong to MASTER even while TARGET is set. Do not carry an
// owner across another panel, or infer ownership from the nearest bit of dialogue.
pub(super) fn target_outfit(lines: &[SceneLine], target: &CharaBriefSnapshot) -> String {
    for (i, line) in lines.iter().enumerate().rev() {
        if line.has_button { continue; }
        let raw = strip_html_tags(&line.text);
        let text = raw.trim_matches(|c: char| c.is_whitespace() || is_frame(c));
        let Some(items) = bracketed_items(text) else { continue };
        if !items.iter().any(|item| is_clothing(item)) { continue; }
        for above in lines[..i].iter().rev().take(8) {
            let header = strip_html_tags(&above.text);
            let header = header.trim_matches(|c: char| c.is_whitespace() || is_frame(c));
            if header.is_empty() || header.contains('▅') || header.starts_with("□ 服装") { continue; }
            let (header, _) = strip_numbered_brackets(header);
            let header = header.trim();
            if [&target.name, &target.callname].iter().any(|name| {
                !name.is_empty() && (header == name.as_str() || header.starts_with(&format!("【{name}】"))
                    || header.strip_prefix(name.as_str()).is_some_and(|rest| rest.starts_with(['[', '［', ' ', '　', '：', ':'])))
            }) {
                return text.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            break;
        }
    }
    String::new()
}

pub(super) fn scene_text_from(lines: &[SceneLine]) -> String {
    let mut picked: Vec<String> = Vec::new();
    let mut chars = 0;
    let mut above_table = false;
    for line in lines.iter().rev() {
        let text = strip_html_tags(&line.text);
        let text = text.trim_matches(|c: char| c.is_whitespace() || is_frame(c));
        // `あなた` right above `恭順  0 + 690 = 690` heads that table; it is not story text.
        let heads_table = above_table && text.chars().count() <= 12 && !has_sentence_mark(text);
        above_table = is_formula_line(text);
        if heads_table {
            continue;
        }
        if !line.has_button && bracketed_items(text).is_some() {
            continue;
        }
        if picked.len() >= SCENE_MAX_LINES || chars >= SCENE_MAX_CHARS || !is_story_line(text, line) {
            continue;
        }
        let text = shorten_rules(text);
        chars += text.chars().count();
        picked.push(text);
    }
    picked.reverse();
    picked.join("\n")
}

/// Drops `<img …>` and `</b>`, but keeps text in angle brackets such as `<宮殿内>`.
pub(super) fn strip_html_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' if chars.peek().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!')) => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Whether a line carries story text rather than UI: not blank, not a rule line, not a gauge,
/// and not a menu whose text is all buttons (`搾乳[ 6]  胸愛撫[ 8]`, `[0] NEW GAME`).
pub(super) fn is_story_line(text: &str, line: &SceneLine) -> bool {
    if text.is_empty() {
        return false;
    }
    let meaningful = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    if meaningful(text) == 0 {
        return false; // ----- / ===== / 　
    }
    const GAUGE: [char; 12] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█', '▋', '▌', '■', '□'];
    if text.chars().filter(|c| GAUGE.contains(c)).count() >= 4 {
        return false;
    }
    if is_stat_line(text) || is_rule_heading(text) || is_command_row(text) {
        return false;
    }
    if line.has_button && meaningful(&strip_html_tags(&line.plain)) < 4 {
        return false;
    }
    // Button lists printed as plain text (`調教終了[999]`, `搾乳[  6]  胸愛撫[ 8]`): numbered
    // brackets with no sentence punctuation around them.
    let (rest, numbered) = strip_numbered_brackets(text);
    !(numbered > 0 && !has_sentence_mark(&rest))
}

fn has_sentence_mark(text: &str) -> bool {
    text.chars().any(|c| "。、！？…「」『』!?".contains(c))
}

fn is_rule_char(c: char) -> bool {
    matches!(c, '=' | '-' | '*' | '_' | '―' | '—' | '─' | '━' | '＿' | '＝')
}

/// Box drawing around a panel (`┃ … ┃`).
fn is_frame(c: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&c)
}

/// Rule runs of five or more characters become one space: `——▼【春の月 1日目】寝室————————`.
fn shorten_rules(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars().map(Some).chain([None]) {
        if c.is_some_and(|c| is_rule_char(c) && !run.chars().next().is_some_and(|first| first != c)) {
            run.extend(c);
            continue;
        }
        out.push_str(if run.chars().count() >= 5 { " " } else { &run });
        run.clear();
        match c {
            Some(c) if is_rule_char(c) => run.push(c),
            Some(c) => out.push(c),
            None => {}
        }
    }
    out.trim().to_owned()
}

/// A rule line with a heading inside: `====== Act_COM ==【★】=[Ａ]=`, `□ Talk -トーク- □--------`,
/// or a panel title: `◇現在の状態◇ [表示:詳細]`.
/// Lines that also give the date or time are kept, since they set the scene.
fn is_rule_heading(text: &str) -> bool {
    let ends_in_rule = |chars: &mut dyn Iterator<Item = char>| {
        let first = chars.next();
        first.is_some_and(is_rule_char) && chars.take(4).filter(|c| Some(*c) == first).count() == 4
    };
    !has_sentence_mark(text) && !has_clock(text)
        && (text.starts_with('◇') && text.matches('◇').count() == 2 || ends_in_rule(&mut text.chars()) || ends_in_rule(&mut text.chars().rev()))
}

/// `9時19分`, `1日目`, `7:00`.
fn has_clock(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|c| *c != ' ').collect();
    chars.windows(2).any(|w| w[0].is_ascii_digit() && matches!(w[1], '時' | '日'))
        || chars.windows(3).any(|w| w[0].is_ascii_digit() && w[1] == ':' && w[2].is_ascii_digit())
}

/// A row of commands or panel switches printed as text: `頭を撫でる 321[単発]  [----]`,
/// `[-] [MAP] [STATUS] [ITEM]`, or an echoed menu number.
fn is_command_row(text: &str) -> bool {
    if text.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    if has_sentence_mark(text) || has_clock(text) {
        return false;
    }
    let (mut groups, mut rest) = (0, text);
    while let Some(open) = rest.find('[') {
        let Some(len) = rest[open..].find(']') else { break };
        let inner = &rest[open + 1..open + len];
        let numbered = rest[..open].ends_with(|c: char| c.is_ascii_digit());
        if numbered || !inner.chars().any(char::is_alphanumeric) {
            return true;
        }
        groups += 1;
        rest = &rest[open + len + 1..];
    }
    groups >= 4
}

/// Full-width digits and signs as ASCII, so `好感度＋６０` reads like `好感度+60`.
fn ascii_numbers(text: &str) -> String {
    text.chars().map(|c| match c {
        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
        '＋' => '+', '－' | '−' => '-', '＝' => '=', '（' => '(', '）' => ')', '\u{3000}' => ' ',
        _ => c,
    }).collect()
}

/// `恭順  0 + 690 = 690`: a label followed by a calculation.
fn is_formula_line(text: &str) -> bool {
    let text = ascii_numbers(text);
    let Some(start) = text.find(|c: char| c.is_ascii_digit()) else { return false };
    let sum = &text[start..];
    sum.chars().all(|c| c.is_ascii_digit() || " +-*/=.,%×()".contains(c))
        && sum.split_once('=').is_some_and(|(left, right)| {
            left.contains(['+', '-', '*', '/', '×']) && right.contains(|c: char| c.is_ascii_digit())
        })
}

/// Numeric result reports printed after a turn. They say nothing drawable, and long ones
/// would push the story text out of the scene window.
fn is_stat_line(text: &str) -> bool {
    if has_sentence_mark(text) {
        return false;
    }
    if is_formula_line(text) {
        return true;
    }
    let text = ascii_numbers(text);
    // `数値：好感度 3 ｜ 信頼度 2 ｜ 体力 100/100`
    let cells: Vec<&str> = text.split(['｜', '|']).map(str::trim).collect();
    if cells.len() >= 3 && cells.iter().all(|cell| cell.ends_with(|c: char| c.is_ascii_digit())) {
        return true;
    }
    // `体力-50 気力-100 (あなた)`, `歓楽(7424)征服(400)`, `+30分`: nothing but labels with numbers.
    let chars: Vec<char> = text.chars().collect();
    let (mut signed, mut in_parens, mut only_stats) = (0, 0, true);
    let mut label = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut end = i + 1;
        if matches!(c, '+' | '-') && (i == 0 || !chars[i - 1].is_ascii_digit()) {
            while chars.get(end) == Some(&' ') { end += 1; }
            let digits = end;
            while chars.get(end).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '%')) { end += 1; }
            if end > digits {
                only_stats &= is_stat_label(&label);
                label.clear();
                signed += 1;
                i = end;
                continue;
            }
            end = i + 1;
        } else if c == '(' && let Some(len) = chars[i..].iter().position(|&c| c == ')') {
            let inner: String = chars[i + 1..i + len].iter().collect();
            if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | ',' | ' ')) {
                only_stats &= !label.trim().is_empty() && is_stat_label(&label);
                label.clear();
                in_parens += 1;
                i += len + 1;
                continue;
            }
            // `(あなた)` after a change names whose value it is.
            if signed > 0 && label.trim().is_empty() {
                i += len + 1;
                continue;
            }
        }
        label.extend(&chars[i..end]);
        i = end;
    }
    let rest = label.trim();
    signed >= 3 || (only_stats && (signed > 0 || in_parens >= 2) && matches!(rest, "" | "分" | "時間" | "日" | "円" | "P" | "pt"))
}

/// A parameter name rather than a clause such as `あなたは藍に酒を飲ませた`.
fn is_stat_label(label: &str) -> bool {
    let label = label.trim();
    // `A-1` is a place or a seat, not a change.
    let one_letter = label.len() == 1 && label.starts_with(|c: char| c.is_ascii_alphabetic());
    !one_letter && label.chars().count() <= 12 && !label.contains(['は', 'を', 'が']) && !label.contains(|c: char| c.is_ascii_digit())
}

/// Removes `[ 12]` / `[-1]` style button numbers; returns the rest and how many were removed.
pub(super) fn strip_numbered_brackets(text: &str) -> (String, usize) {
    let mut rest = String::with_capacity(text.len());
    let mut count = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '[' && let Some(len) = text[i + 1..].find(']') {
            let inner = text[i + 1..i + 1 + len].trim();
            let inner = inner.strip_prefix('-').unwrap_or(inner);
            if !inner.is_empty() && inner.chars().all(|d| d.is_ascii_digit()) {
                count += 1;
                while chars.peek().is_some_and(|&(j, _)| j <= i + 1 + len) { chars.next(); }
                continue;
            }
        }
        rest.push(c);
    }
    (rest, count)
}

/// `[冠] [単] [袴]`, `[青いメイド服][白いヘッドドレス]`, `【靴】【靴下】…`: two or more bracketed
/// non-numeric items and nothing else.
pub(super) fn bracketed_items(text: &str) -> Option<Vec<&str>> {
    let mut items = Vec::new();
    let mut rest = text.trim_end_matches('…').trim();
    while !rest.is_empty() {
        let close = match rest.chars().next()? {
            '[' => ']',
            '［' => '］',
            '【' => '】',
            _ => return None,
        };
        let end = rest.find(close)?;
        let inner = rest[close.len_utf8()..end].trim();
        if inner.is_empty() || inner.chars().all(|c| c.is_ascii_digit() || c == ' ') {
            return None;
        }
        items.push(inner);
        rest = rest[end + close.len_utf8()..].trim_start();
    }
    (items.len() >= 2).then_some(items)
}

/// Clothing, as opposed to species, traits or items gained that games list the same way.
pub(crate) fn is_clothing(item: &str) -> bool {
    const WORDS: [&str; 40] = [
        "服", "衣", "袴", "着物", "和装", "浴衣", "振袖", "小袖", "襦袢", "帯", "靴", "帽", "冠", "足袋", "手袋", "水着",
        "下着", "褌", "鎧", "裸", "スカート", "シャツ", "ブラウス", "ズボン", "パンツ", "ショーツ", "トランクス", "ブラジャー",
        "ドレス", "ジャケット", "コート", "セーター", "エプロン", "マント", "ローブ", "ソックス", "タイツ", "ストッキング",
        "ブーツ", "リボン",
    ];
    // `[コンドーム×5]` counts items.
    !item.contains('×') && WORDS.iter().any(|word| item.contains(word))
}

/// How many times narration (text outside 「…」) in the newest scene lines names each character;
/// `names` holds (index, names) and the result is ordered by count, then by newest mention.
pub(super) fn narrated_characters(scene: &str, names: &[(usize, Vec<&str>)]) -> Vec<usize> {
    const LINES: usize = 12;
    // Names must not be part of a longer word: `藍` in `藍色`, `メイ` in `メインメニュー`.
    let script = |c: char| match c {
        '\u{3400}'..='\u{9fff}' | '々' => 1,
        'ァ'..='ヺ' | 'ー' => 2,
        c if c.is_ascii_alphanumeric() => 3,
        _ => 0,
    };
    let mut depth = 0usize;
    let narration: String = scene.chars().filter(|&c| {
        match c {
            '「' | '『' => depth += 1,
            '」' | '』' => { depth = depth.saturating_sub(1); return false; }
            '\n' => depth = 0,
            _ => {}
        }
        depth == 0
    }).collect();
    let lines: Vec<&str> = narration.lines().collect();
    let recent = &*lines[lines.len().saturating_sub(LINES)..].join("\n");
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for (index, names) in names {
        let hits: std::collections::BTreeSet<usize> = names.iter().filter(|name| !name.is_empty()).flat_map(|name| {
            let edge = |c: Option<char>, side: Option<char>| match (c.map(script), side.map(script)) {
                (Some(a), Some(b)) => a != 0 && a == b,
                _ => false,
            };
            // Short kana names (`ゆき`) match inside ordinary words too easily.
            let usable = name.chars().any(|c| script(c) != 0) || name.chars().count() >= 3;
            recent.match_indices(*name).filter(move |(at, _)| {
                usable && !edge(name.chars().next(), recent[..*at].chars().next_back())
                    && !edge(name.chars().next_back(), recent[at + name.len()..].chars().next())
            }).map(|(at, _)| at + name.len())
        }).collect();
        if let Some(&last) = hits.last() {
            found.push((hits.len(), last, *index));
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, _, index)| index).collect()
}

/// Some games (eratohoK) keep the partner in their own variables and leave TARGET unset or stale.
/// When the narration names other characters but nobody TARGET/ASSI points at, the one named
/// most is the subject, and the stale ones leave the scene.
pub(super) fn apply_narrated_target(roles: &mut Vec<(usize, &'static str)>, narrated: &[usize]) {
    let in_scene = |role: &str| matches!(role, "target" | "companion" | "assistant");
    if roles.iter().any(|(index, role)| in_scene(role) && narrated.contains(index)) {
        return;
    }
    let Some(&main) = narrated.iter().find(|index| !roles.iter().any(|(i, role)| i == *index && *role == "player")) else { return };
    for (_, role) in roles.iter_mut().filter(|(_, role)| in_scene(role)) {
        *role = "other";
    }
    roles.retain(|(index, _)| *index != main);
    roles.insert(0, (main, "target"));
}

pub(super) fn logical_lines(log: &str) -> Vec<&str> {
    if log.is_empty() { Vec::new() } else { log.split('\n').collect() }
}

pub(super) fn active_character(index: i64, count: usize) -> Option<usize> {
    usize::try_from(index).ok().filter(|&index| index < count)
}

/// Characters for the AI context with their scene role, main subject first: TARGET, the rest
/// of the TARGET list (eraTW-style games keep everyone in the room in TARGET:1..), ASSI, MASTER.
/// A TARGET equal to MASTER means "no target". Up to 6 role-bearing characters; when fewer than
/// 4, the lowest-numbered characters fill in as `other` so non-training games still get names.
pub(super) fn scene_roles(vars: &emuera_data::VariableData) -> Vec<(usize, &'static str)> {
    let count = vars.characters.len();
    let master = active_character(vars.master(), count);
    let targets = &vars.data_integer_array[VariableCode::TARGET.slot_index()];
    let mut out: Vec<(usize, &'static str)> = Vec::new();
    let push = |out: &mut Vec<(usize, &'static str)>, index: Option<usize>, role| {
        if let Some(index) = index && !out.iter().any(|(i, _)| *i == index) && out.len() < 6 {
            out.push((index, role));
        }
    };
    let main = active_character(vars.target(), count).filter(|&t| Some(t) != master);
    push(&mut out, main, "target");
    for &t in targets.iter().skip(1).take_while(|&&t| t > 0) {
        let index = active_character(t, count).filter(|&t| Some(t) != master);
        push(&mut out, index, if main.is_some() { "companion" } else { "target" });
    }
    push(&mut out, active_character(vars.assi(), count).filter(|&a| Some(a) != master), "assistant");
    push(&mut out, master, "player");
    for index in 0..count.min(4) {
        if out.len() >= 4 { break; }
        push(&mut out, Some(index), "other");
    }
    out
}

pub fn validate_readonly_debug_expr(expr: &str) -> Result<(), String> {
    let expr = expr.trim();
    let unsafe_expr = || "Expected a read-only debug expression".to_owned();
    if expr.is_empty() || expr.len() > 256 || expr.contains(['\r', '\n', ';', '@', '#', '{', '}', '$']) {
        return Err(unsafe_expr());
    }
    let mut chars = expr.chars().peekable();
    let mut quoted = false;
    let mut last = None;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '\\' => { chars.next(); }
                '"' => { quoted = false; last = Some('"'); }
                _ => {}
            }
            continue;
        }
        match (c, chars.peek().copied()) {
            ('"', _) => quoted = true,
            ('+' | '-', Some(next)) if c == next => return Err(unsafe_expr()),
            ('=' | '!' | '<' | '>', Some('=')) => {
                if matches!((last, c), (Some('<'), '<') | (Some('>'), '>')) {
                    return Err(unsafe_expr());
                }
                chars.next();
            }
            ('=' | '\\', _) => return Err(unsafe_expr()),
            ('(', _) if last.is_some_and(|prev: char| prev.is_alphanumeric() || prev == '_') => {
                return Err(unsafe_expr());
            }
            _ => {}
        }
        if !c.is_whitespace() {
            last = Some(c);
        }
    }
    if quoted || expr.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word.eq_ignore_ascii_case("RAND")) {
        return Err(unsafe_expr());
    }
    Ok(())
}

pub fn validate_readonly_debug_expr_with_idents(expr: &str, idents: &IdentifierDictionary) -> Result<(), String> {
    use emuera_core::{LexEndWith, LexAnalyzeFlag, LexOptions, LexicalAnalyzer, StringStream, Word, lexer::NoMacros};
    validate_readonly_debug_expr(expr)?;
    let words = LexicalAnalyzer::analyse(
        &mut StringStream::new(expr.trim()), LexEndWith::EoL, LexAnalyzeFlag::NONE,
        &LexOptions::default(), &NoMacros, None,
    ).map_err(|e| e.to_string())?;
    for entry in words.collection {
        if let Word::Identifier(name) = entry.word
            && matches!(idents.get_defined_name_type(&name), Some(DefinedNameType::UserMacro | DefinedNameType::UserMethod))
        {
            return Err("Expected a read-only debug expression without macros or user methods".into());
        }
    }
    Ok(())
}

impl AppSession {
    pub fn session_epoch(&self) -> u64 { self.session_epoch }

    pub fn variant_context(&self) -> (u64, Option<PathBuf>, String) {
        (self.session_epoch, self.game_dir.clone(), self.window_title())
    }

    pub fn is_loaded(&self) -> bool {
        self.process.is_some()
    }

    /// Names in the loaded game's character CSVs (chara*.csv), sorted by character number (`no`),
    /// without the player template (No 0) and duplicates. Empty when no game is loaded.
    pub fn character_template_names(&self) -> Vec<String> {
        let Some(process) = &self.process else { return Vec::new() };
        let mut templates: Vec<_> = process.game().constant.character_templates.iter().collect();
        templates.sort_by_key(|template| template.no);
        let mut names: Vec<String> = Vec::new();
        for template in templates {
            let Some(name) = template.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) else { continue };
            if template.no != 0 && !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        }
        names
    }

    pub(super) fn advance_epoch(&mut self) {
        self.session_epoch = self.session_epoch.saturating_add(1);
    }

    pub fn snapshot_diagnostic_context(&self, position: Option<&ScriptPosition>, radius: usize) -> DiagnosticContextSnapshot {
        let mut snapshot = DiagnosticContextSnapshot {
            game_dir: self.game_dir.clone(), title: self.window_title(), epoch: self.session_epoch,
            resolved_file: None, excerpt_start_line: 0, source_excerpt: String::new(),
            related_definitions: Vec::new(),
        };
        let Some(pos) = position else { return snapshot };
        let Some((relative, decoded)) = self.read_game_source_file(&pos.filename) else { return snapshot };
        let line = pos.line_no.max(1) as usize;
        let start = line.saturating_sub(radius).max(1);
        let end = line.saturating_add(radius);
        snapshot.resolved_file = Some(relative);
        snapshot.excerpt_start_line = start;
        snapshot.source_excerpt = decoded.lines().enumerate().skip(start - 1).take(end - start + 1)
            .map(|(index, text)| format!("{}: {text}", index + 1)).collect::<Vec<_>>().join("\n");
        snapshot
    }

    /// Collects related `#DIM`/`#DIMS` variable definitions and function signatures referenced in
    /// `message` or `excerpt`, capped at `max_defs` entries and 600 estimated tokens.
    pub fn collect_related_definitions(
        &self, message: &str, position: Option<&ScriptPosition>, excerpt: &str, max_defs: usize,
    ) -> Vec<String> {
        let Some(process) = &self.process else { return Vec::new() };
        if max_defs == 0 {
            return Vec::new();
        }
        let game = process.game();
        let candidates = extract_candidate_identifiers(message, excerpt);
        if candidates.is_empty() {
            return Vec::new();
        }
        let norm_rel = |s: &str| s.replace('\\', "/").to_ascii_lowercase();
        let enclosing = position.and_then(|pos| {
            let target = self.read_game_source_file(&pos.filename)
                .map(|(rel, _)| norm_rel(&rel))
                .unwrap_or_else(|| norm_rel(&pos.filename));
            game.program.labels.iter()
                .filter(|label| {
                    if label.position.line_no > pos.line_no {
                        return false;
                    }
                    let file = norm_rel(label.position.filename());
                    file == target
                        || target.ends_with(&format!("/{file}"))
                        || file.ends_with(&format!("/{target}"))
                })
                .max_by_key(|label| label.position.line_no)
        });
        let private_vars = enclosing.and_then(|label| label.cold.as_ref().map(|c| &c.private_vars));

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut used_tokens = 0usize;
        let mut push_def = |entry: String| -> bool {
            if out.len() >= max_defs || used_tokens >= 600 {
                return false;
            }
            if !seen.insert(entry.clone()) {
                return true;
            }
            let tokens = emuera_llm::estimate_tokens(&entry);
            if used_tokens + tokens > 600 && !out.is_empty() {
                return true;
            }
            used_tokens = used_tokens.saturating_add(tokens);
            out.push(entry);
            out.len() < max_defs && used_tokens < 600
        };

        for ident in &candidates {
            let key = game.idents.norm_func(ident);
            if let Some(id) = game.program.resolve_non_event(&key) {
                let label = game.program.get_label(id);
                let line_no = label.position.line_no.max(1) as usize;
                let ret_tag = match label.method_return_type {
                    Some(emuera_runtime::ValueType::Str) => " [#FUNCTIONS]",
                    Some(emuera_runtime::ValueType::Int) => " [#FUNCTION]",
                    None => "",
                };
                let entry = match self.read_game_source_file(label.position.filename()) {
                    Some((rel, decoded)) => {
                        let line_text = decoded.lines().nth(line_no - 1).map(str::trim).filter(|s| !s.is_empty());
                        let header = line_text.map_or_else(
                            || format!("@{}({} args)", label.name, label.params.len()),
                            str::to_owned,
                        );
                        format!("func {}:{line_no} {}{ret_tag}", rel.replace('\\', "/"), truncate_chars(&header, 160))
                    }
                    None => format!("func @{}({} args){ret_tag}", label.name, label.params.len()),
                };
                if !push_def(entry) {
                    break;
                }
            }
            if let Some(pvars) = private_vars
                && let Some(def) = pvars.values().find(|def| def.name.eq_ignore_ascii_case(ident))
                && !push_def(format!("local {}", format_user_var_def(def)))
            {
                break;
            }
            if let Some(def) = game.var_data.user_def_defs.iter()
                .chain(&game.var_data.user_def_chara_defs)
                .find(|def| def.name.eq_ignore_ascii_case(ident))
                && !push_def(format!("var {}", format_user_var_def(def)))
            {
                break;
            }
        }
        out
    }

    /// Resolves a diagnostic filename and reads a source file inside the current game.
    pub fn read_game_source_file(&self, relative: &str) -> Option<(String, String)> {
        let root = self.game_dir.as_ref()?.canonicalize().ok()?;
        if relative.split(['/', '\\']).any(|part| part == "..") {
            return None;
        }
        let rel = Path::new(relative);
        for subdir in ["", "erb", "csv"] {
            let Ok(path) = emuera_core::ci_join(&root, subdir).join(rel).canonicalize() else { continue };
            let Ok(relative) = path.strip_prefix(&root) else { continue };
            if !path.is_file() || !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext|
                ["erb", "erh", "csv", "txt"].iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
            {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else { continue };
            let language = self.process.as_ref().map_or_else(|| Config::default().use_language, |p| p.game().config.use_language);
            return Some((relative.to_string_lossy().into_owned(), decode_era_bytes(&bytes, language)));
        }
        None
    }

    pub fn analyze_diagnostic(&self, _level: &str, message: &str, position: Option<&ScriptPosition>) -> crate::diag_analysis::DiagnosticAnalysis {
        crate::diag_analysis::analyze(
            message, position, self.game_dir.as_deref(), self.process.as_ref().map(Process::game),
            |file| self.read_game_source_file(file),
        )
    }

    pub fn choice_filter_input_sensitive(&self) -> bool {
        use emuera_runtime::PendingScriptInput;
        self.process.as_ref().is_some_and(|process| {
            matches!(process.state().pending_input_kind, Some(
                PendingScriptInput::TInputInt { .. } | PendingScriptInput::TInputStr { .. } | PendingScriptInput::MouseKey
            )) || process.pending_input().is_some_and(|pending| {
                pending.timelimit != -1 || matches!(pending.input_type,
                    InputType::PrimitiveMouseKey | InputType::EnterKey | InputType::AnyKey | InputType::Void)
            })
        })
    }

    pub fn snapshot_player_context(&self, tail_lines: usize, max_chars: usize) -> PlayerContextSnapshot {
        let log = self.get_plain_log();
        let lines = logical_lines(&log);
        let mut plain_tail = lines[lines.len().saturating_sub(tail_lines)..].join("\n");
        if let Some((offset, c)) = plain_tail.char_indices().rev().nth(max_chars) {
            plain_tail.drain(..offset + c.len_utf8());
        }
        let mut characters = Vec::new();
        let mut buttons = Vec::new();
        let (mut scene_tail, mut outfit_hint) = (String::new(), String::new());
        let mut light_tail = String::new();
        if let Some(process) = &self.process {
            let lines = scene_lines(process.console().display_lines(), false);
            scene_tail = scene_text_from(&lines);
            light_tail = self.light_turn.tail(process.console().display_lines());
            let game = process.game();
            let vars = &game.var_data;
            let image_tag_slots: Vec<usize> = game.constant.csv_name_list(CsvNameTable::Cstr).iter().enumerate()
                .filter(|(_, name)| name.as_deref().is_some_and(|n| IMAGE_TAG_CSTR_NAMES.iter().any(|k| n.eq_ignore_ascii_case(k))))
                .map(|(i, _)| i).collect();
            let mut roles = scene_roles(vars);
            let names: Vec<(usize, Vec<&str>)> = vars.characters.iter().enumerate()
                .filter(|(index, _)| i64::try_from(*index).is_ok_and(|index| index != vars.master()))
                .map(|(index, chara)| (index, vec![chara.name(), chara.callname()])).collect();
            apply_narrated_target(&mut roles, &narrated_characters(&scene_tail, &names));
            for (index, role) in roles {
                let chara = &vars.characters[index];
                let mut attributes = Vec::new();
                let mut talents = Vec::new();
                for (code, table) in [
                    (VariableCode::TALENT, CsvNameTable::Talent), (VariableCode::ABL, CsvNameTable::Abl),
                    (VariableCode::MARK, CsvNameTable::Mark), (VariableCode::BASE, CsvNameTable::Base),
                ] {
                    for (value, name) in chara.data_integer_array[code.slot_index()].iter().zip(game.constant.csv_name_list(table)) {
                        if *value != 0 && let Some(name) = name {
                            attributes.push(name.clone());
                            if code == VariableCode::TALENT { talents.push(name.clone()); }
                        }
                    }
                }
                let cstr = chara.data_string_array.get(VariableCode::CSTR.slot_index());
                let image_tags = image_tag_slots.iter()
                    .filter_map(|&slot| cstr.and_then(|v| v.get(slot)).and_then(|s| s.as_deref()))
                    .map(str::trim).find(|s| !s.is_empty()).unwrap_or_default().to_owned();
                characters.push(CharaBriefSnapshot {
                    name: chara.name().into(), callname: chara.callname().into(), attributes,
                    role: role.into(), talents, image_tags,
                });
            }
            if let Some(target) = characters.iter().find(|c| c.role == "target") {
                outfit_hint = target_outfit(&lines, target);
            }
            let display = process.console().display_lines();
            let last_gen = process.console().last_button_generation();
            buttons = display[display.len().saturating_sub(tail_lines)..].iter()
                .flat_map(|line| &line.buttons).filter(|button| button.is_button && button.generation == last_gen)
                .map(|button| VisibleButtonSnapshot {
                    label: button.to_plain_text(),
                    value: if button.is_integer { button.input_int.to_string() } else { button.input_str.clone().unwrap_or_default() },
                    is_integer: button.is_integer, tooltip: button.title.clone(),
                }).collect();
        }
        PlayerContextSnapshot {
            light_action: self.light_turn.action.clone(), light_tail,
            loaded: self.process.is_some(), game_dir: self.game_dir.clone(), title: self.window_title(),
            plain_tail, scene_tail, outfit_hint, total_lines: lines.len(), characters, buttons, pending_input: self.pending(), epoch: self.session_epoch,
        }
    }

    /// NAME / CALLNAME / NICKNAME of the MASTER character (for `mask_sensitive`).
    pub fn player_names(&self) -> Vec<String> {
        let Some(process) = &self.process else { return Vec::new() };
        let vars = &process.game().var_data;
        let Some(index) = active_character(vars.master(), vars.characters.len()) else { return Vec::new() };
        let chara = &vars.characters[index];
        [VariableCode::NAME, VariableCode::CALLNAME, VariableCode::NICKNAME].iter()
            .filter_map(|code| chara.data_string[code.slot_index()].as_deref())
            .map(str::trim).filter(|name| !name.is_empty())
            .map(str::to_owned).collect()
    }

    pub fn snapshot_turn_delta(&self, since_line: usize) -> TurnDeltaSnapshot {
        let log = self.get_plain_log();
        let lines = logical_lines(&log);
        let since_line = since_line.min(lines.len());
        TurnDeltaSnapshot {
            new_lines_text: lines[since_line..].join("\n"), since_line, total_lines: lines.len(),
            ..self.snapshot_translation_metadata()
        }
    }

    /// Screen translation already has its source. Avoid collecting and splitting the backlog.
    pub(crate) fn snapshot_translation_metadata(&self) -> TurnDeltaSnapshot {
        let glossary_names = self.process.as_ref().map(|process| process.game().var_data.characters.iter().take(16)
            .flat_map(|ch| [ch.name(), ch.callname()]).filter(|name| !name.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default();
        TurnDeltaSnapshot {
            loaded: self.process.is_some(), game_dir: self.game_dir.clone(), title: self.window_title(),
            new_lines_text: String::new(), since_line: 0, total_lines: 0,
            glossary_names, pending_input: self.pending(), epoch: self.session_epoch,
        }
    }

    pub fn snapshot_debug_metadata(&self, query: &str, max_defs: usize) -> DebugMetadataSnapshot {
        let mut snapshot = DebugMetadataSnapshot {
            loaded: self.process.is_some(), debug_mode: self.debug_mode, title: self.window_title(),
            trace: String::new(), var_defs: Vec::new(), chara_count: 0, has_target: false, has_master: false,
            epoch: self.session_epoch,
        };
        let Some(process) = &self.process else { return snapshot };
        let game = process.game();
        let vars = &game.var_data;
        snapshot.trace = process.debug_trace_text();
        snapshot.chara_count = vars.characters.len();
        snapshot.has_target = active_character(vars.target(), snapshot.chara_count).is_some();
        snapshot.has_master = active_character(vars.master(), snapshot.chara_count).is_some();
        let mut defs = Vec::new();
        for table in [CsvNameTable::Abl, CsvNameTable::Talent, CsvNameTable::Cflag, CsvNameTable::Exp,
            CsvNameTable::Mark, CsvNameTable::Base, CsvNameTable::Flag, CsvNameTable::Tflag,
            CsvNameTable::Tcvar, CsvNameTable::Item]
        {
            defs.extend(game.constant.csv_name_list(table).iter().enumerate().filter_map(|(index, name)|
                name.as_ref().map(|name| format!("{table:?}:{index} {name}"))));
        }
        defs.extend(vars.user_def_defs.iter().chain(&vars.user_def_chara_defs).map(|def| def.name.clone()));
        let mut ranked: Vec<_> = defs.into_iter().map(|def| (emuera_llm::keyword_ngram_score(query, &def), def)).collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        snapshot.var_defs = ranked.into_iter().take(max_defs).map(|(_, def)| def).collect();
        snapshot
    }

    pub fn dry_run_debug_expressions(&mut self, exprs: &[String]) -> Vec<DryRunExprResult> {
        exprs.iter().map(|expr| {
            let validation = self.process.as_ref().map_or_else(
                || validate_readonly_debug_expr(expr),
                |process| validate_readonly_debug_expr_with_idents(expr, &process.game().idents),
            );
            let safe = validation.is_ok();
            let value = validation.and_then(|()| self.process.as_mut().ok_or_else(|| "No game loaded".to_owned())?
                .eval_debug_expr(expr.trim()).map_err(|e| e.to_string()));
            DryRunExprResult { expr: expr.clone(), safe, ok: value.is_ok(), value_or_error: value.unwrap_or_else(|e| e) }
        }).collect()
    }
}

pub struct SearchChunkSnapshot {
    pub line_index: usize,
    pub preview: String,
    pub text: String,
}

pub struct SearchLogSnapshot {
    pub loaded: bool,
    pub game_dir: Option<PathBuf>,
    pub title: String,
    pub chunks: Vec<SearchChunkSnapshot>,
    pub epoch: u64,
}

impl AppSession {
    pub fn snapshot_search_chunks(&self, max_chunks: usize) -> SearchLogSnapshot {
        let mut chunks = Vec::new();
        if let Some(process) = &self.process {
            chunks.extend(process.console().display_lines().chunks(4).enumerate().rev()
                .filter_map(|(index, lines)| {
                    let text = lines.iter().map(|line| line.to_plain_text()).collect::<Vec<_>>().join("\n");
                    let preview = text.trim().chars().take(240).collect();
                    (!text.trim().is_empty()).then_some(SearchChunkSnapshot { line_index: index * 4, preview, text })
                }).take(max_chunks));
        }
        SearchLogSnapshot { loaded: self.process.is_some(), game_dir: self.game_dir.clone(),
            title: self.window_title(), chunks, epoch: self.session_epoch }
    }
}
// ---- v0.1.9 Track 1B: diagnostic report summary ----

/// Most recent warnings included in [`DiagnosticSessionSummary::recent_warnings`].
pub const DIAG_SUMMARY_RECENT_WARNINGS: usize = 5;
/// Generous pre-redaction ceiling per formatted warning / error; [`crate::diag_report::build_diagnostic_report`]
/// applies redaction first and then truncates lines to [`crate::diag_report::DIAG_REPORT_LINE_MAX_CHARS`].
pub(super) const DIAG_SUMMARY_RAW_MAX_CHARS: usize = 16_384;

/// Session state for the redacted diagnostic report (`crate::diag_report`).
///
/// The text fields are **not** redacted yet: pass them through
/// [`crate::diag_report::DiagnosticReportInput`] / `redact_diagnostic_text` together with
/// `game_dir_secret`, which is never serialized.
#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticSessionSummary {
    pub loaded: bool,
    pub title: String,
    pub epoch: u64,
    pub warning_count: usize,
    /// Up to [`DIAG_SUMMARY_RECENT_WARNINGS`] newest warnings, oldest first, each truncated.
    pub recent_warnings: Vec<String>,
    pub last_error: Option<String>,
    /// The raw game directory, only for use as a redaction secret. Skipped by serde.
    #[serde(skip)]
    pub game_dir_secret: Option<PathBuf>,
    /// The raw `--save-dir` override, only for use as a redaction secret. Skipped by serde.
    #[serde(skip)]
    pub save_dir_secret: Option<PathBuf>,
}

pub(super) fn truncate_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

pub(super) fn extract_candidate_identifiers(message: &str, excerpt: &str) -> Vec<String> {
    const SKIP: &[&str] = &[
        "IF", "ENDIF", "SIF", "ELSE", "ELSEIF", "SELECTCASE", "CASE", "CASEELSE", "ENDSELECT",
        "FOR", "NEXT", "REPEAT", "REND", "WHILE", "WEND", "RETURN", "RETURNF", "CALL", "GOTO",
        "PRINT", "PRINTL", "PRINTW", "PRINTFORM", "PRINTFORML", "PRINTFORMW",
        "LOCAL", "LOCALS", "RESULT", "RESULTS", "ARG", "ARGS", "COUNT",
    ];
    fn strip_leading_line_no(line: &str) -> &str {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > 0 && i < bytes.len() && bytes[i] == b':' {
            let rest = &line[i + 1..];
            rest.strip_prefix(' ').unwrap_or(rest)
        } else {
            line
        }
    }
    let strip_comments_and_strings = |line: &str| -> String {
        let mut out = String::with_capacity(line.len());
        let mut in_string = false;
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if in_string {
                match c {
                    '\\' => { chars.next(); }
                    '"' => { in_string = false; out.push(' '); }
                    _ => {}
                }
                continue;
            }
            match c {
                ';' => break,
                '"' => { in_string = true; out.push(' '); }
                _ => out.push(c),
            }
        }
        out
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (text, strip_line_no) in [(message, false), (excerpt, true)] {
        for raw_line in text.lines() {
            let line = if strip_line_no { strip_leading_line_no(raw_line) } else { raw_line };
            let cleaned = if strip_line_no {
                strip_comments_and_strings(line)
            } else {
                line.to_owned()
            };
            let mut token = String::new();
            let mut flush = |tok: &mut String| {
                if tok.is_empty() {
                    return;
                }
                let first = tok.chars().next().unwrap();
                let valid_len = tok.chars().count() >= 2 || !first.is_ascii();
                let upper = tok.to_ascii_uppercase();
                if !first.is_ascii_digit() && valid_len && !SKIP.contains(&upper.as_str()) && seen.insert(upper) {
                    out.push(tok.clone());
                }
                tok.clear();
            };
            for c in cleaned.chars() {
                if c.is_alphanumeric() || c == '_' {
                    token.push(c);
                } else {
                    flush(&mut token);
                }
            }
            flush(&mut token);
        }
    }
    out
}

pub(super) fn format_user_var_def(def: &emuera_data::UserDefinedVarDef) -> String {
    let mut parts = vec![if def.is_str { "#DIMS" } else { "#DIM" }];
    if def.chara_data { parts.push("CHARADATA"); }
    if def.is_global { parts.push("GLOBAL"); }
    if def.is_savedata { parts.push("SAVEDATA"); }
    if def.is_const { parts.push("CONST"); }
    if def.is_ref { parts.push("REF"); }
    let mut out = format!("{} {}", parts.join(" "), def.name);
    if def.lengths.len() > 1 || def.lengths.first().is_some_and(|&n| n > 1) {
        let dims = def.lengths.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
        out.push_str(", ");
        out.push_str(&dims);
    }
    out
}

impl AppSession {
    /// A cheap snapshot of what a bug report needs; never panics and never touches the frontend
    /// warning cursor.
    pub fn diagnostic_summary(&self) -> DiagnosticSessionSummary {
        let start = self.warnings.len().saturating_sub(DIAG_SUMMARY_RECENT_WARNINGS);
        DiagnosticSessionSummary {
            loaded: self.process.is_some(),
            title: self.window_title(),
            epoch: self.session_epoch,
            warning_count: self.warnings.len(),
            recent_warnings: self.warnings[start..].iter()
                .map(|w| truncate_chars(&w.to_string().replace(['\r', '\n'], " "), DIAG_SUMMARY_RAW_MAX_CHARS))
                .collect(),
            last_error: self.error.as_deref().map(|e| truncate_chars(e, DIAG_SUMMARY_RAW_MAX_CHARS)),
            game_dir_secret: self.game_dir.clone(),
            save_dir_secret: self.save_dir.clone(),
        }
    }
}
