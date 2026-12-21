use std::sync::{Arc, Mutex};

use emuera_llm::*;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15c4\x00\x00\x00\x0bIDATx\x9cc`\x00\x02\x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82";

#[derive(Debug, Clone)]
struct RecordedHttp {
    method: String,
    target: String,
    body: String,
}

async fn read_request(socket: &mut TcpStream) -> Option<RecordedHttp> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
    };
    let header_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = header_str.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let content_len = lines
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().unwrap_or(0))
        })
        .unwrap_or(0);
    let body_start = header_end + 4;
    while buf.len() < body_start + content_len {
        let n = socket.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[body_start..body_start + content_len]).into_owned();
    Some(RecordedHttp { method, target, body })
}

async fn send_bytes(mut socket: TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(header.as_bytes()).await.unwrap();
    socket.write_all(body).await.unwrap();
}

async fn spawn_comfy_mock<F>(handler: F) -> (String, Arc<Mutex<Vec<RecordedHttp>>>)
where
    F: Fn(&RecordedHttp) -> (&'static str, &'static str, Vec<u8>) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_bg = Arc::clone(&recorded);
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let recorded_req = Arc::clone(&recorded_bg);
            let handler = Arc::clone(&handler);
            tokio::spawn(async move {
                while let Some(req) = read_request(&mut socket).await {
                    recorded_req.lock().unwrap().push(req.clone());
                    let (status, ctype, body) = handler(&req);
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                        body.len()
                    );
                    if socket.write_all(header.as_bytes()).await.is_err()
                        || socket.write_all(&body).await.is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    (url, recorded)
}

#[tokio::test]
async fn comfy_connection_test_and_checkpoint_listing() {
    let (url, recorded) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/system_stats" => (
            "200 OK",
            "application/json",
            json!({
                "system": { "comfyui_version": "0.3.20" },
                "devices": [{ "name": "cuda:0 RTX 5080" }]
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/CheckpointLoaderSimple" => (
            "200 OK",
            "application/json",
            json!({
                "CheckpointLoaderSimple": {
                    "input": { "required": { "ckpt_name": [["illustrious.safetensors", "sdxl.safetensors"]] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
    })
    .await;

    let client = ComfyUiClient::new(ComfyUiConfig {
        base_url: url,
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let res = client.test_connection().await;
    assert!(res.ok, "{:?}", res.error);
    assert_eq!(res.comfyui_version.as_deref(), Some("0.3.20"));
    assert_eq!(res.device_name.as_deref(), Some("cuda:0 RTX 5080"));
    assert_eq!(res.checkpoints, vec!["illustrious.safetensors", "sdxl.safetensors"]);
    assert_eq!(recorded.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn comfy_generate_builtin_workflow_and_free_vram() {
    let (url, recorded) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/object_info/CheckpointLoaderSimple" => (
            "200 OK",
            "application/json",
            json!({
                "CheckpointLoaderSimple": {
                    "input": { "required": { "ckpt_name": [["auto-ckpt.safetensors"]] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/prompt" => (
            "200 OK",
            "application/json",
            json!({ "prompt_id": "job-101", "number": 1 }).to_string().into_bytes(),
        ),
        "/history/job-101" => (
            "200 OK",
            "application/json",
            json!({
                "job-101": {
                    "status": { "status_str": "success", "completed": true },
                    "outputs": {
                        "7": {
                            "images": [{ "filename": "emuera_0001.png", "subfolder": "", "type": "temp" }]
                        }
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        t if t.starts_with("/view?") => ("200 OK", "image/png", TINY_PNG.to_vec()),
        "/free" => ("200 OK", "application/json", b"{}".to_vec()),
        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
    })
    .await;

    let client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url,
        style_prefix: "masterpiece".into(),
        free_vram_after: true,
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();

    let mut stages = Vec::new();
    let img = client
        .generate(
            &ComfyGenerateRequest {
                prompt: "warm cafe counter".into(),
                seed: Some(777),
                ..Default::default()
            },
            None,
            |p| stages.push(p.stage),
        )
        .await
        .unwrap();

    assert_eq!(img.bytes, TINY_PNG);
    assert_eq!(img.mime_type, "image/png");
    assert_eq!(img.filename, "emuera_0001.png");
    assert_eq!(img.prompt_id, "job-101");
    assert_eq!(img.seed, 777);
    assert!(stages.contains(&"queued".to_owned()));
    assert!(stages.contains(&"fetching".to_owned()));

    let reqs = recorded.lock().unwrap();
    assert_eq!(reqs.iter().find(|r| r.target == "/prompt").unwrap().method, "POST");
    let prompt_req = reqs.iter().find(|r| r.target == "/prompt").unwrap();
    let sent_json: Value = serde_json::from_str(&prompt_req.body).unwrap();
    assert_eq!(sent_json["prompt"]["1"]["inputs"]["ckpt_name"], "auto-ckpt.safetensors");
    assert_eq!(sent_json["prompt"]["2"]["inputs"]["text"], "masterpiece, warm cafe counter");
    assert_eq!(sent_json["prompt"]["5"]["inputs"]["seed"], 777);
    assert_eq!(sent_json["prompt"]["7"]["class_type"], "PreviewImage");
    assert!(reqs.iter().any(|r| r.target == "/view?filename=emuera_0001.png&subfolder=&type=temp"));
    let free_req = reqs.iter().find(|r| r.target == "/free").unwrap();
    assert_eq!(serde_json::from_str::<Value>(&free_req.body).unwrap(), json!({
        "unload_models": true,
        "free_memory": true
    }));
}

#[tokio::test]
async fn comfy_generate_supports_cancellation_and_interrupt() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let interrupted = Arc::new(Mutex::new(false));
    let interrupted_bg = Arc::clone(&interrupted);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let interrupted_bg = Arc::clone(&interrupted_bg);
            tokio::spawn(async move {
                if let Some(req) = read_request(&mut socket).await {
                    match req.target.as_str() {
                        "/prompt" => send_bytes(
                            socket,
                            "200 OK",
                            "application/json",
                            &json!({ "prompt_id": "job-cancel" }).to_string().into_bytes(),
                        )
                        .await,
                        "/history/job-cancel" => send_bytes(socket, "200 OK", "application/json", b"{}").await,
                        "/interrupt" => {
                            *interrupted_bg.lock().unwrap() = true;
                            send_bytes(socket, "200 OK", "application/json", b"{}").await;
                        }
                        _ => send_bytes(socket, "404 Not Found", "text/plain", b"").await,
                    }
                }
            });
        }
    });

    let client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url,
        checkpoint: "ckpt.safetensors".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();

    let cancel = CancelToken::new();
    let cancel_bg = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        cancel_bg.cancel();
    });

    let err = client
        .generate(&ComfyGenerateRequest { prompt: "night rain".into(), ..Default::default() }, Some(&cancel), |_| {})
        .await
        .unwrap_err();
    assert_eq!(err, LlmError::Cancelled);
    assert!(*interrupted.lock().unwrap());
}

#[tokio::test]
async fn comfy_generate_surfaces_history_error_and_blocks_remote_policy() {
    let (url, _) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/prompt" => (
            "200 OK",
            "application/json",
            json!({ "prompt_id": "job-err" }).to_string().into_bytes(),
        ),
        "/history/job-err" => (
            "200 OK",
            "application/json",
            json!({
                "job-err": {
                    "status": {
                        "status_str": "error",
                        "messages": [["execution_error", { "exception_message": "CUDA out of memory" }]]
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        _ => ("404 Not Found", "text/plain", b"".to_vec()),
    })
    .await;

    let client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url,
        checkpoint: "ckpt.safetensors".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let err = client
        .generate(&ComfyGenerateRequest { prompt: "test".into(), ..Default::default() }, None, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Api { message, .. } if message.contains("CUDA out of memory")));

    let remote_client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: "https://comfy.example.invalid".into(),
        checkpoint: "ckpt.safetensors".into(),
        remote_policy: RemotePolicy::LocalOnly,
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let blocked = remote_client
        .generate(&ComfyGenerateRequest { prompt: "test".into(), ..Default::default() }, None, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(blocked, LlmError::PolicyBlocked(_)));
}

#[tokio::test]
async fn comfy_list_models_handles_optional_404_and_combo_v2_format() {
    let (url, recorded) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/object_info/CheckpointLoaderSimple" => (
            "200 OK",
            "application/json",
            json!({
                "CheckpointLoaderSimple": {
                    "input": { "required": { "ckpt_name": [["anima.safetensors", "sdxl.safetensors"]] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/UNETLoader" => (
            "200 OK",
            "application/json",
            json!({
                "UNETLoader": {
                    "input": {
                        "required": {
                            "unet_name": ["COMBO", { "options": ["flux1-dev.safetensors"] }],
                            "weight_dtype": [["default", "fp8_e4m3fn"]]
                        }
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/CLIPLoader" => (
            "200 OK",
            "application/json",
            json!({
                "CLIPLoader": {
                    "input": {
                        "required": {
                            "clip_name": [["qwen_3_06b_base.safetensors", "clip_l.safetensors"]],
                            "type": [["stable_diffusion", "qwen_image", "lumina2"]]
                        }
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/DualCLIPLoader" => ("404 Not Found", "text/plain", b"not found".to_vec()),
        "/object_info/VAELoader" => (
            "200 OK",
            "application/json",
            json!({
                "VAELoader": { "input": { "required": { "vae_name": [["ae.safetensors", "qwen_image_vae.safetensors"]] } } }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/KSampler" => (
            "200 OK",
            "application/json",
            json!({
                "KSampler": {
                    "input": {
                        "required": {
                            "sampler_name": [["euler", "er_sde"]],
                            "scheduler": [["normal", "simple"]]
                        }
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        _ => ("404 Not Found", "text/plain", b"".to_vec()),
    })
    .await;

    let client = ComfyUiClient::new(ComfyUiConfig {
        base_url: url,
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let catalog = client.list_models().await.unwrap();
    assert_eq!(catalog.checkpoints, vec!["anima.safetensors", "sdxl.safetensors"]);
    assert_eq!(catalog.unets, vec!["flux1-dev.safetensors"]);
    assert_eq!(catalog.unet_weight_dtypes, vec!["default", "fp8_e4m3fn"]);
    assert_eq!(catalog.clips, vec!["qwen_3_06b_base.safetensors", "clip_l.safetensors"]);
    assert_eq!(catalog.clip_types, vec!["stable_diffusion", "qwen_image", "lumina2"]);
    assert!(catalog.dual_clip_types.is_empty());
    assert_eq!(catalog.vaes, vec!["ae.safetensors", "qwen_image_vae.safetensors"]);
    assert_eq!(catalog.samplers, vec!["euler", "er_sde"]);
    assert_eq!(catalog.schedulers, vec!["normal", "simple"]);
    assert!(catalog.loras.is_empty());
    assert_eq!(recorded.lock().unwrap().len(), 7);
}

#[tokio::test]
async fn comfy_generate_unet_dual_clip_and_clip_none_hint() {
    let (url, recorded) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/object_info/UNETLoader" => (
            "200 OK",
            "application/json",
            json!({
                "UNETLoader": {
                    "input": { "required": { "unet_name": [["auto-flux.safetensors"]] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/prompt" => (
            "200 OK",
            "application/json",
            json!({ "prompt_id": "job-unet" }).to_string().into_bytes(),
        ),
        "/history/job-unet" => (
            "200 OK",
            "application/json",
            json!({
                "job-unet": {
                    "status": { "status_str": "success", "completed": true },
                    "outputs": { "7": { "images": [{ "filename": "flux_out.png", "subfolder": "", "type": "output" }] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        t if t.starts_with("/view?") => ("200 OK", "image/png", TINY_PNG.to_vec()),
        _ => ("404 Not Found", "text/plain", b"".to_vec()),
    })
    .await;

    let client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url,
        loader_mode: ComfyLoaderMode::Unet,
        unet_weight_dtype: "fp8_e4m3fn_fast".into(),
        clip_name: "clip_l.safetensors".into(),
        clip_name2: "t5xxl_fp8_e4m3fn.safetensors".into(),
        vae_name: "ae.safetensors".into(),
        latent_type: ComfyLatentType::Sd3,
        sampler_name: "er_sde".into(),
        scheduler: "simple".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let img = client
        .generate(&ComfyGenerateRequest { prompt: "night cafe".into(), seed: Some(12), ..Default::default() }, None, |_| {})
        .await
        .unwrap();
    assert_eq!(img.filename, "flux_out.png");
    {
        let reqs = recorded.lock().unwrap();
        let prompt_req = reqs.iter().find(|r| r.target == "/prompt").unwrap();
        let sent: Value = serde_json::from_str(&prompt_req.body).unwrap();
        assert_eq!(sent["prompt"]["1"]["class_type"], "UNETLoader");
        assert_eq!(sent["prompt"]["1"]["inputs"]["unet_name"], "auto-flux.safetensors");
        assert_eq!(sent["prompt"]["1"]["inputs"]["weight_dtype"], "fp8_e4m3fn_fast");
        assert_eq!(sent["prompt"]["8"]["class_type"], "DualCLIPLoader");
        assert_eq!(sent["prompt"]["9"]["class_type"], "VAELoader");
        assert_eq!(sent["prompt"]["4"]["class_type"], "EmptySD3LatentImage");
        assert_eq!(sent["prompt"]["5"]["inputs"]["sampler_name"], "er_sde");
        assert_eq!(sent["prompt"]["5"]["inputs"]["scheduler"], "simple");
    }

    // Verify history error `clip input is invalid: None` includes Japanese guidance
    let (err_url, _) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/prompt" => (
            "200 OK",
            "application/json",
            json!({ "prompt_id": "job-clip-none" }).to_string().into_bytes(),
        ),
        "/history/job-clip-none" => (
            "200 OK",
            "application/json",
            json!({
                "job-clip-none": {
                    "status": {
                        "status_str": "error",
                        "messages": [["execution_error", { "exception_message": "ERROR: clip input is invalid: None" }]]
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        _ => ("404 Not Found", "text/plain", b"".to_vec()),
    })
    .await;
    let err_client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: err_url,
        checkpoint: "no-clip-model.safetensors".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let err = err_client
        .generate(&ComfyGenerateRequest { prompt: "test".into(), ..Default::default() }, None, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Api { message, .. } if message.contains("外部 CLIP / 外部 VAE")));
}

#[tokio::test]
async fn comfy_generate_auto_fills_external_clip_vae_at_runtime() {
    let handler = |req: &RecordedHttp| match req.target.as_str() {
        "/object_info/CheckpointLoaderSimple" => (
            "200 OK",
            "application/json",
            json!({
                "CheckpointLoaderSimple": {
                    "input": { "required": { "ckpt_name": [[r"ANIMA\JANIMA29b_V1.1_bf16.safetensors"]] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/UNETLoader" => (
            "200 OK",
            "application/json",
            json!({
                "UNETLoader": {
                    "input": { "required": {
                        "unet_name": [[r"flux\flux1-dev.safetensors"]],
                        "weight_dtype": [["default", "fp8_e4m3fn"]]
                    } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/CLIPLoader" => (
            "200 OK",
            "application/json",
            json!({
                "CLIPLoader": {
                    "input": { "required": {
                        "clip_name": [["JANIMA_v10_txt.safetensors", "clip_l.safetensors", "t5xxl_fp8_e4m3fn.safetensors"]],
                        "type": [["stable_diffusion", "flux"]]
                    } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/DualCLIPLoader" => (
            "200 OK",
            "application/json",
            json!({
                "DualCLIPLoader": { "input": { "required": { "type": [["sdxl", "flux"]] } } }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/VAELoader" => (
            "200 OK",
            "application/json",
            json!({
                "VAELoader": { "input": { "required": { "vae_name": [["qwen_image_vae.safetensors", "ae.safetensors"]] } } }
            })
            .to_string()
            .into_bytes(),
        ),
        "/object_info/KSampler" => (
            "200 OK",
            "application/json",
            json!({
                "KSampler": { "input": { "required": { "sampler_name": [["euler", "er_sde"]], "scheduler": [["normal", "simple"]] } } }
            })
            .to_string()
            .into_bytes(),
        ),
        "/prompt" => (
            "200 OK",
            "application/json",
            json!({ "prompt_id": "job-auto" }).to_string().into_bytes(),
        ),
        "/history/job-auto" => (
            "200 OK",
            "application/json",
            json!({
                "job-auto": {
                    "status": { "status_str": "success", "completed": true },
                    "outputs": { "7": { "images": [{ "filename": "auto.png", "subfolder": "", "type": "output" }] } }
                }
            })
            .to_string()
            .into_bytes(),
        ),
        t if t.starts_with("/view?") => ("200 OK", "image/png", TINY_PNG.to_vec()),
        _ => ("404 Not Found", "text/plain", b"".to_vec()),
    };

    // 1. Checkpoint mode with Anima name & empty CLIP/VAE auto-fills CLIPLoader(stable_diffusion) + VAELoader(qwen_image_vae)
    let (url1, rec1) = spawn_comfy_mock(handler).await;
    let c1 = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url1,
        loader_mode: ComfyLoaderMode::Checkpoint,
        checkpoint: r"ANIMA\JANIMA29b_V1.1_bf16.safetensors".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    c1.generate(&ComfyGenerateRequest { prompt: "cafe".into(), seed: Some(1), ..Default::default() }, None, |_| {})
        .await
        .unwrap();
    {
        let reqs = rec1.lock().unwrap();
        let sent: Value = serde_json::from_str(&reqs.iter().find(|r| r.target == "/prompt").unwrap().body).unwrap();
        assert_eq!(sent["prompt"]["1"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(sent["prompt"]["8"]["class_type"], "CLIPLoader");
        assert_eq!(sent["prompt"]["8"]["inputs"]["clip_name"], "JANIMA_v10_txt.safetensors");
        assert_eq!(sent["prompt"]["8"]["inputs"]["type"], "stable_diffusion");
        assert_eq!(sent["prompt"]["9"]["class_type"], "VAELoader");
        assert_eq!(sent["prompt"]["9"]["inputs"]["vae_name"], "qwen_image_vae.safetensors");
        assert_eq!(sent["prompt"]["4"]["class_type"], "EmptyLatentImage");
    }

    // 2. UNET mode with Flux name & empty CLIP/VAE auto-fills DualCLIPLoader(flux) + VAELoader(ae.safetensors) + EmptySD3LatentImage
    let (url2, rec2) = spawn_comfy_mock(handler).await;
    let c2 = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url2,
        loader_mode: ComfyLoaderMode::Unet,
        unet_name: r"flux\flux1-dev.safetensors".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    c2.generate(&ComfyGenerateRequest { prompt: "cafe".into(), seed: Some(2), ..Default::default() }, None, |_| {})
        .await
        .unwrap();
    {
        let reqs = rec2.lock().unwrap();
        let sent: Value = serde_json::from_str(&reqs.iter().find(|r| r.target == "/prompt").unwrap().body).unwrap();
        assert_eq!(sent["prompt"]["1"]["class_type"], "UNETLoader");
        assert_eq!(sent["prompt"]["8"]["class_type"], "DualCLIPLoader");
        assert_eq!(sent["prompt"]["8"]["inputs"]["clip_name1"], "clip_l.safetensors");
        assert_eq!(sent["prompt"]["8"]["inputs"]["clip_name2"], "t5xxl_fp8_e4m3fn.safetensors");
        assert_eq!(sent["prompt"]["8"]["inputs"]["type"], "flux");
        assert_eq!(sent["prompt"]["9"]["class_type"], "VAELoader");
        assert_eq!(sent["prompt"]["9"]["inputs"]["vae_name"], "ae.safetensors");
        assert_eq!(sent["prompt"]["4"]["class_type"], "EmptySD3LatentImage");
    }
}

#[tokio::test]
async fn comfy_list_models_includes_loras() {
    let (url, _) = spawn_comfy_mock(|req| match req.target.as_str() {
        "/object_info/LoraLoader" => (
            "200 OK",
            "application/json",
            json!({
                "LoraLoader": { "input": { "required": { "lora_name": [["anime_line.safetensors", "lighting.safetensors"]] } } }
            })
            .to_string()
            .into_bytes(),
        ),
        _ => ("404 Not Found", "text/plain", b"".to_vec()),
    })
    .await;

    let client = ComfyUiClient::new(ComfyUiConfig { base_url: url, timeout_secs: 10, ..Default::default() }).unwrap();
    let catalog = client.list_models().await.unwrap();
    assert_eq!(catalog.loras, vec!["anime_line.safetensors", "lighting.safetensors"]);
}

fn ws_text_frame(payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut frame = Vec::with_capacity(bytes.len() + 4);
    frame.push(0x81); // FIN + Text
    if bytes.len() <= 125 {
        frame.push(bytes.len() as u8);
    } else {
        frame.push(126);
        frame.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(bytes);
    frame
}

#[tokio::test]
async fn comfy_generate_streams_ws_step_progress() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let ws_sent = Arc::new(tokio::sync::Notify::new());
    let ws_sent_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ws_sock = Arc::new(tokio::sync::Mutex::new(None::<TcpStream>));

    let ws_sent_bg = Arc::clone(&ws_sent);
    let ws_sent_flag_bg = Arc::clone(&ws_sent_flag);
    let ws_sock_bg = Arc::clone(&ws_sock);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let ws_sent_bg = Arc::clone(&ws_sent_bg);
            let ws_sent_flag_bg = Arc::clone(&ws_sent_flag_bg);
            let ws_sock_bg = Arc::clone(&ws_sock_bg);
            tokio::spawn(async move {
                while let Some(req) = read_request(&mut socket).await {
                    if req.target.starts_with("/ws?") {
                        let upgrade = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";
                        socket.write_all(upgrade.as_bytes()).await.unwrap();
                        *ws_sock_bg.lock().await = Some(socket);
                        return;
                    }
                    match req.target.as_str() {
                        "/prompt" => {
                            let body = json!({ "prompt_id": "job-ws" }).to_string();
                            let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n", body.len());
                            let _ = socket.write_all(hdr.as_bytes()).await;
                            let _ = socket.write_all(body.as_bytes()).await;
                        }
                        "/history/job-ws" => {
                            let body = if !ws_sent_flag_bg.swap(true, std::sync::atomic::Ordering::SeqCst) {
                                if let Some(mut ws) = ws_sock_bg.lock().await.take() {
                                    let _ = ws.write_all(&ws_text_frame(r#"{"type":"progress","data":{"value":1,"max":4,"prompt_id":"job-ws"}}"#)).await;
                                    let _ = ws.write_all(&ws_text_frame(r#"{"type":"progress","data":{"value":4,"max":4,"prompt_id":"job-ws"}}"#)).await;
                                    let _ = ws.write_all(&ws_text_frame(r#"{"type":"executing","data":{"prompt_id":"job-ws","node":null}}"#)).await;
                                    ws_sent_bg.notify_one();
                                    tokio::spawn(async move {
                                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                                        drop(ws);
                                    });
                                }
                                "{}".to_owned()
                            } else {
                                json!({
                                    "job-ws": {
                                        "status": { "status_str": "success", "completed": true },
                                        "outputs": { "7": { "images": [{ "filename": "ws.png", "subfolder": "", "type": "temp" }] } }
                                    }
                                }).to_string()
                            };
                            let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n", body.len());
                            let _ = socket.write_all(hdr.as_bytes()).await;
                            let _ = socket.write_all(body.as_bytes()).await;
                        }
                        t if t.starts_with("/view?") => {
                            send_bytes(socket, "200 OK", "image/png", TINY_PNG).await;
                            return;
                        }
                        _ => {
                            send_bytes(socket, "404 Not Found", "text/plain", b"").await;
                            return;
                        }
                    }
                }
            });
        }
    });

    let client = ComfyUiClient::new(ComfyUiConfig {
        enabled: true,
        base_url: url,
        checkpoint: "ckpt.safetensors".into(),
        timeout_secs: 10,
        ..Default::default()
    })
    .unwrap();
    let mut progress = Vec::new();
    let img = client
        .generate(
            &ComfyGenerateRequest { prompt: "ws test".into(), seed: Some(1), ..Default::default() },
            None,
            |p| progress.push(p),
        )
        .await
        .unwrap();
    assert_eq!(img.bytes, TINY_PNG);
    assert!(progress.iter().any(|p| p.stage == "sampling" && p.step == Some(1) && p.max_steps == Some(4)), "{progress:?}");
    assert!(progress.iter().any(|p| p.stage == "sampling" && p.step == Some(4) && p.max_steps == Some(4)), "{progress:?}");
}
