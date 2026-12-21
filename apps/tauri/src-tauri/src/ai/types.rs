use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteConfirmationPrompt {
    pub endpoint: String,
    pub preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiCallOutcome<T> {
    pub ok: bool,
    pub data: Option<T>,
    pub needs_confirmation: Option<RemoteConfirmationPrompt>,
    pub blocked_remote: bool,
    pub cancelled: bool,
    pub fallback_used: Option<String>,
    pub epoch: u64,
    pub error: Option<String>,
    /// Non-fatal conditions to show as badges (JSON fallback, truncation, retries, …).
    #[serde(default)]
    pub warnings: Vec<UiMessage>,
    /// Structured cause and 1-click recovery hint when `error` is set.
    #[serde(default)]
    pub error_detail: Option<UiErrorDetail>,
    /// True when background requests are paused by the consecutive-failure circuit breaker.
    #[serde(default)]
    pub circuit_paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmStreamEvent {
    pub request_id: String,
    pub feature: String,
    pub delta_content: String,
    pub delta_reasoning: Option<String>,
    pub done: bool,
    pub epoch: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmTraceEntry {
    pub request_id: String,
    pub feature: String,
    pub profile: Option<String>,
    pub model: String,
    pub is_remote: bool,
    pub prompt_summary: String,
    pub raw_snippet: String,
    pub validated_snippet: String,
    pub elapsed_ms: u64,
    pub fallback_reason: Option<String>,
    pub epoch: u64,
    pub error: Option<String>,
    #[serde(default)]
    pub warnings: Vec<UiMessage>,
    #[serde(default)]
    pub error_detail: Option<UiErrorDetail>,
    #[serde(default)]
    pub prompt_tokens: Option<u32>,
    #[serde(default)]
    pub completion_tokens: Option<u32>,
    #[serde(default)]
    pub tokens_per_sec: Option<f32>,
}

/// State of the consecutive-failure circuit breaker for background LLM requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmCircuitStatus {
    pub consecutive_failures: u32,
    pub threshold: u32,
    pub paused: bool,
    /// The failure that opened (or last advanced) the breaker.
    pub last_error: Option<UiErrorDetail>,
}

/// Consecutive transient/offline failures that pause background live subtitles.
pub const CIRCUIT_FAILURE_THRESHOLD: u32 = 3;

/// Whether a failure of this kind means the endpoint is unreachable or overloaded.
pub fn counts_toward_circuit(kind: LlmErrorKind) -> bool {
    matches!(kind, LlmErrorKind::Timeout | LlmErrorKind::ConnectionRefused | LlmErrorKind::RateLimited
        | LlmErrorKind::ServerError | LlmErrorKind::Http)
}

pub(super) fn update_circuit_status(status: &mut LlmCircuitStatus, result: Result<(), &UiErrorDetail>) {
    status.threshold = CIRCUIT_FAILURE_THRESHOLD;
    match result {
        Ok(()) => {
            status.consecutive_failures = 0;
            status.paused = false;
            status.last_error = None;
        }
        Err(detail) if counts_toward_circuit(detail.kind) => {
            status.consecutive_failures = status.consecutive_failures.saturating_add(1);
            status.last_error = Some(detail.clone());
            if status.consecutive_failures >= CIRCUIT_FAILURE_THRESHOLD {
                status.paused = true;
            }
        }
        Err(_) => {}
    }
}

/// Grouped LLM warnings for the debug window.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WarningSummary {
    pub total: usize,
    pub groups: Vec<WarningGroup>,
}

/// Where the fix for a diagnostic belongs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixLocation {
    #[default]
    Script,
    Config,
    /// An emuera-rs incompatibility: the game script may be correct (never comes with edits).
    Engine,
    Ignorable,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    #[default]
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticExplanation {
    pub summary: String,
    pub root_cause: String,
    /// Derived from `edits` (as a zero-context diff) when there are edits.
    #[serde(default)]
    pub patch_snippet: String,
    pub cautions: Vec<String>,
    #[serde(default, deserialize_with = "lenient_enum")]
    pub fix_location: FixLocation,
    #[serde(default, deserialize_with = "lenient_enum")]
    pub confidence: Confidence,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub edits: Vec<PatchEdit>,
    /// `edits` checked against the files by the backend after inference (not part of the schema).
    #[serde(default)]
    pub verified_edits: Vec<VerifiedEdit>,
    /// Unified diff of the matched / relocated `verified_edits` (filled with them).
    #[serde(default)]
    pub unified_diff: String,
}

impl DiagnosticExplanation {
    /// Enforces the answer's rules after parsing: no edits for engine / ignorable answers, and
    /// `patch_snippet` derived from the edits when there are some.
    pub fn normalize(&mut self) {
        if matches!(self.fix_location, FixLocation::Engine | FixLocation::Ignorable) {
            self.edits.clear();
        }
        self.edits.retain(|edit| !edit.file.trim().is_empty() && !edit.original.trim().is_empty());
        if !self.edits.is_empty() {
            self.patch_snippet = edits_snippet(&self.edits);
        }
        // Filled by the backend only.
        self.verified_edits.clear();
        self.unified_diff.clear();
    }
}

/// A snake_case enum that falls back to its default when missing, `null`, unknown or differently cased
/// (models in JSON-mode fallback are not bound by the schema).
pub(super) fn lenient_enum<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::de::DeserializeOwned,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) =>
            serde_json::from_value(serde_json::Value::String(text.trim().to_ascii_lowercase())).unwrap_or_default(),
        _ => T::default(),
    })
}

