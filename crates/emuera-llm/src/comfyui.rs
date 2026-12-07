//! Async HTTP client, workflow builder, and configuration for ComfyUI.

use std::{
    fmt,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    CancelToken, LlmError, LlmErrorKind, RemotePolicy, SendDecision,
    client::{extract_content, shared_http_client},
    config::{is_loopback_url, normalize_http_url},
    policy::evaluate_send_policy_for,
    scheduler::cancellable,
};

pub const MAX_COMFY_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const HISTORY_POLL_INTERVAL: Duration = Duration::from_millis(250);

static NEXT_SEED_SEQ: AtomicU64 = AtomicU64::new(1);

fn default_comfy_base_url() -> String {
    "http://127.0.0.1:8188".to_owned()
}

fn default_comfy_timeout_secs() -> u64 {
    180
}

fn default_comfy_negative() -> String {
    "lowres, bad anatomy, bad hands, text, error, watermark, blurry".to_owned()
}

fn default_comfy_prompt_style() -> String {
    "auto".to_owned()
}

fn default_comfy_width() -> u32 {
    768
}

fn default_comfy_height() -> u32 {
    1024
}

fn default_comfy_steps() -> u32 {
    20
}

fn default_comfy_cfg() -> f32 {
    7.0
}

fn default_comfy_unet_weight_dtype() -> String {
    "default".to_owned()
}

fn default_comfy_sampler() -> String {
    "euler".to_owned()
}

fn default_comfy_scheduler() -> String {
    "normal".to_owned()
}

