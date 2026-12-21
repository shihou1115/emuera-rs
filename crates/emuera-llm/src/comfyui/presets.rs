use serde::{Deserialize, Serialize};

use super::config::*;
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
    #[serde(default)]
    pub loras: Vec<String>,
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

pub(super) fn file_name_lower(path: &str) -> String {
    let norm = path.trim().replace('\\', "/");
    norm.rsplit('/').next().unwrap_or("").trim().to_ascii_lowercase()
}

pub(super) fn file_stem_lower(path: &str) -> String {
    let name = file_name_lower(path);
    for ext in [".safetensors", ".ckpt", ".pt", ".sft", ".gguf"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            return stripped.to_owned();
        }
    }
    name
}

pub(super) fn is_version_token(tok: &str) -> bool {
    tok.starts_with('v')
        && tok.len() >= 2
        && tok.as_bytes()[1..]
            .iter()
            .all(|b| b.is_ascii_digit() || *b == b'.')
}

pub(super) fn pick_choice(list: &[String], mut pred: impl FnMut(&str, &str) -> bool) -> Option<String> {
    list.iter().find_map(|item| {
        let name = file_name_lower(item);
        let stem = file_stem_lower(item);
        pred(&name, &stem).then(|| item.clone())
    })
}

pub(super) fn pick_sampler_or_scheduler(list: &[String], preferred: &str, default_fallback: &str) -> String {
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

