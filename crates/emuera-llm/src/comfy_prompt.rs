//! Scene-image prompt shaping for ComfyUI: which prompt style the loaded model family expects,
//! the instruction the LLM gets for that style, and per-character appearance tags that keep a
//! character looking the same from one generation to the next.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::comfyui::{ComfyLoaderMode, ComfyUiConfig};

/// How a model family wants its positive prompt written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptStyle {
    /// Comma-separated Danbooru tags (SD1.5 / SDXL / Illustrious / Pony / NoobAI).
    Tags,
    /// Danbooru tags followed by one short sentence (Anima).
    Mixed,
    /// Plain English prose (Flux / Qwen-Image / Z-Image / HiDream / SD3 / Chroma).
    Natural,
}

impl PromptStyle {
    /// Parses the `comfyui.prompt_style` setting; `"auto"`, `""` or anything unknown is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tags" => Some(Self::Tags),
            "mixed" => Some(Self::Mixed),
            "natural" => Some(Self::Natural),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tags => "tags",
            Self::Mixed => "mixed",
            Self::Natural => "natural",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            Self::Tags => "Danbooru タグ",
            Self::Mixed => "タグ＋短文",
            Self::Natural => "自然文",
        }
    }

    fn is_tag_list(self) -> bool {
        matches!(self, Self::Tags | Self::Mixed)
    }
}

/// The model file the built-in txt2img graph loads.
pub fn active_model_name(config: &ComfyUiConfig) -> &str {
    if config.uses_cpu() {
        return crate::CPU_IMAGE_MODEL_NAME;
    }
    match config.loader_mode {
        ComfyLoaderMode::Unet => config.unet_name.trim(),
        ComfyLoaderMode::Checkpoint => config.checkpoint.trim(),
    }
}

/// Prompt style implied by a model file name. Unknown names fall back to tags, which every
/// SD-family model understands.
pub fn detect_prompt_style(model_name: &str) -> PromptStyle {
    let name = model_name.trim().replace('\\', "/").to_ascii_lowercase();
    if name.contains("anima") {
        return PromptStyle::Mixed;
    }
    const NATURAL: [&str; 13] = [
        "flux", "qwen_image", "qwen-image", "qwenimage", "z_image", "z-image", "zimage", "lumina",
        "hidream", "sd3", "sd_3", "stable-diffusion-3", "chroma",
    ];
    if NATURAL.iter().any(|key| name.contains(key)) || name.contains("hunyuan_image") {
        return PromptStyle::Natural;
    }
    PromptStyle::Tags
}

/// The style to ask the LLM for: the explicit setting, else detected from the loaded model.
pub fn resolve_prompt_style(config: &ComfyUiConfig) -> PromptStyle {
    PromptStyle::parse(&config.prompt_style).unwrap_or_else(|| detect_prompt_style(active_model_name(config)))
}

const SCENE_RULES: &str = "Convert the current scene of a Japanese Era text game into an image prompt for ComfyUI. \
Depict the moment written at the END of `plain_tail` (the newest lines); older lines are only background. \
A non-empty `hint` is the player's request and takes priority over the log. \
`player` is the protagonist (あなた) and is always off camera. Never include the player, their hands, body, shadow or reflection, even when requested in the hint. \
Use `subject` as the framing constraint. Show only the one character in `characters`, alone. Describe the visible reaction, pose and objects in that character's own hands. \
For example, show the recipient holding a cup, or looking down sadly after a cold reply. Never describe both sides of the exchange or mention the player in the image prompt. \
For `no humans` depict only the surroundings and objects. For `solo` with no character record, depict only the non-player speaker from the newest lines. \
When a character has `appearance`, copy those features exactly. Never guess conflicting colors, hair length or species from the name or role. Do not restate features in the action sentence. When it is empty and the character is a well-known character from an existing work (use `title` to tell), use their canonical look. \
Describe only visible details. Convey conversation through facial expressions, gaze and gestures. Omit dialogue, quotes, lettering, captions, speech bubbles and field labels from `prompt`, even as negations. Put exclusions only in `negative`. \
`traits` are game attributes in Japanese; use only the visible ones (body type, species, apparent age). \
`outfit_hint` belongs only to the target. Translate it to English clothing tags and prefer it over the outfit in `appearance`. Never borrow clothing or accessories from the player, another character, or an unlabelled equipment list. If uncertain omit the garment. Take the location, time of day, weather, expression and action from the log. ";

