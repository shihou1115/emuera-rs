use serde_json::json;

use super::{client::*, config::*, presets::*, workflow::*};
use crate::{LlmError, LlmErrorKind};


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
