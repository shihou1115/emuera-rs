use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{config::*, presets::*, workflow::*};
use crate::{
    CancelToken, LlmError, LlmErrorKind, SendDecision,
    client::{extract_content, shared_http_client},
    scheduler::cancellable,
};
pub(super) const HISTORY_POLL_INTERVAL: Duration = Duration::from_millis(250);
const WS_CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
const WS_MAX_FRAME_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WsComfyEvent {
    Progress { step: u32, max_steps: u32 },
    PromptFinished,
}

pub(super) fn parse_comfy_ws_event(text: &str, expected_prompt_id: &str) -> Option<WsComfyEvent> {
    let val: Value = serde_json::from_str(text).ok()?;
    let event_type = val.get("type")?.as_str()?;
    let data = val.get("data")?;
    let matches_prompt = |pid: Option<&str>| match pid {
        Some(p) => !expected_prompt_id.is_empty() && p == expected_prompt_id,
        None => true,
    };
    match event_type {
        "progress" => {
            if !matches_prompt(data.get("prompt_id").and_then(Value::as_str)) {
                return None;
            }
            let max_steps = data.get("max").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok())?;
            let step = data.get("value").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok())?;
            (max_steps > 0).then_some(WsComfyEvent::Progress { step: step.min(max_steps), max_steps })
        }
        "progress_state" => {
            let pid = data.get("prompt_id").and_then(Value::as_str)?;
            if pid != expected_prompt_id {
                return None;
            }
            let nodes = data.get("nodes").and_then(Value::as_object)?;
            let mut running: Option<(u32, u32)> = None;
            let mut fallback: Option<(u32, u32)> = None;
            for node in nodes.values() {
                let Some(max_steps) = node.get("max").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).filter(|&m| m > 0) else {
                    continue;
                };
                let step = node.get("value").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).unwrap_or(0).min(max_steps);
                if node.get("state").and_then(Value::as_str) == Some("running") {
                    if running.is_none_or(|(prev, _)| step >= prev) {
                        running = Some((step, max_steps));
                    }
                } else if fallback.is_none_or(|(prev, _)| step >= prev) {
                    fallback = Some((step, max_steps));
                }
            }
            let (step, max_steps) = running.or(fallback)?;
            Some(WsComfyEvent::Progress { step, max_steps })
        }
        "executing" => {
            let pid = data.get("prompt_id").and_then(Value::as_str)?;
            if pid == expected_prompt_id && data.get("node").is_some_and(Value::is_null) {
                Some(WsComfyEvent::PromptFinished)
            } else {
                None
            }
        }
        _ => None,
    }
}

struct WsProgressGuard {
    rx: tokio::sync::mpsc::Receiver<String>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for WsProgressGuard {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct WsReader {
    stream: tokio::net::TcpStream,
    buf: Vec<u8>,
    pos: usize,
}

impl WsReader {
    async fn read_exact_bytes(&mut self, needed: usize) -> std::io::Result<Vec<u8>> {
        use tokio::io::AsyncReadExt;
        while self.buf.len() - self.pos < needed {
            if self.pos > 0 {
                self.buf.drain(..self.pos);
                self.pos = 0;
            }
            let mut tmp = [0u8; 4096];
            let n = self.stream.read(&mut tmp).await?;
            if n == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "ws closed"));
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
        let start = self.pos;
        self.pos += needed;
        Ok(self.buf[start..self.pos].to_vec())
    }

    async fn read_frame(&mut self) -> Option<(u8, bool, Vec<u8>)> {
        let head = self.read_exact_bytes(2).await.ok()?;
        let fin = (head[0] & 0x80) != 0;
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        let len7 = head[1] & 0x7f;
        let payload_len = match len7 {
            0..=125 => len7 as usize,
            126 => {
                let b = self.read_exact_bytes(2).await.ok()?;
                u16::from_be_bytes([b[0], b[1]]) as usize
            }
            127 => {
                let b = self.read_exact_bytes(8).await.ok()?;
                let raw = u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                usize::try_from(raw).ok()?
            }
            _ => return None,
        };
        if payload_len > WS_MAX_FRAME_BYTES {
            return None;
        }
        let mask = if masked {
            Some(self.read_exact_bytes(4).await.ok()?)
        } else {
            None
        };
        let mut payload = if payload_len == 0 {
            Vec::new()
        } else {
            self.read_exact_bytes(payload_len).await.ok()?
        };
        if let Some(m) = mask {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= m[i & 3];
            }
        }
        Some((opcode, fin, payload))
    }

