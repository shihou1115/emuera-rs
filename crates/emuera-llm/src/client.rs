//! Async HTTP client for OpenAI-compatible `/models` and `/chat/completions`.

use std::{borrow::Cow, collections::HashMap, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{CancelToken, ResponseFormat, SendDecision, StreamChunk, evaluate_send_policy, scheduler::cancellable};
use crate::config::{LlmConfig, ReasoningEffort};

const DEFAULT_TEST_PROMPT: &str = "日本語で一言だけ「接続OK」と返答してください。";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmErrorKind {
    Cancelled,
    Preempted,
    PolicyBlocked,
    ValidationFailed,
    InvalidConfig,
    Timeout,
    ConnectionRefused,
    Unauthorized,
    RateLimited,
    ServerError,
    ModelNotFound,
    ContextLengthExceeded,
    EmptyContent,
    Http,
    Api,
    Parse,
    Io,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LlmError {
    #[error("リクエストがキャンセルされました")]
    Cancelled,
    #[error("優先度の高いリクエストに処理を譲りました")]
    Preempted,
    #[error("ポリシーにより送信がブロックされました: {0}")]
    PolicyBlocked(String),
    #[error("構造化出力の検証に失敗しました: {0}")]
    ValidationFailed(String),
    #[error("{0}")]
    InvalidConfig(String),
    #[error("HTTP通信エラー: {0}")]
    Http(String),
    #[error("APIエラー (HTTP {status}): {message}")]
    Api { status: u16, message: String },
    #[error("レスポンス解析エラー: {0}")]
    Parse(String),
    #[error("I/Oエラー: {0}")]
    Io(String),
    /// The model returned no message text; typically the reasoning trace used up `max_tokens`.
    #[error("応答本文が空です（推論トークンが出力上限を消費した可能性があります: finish_reason={}, reasoning={reasoning_chars} 文字）", finish_reason.as_deref().unwrap_or("-"))]
    EmptyContent { finish_reason: Option<String>, reasoning_chars: usize },
}

/// Category of a non-fatal condition noticed while serving a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmWarningKind {
    /// The backend rejected `response_format`; JSON was requested by instruction instead.
    ResponseFormatFallback,
    /// The reply stopped at the output token limit (`finish_reason = length`).
    OutputTruncated,
    /// Transient failures were retried before the request succeeded.
    Retried,
    /// The first structured reply failed validation and a corrected reply was requested.
    SchemaRepair,
}

/// A non-fatal condition that callers must surface instead of ignoring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmWarning {
    pub kind: LlmWarningKind,
    pub message: String,
}

impl LlmWarning {
    pub fn new(kind: LlmWarningKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

/// A chat reply together with the warnings raised while producing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatResult {
    pub response: ChatResponse,
    pub warnings: Vec<LlmWarning>,
}

impl LlmError {
    /// Classifies this error into a stable category for retry decisions and UI recovery hints.
    pub fn kind(&self) -> LlmErrorKind {
        match self {
            Self::Cancelled => LlmErrorKind::Cancelled,
            Self::Preempted => LlmErrorKind::Preempted,
            Self::PolicyBlocked(_) => LlmErrorKind::PolicyBlocked,
            Self::ValidationFailed(msg) => {
                if is_empty_content_hint(msg) {
                    LlmErrorKind::EmptyContent
                } else {
                    LlmErrorKind::ValidationFailed
                }
            }
            Self::InvalidConfig(_) => LlmErrorKind::InvalidConfig,
            Self::Http(msg) => classify_http_message(msg),
            Self::Api { status, message } => classify_api_error(*status, message),
            Self::Parse(msg) => {
                if is_empty_content_hint(msg) {
                    LlmErrorKind::EmptyContent
                } else {
                    LlmErrorKind::Parse
                }
            }
            Self::Io(_) => LlmErrorKind::Io,
            Self::EmptyContent { .. } => LlmErrorKind::EmptyContent,
        }
    }

    /// Whether the backend rejected the request because it does not support `response_format`
    /// (JSON mode / JSON schema). Such requests can be retried with an instruction instead.
    pub fn is_response_format_unsupported(&self) -> bool {
        let Self::Api { status: 400 | 422, message } = self else { return false };
        let lower = message.to_ascii_lowercase();
        lower.contains("response_format")
            || lower.contains("json_schema")
            || lower.contains("json_object")
            || lower.contains("structured output")
            || lower.contains("grammar")
    }

    /// Whether the backend rejected the request because it does not support `stream_options`
    /// (e.g. `include_usage`). Streaming requests can be retried without it.
    pub fn is_stream_options_unsupported(&self) -> bool {
        let Self::Api { status: 400 | 422, message } = self else { return false };
        let lower = message.to_ascii_lowercase();
        lower.contains("stream_options") || lower.contains("include_usage")
    }

    /// Returns whether retrying the same request after a delay has a reasonable chance to succeed.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self.kind(),
            LlmErrorKind::Timeout
                | LlmErrorKind::ConnectionRefused
                | LlmErrorKind::RateLimited
                | LlmErrorKind::ServerError
                | LlmErrorKind::Http
        )
    }
}

fn classify_http_message(msg: &str) -> LlmErrorKind {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") || msg.contains("タイムアウト") {
        LlmErrorKind::Timeout
    } else if lower.contains("connection refused")
        || lower.contains("actively refused")
        || lower.contains("os error 10061")
        || lower.contains("tcp connect error")
        || lower.contains("error trying to connect")
        || lower.contains("error (connect)")
        || lower.contains("failed to connect")
        || lower.contains("could not connect")
        || lower.contains("couldn't connect")
        || msg.contains("接続できません")
        || msg.contains("接続が拒否")
        || msg.contains("接続を拒否")
        || msg.contains("拒否された")
    {
        LlmErrorKind::ConnectionRefused
    } else {
        LlmErrorKind::Http
    }
}

fn classify_api_error(status: u16, message: &str) -> LlmErrorKind {
    match status {
        401 | 403 => LlmErrorKind::Unauthorized,
        429 => LlmErrorKind::RateLimited,
        408 => LlmErrorKind::Timeout,
        _ => {
            if is_empty_content_hint(message) {
                LlmErrorKind::EmptyContent
            } else if is_context_length_hint(message) {
                LlmErrorKind::ContextLengthExceeded
            } else if status == 404 || is_model_not_found_hint(message) {
                LlmErrorKind::ModelNotFound
            } else if (500..=599).contains(&status) {
                LlmErrorKind::ServerError
            } else {
                LlmErrorKind::Api
            }
        }
    }
}

