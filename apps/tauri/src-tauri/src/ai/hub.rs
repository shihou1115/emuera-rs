use super::*;

/// Human-readable name for a `translate_lang` code (unknown values are passed through).
pub fn language_name(code: &str) -> &str {
    match code.trim().to_ascii_lowercase().as_str() {
        "" | "ja" | "ja-jp" => "Japanese",
        "en" | "en-us" | "en-gb" => "English",
        "zh" | "zh-cn" | "zh-hans" => "Simplified Chinese",
        "zh-tw" | "zh-hant" => "Traditional Chinese",
        "ko" | "ko-kr" => "Korean",
        _ => code.trim(),
    }
}

/// Whether a subtitle line has anything to translate (letters of any script). Frames, rules,
/// numbers and symbols are left out of the request.
pub fn needs_translation(line: &str) -> bool {
    line.chars().any(char::is_alphabetic)
}

pub(super) const SUBTITLE_MEMORY: usize = 4096;

/// Lines the live subtitles already translated. Era games redraw the same screen over and over
/// (a dungeon step reprints ~40 lines), so only lines not seen before are sent.
#[derive(Default)]
pub struct SubtitleMemory {
    pub(super) lang: String,
    pub(super) seen: HashSet<String>,
    pub(super) order: VecDeque<String>,
}

impl SubtitleMemory {
    /// The lines of `text` worth translating that were not translated before into `lang`.
    pub fn fresh_lines<'t>(&mut self, lang: &str, text: &'t str) -> Vec<&'t str> {
        if self.lang != lang {
            *self = Self { lang: lang.to_owned(), ..Self::default() };
        }
        let mut fresh: Vec<&str> = Vec::new();
        for line in text.lines() {
            let key = line.trim();
            if needs_translation(key) && !self.seen.contains(key) && !fresh.iter().any(|l| l.trim() == key) {
                fresh.push(line);
            }
        }
        fresh
    }

    pub fn remember(&mut self, lang: &str, lines: &[&str]) {
        if self.lang != lang {
            return;
        }
        for line in lines {
            let key = line.trim().to_owned();
            if self.seen.insert(key.clone()) {
                self.order.push_back(key);
                if self.order.len() > SUBTITLE_MEMORY
                    && let Some(old) = self.order.pop_front()
                {
                    self.seen.remove(&old);
                }
            }
        }
    }
}

impl<T> AiCallOutcome<T> {
    pub fn empty(epoch: u64) -> Self {
        Self { ok: false, data: None, needs_confirmation: None, blocked_remote: false,
            cancelled: false, fallback_used: None, epoch, error: None, warnings: Vec::new(), error_detail: None,
            circuit_paused: false }
    }

    pub fn success(epoch: u64, data: T) -> Self {
        Self { ok: true, data: Some(data), ..Self::empty(epoch) }
    }

    pub fn map<U>(self, map: impl FnOnce(T) -> U) -> AiCallOutcome<U> {
        AiCallOutcome { ok: self.ok, data: self.data.map(map), needs_confirmation: self.needs_confirmation,
            blocked_remote: self.blocked_remote, cancelled: self.cancelled, fallback_used: self.fallback_used,
            epoch: self.epoch, error: self.error, warnings: self.warnings, error_detail: self.error_detail,
            circuit_paused: self.circuit_paused }
    }

    pub fn fail(mut self, error: impl Into<String>) -> Self {
        self.ok = false;
        self.data = None;
        self.error = Some(error.into());
        self
    }
}

#[derive(Default)]
pub struct AiHub {
    pub(super) scheduler: LlmScheduler,
    pub(super) registry: RequestRegistry,
    pub(super) active: Mutex<HashSet<String>>,
    pub(super) traces: Mutex<VecDeque<LlmTraceEntry>>,
    pub(super) confirmations: Mutex<VecDeque<PendingConfirmation>>,
    pub(super) confirmation_hasher: RandomState,
    pub(crate) bookmarks: Mutex<()>,
    pub(crate) glossary: Mutex<()>,
    /// MASTER の名前 (`mask_sensitive` で伏せる)。AI 機能のコマンドごとに更新する。
    pub(super) player_names: Mutex<Vec<String>>,
    pub(crate) subtitles: Mutex<SubtitleMemory>,
    pub(super) comfy_images: Mutex<ComfyImageStore>,
    pub(crate) cpu_image: crate::cpu_image::SharedCpuImageEngine,
    pub(super) comfy_temp_dirs: Mutex<(Option<PathBuf>, Option<PathBuf>)>,
    /// `<app data>/comfy_appearance`: per-variant character appearance tags.
    pub(super) appearance_dir: Mutex<Option<PathBuf>>,
    /// Serialises read-modify-write of per-variant character appearance books.
    pub(super) appearance_lock: Mutex<()>,
    /// Serialises read-modify-write of the Danbooru dictionary.
    pub(super) danbooru_lock: Mutex<()>,
    /// Cancel flag of the running bulk Danbooru prefetch, if one runs.
    pub(super) danbooru_prefetch: Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
    pub(super) circuit: Mutex<CircuitState>,
    /// Recent `.llm_mem.json` warnings taken from the game process (newest last).
    pub(super) runtime_warnings: Mutex<VecDeque<UiMessage>>,
}

/// Proof that the user confirmed a combined auto-prompt + ComfyUI run
/// ([`AiHub::authorize_auto_comfyui`]). It is passed explicitly down that run's own call chain
/// only — never stored in shared state — so another request reusing the same
/// `(request_id, epoch)` cannot ride on the approval. The private field keeps it from being
/// constructed outside this module.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BundledAutoApproval(pub(super) ());