const VALID_UNET_WEIGHT_DTYPES: &[&str] = &["default", "fp8_e4m3fn", "fp8_e4m3fn_fast", "fp8_e5m2"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComfyLoaderMode {
    #[default]
    Checkpoint,
    Unet,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComfyLatentType {
    #[default]
    Standard,
    Sd3,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComfyModelCatalog {
    pub checkpoints: Vec<String>,
    pub unets: Vec<String>,
    pub unet_weight_dtypes: Vec<String>,
    pub clips: Vec<String>,
    pub clip_types: Vec<String>,
    pub dual_clip_types: Vec<String>,
    pub vaes: Vec<String>,
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComfyPresetSuggestion {
    pub family: String,
    pub family_label: String,
    pub matched: bool,
    pub loader_mode: ComfyLoaderMode,
    pub unet_weight_dtype: String,
    pub clip_name: String,
    pub clip_name2: String,
    pub clip_type: String,
    pub vae_name: String,
    pub latent_type: ComfyLatentType,
    pub sampler_name: String,
    pub scheduler: String,
    pub steps: Option<u32>,
    pub cfg: Option<f32>,
    pub warnings: Vec<String>,
}

fn file_name_lower(path: &str) -> String {
    let norm = path.trim().replace('\\', "/");
    norm.rsplit('/').next().unwrap_or("").trim().to_ascii_lowercase()
}

fn file_stem_lower(path: &str) -> String {
    let name = file_name_lower(path);
    for ext in [".safetensors", ".ckpt", ".pt", ".sft", ".gguf"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            return stripped.to_owned();
        }
    }
    name
}

fn is_version_token(tok: &str) -> bool {
    tok.starts_with('v')
        && tok.len() >= 2
        && tok.as_bytes()[1..]
            .iter()
            .all(|b| b.is_ascii_digit() || *b == b'.')
}

fn pick_choice(list: &[String], mut pred: impl FnMut(&str, &str) -> bool) -> Option<String> {
    list.iter().find_map(|item| {
        let name = file_name_lower(item);
        let stem = file_stem_lower(item);
        pred(&name, &stem).then(|| item.clone())
    })
}

fn pick_sampler_or_scheduler(list: &[String], preferred: &str, default_fallback: &str) -> String {
    if list.is_empty() {
        return preferred.to_owned();
    }
    if let Some(found) = list.iter().find(|s| s.trim().eq_ignore_ascii_case(preferred)) {
        return found.clone();
    }
    if let Some(found) = list.iter().find(|s| s.trim().eq_ignore_ascii_case(default_fallback)) {
        return found.clone();
    }
    default_fallback.to_owned()
}

pub fn needs_external_components(model_name: &str) -> bool {
    let norm = model_name.trim().replace('\\', "/").to_ascii_lowercase();
    norm.contains("anima")
        || norm.contains("janima")
        || norm.contains("flux")
        || norm.contains("z_image")
        || norm.contains("z-image")
        || norm.contains("lumina2")
        || norm.contains("qwen_image")
        || norm.contains("qwen-image")
        || norm.contains("hidream")
}

/// Suggests loader settings (external CLIP/VAE, CLIP type, latent node, sampler/scheduler, steps/CFG)
/// for a given ComfyUI model name using the live `/object_info` catalog.
pub fn suggest_comfy_preset(
    loader_mode: ComfyLoaderMode,
    model_name: &str,
    catalog: &ComfyModelCatalog,
) -> ComfyPresetSuggestion {
    let norm = model_name.trim().replace('\\', "/").to_ascii_lowercase();
    let base = file_stem_lower(&norm);
    let mut warnings = Vec::new();
    let default_sampler = pick_sampler_or_scheduler(&catalog.samplers, "euler", "euler");
    let default_scheduler = pick_sampler_or_scheduler(&catalog.schedulers, "normal", "normal");

    let empty_warning = |warnings: &mut Vec<String>, needed_label: &str| {
        if catalog.clips.is_empty() && catalog.vaes.is_empty() {
            let msg = "「モデル一覧を取得」を実行すると、ComfyUI に実在する CLIP / VAE を自動選択します".to_owned();
            if !warnings.contains(&msg) {
                warnings.push(msg);
            }
        } else {
            warnings.push(format!(
                "ComfyUI に一致する {needed_label} が見つかりませんでした。手動で選択してください"
            ));
        }
    };

    if norm.is_empty() {
        warnings.push("モデル名が空のため自動設定できません。".to_owned());
        return ComfyPresetSuggestion {
            family: "unknown".into(),
            family_label: "未選択".into(),
            matched: false,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: String::new(),
            clip_name2: String::new(),
            clip_type: String::new(),
            vae_name: String::new(),
            latent_type: ComfyLatentType::Standard,
            sampler_name: default_sampler,
            scheduler: default_scheduler,
            steps: None,
            cfg: None,
            warnings,
        };
    }

    if ["wan2.", "wan_2", "minimax", "ltxv", "cogvideo", "hunyuan_video", "mochi"]
        .iter()
        .any(|kw| norm.contains(kw))
    {
        warnings.push("動画生成系モデルのため標準 txt2img の自動設定対象外です。カスタムワークフロー JSON を使用してください。".to_owned());
        return ComfyPresetSuggestion {
            family: "video".into(),
            family_label: "動画生成系モデル（標準 txt2img 対象外）".into(),
            matched: false,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: String::new(),
            clip_name2: String::new(),
            clip_type: String::new(),
            vae_name: String::new(),
            latent_type: ComfyLatentType::Standard,
            sampler_name: default_sampler,
            scheduler: default_scheduler,
            steps: None,
            cfg: None,
            warnings,
        };
    }

    if norm.contains("anima") || norm.contains("janima") {
        let is_turbo = norm.contains("turbo");
        let clip = pick_choice(&catalog.clips, |_, stem| {
            let Some(prefix) = stem.strip_suffix("_txt") else {
                return false;
            };
            let tokens: Vec<&str> = prefix
                .split(['_', '-', ' '])
                .filter(|t| !t.is_empty() && !is_version_token(t) && t.len() >= 3)
                .collect();
            !tokens.is_empty() && tokens.iter().all(|tok| base.contains(tok))
        })
        .or_else(|| {
            pick_choice(&catalog.clips, |_, stem| {
                stem.contains("qwen_3_06b_base")
                    || stem.contains("qwen_3_06b")
                    || stem.contains("qwen3_06b")
                    || stem.contains("qwen-3-0.6b")
            })
        })
        .or_else(|| {
            pick_choice(&catalog.clips, |_, stem| {
                stem.contains("anima") && stem.contains("txt")
            })
        });
        let vae = pick_choice(&catalog.vaes, |_, stem| stem.contains("qwen_image_vae"));
        if clip.is_none() {
            empty_warning(&mut warnings, "Anima 用テキストエンコーダ (qwen_3_06b_base / *_txt)");
        }
        if vae.is_none() && !catalog.vaes.is_empty() {
            warnings.push("ComfyUI に一致する VAE (qwen_image_vae) が見つかりませんでした。手動で選択してください".to_owned());
        }
        return ComfyPresetSuggestion {
            family: "anima".into(),
            family_label: if is_turbo { "Anima Turbo" } else { "Anima" }.into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: clip.unwrap_or_default(),
            clip_name2: String::new(),
            clip_type: "stable_diffusion".into(),
            vae_name: vae.unwrap_or_default(),
            latent_type: ComfyLatentType::Standard,
            sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "er_sde", "euler"),
            scheduler: pick_sampler_or_scheduler(&catalog.schedulers, "simple", "normal"),
            steps: Some(if is_turbo { 10 } else { 30 }),
            cfg: Some(if is_turbo { 2.0 } else { 4.0 }),
            warnings,
        };
    }

    if norm.contains("z_image") || norm.contains("z-image") || norm.contains("lumina2") {
        let is_turbo = norm.contains("turbo");
        let clip = pick_choice(&catalog.clips, |_, stem| {
            stem.contains("qwen_3_4b")
                || stem.contains("qwen3_4b")
                || stem.contains("qwen-3-4b")
                || stem.contains("gemma_2_2b")
        });
        let vae = pick_choice(&catalog.vaes, |name, _| {
            name == "ae.safetensors" || name == "ae.sft"
        });
        if clip.is_none() {
            empty_warning(&mut warnings, "Z-Image 用テキストエンコーダ (qwen_3_4b)");
        }
        if vae.is_none() && !catalog.vaes.is_empty() {
            warnings.push("ComfyUI に一致する VAE (ae.safetensors) が見つかりませんでした。手動で選択してください".to_owned());
        }
        return ComfyPresetSuggestion {
            family: "z_image".into(),
            family_label: if is_turbo { "Z-Image Turbo" } else { "Z-Image / Lumina2" }.into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: clip.unwrap_or_default(),
            clip_name2: String::new(),
            clip_type: "lumina2".into(),
            vae_name: vae.unwrap_or_default(),
            latent_type: ComfyLatentType::Sd3,
            sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "res_multistep", "euler"),
            scheduler: pick_sampler_or_scheduler(&catalog.schedulers, "simple", "normal"),
            steps: Some(if is_turbo { 8 } else { 25 }),
            cfg: Some(if is_turbo { 1.0 } else { 4.0 }),
            warnings,
        };
    }

    if norm.contains("qwen_image") || norm.contains("qwen-image") {
        let clip = pick_choice(&catalog.clips, |_, stem| {
            stem.contains("qwen_2.5_vl_7b")
                || stem.contains("qwen2.5_vl")
                || stem.contains("qwen_2.5_vl")
        });
        let vae = pick_choice(&catalog.vaes, |_, stem| stem.contains("qwen_image_vae"));
        if clip.is_none() {
            empty_warning(&mut warnings, "Qwen-Image 用テキストエンコーダ (qwen_2.5_vl_7b)");
        }
        if vae.is_none() && !catalog.vaes.is_empty() {
            warnings.push("ComfyUI に一致する VAE (qwen_image_vae) が見つかりませんでした。手動で選択してください".to_owned());
        }
        return ComfyPresetSuggestion {
            family: "qwen_image".into(),
            family_label: "Qwen-Image".into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: clip.unwrap_or_default(),
            clip_name2: String::new(),
            clip_type: "qwen_image".into(),
            vae_name: vae.unwrap_or_default(),
            latent_type: ComfyLatentType::Sd3,
            sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "euler", "euler"),
            scheduler: pick_sampler_or_scheduler(&catalog.schedulers, "simple", "normal"),
            steps: Some(20),
            cfg: Some(4.0),
            warnings,
        };
    }

    if norm.contains("flux") {
        let is_schnell = norm.contains("schnell");
        let clip1 = pick_choice(&catalog.clips, |_, stem| {
            stem.contains("clip_l") && !stem.contains("hidream")
        });
        let clip2 = pick_choice(&catalog.clips, |_, stem| {
            stem.contains("t5xxl") && !stem.contains("umt5")
        });
        let vae = pick_choice(&catalog.vaes, |name, _| {
            name == "ae.safetensors" || name == "ae.sft"
        });
        if clip1.is_none() || clip2.is_none() {
            empty_warning(&mut warnings, "Flux DualCLIP (clip_l + t5xxl)");
        }
        if vae.is_none() && !catalog.vaes.is_empty() {
            warnings.push("ComfyUI に一致する VAE (ae.safetensors) が見つかりませんでした。手動で選択してください".to_owned());
        }
        return ComfyPresetSuggestion {
            family: "flux".into(),
            family_label: if is_schnell { "Flux Schnell" } else { "Flux" }.into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: clip1.unwrap_or_default(),
            clip_name2: clip2.unwrap_or_default(),
            clip_type: "flux".into(),
            vae_name: vae.unwrap_or_default(),
            latent_type: ComfyLatentType::Sd3,
            sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "euler", "euler"),
            scheduler: pick_sampler_or_scheduler(&catalog.schedulers, "simple", "normal"),
            steps: Some(if is_schnell { 4 } else { 20 }),
            cfg: Some(1.0),
            warnings,
        };
    }

    if norm.contains("hidream") {
        let clip1 = pick_choice(&catalog.clips, |_, stem| stem.contains("clip_l_hidream"))
            .or_else(|| pick_choice(&catalog.clips, |_, stem| stem.contains("clip_l")));
        let clip2 = pick_choice(&catalog.clips, |_, stem| stem.contains("clip_g_hidream"))
            .or_else(|| pick_choice(&catalog.clips, |_, stem| stem.contains("clip_g")));
        let vae = pick_choice(&catalog.vaes, |_, stem| stem.contains("hidream_vae"))
            .or_else(|| pick_choice(&catalog.vaes, |name, _| name == "ae.safetensors" || name == "ae.sft"));
        if clip1.is_none() || clip2.is_none() {
            empty_warning(&mut warnings, "HiDream DualCLIP (clip_l_hidream + clip_g_hidream)");
        }
        if vae.is_none() && !catalog.vaes.is_empty() {
            warnings.push("ComfyUI に一致する VAE (hidream_vae / ae.safetensors) が見つかりませんでした。手動で選択してください".to_owned());
        }
        return ComfyPresetSuggestion {
            family: "hidream".into(),
            family_label: "HiDream".into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: clip1.unwrap_or_default(),
            clip_name2: clip2.unwrap_or_default(),
            clip_type: "hidream".into(),
            vae_name: vae.unwrap_or_default(),
            latent_type: ComfyLatentType::Sd3,
            sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "euler", "euler"),
            scheduler: pick_sampler_or_scheduler(&catalog.schedulers, "simple", "normal"),
            steps: Some(28),
            cfg: Some(5.0),
            warnings,
        };
    }

    if norm.contains("sd3") {
        let (clip1, clip2, clip_type, vae) = if loader_mode == ComfyLoaderMode::Unet {
            let c1 = pick_choice(&catalog.clips, |_, stem| stem.contains("clip_l") && !stem.contains("hidream"));
            let c2 = pick_choice(&catalog.clips, |_, stem| stem.contains("t5xxl") && !stem.contains("umt5"));
            let v = pick_choice(&catalog.vaes, |_, stem| stem.contains("sd3") && stem.contains("vae"));
            if c1.is_none() || c2.is_none() {
                empty_warning(&mut warnings, "SD3 DualCLIP (clip_l + t5xxl)");
            }
            if v.is_none() && !catalog.vaes.is_empty() {
                warnings.push("SD3 用 VAE が見つかりませんでした。手動で選択してください".to_owned());
            }
            (c1.unwrap_or_default(), c2.unwrap_or_default(), "sd3".to_owned(), v.unwrap_or_default())
        } else {
            (String::new(), String::new(), String::new(), String::new())
        };
        return ComfyPresetSuggestion {
            family: "sd3".into(),
            family_label: if loader_mode == ComfyLoaderMode::Checkpoint {
                "SD3 / SD3.5（CLIP/VAE 同梱）"
            } else {
                "SD3 / SD3.5"
            }
            .into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: clip1,
            clip_name2: clip2,
            clip_type,
            vae_name: vae,
            latent_type: ComfyLatentType::Sd3,
            sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "euler", "euler"),
            scheduler: pick_sampler_or_scheduler(&catalog.schedulers, "sgm_uniform", "normal"),
            steps: Some(28),
            cfg: Some(4.5),
            warnings,
        };
    }

    if loader_mode == ComfyLoaderMode::Checkpoint {
        let has_xl = norm.contains("sdxl") || norm.contains("sd_xl") || base.contains("xl");
        if norm.contains("turbo") && has_xl {
            return ComfyPresetSuggestion {
                family: "sdxl_turbo".into(),
                family_label: "SDXL Turbo（CLIP/VAE 同梱）".into(),
                matched: true,
                loader_mode,
                unet_weight_dtype: default_comfy_unet_weight_dtype(),
                clip_name: String::new(),
                clip_name2: String::new(),
                clip_type: String::new(),
                vae_name: String::new(),
                latent_type: ComfyLatentType::Standard,
                sampler_name: pick_sampler_or_scheduler(&catalog.samplers, "euler_ancestral", "euler"),
                scheduler: default_scheduler,
                steps: Some(4),
                cfg: Some(1.5),
                warnings,
            };
        }
        if has_xl || norm.contains("illustrious") || norm.contains("pony") || norm.contains("noobai") {
            return ComfyPresetSuggestion {
                family: "sdxl".into(),
                family_label: "SDXL / Illustrious / Pony（CLIP/VAE 同梱）".into(),
                matched: true,
                loader_mode,
                unet_weight_dtype: default_comfy_unet_weight_dtype(),
                clip_name: String::new(),
                clip_name2: String::new(),
                clip_type: String::new(),
                vae_name: String::new(),
                latent_type: ComfyLatentType::Standard,
                sampler_name: default_sampler,
                scheduler: default_scheduler,
                steps: Some(20),
                cfg: Some(7.0),
                warnings,
            };
        }
        return ComfyPresetSuggestion {
            family: "sd15".into(),
            family_label: "標準 Checkpoint（CLIP/VAE 同梱）".into(),
            matched: true,
            loader_mode,
            unet_weight_dtype: default_comfy_unet_weight_dtype(),
            clip_name: String::new(),
            clip_name2: String::new(),
            clip_type: String::new(),
            vae_name: String::new(),
            latent_type: ComfyLatentType::Standard,
            sampler_name: default_sampler,
            scheduler: default_scheduler,
            steps: Some(20),
            cfg: Some(7.0),
            warnings,
        };
    }

    warnings.push("モデル系統を自動判定できませんでした。外部 CLIP・CLIP タイプ・外部 VAE を手動で指定してください。".to_owned());
    ComfyPresetSuggestion {
        family: "unknown".into(),
        family_label: "不明なモデル".into(),
        matched: false,
        loader_mode,
        unet_weight_dtype: default_comfy_unet_weight_dtype(),
        clip_name: String::new(),
        clip_name2: String::new(),
        clip_type: String::new(),
        vae_name: String::new(),
        latent_type: ComfyLatentType::Standard,
        sampler_name: default_sampler,
        scheduler: default_scheduler,
        steps: None,
        cfg: None,
        warnings,
    }
}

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

/// Composes final positive and negative prompts from config defaults and request overrides.
pub fn compose_prompts(config: &ComfyUiConfig, req: &ComfyGenerateRequest) -> (String, String) {
    let raw_prompt = req.prompt.trim();
    let prefix = config.style_prefix.trim();
    let prompt = if prefix.is_empty() {
        raw_prompt.to_owned()
    } else if raw_prompt.is_empty() {
        prefix.to_owned()
    } else if raw_prompt.starts_with(prefix) {
        raw_prompt.to_owned()
    } else {
        format!("{prefix}, {raw_prompt}")
    };
    let negative = req
        .negative
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| config.default_negative.trim())
        .to_owned();
    (prompt, negative)
}