fn is_context_length_hint(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("context_length")
        || lower.contains("context length")
        || lower.contains("context window")
        || lower.contains("maximum context")
        || lower.contains("exceed_context_size")
        || lower.contains("exceeds the context")
        || lower.contains("too many tokens")
        || lower.contains("prompt is too long")
        || lower.contains("input is too long")
        || lower.contains("token limit")
        || msg.contains("コンテキスト長")
}

fn is_model_not_found_hint(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("model_not_found")
        || lower.contains("model not found")
        || lower.contains("no such model")
        || lower.contains("unknown model")
        || lower.contains("model not loaded")
        || lower.contains("model is not loaded")
        || lower.contains("no models loaded")
        || (lower.contains("model") && lower.contains("does not exist"))
        || msg.contains("モデルが見つかりません")
}

fn is_empty_content_hint(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("empty_content")
        || lower.contains("empty content")
        || lower.contains("empty response")
        || lower.contains("content is empty")
        || lower.contains("blank response")
        || (lower.contains("empty") && lower.contains("reasoning"))
        || msg.contains("応答が空")
        || msg.contains("空の応答")
        || msg.contains("本文が空")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub response_format: Option<ResponseFormat>,
    pub profile: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

impl ChatRequest {
    pub fn new(messages: Vec<ChatMessage>) -> Self {
        Self {
            messages,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatUsage {
    #[serde(default)]
    pub prompt_tokens: u32,
    #[serde(default)]
    pub completion_tokens: u32,
    #[serde(default)]
    pub total_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatResponse {
    pub model: String,
    pub content: String,
    pub reasoning_content: Option<String>,
    pub finish_reason: Option<String>,
    pub usage: Option<ChatUsage>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(default)]
    pub owned_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub endpoint: String,
    pub model: String,
    pub reply: String,
    pub reasoning_content: Option<String>,
    pub usage: Option<ChatUsage>,
    pub models_count: Option<usize>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct LlmClient {
    remote_confirmed: bool,
    config: LlmConfig,
    base_url: String,
    http: reqwest::Client,
}

impl LlmClient {
    pub fn new(config: LlmConfig) -> Result<Self, LlmError> {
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

    /// Returns a client authorized to send to its configured remote endpoint.
    pub fn with_remote_confirmation(mut self) -> Self {
        self.remote_confirmed = true;
        self
    }

    pub(crate) fn resolve_client(&self, profile: Option<&str>) -> Result<Cow<'_, Self>, LlmError> {
        if profile.is_some_and(|name| self.config.profile_override(name).is_some()) {
            let mut resolved = Self::new(self.config.resolve_profile(profile))?;
            resolved.remote_confirmed = self.remote_confirmed && resolved.base_url == self.base_url;
            Ok(Cow::Owned(resolved))
        } else {
            Ok(Cow::Borrowed(self))
        }
    }

    fn check_send_policy(&self) -> Result<(), LlmError> {
        match evaluate_send_policy(&self.config, self.remote_confirmed, "") {
            SendDecision::Allowed => Ok(()),
            SendDecision::BlockedRemote { endpoint } | SendDecision::NeedsConfirmation { endpoint, .. } => {
                Err(LlmError::PolicyBlocked(endpoint))
            }
        }
    }

    pub fn config(&self) -> &LlmConfig {
        &self.config
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let key = self.config.api_key.trim();
        if key.is_empty() {
            req
        } else {
            req.bearer_auth(key)
        }
    }

    pub(crate) fn sanitize_text(&self, raw: &str) -> String {
        let key = self.config.api_key.trim();
        if key.is_empty() {
            raw.to_owned()
        } else {
            raw.replace(key, "<redacted>")
        }
    }

    fn parse_api_error(&self, status: u16, body: &str) -> LlmError {
        if let Ok(parsed) = serde_json::from_str::<ApiErrorEnvelope>(body)
            && let Some(msg) = parsed.error.and_then(|e| e.message)
            && !msg.trim().is_empty()
        {
            return LlmError::Api {
                status,
                message: self.sanitize_text(msg.trim()),
            };
        }
        let snippet: String = body.trim().chars().take(512).collect();
        let message = if snippet.is_empty() {
            format!("HTTPステータス {status}")
        } else {
            self.sanitize_text(&snippet)
        };
        LlmError::Api { status, message }
    }

    pub async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError> {
        self.check_send_policy()?;
        let url = format!("{}/models", self.base_url);
        let resp = self
            .apply_auth(self.http.get(&url))
            .send()
            .await
            .map_err(|e| LlmError::Http(self.sanitize_text(&e.to_string())))?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| LlmError::Http(self.sanitize_text(&e.to_string())))?;
        if !status.is_success() {
            return Err(self.parse_api_error(status.as_u16(), &body));
        }
        let parsed: ApiModelsResponse = serde_json::from_str(&body)
            .map_err(|e| LlmError::Parse(format!("/models のJSON解析に失敗しました: {e}")))?;
        let mut models = parsed.data;
        models.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(models)
    }

    pub async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, LlmError> {
        self.chat_cancellable(request, None).await
    }

    /// Sends a chat request. A rejected `response_format` is reported as an error; use
    /// [`Self::chat_with_warnings`] to fall back to a JSON instruction with an explicit warning.
    pub async fn chat_cancellable(&self, request: ChatRequest, cancel: Option<&CancelToken>) -> Result<ChatResponse, LlmError> {
        cancellable(cancel, async {
            self.resolve_client(request.profile.as_deref())?
                .chat_inner(request, None::<&mut fn(StreamChunk)>, cancel, false, &mut Vec::new()).await
        }).await
    }

    /// Like [`Self::chat_cancellable`], but falls back to an instruction when the backend rejects
    /// `response_format` and returns every warning (fallback, retries, truncation) with the reply.
    pub async fn chat_with_warnings(&self, request: ChatRequest, cancel: Option<&CancelToken>) -> Result<ChatResult, LlmError> {
        let mut warnings = Vec::new();
        let response = self.chat_collecting_warnings(request, cancel, &mut warnings).await?;
        Ok(ChatResult { response, warnings })
    }

    /// Like [`Self::chat_with_warnings`], but pushes warnings into `warnings` as they are raised,
    /// so they survive a failed request (for example a `response_format` fallback whose second
    /// call fails too) and callers can still report them alongside the error.
    pub async fn chat_collecting_warnings(
        &self, request: ChatRequest, cancel: Option<&CancelToken>, warnings: &mut Vec<LlmWarning>,
    ) -> Result<ChatResponse, LlmError> {
        cancellable(cancel, async {
            self.resolve_client(request.profile.as_deref())?
                .chat_inner(request, None::<&mut fn(StreamChunk)>, cancel, true, warnings).await
        }).await
    }

    pub async fn chat_stream<F>(&self, request: ChatRequest, cancel: Option<&CancelToken>, on_chunk: F) -> Result<ChatResponse, LlmError>
    where F: FnMut(StreamChunk) {
        self.chat_stream_with_warnings(request, cancel, on_chunk).await.map(|result| result.response)
    }

    /// Streaming variant of [`Self::chat_with_warnings`].
    pub async fn chat_stream_with_warnings<F>(&self, request: ChatRequest, cancel: Option<&CancelToken>, on_chunk: F) -> Result<ChatResult, LlmError>
    where F: FnMut(StreamChunk) {
        let mut warnings = Vec::new();
        let response = self.chat_stream_collecting_warnings(request, cancel, &mut warnings, on_chunk).await?;
        Ok(ChatResult { response, warnings })
    }

    /// Streaming variant of [`Self::chat_collecting_warnings`]: warnings stay in `warnings` even
    /// when the request (or reading its stream) fails.
    pub async fn chat_stream_collecting_warnings<F>(
        &self, request: ChatRequest, cancel: Option<&CancelToken>, warnings: &mut Vec<LlmWarning>, mut on_chunk: F,
    ) -> Result<ChatResponse, LlmError>
    where F: FnMut(StreamChunk) {
        cancellable(cancel, async {
            self.resolve_client(request.profile.as_deref())?
                .chat_inner(request, Some(&mut on_chunk), cancel, true, warnings).await
        }).await
    }

    async fn chat_inner(
        &self, request: ChatRequest, on_chunk: Option<&mut impl FnMut(StreamChunk)>, cancel: Option<&CancelToken>,
        allow_format_fallback: bool, warnings: &mut Vec<LlmWarning>,
    ) -> Result<ChatResponse, LlmError> {
        let model = request
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let configured = self.config.model.trim();
                (!configured.is_empty()).then_some(configured)
            })
            .ok_or_else(|| LlmError::InvalidConfig("モデル名が指定されていません".into()))?
            .to_owned();

        let mut messages = request.messages;
        if !self.config.system_prompt.trim().is_empty()
            && !messages.iter().any(|m| m.role == ChatRole::System)
        {
            messages.insert(0, ChatMessage::system(self.config.system_prompt.clone()));
        }
        if messages.is_empty() {
            return Err(LlmError::InvalidConfig(
                "送信メッセージが空です".into(),
            ));
        }

        let temperature = request.temperature.or(self.config.temperature);
        let max_tokens = request.max_tokens.or(self.config.max_tokens);
        let reasoning_effort = request.reasoning_effort.or(self.config.reasoning_effort);
        let mut active_messages = messages;
        let mut active_format = request.response_format.as_ref();
        let mut stream_options = on_chunk.is_some().then_some(ApiStreamOptions { include_usage: true });

        let started = Instant::now();
        let (resp, retries) = loop {
            let payload = ApiChatRequest {
                model: &model,
                messages: &active_messages,
                stream: on_chunk.is_some(),
                stream_options,
                response_format: active_format,
                temperature,
                max_tokens,
                reasoning_effort,
            };
            match self.post_json_retrying("/chat/completions", &payload, cancel).await {
                Ok(ok) => break ok,
                Err(error) => {
                    let drop_stream_opts = stream_options.is_some() && error.is_stream_options_unsupported();
                    let drop_format = allow_format_fallback && active_format.is_some() && error.is_response_format_unsupported();
                    if !drop_stream_opts && !drop_format {
                        return Err(error);
                    }
                    if drop_stream_opts {
                        stream_options = None;
                    }
                    if drop_format && let Some(format) = active_format.take() {
                        warnings.push(LlmWarning::new(
                            LlmWarningKind::ResponseFormatFallback,
                            format!("接続先が response_format（JSON 出力指定）に対応していないため、指示文による JSON 抽出に切り替えました: {error}"),
                        ));
                        active_messages.push(ChatMessage::system(json_fallback_instruction(format)));
                    }
                }
            }
        };
        if retries > 0 {
            warnings.push(LlmWarning::new(
                LlmWarningKind::Retried,
                format!("一時的なエラーのため {retries} 回再試行してから応答を受け取りました"),
            ));
        }
        let is_json = resp.headers().get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("application/json"));
        let response = if !is_json && let Some(on_chunk) = on_chunk {
            crate::stream::read_stream(self, resp, model, started, cancel, on_chunk).await?
        } else {
            let body = resp.text().await.map_err(|e| self.http_error(e))?;
            let elapsed_ms = started.elapsed().as_millis() as u64;

            let parsed: ApiChatResponse = serde_json::from_str(&body)
                .map_err(|e| LlmError::Parse(format!("/chat/completions のJSON解析に失敗しました: {e}")))?;
            let choice = parsed.choices.into_iter().next().ok_or_else(|| {
                LlmError::Parse("レスポンスに choices[0] が含まれていません".into())
            })?;
            let msg = choice.message.unwrap_or_default();
            let response = ChatResponse {
                model: parsed
                    .model
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(model),
                content: extract_content(&msg.content),
                reasoning_content: msg
                    .reasoning_content
                    .filter(|s| !s.is_empty())
                    .or_else(|| msg.reasoning.filter(|s| !s.is_empty())),
                finish_reason: choice.finish_reason,
                usage: parsed.usage,
                elapsed_ms,
            };
            if let Some(on_chunk) = on_chunk {
                on_chunk(StreamChunk {
                    delta_content: response.content.clone(),
                    delta_reasoning: response.reasoning_content.clone(),
                    finish_reason: response.finish_reason.clone(),
                });
            }
            response
        };
        check_response_content(&response, warnings)?;
        Ok(response)
    }

    pub(crate) fn http_error(&self, error: reqwest::Error) -> LlmError {
        LlmError::Http(self.sanitize_text(&error.to_string()))
    }

    pub(crate) async fn post_json(&self, path: &str, payload: &impl Serialize) -> Result<reqwest::Response, LlmError> {
        self.post_json_retrying(path, payload, None).await.map(|(resp, _)| resp)
    }

    /// POSTs `payload`, retrying [`LlmError::is_retryable`] failures up to [`MAX_RETRIES`] times
    /// with exponential backoff (or a capped `Retry-After`). The waits abort immediately when
    /// `cancel` fires. Returns the response and the number of retries that were needed.
    pub(crate) async fn post_json_retrying(
        &self, path: &str, payload: &impl Serialize, cancel: Option<&CancelToken>,
    ) -> Result<(reqwest::Response, u32), LlmError> {
        self.check_send_policy()?;
        let url = format!("{}{path}", self.base_url);
        let mut retries = 0;
        loop {
            if let Some(error) = cancel.and_then(CancelToken::error) {
                return Err(error);
            }
            let sent = self.apply_auth(self.http.post(&url)).json(payload).send().await;
            let (error, retry_after) = match sent {
                Ok(resp) if resp.status().is_success() => return Ok((resp, retries)),
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let retry_after = resp.headers().get(reqwest::header::RETRY_AFTER)
                        .and_then(|value| value.to_str().ok())
                        .and_then(parse_retry_after);
                    let body = resp.text().await.unwrap_or_default();
                    (self.parse_api_error(status, &body), retry_after)
                }
                // A client-side timeout already used the whole time budget: do not multiply it.
                Err(error) if error.is_timeout() => return Err(self.http_error(error)),
                Err(error) => (self.http_error(error), None),
            };
            if retries >= MAX_RETRIES || !error.is_retryable() {
                return Err(error);
            }
            retries += 1;
            let delay = retry_delay(retries, retry_after);
            cancellable(cancel, async {
                tokio::time::sleep(delay).await;
                Ok(())
            }).await?;
        }
    }

    pub async fn test_connection(&self, prompt: Option<&str>) -> ConnectionTestResult {
        let model = self.config.model.trim().to_owned();
        if model.is_empty() {
            return ConnectionTestResult {
                ok: false,
                endpoint: self.base_url.clone(),
                model,
                reply: String::new(),
                reasoning_content: None,
                usage: None,
                models_count: None,
                elapsed_ms: 0,
                error: Some(
                    "モデル名を指定してください（未指定のまま接続すると意図しないモデルがロードされる場合があります）"
                        .into(),
                ),
            };
        }

        let started = Instant::now();
        let models_count = self.list_models().await.ok().map(|models| models.len());
        let user_prompt = prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_TEST_PROMPT);

        let mut req = ChatRequest::new(vec![ChatMessage::user(user_prompt)]);
        req.max_tokens = Some(64);
        match self.chat(req).await {
            Ok(res) => ConnectionTestResult {
                ok: true,
                endpoint: self.base_url.clone(),
                model: res.model,
                reply: res.content,
                reasoning_content: res.reasoning_content,
                usage: res.usage,
                models_count,
                elapsed_ms: started.elapsed().as_millis() as u64,
                error: None,
            },
            Err(err) => ConnectionTestResult {
                ok: false,
                endpoint: self.base_url.clone(),
                model,
                reply: String::new(),
                reasoning_content: None,
                usage: None,
                models_count,
                elapsed_ms: started.elapsed().as_millis() as u64,
                error: Some(err.to_string()),
            },
        }
    }
}

