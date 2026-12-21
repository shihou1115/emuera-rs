use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::{config::*, presets::*};
use crate::LlmError;
static NEXT_SEED_SEQ: AtomicU64 = AtomicU64::new(1);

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
pub(super) struct PlaceholderSeen {
    prompt: bool,
    seed: bool,
    width: bool,
    height: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn replace_placeholders_single_pass(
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
pub(super) fn parse_workflow_template_json(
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

pub(super) fn format_cfg(cfg: f32) -> String {
    if cfg.fract() == 0.0 {
        format!("{cfg:.1}")
    } else {
        cfg.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn substitute_placeholders(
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

pub(super) fn link_target_id(val: &Value) -> Option<String> {
    let arr = val.as_array()?;
    let target = arr.first()?;
    if let Some(s) = target.as_str() {
        Some(s.to_owned())
    } else {
        target.as_u64().map(|n| n.to_string())
    }
}

pub(super) fn find_prompt_node_id(graph: &serde_json::Map<String, Value>, start_id: &str) -> Option<String> {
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

pub(super) fn set_node_text_input(graph: &mut serde_json::Map<String, Value>, node_id: &str, text: &str) -> bool {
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

        let mut model_ref = json!(["1", 0]);
        let mut clip_ref = if clip1.is_empty() { json!(["1", 1]) } else { json!(["8", 0]) };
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
        for (idx, lora) in config
            .loras
            .iter()
            .filter(|l| l.enabled && !l.name.trim().is_empty())
            .take(MAX_COMFY_LORAS)
            .enumerate()
        {
            let node_id = (10 + idx).to_string();
            graph.insert(
                node_id.clone(),
                json!({
                    "class_type": "LoraLoader",
                    "inputs": {
                        "lora_name": lora.name.trim(),
                        "strength_model": lora.strength_model,
                        "strength_clip": lora.strength_clip,
                        "model": model_ref,
                        "clip": clip_ref
                    }
                }),
            );
            model_ref = json!([node_id, 0]);
            clip_ref = json!([node_id, 1]);
        }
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
                    "model": model_ref,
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

