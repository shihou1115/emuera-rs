//! Async HTTP client, workflow builder, and configuration for ComfyUI.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{presets::*, workflow::parse_workflow_template_json};
use crate::{
    CpuImageConfig, CpuImageQuality, ImageEngine, LlmError, RemotePolicy, SendDecision,
    config::{is_loopback_url, normalize_http_url},
    policy::evaluate_send_policy_for,
};
pub const MAX_COMFY_IMAGE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_COMFY_LORAS: usize = 4;
pub const MAX_COMFY_SAVED_PRESETS: usize = 32;
pub const MAX_COMFY_SAVED_PRESET_NAME_CHARS: usize = 64;
pub const MAX_COMFY_TEMP_FILES: u32 = 10_000;
pub const MAX_COMFY_TEMP_MB: u32 = 100_000;

fn default_comfy_lora_strength() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComfyLoraConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_comfy_lora_strength")]
    pub strength_model: f32,
    #[serde(default = "default_comfy_lora_strength")]
    pub strength_clip: f32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for ComfyLoraConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            strength_model: 1.0,
            strength_clip: 1.0,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComfySavedPreset {
    pub name: String,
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
    pub workflow_json: String,
    #[serde(default)]
    pub loras: Vec<ComfyLoraConfig>,
}

impl ComfySavedPreset {
    pub fn from_config(name: impl Into<String>, cfg: &ComfyUiConfig) -> Self {
        Self {
            name: name.into(),
            loader_mode: cfg.loader_mode,
            checkpoint: cfg.checkpoint.clone(),
            unet_name: cfg.unet_name.clone(),
            unet_weight_dtype: cfg.unet_weight_dtype.clone(),
            clip_name: cfg.clip_name.clone(),
            clip_name2: cfg.clip_name2.clone(),
            clip_type: cfg.clip_type.clone(),
            vae_name: cfg.vae_name.clone(),
            latent_type: cfg.latent_type,
            sampler_name: cfg.sampler_name.clone(),
            scheduler: cfg.scheduler.clone(),
            default_negative: cfg.default_negative.clone(),
            style_prefix: cfg.style_prefix.clone(),
            prompt_style: cfg.prompt_style.clone(),
            width: cfg.width,
            height: cfg.height,
            steps: cfg.steps,
            cfg: cfg.cfg,
            free_vram_after: cfg.free_vram_after,
            workflow_json: cfg.workflow_json.clone(),
            loras: cfg.loras.clone(),
        }
    }

    pub fn apply_to(&self, cfg: &mut ComfyUiConfig) {
        cfg.loader_mode = self.loader_mode;
        cfg.checkpoint = self.checkpoint.clone();
        cfg.unet_name = self.unet_name.clone();
        cfg.unet_weight_dtype = self.unet_weight_dtype.clone();
        cfg.clip_name = self.clip_name.clone();
        cfg.clip_name2 = self.clip_name2.clone();
        cfg.clip_type = self.clip_type.clone();
        cfg.vae_name = self.vae_name.clone();
        cfg.latent_type = self.latent_type;
        cfg.sampler_name = self.sampler_name.clone();
        cfg.scheduler = self.scheduler.clone();
        cfg.default_negative = self.default_negative.clone();
        cfg.style_prefix = self.style_prefix.clone();
        cfg.prompt_style = self.prompt_style.clone();
        cfg.width = self.width;
        cfg.height = self.height;
        cfg.steps = self.steps;
        cfg.cfg = self.cfg;
        cfg.free_vram_after = self.free_vram_after;
        cfg.workflow_json = self.workflow_json.clone();
        cfg.loras = self.loras.clone();
    }
}

pub(super) fn validate_loras(loras: &[ComfyLoraConfig]) -> Result<(), LlmError> {
    if loras.len() > MAX_COMFY_LORAS {
        return Err(LlmError::InvalidConfig(format!(
            "ComfyUI の LoRA は最大 {MAX_COMFY_LORAS} 件までです"
        )));
    }
    for lora in loras {
        if !lora.strength_model.is_finite() || !(-5.0..=5.0).contains(&lora.strength_model) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI の LoRA モデル強度は -5.0〜5.0 の範囲で指定してください".into(),
            ));
        }
        if !lora.strength_clip.is_finite() || !(-5.0..=5.0).contains(&lora.strength_clip) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI の LoRA CLIP 強度は -5.0〜5.0 の範囲で指定してください".into(),
            ));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_comfy_params(
    width: u32,
    height: u32,
    steps: u32,
    cfg: f32,
    unet_weight_dtype: &str,
    checkpoint: &str,
    workflow_json: &str,
    loras: &[ComfyLoraConfig],
) -> Result<(), LlmError> {
    if !(64..=4096).contains(&width) || !(64..=4096).contains(&height) {
        return Err(LlmError::InvalidConfig(
            "ComfyUI の画像サイズは 64〜4096 px の範囲で指定してください".into(),
        ));
    }
    if !(1..=150).contains(&steps) {
        return Err(LlmError::InvalidConfig(
            "ComfyUI のステップ数は 1〜150 の範囲で指定してください".into(),
        ));
    }
    if !cfg.is_finite() || !(0.0..=30.0).contains(&cfg) {
        return Err(LlmError::InvalidConfig(
            "ComfyUI の CFG は 0.0〜30.0 の範囲で指定してください".into(),
        ));
    }
    let dtype = unet_weight_dtype.trim();
    if !dtype.is_empty() && !VALID_UNET_WEIGHT_DTYPES.contains(&dtype) {
        return Err(LlmError::InvalidConfig(
            "ComfyUI の UNET 量子化タイプは default / fp8_e4m3fn / fp8_e4m3fn_fast / fp8_e5m2 のいずれかを指定してください".into(),
        ));
    }
    validate_loras(loras)?;
    if !workflow_json.trim().is_empty() {
        let (parsed, _, _) = parse_workflow_template_json(
            workflow_json,
            "",
            "",
            checkpoint,
            1,
            width,
            height,
            steps,
            cfg,
        )?;
        if !parsed.is_object() {
            return Err(LlmError::InvalidConfig(
                "ComfyUI のワークフロー JSON はオブジェクト形式である必要があります".into(),
            ));
        }
    }
    Ok(())
}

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
    /// Build scene prompts locally, independently of the selected image engine.
    #[serde(default)]
    pub light_prompt: bool,
    #[serde(default)]
    pub light_dictionary: String,
    #[serde(default)]
    pub enabled: bool,
    /// `None`: settings saved before the CPU engine existed, which mean ComfyUI.
    #[serde(default)]
    pub engine: Option<ImageEngine>,
    #[serde(default)]
    pub cpu: CpuImageConfig,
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
    #[serde(default)]
    pub loras: Vec<ComfyLoraConfig>,
    #[serde(default)]
    pub saved_presets: Vec<ComfySavedPreset>,
    #[serde(default)]
    pub temp_max_files: u32,
    #[serde(default)]
    pub temp_max_mb: u32,
}

