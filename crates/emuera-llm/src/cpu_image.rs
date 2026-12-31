//! CPU image engine: settings, request planning and the HTTP client for stable-diffusion.cpp's
//! `sd-server`. The process itself is started by the application; this module only talks to it.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    CancelToken, LlmError,
    client::shared_http_client,
    comfyui::{ComfyGenerateRequest, ComfyGeneratedImage, ComfyProgress, ComfyUiConfig, MAX_COMFY_IMAGE_BYTES, compose_prompts, resolve_seed},
    scheduler::cancellable,
};

/// Model name shown in traces and used to pick the prompt style.
pub const CPU_IMAGE_MODEL_NAME: &str = "anima-turbo-v1.1-Q4_K_M";
pub const MAX_CPU_IMAGE_THREADS: u32 = 256;
pub const MAX_CPU_IMAGE_IDLE_MINUTES: u32 = 1440;
/// A slow CPU needs minutes for a large picture; the user can cancel at any time.
pub const CPU_IMAGE_TIMEOUT_SECS: u64 = 1800;

const POLL_INTERVAL: Duration = Duration::from_millis(200);
const MIN_SIDE: u32 = 256;
const MAX_SIDE: u32 = 1536;
/// From this many pixels on, draw at half size first and finish at full size.
const TWO_STAGE_PIXELS: u32 = 800_000;
/// From this many pixels on, decode in tiles: 832x1216 takes 8.4 GB in one piece and 2.2 GB in tiles.
const TILED_PIXELS: u32 = 400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageEngine {
    Comfyui,
    Cpu,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CpuImageQuality {
    Fast,
    #[default]
    Standard,
    High,
}

impl CpuImageQuality {
    fn preset(self) -> (u32, u32, u32) {
        match self {
            Self::Fast => (512, 512, 3),
            Self::Standard => (512, 512, 4),
            Self::High => (832, 1216, 4),
        }
    }
}

fn default_idle_minutes() -> u32 {
    10
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuImageConfig {
    #[serde(default)]
    pub quality: CpuImageQuality,
    /// 0 uses every logical processor. The library's own choice leaves cores idle on hybrid CPUs.
    #[serde(default)]
    pub threads: u32,
    /// The engine is stopped, and its memory freed, after this many minutes without work.
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes: u32,
}

impl Default for CpuImageConfig {
    fn default() -> Self {
        Self { quality: CpuImageQuality::default(), threads: 0, idle_minutes: default_idle_minutes() }
    }
}

impl CpuImageConfig {
    pub fn validate(&self) -> Result<(), LlmError> {
        if self.threads > MAX_CPU_IMAGE_THREADS {
            return Err(LlmError::InvalidConfig(format!(
                "CPU 画像生成のスレッド数は 0〜{MAX_CPU_IMAGE_THREADS} の範囲で指定してください"
            )));
        }
        if self.idle_minutes > MAX_CPU_IMAGE_IDLE_MINUTES {
            return Err(LlmError::InvalidConfig(format!(
                "CPU 画像生成の自動停止は 0〜{MAX_CPU_IMAGE_IDLE_MINUTES} 分の範囲で指定してください"
            )));
        }
        Ok(())
    }
}

fn round_side(value: u32, multiple: u32) -> u32 {
    let clamped = value.clamp(MIN_SIDE, MAX_SIDE);
    ((clamped + multiple / 2) / multiple * multiple).clamp(MIN_SIDE, MAX_SIDE)
}

/// Builds the `/sdcpp/v1/img_gen` body. Anima Turbo is distilled for CFG 1, so the negative
/// prompt has no effect and is not sent.
pub fn build_cpu_image_request(config: &ComfyUiConfig, req: &ComfyGenerateRequest, seed: u64) -> Value {
    let (prompt, _) = compose_prompts(config, req);
    let (width, height, steps) = req.quality.unwrap_or(config.cpu.quality).preset();
    let width = req.width.unwrap_or(width);
    let height = req.height.unwrap_or(height);
    let two_stage = round_side(width, 16) * round_side(height, 16) >= TWO_STAGE_PIXELS;
    let multiple = if two_stage { 32 } else { 16 };
    let (width, height) = (round_side(width, multiple), round_side(height, multiple));
    let divisor = if two_stage { 2 } else { 1 };
    let mut body = json!({
        "prompt": prompt,
        "width": width / divisor,
        "height": height / divisor,
        "seed": seed,
        "batch_count": 1,
        "embed_image_metadata": false,
        "output_format": "png",
        "sample_params": {
            "sample_method": "euler",
            "scheduler": "beta",
            "sample_steps": req.steps.unwrap_or(steps).clamp(1, 50),
            "guidance": { "txt_cfg": 1.0 },
        },
        "vae_tiling_params": { "enabled": width * height >= TILED_PIXELS },
    });
    if two_stage {
        body["hires"] = json!({
            "enabled": true, "target_width": width, "target_height": height, "custom_sigmas": [0.8, 0.0],
        });
    }
    body
}

pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6 | u32::from(value)) & 0xff_ffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    // One leftover character cannot encode a byte.
    (text.len() % 4 != 1).then_some(out)
}