/// Generates a fresh 63-bit random-like non-negative seed when the caller did not fix one.
pub fn resolve_seed(seed: Option<i64>) -> u64 {
    if let Some(seed) = seed.filter(|&s| s >= 0) {
        return seed as u64;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let seq = NEXT_SEED_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut x = nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    x & (i64::MAX as u64)
}

#[derive(Debug, Default, Clone, Copy)]
struct PlaceholderSeen {
    prompt: bool,
    seed: bool,
    width: bool,
    height: bool,
}

#[allow(clippy::too_many_arguments)]
fn replace_placeholders_single_pass(
    input: &str,
    prompt: &str,
    negative: &str,
    checkpoint: &str,
    seed_str: &str,
    width_str: &str,
    height_str: &str,
    steps_str: &str,
    cfg_str: &str,
    seen: &mut PlaceholderSeen,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("{{") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let matched: Option<(&str, &str)> = if after.starts_with("{{prompt}}") {
            seen.prompt = true;
            Some(("{{prompt}}", prompt))
        } else if after.starts_with("{{negative}}") {
            Some(("{{negative}}", negative))
        } else if after.starts_with("{{checkpoint}}") {
            Some(("{{checkpoint}}", checkpoint))
        } else if after.starts_with("{{seed}}") {
            seen.seed = true;
            Some(("{{seed}}", seed_str))
        } else if after.starts_with("{{width}}") {
            seen.width = true;
            Some(("{{width}}", width_str))
        } else if after.starts_with("{{height}}") {
            seen.height = true;
            Some(("{{height}}", height_str))
        } else if after.starts_with("{{steps}}") {
            Some(("{{steps}}", steps_str))
        } else if after.starts_with("{{cfg}}") {
            Some(("{{cfg}}", cfg_str))
        } else {
            None
        };
        if let Some((token, replacement)) = matched {
            out.push_str(replacement);
            rest = &after[token.len()..];
        } else {
            out.push_str("{{");
            rest = &after[2..];
        }
    }
    out.push_str(rest);
    out
}

#[allow(clippy::too_many_arguments)]
fn parse_workflow_template_json(
    raw: &str,
    prompt: &str,
    negative: &str,
    checkpoint: &str,
    seed: u64,
    width: u32,
    height: u32,
    steps: u32,
    cfg: f32,
) -> Result<(Value, bool, PlaceholderSeen), LlmError> {
    if let Ok(value) = serde_json::from_str::<Value>(raw) {
        return Ok((value, false, PlaceholderSeen::default()));
    }
    // Support unquoted numeric placeholders like `"seed": {{seed}}` in user templates.
    let escape_inner = |s: &str| -> String {
        let serialized = serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_owned());
        serialized[1..serialized.len().saturating_sub(1)].to_owned()
    };
    let escaped_prompt = escape_inner(prompt);
    let escaped_negative = escape_inner(negative);
    let escaped_checkpoint = escape_inner(checkpoint);
    let seed_str = seed.to_string();
    let width_str = width.to_string();
    let height_str = height.to_string();
    let steps_str = steps.to_string();
    let cfg_str = format_cfg(cfg);
    let mut seen = PlaceholderSeen::default();
    let expanded = replace_placeholders_single_pass(
        raw,
        &escaped_prompt,
        &escaped_negative,
        &escaped_checkpoint,
        &seed_str,
        &width_str,
        &height_str,
        &steps_str,
        &cfg_str,
        &mut seen,
    );
    let value = serde_json::from_str::<Value>(&expanded)
        .map_err(|e| LlmError::InvalidConfig(format!("ComfyUI ワークフロー JSON の解析に失敗しました: {e}")))?;
    Ok((value, true, seen))
}

fn format_cfg(cfg: f32) -> String {
    if cfg.fract() == 0.0 {
        format!("{cfg:.1}")
    } else {
        cfg.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn substitute_placeholders(
    value: &mut Value,
    prompt: &str,
    negative: &str,
    checkpoint: &str,
    seed: u64,
    width: u32,
    height: u32,
    steps: u32,
    cfg: f32,
    seen: &mut PlaceholderSeen,
) {
    match value {
        Value::String(s) => match s.as_str() {
            "{{seed}}" => {
                seen.seed = true;
                *value = json!(seed);
            }
            "{{width}}" => {
                seen.width = true;
                *value = json!(width);
            }
            "{{height}}" => {
                seen.height = true;
                *value = json!(height);
            }
            "{{steps}}" => *value = json!(steps),
            "{{cfg}}" => *value = json!(cfg),
            _ if s.contains("{{") => {
                let seed_str = seed.to_string();
                let width_str = width.to_string();
                let height_str = height.to_string();
                let steps_str = steps.to_string();
                let cfg_str = format_cfg(cfg);
                *s = replace_placeholders_single_pass(
                    s,
                    prompt,
                    negative,
                    checkpoint,
                    &seed_str,
                    &width_str,
                    &height_str,
                    &steps_str,
                    &cfg_str,
                    seen,
                );
            }
            _ => {}
        },
        Value::Array(items) => {
            for item in items {
                substitute_placeholders(
                    item, prompt, negative, checkpoint, seed, width, height, steps, cfg, seen,
                );
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                substitute_placeholders(
                    item, prompt, negative, checkpoint, seed, width, height, steps, cfg, seen,
                );
            }
        }
        _ => {}
    }
}

fn link_target_id(val: &Value) -> Option<String> {
    let arr = val.as_array()?;
    let target = arr.first()?;
    if let Some(s) = target.as_str() {
        Some(s.to_owned())
    } else {
        target.as_u64().map(|n| n.to_string())
    }
}

fn find_prompt_node_id(graph: &serde_json::Map<String, Value>, start_id: &str) -> Option<String> {
    let mut cur = start_id.to_owned();
    for _ in 0..4 {
        let node = graph.get(&cur)?;
        let inputs = node.get("inputs")?.as_object()?;
        if inputs.get("text").is_some_and(Value::is_string)
            || inputs.get("prompt").is_some_and(Value::is_string)
        {
            return Some(cur);
        }
        cur = inputs.get("conditioning").and_then(link_target_id)?;
    }
    None
}

fn set_node_text_input(graph: &mut serde_json::Map<String, Value>, node_id: &str, text: &str) -> bool {
    let Some(inputs) = graph.get_mut(node_id).and_then(|n| n.get_mut("inputs")).and_then(Value::as_object_mut) else {
        return false;
    };
    if inputs.get("text").is_some_and(Value::is_string) {
        inputs.insert("text".into(), Value::String(text.to_owned()));
        return true;
    }
    if inputs.get("prompt").is_some_and(Value::is_string) {
        inputs.insert("prompt".into(), Value::String(text.to_owned()));
        return true;
    }
    false
}

/// Builds a ComfyUI API-format prompt graph ready for `POST /prompt`.
pub fn build_workflow_prompt(
    config: &ComfyUiConfig,
    req: &ComfyGenerateRequest,
    resolved_checkpoint: &str,
    seed: u64,
) -> Result<Value, LlmError> {
    let (prompt, negative) = compose_prompts(config, req);
    if prompt.is_empty() {
        return Err(LlmError::InvalidConfig("画像生成プロンプトが空です".into()));
    }
    let width = req.width.unwrap_or(config.width).clamp(64, 4096);
    let height = req.height.unwrap_or(config.height).clamp(64, 4096);
    let steps = req.steps.unwrap_or(config.steps).clamp(1, 150);
    let cfg = req
        .cfg
        .filter(|v| v.is_finite() && (0.0..=30.0).contains(v))
        .unwrap_or(config.cfg);

    if config.workflow_json.trim().is_empty() {
        let clip1 = config.clip_name.trim();
        let clip2 = config.clip_name2.trim();
        let vae = config.vae_name.trim();
        let clip_type_cfg = config.clip_type.trim();
        if clip1.is_empty() && !clip2.is_empty() {
            return Err(LlmError::InvalidConfig(
                "外部 CLIP 2 を指定する場合は外部 CLIP 1 も指定してください".into(),
            ));
        }

        let model_name = if !resolved_checkpoint.trim().is_empty() {
            resolved_checkpoint.trim()
        } else {
            match config.loader_mode {
                ComfyLoaderMode::Checkpoint => config.checkpoint.trim(),
                ComfyLoaderMode::Unet => config.unet_name.trim(),
            }
        };
        if model_name.is_empty() {
            return Err(LlmError::InvalidConfig(match config.loader_mode {
                ComfyLoaderMode::Checkpoint => {
                    "ComfyUI のチェックポイントが見つかりません。設定画面でチェックポイントを指定してください".into()
                }
                ComfyLoaderMode::Unet => {
                    "ComfyUI の拡散モデル（UNET）が見つかりません。設定画面で UNET モデルを指定してください".into()
                }
            }));
        }
        if config.loader_mode == ComfyLoaderMode::Unet {
            if clip1.is_empty() {
                return Err(LlmError::InvalidConfig(
                    "UNETLoader モードでは外部 CLIP（テキストエンコーダ）の指定が必要です。設定画面で外部 CLIP を指定してください".into(),
                ));
            }
            if vae.is_empty() {
                return Err(LlmError::InvalidConfig(
                    "UNETLoader モードでは外部 VAE の指定が必要です。設定画面で外部 VAE を指定してください".into(),
                ));
            }
        }

        let loader_node = match config.loader_mode {
            ComfyLoaderMode::Checkpoint => json!({
                "class_type": "CheckpointLoaderSimple",
                "inputs": { "ckpt_name": model_name }
            }),
            ComfyLoaderMode::Unet => {
                let effective_dtype = match config.unet_weight_dtype.trim() {
                    "" => "default",
                    s => s,
                };
                json!({
                    "class_type": "UNETLoader",
                    "inputs": { "unet_name": model_name, "weight_dtype": effective_dtype }
                })
            }
        };

        let clip_ref = if clip1.is_empty() { json!(["1", 1]) } else { json!(["8", 0]) };
        let vae_ref = if vae.is_empty() { json!(["1", 2]) } else { json!(["9", 0]) };
        let latent_class = match config.latent_type {
            ComfyLatentType::Standard => "EmptyLatentImage",
            ComfyLatentType::Sd3 => "EmptySD3LatentImage",
        };
        let sampler_name = match config.sampler_name.trim() {
            "" => "euler",
            s => s,
        };
        let scheduler = match config.scheduler.trim() {
            "" => "normal",
            s => s,
        };

        let mut graph = serde_json::Map::new();
        graph.insert("1".into(), loader_node);
        graph.insert(
            "2".into(),
            json!({
                "class_type": "CLIPTextEncode",
                "inputs": { "text": prompt, "clip": clip_ref }
            }),
        );
        graph.insert(
            "3".into(),
            json!({
                "class_type": "CLIPTextEncode",
                "inputs": { "text": negative, "clip": clip_ref }
            }),
        );
        graph.insert(
            "4".into(),
            json!({
                "class_type": latent_class,
                "inputs": { "width": width, "height": height, "batch_size": 1 }
            }),
        );
        graph.insert(
            "5".into(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "seed": seed,
                    "steps": steps,
                    "cfg": cfg,
                    "sampler_name": sampler_name,
                    "scheduler": scheduler,
                    "denoise": 1.0,
                    "model": ["1", 0],
                    "positive": ["2", 0],
                    "negative": ["3", 0],
                    "latent_image": ["4", 0]
                }
            }),
        );
        graph.insert(
            "6".into(),
            json!({
                "class_type": "VAEDecode",
                "inputs": { "samples": ["5", 0], "vae": vae_ref }
            }),
        );
        graph.insert(
            "7".into(),
            json!({
                "class_type": "PreviewImage",
                "inputs": { "images": ["6", 0] }
            }),
        );

        if !clip1.is_empty() {
            let clip_node = if clip2.is_empty() {
                let effective_type = if clip_type_cfg.is_empty() { "stable_diffusion" } else { clip_type_cfg };
                json!({
                    "class_type": "CLIPLoader",
                    "inputs": { "clip_name": clip1, "type": effective_type }
                })
            } else {
                let effective_type = if clip_type_cfg.is_empty() { "flux" } else { clip_type_cfg };
                json!({
                    "class_type": "DualCLIPLoader",
                    "inputs": { "clip_name1": clip1, "clip_name2": clip2, "type": effective_type }
                })
            };
            graph.insert("8".into(), clip_node);
        }
        if !vae.is_empty() {
            graph.insert(
                "9".into(),
                json!({
                    "class_type": "VAELoader",
                    "inputs": { "vae_name": vae }
                }),
            );
        }
        return Ok(Value::Object(graph));
    }

    let (mut workflow, already_substituted, mut seen) = parse_workflow_template_json(
        &config.workflow_json,
        &prompt,
        &negative,
        resolved_checkpoint,
        seed,
        width,
        height,
        steps,
        cfg,
    )?;
    if !workflow.is_object() {
        return Err(LlmError::InvalidConfig(
            "ComfyUI のワークフロー JSON はオブジェクト形式である必要があります".into(),
        ));
    }

    if !already_substituted {
        substitute_placeholders(
            &mut workflow,
            &prompt,
            &negative,
            resolved_checkpoint,
            seed,
            width,
            height,
            steps,
            cfg,
            &mut seen,
        );
    }

    let Some(graph) = workflow.as_object_mut() else {
        return Err(LlmError::InvalidConfig(
            "ComfyUI のワークフロー JSON はオブジェクト形式である必要があります".into(),
        ));
    };
    const SAMPLER_TYPES: &[&str] = &[
        "KSampler",
        "KSamplerAdvanced",
        "SamplerCustom",
        "SamplerCustomAdvanced",
    ];
    let sampler_id = graph
        .iter()
        .find(|(_, node)| {
            node.get("class_type")
                .and_then(Value::as_str)
                .is_some_and(|ct| SAMPLER_TYPES.contains(&ct))
        })
        .map(|(id, _)| id.clone());

    if !seen.prompt {
        let Some(sampler_id) = sampler_id.as_deref() else {
            return Err(LlmError::InvalidConfig(
                "ワークフロー JSON に {{prompt}} プレースホルダまたは KSampler ノードが見つかりません".into(),
            ));
        };

        let (pos_link, neg_link) = {
            let sampler = graph.get(sampler_id).expect("sampler exists");
            let inputs = sampler.get("inputs").and_then(Value::as_object);
            let pos = inputs.and_then(|i| i.get("positive")).and_then(link_target_id);
            let neg = inputs.and_then(|i| i.get("negative")).and_then(link_target_id);
            (pos, neg)
        };

        let pos_node = pos_link.as_deref().and_then(|id| find_prompt_node_id(graph, id));
        let Some(pos_node) = pos_node else {
            return Err(LlmError::InvalidConfig(
                "KSampler の positive 接続先からテキストプロンプトノードを見つけられません（{{prompt}} を指定してください）".into(),
            ));
        };
        if !set_node_text_input(graph, &pos_node, &prompt) {
            return Err(LlmError::InvalidConfig(
                "positive プロンプトノードへテキストを注入できませんでした".into(),
            ));
        }

        if !negative.is_empty()
            && let Some(neg_node) = neg_link.as_deref().and_then(|id| find_prompt_node_id(graph, id))
            && neg_node != pos_node
        {
            set_node_text_input(graph, &neg_node, &negative);
        }
    }

    // A `{{prompt}}` template may pin a literal seed on purpose: replace it only when the request
    // names one. Raw API JSON (no `{{prompt}}`) always gets this request's seed.
    if !seen.seed
        && (!seen.prompt || req.seed.is_some())
        && let Some(sampler_id) = sampler_id.as_deref()
        && let Some(inputs) = graph
            .get_mut(sampler_id)
            .and_then(|n| n.get_mut("inputs"))
            .and_then(Value::as_object_mut)
    {
        if inputs.contains_key("seed") {
            inputs.insert("seed".into(), json!(seed));
        } else if inputs.contains_key("noise_seed") {
            inputs.insert("noise_seed".into(), json!(seed));
        }
    }

    if (req.width.is_some() && !seen.width) || (req.height.is_some() && !seen.height) {
        for node in graph.values_mut() {
            let is_empty_latent = node
                .get("class_type")
                .and_then(Value::as_str)
                .is_some_and(|ct| matches!(ct, "EmptyLatentImage" | "EmptySD3LatentImage"));
            if is_empty_latent
                && let Some(inputs) = node.get_mut("inputs").and_then(Value::as_object_mut)
            {
                if req.width.is_some() && !seen.width && inputs.get("width").is_some_and(Value::is_number) {
                    inputs.insert("width".into(), json!(width));
                }
                if req.height.is_some() && !seen.height && inputs.get("height").is_some_and(Value::is_number) {
                    inputs.insert("height".into(), json!(height));
                }
            }
        }
    }

    Ok(workflow)
}