#[derive(Default)]
pub(super) struct CircuitState {
    pub(super) status: LlmCircuitStatus,
    pub(super) generation: u64,
}

pub(super) const MAX_TRACES: usize = 50;
pub(super) const MAX_RUNTIME_WARNINGS: usize = 50;
/// Token budget of the context sent with an AI feature request.
pub(super) const CONTEXT_TOKENS: usize = 4096;

/// Placeholder sent instead of the player's name when `mask_sensitive` is on.
pub const PLAYER_PLACEHOLDER: &str = "<player>";

/// Generic words some games use as the default player name; masking them would garble prompts.
pub(super) const COMMON_PLAYER_WORDS: &[&str] = &["あなた", "貴方", "貴女", "主人", "主人公", "プレイヤー", "player", "you"];

/// Replaces the player's names in `text` (longest first). Names shorter than 2 characters and
/// generic words such as "あなた" are left alone.
pub(crate) fn mask_player_names(text: &str, names: &[String]) -> String {
    let mut names: Vec<&str> = names.iter().map(String::as_str)
        .filter(|name| name.chars().count() >= 2 && !COMMON_PLAYER_WORDS.iter().any(|w| w.eq_ignore_ascii_case(name)))
        .collect();
    if names.is_empty() {
        return text.to_owned();
    }
    names.sort_unstable_by_key(|name| std::cmp::Reverse(name.len()));
    names.dedup();
    let mut out = text.to_owned();
    for name in names {
        out = out.replace(name, PLAYER_PLACEHOLDER);
    }
    out
}

pub(crate) struct RegisteredRequest<'a> {
    pub(super) hub: &'a AiHub,
    pub(super) id: &'a str,
    pub(super) token: CancelToken,
}

impl Drop for RegisteredRequest<'_> {
    fn drop(&mut self) {
        let mut active = self.hub.active.lock().unwrap_or_else(|e| e.into_inner());
        self.hub.registry.remove_token(self.id, &self.token);
        active.remove(self.id);
    }
}

pub(super) const CONFIRMATION_TTL: Duration = Duration::from_secs(120);
pub(super) const MAX_CONFIRMATIONS: usize = 64;
pub(super) const DUPLICATE_REQUEST: &str = "Request ID is already active";

pub(super) struct PendingConfirmation {
    pub(super) token: String,
    pub(super) expires: Instant,
    pub(super) binding: u64,
}

#[derive(Clone, Copy, Default)]
pub struct RemoteApproval<'a> {
    pub allow_remote: bool,
    pub confirm_token: Option<&'a str>,
}

pub(crate) enum RemoteSendDenied {
    Blocked,
    Confirmation(RemoteConfirmationPrompt),
    Error(String),
}

impl RemoteSendDenied {
    pub(crate) fn into_outcome<T>(self, epoch: u64) -> AiCallOutcome<T> {
        let mut outcome = AiCallOutcome::empty(epoch);
        match self {
            Self::Blocked => outcome.blocked_remote = true,
            Self::Confirmation(prompt) => outcome.needs_confirmation = Some(prompt),
            Self::Error(error) => return outcome.fail(error),
        }
        outcome
    }
}

#[derive(Clone, Copy)]
pub struct AiRequest<'a> {
    pub priority: LlmPriority,
    pub preemptible: bool,
    pub config: &'a LlmConfig,
    pub id: &'a str,
    pub feature: &'static str,
    pub epoch: u64,
    pub allow_remote: bool,
    pub confirm_token: Option<&'a str>,
    pub context: &'a str,
    pub redact: &'a [&'a str],
}

pub(super) struct Inference<T> {
    pub(super) data: T,
    pub(super) model: String,
    pub(super) raw: String,
    pub(super) validated: String,
    pub(super) fallback_reason: Option<String>,
    pub(super) warnings: Vec<LlmWarning>,
    pub(super) usage: Option<emuera_llm::ChatUsage>,
}

/// A failed inference together with the warnings raised before it failed (for example a
/// `response_format` fallback whose retried call failed too), so traces and outcomes keep them.
pub(super) struct InferError {
    pub(super) error: LlmError,
    pub(super) warnings: Vec<LlmWarning>,
}

impl InferError {
    pub(super) fn with_warnings(error: LlmError, warnings: Vec<LlmWarning>) -> Self {
        Self { error, warnings }
    }
}

impl From<LlmError> for InferError {
    fn from(error: LlmError) -> Self {
        Self { error, warnings: Vec::new() }
    }
}

/// Masks secrets in a structured error detail (parameters and fallback text).
pub(super) fn redact_detail(mut detail: UiErrorDetail, secrets: &[&str]) -> UiErrorDetail {
    detail.message = redact_message(detail.message, secrets);
    detail
}

pub(super) fn redact_message(mut message: UiMessage, secrets: &[&str]) -> UiMessage {
    for param in &mut message.params {
        *param = redact_prompt(param, secrets);
    }
    message.fallback_ja = redact_prompt(&message.fallback_ja, secrets);
    message
}

// Use the operating system's CSPRNG for IPC confirmation capabilities.
pub(super) fn new_confirmation_token() -> std::io::Result<String> {
    let mut random = [0u8; 16];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(algorithm: *mut std::ffi::c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
        }
        // A null algorithm handle with flag 2 selects the system-preferred RNG.
        let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), random.as_mut_ptr(), 16, 2) };
        if status < 0 {
            return Err(std::io::Error::other("System RNG failed"));
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    }
    Ok(format!("{:032x}", u128::from_ne_bytes(random)))
}