/// System instruction for `generate_scene_prompt` in the given style.
pub fn scene_prompt_instruction(style: PromptStyle) -> String {
    let body = match style {
        PromptStyle::Tags => "Fill `prompt` with 20 to 45 comma-separated English Danbooru tags, lowercase, spaces instead of underscores, in this order: \
subject tags from `subject`, character name tag when the character is known (e.g. hakurei reimu), appearance, expression, pose or action, clothing, \
framing (upper body, cowboy shot, full body, pov, from above), background and location, lighting and time of day. No sentences and no quality tags such as masterpiece.",
        PromptStyle::Mixed => "Fill `prompt` with comma-separated English Danbooru tags, lowercase, spaces instead of underscores, in this order: \
subject tags from `subject`, character name tag when known, appearance, expression, pose or action, clothing, framing, background, lighting; \
then finish with one short English sentence that describes the action and composition. No quality tags such as masterpiece.",
        PromptStyle::Natural => "Fill `prompt` with 2 to 4 English sentences of plain descriptive prose, not a tag list: \
who is in the picture and what they look like, what they are doing and their expression, their clothing, the camera framing, the setting, and the lighting. \
Call it an anime illustration unless the hint asks for another style.",
    };
    format!(
        "{SCENE_RULES}{body} Fill `negative` with extra unwanted elements specific to this scene as comma-separated English (or an empty string), \
and `summary_ja` with one concise Japanese sentence describing the scene."
    )
}

/// System instruction for drafting one character's appearance tags.
pub const APPEARANCE_DRAFT_INSTRUCTION: &str = "Write the fixed visual appearance of one character from a Japanese Era game as English Danbooru tags for image generation. \
`name` and `callname` are the character's names in Japanese, `title` is the game, `traits` are game attributes in Japanese. \
If this is a well-known character from an existing work (Touhou Project and so on), give their canonical look and start with their Danbooru character tag (e.g. hakurei reimu). \
Otherwise infer a plausible look from the traits. \
Fill `tags` with 8 to 20 comma-separated lowercase tags (spaces instead of underscores) covering hair colour and style, eye colour, species features (animal ears, tail, wings, horns), \
body type, and the signature outfit and accessories. Do not include expression, pose, background, quality tags or the subject count. \
Fill `note_ja` with one short Japanese sentence on what the look is based on.";

/// Merge exclusions only for automatic drafts. The CPU engine ignores negatives, so also
/// keep dialogue and formatting instructions out of the positive prompt.
pub fn scene_negative(base: &str, extra: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    [base, extra, "text, subtitles, caption, speech bubble, watermark, signature, multiple people, extra hands, disembodied hands"]
        .into_iter()
        .flat_map(split_tags)
        .filter(|tag| seen.insert(normalize_tag(tag)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn visual_description(prompt: &str, style: PromptStyle) -> String {
    use std::sync::LazyLock;
    static QUOTES: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)(?:(?:says?|asks?|replies|shouts?|whispers?)\s*[:,]?\s*)?(?:"[^"]*"|“[^”]*”|「[^」]*」|『[^』]*』)"#).unwrap()
    });
    static LABEL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:short sentence|sentence|prompt|tags|description)\s*:\s*").unwrap()
    });
    static DIALOGUE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:asks?|answers?|says?|replies|explains?|talking about|listens? to .+ explanation)\b").unwrap()
    });
    let clean = QUOTES.replace_all(prompt, "");
    let mut parts = Vec::new();
    for part in split_tags(&clean) {
        let tag = LABEL.replace(part, "");
        let key = normalize_tag(tag.trim_end_matches(['.', ':']));
        let bare = key.strip_prefix("no ").unwrap_or(&key);
        if ["caption:", "dialogue:", "subtitle:", "text:", "speech bubble:"].iter().any(|p| key.starts_with(p)) {
            continue;
        }
        // Anima often renders a transcript even for indirect speech. Keep the visual
        // tags when the LLM appended a line of dialogue instead of a visible action.
        if style.is_tag_list() && !parts.is_empty() && DIALOGUE.is_match(&key) {
            if let Some((_, objects)) = key.split_once("talking about ") {
                parts.push(objects.to_owned());
            }
            continue;
        }
        match bare {
            "" | "quality tags" | "anima mixed" | "two-shot composition" | "two shot composition" | "text" | "lettering" | "subtitle" | "subtitles" | "caption"
            | "captions" | "speech bubble" | "speech bubbles" | "speech balloon" | "thought bubble"
            | "dialogue" | "dialog box" | "watermark" | "signature" | "english text" | "japanese text" => continue,
            "talking" | "speaking" | "explaining" | "conversation" if bare == key => {
                if !parts.iter().any(|s| s == "parted lips") {
                    parts.push("parted lips".to_owned());
                }
            }
            _ => parts.push(tag.into_owned()),
        }
    }
    parts.join(", ")
}