#[derive(Clone)]
pub struct ComfyUiClient {
    remote_confirmed: bool,
    config: ComfyUiConfig,
    base_url: String,
    http: reqwest::Client,
}

impl ComfyUiClient {
    pub fn new(config: ComfyUiConfig) -> Result<Self, LlmError> {
        config.validate()?;
        let base_url = config.normalized_base_url()?;
        let http = shared_http_client(config.timeout_secs, config.is_loopback())?;
        Ok(Self {
            remote_confirmed: false,
            config,
            base_url,
            http,
        })
    }

    pub fn with_remote_confirmation(mut self) -> Self {
        self.remote_confirmed = true;
        self
    }

    pub fn config(&self) -> &ComfyUiConfig {
        &self.config
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn check_send_policy(&self) -> Result<(), LlmError> {
        match evaluate_comfyui_send_policy(&self.config, self.remote_confirmed, "") {
            SendDecision::Allowed => Ok(()),
            SendDecision::BlockedRemote { endpoint } | SendDecision::NeedsConfirmation { endpoint, .. } => {
                Err(LlmError::PolicyBlocked(endpoint))
            }
        }
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let key = self.config.api_key.trim();
        if key.is_empty() { req } else { req.bearer_auth(key) }
    }

    fn sanitize_text(&self, raw: &str) -> String {
        let key = self.config.api_key.trim();
        if key.is_empty() {
            raw.to_owned()
        } else {
            raw.replace(key, "<redacted>")
        }
    }

    fn http_error(&self, error: reqwest::Error) -> LlmError {
        LlmError::Http(self.sanitize_text(&error.to_string()))
    }

    fn parse_api_error(&self, status: u16, body: &str) -> LlmError {
        if let Ok(val) = serde_json::from_str::<Value>(body) {
            if let Some(msg) = val
                .get("error")
                .and_then(|e| e.get("message").or(Some(e)))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return LlmError::Api {
                    status,
                    message: decorate_comfy_error(self.sanitize_text(msg)),
                };
            }
            let detail = extract_content(&val);
            if !detail.is_empty() {
                return LlmError::Api {
                    status,
                    message: decorate_comfy_error(self.sanitize_text(&detail)),
                };
            }
        }
        let snippet: String = body.trim().chars().take(512).collect();
        let message = if snippet.is_empty() {
            format!("HTTPステータス {status}")
        } else {
            decorate_comfy_error(self.sanitize_text(&snippet))
        };
        LlmError::Api { status, message }
    }

