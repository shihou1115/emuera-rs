//! Danbooru lookups for character appearance tags, plus a local dictionary that remembers what
//! was looked up so each character is fetched only once.
//!
//! Two public endpoints are used, both readable without an account:
//! - `/autocomplete.json` finds character tags from a Japanese or romaji name (Danbooru keeps
//!   translated "other names", so `八雲藍` finds `yakumo_ran`).
//! - `/related_tag.json` lists the general tags that co-occur with a character tag and how often,
//!   which is the character's look as drawn by many artists (`pink_hair` on 90% of posts).

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::client::LlmError;

pub const DANBOORU_BASE_URL: &str = "https://danbooru.donmai.us";
pub const DANBOORU_DICT_FILE_NAME: &str = "danbooru_dict.json";

/// Danbooru tag category for characters.
const CATEGORY_CHARACTER: i64 = 4;
/// Keep tags on at least this share of the character's posts.
const MIN_FREQUENCY: f64 = 0.25;
const MAX_APPEARANCE_TAGS: usize = 20;
/// Bulk prefetch only maps a name automatically to a character with at least this many posts.
const MIN_AUTO_POSTS: i64 = 20;

/// A character tag candidate for a searched name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanbooruCandidate {
    /// Tag name with underscores (`tamamo_no_mae_(fate)`).
    pub tag: String,
    /// Display form (`tamamo no mae (fate)`).
    pub label: String,
    pub post_count: i64,
    /// The other name the query matched (`玉藻の前`), when the match came from one.
    pub matched_name: String,
}

/// A character's appearance tags from co-occurrence, most frequent first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanbooruAppearance {
    pub tag: String,
    pub post_count: i64,
    /// `(tag with underscores, share of posts 0..1)`.
    pub tags: Vec<(String, f64)>,
    /// Seconds since the Unix epoch when fetched.
    #[serde(default)]
    pub fetched_at: u64,
}

impl DanbooruAppearance {
    /// `character tag, appearance tags…` with spaces instead of underscores, ready for a prompt.
    pub fn prompt_tags(&self) -> String {
        std::iter::once(self.tag.as_str())
            .chain(self.tags.iter().map(|(tag, _)| tag.as_str()))
            .map(tag_to_prompt)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// `tamamo_no_mae_(fate)` → `tamamo no mae (fate)`.
pub fn tag_to_prompt(tag: &str) -> String {
    tag.replace('_', " ")
}

pub struct DanbooruClient {
    http: reqwest::Client,
    base_url: String,
}

#[derive(Deserialize)]
struct AutocompleteItem {
    #[serde(default)]
    value: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    category: i64,
    #[serde(default)]
    post_count: i64,
    #[serde(default)]
    antecedent: Option<String>,
}

#[derive(Deserialize)]
struct RelatedResponse {
    #[serde(default)]
    query: String,
    #[serde(default)]
    post_count: i64,
    #[serde(default)]
    related_tags: Vec<RelatedItem>,
}

#[derive(Deserialize)]
struct RelatedItem {
    tag: RelatedTag,
    #[serde(default)]
    frequency: f64,
}

#[derive(Deserialize)]
struct RelatedTag {
    name: String,
    #[serde(default)]
    category: i64,
}

impl DanbooruClient {
    pub fn new() -> Result<Self, LlmError> {
        Self::with_base_url(DANBOORU_BASE_URL)
    }

    /// For tests: point at a mock server.
    pub fn with_base_url(base_url: &str) -> Result<Self, LlmError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("emuera-rs/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| LlmError::Http(e.to_string()))?;
        Ok(Self { http, base_url: base_url.trim_end_matches('/').to_owned() })
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, LlmError> {
        let url = reqwest::Url::parse_with_params(&format!("{}{path}", self.base_url), query)
            .map_err(|e| LlmError::Http(e.to_string()))?;
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| LlmError::Http(format!("Danbooru に接続できません: {e}")))?;
        let status = response.status();
        let body = response.text().await.map_err(|e| LlmError::Http(e.to_string()))?;
        if !status.is_success() {
            return Err(LlmError::Api {
                status: status.as_u16(),
                message: format!("Danbooru が HTTP {status} を返しました"),
            });
        }
        serde_json::from_str(&body).map_err(|e| LlmError::Parse(format!("Danbooru の応答を解析できません: {e}")))
    }

    /// Character tags matching `query` (Japanese other names or romaji), most posts first.
    pub async fn search_characters(&self, query: &str) -> Result<Vec<DanbooruCandidate>, LlmError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let items: Vec<AutocompleteItem> = self
            .get_json(
                "/autocomplete.json",
                &[("search[query]", query), ("search[type]", "tag_query"), ("limit", "20")],
            )
            .await?;
        let mut out: Vec<DanbooruCandidate> = items
            .into_iter()
            .filter(|item| item.category == CATEGORY_CHARACTER && !item.value.is_empty())
            .map(|item| DanbooruCandidate {
                label: if item.label.is_empty() { tag_to_prompt(&item.value) } else { item.label },
                tag: item.value,
                post_count: item.post_count,
                matched_name: item.antecedent.unwrap_or_default(),
            })
            .collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.post_count));
        let mut seen = HashSet::new();
        out.retain(|c| seen.insert(c.tag.clone()));
        Ok(out)
    }

    /// The appearance tags of a character tag.
    pub async fn fetch_appearance(&self, tag: &str) -> Result<DanbooruAppearance, LlmError> {
        let related: RelatedResponse = self
            .get_json(
                "/related_tag.json",
                &[("query", tag.trim()), ("category", "general"), ("limit", "100")],
            )
            .await?;
        let tags = select_appearance_tags(
            related.related_tags.iter().filter(|item| item.tag.category == 0).map(|item| (item.tag.name.as_str(), item.frequency)),
        );
        Ok(DanbooruAppearance {
            tag: if related.query.is_empty() { tag.trim().to_owned() } else { related.query },
            post_count: related.post_count,
            tags,
            fetched_at: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default(),
        })
    }
}