// Match complete features only. Free prose about multiple people has no reliable owner.
fn align_features(prompt: &str, wanted: &[&str]) -> String {
    use std::sync::LazyLock;
    static FEATURE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:(?:(?:light|dark)[ _])?(?:black|white|grey|gray|silver|blonde?|brown|red|pink|purple|violet|blue|aqua|green|orange|yellow)[ _](?:hair|eyes)|(?:very[ _])?(?:short|medium|long)[ _]hair|(?:fox|cat|wolf|dog|rabbit|horse|mouse|lion|tiger)[ _](?:ears|tail))\b").unwrap()
    });
    let group = |tag: &str| {
        let key = normalize_tag(tag).replace("blond ", "blonde ");
        crate::danbooru::exclusive_group(&key.trim_start_matches("very ").replace(' ', "_"))
    };
    let fixed: Vec<_> = wanted.iter().filter_map(|s| group(s).map(|g| (g, *s))).collect();
    if fixed.is_empty() {
        return prompt.to_owned();
    }
    if multiple_subjects(prompt) {
        return prompt.to_owned();
    }
    let mut parts = Vec::new();
    for part in split_tags(prompt) {
        let replacement = |s: &str| {
            let category = group(s)?;
            let mut choices = fixed.iter().filter(|(g, _)| *g == category);
            let (_, first) = choices.next()?;
            (normalize_tag(s) != normalize_tag(first)
                && !choices.any(|(_, other)| normalize_tag(s) == normalize_tag(other))).then_some(*first)
        };
        if FEATURE.find(part).is_some_and(|m| m.as_str() == part) && replacement(part).is_some() {
            continue; // Missing registered tags are inserted once after the subject count.
        }
        parts.push(FEATURE.replace_all(part, |cap: &regex::Captures<'_>| {
            replacement(&cap[0]).unwrap_or(&cap[0]).to_owned()
        }));
    }
    parts.join(", ")
}

// In a multi-person draft the clothes have no reliable owner. Reinsert only
// independently supplied target features after removing the other subjects.
fn clothing_tag(key: &str) -> bool {
    matches!(key.split_whitespace().last(), Some(
        "cap" | "hat" | "headdress" | "headband" | "shirt" | "t-shirt" | "blouse" | "jacket" |
        "vest" | "coat" | "sweater" | "hoodie" | "cardigan" | "dress" | "uniform" | "outfit" |
        "suit" | "clothes" | "clothing" | "pants" | "trousers" | "jeans" | "shorts" | "skirt" |
        "boots" | "shoes" | "socks" | "gloves" | "robe" | "robes" | "kimono" | "hakama" |
        "apron" | "belt" | "scarf" | "necktie" | "tie" | "cape" | "cloak" | "underwear" |
        "bra" | "panties" | "stockings" | "thighhighs" | "pantyhose" | "swimsuit" | "bikini"
    ))
}

pub fn multiple_subjects(raw: &str) -> bool {
    let mut found = false;
    for part in split_tags(raw) {
        let key = normalize_tag(part);
        if matches!(key.as_str(), "couple" | "duo" | "two people" | "group" | "two-shot composition") {
            return true;
        }
        if matches!(key.as_str(), "solo" | "solo focus" | "no humans") { continue; }
        if is_count_tag(&key) {
            if found || !matches!(key.as_str(), "1girl" | "1boy" | "1other") { return true; }
            found = true;
        }
    }
    false
}