    async fn fetch_object_info(
        &self,
        node_name: &str,
        allow_not_found: bool,
    ) -> Result<Option<Value>, LlmError> {
        let url = format!("{}/object_info/{node_name}", self.base_url);
        let resp = self
            .apply_auth(self.http.get(&url))
            .send()
            .await
            .map_err(|e| self.http_error(e))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| self.http_error(e))?;
        if allow_not_found && status.as_u16() == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(self.parse_api_error(status.as_u16(), &body));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| LlmError::Parse(format!("ComfyUI /object_info の解析に失敗しました: {e}")))?;
        Ok(Some(parsed))
    }

    pub async fn list_checkpoints(&self) -> Result<Vec<String>, LlmError> {
        self.check_send_policy()?;
        let parsed = self
            .fetch_object_info("CheckpointLoaderSimple", false)
            .await?
            .unwrap_or(Value::Null);
        Ok(extract_object_info_choices(
            &parsed,
            "CheckpointLoaderSimple",
            "ckpt_name",
        ))
    }

    async fn list_unets(&self) -> Result<Vec<String>, LlmError> {
        self.check_send_policy()?;
        let parsed = self
            .fetch_object_info("UNETLoader", false)
            .await?
            .unwrap_or(Value::Null);
        Ok(extract_object_info_choices(&parsed, "UNETLoader", "unet_name"))
    }

    pub async fn list_models(&self) -> Result<ComfyModelCatalog, LlmError> {
        self.check_send_policy()?;
        let mut catalog = ComfyModelCatalog::default();
        if let Some(v) = self.fetch_object_info("CheckpointLoaderSimple", true).await? {
            catalog.checkpoints = extract_object_info_choices(&v, "CheckpointLoaderSimple", "ckpt_name");
        }
        if let Some(v) = self.fetch_object_info("UNETLoader", true).await? {
            catalog.unets = extract_object_info_choices(&v, "UNETLoader", "unet_name");
            catalog.unet_weight_dtypes = extract_object_info_choices(&v, "UNETLoader", "weight_dtype");
        }
        if let Some(v) = self.fetch_object_info("CLIPLoader", true).await? {
            catalog.clips = extract_object_info_choices(&v, "CLIPLoader", "clip_name");
            catalog.clip_types = extract_object_info_choices(&v, "CLIPLoader", "type");
        }
        if let Some(v) = self.fetch_object_info("DualCLIPLoader", true).await? {
            catalog.dual_clip_types = extract_object_info_choices(&v, "DualCLIPLoader", "type");
            if catalog.clips.is_empty() {
                catalog.clips = extract_object_info_choices(&v, "DualCLIPLoader", "clip_name1");
            }
        }
        if let Some(v) = self.fetch_object_info("VAELoader", true).await? {
            catalog.vaes = extract_object_info_choices(&v, "VAELoader", "vae_name");
        }
        if let Some(v) = self.fetch_object_info("KSampler", true).await? {
            catalog.samplers = extract_object_info_choices(&v, "KSampler", "sampler_name");
            catalog.schedulers = extract_object_info_choices(&v, "KSampler", "scheduler");
        }
        Ok(catalog)
    }

    pub async fn test_connection(&self) -> ComfyConnectionTestResult {
        let started = Instant::now();
        if let Err(err) = self.check_send_policy() {
            return ComfyConnectionTestResult {
                ok: false,
                elapsed_ms: 0,
                comfyui_version: None,
                device_name: None,
                checkpoints: Vec::new(),
                error: Some(err.to_string()),
            };
        }
        let stats_url = format!("{}/system_stats", self.base_url);
        let stats_res = match self.apply_auth(self.http.get(&stats_url)).send().await {
            Ok(resp) => {
                let status = resp.status();
                match resp.text().await {
                    Ok(body) if status.is_success() => serde_json::from_str::<Value>(&body)
                        .map_err(|e| LlmError::Parse(format!("ComfyUI /system_stats の解析に失敗しました: {e}"))),
                    Ok(body) => Err(self.parse_api_error(status.as_u16(), &body)),
                    Err(e) => Err(self.http_error(e)),
                }
            }
            Err(e) => Err(self.http_error(e)),
        };
        let elapsed_ms = started.elapsed().as_millis() as u64;
        match stats_res {
            Ok(stats) => {
                let comfyui_version = stats
                    .get("system")
                    .and_then(|s| s.get("comfyui_version"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let device_name = stats
                    .get("devices")
                    .and_then(Value::as_array)
                    .and_then(|d| d.first())
                    .and_then(|d| d.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let checkpoints = self.list_checkpoints().await.unwrap_or_default();
                ComfyConnectionTestResult {
                    ok: true,
                    elapsed_ms,
                    comfyui_version,
                    device_name,
                    checkpoints,
                    error: None,
                }
            }
            Err(err) => ComfyConnectionTestResult {
                ok: false,
                elapsed_ms,
                comfyui_version: None,
                device_name: None,
                checkpoints: Vec::new(),
                error: Some(err.to_string()),
            },
        }
    }

    async fn best_effort_interrupt(&self) {
        if self.check_send_policy().is_err() {
            return;
        }
        let url = format!("{}/interrupt", self.base_url);
        let _ = self
            .apply_auth(self.http.post(&url))
            .timeout(Duration::from_secs(2))
            .send()
            .await;
    }

    async fn best_effort_free_vram(&self) {
        if self.check_send_policy().is_err() {
            return;
        }
        let url = format!("{}/free", self.base_url);
        let _ = self
            .apply_auth(self.http.post(&url))
            .json(&json!({ "unload_models": true, "free_memory": true }))
            .timeout(Duration::from_secs(3))
            .send()
            .await;
    }

    pub async fn generate(
        &self,
        req: &ComfyGenerateRequest,
        cancel: Option<&CancelToken>,
        mut on_progress: impl FnMut(ComfyProgress),
    ) -> Result<ComfyGeneratedImage, LlmError> {
        let started = Instant::now();
        self.check_send_policy()?;

        let resolved_checkpoint = if let Some(c) = req
            .checkpoint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            c.to_owned()
        } else {
            match self.config.loader_mode {
                ComfyLoaderMode::Checkpoint => {
                    if !self.config.checkpoint.trim().is_empty() {
                        self.config.checkpoint.trim().to_owned()
                    } else if self.config.workflow_json.trim().is_empty() {
                        cancellable(cancel, self.list_checkpoints())
                            .await?
                            .into_iter()
                            .next()
                            .ok_or_else(|| {
                                LlmError::InvalidConfig(
                                    "ComfyUI に利用可能なチェックポイントが見つかりません。設定画面で指定してください".into(),
                                )
                            })?
                    } else {
                        String::new()
                    }
                }
                ComfyLoaderMode::Unet => {
                    if !self.config.unet_name.trim().is_empty() {
                        self.config.unet_name.trim().to_owned()
                    } else if self.config.workflow_json.trim().is_empty() {
                        cancellable(cancel, self.list_unets())
                            .await?
                            .into_iter()
                            .next()
                            .ok_or_else(|| {
                                LlmError::InvalidConfig(
                                    "ComfyUI に利用可能な拡散モデル（UNET）が見つかりません。設定画面で指定してください".into(),
                                )
                            })?
                    } else {
                        String::new()
                    }
                }
            }
        };

        let mut effective_config;
        let active_config = if self.config.workflow_json.trim().is_empty() {
            let need_ext = (self.config.loader_mode == ComfyLoaderMode::Unet
                && (self.config.clip_name.trim().is_empty() || self.config.vae_name.trim().is_empty()))
                || (self.config.loader_mode == ComfyLoaderMode::Checkpoint
                    && self.config.clip_name.trim().is_empty()
                    && self.config.vae_name.trim().is_empty()
                    && needs_external_components(&resolved_checkpoint));
            if need_ext {
                let catalog = cancellable(cancel, self.list_models()).await?;
                let suggestion = suggest_comfy_preset(self.config.loader_mode, &resolved_checkpoint, &catalog);
                effective_config = self.config.clone();
                if suggestion.matched {
                    let clip_was_empty = effective_config.clip_name.trim().is_empty();
                    let vae_was_empty = effective_config.vae_name.trim().is_empty();
                    if clip_was_empty && !suggestion.clip_name.is_empty() {
                        effective_config.clip_name = suggestion.clip_name;
                        if effective_config.clip_name2.trim().is_empty() && !suggestion.clip_name2.is_empty() {
                            effective_config.clip_name2 = suggestion.clip_name2;
                        }
                        if effective_config.clip_type.trim().is_empty() && !suggestion.clip_type.is_empty() {
                            effective_config.clip_type = suggestion.clip_type;
                        }
                    }
                    if vae_was_empty && !suggestion.vae_name.is_empty() {
                        effective_config.vae_name = suggestion.vae_name;
                    }
                    if clip_was_empty
                        && vae_was_empty
                        && effective_config.latent_type == ComfyLatentType::Standard
                        && suggestion.latent_type == ComfyLatentType::Sd3
                    {
                        effective_config.latent_type = suggestion.latent_type;
                    }
                }
                &effective_config
            } else {
                &self.config
            }
        } else {
            &self.config
        };

        let seed = resolve_seed(req.seed);
        let workflow = build_workflow_prompt(active_config, req, &resolved_checkpoint, seed)?;
        let client_id = format!("emuera-{}", resolve_seed(None));

        let prompt_url = format!("{}/prompt", self.base_url);
        let prompt_resp = cancellable(
            cancel,
            async {
                self.apply_auth(self.http.post(&prompt_url))
                    .json(&json!({ "prompt": workflow, "client_id": client_id }))
                    .send()
                    .await
                    .map_err(|e| self.http_error(e))
            },
        )
        .await?;

        let status = prompt_resp.status();
        let body = cancellable(cancel, async {
            prompt_resp.text().await.map_err(|e| self.http_error(e))
        })
        .await?;
        if !status.is_success() {
            return Err(self.parse_api_error(status.as_u16(), &body));
        }
        let queued: Value = serde_json::from_str(&body)
            .map_err(|e| LlmError::Parse(format!("ComfyUI /prompt の解析に失敗しました: {e}")))?;
        if let Some(err_val) = queued.get("error").filter(|v| !v.is_null()) {
            let msg = err_val
                .get("message")
                .and_then(Value::as_str)
                .or_else(|| err_val.as_str())
                .map(str::to_owned)
                .unwrap_or_else(|| err_val.to_string());
            return Err(LlmError::Api {
                status: 400,
                message: self.sanitize_text(&msg),
            });
        }
        if queued
            .get("node_errors")
            .and_then(Value::as_object)
            .is_some_and(|m| !m.is_empty())
        {
            return Err(LlmError::Api {
                status: 400,
                message: self.sanitize_text(&format!("ComfyUI ノードエラー: {}", queued["node_errors"])),
            });
        }
        let prompt_id = queued
            .get("prompt_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| LlmError::Parse("ComfyUI /prompt の応答に prompt_id がありません".into()))?
            .to_owned();
        if !is_valid_prompt_id(&prompt_id) {
            return Err(LlmError::Parse("ComfyUI /prompt の応答の prompt_id が不正です".into()));
        }

        on_progress(ComfyProgress {
            stage: "queued".into(),
            message: "ComfyUI で画像を生成中…".into(),
        });

        let timeout = Duration::from_secs(self.config.timeout_secs);
        let mut history_url = reqwest::Url::parse(&self.base_url)
            .map_err(|e| LlmError::InvalidConfig(format!("ComfyUI /history URL の組み立てに失敗しました: {e}")))?;
        history_url
            .path_segments_mut()
            .map_err(|()| LlmError::InvalidConfig("ComfyUI /history URL の組み立てに失敗しました".into()))?
            .push("history")
            .push(&prompt_id);
        let mut reported_running = false;

        let image_ref = loop {
            if let Some(err) = cancel.and_then(CancelToken::error) {
                self.best_effort_interrupt().await;
                return Err(err);
            }
            if started.elapsed() >= timeout {
                self.best_effort_interrupt().await;
                return Err(LlmError::Http("ComfyUI の画像生成がタイムアウトしました".into()));
            }

            let hist_res = cancellable(
                cancel,
                async {
                    let resp = self
                        .apply_auth(self.http.get(history_url.clone()))
                        .send()
                        .await
                        .map_err(|e| self.http_error(e))?;
                    let st = resp.status();
                    let text = resp.text().await.map_err(|e| self.http_error(e))?;
                    Ok::<_, LlmError>((st, text))
                },
            )
            .await;

            let (st, hist_body) = match hist_res {
                Ok(pair) => pair,
                Err(err @ (LlmError::Cancelled | LlmError::Preempted)) => {
                    self.best_effort_interrupt().await;
                    return Err(err);
                }
                Err(err) => return Err(err),
            };
            if !st.is_success() {
                return Err(self.parse_api_error(st.as_u16(), &hist_body));
            }
            let hist_val: Value = serde_json::from_str(&hist_body)
                .map_err(|e| LlmError::Parse(format!("ComfyUI /history の解析に失敗しました: {e}")))?;

            if let Some(entry) = hist_val.get(&prompt_id) {
                if let Some(err_msg) = extract_history_error(entry) {
                    return Err(LlmError::Api {
                        status: 500,
                        message: self.sanitize_text(&err_msg),
                    });
                }
                if let Some(found) = extract_output_image(entry)? {
                    break found;
                }
                let completed = entry
                    .get("status")
                    .and_then(|s| s.get("completed"))
                    .and_then(Value::as_bool)
                    == Some(true);
                if completed {
                    return Err(LlmError::Parse(
                        "ComfyUI の出力に画像が含まれていません（SaveImage / PreviewImage ノードを確認してください）".into(),
                    ));
                }
            }

            if !reported_running {
                reported_running = true;
                on_progress(ComfyProgress {
                    stage: "running".into(),
                    message: "ComfyUI で画像を生成中…".into(),
                });
            }

            let wait_res = cancellable(cancel, async {
                tokio::time::sleep(HISTORY_POLL_INTERVAL).await;
                Ok(())
            })
            .await;
            if let Err(err @ (LlmError::Cancelled | LlmError::Preempted)) = wait_res {
                self.best_effort_interrupt().await;
                return Err(err);
            }
        };

        on_progress(ComfyProgress {
            stage: "fetching".into(),
            message: "生成画像を取得中…".into(),
        });

        let (filename, subfolder, img_type) = image_ref;
        let view_url = reqwest::Url::parse_with_params(
            &format!("{}/view", self.base_url),
            &[
                ("filename", filename.as_str()),
                ("subfolder", subfolder.as_str()),
                ("type", img_type.as_str()),
            ],
        )
        .map_err(|e| LlmError::InvalidConfig(format!("ComfyUI /view URL の組み立てに失敗しました: {e}")))?;
        let download_res = cancellable(cancel, async {
            let mut resp = self
                .apply_auth(self.http.get(view_url))
                .send()
                .await
                .map_err(|e| self.http_error(e))?;
            let st = resp.status();
            if !st.is_success() {
                let text = resp.text().await.map_err(|e| self.http_error(e))?;
                return Err(self.parse_api_error(st.as_u16(), &text));
            }
            if let Some(len) = resp.content_length()
                && len as usize > MAX_COMFY_IMAGE_BYTES
            {
                return Err(LlmError::Parse(format!(
                    "ComfyUI の画像サイズが上限 ({MAX_COMFY_IMAGE_BYTES} B) を超えています"
                )));
            }
            let header_mime = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.split(';').next().unwrap_or_default().trim().to_owned());
            let mut bytes = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(|e| self.http_error(e))? {
                if bytes.len() + chunk.len() > MAX_COMFY_IMAGE_BYTES {
                    return Err(LlmError::Parse(format!(
                        "ComfyUI の画像サイズが上限 ({MAX_COMFY_IMAGE_BYTES} B) を超えています"
                    )));
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok((bytes, header_mime))
        })
        .await;

        let (bytes, header_mime) = match download_res {
            Ok(pair) => pair,
            Err(err @ (LlmError::Cancelled | LlmError::Preempted)) => {
                self.best_effort_interrupt().await;
                return Err(err);
            }
            Err(err) => return Err(err),
        };

        if self.config.free_vram_after {
            self.best_effort_free_vram().await;
        }

        let mime_type = detect_image_mime(&bytes)
            .map(str::to_owned)
            .or_else(|| header_mime.filter(|m| m.starts_with("image/")))
            .unwrap_or_else(|| "image/png".to_owned());

        Ok(ComfyGeneratedImage {
            bytes,
            mime_type,
            filename,
            prompt_id,
            seed,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

fn extract_object_info_choices(parsed: &Value, node_name: &str, field: &str) -> Vec<String> {
    let Some(input) = parsed.get(node_name).and_then(|n| n.get("input")) else {
        return Vec::new();
    };
    let spec = input
        .get("required")
        .and_then(|r| r.get(field))
        .or_else(|| input.get("optional").and_then(|o| o.get(field)));
    let Some(arr) = spec.and_then(Value::as_array) else {
        return Vec::new();
    };
    let candidates = if let Some(list) = arr.first().and_then(Value::as_array) {
        list
    } else if arr.first().and_then(Value::as_str) == Some("COMBO")
        && let Some(opts) = arr.get(1).and_then(|o| o.get("options")).and_then(Value::as_array)
    {
        opts
    } else {
        arr
    };
    candidates
        .iter()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Classifies a ComfyUI failure: timeout, connection refused, a missing model / custom node
/// (`value_not_in_list`, unknown `class_type`, …) or another API error.
pub fn classify_comfy_error(err: &LlmError) -> LlmErrorKind {
    let kind = err.kind();
    let message = match err {
        LlmError::Api { message, .. } | LlmError::InvalidConfig(message) | LlmError::Parse(message) => message,
        _ => return kind,
    };
    if matches!(kind, LlmErrorKind::Timeout | LlmErrorKind::Unauthorized | LlmErrorKind::RateLimited) {
        return kind;
    }
    if is_comfy_missing_resource(message) {
        LlmErrorKind::ModelNotFound
    } else {
        kind
    }
}

fn is_comfy_missing_resource(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("value_not_in_list")
        || lower.contains("value not in list")
        || lower.contains("not in list")
        || (lower.contains("node") && (lower.contains("does not exist") || lower.contains("not found")))
        || lower.contains("missing_node_type")
        || lower.contains("cannot execute because")
        || lower.contains("unknown class_type")
        || (lower.contains("model") && lower.contains("not found"))
        || message.contains("見つかりません")
}

fn decorate_comfy_error(msg: String) -> String {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("clip input is invalid") && lower.contains("none") {
        format!(
            "{msg}\nヒント: 選択したチェックポイントに CLIP が同梱されていない可能性があります（Anima / Flux 等）。「ComfyUI 画像生成設定」で外部 CLIP / 外部 VAE を指定するか、CLIP 同梱のチェックポイント（SDXL / Illustrious 等）を選択してください。"
        )
    } else if lower.contains("vae input is invalid") && lower.contains("none") {
        format!(
            "{msg}\nヒント: 選択したチェックポイントに VAE が同梱されていない可能性があります。「ComfyUI 画像生成設定」で外部 VAE を指定してください。"
        )
    } else {
        msg
    }
}

fn extract_history_error(entry: &Value) -> Option<String> {
    let status = entry.get("status")?;
    if status.get("status_str").and_then(Value::as_str) != Some("error") {
        return None;
    }
    if let Some(msgs) = status.get("messages").and_then(Value::as_array) {
        for item in msgs {
            if let Some(arr) = item.as_array()
                && arr.first().and_then(Value::as_str) == Some("execution_error")
                && let Some(detail) = arr.get(1)
                && let Some(exc) = detail.get("exception_message").and_then(Value::as_str)
            {
                return Some(decorate_comfy_error(exc.trim().to_owned()));
            }
        }
    }
    Some("ComfyUI ワークフローの実行中にエラーが発生しました".to_owned())
}

fn is_valid_prompt_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '/' | '\\' | '?' | '#' | '%')
        })
}

fn is_safe_filename(name: &str) -> bool {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return false;
    }
    let mut components = std::path::Path::new(name).components();
    matches!(components.next(), Some(std::path::Component::Normal(_))) && components.next().is_none()
}

fn is_safe_subfolder(subfolder: &str) -> bool {
    if subfolder.is_empty() {
        return true;
    }
    if subfolder.chars().any(|c| c.is_control() || c == ':') {
        return false;
    }
    // ComfyUI on Windows reports nested folders with backslashes (`os.path.normpath`).
    subfolder
        .split(['/', '\\'])
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn extract_output_image(entry: &Value) -> Result<Option<(String, String, String)>, LlmError> {
    let Some(outputs) = entry.get("outputs").and_then(Value::as_object) else {
        return Ok(None);
    };
    let mut fallback: Option<(String, String, String)> = None;
    for node_out in outputs.values() {
        let Some(images) = node_out.get("images").and_then(Value::as_array) else {
            continue;
        };
        for img in images {
            let Some(filename) = img
                .get("filename")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !is_safe_filename(filename) {
                return Err(LlmError::Parse("ComfyUI の出力ファイル名が不正です".into()));
            }
            let subfolder = img
                .get("subfolder")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            if !is_safe_subfolder(&subfolder) {
                return Err(LlmError::Parse("ComfyUI の出力サブフォルダ名が不正です".into()));
            }
            let img_type = img
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("output")
                .to_owned();
            if img_type == "output" {
                return Ok(Some((filename.to_owned(), subfolder, img_type)));
            }
            if fallback.is_none() {
                fallback = Some((filename.to_owned(), subfolder, img_type));
            }
        }
    }
    Ok(fallback)
}

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comfyui_config_defaults_and_serde_roundtrip() {
        let parsed: ComfyUiConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, ComfyUiConfig::default());
        assert!(!parsed.enabled);
        assert_eq!(parsed.base_url, "http://127.0.0.1:8188");
        assert!(parsed.is_loopback());
        assert!(parsed.validate().is_ok());

        let with_secret = ComfyUiConfig {
            api_key: "secret-key-99".into(),
            ..ComfyUiConfig::default()
        };
        let dbg = format!("{with_secret:?}");
        assert!(!dbg.contains("secret-key-99"));
        assert!(dbg.contains("<redacted>"));
    }

    #[test]
    fn comfyui_config_validates_bounds_and_workflow_json() {
        assert!(ComfyUiConfig { timeout_secs: 4, ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig { width: 32, ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig { height: 5000, ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig { steps: 0, ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig { cfg: 35.0, ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig { workflow_json: "{not json".into(), ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig { workflow_json: "[1, 2]".into(), ..Default::default() }.validate().is_err());
        assert!(ComfyUiConfig {
            workflow_json: r#"{"1":{"inputs":{"seed": {{seed}}, "text": "{{prompt}}"}}}"#.into(),
            ..Default::default()
        }.validate().is_ok());
    }

    #[test]
    fn build_workflow_substitutes_placeholders_and_preserves_escaping() {
        let cfg = ComfyUiConfig {
            style_prefix: "masterpiece".into(),
            workflow_json: r#"{
              "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "{{checkpoint}}"}},
              "2": {"class_type": "CLIPTextEncode", "inputs": {"text": "{{prompt}}"}},
              "3": {"class_type": "CLIPTextEncode", "inputs": {"text": "neg: {{negative}}"}},
              "4": {"class_type": "EmptyLatentImage", "inputs": {"width": "{{width}}", "height": "{{height}}"}},
              "5": {"class_type": "KSampler", "inputs": {"seed": "{{seed}}", "steps": "{{steps}}", "cfg": "{{cfg}}"}}
            }"#.into(),
            ..Default::default()
        };
        let req = ComfyGenerateRequest {
            prompt: "1girl, \"cafe\"\nwarm light".into(),
            negative: Some("bad_hands".into()),
            width: Some(832),
            height: Some(1216),
            steps: Some(28),
            cfg: Some(5.5),
            ..Default::default()
        };
        let built = build_workflow_prompt(&cfg, &req, "model.safetensors", 424242).unwrap();
        assert_eq!(built["1"]["inputs"]["ckpt_name"], "model.safetensors");
        assert_eq!(built["2"]["inputs"]["text"], "masterpiece, 1girl, \"cafe\"\nwarm light");
        assert_eq!(built["3"]["inputs"]["text"], "neg: bad_hands");
        assert_eq!(built["4"]["inputs"]["width"], 832);
        assert_eq!(built["4"]["inputs"]["height"], 1216);
        assert_eq!(built["5"]["inputs"]["seed"], 424242);
        assert_eq!(built["5"]["inputs"]["steps"], 28);
        assert_eq!(built["5"]["inputs"]["cfg"], 5.5);
    }

    #[test]
    fn build_workflow_auto_injects_into_raw_ksampler_graph() {
        let cfg = ComfyUiConfig {
            workflow_json: r#"{
              "3": {"class_type": "KSampler", "inputs": {"seed": 1, "positive": ["6", 0], "negative": ["7", 0]}},
              "5": {"class_type": "EmptyLatentImage", "inputs": {"width": 512, "height": 512}},
              "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "old positive"}},
              "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "old negative"}}
            }"#.into(),
            ..Default::default()
        };
        let req = ComfyGenerateRequest {
            prompt: "coffee shop interior".into(),
            width: Some(1024),
            height: Some(768),
            ..Default::default()
        };
        let built = build_workflow_prompt(&cfg, &req, "", 998877).unwrap();
        assert_eq!(built["6"]["inputs"]["text"], "coffee shop interior");
        assert_eq!(built["7"]["inputs"]["text"], cfg.default_negative);
        assert_eq!(built["3"]["inputs"]["seed"], 998877);
        assert_eq!(built["5"]["inputs"]["width"], 1024);
        assert_eq!(built["5"]["inputs"]["height"], 768);
    }

    #[test]
    fn comfyui_config_validates_unet_weight_dtype_and_legacy_defaults() {
        let parsed: ComfyUiConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.loader_mode, ComfyLoaderMode::Checkpoint);
        assert_eq!(parsed.unet_weight_dtype, "default");
        assert_eq!(parsed.latent_type, ComfyLatentType::Standard);
        assert_eq!(parsed.sampler_name, "euler");
        assert_eq!(parsed.scheduler, "normal");

        for valid in ["", "default", "fp8_e4m3fn", "fp8_e4m3fn_fast", "fp8_e5m2"] {
            assert!(
                ComfyUiConfig {
                    unet_weight_dtype: valid.into(),
                    ..Default::default()
                }
                .validate()
                .is_ok(),
                "{valid}"
            );
        }
        assert!(
            ComfyUiConfig {
                unet_weight_dtype: "int4".into(),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn build_workflow_supports_checkpoint_external_clip_vae_and_unet_dual_clip() {
        // Default checkpoint mode keeps exact nodes "1".."7" without "8"/"9"
        let base_cfg = ComfyUiConfig {
            checkpoint: "illustrious.safetensors".into(),
            ..Default::default()
        };
        let req = ComfyGenerateRequest {
            prompt: "1girl, cafe".into(),
            ..Default::default()
        };
        let plain = build_workflow_prompt(&base_cfg, &req, "illustrious.safetensors", 11).unwrap();
        let obj = plain.as_object().unwrap();
        assert_eq!(obj.len(), 7);
        assert_eq!(plain["1"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(plain["2"]["inputs"]["clip"], json!(["1", 1]));
        assert_eq!(plain["4"]["class_type"], "EmptyLatentImage");
        assert_eq!(plain["6"]["inputs"]["vae"], json!(["1", 2]));
        assert_eq!(plain["7"]["class_type"], "PreviewImage");

        // Checkpoint + external single CLIPLoader + VAELoader + EmptyLatentImage (Anima)
        let anima_cfg = ComfyUiConfig {
            loader_mode: ComfyLoaderMode::Checkpoint,
            checkpoint: r"ANIMA\JANIMA29b_V1.1_bf16.safetensors".into(),
            clip_name: "JANIMA_v10_txt.safetensors".into(),
            clip_type: "stable_diffusion".into(),
            vae_name: "qwen_image_vae.safetensors".into(),
            latent_type: ComfyLatentType::Standard,
            sampler_name: "er_sde".into(),
            scheduler: "simple".into(),
            ..Default::default()
        };
        let anima = build_workflow_prompt(&anima_cfg, &req, r"ANIMA\JANIMA29b_V1.1_bf16.safetensors", 22).unwrap();
        assert_eq!(anima["1"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(anima["8"]["class_type"], "CLIPLoader");
        assert_eq!(anima["8"]["inputs"]["clip_name"], "JANIMA_v10_txt.safetensors");
        assert_eq!(anima["8"]["inputs"]["type"], "stable_diffusion");
        assert_eq!(anima["9"]["class_type"], "VAELoader");
        assert_eq!(anima["9"]["inputs"]["vae_name"], "qwen_image_vae.safetensors");
        assert_eq!(anima["2"]["inputs"]["clip"], json!(["8", 0]));
        assert_eq!(anima["3"]["inputs"]["clip"], json!(["8", 0]));
        assert_eq!(anima["4"]["class_type"], "EmptyLatentImage");
        assert_eq!(anima["5"]["inputs"]["sampler_name"], "er_sde");
        assert_eq!(anima["5"]["inputs"]["scheduler"], "simple");
        assert_eq!(anima["6"]["inputs"]["vae"], json!(["9", 0]));

        // Qwen-Image UNETLoader + CLIPLoader(qwen_image) + VAELoader + EmptySD3LatentImage
        let qwen_cfg = ComfyUiConfig {
            loader_mode: ComfyLoaderMode::Unet,
            unet_name: "qwen_image_edit_2511_fp8mixed.safetensors".into(),
            clip_name: "qwen_2.5_vl_7b_fp8_scaled.safetensors".into(),
            clip_type: "qwen_image".into(),
            vae_name: "qwen_image_vae.safetensors".into(),
            latent_type: ComfyLatentType::Sd3,
            sampler_name: "euler".into(),
            scheduler: "simple".into(),
            ..Default::default()
        };
        let qwen = build_workflow_prompt(&qwen_cfg, &req, "qwen_image_edit_2511_fp8mixed.safetensors", 25).unwrap();
        assert_eq!(qwen["1"]["class_type"], "UNETLoader");
        assert_eq!(qwen["8"]["class_type"], "CLIPLoader");
        assert_eq!(qwen["8"]["inputs"]["type"], "qwen_image");
        assert_eq!(qwen["4"]["class_type"], "EmptySD3LatentImage");

        // UNETLoader + DualCLIPLoader + VAELoader + EmptySD3LatentImage (Flux)
        let flux_cfg = ComfyUiConfig {
            loader_mode: ComfyLoaderMode::Unet,
            unet_name: r"flux\flux1-dev.safetensors".into(),
            unet_weight_dtype: "fp8_e4m3fn".into(),
            clip_name: "clip_l.safetensors".into(),
            clip_name2: "t5xxl_fp8_e4m3fn.safetensors".into(),
            vae_name: "ae.safetensors".into(),
            latent_type: ComfyLatentType::Sd3,
            ..Default::default()
        };
        let flux = build_workflow_prompt(&flux_cfg, &req, r"flux\flux1-dev.safetensors", 33).unwrap();
        assert_eq!(flux["1"]["class_type"], "UNETLoader");
        assert_eq!(flux["1"]["inputs"]["unet_name"], r"flux\flux1-dev.safetensors");
        assert_eq!(flux["1"]["inputs"]["weight_dtype"], "fp8_e4m3fn");
        assert_eq!(flux["8"]["class_type"], "DualCLIPLoader");
        assert_eq!(flux["8"]["inputs"]["clip_name1"], "clip_l.safetensors");
        assert_eq!(flux["8"]["inputs"]["clip_name2"], "t5xxl_fp8_e4m3fn.safetensors");
        assert_eq!(flux["8"]["inputs"]["type"], "flux");
        assert_eq!(flux["9"]["class_type"], "VAELoader");
        assert_eq!(flux["9"]["inputs"]["vae_name"], "ae.safetensors");
        assert_eq!(flux["4"]["class_type"], "EmptySD3LatentImage");
    }

    #[test]
    fn build_workflow_validates_external_clip_vae_and_decorates_none_error() {
        let req = ComfyGenerateRequest {
            prompt: "tea".into(),
            ..Default::default()
        };
        let missing_clip = ComfyUiConfig {
            loader_mode: ComfyLoaderMode::Unet,
            unet_name: "model.safetensors".into(),
            vae_name: "ae.safetensors".into(),
            ..Default::default()
        };
        let err_clip = build_workflow_prompt(&missing_clip, &req, "model.safetensors", 1).unwrap_err();
        assert!(matches!(err_clip, LlmError::InvalidConfig(m) if m.contains("外部 CLIP")));

        let missing_vae = ComfyUiConfig {
            loader_mode: ComfyLoaderMode::Unet,
            unet_name: "model.safetensors".into(),
            clip_name: "clip.safetensors".into(),
            ..Default::default()
        };
        let err_vae = build_workflow_prompt(&missing_vae, &req, "model.safetensors", 1).unwrap_err();
        assert!(matches!(err_vae, LlmError::InvalidConfig(m) if m.contains("外部 VAE")));

        let clip2_without_clip1 = ComfyUiConfig {
            checkpoint: "ckpt.safetensors".into(),
            clip_name2: "t5xxl.safetensors".into(),
            ..Default::default()
        };
        let err_clip2 = build_workflow_prompt(&clip2_without_clip1, &req, "ckpt.safetensors", 1).unwrap_err();
        assert!(matches!(err_clip2, LlmError::InvalidConfig(m) if m.contains("CLIP 1")));

        let hinted = decorate_comfy_error("ERROR: clip input is invalid: None".into());
        assert!(hinted.contains("外部 CLIP / 外部 VAE"));
    }

    #[test]
    fn suggest_comfy_preset_detects_families_and_matches_live_catalog() {
        let catalog = ComfyModelCatalog {
            checkpoints: vec![
                r"ANIMA\JANIMA29b_V1.1_bf16.safetensors".into(),
                r"ANIMA\miaomiaoHarem_29BBETA11_bf16.safetensors".into(),
                r"illustrious\waiIllustriousSDXL_v170.safetensors".into(),
            ],
            unets: vec![
                r"ANIMA\miaomiaoHarem_anima12.safetensors".into(),
                r"ANIMA\anima-turbo-v1.2.safetensors".into(),
                r"flux\flux1-dev.safetensors".into(),
                "z_image_turbo_bf16.safetensors".into(),
                "qwen_image_edit_2511_fp8mixed.safetensors".into(),
                "wan2.1_t2v_14B_bf16.safetensors".into(),
            ],
            clips: vec![
                "JANIMA_v10_txt.safetensors".into(),
                "clip_l.safetensors".into(),
                "miaomiaoHarem_anima12_txt.safetensors".into(),
                "qwen_2.5_vl_7b_fp8_scaled.safetensors".into(),
                "qwen_3_06b_base.safetensors".into(),
                "qwen_3_4b.safetensors".into(),
                "t5xxl_fp8_e4m3fn.safetensors".into(),
            ],
            vaes: vec!["ae.safetensors".into(), "qwen_image_vae.safetensors".into()],
            samplers: vec!["euler".into(), "er_sde".into(), "res_multistep".into()],
            schedulers: vec!["normal".into(), "simple".into()],
            ..Default::default()
        };

        // Anima JANIMA picks derivative *_txt + stable_diffusion + qwen_image_vae + Standard
        let janima = suggest_comfy_preset(
            ComfyLoaderMode::Checkpoint,
            r"ANIMA\JANIMA29b_V1.1_bf16.safetensors",
            &catalog,
        );
        assert!(janima.matched);
        assert_eq!(janima.family, "anima");
        assert_eq!(janima.clip_name, "JANIMA_v10_txt.safetensors");
        assert_eq!(janima.clip_type, "stable_diffusion");
        assert_eq!(janima.vae_name, "qwen_image_vae.safetensors");
        assert_eq!(janima.latent_type, ComfyLatentType::Standard);
        assert_eq!(janima.sampler_name, "er_sde");
        assert_eq!(janima.scheduler, "simple");
        assert_eq!(janima.steps, Some(30));
        assert_eq!(janima.cfg, Some(4.0));

        // miaomiaoHarem_anima12 matches its dedicated _txt, whereas miaomiaoHarem_29BBETA11 falls back to qwen_3_06b_base
        let mh12 = suggest_comfy_preset(
            ComfyLoaderMode::Unet,
            r"ANIMA\miaomiaoHarem_anima12.safetensors",
            &catalog,
        );
        assert_eq!(mh12.clip_name, "miaomiaoHarem_anima12_txt.safetensors");
        let mh29 = suggest_comfy_preset(
            ComfyLoaderMode::Checkpoint,
            r"ANIMA\miaomiaoHarem_29BBETA11_bf16.safetensors",
            &catalog,
        );
        assert_eq!(mh29.clip_name, "qwen_3_06b_base.safetensors");

        let turbo = suggest_comfy_preset(
            ComfyLoaderMode::Unet,
            r"ANIMA\anima-turbo-v1.2.safetensors",
            &catalog,
        );
        assert_eq!(turbo.steps, Some(10));
        assert_eq!(turbo.cfg, Some(2.0));

        let flux = suggest_comfy_preset(ComfyLoaderMode::Unet, r"flux\flux1-dev.safetensors", &catalog);
        assert!(flux.matched);
        assert_eq!(flux.family, "flux");
        assert_eq!(flux.clip_name, "clip_l.safetensors");
        assert_eq!(flux.clip_name2, "t5xxl_fp8_e4m3fn.safetensors");
        assert_eq!(flux.clip_type, "flux");
        assert_eq!(flux.vae_name, "ae.safetensors");
        assert_eq!(flux.latent_type, ComfyLatentType::Sd3);
        assert_eq!(flux.steps, Some(20));
        assert_eq!(flux.cfg, Some(1.0));

        let zimg = suggest_comfy_preset(ComfyLoaderMode::Unet, "z_image_turbo_bf16.safetensors", &catalog);
        assert!(zimg.matched);
        assert_eq!(zimg.family, "z_image");
        assert_eq!(zimg.clip_name, "qwen_3_4b.safetensors");
        assert_eq!(zimg.clip_type, "lumina2");
        assert_eq!(zimg.vae_name, "ae.safetensors");
        assert_eq!(zimg.latent_type, ComfyLatentType::Sd3);
        assert_eq!(zimg.sampler_name, "res_multistep");
        assert_eq!(zimg.scheduler, "simple");
        assert_eq!(zimg.steps, Some(8));
        assert_eq!(zimg.cfg, Some(1.0));

        let qwen = suggest_comfy_preset(
            ComfyLoaderMode::Unet,
            "qwen_image_edit_2511_fp8mixed.safetensors",
            &catalog,
        );
        assert!(qwen.matched);
        assert_eq!(qwen.family, "qwen_image");
        assert_eq!(qwen.clip_name, "qwen_2.5_vl_7b_fp8_scaled.safetensors");
        assert_eq!(qwen.clip_type, "qwen_image");
        assert_eq!(qwen.vae_name, "qwen_image_vae.safetensors");
        assert_eq!(qwen.latent_type, ComfyLatentType::Sd3);

        let ill = suggest_comfy_preset(
            ComfyLoaderMode::Checkpoint,
            r"illustrious\waiIllustriousSDXL_v170.safetensors",
            &catalog,
        );
        assert!(ill.matched);
        assert_eq!(ill.family, "sdxl");
        assert_eq!(ill.clip_name, "");
        assert_eq!(ill.clip_name2, "");
        assert_eq!(ill.vae_name, "");
        assert_eq!(ill.latent_type, ComfyLatentType::Standard);
        assert_eq!(ill.steps, Some(20));
        assert_eq!(ill.cfg, Some(7.0));

        let video = suggest_comfy_preset(
            ComfyLoaderMode::Unet,
            "wan2.1_t2v_14B_bf16.safetensors",
            &catalog,
        );
        assert!(!video.matched);
        assert_eq!(video.family, "video");
        assert!(!video.warnings.is_empty());
    }

    #[test]
    fn classify_comfy_error_separates_timeout_refused_missing_and_api() {
        let cases = [
            (LlmError::Http("ComfyUI の画像生成がタイムアウトしました".into()), LlmErrorKind::Timeout),
            (LlmError::Http("error sending request: tcp connect error: connection refused (os error 10061)".into()), LlmErrorKind::ConnectionRefused),
            (LlmError::Api { status: 400, message: "ComfyUI ノードエラー: {\"4\":{\"errors\":[{\"type\":\"value_not_in_list\"}]}}".into() }, LlmErrorKind::ModelNotFound),
            (LlmError::Api { status: 400, message: "Cannot execute because node FooLoader does not exist.".into() }, LlmErrorKind::ModelNotFound),
            (LlmError::InvalidConfig("ComfyUI のチェックポイントが見つかりません".into()), LlmErrorKind::ModelNotFound),
            (LlmError::Api { status: 500, message: "CUDA out of memory".into() }, LlmErrorKind::ServerError),
            (LlmError::Api { status: 400, message: "prompt has no outputs".into() }, LlmErrorKind::Api),
            (LlmError::Api { status: 401, message: "unauthorized: model not found".into() }, LlmErrorKind::Unauthorized),
            (LlmError::Cancelled, LlmErrorKind::Cancelled),
        ];
        for (err, expected) in cases {
            assert_eq!(classify_comfy_error(&err), expected, "{err:?}");
        }
    }

    #[test]
    fn prompt_templates_keep_a_pinned_seed_unless_the_request_names_one() {
        let cfg = ComfyUiConfig {
            workflow_json: r#"{
              "1": {"class_type": "CLIPTextEncode", "inputs": {"text": "{{prompt}}"}},
              "2": {"class_type": "KSampler", "inputs": {"seed": 42}}
            }"#.into(),
            ..Default::default()
        };
        let mut req = ComfyGenerateRequest { prompt: "literal {{seed}}".into(), ..Default::default() };
        let built = build_workflow_prompt(&cfg, &req, "", 7).unwrap();
        assert_eq!(built["2"]["inputs"]["seed"], 42);
        // Placeholders inside the user's prompt are not expanded again.
        assert!(built["1"]["inputs"]["text"].as_str().unwrap().ends_with("literal {{seed}}"));
        req.seed = Some(7);
        assert_eq!(build_workflow_prompt(&cfg, &req, "", 7).unwrap()["2"]["inputs"]["seed"], 7);
    }

    #[test]
    fn history_images_accept_windows_subfolders_and_reject_traversal() {
        let entry = |filename: &str, subfolder: &str| {
            json!({"outputs": {"9": {"images": [{"filename": filename, "subfolder": subfolder, "type": "output"}]}}})
        };
        for (file, sub) in [("a..b_00001_.png", ""), ("a.png", "2026\\portraits"), ("a.png", "2026/portraits")] {
            assert!(extract_output_image(&entry(file, sub)).unwrap().is_some(), "{file} {sub}");
        }
        for (file, sub) in [("..", ""), ("../a.png", ""), ("a.png", "..\\x"), ("a.png", "x/../y"), ("a.png", "/etc"), ("a.png", "C:\\x")] {
            assert!(extract_output_image(&entry(file, sub)).is_err(), "{file} {sub}");
        }
        assert!(is_valid_prompt_id("0f8b6c2e-1a2b-4c3d-9e8f-001122334455"));
        assert!(!is_valid_prompt_id("../queue"));
    }
}