/// Retries after the first attempt for connection refusal, 429, 5xx and other transient failures.
const MAX_RETRIES: u32 = 2;
/// Longest wait honoured from a `Retry-After` header.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(5);

/// `Retry-After` in delta-seconds (HTTP-dates are ignored and fall back to the backoff).
fn parse_retry_after(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok()
}

/// Delay before retry number `retry` (1-based): 0.5 s, 1.5 s, … or the capped `Retry-After`.
fn retry_delay(retry: u32, retry_after_secs: Option<u64>) -> Duration {
    match retry_after_secs {
        Some(secs) => Duration::from_secs(secs).min(MAX_RETRY_AFTER),
        None => Duration::from_millis(500 * 3u64.pow(retry.saturating_sub(1))),
    }
}

/// Instruction that replaces `response_format` on backends that reject it.
fn json_fallback_instruction(format: &ResponseFormat) -> String {
    match format {
        ResponseFormat::JsonObject => "Respond with only one valid JSON object. Do not add any other text or code fences.".into(),
        ResponseFormat::JsonSchema { schema, .. } => format!(
            "Respond with only one valid JSON object that matches this JSON schema. Do not add any other text or code fences.\nSchema: {schema}"
        ),
    }
}

/// One `reqwest::Client` per (timeout, loopback) shared by every `LlmClient`, so connections
/// (and TLS sessions for remote APIs) are pooled instead of being set up for every request.
pub(crate) fn shared_http_client(timeout_secs: u64, loopback: bool) -> Result<reqwest::Client, LlmError> {
    static CLIENTS: OnceLock<Mutex<HashMap<(u64, bool), reqwest::Client>>> = OnceLock::new();
    let mut clients = CLIENTS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(client) = clients.get(&(timeout_secs, loopback)) {
        return Ok(client.clone());
    }
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(timeout_secs.min(10)));
    if loopback {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|e| LlmError::Http(e.to_string()))?;
    clients.insert((timeout_secs, loopback), client.clone());
    Ok(client)
}

