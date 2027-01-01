use crate::ai::ScenePromptResult;
use crate::session::{CharaBriefSnapshot, PlayerContextSnapshot};
use emuera_llm::{ComfyGenerateRequest, ComfyUiConfig, PromptStyle, compose_prompts, solo_scene_prompt, scene_negative};
use std::collections::HashMap;

const BUILTIN: &str = include_str!("light_tags.tsv");

struct Rule<'a> {
    category: &'a str,
    word: &'a str,
    tags: &'a str,
}

fn dictionary(custom: &str) -> Vec<Rule<'_>> {
    let mut overrides = HashMap::new();
    for line in custom.lines() {
        if let Some((word, tags)) = line.split_once('=')
            && !word.trim().is_empty() && !tags.trim().is_empty()
        {
            overrides.insert(word.trim(), tags.trim());
        }
    }
    let mut rules = Vec::new();
    for line in BUILTIN.lines() {
        if let Some((category, rest)) = line.split_once('\t')
            && let Some((words, tags)) = rest.split_once('\t')
        {
            for word in words.split('|') {
                if !overrides.contains_key(word) {
                    rules.push(Rule { category, word, tags });
                }
            }
        }
    }
    rules.extend(overrides.into_iter().map(|(word, tags)| Rule { category: "custom", word, tags }));
    rules
}

// Resolve overlapping phrases before picking the most recent match (e.g. 青いメイド服 / メイド服).
fn matches<'a>(rules: &'a [Rule<'a>], text: &str, command: bool) -> Vec<&'a Rule<'a>> {
    let mut hits: Vec<_> = rules.iter()
        .filter(|r| r.category != "command" || (command && text.trim() == r.word))
        .filter_map(|r| text.rfind(r.word).map(|i| (i, r))).collect();
    hits.sort_by_key(|(i, r)| (std::cmp::Reverse(r.word.len()), std::cmp::Reverse(*i), r.category));
    let mut spans = Vec::new();
    hits.retain(|(i, r)| {
        let end = i + r.word.len();
        if spans.iter().any(|&(a, b)| *i < b && a < end) { return false; }
        spans.push((*i, end));
        true
    });
    hits.sort_by_key(|(i, _)| std::cmp::Reverse(*i));
    hits.into_iter().map(|(_, r)| r).collect()
}