impl Default for ComfyUiConfig {
    fn default() -> Self {
        Self {
            light_prompt: false,
            light_dictionary: String::new(),
            enabled: false,
            engine: None,
            cpu: CpuImageConfig::default(),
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
            loras: Vec::new(),
            saved_presets: Vec::new(),
            temp_max_files: 0,
            temp_max_mb: 0,
        }
    }
}

impl fmt::Debug for ComfyUiConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComfyUiConfig")
            .field("enabled", &self.enabled)
            .field("engine", &self.engine)
            .field("cpu", &self.cpu)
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
            .field("loras_count", &self.loras.len())
            .field("saved_presets_count", &self.saved_presets.len())
            .field("temp_max_files", &self.temp_max_files)
            .field("temp_max_mb", &self.temp_max_mb)
            .finish()
    }
}

impl ComfyUiConfig {
    pub fn normalized_base_url(&self) -> Result<String, LlmError> {
        normalize_http_url(&self.base_url)
    }

    pub fn uses_cpu(&self) -> bool {
        self.engine == Some(ImageEngine::Cpu)
    }

    pub fn is_loopback(&self) -> bool {
        self.uses_cpu() || is_loopback_url(&self.base_url)
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        self.cpu.validate()?;
        self.normalized_base_url()?;
        if !(5..=600).contains(&self.timeout_secs) {
            return Err(LlmError::InvalidConfig(
                "ComfyUI のタイムアウトは 5〜600 秒の範囲で指定してください".into(),
            ));
        }
        if self.temp_max_files > MAX_COMFY_TEMP_FILES {
            return Err(LlmError::InvalidConfig(format!(
                "ComfyUI 一時保存ファイル数上限は 0〜{MAX_COMFY_TEMP_FILES} 件の範囲で指定してください"
            )));
        }
        if self.temp_max_mb > MAX_COMFY_TEMP_MB {
            return Err(LlmError::InvalidConfig(format!(
                "ComfyUI 一時保存容量上限は 0〜{MAX_COMFY_TEMP_MB} MB の範囲で指定してください"
            )));
        }
        validate_comfy_params(
            self.width,
            self.height,
            self.steps,
            self.cfg,
            &self.unet_weight_dtype,
            &self.checkpoint,
            &self.workflow_json,
            &self.loras,
        )?;
        if self.saved_presets.len() > MAX_COMFY_SAVED_PRESETS {
            return Err(LlmError::InvalidConfig(format!(
                "ComfyUI の保存済みプリセットは最大 {MAX_COMFY_SAVED_PRESETS} 件までです"
            )));
        }
        let mut seen = std::collections::HashSet::new();
        for preset in &self.saved_presets {
            let trimmed = preset.name.trim();
            if trimmed.is_empty() || trimmed.chars().count() > MAX_COMFY_SAVED_PRESET_NAME_CHARS {
                return Err(LlmError::InvalidConfig(format!(
                    "ComfyUI プリセット名は 1〜{MAX_COMFY_SAVED_PRESET_NAME_CHARS} 文字で指定してください"
                )));
            }
            if !seen.insert(trimmed.to_ascii_lowercase()) {
                return Err(LlmError::InvalidConfig(format!(
                    "ComfyUI プリセット名「{trimmed}」が重複しています"
                )));
            }
            validate_comfy_params(
                preset.width,
                preset.height,
                preset.steps,
                preset.cfg,
                &preset.unet_weight_dtype,
                &preset.checkpoint,
                &preset.workflow_json,
                &preset.loras,
            )?;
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
    /// Overrides the configured quality of the CPU engine; ComfyUI ignores it.
    #[serde(default)]
    pub quality: Option<CpuImageQuality>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyProgress {
    pub stage: String,
    pub message: String,
    #[serde(default)]
    pub step: Option<u32>,
    #[serde(default)]
    pub max_steps: Option<u32>,
}

impl ComfyProgress {
    pub fn stage(stage: impl Into<String>, message: impl Into<String>) -> Self {
        Self { stage: stage.into(), message: message.into(), step: None, max_steps: None }
    }

    pub fn sampling(step: u32, max_steps: u32) -> Self {
        Self {
            stage: "sampling".into(),
            message: format!("ComfyUI で生成中… ({step}/{max_steps} steps)"),
            step: Some(step),
            max_steps: Some(max_steps),
        }
    }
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