#[derive(Serialize, Clone, Copy)]
struct ApiStreamOptions {
    include_usage: bool,
}

#[derive(Serialize)]
struct ApiChatRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<ApiStreamOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<&'a ResponseFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Deserialize)]
struct ApiModelsResponse {
    #[serde(default)]
    data: Vec<ModelInfo>,
}

#[derive(Deserialize)]
struct ApiErrorEnvelope {
    #[serde(default)]
    error: Option<ApiErrorDetail>,
}

#[derive(Deserialize)]
struct ApiErrorDetail {
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct ApiChatResponse {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    choices: Vec<ApiChoice>,
    #[serde(default)]
    usage: Option<ChatUsage>,
}

#[derive(Deserialize)]
struct ApiChoice {
    #[serde(default)]
    message: Option<ApiChoiceMessage>,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct ApiChoiceMessage {
    #[serde(default)]
    content: serde_json::Value,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
}

/// Detects an empty reply whose output budget went to reasoning, and records truncation.
fn check_response_content(response: &ChatResponse, warnings: &mut Vec<LlmWarning>) -> Result<(), LlmError> {
    let truncated = response.finish_reason.as_deref() == Some("length");
    let reasoning_chars = response.reasoning_content.as_deref().map_or(0, |text| text.trim().chars().count());
    if response.content.trim().is_empty() && (truncated || reasoning_chars > 0) {
        return Err(LlmError::EmptyContent { finish_reason: response.finish_reason.clone(), reasoning_chars });
    }
    if truncated {
        warnings.push(LlmWarning::new(
            LlmWarningKind::OutputTruncated,
            "応答が最大トークン数で打ち切られました（最大トークン数を増やすか推論レベルを下げてください）",
        ));
    }
    Ok(())
}

pub(crate) fn extract_content(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                if item
                    .get("type")
                    .and_then(|t| t.as_str())
                    .is_none_or(|t| t == "text" || t == "output_text")
                    && let Some(text) = item.get("text").and_then(|t| t.as_str())
                {
                    out.push_str(text);
                }
            }
            out
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
        auth: Option<String>,
        body: String,
    }

