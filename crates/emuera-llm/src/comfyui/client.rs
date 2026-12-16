use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{config::*, presets::*, workflow::*};
use crate::{
    CancelToken, LlmError, LlmErrorKind, SendDecision,
    client::{extract_content, shared_http_client},
    scheduler::cancellable,
};
pub(super) const HISTORY_POLL_INTERVAL: Duration = Duration::from_millis(250);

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