/// Frame automatic drafts before restoring appearance. Never run on a user's final prompt.
pub fn solo_scene_prompt(raw: &str, style: PromptStyle, subject: &str, appearance: &str) -> String {
    use std::sync::LazyLock;
    static PLAYER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)\b(?:player|protagonist|you|your|yours|pov|first[- ]person|faceless (?:man|male|boy|woman)|",
            r"(?:viewer|someone|another person|male|offscreen|off-screen)(?:['’]s)? (?:hand|arm|body|shadow|reflection)s?|",
            r"(?:another|second|other|beside|from|with|by|to) (?:an? |the )?(?:person|man|woman|boy|girl|maid)|beside (?:him|her)|",
            r"couple|two people|both characters|[0-9]+(?:girls?|boys?))\b|あなた"
        )).unwrap()
    });
    static PERSON: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)\b(?:man|woman|girl|boy|person|people|he|she|hands?|empty-handed|standing|sitting|",
            r"smiling|smile|blush|waiting|studying|resting|expression|pose|hair|eyes|face|outfit|wearing|",
            r"cap|hat|jacket|blouse|shirt|dress|skirt|pants|socks|shoes|uniform|gloves|apron)\b"
        )).unwrap()
    });
    let scenery = subject == "no humans";
    let mixed = style.is_tag_list() && multiple_subjects(raw);
    let mut parts = Vec::new();
    let mut genders = Vec::new();
    let units = if style.is_tag_list() {
        split_tags(raw)
    } else {
        raw.split_inclusive(['.', '!', '?']).map(str::trim).collect()
    };
    for part in units {
        let key = normalize_tag(part.trim_end_matches('.'));
        if (mixed || scenery) && clothing_tag(&key) { continue; }
        if is_count_tag(&key) {
            let noun = key.trim_start_matches(|c: char| c.is_ascii_digit() || c == '+');
            if matches!(noun, "girl" | "girls" | "boy" | "boys") {
                let gender = if noun.starts_with('g') { "1girl" } else { "1boy" };
                if !genders.contains(&gender) { genders.push(gender); }
            }
            continue;
        }
        if scenery {
            if !PLAYER.is_match(&key) && !PERSON.is_match(&key) && key != "no other humans" {
                parts.push(part);
            }
            continue;
        }
        if PLAYER.is_match(&key) {
            if let Some((_, objects)) = part.split_once("talking about ") && !PLAYER.is_match(objects) {
                parts.push(objects);
            }
            continue;
        }
        let pose = match key.as_str() {
            "male focus" | "female focus" | "group" | "duo" | "two shot" | "two-shot"
            | "male" | "female" | "man" | "woman" | "boy" | "girl"
            | "extra hands" | "disembodied hands" | "hand on head" | "hand from offscreen" => continue,
            "standing beside" => "standing",
            "holding hands" | "handshake" => "outstretched hand",
            "hug" | "hugging" | "embrace" => "open arms",
            "kissing" | "kiss" | "french kiss" | "kiss on cheek" | "kiss on neck" => "closed eyes, close-up",
            "headpat" | "head pat" | "being petted" => "lowered head, relaxed expression",
            "cuddling" | "lap pillow" => "relaxed expression",
            "sex" | "missionary" | "cowgirl position" | "reverse cowgirl position" | "doggy style"
            | "face-to-face sitting" | "handjob" | "fellatio" | "cunnilingus" | "paizuri"
            | "breast grab" | "ass grab" | "ear licking" | "nipple lick" | "caressing" | "massage" => "face focus, close-up",
            _ => part,
        };
        if !pose.is_empty() { parts.push(pose); }
    }
    if raw.trim().is_empty() { return String::new(); }
    let body = parts.join(if style.is_tag_list() { ", " } else { " " });
    if scenery {
        return if style.is_tag_list() {
            visual_description(&format!("no humans, {body}"), style)
        } else {
            format!("An unoccupied scene. {}", visual_description(&body, style)).trim_end().to_owned()
        };
    }
    if style.is_tag_list() {
        let count = if subject == "solo" && genders.len() == 1 {
            format!("{}, solo", genders[0])
        } else {
            subject.to_owned()
        };
        ensure_appearance(&format!("{count}, {body}"), style, appearance)
    } else {
        ensure_appearance(&format!("A single person alone. {body}"), style, appearance)
    }
}