// Dialogue often mentions unrelated actions. Keep only narration and speaker mood labels.
fn narration(text: &str) -> String {
    let mut depth = 0usize;
    let mut out = String::new();
    for line in text.lines() {
        let prefix = line.split(['「','『']).next().unwrap_or_default();
        if depth == 0 && !prefix.contains([':', '：', '｜', '★', '[', '【', '<', '＜']) {
            out.push_str(prefix);
            out.push('\n');
        }
        for c in line.chars() {
            match c {
                '「' | '『' => depth += 1,
                '」' | '』' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    out
}

pub(super) fn subject(target: Option<&CharaBriefSnapshot>, text: &str) -> &'static str {
    let Some(c) = target else {
        // Some introductions have a narrator and an unregistered speaker but no TARGET.
        return if text.contains('「') && text.lines().any(|line| {
            line.split_once("はこう言った").is_some_and(|(name, _)| {
                !name.trim().is_empty() && !["あなた", "主人公", "<player>"].iter().any(|word| name.contains(word))
            })
        }) { "solo" } else { "no humans" };
    };
    for talent in &c.talents {
        match talent.as_str() {
            "男" | "男性" | "オトコ" | "男の子" => return "1boy, solo",
            "女" | "女性" | "オンナ" | "女の子" => return "1girl, solo",
            _ => {}
        }
    }
    "solo"
}

// Only read clock values on calendar/status lines, not durations such as 「9時間」.
fn clock_tag(scene: &str) -> Option<&'static str> {
    for line in scene.lines().rev().filter(|l| l.contains(['日', '月', '曜', '℃'])) {
        let Some((before, after)) = line.split_once('時') else { continue; };
        if after.starts_with('間') { continue; }
        let digits = before.trim_end().rsplit(|c: char| !c.is_ascii_digit()).next()?;
        if let Ok(hour @ 0..=23) = digits.parse::<u8>() {
            return Some(match hour {
                5..=10 => "morning",
                11..=15 => "day",
                16..=18 => "evening",
                _ => "night",
            });
        }
    }
    None
}

pub(super) fn outfit_tags(hint: &str) -> String {
    let rules = dictionary("");
    matches(&rules, hint, false).into_iter().filter(|r| r.category == "outfit")
        .map(|r| r.tags).collect::<Vec<_>>().join(", ")
}

pub(super) fn draft(
    snapshot: &PlayerContextSnapshot,
    subject: &str,
    appearance: &str,
    hint: &str,
    config: &ComfyUiConfig,
) -> ScenePromptResult {
    let start = std::time::Instant::now();
    let rules = dictionary(&config.light_dictionary);
    let person = subject != "no humans";
    let mut tags = Vec::new();
    let mut add = |s: &str| {
        for tag in s.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if !tags.iter().any(|t: &String| t.eq_ignore_ascii_case(tag)) { tags.push(tag.to_owned()); }
        }
    };
    add(subject);
    let now = narration(&snapshot.light_tail);
    let mut current = matches(&rules, hint, true);
    current.extend(matches(&rules, &snapshot.light_action, true));
    current.extend(matches(&rules, &now, false));
    let outfit = matches(&rules, &snapshot.outfit_hint, false);
    let scene = matches(&rules, &snapshot.scene_tail, false);
    let title = matches(&rules, &snapshot.title, false);
    for (category, limit) in [("custom", 4), ("action", 3), ("expression", 1), ("outfit", 4),
                              ("place", 1), ("weather", 1), ("wind", 1), ("time", 1)] {
        if !person && matches!(category, "expression" | "outfit") { continue; }
        let mut used = Vec::new();
        // Previous turns may supply persistent scenery, never actions or facial expressions.
        let fallback = match category {
            "place" | "weather" | "wind" | "time" => scene.as_slice(),
            "outfit" if snapshot.outfit_hint.is_empty() && appearance.is_empty() => scene.as_slice(),
            _ => &[],
        };
        let clothing = if matches!(category, "outfit" | "custom") { outfit.as_slice() } else { &[] };
        let setting = if category == "place" { title.as_slice() } else { &[] };
        for rule in current.iter().chain(clothing).chain(fallback).chain(setting) {
            let group = if rule.category == "command" { "action" } else { rule.category };
            if group != category || used.contains(&rule.tags) { continue; }
            used.push(rule.tags);
            if !person && category == "action" {
                for tag in rule.tags.split(',').map(str::trim) {
                    if matches!(tag, "desk" | "open book" | "notebook" | "book" | "coffee cup" | "cake" | "tea" | "teacup"
                        | "kitchen" | "food" | "paperwork" | "fishing rod" | "letter" | "envelope"
                        | "snowman" | "broom" | "shopping bag" | "bathroom" | "steam") {
                        add(tag);
                    }
                }
            } else { add(rule.tags); }
            if used.len() == limit { break; }
        }
        if category == "time" && used.is_empty() && let Some(time) = clock_tag(&snapshot.scene_tail) {
            add(time);
        }
    }
    let raw = solo_scene_prompt(&tags.join(", "), PromptStyle::Tags, subject, appearance);
    let (prompt, base) = compose_prompts(config, &ComfyGenerateRequest { prompt: raw, ..Default::default() });
    let negative = scene_negative(&base, "");
    ScenePromptResult {
        prompt, negative, summary_ja: snapshot.light_action.clone(), model: "light".into(),
        elapsed_ms: start.elapsed().as_millis() as u64, prompt_style: "tags".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_outfit_keeps_accessory_colors() {
        let tags = outfit_tags("[青いメイド服][桃色のガーターベルト(下)][白いヘッドドレス]");
        for tag in ["blue maid dress", "pink garter belt", "white headdress"] {
            assert!(tags.split(", ").any(|s| s == tag), "{tags}");
        }
    }

    #[test]
    fn player_narration_does_not_create_a_subject() {
        assert_eq!(subject(None, "あなたはこう言った。\n「こんにちは」"), "no humans");
        assert_eq!(subject(None, "少女はこう言った。\n「こんにちは」"), "solo");
    }

    #[test]
    fn adult_commands_match_specific_actions_without_substring_false_positives() {
        let rules = dictionary("");
        for (text, command, expected) in [
            ("キス", true, "kissing"), ("背面騎乗位", true, "reverse cowgirl position"),
            ("彼女はそっと頬にキスした。", false, "kiss on cheek"),
            ("下着を脱いだ。", false, "removing underwear"),
            ("愛撫", true, "caressing"), ("性交", true, "sex"),
        ] {
            let tags: Vec<_> = matches(&rules, text, command).iter().map(|r| r.tags).collect();
            assert_eq!(tags, [expected], "{text}");
        }
        assert!(matches(&rules, "テキストを表示した。", false).is_empty());
        let custom = dictionary("愛撫=custom gesture");
        assert_eq!(matches(&custom, "愛撫", true)[0].tags, "custom gesture");
    }

    #[test]
    fn light_dictionary_matches_commands_and_prefers_specific_phrases() {
        let rules = dictionary("星祭り=stars\n星祭り=fireworks\ninvalid\n=ignored");
        for (text, expected) in [
            ("料理", "cooking, kitchen"), ("釣り", "fishing, fishing rod"),
            ("クリームたっぷりの甘いケーキを差し入れる", "cake"),
            ("図書館で読書", "reading, book"), ("星祭り", "fireworks"),
            ("写真を撮る", "holding camera"), ("裁縫", "sewing, needle, thread"),
        ] {
            assert!(matches(&rules, text, true).iter().any(|r| r.tags == expected), "{text}");
        }
        assert!(matches(&rules, "昨日の料理の話", false).is_empty());
        let clothing = matches(&rules, "青いメイド服", false);
        assert_eq!(clothing.len(), 1);
        assert_eq!(clothing[0].tags, "blue maid dress, white apron");
        assert_eq!(clock_tag("秋の月 14日目(土)9時19分"), Some("morning"));
        assert_eq!(clock_tag("今日は9時間眠った"), None);
        assert_eq!(narration("藍（微笑）「公園で\n散歩しよう」\nお茶を淹れた。"), "藍（微笑）\nお茶を淹れた。\n");
    }
}