    async fn spawn_mock_server(
        responses: Vec<(&'static str, String)>,
    ) -> (String, Arc<Mutex<Vec<RecordedRequest>>>) {
        spawn_mock_server_with_headers(responses.into_iter().map(|(status, body)| (status, "", body)).collect()).await
    }

    async fn spawn_mock_server_with_headers(
        responses: Vec<(&'static str, &'static str, String)>,
    ) -> (String, Arc<Mutex<Vec<RecordedRequest>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_bg = Arc::clone(&recorded);
        tokio::spawn(async move {
            for (status_line, extra_headers, json_body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = sock.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        break None;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(pos);
                    }
                };
                let header_end = header_end.unwrap();
                let header_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                let mut lines = header_str.split("\r\n");
                let req_line = lines.next().unwrap_or("");
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_owned();
                let path = parts.next().unwrap_or("").to_owned();
                let mut content_len = 0usize;
                let mut auth = None;
                for h in lines {
                    if let Some((k, v)) = h.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        } else if k.eq_ignore_ascii_case("authorization") {
                            auth = Some(v.trim().to_owned());
                        }
                    }
                }
                let body_start = header_end + 4;
                while buf.len() < body_start + content_len {
                    let n = sock.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body = String::from_utf8_lossy(
                    &buf[body_start..body_start + content_len.min(buf.len() - body_start)],
                )
                .into_owned();
                recorded_bg.lock().unwrap().push(RecordedRequest {
                    method,
                    path,
                    auth,
                    body,
                });
                let content_type = if extra_headers.to_ascii_lowercase().contains("content-type:") {
                    ""
                } else {
                    "Content-Type: application/json\r\n"
                };
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\n{content_type}{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json_body.len(),
                    json_body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });
        (format!("http://{addr}/v1"), recorded)
    }

    #[tokio::test]
    async fn chat_retries_transient_status_but_not_client_errors() {
        let ok = serde_json::json!({
            "model": "m", "choices": [{ "finish_reason": "stop", "message": { "content": "ok" } }]
        })
        .to_string();
        let (base_url, reqs) = spawn_mock_server(vec![
            ("503 Service Unavailable", "{}".into()),
            ("200 OK", ok),
            ("400 Bad Request", serde_json::json!({ "error": { "message": "bad" } }).to_string()),
        ])
        .await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();
        let reply = client.chat(ChatRequest::new(vec![ChatMessage::user("hi")])).await.unwrap();
        assert_eq!(reply.content, "ok");
        assert_eq!(reqs.lock().unwrap().len(), 2, "the 503 is retried once");
        let error = client.chat(ChatRequest::new(vec![ChatMessage::user("hi")])).await.unwrap_err();
        assert!(matches!(error, LlmError::Api { status: 400, .. }), "{error:?}");
        assert_eq!(reqs.lock().unwrap().len(), 3, "a 400 is not retried");
    }