/// Makes sure the main subject's appearance survives in the final prompt even when the LLM
/// dropped some of it. Tag styles get the missing tags right after the subject-count tags;
/// prose gets one trailing sentence.
pub fn ensure_appearance(prompt: &str, style: PromptStyle, appearance: &str) -> String {
    let prompt = visual_description(prompt, style);
    let wanted = split_tags(appearance);
    if wanted.is_empty() || prompt.is_empty() || prompt.split(',').any(|t| normalize_tag(t) == "no humans") {
        return prompt.trim().to_owned();
    }
    let prompt = align_features(&prompt, &wanted);
    if !style.is_tag_list() {
        let haystack = normalize_tag(&prompt);
        let missing: Vec<&str> = wanted.iter().copied().filter(|tag| !haystack.contains(&normalize_tag(tag))).collect();
        let prompt = prompt.trim();
        if missing.is_empty() {
            return prompt.to_owned();
        }
        let sentence = format!("The main character has {}.", missing.join(", "));
        return if prompt.is_empty() { sentence } else { format!("{prompt} {sentence}") };
    }

    let mut tags = split_tags(&prompt);
    let present: Vec<String> = tags.iter().map(|tag| normalize_tag(tag)).collect();
    let missing: Vec<&str> = wanted.into_iter().filter(|tag| !present.contains(&normalize_tag(tag))).collect();
    if missing.is_empty() {
        return tags.join(", ");
    }
    let at = tags.iter().take_while(|tag| is_count_tag(tag)).count();
    tags.splice(at..at, missing);
    tags.join(", ")
}

fn split_tags(text: &str) -> Vec<&str> {
    text.split([',', '\n']).map(str::trim).filter(|tag| !tag.is_empty()).collect()
}

fn normalize_tag(tag: &str) -> String {
    tag.trim().to_lowercase().replace('_', " ")
}

fn is_count_tag(tag: &str) -> bool {
    let tag = normalize_tag(tag);
    if matches!(tag.as_str(), "solo" | "solo focus" | "multiple girls" | "multiple boys" | "no humans") {
        return true;
    }
    let rest = tag.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.len() < tag.len() && matches!(rest.trim_start_matches('+'), "girl" | "girls" | "boy" | "boys" | "other" | "others")
}

/// Cleans user- or LLM-written appearance tags: one line, single spaces, bounded length.
pub fn clean_appearance_tags(raw: &str) -> String {
    let joined = split_tags(raw).join(", ");
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_APPEARANCE_CHARS).collect::<String>().trim_end_matches([',', ' ']).to_owned()
}

const MAX_APPEARANCE_CHARS: usize = 600;

/// Player-edited appearance tags for one game variant, keyed by the character's `NAME`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppearanceBook {
    #[serde(default)]
    pub characters: BTreeMap<String, String>,
}