/// A list whose malformed entries (or a non-list value) are dropped instead of failing the answer.
pub(super) fn lenient_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Array(items)) => items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect(),
        _ => Vec::new(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextAiResult {
    pub text: String,
    pub reasoning: Option<String>,
    pub model: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationResult {
    pub source_text: String,
    pub translated_text: String,
    pub total_lines: usize,
    pub model: String,
    pub elapsed_ms: u64,
    /// Live subtitles: every new line was already translated (or needs no translation), so
    /// nothing was sent and the previous subtitle stays.
    #[serde(default)]
    pub unchanged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenePromptResult {
    pub prompt: String,
    pub negative: String,
    pub summary_ja: String,
    pub model: String,
    pub elapsed_ms: u64,
    /// The prompt style used (`tags` / `mixed` / `natural`).
    #[serde(default)]
    pub prompt_style: String,
}

/// A character the 挿絵 tab can give fixed appearance tags to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneCharacterAppearance {
    pub name: String,
    pub callname: String,
    pub role: String,
    /// Tags from the game's own CSTR (画像タグ etc.); used when `user_tags` is empty.
    pub game_tags: String,
    /// Tags the player saved for this variant.
    pub user_tags: String,
    /// The Danbooru character tag chosen for this name: `None` not looked up, `Some("")` no match.
    #[serde(default)]
    pub danbooru_tag: Option<String>,
    /// Appearance tags from the local Danbooru dictionary; used when `user_tags` is empty.
    #[serde(default)]
    pub danbooru_tags: String,
}

/// Result of one LLM name-translation batch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DanbooruTranslateResult {
    /// The names of this batch with their translations, in request order.
    pub translated: Vec<DanbooruNameTranslation>,
    /// Names still waiting for translation (bulk mode); call again until 0.
    pub remaining: usize,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DanbooruNameTranslation {
    pub name: String,
    pub translation: emuera_llm::DanbooruTranslation,
    /// Search queries derived from the translation, most specific first.
    pub queries: Vec<String>,
}

/// Result of picking a Danbooru character for a game name.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DanbooruPick {
    pub name: String,
    pub tag: String,
    pub post_count: i64,
    /// `character tag, appearance tags…` ready for a prompt.
    pub tags: String,
    /// True when the appearance came from the local dictionary (no request was made).
    pub cached: bool,
}

/// Progress of the bulk Danbooru prefetch (`danbooru-progress` event).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DanbooruPrefetchProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub resolved: usize,
    pub skipped: usize,
    pub unresolved: usize,
    pub errors: usize,
    pub finished: bool,
    pub cancelled: bool,
    #[serde(default)]
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneCharactersResult {
    pub variant: String,
    /// The prompt style the next scene prompt will use (`tags` / `mixed` / `natural`).
    pub prompt_style: String,
    pub prompt_style_label: String,
    pub characters: Vec<SceneCharacterAppearance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppearanceDraft {
    pub tags: String,
    pub note_ja: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComfyImageResult {
    pub id: String,
    pub asset_path: String,
    pub mime_type: String,
    pub prompt: String,
    pub negative: String,
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    pub elapsed_ms: u64,
    pub summary_ja: Option<String>,
    pub created_at: u64,
    #[serde(default)]
    pub saved_path: Option<String>,
}

