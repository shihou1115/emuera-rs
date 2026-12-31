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
`characters` lists who is in the scene, each with a `role`: `target` is the character the player is dealing with and is the main subject; \
`companion` and `assistant` are also present and appear only if the newest lines involve them; \
`player` is the protagonist and the viewer: do not draw the player unless the action needs them, and then only partially (hands, pov) and faceless. \
When `player` is the only one listed, look in the newest lines for someone else who speaks or acts: if there is one, that person is the main subject, described only as far as the log does. \
If there is nobody, do not invent a person: start with `no humans` instead of a subject count and draw the place and the things in use, seen from the player's eyes. \
Otherwise never add named characters who are not listed. \
When a character has `appearance`, copy those features exactly. When it is empty and the character is a well-known character from an existing work (use `title` to tell), use their canonical look. \
`traits` are game attributes in Japanese; use only the visible ones (body type, species, apparent age). \
`outfit_hint`, when non-empty, is the newest line of bracketed items from the game screen, usually what the main character is wearing right now in Japanese terms (e.g. [袴] = hakama); turn those into English clothing tags and let them override the outfit in `appearance`. Take the location, time of day, weather, clothing state, expression and action from the log. ";

/// System instruction for `generate_scene_prompt` in the given style.
pub fn scene_prompt_instruction(style: PromptStyle) -> String {
    let body = match style {
        PromptStyle::Tags => "Fill `prompt` with 20 to 45 comma-separated English Danbooru tags, lowercase, spaces instead of underscores, in this order: \
subject count (1girl, 2girls, 1boy, solo), character name tags when the character is known (e.g. hakurei reimu), appearance, expression, pose or action, clothing, \
framing (upper body, cowboy shot, full body, pov, from above), background and location, lighting and time of day. No sentences and no quality tags such as masterpiece.",
        PromptStyle::Mixed => "Fill `prompt` with comma-separated English Danbooru tags, lowercase, spaces instead of underscores, in this order: \
subject count (1girl, 2girls, 1boy, solo), character name tags when known, appearance, expression, pose or action, clothing, framing, background, lighting; \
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

/// Makes sure the main subject's appearance survives in the final prompt even when the LLM
/// dropped some of it. Tag styles get the missing tags right after the subject-count tags;
/// prose gets one trailing sentence.
pub fn ensure_appearance(prompt: &str, style: PromptStyle, appearance: &str) -> String {
    let wanted = split_tags(appearance);
    if wanted.is_empty() {
        return prompt.trim().to_owned();
    }
    if !style.is_tag_list() {
        let haystack = normalize_tag(prompt);
        let missing: Vec<&str> = wanted.iter().copied().filter(|tag| !haystack.contains(&normalize_tag(tag))).collect();
        let prompt = prompt.trim();
        if missing.is_empty() {
            return prompt.to_owned();
        }
        let sentence = format!("The main character has {}.", missing.join(", "));
        return if prompt.is_empty() { sentence } else { format!("{prompt} {sentence}") };
    }

    let mut tags = split_tags(prompt);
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