fn progress_event(job: &Value) -> ComfyProgress {
    let progress = &job["progress"];
    let count = |key: &str| progress[key].as_u64().and_then(|n| u32::try_from(n).ok());
    match progress["stage"].as_str().unwrap_or_default() {
        "sampling" => match (count("completed"), count("total")) {
            (Some(step), Some(max)) if max > 0 => ComfyProgress {
                stage: "sampling".into(),
                message: format!("CPU で生成中… ({step}/{max} steps)"),
                step: Some(step),
                max_steps: Some(max),
            },
            _ => ComfyProgress::stage("running", "CPU で画像を生成中…"),
        },
        "queued" | "waiting" => ComfyProgress::stage("queued", "CPU 画像生成の順番待ち…"),
        "vae_decode" | "encoding" => ComfyProgress::stage("decoding", "画像に仕上げています…"),
        _ => ComfyProgress::stage("running", "CPU で画像を生成中…"),
    }
}

/// Talks to an `sd-server` on this computer.
#[derive(Clone)]
pub struct CpuImageClient {
    base_url: String,
    http: reqwest::Client,
}

impl CpuImageClient {
    pub fn new(port: u16) -> Result<Self, LlmError> {
        Ok(Self {
            base_url: format!("http://127.0.0.1:{port}/sdcpp/v1"),
            http: shared_http_client(30, true)?,
        })
    }