/// Picks the tags that describe a fixed look (hair, eyes, species features, outfit, accessories)
/// from co-occurring general tags, dropping composition, expression and transient actions.
pub fn select_appearance_tags<'a>(related: impl IntoIterator<Item = (&'a str, f64)>) -> Vec<(String, f64)> {
    let mut candidates: Vec<(String, f64)> = related
        .into_iter()
        .filter(|(tag, frequency)| *frequency >= MIN_FREQUENCY && is_appearance_tag(tag))
        .map(|(tag, frequency)| (tag.to_owned(), frequency))
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Characters often drawn together leak into each other's co-occurrence (Chen's posts carry
    // Ran's fox tail and blonde hair), so keep only the most frequent tag of each exclusive group.
    let mut seen_groups: Vec<&'static str> = Vec::new();
    let mut out = Vec::new();
    for (tag, frequency) in candidates {
        if let Some(group) = exclusive_group(&tag) {
            if seen_groups.contains(&group) {
                continue;
            }
            seen_groups.push(group);
        }
        out.push((tag, frequency));
        if out.len() == MAX_APPEARANCE_TAGS {
            break;
        }
    }
    out
}

const COLOR_WORDS: &[&str] = &[
    "black", "white", "grey", "gray", "silver", "blonde", "brown", "red", "pink", "purple", "violet", "blue", "aqua",
    "green", "orange", "yellow", "light", "dark",
];

/// Groups where a character normally has a single value: hair colour, eye colour, hair length,
/// the animal of the ears, the animal of the tail.
pub(crate) fn exclusive_group(tag: &str) -> Option<&'static str> {
    let first = tag.split(['_', '-']).next().unwrap_or_default();
    if matches!(tag, "short_hair" | "medium_hair" | "long_hair") {
        return Some("hair_length");
    }
    if tag.ends_with("_hair") && COLOR_WORDS.contains(&first) {
        return Some("hair_color");
    }
    if tag.ends_with("_eyes") && COLOR_WORDS.contains(&first) {
        return Some("eye_color");
    }
    if tag.ends_with("_ears") && !matches!(tag, "animal_ears" | "pointy_ears") {
        return Some("ears");
    }
    if tag.ends_with("_tail") && !matches!(tag, "multiple_tails") {
        return Some("tail");
    }
    None
}

const APPEARANCE_SUFFIXES: &[&str] = &[
    "_hair", "_eyes", "_pupils", "_sclera", "_ears", "_tail", "_tails", "_horns", "_horn", "_wings", "_halo",
    "_skin", "_nails", "_sleeves", "_dress", "_kimono", "_hakama", "_skirt", "_shirt", "_jacket", "_coat",
    "_gloves", "_thighhighs", "_pantyhose", "_legwear", "_socks", "_boots", "_shoes", "_footwear", "_hat",
    "_headwear", "_ribbon", "_bow", "_bowtie", "_necktie", "_choker", "_earrings", "_hairband", "_headband",
    "_hairclip", "_ornament", "_uniform", "_cape", "_capelet", "_cloak", "_scarf", "_apron", "_vest",
    "_shorts", "_pants", "_leotard", "_bodysuit", "_armor", "_mask", "_veil", "_collar", "_belt", "_sash",
    "_obi", "_glasses", "_eyewear", "_hood", "_tabard", "_neckerchief", "_hairpin", "_headdress", "_bodystocking",
    "_underwear", "_lingerie", "_bra", "_panties", "_bikini", "_swimsuit", "_nipples", "_areolae",
];

