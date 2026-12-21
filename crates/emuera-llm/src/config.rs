//! Persistent configuration for OpenAI-compatible LLM endpoints.

use std::{collections::{BTreeMap, HashSet}, fmt, fs, io::{self, Write}, path::Path, sync::atomic::{AtomicU64, Ordering}};

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::client::LlmError;

pub const LLM_CONFIG_FILE_NAME: &str = "llm_config.json";
pub const MAX_SAVED_PRESETS: usize = 32;
pub const MAX_SAVED_PRESET_NAME_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    #[default]
    None,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemotePolicy {
    #[default]
    LocalOnly,
    ConfirmRemote,
    AllowRemote,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LlmProfileOverride {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub system_prompt: Option<String>,
}

impl fmt::Debug for LlmProfileOverride {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlmProfileOverride")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_deref().map(|key| if key.is_empty() { "" } else { "<redacted>" }))
            .field("model", &self.model)
            .field("reasoning_effort", &self.reasoning_effort)
            .field("temperature", &self.temperature)
            .field("max_tokens", &self.max_tokens)
            .field("timeout_secs", &self.timeout_secs)
            .field("system_prompt", &self.system_prompt)
            .finish()
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmSavedPreset {
    pub name: String,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_reasoning_effort")]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default = "default_temperature")]
    pub temperature: Option<f32>,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: Option<u32>,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub remote_policy: RemotePolicy,
    #[serde(default)]
    pub profiles: BTreeMap<String, LlmProfileOverride>,
}

impl fmt::Debug for LlmSavedPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlmSavedPreset")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &if self.api_key.is_empty() { "" } else { "<redacted>" })
            .field("model", &self.model)
            .field("reasoning_effort", &self.reasoning_effort)
            .field("temperature", &self.temperature)
            .field("max_tokens", &self.max_tokens)
            .field("timeout_secs", &self.timeout_secs)
            .field("system_prompt", &self.system_prompt)
            .field("remote_policy", &self.remote_policy)
            .field("profiles", &self.profiles)
            .finish()
    }
}

