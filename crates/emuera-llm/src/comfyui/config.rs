//! Async HTTP client, workflow builder, and configuration for ComfyUI.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{presets::*, workflow::parse_workflow_template_json};
use crate::{
    LlmError, RemotePolicy, SendDecision,
    config::{is_loopback_url, normalize_http_url},
    policy::evaluate_send_policy_for,
};
pub const MAX_COMFY_IMAGE_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn default_comfy_base_url() -> String {
    "http://127.0.0.1:8188".to_owned()
}

pub(super) fn default_comfy_timeout_secs() -> u64 {
    180
}

pub(super) fn default_comfy_negative() -> String {
    "lowres, bad anatomy, bad hands, text, error, watermark, blurry".to_owned()
}

pub(super) fn default_comfy_prompt_style() -> String {
    "auto".to_owned()
}

pub(super) fn default_comfy_width() -> u32 {
    768
}

pub(super) fn default_comfy_height() -> u32 {
    1024
}

pub(super) fn default_comfy_steps() -> u32 {
    20
}

pub(super) fn default_comfy_cfg() -> f32 {
    7.0
}

pub(super) fn default_comfy_unet_weight_dtype() -> String {
    "default".to_owned()
}

pub(super) fn default_comfy_sampler() -> String {
    "euler".to_owned()
}

pub(super) fn default_comfy_scheduler() -> String {
    "normal".to_owned()
}

pub(super) const VALID_UNET_WEIGHT_DTYPES: &[&str] = &["default", "fp8_e4m3fn", "fp8_e4m3fn_fast", "fp8_e5m2"];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ComfyUiConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_comfy_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_comfy_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub workflow_json: String,
    #[serde(default)]
    pub loader_mode: ComfyLoaderMode,
    #[serde(default)]
    pub checkpoint: String,
    #[serde(default)]
    pub unet_name: String,
    #[serde(default = "default_comfy_unet_weight_dtype")]
    pub unet_weight_dtype: String,
    #[serde(default)]
    pub clip_name: String,
    #[serde(default)]
    pub clip_name2: String,
    #[serde(default)]
    pub clip_type: String,
    #[serde(default)]
    pub vae_name: String,
    #[serde(default)]
    pub latent_type: ComfyLatentType,
    #[serde(default = "default_comfy_sampler")]
    pub sampler_name: String,
    #[serde(default = "default_comfy_scheduler")]
    pub scheduler: String,
    #[serde(default = "default_comfy_negative")]
    pub default_negative: String,
    #[serde(default)]
    pub style_prefix: String,
    /// How the scene prompt is written: `auto` (from the model family), `tags`, `mixed`, `natural`.
    #[serde(default = "default_comfy_prompt_style")]
    pub prompt_style: String,
    #[serde(default = "default_comfy_width")]
    pub width: u32,
    #[serde(default = "default_comfy_height")]
    pub height: u32,
    #[serde(default = "default_comfy_steps")]
    pub steps: u32,
    #[serde(default = "default_comfy_cfg")]
    pub cfg: f32,
    #[serde(default)]
    pub free_vram_after: bool,
    #[serde(default)]
    pub remote_policy: RemotePolicy,
}

impl Default for ComfyUiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_comfy_base_url(),
            api_key: String::new(),
            timeout_secs: default_comfy_timeout_secs(),
            workflow_json: String::new(),
            loader_mode: ComfyLoaderMode::default(),
            checkpoint: String::new(),
            unet_name: String::new(),
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: String::new(),
            clip_name2: String::new(),
            clip_type: String::new(),
            vae_name: String::new(),
            latent_type: ComfyLatentType::default(),
            sampler_name: default_comfy_sampler(),
            scheduler: default_comfy_scheduler(),
            default_negative: default_comfy_negative(),
            style_prefix: String::new(),
            prompt_style: default_comfy_prompt_style(),
            width: default_comfy_width(),
            height: default_comfy_height(),
            steps: default_comfy_steps(),
            cfg: default_comfy_cfg(),
            free_vram_after: false,
            remote_policy: RemotePolicy::default(),
        }
    }
}