const APPEARANCE_EXACT: &[&str] = &[
    "ahoge", "twintails", "ponytail", "side_ponytail", "braid", "twin_braids", "single_braid", "sidelocks",
    "hime_cut", "drill_hair", "hair_bun", "double_bun", "animal_ear_fluff", "fang", "fangs", "freckles", "mole",
    "mole_under_eye", "mole_under_mouth", "heterochromia", "pointy_ears", "large_breasts", "huge_breasts",
    "medium_breasts", "small_breasts", "flat_chest", "dark_skin", "multiple_tails", "glasses", "eyepatch",
    "japanese_clothes", "detached_sleeves", "wide_sleeves", "hood", "beret", "maid", "maid_headdress",
    "serafuku", "school_uniform", "thighhighs", "pantyhose", "zettai_ryouiki", "tassel", "jingle_bell",
    "headdress", "mob_cap", "hair_ornament", "hair_ribbon", "hair_bow", "hair_flower", "hair_between_eyes",
    "hair_over_one_eye", "hair_intakes", "crossed_bangs", "blunt_bangs", "swept_bangs", "parted_bangs",
    "bob_cut", "hairband", "headband", "choker", "necktie", "bowtie", "ribbon", "bow", "cape", "scarf",
    "apron", "kimono", "hakama", "obi", "sash", "wings", "horns", "halo", "tail", "animal_ears",
    "bra", "panties", "underwear", "lingerie", "bikini", "swimsuit", "garter_belt", "thong", "see-through",
    "bare_shoulders", "cleavage", "breasts", "nipples", "areolae", "covered_nipples", "nude", "naked",
    "topless", "bottomless", "penis", "pussy", "pubic_hair",
];

/// States, expressions and composition that a suffix rule would otherwise let through.
const NOT_APPEARANCE: &[&str] = &[
    "closed_eyes", "half-closed_eyes", "one_eye_closed", "covered_eyes", "empty_eyes", "crossed_eyes",
    "rolling_eyes", "wide_eyes", "tearing_eyes", "streaming_eyes", "glowing_eyes", "heart-shaped_pupils",
    "wet_hair", "messy_hair", "hair_down", "hair_up", "floating_hair", "hair_flip", "hair_pull",
    "hand_in_own_hair", "hands_in_hair", "adjusting_hair", "holding_hair", "playing_with_own_hair",
    "hair_censor", "tail_wagging", "tail_raised", "shirt_lift", "skirt_lift", "dress_lift", "kimono_lift",
    "open_shirt", "open_jacket", "open_coat", "open_kimono", "torn_dress", "torn_skirt", "torn_shirt",
    "torn_thighhighs", "torn_pantyhose", "wet_shirt", "wet_dress", "untied_bikini", "shirt_pull",
    "dress_pull", "kimono_pull", "skirt_pull", "pantyhose_pull",
];

/// Temporary changes and actions that would otherwise match a garment suffix.
const NOT_APPEARANCE_PREFIXES: &[&str] = &[
    "no_", "torn_", "wet_", "open_", "untied_", "removing_", "holding_", "adjusting_", "lifted_",
    "pulled_", "unbuttoned_",
];

fn is_appearance_tag(tag: &str) -> bool {
    let tag = tag.trim().to_ascii_lowercase();
    if tag.is_empty() || NOT_APPEARANCE.contains(&tag.as_str()) || NOT_APPEARANCE_PREFIXES.iter().any(|p| tag.starts_with(p)) {
        return false;
    }
    APPEARANCE_EXACT.contains(&tag.as_str()) || APPEARANCE_SUFFIXES.iter().any(|s| tag.ends_with(s))
}

/// Local Danbooru dictionary: fetched appearances by character tag (shared by all games) and the
/// game-name → character-tag choices per variant. An empty tag records "looked up, no match".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DanbooruDict {
    #[serde(default)]
    pub characters: BTreeMap<String, DanbooruAppearance>,
    #[serde(default)]
    pub variants: BTreeMap<String, BTreeMap<String, String>>,
    /// LLM translations of game names per variant, so a name is translated only once.
    #[serde(default)]
    pub translations: BTreeMap<String, BTreeMap<String, DanbooruTranslation>>,
}

/// How the LLM rendered a Japanese game name for Danbooru.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DanbooruTranslation {
    /// Hepburn reading in Danbooru style (`kujikawa_rise`).
    #[serde(default)]
    pub romaji: String,
    /// Official English name, when the character comes from a known work (`Jack Frost`).
    #[serde(default)]
    pub english: String,
    /// Character tags the LLM thinks Danbooru uses (`jack_frost_(megami_tensei)`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Copyright tag the LLM gave for this character (`shin_megami_tensei`); empty when it did not
    /// tie the character to a work (original characters, or a model that does not know).
    #[serde(default)]
    pub copyright: String,
    /// The work the whole game is based on (LLM answer, or known from the title); used to tell
    /// same-named characters apart when `copyright` is empty.
    #[serde(default)]
    pub work: String,
}

impl DanbooruTranslation {
    pub fn is_empty(&self) -> bool {
        self.romaji.is_empty() && self.english.is_empty() && self.tags.is_empty()
    }

    /// The character's work, else the game's.
    pub fn effective_copyright(&self) -> &str {
        if self.copyright.is_empty() { &self.work } else { &self.copyright }
    }

    /// True when the LLM tied this character to a work.
    pub fn claimed(&self) -> bool {
        !self.copyright.is_empty()
    }