    async fn send_pong(&mut self, payload: &[u8]) {
        use tokio::io::AsyncWriteExt;
        if payload.len() > 125 {
            return;
        }
        let seed = resolve_seed(None);
        let mask = (seed as u32).to_be_bytes();
        let mut frame = Vec::with_capacity(6 + payload.len());
        frame.push(0x8a);
        frame.push(0x80 | payload.len() as u8);
        frame.extend_from_slice(&mask);
        for (i, b) in payload.iter().enumerate() {
            frame.push(*b ^ mask[i & 3]);
        }
        let _ = self.stream.write_all(&frame).await;
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 0x3f) as usize] as char } else { '=' });
    }
    out
}

async fn spawn_ws_progress_listener(
    base_url: &str,
    api_key: &str,
    client_id: &str,
) -> Option<WsProgressGuard> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let parsed = reqwest::Url::parse(base_url).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    let host = parsed.host_str()?;
    let port = parsed.port_or_known_default()?;
    let addr = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let base_path = parsed.path().trim_end_matches('/');
    let ws_path = format!("{base_path}/ws?clientId={client_id}");
    let host_header = if parsed.port().is_some() {
        addr.clone()
    } else {
        host.to_owned()
    };
    let mut key_bytes = [0u8; 16];
    key_bytes[..8].copy_from_slice(&resolve_seed(None).to_le_bytes());
    key_bytes[8..].copy_from_slice(&resolve_seed(None).to_be_bytes());
    let ws_key = base64_encode(&key_bytes);
    let auth_header = {
        let key = api_key.trim();
        if key.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {key}\r\n")
        }
    };
    let req = format!(
        "GET {ws_path} HTTP/1.1\r\nHost: {host_header}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n{auth_header}\r\n"
    );

    let (stream, leftover) = tokio::time::timeout(WS_CONNECT_TIMEOUT, async move {
        let mut stream = tokio::net::TcpStream::connect(&addr).await.ok()?;
        stream.write_all(req.as_bytes()).await.ok()?;
        let mut buf = Vec::with_capacity(1024);
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
            if buf.len() > 8192 {
                return None;
            }
        };
        let status_line = std::str::from_utf8(&buf[..header_end]).ok()?.lines().next()?;
        let is_101 = status_line.split_whitespace().nth(1) == Some("101");
        if !is_101 {
            return None;
        }
        let leftover = buf.split_off(header_end + 4);
        Some((stream, leftover))
    })
    .await
    .ok()??;

    let (tx, rx) = tokio::sync::mpsc::channel(32);
    let task = tokio::spawn(async move {
        let mut reader = WsReader { stream, buf: leftover, pos: 0 };
        let mut msg_buf = Vec::new();
        let mut in_text = false;
        while let Some((opcode, fin, payload)) = reader.read_frame().await {
            match opcode {
                0x1 => {
                    msg_buf.clear();
                    msg_buf.extend_from_slice(&payload);
                    in_text = true;
                    if fin {
                        if let Ok(text) = std::str::from_utf8(&msg_buf) {
                            let _ = tx.try_send(text.to_owned());
                        }
                        msg_buf.clear();
                        in_text = false;
                    }
                }
                0x0 if in_text => {
                    if msg_buf.len() + payload.len() > WS_MAX_FRAME_BYTES {
                        msg_buf.clear();
                        in_text = false;
                        continue;
                    }
                    msg_buf.extend_from_slice(&payload);
                    if fin {
                        if let Ok(text) = std::str::from_utf8(&msg_buf) {
                            let _ = tx.try_send(text.to_owned());
                        }
                        msg_buf.clear();
                        in_text = false;
                    }
                }
                0x9 => reader.send_pong(&payload).await,
                0x8 => break,
                _ => {
                    if opcode != 0x0 {
                        in_text = false;
                        msg_buf.clear();
                    }
                }
            }
        }
    });
    Some(WsProgressGuard { rx, task })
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
        if let Some(v) = self.fetch_object_info("LoraLoader", true).await? {
            catalog.loras = extract_object_info_choices(&v, "LoraLoader", "lora_name");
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
        let mut ws_progress = spawn_ws_progress_listener(&self.base_url, &self.config.api_key, &client_id).await;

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

        on_progress(ComfyProgress::stage("queued", "ComfyUI で画像を生成中…"));

        let timeout = Duration::from_secs(self.config.timeout_secs);
        let mut history_url = reqwest::Url::parse(&self.base_url)
            .map_err(|e| LlmError::InvalidConfig(format!("ComfyUI /history URL の組み立てに失敗しました: {e}")))?;
        history_url
            .path_segments_mut()
            .map_err(|()| LlmError::InvalidConfig("ComfyUI /history URL の組み立てに失敗しました".into()))?
            .push("history")
            .push(&prompt_id);
        let mut reported_running = false;
        let mut last_step: Option<(u32, u32)> = None;

        let image_ref = loop {
            if let Some(ws) = ws_progress.as_mut() {
                while let Ok(text) = ws.rx.try_recv() {
                    if let Some(WsComfyEvent::Progress { step, max_steps }) = parse_comfy_ws_event(&text, &prompt_id)
                        && last_step != Some((step, max_steps))
                    {
                        last_step = Some((step, max_steps));
                        reported_running = true;
                        on_progress(ComfyProgress::sampling(step, max_steps));
                    }
                }
            }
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
                on_progress(ComfyProgress::stage("running", "ComfyUI で画像を生成中…"));
            }

            let wait_res = cancellable(cancel, async {
                if let Some(ws) = ws_progress.as_mut() {
                    let sleep = tokio::time::sleep(HISTORY_POLL_INTERVAL);
                    tokio::pin!(sleep);
                    loop {
                        tokio::select! {
                            () = &mut sleep => break,
                            msg = ws.rx.recv() => match msg {
                                Some(text) => match parse_comfy_ws_event(&text, &prompt_id) {
                                    Some(WsComfyEvent::Progress { step, max_steps }) => {
                                        if last_step != Some((step, max_steps)) {
                                            last_step = Some((step, max_steps));
                                            reported_running = true;
                                            on_progress(ComfyProgress::sampling(step, max_steps));
                                        }
                                    }
                                    Some(WsComfyEvent::PromptFinished) => break,
                                    None => {}
                                },
                                None => {
                                    ws_progress = None;
                                    sleep.await;
                                    break;
                                }
                            }
                        }
                    }
                } else {
                    tokio::time::sleep(HISTORY_POLL_INTERVAL).await;
                }
                Ok(())
            })
            .await;
            if let Err(err @ (LlmError::Cancelled | LlmError::Preempted)) = wait_res {
                self.best_effort_interrupt().await;
                return Err(err);
            }
        };
        drop(ws_progress);

        on_progress(ComfyProgress::stage("fetching", "生成画像を取得中…"));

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

pub(super) fn extract_object_info_choices(parsed: &Value, node_name: &str, field: &str) -> Vec<String> {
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

pub(super) fn is_comfy_missing_resource(message: &str) -> bool {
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

pub(super) fn decorate_comfy_error(msg: String) -> String {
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

pub(super) fn extract_history_error(entry: &Value) -> Option<String> {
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

pub(super) fn is_valid_prompt_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '/' | '\\' | '?' | '#' | '%')
        })
}

pub(super) fn is_safe_filename(name: &str) -> bool {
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

pub(super) fn is_safe_subfolder(subfolder: &str) -> bool {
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

pub(super) fn extract_output_image(entry: &Value) -> Result<Option<(String, String, String)>, LlmError> {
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

pub(super) fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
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