    #[test]
    fn retry_delays_back_off_and_cap_retry_after() {
        assert_eq!(retry_delay(1, None), Duration::from_millis(500));
        assert_eq!(retry_delay(2, None), Duration::from_millis(1500));
        assert_eq!(retry_delay(1, Some(60)), MAX_RETRY_AFTER);
        assert_eq!(retry_delay(1, Some(0)), Duration::ZERO);
        assert_eq!(parse_retry_after(" 2 "), Some(2));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), None);
    }

    fn ok_body(content: &str) -> String {
        serde_json::json!({
            "model": "m", "choices": [{ "finish_reason": "stop", "message": { "content": content } }]
        })
        .to_string()
    }

    #[tokio::test]
    async fn retries_honor_retry_after_record_a_warning_and_stop_after_two_retries() {
        let (base_url, reqs) = spawn_mock_server_with_headers(vec![
            ("429 Too Many Requests", "Retry-After: 0\r\n", r#"{"error":{"message":"slow down"}}"#.into()),
            ("500 Internal Server Error", "", "{}".into()),
            ("200 OK", "", ok_body("ok")),
            ("503 Service Unavailable", "", "{}".into()),
            ("503 Service Unavailable", "", "{}".into()),
            ("503 Service Unavailable", "", "{}".into()),
        ])
        .await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();
        let result = client.chat_with_warnings(ChatRequest::new(vec![ChatMessage::user("hi")]), None).await.unwrap();
        assert_eq!(result.response.content, "ok");
        assert_eq!(result.warnings.len(), 1);
        assert_eq!(result.warnings[0].kind, LlmWarningKind::Retried);
        assert_eq!(reqs.lock().unwrap().len(), 3);
        let error = client.chat(ChatRequest::new(vec![ChatMessage::user("hi")])).await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::ServerError);
        assert_eq!(reqs.lock().unwrap().len(), 6, "one attempt plus two retries");
    }

    #[tokio::test]
    async fn cancel_aborts_the_backoff_wait_immediately() {
        let (base_url, reqs) = spawn_mock_server_with_headers(vec![
            ("503 Service Unavailable", "Retry-After: 5\r\n", "{}".into()),
        ])
        .await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();
        let cancel = CancelToken::new();
        let canceller = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            canceller.cancel();
        });
        let started = Instant::now();
        let error = client.chat_cancellable(ChatRequest::new(vec![ChatMessage::user("hi")]), Some(&cancel)).await.unwrap_err();
        assert_eq!(error, LlmError::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        assert_eq!(reqs.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn empty_content_after_reasoning_is_an_explicit_error_and_truncation_warns() {
        let empty = serde_json::json!({
            "model": "m",
            "choices": [{ "finish_reason": "length", "message": { "content": "", "reasoning_content": "long thought" } }]
        })
        .to_string();
        let truncated = serde_json::json!({
            "model": "m", "choices": [{ "finish_reason": "length", "message": { "content": "partial" } }]
        })
        .to_string();
        let (base_url, _) = spawn_mock_server(vec![("200 OK", empty), ("200 OK", truncated)]).await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();
        let error = client.chat(ChatRequest::new(vec![ChatMessage::user("hi")])).await.unwrap_err();
        assert_eq!(error, LlmError::EmptyContent { finish_reason: Some("length".into()), reasoning_chars: 12 });
        assert_eq!(error.kind(), LlmErrorKind::EmptyContent);
        assert!(!error.is_retryable());
        assert!(error.to_string().contains("推論トークン"));
        let result = client.chat_with_warnings(ChatRequest::new(vec![ChatMessage::user("hi")]), None).await.unwrap();
        assert_eq!(result.response.content, "partial");
        assert_eq!(result.warnings.iter().map(|w| w.kind).collect::<Vec<_>>(), [LlmWarningKind::OutputTruncated]);
    }

    #[tokio::test]
    async fn unsupported_response_format_falls_back_with_a_warning_only_when_allowed() {
        let rejected = r#"{"error":{"message":"'response_format.type' must be 'text'"}}"#;
        let (base_url, reqs) = spawn_mock_server(vec![
            ("400 Bad Request", rejected.into()),
            ("200 OK", ok_body("```json\n{\"a\":1}\n```")),
            ("400 Bad Request", rejected.into()),
        ])
        .await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();
        let mut request = ChatRequest::new(vec![ChatMessage::user("hi")]);
        request.response_format = Some(ResponseFormat::JsonSchema {
            name: "t".into(), schema: serde_json::json!({"type": "object"}), strict: true,
        });
        let result = client.chat_with_warnings(request.clone(), None).await.unwrap();
        assert_eq!(result.warnings[0].kind, LlmWarningKind::ResponseFormatFallback);
        assert!(result.warnings[0].message.contains("response_format"));
        {
            let log = reqs.lock().unwrap();
            let fallback: serde_json::Value = serde_json::from_str(&log[1].body).unwrap();
            assert!(fallback.get("response_format").is_none());
            let last = fallback["messages"].as_array().unwrap().last().unwrap().clone();
            assert_eq!(last["role"], "system");
            assert!(last["content"].as_str().unwrap().contains("JSON schema"));
        }
        let error = client.chat_cancellable(request, None).await.unwrap_err();
        assert!(error.is_response_format_unsupported(), "plain chat reports the rejection: {error:?}");
        assert!(!LlmError::Api { status: 400, message: "bad".into() }.is_response_format_unsupported());
        assert!(!LlmError::Api { status: 500, message: "response_format".into() }.is_response_format_unsupported());
    }

    #[tokio::test]
    async fn response_format_fallback_warning_survives_a_failed_fallback_call() {
        let rejected = r#"{"error":{"message":"'response_format.type' must be 'text'"}}"#;
        let empty = serde_json::json!({
            "model": "m",
            "choices": [{ "finish_reason": "length", "message": { "content": "", "reasoning_content": "thinking" } }]
        })
        .to_string();
        let (base_url, reqs) = spawn_mock_server(vec![
            // 1st call: the fallback request itself is rejected with a non-retryable API error.
            ("400 Bad Request", rejected.into()),
            ("401 Unauthorized", r#"{"error":{"message":"bad key"}}"#.into()),
            // 2nd call: the fallback request succeeds at HTTP level but has no content.
            ("400 Bad Request", rejected.into()),
            ("200 OK", empty),
        ])
        .await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();
        let mut request = ChatRequest::new(vec![ChatMessage::user("hi")]);
        request.response_format = Some(ResponseFormat::JsonSchema {
            name: "t".into(), schema: serde_json::json!({"type": "object"}), strict: true,
        });

        let mut warnings = Vec::new();
        let error = client.chat_collecting_warnings(request.clone(), None, &mut warnings).await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Unauthorized);
        assert_eq!(warnings.iter().map(|w| w.kind).collect::<Vec<_>>(), [LlmWarningKind::ResponseFormatFallback]);
        assert!(warnings[0].message.contains("response_format"));

        let mut warnings = Vec::new();
        let error = client
            .chat_stream_collecting_warnings(request.clone(), None, &mut warnings, |_| {})
            .await
            .unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::EmptyContent);
        assert_eq!(warnings.iter().map(|w| w.kind).collect::<Vec<_>>(), [LlmWarningKind::ResponseFormatFallback]);
        assert_eq!(reqs.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn list_models_sends_optional_bearer_and_sorts() {
        let body = serde_json::json!({
            "data": [
                { "id": "z-model", "owned_by": "local" },
                { "id": "a-model" }
            ]
        })
        .to_string();
        let (base_url, reqs) = spawn_mock_server(vec![("200 OK", body.clone()), ("200 OK", body)]).await;

        let no_auth = LlmClient::new(LlmConfig {
            base_url: base_url.clone(),
            ..LlmConfig::default()
        })
        .unwrap();
        let models = no_auth.list_models().await.unwrap();
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a-model", "z-model"]);

        let with_auth = LlmClient::new(LlmConfig {
            base_url,
            api_key: "sk-local-test".into(),
            ..LlmConfig::default()
        })
        .unwrap();
        let _ = with_auth.list_models().await.unwrap();

        let log = reqs.lock().unwrap();
        assert_eq!(log[0].method, "GET");
        assert_eq!(log[0].path, "/v1/models");
        assert_eq!(log[0].auth, None);
        assert_eq!(log[1].auth.as_deref(), Some("Bearer sk-local-test"));
    }

    #[tokio::test]
    async fn chat_serializes_openai_payload_and_parses_content_variants() {
        let resp1 = serde_json::json!({
            "model": "gemma4-12b",
            "choices": [{
                "finish_reason": "stop",
                "message": {
                    "content": "接続OK",
                    "reasoning_content": "thought"
                }
            }],
            "usage": { "prompt_tokens": 12, "completion_tokens": 4, "total_tokens": 16 }
        })
        .to_string();
        let resp2 = serde_json::json!({
            "choices": [{
                "message": {
                    "content": [
                        { "type": "text", "text": "hello " },
                        { "type": "text", "text": "world" }
                    ]
                }
            }]
        })
        .to_string();
        let (base_url, reqs) = spawn_mock_server(vec![("200 OK", resp1), ("200 OK", resp2)]).await;

        let client = LlmClient::new(LlmConfig {
            base_url,
            model: "gemma4-12b".into(),
            reasoning_effort: Some(ReasoningEffort::None),
            temperature: Some(0.5),
            max_tokens: Some(128),
            system_prompt: "sys".into(),
            ..LlmConfig::default()
        })
        .unwrap();

        let out = client
            .chat(ChatRequest::new(vec![ChatMessage::user("hi")]))
            .await
            .unwrap();
        assert_eq!(out.content, "接続OK");
        assert_eq!(out.reasoning_content.as_deref(), Some("thought"));
        assert_eq!(out.finish_reason.as_deref(), Some("stop"));
        assert_eq!(
            out.usage,
            Some(ChatUsage {
                prompt_tokens: 12,
                completion_tokens: 4,
                total_tokens: 16
            })
        );

        let out2 = client
            .chat(ChatRequest::new(vec![ChatMessage::user("parts")]))
            .await
            .unwrap();
        assert_eq!(out2.content, "hello world");

        let sent: serde_json::Value = serde_json::from_str(&reqs.lock().unwrap()[0].body).unwrap();
        assert_eq!(sent["model"], "gemma4-12b");
        assert_eq!(sent["stream"], false);
        assert_eq!(sent["reasoning_effort"], "none");
        assert_eq!(sent["max_tokens"], 128);
        assert_eq!(sent["messages"][0]["role"], "system");
        assert_eq!(sent["messages"][1]["role"], "user");
    }

    #[tokio::test]
    async fn api_errors_redact_key_and_test_connection_handles_edge_cases() {
        let empty_model = LlmClient::new(LlmConfig::default()).unwrap();
        let fail_empty = empty_model.test_connection(None).await;
        assert!(!fail_empty.ok);
        assert!(fail_empty.error.unwrap().contains("モデル名"));

        let err_json = r#"{"error":{"message":"bad key sk-secret-99"}}"#;
        let ok_chat = serde_json::json!({
            "model": "test-m",
            "choices": [{ "message": { "content": "接続OK" } }]
        })
        .to_string();
        let (base_url, _) = spawn_mock_server(vec![
            ("401 Unauthorized", err_json.to_owned()),
            ("404 Not Found", "not found".to_owned()),
            ("200 OK", ok_chat),
        ])
        .await;

        let client = LlmClient::new(LlmConfig {
            base_url,
            api_key: "sk-secret-99".into(),
            model: "test-m".into(),
            ..LlmConfig::default()
        })
        .unwrap();

        let err = client.list_models().await.unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("401"));
        assert!(!msg.contains("sk-secret-99"));
        assert!(msg.contains("<redacted>"));

        // Second & third requests: /models returns 404, /chat/completions returns 200 -> still ok
        let test_res = client.test_connection(None).await;
        assert!(test_res.ok, "{:?}", test_res.error);
        assert_eq!(test_res.models_count, None);
        assert_eq!(test_res.reply, "接続OK");
    }

    #[test]
    fn llm_error_kind_classifies_all_variants_and_hints() {
        let cases = [
            (LlmError::Cancelled, LlmErrorKind::Cancelled, false),
            (LlmError::Preempted, LlmErrorKind::Preempted, false),
            (LlmError::PolicyBlocked("https://example.com".into()), LlmErrorKind::PolicyBlocked, false),
            (LlmError::ValidationFailed("schema mismatch".into()), LlmErrorKind::ValidationFailed, false),
            (LlmError::ValidationFailed("empty content after reasoning".into()), LlmErrorKind::EmptyContent, false),
            (LlmError::InvalidConfig("モデル名が指定されていません".into()), LlmErrorKind::InvalidConfig, false),
            (LlmError::Http("operation timed out".into()), LlmErrorKind::Timeout, true),
            (LlmError::Http("ComfyUI の画像生成がタイムアウトしました".into()), LlmErrorKind::Timeout, true),
            (LlmError::Http("tcp connect error: connection refused (os error 10061)".into()), LlmErrorKind::ConnectionRefused, true),
            (LlmError::Http("接続できません: 対象のコンピューターによって拒否されたため".into()), LlmErrorKind::ConnectionRefused, true),
            (LlmError::Http("unexpected EOF during chunked stream".into()), LlmErrorKind::Http, true),
            (LlmError::Api { status: 401, message: "invalid api key".into() }, LlmErrorKind::Unauthorized, false),
            (LlmError::Api { status: 403, message: "forbidden".into() }, LlmErrorKind::Unauthorized, false),
            (LlmError::Api { status: 404, message: "not found".into() }, LlmErrorKind::ModelNotFound, false),
            (LlmError::Api { status: 400, message: "The model `qwen-x` does not exist".into() }, LlmErrorKind::ModelNotFound, false),
            (LlmError::Api { status: 400, message: "This model's maximum context length is 8192 tokens".into() }, LlmErrorKind::ContextLengthExceeded, false),
            (LlmError::Api { status: 429, message: "rate limit exceeded".into() }, LlmErrorKind::RateLimited, true),
            (LlmError::Api { status: 408, message: "request timeout".into() }, LlmErrorKind::Timeout, true),
            (LlmError::Api { status: 500, message: "internal server error".into() }, LlmErrorKind::ServerError, true),
            (LlmError::Api { status: 502, message: "bad gateway".into() }, LlmErrorKind::ServerError, true),
            (LlmError::Api { status: 503, message: "service unavailable".into() }, LlmErrorKind::ServerError, true),
            (LlmError::Api { status: 504, message: "gateway timeout".into() }, LlmErrorKind::ServerError, true),
            (LlmError::Api { status: 400, message: "unsupported parameter".into() }, LlmErrorKind::Api, false),
            (LlmError::Parse("invalid JSON at line 1".into()), LlmErrorKind::Parse, false),
            (LlmError::Parse("応答が空です".into()), LlmErrorKind::EmptyContent, false),
            (LlmError::Io("permission denied".into()), LlmErrorKind::Io, false),
            (LlmError::EmptyContent { finish_reason: None, reasoning_chars: 3 }, LlmErrorKind::EmptyContent, false),
        ];

        for (err, expected_kind, expected_retryable) in cases {
            assert_eq!(err.kind(), expected_kind, "unexpected kind for {err:?}");
            assert_eq!(err.is_retryable(), expected_retryable, "unexpected retryable for {err:?}");
        }
    }

    #[test]
    fn llm_error_kind_serializes_as_snake_case() {
        let encoded = serde_json::to_string(&LlmErrorKind::ContextLengthExceeded).unwrap();
        assert_eq!(encoded, "\"context_length_exceeded\"");
        let decoded: LlmErrorKind = serde_json::from_str("\"connection_refused\"").unwrap();
        assert_eq!(decoded, LlmErrorKind::ConnectionRefused);
    }

    #[tokio::test]
    async fn chat_json_retries_truncated_reply_with_higher_max_tokens_without_leaking_eof_error() {
        let truncated = serde_json::json!({
            "model": "m",
            "choices": [{ "finish_reason": "length", "message": { "content": "{\"summary\":\"partial" } }]
        })
        .to_string();
        let complete = ok_body(r#"{"summary":"done"}"#);
        let (base_url, reqs) = spawn_mock_server(vec![("200 OK", truncated), ("200 OK", complete)]).await;
        let client = LlmClient::new(LlmConfig {
            base_url,
            model: "m".into(),
            max_tokens: Some(512),
            ..LlmConfig::default()
        })
        .unwrap();
        let req = ChatRequest::new(vec![ChatMessage::user("explain line")]);
        let mut warnings = Vec::new();
        let result: crate::StructuredResponse<serde_json::Value> = client
            .chat_json_collecting_warnings(req, |_| Ok(()), None, &mut warnings)
            .await
            .unwrap();
        assert_eq!(result.retries, 1);
        assert_eq!(result.value["summary"], "done");
        assert!(result.warnings.iter().any(|w| w.kind == LlmWarningKind::OutputTruncated));
        assert!(result.warnings.iter().any(|w| w.kind == LlmWarningKind::SchemaRepair));

        let log = reqs.lock().unwrap();
        let retry_body: serde_json::Value = serde_json::from_str(&log[1].body).unwrap();
        assert!(retry_body["max_tokens"].as_u64().unwrap() >= 2048, "{retry_body}");
        let messages = retry_body["messages"].to_string();
        assert!(!messages.contains("EOF while parsing"), "{messages}");
        assert!(!messages.contains("partial"), "{messages}");
        assert!(messages.contains("cut off before completion"), "{messages}");
    }

    #[tokio::test]
    async fn chat_json_schema_repair_forbids_explaining_validation_error() {
        let invalid = ok_body(r#"{"wrong": 1}"#);
        let fixed = ok_body(r#"{"summary": "ok"}"#);
        let (base_url, reqs) = spawn_mock_server(vec![("200 OK", invalid), ("200 OK", fixed)]).await;
        let client = LlmClient::new(LlmConfig {
            base_url,
            model: "m".into(),
            max_tokens: Some(512),
            ..LlmConfig::default()
        })
        .unwrap();
        let req = ChatRequest::new(vec![ChatMessage::user("explain line")]);
        let result: crate::StructuredResponse<serde_json::Value> = client
            .chat_json(
                req,
                |v| v.get("summary").map(|_| ()).ok_or_else(|| "missing summary".into()),
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.retries, 1);
        assert_eq!(result.value["summary"], "ok");

        let log = reqs.lock().unwrap();
        let retry_body: serde_json::Value = serde_json::from_str(&log[1].body).unwrap();
        assert_eq!(retry_body["max_tokens"], 512);
        let last_msg = retry_body["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(last_msg.contains("Do not describe or mention this JSON formatting error"), "{last_msg}");
    }

    #[tokio::test]
    async fn chat_stream_requests_usage_and_falls_back_when_stream_options_unsupported() {
        let sse = concat!(
            "data: {\"model\":\"m\",\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"model\":\"m\",\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":5,\"total_tokens\":16}}\n\n",
            "data: [DONE]\n\n",
        );
        let sse_no_usage = concat!(
            "data: {\"model\":\"m\",\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (base_url, reqs) = spawn_mock_server_with_headers(vec![
            ("200 OK", "Content-Type: text/event-stream\r\n", sse.into()),
            ("400 Bad Request", "", r#"{"error":{"message":"Unrecognized request argument: stream_options"}}"#.into()),
            ("200 OK", "Content-Type: text/event-stream\r\n", sse_no_usage.into()),
        ])
        .await;
        let client = LlmClient::new(LlmConfig { base_url, model: "m".into(), ..LlmConfig::default() }).unwrap();

        let mut chunks = String::new();
        let res = client
            .chat_stream(ChatRequest::new(vec![ChatMessage::user("hi")]), None, |c| chunks.push_str(&c.delta_content))
            .await
            .unwrap();
        assert_eq!(chunks, "hi");
        assert_eq!(res.usage, Some(ChatUsage { prompt_tokens: 11, completion_tokens: 5, total_tokens: 16 }));

        let mut chunks2 = String::new();
        let mut warnings = Vec::new();
        let res2 = client
            .chat_stream_collecting_warnings(
                ChatRequest::new(vec![ChatMessage::user("ok")]),
                None,
                &mut warnings,
                |c| chunks2.push_str(&c.delta_content),
            )
            .await
            .unwrap();
        assert_eq!(chunks2, "ok");
        assert_eq!(res2.usage, None);
        assert!(warnings.is_empty(), "stream_options fallback is silent: {warnings:?}");

        let log = reqs.lock().unwrap();
        assert_eq!(log.len(), 3);
        let first: serde_json::Value = serde_json::from_str(&log[0].body).unwrap();
        assert_eq!(first["stream_options"], serde_json::json!({"include_usage": true}));
        let second: serde_json::Value = serde_json::from_str(&log[1].body).unwrap();
        assert_eq!(second["stream_options"], serde_json::json!({"include_usage": true}));
        let third: serde_json::Value = serde_json::from_str(&log[2].body).unwrap();
        assert!(third.get("stream_options").is_none());
    }
}