    /// Search queries, most specific first: `(query, the LLM named this exact tag)`.
    pub fn queries(&self) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        // English names come given-name first (`Rise Kujikawa`); Danbooru writes Japanese names
        // family-name first (`kujikawa_rise`), so the swapped order is tried too.
        let english = normalize_tag(&self.english);
        let swapped = match english.split('_').collect::<Vec<_>>().as_slice() {
            [given, family] => format!("{family}_{given}"),
            _ => String::new(),
        };
        let guesses = self.tags.iter().map(|t| (t.clone(), true));
        for (query, exact) in guesses.chain([(english.clone(), false), (swapped, false), (self.romaji.clone(), false)]) {
            let query = normalize_tag(&query);
            if is_tag_query(&query) && !out.iter().any(|(q, _)| *q == query) {
                out.push((query, exact));
            }
        }
        out.truncate(MAX_TRANSLATED_QUERIES);
        out
    }

    /// The queries as text for the 挿絵 tab (`jack frost (megami tensei) / jack frost`).
    pub fn summary(&self) -> String {
        self.queries().iter().map(|(q, _)| tag_to_prompt(q)).collect::<Vec<_>>().join(" / ")
    }
}

const MAX_TRANSLATED_QUERIES: usize = 5;

/// Danbooru tags are ASCII; small models sometimes echo the Japanese name instead of a reading.
fn is_tag_query(query: &str) -> bool {
    query.chars().any(|c| c.is_ascii_alphanumeric()) && query.is_ascii()
}

/// Danbooru copyright of well-known era games, from the title, for when the LLM names no work.
pub fn title_copyright(title: &str) -> &'static str {
    let title = title.to_lowercase();
    const KNOWN: &[(&[&str], &str)] = &[
        (&["eratw", "touhou", "東方", "eratoho"], "touhou"),
        (&["megaten", "女神転生", "メガテン"], "megami_tensei"),
        (&["persona", "ペルソナ"], "persona"),
        (&["kancolle", "艦これ", "艦隊これくしょん"], "kantai_collection"),
        (&["umamusume", "ウマ娘"], "umamusume"),
        (&["pokemon", "ポケモン"], "pokemon"),
        (&["fgo", "fate"], "fate_(series)"),
        (&["imas", "im@s", "idolmaster", "アイマス", "アイドルマスター"], "idolmaster"),
        (&["fire emblem", "erafe", "ファイアーエムブレム"], "fire_emblem"),
    ];
    KNOWN
        .iter()
        .find(|(keys, _)| keys.iter().any(|k| title.contains(k)))
        .map_or("", |(_, copyright)| copyright)
}