fn is_safe_variant_segment(variant: &str) -> bool {
    if variant.is_empty()
        || variant == "."
        || variant == ".."
        || variant.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
    {
        return false;
    }
    let mut components = Path::new(variant).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn sanitize_variant_segment(variant: &str) -> String {
    let trimmed = variant.trim();
    if is_safe_variant_segment(trimmed) {
        return trimmed.to_owned();
    }
    let sanitized: String = trimmed
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let sanitized = sanitized.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if is_safe_variant_segment(sanitized) {
        sanitized.to_owned()
    } else {
        "default".to_owned()
    }
}

impl AppearanceBook {
    /// `<dir>/<variant>.json`; sanitizes `variant` into a single safe path segment so it cannot
    /// escape `dir`.
    pub fn file_path(dir: &Path, variant: &str) -> PathBuf {
        let safe = sanitize_variant_segment(variant);
        dir.join(format!("{safe}.json"))
    }

    /// Strict variant of [`Self::file_path`] that rejects unsafe or traversal `variant` names.
    pub fn try_file_path(dir: &Path, variant: &str) -> io::Result<PathBuf> {
        let trimmed = variant.trim();
        if !is_safe_variant_segment(trimmed) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid appearance book variant name",
            ));
        }
        Ok(dir.join(format!("{trimmed}.json")))
    }

    /// A missing file is an empty book; a broken one is an error so it is not silently replaced.
    pub fn load(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        crate::config::atomic_write_bytes(path, text.as_bytes())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.characters.get(name).map(String::as_str).filter(|tags| !tags.is_empty())
    }

    /// Stores cleaned tags; empty tags remove the entry.
    pub fn set(&mut self, name: &str, tags: &str) {
        let tags = clean_appearance_tags(tags);
        if tags.is_empty() {
            self.characters.remove(name);
        } else {
            self.characters.insert(name.to_owned(), tags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_style_from_model_family() {
        assert_eq!(detect_prompt_style(r"illustrious\waiIllustriousSDXL_v170.safetensors"), PromptStyle::Tags);
        assert_eq!(detect_prompt_style("ANIMA/JANIMA29b_V1.1_bf16.safetensors"), PromptStyle::Mixed);
        assert_eq!(detect_prompt_style("flux1-dev-fp8.safetensors"), PromptStyle::Natural);
        assert_eq!(detect_prompt_style("qwen_image_fp8_e4m3fn.safetensors"), PromptStyle::Natural);
        assert_eq!(detect_prompt_style("z_image_turbo_bf16.safetensors"), PromptStyle::Natural);
        assert_eq!(detect_prompt_style(""), PromptStyle::Tags);
    }

    #[test]
    fn setting_overrides_detection() {
        let mut config = ComfyUiConfig { checkpoint: "flux1-dev.safetensors".into(), ..ComfyUiConfig::default() };
        assert_eq!(resolve_prompt_style(&config), PromptStyle::Natural);
        config.prompt_style = "tags".into();
        assert_eq!(resolve_prompt_style(&config), PromptStyle::Tags);
        config.prompt_style = "auto".into();
        config.loader_mode = ComfyLoaderMode::Unet;
        config.unet_name = "JANIMA.safetensors".into();
        assert_eq!(resolve_prompt_style(&config), PromptStyle::Mixed);
    }

    #[test]
    fn instructions_differ_per_style() {
        assert!(scene_prompt_instruction(PromptStyle::Tags).contains("Danbooru tags"));
        assert!(scene_prompt_instruction(PromptStyle::Mixed).contains("one short English sentence"));
        assert!(scene_prompt_instruction(PromptStyle::Natural).contains("not a tag list"));
    }

    #[test]
    fn solo_draft_restores_only_the_partners_outfit_from_a_shared_tea_scene() {
        let raw = "1girl, 1boy, maid, blue maid outfit, white headdress, pink garter belt, drinking tea, red cap, red jacket, blouse, pants, indoors";
        let outfit = "blue maid dress, white apron, white headdress, pink garter belt";
        assert_eq!(solo_scene_prompt(raw, PromptStyle::Mixed, "1girl, solo", outfit),
                   format!("1girl, solo, {outfit}, maid, drinking tea, indoors"));
        assert_eq!(solo_scene_prompt("1boy, solo, red cap, red jacket", PromptStyle::Tags, "1boy, solo", ""),
                   "1boy, solo, red cap, red jacket");
    }

    #[test]
    fn solo_drafts_keep_the_partner_and_remove_the_camera_side() {
        let raw = "1boy, 1girl, pov, faceless male, male hands, blue hair, headpat, smiling, kitchen, The player pats her head.";
        let fixed = solo_scene_prompt(raw, PromptStyle::Mixed, "1girl, solo", "blonde hair");
        assert_eq!(fixed, "1girl, solo, blonde hair, lowered head, relaxed expression, smiling, kitchen");
        assert_eq!(solo_scene_prompt("2girls, hug, holding hands", PromptStyle::Tags, "1boy, solo", ""),
                   "1boy, solo, open arms, outstretched hand");
        assert_eq!(solo_scene_prompt("1boy, solo, waiting, standing, red jacket, serious expression, private room, bed", PromptStyle::Tags, "no humans", ""),
                   "no humans, private room, bed");
        assert_eq!(solo_scene_prompt("Your hands offer a cup. She holds it with her own hands.", PromptStyle::Natural, "solo", ""),
                   "A single person alone. She holds it with her own hands.");
        assert_eq!(solo_scene_prompt("1girl, looking at viewer, hands on hips", PromptStyle::Tags, "solo", ""),
                   "1girl, solo, looking at viewer, hands on hips");
    }

    #[test]
    fn automatic_drafts_keep_visual_actions_out_of_dialogue() {
        let raw = r#"Anima mixed, 1girl, talking, explaining, two-shot composition, no text, speech_bubble, subtitles, "Hello, world!", short sentence: She holds a cup."#;
        assert_eq!(ensure_appearance(raw, PromptStyle::Mixed, ""), "1girl, parted lips, She holds a cup.");
        let office = "1girl, 1boy, talking, explaining, office interior, safehouse, warm lighting, medium shot, two-shot composition, Mayone explains the office and work to the player";
        assert_eq!(ensure_appearance(office, PromptStyle::Mixed, ""),
                   "1girl, 1boy, parted lips, office interior, safehouse, warm lighting, medium shot");
        assert_eq!(ensure_appearance("1girl, talking about flowers and old books", PromptStyle::Mixed, ""),
                   "1girl, flowers and old books");
        assert_eq!(scene_negative("lowres, TEXT", "speech_bubble, lowres"),
                   "lowres, TEXT, speech_bubble, subtitles, caption, watermark, signature, multiple people, extra hands, disembodied hands");
    }

    #[test]
    fn registered_features_override_conflicts_without_recoloring_other_subjects() {
        let look = "yakumo ran, blonde hair, short hair, yellow eyes, fox ears, fox tail";
        let raw = "1girl, solo, blue_hair, very long hair, green eyes, cat ears, cat tail, red dress, smile";
        let fixed = ensure_appearance(raw, PromptStyle::Mixed, look);
        assert_eq!(fixed, format!("1girl, solo, {look}, red dress, smile"));
        assert_eq!(ensure_appearance(&fixed, PromptStyle::Mixed, look), fixed);
        assert_eq!(ensure_appearance("A woman with blue hair holds a cup.", PromptStyle::Natural, "blonde hair"),
                   "A woman with blonde hair holds a cup.");
        assert_eq!(ensure_appearance("2girls, blue hair, green eyes", PromptStyle::Tags, "red hair"),
                   "2girls, red hair, blue hair, green eyes");
        assert_eq!(ensure_appearance("no humans, room", PromptStyle::Tags, look), "no humans, room");
    }

    #[test]
    fn missing_appearance_tags_go_after_count_tags() {
        let out = ensure_appearance(
            "1girl, solo, smile, Blonde_Hair, kitchen",
            PromptStyle::Tags,
            "yakumo ran, blonde hair, fox ears, nine tails",
        );
        assert_eq!(out, "1girl, solo, yakumo ran, fox ears, nine tails, smile, Blonde_Hair, kitchen");
        assert_eq!(ensure_appearance("2girls, sitting", PromptStyle::Mixed, ""), "2girls, sitting");
        assert_eq!(ensure_appearance("smile", PromptStyle::Tags, "red eyes"), "red eyes, smile");
    }

    #[test]
    fn prose_gets_one_sentence_for_missing_features() {
        let out = ensure_appearance("A fox girl with blonde hair cooks.", PromptStyle::Natural, "blonde hair, nine tails");
        assert_eq!(out, "A fox girl with blonde hair cooks. The main character has nine tails.");
        let full = ensure_appearance("Blonde hair and nine tails.", PromptStyle::Natural, "blonde hair, nine tails");
        assert_eq!(full, "Blonde hair and nine tails.");
    }

    #[test]
    fn count_tags_are_recognised() {
        for tag in ["1girl", "2girls", "6+girls", "1boy", "solo", "multiple_girls"] {
            assert!(is_count_tag(tag), "{tag}");
        }
        for tag in ["girl", "smile", "1980s (style)"] {
            assert!(!is_count_tag(tag), "{tag}");
        }
    }

    #[test]
    fn appearance_book_round_trips_and_cleans() {
        let dir = std::env::temp_dir().join(format!("emuera-appearance-{}", std::process::id()));
        let path = AppearanceBook::file_path(&dir, "eraTW");
        assert_eq!(AppearanceBook::load(&path).unwrap(), AppearanceBook::default());

        let mut book = AppearanceBook::default();
        book.set("藍", " yakumo ran ,\n blonde   hair,, fox ears ");
        book.set("橙", "   ");
        assert_eq!(book.get("藍"), Some("yakumo ran, blonde hair, fox ears"));
        assert_eq!(book.get("橙"), None);
        book.save(&path).unwrap();
        assert_eq!(AppearanceBook::load(&path).unwrap(), book);

        book.set("藍", "");
        assert!(book.characters.is_empty());
        std::fs::write(&path, "{broken").unwrap();
        assert!(AppearanceBook::load(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn appearance_book_paths_cannot_leave_their_folder() {
        let dir = Path::new("books");
        for bad in ["..", "../x", r"a\b", "C:x", ""] {
            let path = AppearanceBook::file_path(dir, bad);
            assert_eq!(path.parent(), Some(dir), "{bad:?} -> {path:?}");
            assert!(AppearanceBook::try_file_path(dir, bad).is_err(), "{bad:?}");
        }
        // Dots inside a name are harmless; existing books keep their file name.
        assert_eq!(AppearanceBook::file_path(dir, "era..v2"), dir.join("era..v2.json"));
    }
}