impl LlmSavedPreset {
    pub fn from_config(name: impl Into<String>, config: &LlmConfig) -> Self {
        Self {
            name: name.into(),
            base_url: config.base_url.clone(),
            api_key: config.api_key.clone(),
            model: config.model.clone(),
            reasoning_effort: config.reasoning_effort,
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            timeout_secs: config.timeout_secs,
            system_prompt: config.system_prompt.clone(),
            remote_policy: config.remote_policy,
            profiles: config.profiles.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        let trimmed = self.name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > MAX_SAVED_PRESET_NAME_CHARS {
            return Err(LlmError::InvalidConfig(
                "プリセット名は 1〜64 文字で指定してください".into(),
            ));
        }
        let tmp = LlmConfig {
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort,
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            timeout_secs: self.timeout_secs,
            system_prompt: self.system_prompt.clone(),
            remote_policy: self.remote_policy,
            profiles: self.profiles.clone(),
            ..LlmConfig::default()
        };
        tmp.validate_endpoint()?;
        for name in tmp.profiles.keys() {
            tmp.resolve_profile(Some(name)).validate_endpoint()?;
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_reasoning_effort")]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default = "default_temperature")]
    pub temperature: Option<f32>,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: Option<u32>,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub remote_policy: RemotePolicy,
    #[serde(default = "default_mask_sensitive")]
    pub mask_sensitive: bool,
    #[serde(default)]
    pub profiles: BTreeMap<String, LlmProfileOverride>,
    /// Target language of the GUI translation features (live subtitles / selection translate).
    #[serde(default = "default_translate_lang")]
    pub translate_lang: String,
    /// Send a tiny request when a game is loaded so the first AI feature does not wait for the
    /// local server to load the model (loopback endpoints only).
    #[serde(default)]
    pub warmup_on_load: bool,
    #[serde(default)]
    pub comfyui: crate::comfyui::ComfyUiConfig,
    #[serde(default)]
    pub saved_presets: Vec<LlmSavedPreset>,
}

fn default_mask_sensitive() -> bool { true }

fn default_translate_lang() -> String {
    "ja".to_owned()
}

/// Profile names that refer to the same override. The settings dialog saves `embedding` while
/// older builds (and hand-written configs) used `embeddings`.
const PROFILE_ALIASES: &[(&str, &str)] = &[("embedding", "embeddings"), ("embeddings", "embedding")];

fn default_base_url() -> String {
    "http://localhost:1234/v1".to_owned()
}

fn default_reasoning_effort() -> Option<ReasoningEffort> {
    Some(ReasoningEffort::None)
}

fn default_temperature() -> Option<f32> {
    Some(0.7)
}

fn default_max_tokens() -> Option<u32> {
    Some(512)
}

fn default_timeout_secs() -> u64 {
    60
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_base_url(),
            api_key: String::new(),
            model: String::new(),
            reasoning_effort: default_reasoning_effort(),
            temperature: default_temperature(),
            max_tokens: default_max_tokens(),
            timeout_secs: default_timeout_secs(),
            system_prompt: String::new(),
            remote_policy: RemotePolicy::default(),
            mask_sensitive: default_mask_sensitive(),
            profiles: BTreeMap::new(),
            translate_lang: default_translate_lang(),
            warmup_on_load: false,
            comfyui: crate::comfyui::ComfyUiConfig::default(),
            saved_presets: Vec::new(),
        }
    }
}

impl fmt::Debug for LlmConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlmConfig")
            .field("enabled", &self.enabled)
            .field("remote_policy", &self.remote_policy)
            .field("mask_sensitive", &self.mask_sensitive)
            .field("profiles", &self.profiles)
            .field("translate_lang", &self.translate_lang)
            .field("warmup_on_load", &self.warmup_on_load)
            .field("comfyui", &self.comfyui)
            .field("saved_presets", &self.saved_presets)
            .field("base_url", &self.base_url)
            .field("api_key", &if self.api_key.is_empty() { "" } else { "<redacted>" })
            .field("model", &self.model)
            .field("reasoning_effort", &self.reasoning_effort)
            .field("temperature", &self.temperature)
            .field("max_tokens", &self.max_tokens)
            .field("timeout_secs", &self.timeout_secs)
            .field("system_prompt", &self.system_prompt)
            .finish()
    }
}