/// Hepburn reading of a name written only in kana, as Danbooru spells Japanese names
/// (`くじかわ りせ` → `kujikawa_rise`, `ルーミア` → `rumia`); `None` when it has kanji or letters.
pub fn kana_to_romaji(name: &str) -> Option<String> {
    const TABLE: &[(&str, &str)] = &[
        ("きゃ", "kya"), ("きゅ", "kyu"), ("きょ", "kyo"), ("しゃ", "sha"), ("しゅ", "shu"), ("しょ", "sho"),
        ("ちゃ", "cha"), ("ちゅ", "chu"), ("ちょ", "cho"), ("にゃ", "nya"), ("にゅ", "nyu"), ("にょ", "nyo"),
        ("ひゃ", "hya"), ("ひゅ", "hyu"), ("ひょ", "hyo"), ("みゃ", "mya"), ("みゅ", "myu"), ("みょ", "myo"),
        ("りゃ", "rya"), ("りゅ", "ryu"), ("りょ", "ryo"), ("ぎゃ", "gya"), ("ぎゅ", "gyu"), ("ぎょ", "gyo"),
        ("じゃ", "ja"), ("じゅ", "ju"), ("じょ", "jo"), ("びゃ", "bya"), ("びゅ", "byu"), ("びょ", "byo"),
        ("ぴゃ", "pya"), ("ぴゅ", "pyu"), ("ぴょ", "pyo"), ("しぇ", "she"), ("ちぇ", "che"), ("じぇ", "je"),
        ("てぃ", "ti"), ("でぃ", "di"), ("ふぁ", "fa"), ("ふぃ", "fi"), ("ふぇ", "fe"), ("ふぉ", "fo"),
        ("うぃ", "wi"), ("うぇ", "we"), ("うぉ", "wo"), ("ゔぁ", "va"), ("ゔぃ", "vi"), ("ゔぇ", "ve"), ("ゔぉ", "vo"),
        ("あ", "a"), ("い", "i"), ("う", "u"), ("え", "e"), ("お", "o"), ("か", "ka"), ("き", "ki"), ("く", "ku"),
        ("け", "ke"), ("こ", "ko"), ("さ", "sa"), ("し", "shi"), ("す", "su"), ("せ", "se"), ("そ", "so"),
        ("た", "ta"), ("ち", "chi"), ("つ", "tsu"), ("て", "te"), ("と", "to"), ("な", "na"), ("に", "ni"),
        ("ぬ", "nu"), ("ね", "ne"), ("の", "no"), ("は", "ha"), ("ひ", "hi"), ("ふ", "fu"), ("へ", "he"),
        ("ほ", "ho"), ("ま", "ma"), ("み", "mi"), ("む", "mu"), ("め", "me"), ("も", "mo"), ("や", "ya"),
        ("ゆ", "yu"), ("よ", "yo"), ("ら", "ra"), ("り", "ri"), ("る", "ru"), ("れ", "re"), ("ろ", "ro"),
        ("わ", "wa"), ("を", "wo"), ("ん", "n"), ("が", "ga"), ("ぎ", "gi"), ("ぐ", "gu"), ("げ", "ge"),
        ("ご", "go"), ("ざ", "za"), ("じ", "ji"), ("ず", "zu"), ("ぜ", "ze"), ("ぞ", "zo"), ("だ", "da"),
        ("ぢ", "ji"), ("づ", "zu"), ("で", "de"), ("ど", "do"), ("ば", "ba"), ("び", "bi"), ("ぶ", "bu"),
        ("べ", "be"), ("ぼ", "bo"), ("ぱ", "pa"), ("ぴ", "pi"), ("ぷ", "pu"), ("ぺ", "pe"), ("ぽ", "po"),
        ("ゔ", "vu"), ("ぁ", "a"), ("ぃ", "i"), ("ぅ", "u"), ("ぇ", "e"), ("ぉ", "o"), ("ゃ", "ya"), ("ゅ", "yu"),
        ("ょ", "yo"),
    ];
    // Katakana → hiragana; separators → `_`.
    let text: String = name.trim().chars().map(|c| match c {
        'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        '・' | '･' | ' ' | '　' | '=' | '＝' => '_',
        _ => c,
    }).collect();
    let mut out = String::new();
    let mut double_next = false;
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        if c == 'っ' {
            double_next = true;
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if c == 'ー' || c == '_' {
            if c == '_' && !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let (kana, romaji) = TABLE.iter().find(|(kana, _)| rest.starts_with(kana))?;
        if double_next {
            let first = if romaji.starts_with("ch") { 't' } else { romaji.chars().next().unwrap_or_default() };
            out.push(first);
            double_next = false;
        }
        out.push_str(romaji);
        rest = &rest[kana.len()..];
    }
    let out = out.trim_matches('_').to_owned();
    (!out.is_empty()).then_some(out)
}

/// `Jack Frost` → `jack_frost`; keeps Danbooru's qualifier parentheses.
pub fn normalize_tag(text: &str) -> String {
    text.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("_")
}

/// Finds the byte index of the `"_("` opening the balanced trailing `(...)` group.
fn rfind_balanced_qualifier(s: &str) -> Option<usize> {
    if !s.ends_with(')') {
        return None;
    }
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return (idx > 0 && s.as_bytes()[idx - 1] == b'_').then_some(idx - 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// `jack_frost_(megami_tensei)` → `jack_frost`; handles nested parentheses such as `foo_(bar_(baz))`.
fn tag_core(tag: &str) -> &str {
    let mut core = tag;
    while let Some(open) = rfind_balanced_qualifier(core) {
        core = &core[..open];
    }
    core
}

/// `jack_frost_(megami_tensei)` → `megami_tensei`; empty without a qualifier.
fn tag_qualifier(tag: &str) -> &str {
    let core = tag_core(tag);
    tag[core.len()..]
        .strip_prefix("_(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or("")
}

/// True when the tag's qualifier names the same work as `copyright` (sharing a distinctive word,
/// so `megami_tensei` matches `shin_megami_tensei_iii` and `persona_4` matches `persona`).
fn qualifier_matches_copyright(qualifier: &str, copyright: &str) -> bool {
    const COMMON: &[&str] = &["the", "and", "of", "no", "series", "game", "anime"];
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3 && !COMMON.contains(w))
            .map(str::to_owned)
            .collect()
    };
    let copyright = words(&copyright.to_lowercase());
    !copyright.is_empty() && words(&qualifier.to_lowercase()).iter().any(|w| copyright.contains(w))
}

/// The candidate to pick automatically for a translated query:
/// 1. a character whose name part equals the query's and whose qualifier names the work,
/// 2. the exact tag the LLM named (`exact`), if the LLM tied the character to a work (`claimed`)
///    or the tag itself carries a qualifier; otherwise a common name of an original character
///    could land on an unrelated Danbooru character,
/// 3. the only same-named character without a qualifier, when the LLM knows the work.
///
/// Anything else (several same-named characters from other works) is left for manual picking.
pub fn translated_candidate<'a>(
    query: &str, exact: bool, claimed: bool, copyright: &str, candidates: &'a [DanbooruCandidate],
) -> Option<&'a DanbooruCandidate> {
    let query = normalize_tag(query);
    let core = tag_core(&query);
    let same_name: Vec<&DanbooruCandidate> = candidates
        .iter()
        .filter(|c| c.post_count >= MIN_AUTO_POSTS && tag_core(&c.tag) == core)
        .collect();
    if let Some(found) = same_name
        .iter()
        .filter(|c| qualifier_matches_copyright(tag_qualifier(&c.tag), copyright))
        .max_by_key(|c| c.post_count)
    {
        return Some(found);
    }
    if exact && (claimed || !tag_qualifier(&query).is_empty()) && let Some(found) = same_name.iter().find(|c| c.tag == query) {
        return Some(found);
    }
    // The plain tag (no qualifier) when it is the most drawn of the same-named tags, which are then
    // its own costume variants (`kujikawa_rise_(swimsuit)`); only when the LLM tied the character to a work.
    let top = same_name.iter().max_by_key(|c| c.post_count)?;
    (claimed && !copyright.trim().is_empty() && tag_qualifier(&top.tag).is_empty()).then_some(*top)
}