impl fmt::Debug for ComfyUiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComfyUiConfig")
            .field("enabled", &self.enabled)
            .field("base_url", &self.base_url)
            .field("api_key", &if self.api_key.is_empty() { "" } else { "<redacted>" })
            .field("timeout_secs", &self.timeout_secs)
            .field("workflow_json_len", &self.workflow_json.len())
            .field("loader_mode", &self.loader_mode)
            .field("checkpoint", &self.checkpoint)
            .field("unet_name", &self.unet_name)
            .field("unet_weight_dtype", &self.unet_weight_dtype)
            .field("clip_name", &self.clip_name)
            .field("clip_name2", &self.clip_name2)
            .field("clip_type", &self.clip_type)
            .field("vae_name", &self.vae_name)
            .field("latent_type", &self.latent_type)
            .field("sampler_name", &self.sampler_name)
            .field("scheduler", &self.scheduler)
            .field("default_negative", &self.default_negative)
            .field("style_prefix", &self.style_prefix)
            .field("prompt_style", &self.prompt_style)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("steps", &self.steps)
            .field("cfg", &self.cfg)
            .field("free_vram_after", &self.free_vram_after)
            .field("remote_policy", &self.remote_policy)
            .finish()
    }
}

impl ComfyUiConfig {
    pub fn normalized_base_url(&self) -> Result<String, LlmError> {
        normalize_http_url(&self.base_url)
    }

    pub fn is_loopback(&self) -> bool {
        is_loopback_url(&self.base_url)
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        self.normalized_base_url()?;
        if !(5..=600).contains(&self.timeout_secs) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI のタイムアウトは 5〜600 秒の範囲で指定してください".into(),
            ));
        }
        if !(64..=4096).contains(&self.width) || !(64..=4096).contains(&self.height) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI の画像サイズは 64〜4096 px の範囲で指定してください".into(),
            ));
        }
        if !(1..=150).contains(&self.steps) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI のステップ数は 1〜150 の範囲で指定してください".into(),
            ));
        }
        if !self.cfg.is_finite() || !(0.0..=30.0).contains(&self.cfg) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI の CFG は 0.0〜30.0 の範囲で指定してください".into(),
            ));
        }
        let dtype = self.unet_weight_dtype.trim();
        if !dtype.is_empty() && !VALID_UNET_WEIGHT_DTYPES.contains(&dtype) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI の UNET 量子化タイプは default / fp8_e4m3fn / fp8_e4m3fn_fast / fp8_e5m2 のいずれかを指定してください".into(),
            ));
        }
        if !self.workflow_json.trim().is_empty() {
            let (parsed, _, _) = parse_workflow_template_json(
                &self.workflow_json,
                "",
                "",
                &self.checkpoint,
                1,
                self.width,
                self.height,
                self.steps,
                self.cfg,
            )?;
            if !parsed.is_object() {
                return Err(LlmError::InvalidConfig(
                    "ComfyUI のワークフロー JSON はオブジェクト形式である必要があります".into(),
                ));
            }
        }
        Ok(())
    }
}

pub fn evaluate_comfyui_send_policy(
    config: &ComfyUiConfig,
    user_confirmed_remote: bool,
    preview: &str,
) -> SendDecision {
    let endpoint = || config.normalized_base_url().unwrap_or_else(|_| config.base_url.clone());
    evaluate_send_policy_for(
        config.is_loopback(),
        config.remote_policy,
        endpoint,
        user_confirmed_remote,
        preview,
    )
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ComfyGenerateRequest {
    pub prompt: String,
    #[serde(default)]
    pub negative: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub cfg: Option<f32>,
    #[serde(default)]
    pub seed: Option<i64>,
    #[serde(default)]
    pub checkpoint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyProgress {
    pub stage: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComfyGeneratedImage {
    pub bytes: Vec<u8>,
    pub mime_type: String,
    pub filename: String,
    pub prompt_id: String,
    pub seed: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyConnectionTestResult {
    pub ok: bool,
    pub elapsed_ms: u64,
    pub comfyui_version: Option<String>,
    pub device_name: Option<String>,
    pub checkpoints: Vec<String>,
    pub error: Option<String>,
}