pub(crate) fn normalize_http_url(raw: &str) -> Result<String, LlmError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(LlmError::InvalidConfig(
            "エンドポイントURLを指定してください".into(),
        ));
    }
    let Some((_, after_scheme)) = trimmed.split_once("://") else {
        return Err(LlmError::InvalidConfig(
            "エンドポイントURLには http:// または https:// で始まる有効なホストを指定してください"
                .into(),
        ));
    };
    if after_scheme.is_empty() || after_scheme.starts_with('/') {
        return Err(LlmError::InvalidConfig(
            "エンドポイントURLには http:// または https:// で始まる有効なホストを指定してください"
                .into(),
        ));
    }
    let url = Url::parse(trimmed)
        .map_err(|e| LlmError::InvalidConfig(format!("エンドポイントURLが不正です: {e}")))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.cannot_be_a_base()
        || !url.host_str().is_some_and(|h| !h.is_empty())
    {
        return Err(LlmError::InvalidConfig(
            "エンドポイントURLには http:// または https:// で始まる有効なホストを指定してください"
                .into(),
        ));
    }
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or_default();
    if !url.username().is_empty() || url.password().is_some() || authority.contains('@') {
        return Err(LlmError::InvalidConfig(
            "エンドポイントURLにユーザー名やパスワードを含めることはできません".into(),
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(LlmError::InvalidConfig(
            "エンドポイントURLにクエリ文字列やフラグメントを含めることはできません".into(),
        ));
    }
    Ok(trimmed.trim_end_matches('/').to_owned())
}

pub(crate) fn is_loopback_url(raw: &str) -> bool {
    let Ok(normalized) = normalize_http_url(raw) else {
        return false;
    };
    let Ok(url) = Url::parse(&normalized) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.eq_ignore_ascii_case("localhost") {
        return true;
    }
    bare.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

impl LlmConfig {
    /// Parses `base_url`, verifies `http` or `https` + host, and strips trailing slashes.
    pub fn normalized_base_url(&self) -> Result<String, LlmError> {
        normalize_http_url(&self.base_url)
    }

    /// Returns true if `base_url` points to a local loopback address (`localhost`, `127.x`, `::1`).
    pub fn is_loopback(&self) -> bool {
        is_loopback_url(&self.base_url)
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        self.validate_endpoint()?;
        for name in self.profiles.keys() {
            self.resolve_profile(Some(name)).validate_endpoint()?;
        }
        self.comfyui.validate()?;
        if self.saved_presets.len() > MAX_SAVED_PRESETS {
            return Err(LlmError::InvalidConfig(
                "保存済みプリセットは最大 32 件までです".into(),
            ));
        }
        let mut seen = HashSet::new();
        for preset in &self.saved_presets {
            preset.validate()?;
            let trimmed = preset.name.trim();
            if !seen.insert(trimmed.to_lowercase()) {
                return Err(LlmError::InvalidConfig(format!(
                    "同じ名前のプリセットが既に存在します: {trimmed}"
                )));
            }
        }
        Ok(())
    }

    /// Copies only the 10 LLM connection fields from the named saved preset, preserving
    /// `comfyui`, `saved_presets`, `enabled`, `mask_sensitive`, `translate_lang`, and `warmup_on_load`.
    pub fn apply_saved_preset(&mut self, name: &str) -> bool {
        let target = name.trim().to_lowercase();
        if target.is_empty() {
            return false;
        }
        let Some(preset) = self.saved_presets.iter().find(|p| p.name.trim().to_lowercase() == target) else {
            return false;
        };
        self.base_url = preset.base_url.clone();
        self.api_key = preset.api_key.clone();
        self.model = preset.model.clone();
        self.reasoning_effort = preset.reasoning_effort;
        self.temperature = preset.temperature;
        self.max_tokens = preset.max_tokens;
        self.timeout_secs = preset.timeout_secs;
        self.system_prompt = preset.system_prompt.clone();
        self.remote_policy = preset.remote_policy;
        self.profiles = preset.profiles.clone();
        true
    }

    /// The override for `name`, accepting the aliases in [`PROFILE_ALIASES`].
    pub fn profile_override(&self, name: &str) -> Option<&LlmProfileOverride> {
        self.profiles.get(name).or_else(|| {
            PROFILE_ALIASES.iter().find(|(from, _)| *from == name).and_then(|(_, to)| self.profiles.get(*to))
        })
    }

    pub fn resolve_profile(&self, profile: Option<&str>) -> Self {
        let mut resolved = self.clone();
        if let Some(overrides) = profile.and_then(|name| self.profile_override(name)) {
            if let Some(url) = overrides.base_url.as_ref().filter(|s| !s.trim().is_empty()) {
                let same_origin = Url::parse(self.base_url.trim()).ok().zip(Url::parse(url.trim()).ok())
                    .is_some_and(|(base, profile)| {
                        base.host().is_some() && base.scheme() == profile.scheme()
                            && base.host() == profile.host()
                            && base.port_or_known_default() == profile.port_or_known_default()
                    });
                if !same_origin {
                    resolved.api_key.clear();
                }
                resolved.base_url.clone_from(url);
            }
            if let Some(key) = overrides.api_key.as_ref().filter(|s| !s.trim().is_empty()) {
                resolved.api_key.clone_from(key);
            }
            if let Some(model) = overrides.model.as_ref().filter(|s| !s.trim().is_empty()) {
                resolved.model.clone_from(model);
            }
            if let Some(prompt) = &overrides.system_prompt {
                resolved.system_prompt.clone_from(prompt);
            }
            resolved.reasoning_effort = overrides.reasoning_effort.or(self.reasoning_effort);
            resolved.temperature = overrides.temperature.or(self.temperature);
            resolved.max_tokens = overrides.max_tokens.or(self.max_tokens);
            resolved.timeout_secs = overrides.timeout_secs.unwrap_or(self.timeout_secs);
        }
        resolved
    }

    fn validate_endpoint(&self) -> Result<(), LlmError> {
        self.normalized_base_url()?;
        if !(1..=600).contains(&self.timeout_secs) {
            return Err(LlmError::InvalidConfig(
                "タイムアウトは 1〜600 秒の範囲で指定してください".into(),
            ));
        }
        if let Some(temp) = self.temperature
            && (!temp.is_finite() || !(0.0..=2.0).contains(&temp))
        {
            return Err(LlmError::InvalidConfig(
                "temperature は 0.0〜2.0 の範囲で指定してください".into(),
            ));
        }
        if let Some(max_tok) = self.max_tokens
            && max_tok < 1
        {
            return Err(LlmError::InvalidConfig(
                "max_tokens は 1 以上で指定してください".into(),
            ));
        }
        Ok(())
    }
}

pub fn load_config(path: &Path) -> Result<LlmConfig, LlmError> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<LlmConfig>(&bytes)
            .map_err(|e| LlmError::Parse(format!("LLM設定の読み込みに失敗しました: {e}"))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(LlmConfig::default()),
        Err(e) => Err(LlmError::Io(format!("LLM設定の読み込みに失敗しました: {e}"))),
    }
}

pub(crate) fn atomic_write_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let (temp, mut file) = loop {
        let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(".emuera-llm-{}-{nonce}.tmp", std::process::id()));
        match fs::OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let written = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn save_config(path: &Path, config: &LlmConfig) -> Result<(), LlmError> {
    config.validate()?;
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir)
            .map_err(|e| LlmError::Io(format!("設定フォルダの作成に失敗しました: {e}")))?;
    }
    let json = serde_json::to_vec_pretty(config)
        .map_err(|e| LlmError::Parse(format!("LLM設定の保存に失敗しました: {e}")))?;
    atomic_write_bytes(path, &json)
        .map_err(|e| LlmError::Io(format!("LLM設定の書き込みに失敗しました: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_partial_json_deserialize() {
        let partial: LlmConfig = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert!(partial.enabled);
        assert_eq!(partial.base_url, "http://localhost:1234/v1");
        assert_eq!(partial.reasoning_effort, Some(ReasoningEffort::None));
        assert_eq!(partial.timeout_secs, 60);
        assert_eq!(partial.max_tokens, Some(512));
    }

    #[test]
    fn url_normalization_and_loopback_detection() {
        let cfg = LlmConfig {
            base_url: "  http://localhost:1234/v1/// ".into(),
            ..LlmConfig::default()
        };
        assert_eq!(cfg.normalized_base_url().unwrap(), "http://localhost:1234/v1");
        assert!(cfg.is_loopback());

        let ipv4 = LlmConfig {
            base_url: "http://127.0.0.1:8080/v1".into(),
            ..LlmConfig::default()
        };
        assert!(ipv4.is_loopback());

        let ipv6 = LlmConfig {
            base_url: "http://[::1]:1234/v1".into(),
            ..LlmConfig::default()
        };
        assert!(ipv6.is_loopback());

        let remote = LlmConfig {
            base_url: "https://api.openai.com/v1".into(),
            ..LlmConfig::default()
        };
        assert!(!remote.is_loopback());
        assert!(!LlmConfig { base_url: "http://x.localhost:1234/v1".into(), ..cfg }.is_loopback());

        for bad in ["", "ftp://localhost:1234/v1", "localhost:1234", "http:///v1"] {
            let invalid = LlmConfig {
                base_url: bad.into(),
                ..LlmConfig::default()
            };
            assert!(invalid.normalized_base_url().is_err(), "{bad}");
        }
    }

    #[test]
    fn profile_keys_are_scoped_to_origin() {
        let mut config = LlmConfig {
            base_url: "https://EXAMPLE.com/v1".into(), api_key: "base-key".into(),
            ..LlmConfig::default()
        };
        for (endpoint, key, expected) in [
            ("https://other.example/v1", None, ""),
            ("https://example.com:444/v1", Some(" "), ""),
            ("http://example.com/v1", None, ""),
            ("not a URL", None, ""),
            ("https://other.example/v1", Some("profile-key"), "profile-key"),
            ("https://example.com:443/v2", None, "base-key"),
        ] {
            config.profiles.insert("test".into(), LlmProfileOverride {
                base_url: Some(endpoint.into()), api_key: key.map(str::to_owned),
                ..LlmProfileOverride::default()
            });
            assert_eq!(config.resolve_profile(Some("test")).api_key, expected, "{endpoint}");
        }
    }

    #[test]
    fn debug_redacts_api_key_and_validates_bounds() {
        let cfg = LlmConfig {
            api_key: "sk-secret-value-123".into(),
            ..LlmConfig::default()
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("sk-secret-value-123"));
        assert!(dbg.contains("<redacted>"));

        let bad_temp = LlmConfig {
            temperature: Some(2.5),
            ..LlmConfig::default()
        };
        assert!(bad_temp.validate().is_err());

        let bad_timeout = LlmConfig {
            timeout_secs: 0,
            ..LlmConfig::default()
        };
        assert!(bad_timeout.validate().is_err());

        let bad_tokens = LlmConfig {
            max_tokens: Some(0),
            ..LlmConfig::default()
        };
        assert!(bad_tokens.validate().is_err());
    }

    #[test]
    fn save_and_load_roundtrip_and_missing_returns_default() {
        let dir = std::env::temp_dir().join(format!("emuera-llm-cfg-{}", std::process::id()));
        let file = dir.join(LLM_CONFIG_FILE_NAME);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(load_config(&file).unwrap(), LlmConfig::default());

        let cfg = LlmConfig {
            enabled: true,
            base_url: "http://127.0.0.1:1234/v1".into(),
            api_key: "local-token".into(),
            model: "gemma4-12b".into(),
            reasoning_effort: Some(ReasoningEffort::Low),
            temperature: Some(0.5),
            max_tokens: Some(256),
            timeout_secs: 30,
            system_prompt: "test prompt".into(),
            ..LlmConfig::default()
        };
        save_config(&file, &cfg).unwrap();
        assert_eq!(load_config(&file).unwrap(), cfg);
        let updated = LlmConfig { model: "更新".into(), ..cfg };
        save_config(&file, &updated).unwrap();
        assert_eq!(load_config(&file).unwrap(), updated);
        assert!(save_config(&dir, &updated).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn endpoint_urls_reject_credentials_queries_and_fragments() {
        assert_eq!(normalize_http_url("http://localhost:1234/v1/").unwrap(), "http://localhost:1234/v1");
        for bad in ["http://u:p@host/v1", "http://@host/v1", "http://host/v1?key=x", "http://host/v1#x"] {
            assert!(normalize_http_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saved_presets_default_empty_apply_without_touching_comfyui_and_redact_debug() {
        let legacy: LlmConfig = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert!(legacy.saved_presets.is_empty());

        let mut profiles = BTreeMap::new();
        profiles.insert("translate".into(), LlmProfileOverride {
            base_url: Some("https://other.example/v1".into()),
            api_key: Some("sk-profile-secret-999".into()),
            model: Some("translator".into()),
            ..LlmProfileOverride::default()
        });
        let source = LlmConfig {
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-preset-secret-123".into(),
            model: "gpt-test".into(),
            reasoning_effort: Some(ReasoningEffort::High),
            temperature: Some(0.3),
            max_tokens: Some(1024),
            timeout_secs: 90,
            system_prompt: "preset system".into(),
            remote_policy: RemotePolicy::ConfirmRemote,
            profiles,
            ..LlmConfig::default()
        };
        let preset = LlmSavedPreset::from_config("クラウド", &source);
        let mut cfg = LlmConfig {
            enabled: true,
            mask_sensitive: false,
            translate_lang: "en".into(),
            warmup_on_load: true,
            saved_presets: vec![preset],
            ..LlmConfig::default()
        };
        cfg.comfyui.enabled = true;
        cfg.comfyui.checkpoint = "my_model.safetensors".into();
        let saved_comfy = cfg.comfyui.clone();
        cfg.validate().unwrap();

        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("sk-preset-secret-123"));
        assert!(!dbg.contains("sk-profile-secret-999"));
        assert!(dbg.contains("<redacted>"));

        assert!(cfg.apply_saved_preset("  クラウド  "));
        assert_eq!(cfg.base_url, "https://api.openai.com/v1");
        assert_eq!(cfg.api_key, "sk-preset-secret-123");
        assert_eq!(cfg.model, "gpt-test");
        assert_eq!(cfg.reasoning_effort, Some(ReasoningEffort::High));
        assert_eq!(cfg.temperature, Some(0.3));
        assert_eq!(cfg.max_tokens, Some(1024));
        assert_eq!(cfg.timeout_secs, 90);
        assert_eq!(cfg.system_prompt, "preset system");
        assert_eq!(cfg.remote_policy, RemotePolicy::ConfirmRemote);
        assert_eq!(cfg.profiles, source.profiles);
        assert_eq!(cfg.comfyui, saved_comfy);
        assert!(cfg.enabled);
        assert!(!cfg.mask_sensitive);
        assert_eq!(cfg.translate_lang, "en");
        assert!(cfg.warmup_on_load);
        assert_eq!(cfg.saved_presets.len(), 1);
        assert!(!cfg.apply_saved_preset("missing"));
        assert!(!cfg.apply_saved_preset("   "));
    }

    #[test]
    fn saved_presets_validation_enforces_name_count_uniqueness_and_endpoints() {
        let base = LlmConfig::default();

        // Blank name
        let mut cfg = LlmConfig { saved_presets: vec![LlmSavedPreset::from_config("   ", &base)], ..LlmConfig::default() };
        assert!(cfg.validate().unwrap_err().to_string().contains("1〜64 文字"));

        // 64 multi-byte Japanese characters accepted; 65 rejected
        let name_64 = "あ".repeat(64);
        cfg.saved_presets = vec![LlmSavedPreset::from_config(&name_64, &base)];
        assert!(cfg.validate().is_ok());
        let name_65 = "あ".repeat(65);
        cfg.saved_presets = vec![LlmSavedPreset::from_config(&name_65, &base)];
        assert!(cfg.validate().is_err());

        // Duplicate name (case- and whitespace-insensitive)
        cfg.saved_presets = vec![
            LlmSavedPreset::from_config("Local", &base),
            LlmSavedPreset::from_config("  local  ", &base),
        ];
        let dup_err = cfg.validate().unwrap_err().to_string();
        assert!(dup_err.contains("同じ名前のプリセットが既に存在します"), "{dup_err}");

        // Over MAX_SAVED_PRESETS (33)
        cfg.saved_presets = (0..=MAX_SAVED_PRESETS)
            .map(|i| LlmSavedPreset::from_config(format!("p{i}"), &base))
            .collect();
        let count_err = cfg.validate().unwrap_err().to_string();
        assert!(count_err.contains("最大 32 件まで"), "{count_err}");

        // Invalid preset endpoint URL and timeout
        let mut bad_url = LlmSavedPreset::from_config("bad-url", &base);
        bad_url.base_url = "ftp://localhost/v1".into();
        cfg.saved_presets = vec![bad_url];
        assert!(cfg.validate().is_err());

        let mut bad_timeout = LlmSavedPreset::from_config("bad-timeout", &base);
        bad_timeout.timeout_secs = 0;
        cfg.saved_presets = vec![bad_timeout];
        assert!(cfg.validate().is_err());

        // Invalid profile override endpoint URL inside saved preset
        let mut bad_profile = LlmSavedPreset::from_config("bad-profile", &base);
        bad_profile.profiles.insert("translate".into(), LlmProfileOverride {
            base_url: Some("http://u:p@example.com/v1".into()),
            ..LlmProfileOverride::default()
        });
        cfg.saved_presets = vec![bad_profile];
        assert!(cfg.validate().is_err());
    }
}