/// System prompt for translating game character names to Danbooru search terms.
pub const NAME_TRANSLATION_INSTRUCTION: &str = "You map character names from a Japanese text game to Danbooru tags. \
The context gives the game title (era games are often fan games of an existing work: eraTW/eraTouhou = Touhou Project, \
eraMegaten = Megami Tensei, eraFE = Fire Emblem, and so on) and a list of names exactly as the game writes them. \
For every name return one entry with: \
`name` copied exactly; \
`romaji`: the Hepburn reading as Danbooru writes Japanese names (lowercase, family name first, words joined by `_`, long o as `ou`, e.g. `saigyouji_yuyuko`); for a katakana foreign name, its original spelling instead (`ジャックフロスト` → `jack_frost`); \
`english`: the official English name if the character is from a known work, else empty; \
`tags`: up to 3 Danbooru character tags you believe exist for this character, lowercase with underscores, \
with the qualifier Danbooru uses when the name is shared (`pixie_(megami_tensei)`, `tamamo_no_mae_(fate)`), most likely first; \
`copyright`: the Danbooru copyright tag of this character's source work (`touhou`, `persona_4`, `shin_megami_tensei`, `fate/grand_order`), empty if unknown. \
If the name is a generic word, a title, or a character original to this game, leave `tags`, `english` and `copyright` empty and give only `romaji`. \
Also return `work`: the Danbooru copyright tag of the work the whole game is based on (empty for an original game). \
Prefer empty fields over guesses. Output JSON only.";

impl DanbooruDict {
    pub fn file_path(dir: &Path) -> PathBuf {
        dir.join(DANBOORU_DICT_FILE_NAME)
    }

    /// A missing file is an empty dictionary; a broken one is an error so it is not overwritten.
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
        let text = serde_json::to_string(self).map_err(io::Error::other)?;
        crate::config::atomic_write_bytes(path, text.as_bytes())
    }

    /// The character tag chosen for `name` in `variant`: `Some("")` means "searched, none".
    pub fn mapping(&self, variant: &str, name: &str) -> Option<&str> {
        self.variants.get(variant)?.get(name).map(String::as_str)
    }

    pub fn set_mapping(&mut self, variant: &str, name: &str, tag: &str) {
        self.variants.entry(variant.to_owned()).or_default().insert(name.to_owned(), tag.trim().to_owned());
    }

    pub fn forget_mapping(&mut self, variant: &str, name: &str) {
        if let Some(names) = self.variants.get_mut(variant) {
            names.remove(name);
            if names.is_empty() {
                self.variants.remove(variant);
            }
        }
    }

    /// The cached appearance for the character mapped to `name`, if both exist.
    pub fn appearance_for(&self, variant: &str, name: &str) -> Option<&DanbooruAppearance> {
        let tag = self.mapping(variant, name).filter(|tag| !tag.is_empty())?;
        self.characters.get(tag)
    }
}

/// The candidate to pick automatically for `name` (bulk prefetch): a character whose Danbooru
/// other name is exactly `name`.
/// - When the work is known (`copyright`, from the LLM translation), a match from that work wins.
/// - Otherwise the match must be the most-drawn candidate overall (so `タマモ` does not settle on
///   an obscure character named exactly that), and clearly ahead of other exact matches (`ピクシー`
///   is both Clefable and the Megami Tensei pixie, so it stays for manual picking).
pub fn exact_candidate<'a>(name: &str, copyright: &str, candidates: &'a [DanbooruCandidate]) -> Option<&'a DanbooruCandidate> {
    let name = name.trim();
    let mut exact: Vec<&DanbooruCandidate> = candidates
        .iter()
        .filter(|c| c.post_count >= MIN_AUTO_POSTS)
        .filter(|c| c.matched_name.trim() == name || c.label.eq_ignore_ascii_case(name) || c.tag.eq_ignore_ascii_case(name))
        .collect();
    exact.sort_by_key(|c| std::cmp::Reverse(c.post_count));
    if let Some(found) = exact.iter().find(|c| qualifier_matches_copyright(tag_qualifier(&c.tag), copyright)) {
        return Some(found);
    }
    let top = candidates.iter().map(|c| c.post_count).max()?;
    let first = *exact.first()?;
    let clear_lead = exact.get(1).is_none_or(|second| first.post_count >= second.post_count.saturating_mul(EXACT_LEAD_RATIO));
    (first.post_count == top && clear_lead).then_some(first)
}