    async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value, LlmError> {
        let mut response = request.send().await.map_err(|e| LlmError::Http(e.to_string()))?;
        let status = response.status();
        let limit = MAX_COMFY_IMAGE_BYTES / 3 * 4 + 64 * 1024;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| LlmError::Http(e.to_string()))? {
            if bytes.len() + chunk.len() > limit {
                return Err(LlmError::Parse("CPU 画像生成エンジンの応答が大きすぎます".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        if !status.is_success() {
            let message = value["message"].as_str().or(value["error"].as_str()).unwrap_or("CPU 画像生成エンジンのエラー");
            return Err(LlmError::Api { status: status.as_u16(), message: message.to_owned() });
        }
        if value.is_null() {
            return Err(LlmError::Parse("CPU 画像生成エンジンの応答を解析できません".into()));
        }
        Ok(value)
    }

    /// True once the engine answers.
    pub async fn is_ready(&self) -> bool {
        self.json(self.http.get(format!("{}/models/status", self.base_url)).timeout(Duration::from_secs(2))).await.is_ok()
    }

    async fn cancel_job(&self, id: &str) {
        let url = format!("{}/jobs/{id}/cancel", self.base_url);
        let _ = self.http.post(url).json(&json!({})).timeout(Duration::from_secs(5)).send().await;
    }

    pub async fn generate(
        &self,
        config: &ComfyUiConfig,
        req: &ComfyGenerateRequest,
        cancel: Option<&CancelToken>,
        mut on_progress: impl FnMut(ComfyProgress),
    ) -> Result<ComfyGeneratedImage, LlmError> {
        let started = Instant::now();
        let seed = resolve_seed(req.seed);
        let body = build_cpu_image_request(config, req, seed);
        let queued = cancellable(cancel, self.json(self.http.post(format!("{}/img_gen", self.base_url)).json(&body))).await?;
        let id = queued["id"].as_str().filter(|id| {
            !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }).ok_or_else(|| LlmError::Parse("CPU 画像生成エンジンの応答にジョブ ID がありません".into()))?.to_owned();
        let url = format!("{}/jobs/{id}", self.base_url);
        let mut last = None;
        let job = loop {
            let polled = cancellable(cancel, async {
                tokio::time::sleep(POLL_INTERVAL).await;
                self.json(self.http.get(&url)).await
            }).await;
            let job = match polled {
                Ok(job) => job,
                Err(error) => {
                    // Without this the engine would go on drawing a picture nobody waits for.
                    self.cancel_job(&id).await;
                    return Err(error);
                }
            };
            match job["status"].as_str().unwrap_or_default() {
                "completed" => break job,
                "failed" => return Err(LlmError::Api {
                    status: 500,
                    message: job["error"]["message"].as_str().unwrap_or("CPU での画像生成に失敗しました").to_owned(),
                }),
                "cancelled" => return Err(LlmError::Cancelled),
                _ => {}
            }
            if started.elapsed() >= Duration::from_secs(CPU_IMAGE_TIMEOUT_SECS) {
                self.cancel_job(&id).await;
                return Err(LlmError::Http("CPU での画像生成がタイムアウトしました".into()));
            }
            let event = progress_event(&job);
            if last.as_ref() != Some(&event) {
                on_progress(event.clone());
                last = Some(event);
            }
        };
        let bytes = job["result"]["images"][0]["b64_json"].as_str()
            .and_then(decode_base64)
            .filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
            .ok_or_else(|| LlmError::Parse("CPU 画像生成エンジンの応答に画像がありません".into()))?;
        Ok(ComfyGeneratedImage {
            bytes,
            mime_type: "image/png".into(),
            filename: format!("cpu_{seed}.png"),
            prompt_id: id,
            seed,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener};

    fn body(quality: CpuImageQuality, width: Option<u32>, height: Option<u32>) -> Value {
        let config = ComfyUiConfig { cpu: CpuImageConfig { quality, ..Default::default() }, ..Default::default() };
        build_cpu_image_request(&config, &ComfyGenerateRequest { prompt: "1girl".into(), width, height, ..Default::default() }, 7)
    }

    #[test]
    fn quality_presets_choose_size_steps_and_two_stage_drawing() {
        let fast = body(CpuImageQuality::Fast, None, None);
        assert_eq!((fast["width"].as_u64(), fast["sample_params"]["sample_steps"].as_u64()), (Some(512), Some(3)));
        let standard = body(CpuImageQuality::Standard, None, None);
        assert_eq!(standard["sample_params"]["sample_steps"], 4);
        assert_eq!(standard["vae_tiling_params"]["enabled"], false);
        assert!(standard.get("hires").is_none());
        let high = body(CpuImageQuality::High, None, None);
        assert_eq!((high["width"].as_u64(), high["height"].as_u64()), (Some(416), Some(608)));
        assert_eq!((high["hires"]["target_width"].as_u64(), high["hires"]["target_height"].as_u64()), (Some(832), Some(1216)));
        assert_eq!(high["vae_tiling_params"]["enabled"], true);
    }

    #[test]
    fn requested_sizes_are_kept_in_range_and_on_the_grid() {
        let odd = body(CpuImageQuality::Standard, Some(500), Some(9999));
        assert_eq!((odd["width"].as_u64(), odd["height"].as_u64()), (Some(496), Some(1536)));
        let tiny = body(CpuImageQuality::Standard, Some(64), Some(64));
        assert_eq!((tiny["width"].as_u64(), tiny["height"].as_u64()), (Some(256), Some(256)));
        let large = body(CpuImageQuality::Standard, Some(1000), Some(1000));
        assert_eq!((large["width"].as_u64(), large["hires"]["target_width"].as_u64()), (Some(496), Some(992)));
        let request = ComfyGenerateRequest { quality: Some(CpuImageQuality::Fast), ..Default::default() };
        assert_eq!(build_cpu_image_request(&ComfyUiConfig::default(), &request, 1)["sample_params"]["sample_steps"], 3);
    }

    #[test]
    fn base64_decodes_every_tail_length_and_rejects_garbage() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("TQ==").unwrap(), b"M");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("/+8A").unwrap(), [0xff, 0xef, 0x00]);
        assert!(decode_base64("TW!u").is_none());
        assert!(decode_base64("TWFuT").is_none());
    }

    #[test]
    fn old_settings_keep_comfyui_and_new_fields_round_trip() {
        let old: ComfyUiConfig = serde_json::from_str(r#"{"enabled":true,"base_url":"http://127.0.0.1:8188"}"#).unwrap();
        assert_eq!((old.engine, old.uses_cpu(), old.cpu.clone()), (None, false, CpuImageConfig::default()));
        let mut remote = ComfyUiConfig { base_url: "https://example.invalid".into(), ..Default::default() };
        assert!(!remote.is_loopback());
        remote.engine = Some(ImageEngine::Cpu);
        assert!(remote.is_loopback(), "the CPU engine never leaves this computer");
        let text = serde_json::to_string(&remote).unwrap();
        assert!(text.contains(r#""engine":"cpu""#));
        assert_eq!(serde_json::from_str::<ComfyUiConfig>(&text).unwrap(), remote);
        remote.cpu.threads = 1000;
        assert!(remote.validate().is_err());
    }

    /// Serves the given JSON bodies one per connection and returns the request lines.
    async fn serve(replies: Vec<(u16, String)>) -> (u16, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut seen = Vec::new();
            for (status, reply) in replies {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut raw = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let n = stream.read(&mut buffer).await.unwrap();
                    raw.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&raw);
                    if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                        let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                        if rest.len() >= length { break; }
                    }
                    if n == 0 { break; }
                }
                seen.push(String::from_utf8_lossy(&raw).lines().next().unwrap_or_default().to_owned());
                let head = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.len());
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
            seen
        });
        (port, task)
    }