/// How many times more posts the top exact match needs over the next one to be picked without a work.
const EXACT_LEAD_RATIO: i64 = 5;

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(tag: &str, posts: i64) -> DanbooruCandidate {
        DanbooruCandidate { tag: tag.into(), label: tag_to_prompt(tag), post_count: posts, matched_name: String::new() }
    }

    #[test]
    fn translated_queries_pick_the_character_of_the_right_work() {
        let found = [cand("pixie_(megami_tensei)", 900), cand("pixie_(dragon_quest)", 300), cand("pixie_bob", 50)];
        assert_eq!(translated_candidate("pixie", false, true, "shin_megami_tensei", &found).map(|c| c.tag.as_str()),
            Some("pixie_(megami_tensei)"));
        assert_eq!(translated_candidate("pixie", false, false, "", &found), None, "same name in two works, work unknown");
        assert_eq!(translated_candidate("pixie_(dragon_quest)", true, false, "", &found).map(|c| c.tag.as_str()),
            Some("pixie_(dragon_quest)"), "the LLM named the exact tag");
        let found = [cand("kujikawa_rise", 3073)];
        assert_eq!(translated_candidate("Kujikawa Rise", false, true, "persona_4", &found).map(|c| c.tag.as_str()),
            Some("kujikawa_rise"));
        assert_eq!(translated_candidate("kujikawa_rise", false, false, "", &found), None, "original characters need an exact tag");
        let found = [cand("kujikawa_rise", 3073), cand("kujikawa_rise_(swimsuit)", 58), cand("kujikawa_rise_(epilogue)", 28)];
        assert_eq!(translated_candidate("kujikawa_rise", false, true, "persona_4", &found).map(|c| c.tag.as_str()),
            Some("kujikawa_rise"), "costume variants do not block the plain tag");
        let found = [cand("jack_frost_(megami_tensei)", 2000), cand("jack_frost_(rise_of_the_guardians)", 1500)];
        assert_eq!(translated_candidate("jack frost", false, true, "megami_tensei", &found).map(|c| c.tag.as_str()),
            Some("jack_frost_(megami_tensei)"));
        assert_eq!(translated_candidate("jack_frost", false, true, "persona_5", &found), None);
        let found = [cand("suzuki_ichirou", 40)];
        assert_eq!(translated_candidate("suzuki_ichirou", true, false, "megami_tensei", &found), None,
            "a guessed plain tag for a character the LLM did not tie to a work");
        assert_eq!(translated_candidate("suzuki_ichirou", true, true, "baseball", &found).map(|c| c.tag.as_str()), Some("suzuki_ichirou"));
        assert_eq!(translated_candidate("rare_one", true, true, "", &[cand("rare_one", 3)]), None, "too few posts");
    }

    #[test]
    fn translation_queries_are_normalized_and_deduplicated() {
        let t = DanbooruTranslation {
            romaji: "jakku_furosuto".into(), english: "Jack Frost".into(),
            tags: vec!["jack_frost_(megami_tensei)".into(), "jack_frost".into()], copyright: "megami_tensei".into(),
            ..Default::default()
        };
        assert_eq!(t.queries(), [
            ("jack_frost_(megami_tensei)".to_owned(), true), ("jack_frost".to_owned(), true), ("frost_jack".to_owned(), false),
            ("jakku_furosuto".to_owned(), false),
        ]);
        let t = DanbooruTranslation { romaji: "リリム".into(), english: "Rise Kujikawa".into(), ..Default::default() };
        assert_eq!(t.queries(), [("rise_kujikawa".to_owned(), false), ("kujikawa_rise".to_owned(), false)]);
        assert_eq!(kana_to_romaji("くじかわ りせ").as_deref(), Some("kujikawa_rise"));
        assert_eq!(kana_to_romaji("ルーミア").as_deref(), Some("rumia"));
        assert_eq!(kana_to_romaji("さいぎょうじ・ゆゆこ").as_deref(), Some("saigyouji_yuyuko"));
        assert_eq!(kana_to_romaji("まっちゃ").as_deref(), Some("matcha"));
        assert_eq!(kana_to_romaji("八雲藍"), None);
        assert_eq!(title_copyright("eraTW 4.920"), "touhou");
        assert_eq!(title_copyright("eraMegaten"), "megami_tensei");
        assert_eq!(title_copyright("eraNoOriginal"), "");
        assert_eq!(tag_core("a_(b)_(c)"), "a");
        assert_eq!(tag_qualifier("jack_frost_(megami_tensei)"), "megami_tensei");
    }

    #[test]
    fn keeps_look_tags_and_drops_states() {
        let related = [
            ("animal_ears", 0.95), ("fox_ears", 0.93), ("pink_hair", 0.90), ("breasts", 0.90), ("long_hair", 0.88),
            ("1girl", 0.85), ("looking_at_viewer", 0.6), ("fox_tail", 0.8), ("yellow_eyes", 0.7), ("blue_kimono", 0.5),
            ("smile", 0.5), ("closed_eyes", 0.4), ("hair_down", 0.3), ("detached_sleeves", 0.45), ("nipples", 0.3),
            ("no_headwear", 0.3), ("hair_bow", 0.2), ("bare_shoulders", 0.6), ("cat_ears", 0.35), ("blonde_hair", 0.3),
            ("short_hair", 0.3), ("cat_tail", 0.3), ("blue_eyes", 0.3), ("multiple_tails", 0.3),
        ];
        let tags: Vec<_> = select_appearance_tags(related).into_iter().map(|(t, _)| t).collect();
        assert_eq!(tags, [
            "animal_ears", "fox_ears", "pink_hair", "breasts", "long_hair", "fox_tail", "yellow_eyes", "bare_shoulders",
            "blue_kimono", "detached_sleeves", "nipples", "multiple_tails",
        ]);
    }

    #[test]
    fn appearance_accepts_adult_clothing_without_making_actions_permanent() {
        let tags = select_appearance_tags([
            ("see-through_dress", 0.8), ("lingerie", 0.7), ("black_panties", 0.6), ("topless", 0.5),
            ("holding_bra", 0.9), ("wet_shirt", 0.8), ("red_bikini", 0.1),
        ]);
        assert_eq!(tags.iter().map(|(tag, _)| tag.as_str()).collect::<Vec<_>>(),
            ["see-through_dress", "lingerie", "black_panties", "topless"]);
    }

    #[test]
    fn prompt_tags_start_with_the_character() {
        let appearance = DanbooruAppearance {
            tag: "tamamo_no_mae_(fate)".into(),
            post_count: 9288,
            tags: vec![("fox_ears".into(), 0.93), ("pink_hair".into(), 0.9)],
            fetched_at: 0,
        };
        assert_eq!(appearance.prompt_tags(), "tamamo no mae (fate), fox ears, pink hair");
    }

    #[test]
    fn exact_candidate_needs_a_full_name_match() {
        let c = |tag: &str, matched: &str, posts| DanbooruCandidate {
            tag: tag.into(), label: tag_to_prompt(tag), post_count: posts, matched_name: matched.into(),
        };
        let found = [c("tamamo_cross_(umamusume)", "タマモクロス(ウマ娘)", 4504), c("tamamo_cat_(fate)", "タマモキャット", 2812)];
        assert_eq!(exact_candidate("タマモ", "", &found), None);
        let found = [c("tamamo_cross_(umamusume)", "タマモクロス(ウマ娘)", 4504), c("tamamo_(alchemist)", "タマモ", 6)];
        assert_eq!(exact_candidate("タマモ", "", &found), None);
        let found = [c("yakumo_ran", "八雲藍", 23410), c("other", "八雲藍", 3)];
        assert_eq!(exact_candidate("八雲藍", "", &found).map(|c| c.tag.as_str()), Some("yakumo_ran"));
        let found = [c("chen", "橙", 21003)];
        assert_eq!(exact_candidate("橙", "", &found).map(|c| c.tag.as_str()), Some("chen"));
        let found = [c("clefable", "ピクシー", 565), c("pixie_(megami_tensei)", "ピクシー", 325)];
        assert_eq!(exact_candidate("ピクシー", "", &found), None, "two works share the name");
        assert_eq!(exact_candidate("ピクシー", "shin_megami_tensei", &found).map(|c| c.tag.as_str()), Some("pixie_(megami_tensei)"));
        let found = [c("tamamo_no_mae_(fate)", "玉藻の前", 9288), c("tamamo_no_mae_(mythology)", "玉藻の前", 37)];
        assert_eq!(exact_candidate("玉藻の前", "", &found).map(|c| c.tag.as_str()), Some("tamamo_no_mae_(fate)"));
    }

    #[test]
    fn dictionary_maps_names_per_variant_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("emuera-danbooru-{}", std::process::id()));
        let path = DanbooruDict::file_path(&dir);
        let mut dict = DanbooruDict::load(&path).unwrap();
        dict.characters.insert("yakumo_ran".into(), DanbooruAppearance {
            tag: "yakumo_ran".into(), post_count: 1, tags: vec![("blonde_hair".into(), 0.9)], fetched_at: 1,
        });
        dict.set_mapping("eraTW", "八雲藍", "yakumo_ran");
        dict.set_mapping("eraTW", "謎の人", "");
        assert_eq!(dict.appearance_for("eraTW", "八雲藍").unwrap().prompt_tags(), "yakumo ran, blonde hair");
        assert_eq!(dict.mapping("eraTW", "謎の人"), Some(""));
        assert!(dict.appearance_for("eraTW", "謎の人").is_none());
        assert!(dict.appearance_for("eraMegaten", "八雲藍").is_none());
        dict.save(&path).unwrap();
        assert_eq!(DanbooruDict::load(&path).unwrap(), dict);
        dict.forget_mapping("eraTW", "八雲藍");
        dict.forget_mapping("eraTW", "謎の人");
        assert!(dict.variants.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tag_core_strips_nested_qualifiers() {
        assert_eq!(tag_core("foo_(bar_(baz))"), "foo");
        assert_eq!(tag_qualifier("foo_(bar_(baz))"), "bar_(baz)");
        assert_eq!(tag_core("plain)"), "plain)");
        assert_eq!(tag_qualifier("plain"), "");
    }
}