    #[tokio::test]
    async fn generates_an_image_and_reports_each_step_once() {
        let sampling = r#"{"status":"generating","progress":{"stage":"sampling","completed":1,"total":4}}"#.to_owned();
        let done = json!({"status":"completed","result":{"images":[{"b64_json":"iVBORw0KGgoAAAA="}]}}).to_string();
        let (port, task) = serve(vec![(202, r#"{"id":"job_1"}"#.into()), (200, sampling.clone()), (200, sampling), (200, done)]).await;
        let mut events = Vec::new();
        let request = ComfyGenerateRequest { prompt: "1girl".into(), seed: Some(42), ..Default::default() };
        let image = CpuImageClient::new(port).unwrap()
            .generate(&ComfyUiConfig::default(), &request, None, |e| events.push((e.step, e.max_steps))).await.unwrap();
        assert_eq!((image.seed, image.mime_type.as_str(), image.filename.as_str()), (42, "image/png", "cpu_42.png"));
        assert_eq!(events, [(Some(1), Some(4))]);
        let seen = task.await.unwrap();
        assert!(seen[0].starts_with("POST /sdcpp/v1/img_gen") && seen[1].starts_with("GET /sdcpp/v1/jobs/job_1"), "{seen:?}");
    }

    #[tokio::test]
    async fn cancelling_stops_the_job_in_the_engine() {
        let running = r#"{"status":"generating","progress":{"stage":"sampling","completed":1,"total":4}}"#.to_owned();
        let (port, task) = serve(vec![(202, r#"{"id":"job_1"}"#.into()), (200, running), (200, "{}".into())]).await;
        let token = CancelToken::default();
        let result = CpuImageClient::new(port).unwrap()
            .generate(&ComfyUiConfig::default(), &ComfyGenerateRequest::default(), Some(&token), |_| token.cancel()).await;
        assert!(matches!(result, Err(LlmError::Cancelled)));
        assert!(task.await.unwrap()[2].starts_with("POST /sdcpp/v1/jobs/job_1/cancel"));
    }

    #[tokio::test]
    async fn a_failed_job_passes_on_the_engine_message() {
        let failed = r#"{"status":"failed","error":{"code":"x","message":"out of memory"}}"#.to_owned();
        let (port, _task) = serve(vec![(202, r#"{"id":"job_1"}"#.into()), (200, failed)]).await;
        let error = CpuImageClient::new(port).unwrap()
            .generate(&ComfyUiConfig::default(), &ComfyGenerateRequest::default(), None, |_| {}).await.unwrap_err();
        assert!(error.to_string().contains("out of memory"), "{error}");
    }
}
