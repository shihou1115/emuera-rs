use emuera_llm::{LlmError, LlmErrorKind, LlmWarning, LlmWarningKind, classify_comfy_error};
use emuera_runtime::llm::LlmRuntimeWarning;
use serde::{Deserialize, Serialize};

/// Structured UI message with a localization key, template parameters, and Japanese fallback text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiMessage {
    pub code: String,
    pub params: Vec<String>,
    pub fallback_ja: String,
}

impl UiMessage {
    pub fn new(
        code: impl Into<String>,
        params: Vec<String>,
        fallback_ja: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            params,
            fallback_ja: fallback_ja.into(),
        }
    }
}

/// 1-click recovery action suggested to the user for an error condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    Retry,
    OpenLlmSettings,
    RefreshModels,
    SwitchOffline,
    OpenComfySettings,
}

/// Classified LLM/ComfyUI error with localization payload and UI recovery hint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiErrorDetail {
    pub kind: LlmErrorKind,
    pub message: UiMessage,
    pub recovery: Option<RecoveryAction>,
    pub retryable: bool,
}

fn is_comfy_hint(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("comfyui")
        || lower.contains("unet")
        || lower.contains("ksampler")
        || lower.contains("latent")
        || text.contains("外部 CLIP")
        || text.contains("外部 VAE")
        || text.contains("チェックポイント")
        || text.contains("ワークフロー JSON")
        || text.contains("画像生成")
}

fn raw_detail(err: &LlmError) -> String {
    match err {
        LlmError::Cancelled | LlmError::Preempted => String::new(),
        LlmError::PolicyBlocked(s)
        | LlmError::ValidationFailed(s)
        | LlmError::InvalidConfig(s)
        | LlmError::Http(s)
        | LlmError::Parse(s)
        | LlmError::Io(s) => s.clone(),
        LlmError::Api { status, message } => format!("HTTP {status}: {message}"),
        LlmError::EmptyContent { .. } => err.to_string(),
    }
}

fn status_and_message(err: &LlmError) -> Vec<String> {
    match err {
        LlmError::Api { status, message } => vec![status.to_string(), message.clone()],
        _ => vec![raw_detail(err)],
    }
}

/// Maps an [`LlmError`] into a structured [`UiErrorDetail`] with code, fallback Japanese text, and recovery action.
pub fn classify_llm_error(err: &LlmError) -> UiErrorDetail {
    let kind = err.kind();
    let retryable = err.is_retryable();
    let detail = raw_detail(err);

    let (message, recovery) = match kind {
        LlmErrorKind::Cancelled => (
            UiMessage::new("llm.error.cancelled", Vec::new(), err.to_string()),
            None,
        ),
        LlmErrorKind::Preempted => (
            UiMessage::new("llm.error.preempted", Vec::new(), err.to_string()),
            None,
        ),
        LlmErrorKind::PolicyBlocked => (
            UiMessage::new("llm.error.policy_blocked", vec![detail], err.to_string()),
            Some(RecoveryAction::OpenLlmSettings),
        ),
        LlmErrorKind::ValidationFailed => (
            UiMessage::new("llm.error.validation_failed", vec![detail], err.to_string()),
            Some(RecoveryAction::Retry),
        ),
        LlmErrorKind::InvalidConfig => {
            let recovery = if is_comfy_hint(&detail) {
                RecoveryAction::OpenComfySettings
            } else {
                RecoveryAction::OpenLlmSettings
            };
            (
                UiMessage::new("llm.error.invalid_config", vec![detail], err.to_string()),
                Some(recovery),
            )
        }
        LlmErrorKind::Timeout => (
            UiMessage::new(
                "llm.error.timeout",
                vec![detail.clone()],
                format!("リクエストがタイムアウトしました: {detail}"),
            ),
            Some(RecoveryAction::Retry),
        ),
        LlmErrorKind::ConnectionRefused => (
            UiMessage::new(
                "llm.error.connection_refused",
                vec![detail.clone()],
                format!("サーバーに接続できませんでした（起動状況と URL を確認してください）: {detail}"),
            ),
            Some(RecoveryAction::SwitchOffline),
        ),
        LlmErrorKind::Unauthorized => (
            UiMessage::new(
                "llm.error.unauthorized",
                status_and_message(err),
                format!("認証に失敗しました（API キーを確認してください）: {detail}"),
            ),
            Some(RecoveryAction::OpenLlmSettings),
        ),
        LlmErrorKind::RateLimited => (
            UiMessage::new(
                "llm.error.rate_limited",
                status_and_message(err),
                format!("レート制限に達しました。少し待ってから再試行してください: {detail}"),
            ),
            Some(RecoveryAction::Retry),
        ),
        LlmErrorKind::ServerError => (
            UiMessage::new(
                "llm.error.server_error",
                status_and_message(err),
                format!("サーバー側でエラーが発生しました: {detail}"),
            ),
            Some(RecoveryAction::Retry),
        ),
        LlmErrorKind::ModelNotFound => (
            UiMessage::new(
                "llm.error.model_not_found",
                vec![detail.clone()],
                format!(
                    "指定されたモデルが見つかりません（モデル一覧を再取得して確認してください）: {detail}"
                ),
            ),
            Some(RecoveryAction::RefreshModels),
        ),
        LlmErrorKind::ContextLengthExceeded => (
            UiMessage::new(
                "llm.error.context_length_exceeded",
                vec![detail.clone()],
                format!("入力がモデルのコンテキスト長上限を超えました: {detail}"),
            ),
            Some(RecoveryAction::OpenLlmSettings),
        ),
        LlmErrorKind::EmptyContent => (
            UiMessage::new(
                "llm.error.empty_content",
                vec![detail.clone()],
                format!(
                    "応答本文が空でした（推論レベルや最大トークン数を確認してください）: {detail}"
                ),
            ),
            Some(RecoveryAction::OpenLlmSettings),
        ),
        LlmErrorKind::Http => (
            UiMessage::new("llm.error.http", vec![detail], err.to_string()),
            Some(RecoveryAction::Retry),
        ),
        LlmErrorKind::Api => {
            let recovery = if is_comfy_hint(&detail) {
                RecoveryAction::OpenComfySettings
            } else {
                RecoveryAction::OpenLlmSettings
            };
            (
                UiMessage::new("llm.error.api", status_and_message(err), err.to_string()),
                Some(recovery),
            )
        }
        LlmErrorKind::Parse => (
            UiMessage::new("llm.error.parse", vec![detail], err.to_string()),
            Some(RecoveryAction::Retry),
        ),
        LlmErrorKind::Io => (
            UiMessage::new("llm.error.io", vec![detail], err.to_string()),
            None,
        ),
    };

    UiErrorDetail {
        kind,
        message,
        recovery,
        retryable,
    }
}

/// Maps a ComfyUI failure into a [`UiErrorDetail`]: timeouts suggest a retry, while refused
/// connections, missing models / custom nodes and API errors open the ComfyUI settings.
pub fn classify_comfy_error_detail(err: &LlmError) -> UiErrorDetail {
    let kind = classify_comfy_error(err);
    if matches!(kind, LlmErrorKind::Cancelled | LlmErrorKind::Preempted) {
        return classify_llm_error(err);
    }
    let detail = raw_detail(err);
    let (code, fallback, recovery) = match kind {
        LlmErrorKind::Timeout => ("comfy.error.timeout",
            format!("ComfyUI の画像生成がタイムアウトしました（タイムアウト秒数や生成ステップ数を確認してください）: {detail}"),
            RecoveryAction::Retry),
        LlmErrorKind::ConnectionRefused => ("comfy.error.connection_refused",
            format!("ComfyUI に接続できませんでした（ComfyUI の起動状況と URL を確認してください）: {detail}"),
            RecoveryAction::OpenComfySettings),
        LlmErrorKind::ModelNotFound => ("comfy.error.missing_model",
            format!("ComfyUI のモデルまたはカスタムノードが見つかりません（ComfyUI 設定でモデルを選び直してください）: {detail}"),
            RecoveryAction::OpenComfySettings),
        LlmErrorKind::ServerError | LlmErrorKind::Http | LlmErrorKind::RateLimited => ("comfy.error.server_error",
            format!("ComfyUI でエラーが発生しました: {detail}"), RecoveryAction::Retry),
        _ => ("comfy.error.api", format!("ComfyUI のリクエストに失敗しました: {detail}"), RecoveryAction::OpenComfySettings),
    };
    UiErrorDetail {
        kind,
        message: UiMessage::new(code, vec![detail], fallback),
        recovery: Some(recovery),
        retryable: matches!(kind, LlmErrorKind::Timeout | LlmErrorKind::ConnectionRefused
            | LlmErrorKind::ServerError | LlmErrorKind::RateLimited | LlmErrorKind::Http),
    }
}

/// A failure of the CPU engine. The engine's own message says what is wrong; the settings are
/// where it is installed.
pub fn classify_cpu_image_error_detail(err: &LlmError) -> UiErrorDetail {
    let detail = raw_detail(err);
    let (code, fallback, recovery) = match err {
        LlmError::InvalidConfig(_) => ("comfy.error.cpu_setup", detail.clone(), RecoveryAction::OpenComfySettings),
        _ => ("comfy.error.cpu_engine", format!("CPU での画像生成に失敗しました: {detail}"), RecoveryAction::Retry),
    };
    UiErrorDetail {
        kind: err.kind(),
        message: UiMessage::new(code, vec![detail], fallback),
        recovery: Some(recovery),
        retryable: !matches!(err, LlmError::InvalidConfig(_)),
    }
}

/// Localizable message for a non-fatal [`LlmWarning`].
pub fn llm_warning_message(warning: &LlmWarning) -> UiMessage {
    let code = match warning.kind {
        LlmWarningKind::ResponseFormatFallback => "llm.warning.response_format_fallback",
        LlmWarningKind::OutputTruncated => "llm.warning.output_truncated",
        LlmWarningKind::Retried => "llm.warning.retried",
        LlmWarningKind::SchemaRepair => "llm.warning.schema_repair",
    };
    UiMessage::new(code, vec![warning.message.clone()], warning.message.clone())
}

/// Warning shown when the prompt context was cut to fit the token budget.
pub fn context_truncated_message(feature: &str, budget_tokens: usize) -> UiMessage {
    UiMessage::new(
        "llm.warning.context_truncated",
        vec![feature.to_owned(), budget_tokens.to_string()],
        format!("送信する文脈がトークン上限（{budget_tokens} トークン）を超えたため一部を省略しました（{feature}）"),
    )
}

/// Localizable message for a `.llm_mem.json` load / parse / save failure.
pub fn runtime_warning_message(warning: &LlmRuntimeWarning) -> UiMessage {
    UiMessage::new(
        warning.code,
        vec![warning.path.display().to_string(), warning.detail.clone()],
        warning.message.clone(),
    )
}

/// Supported UI languages for AI explanations: `(code, language name for the prompt)`.
/// Unknown or missing tags fall back to Japanese.
pub fn explanation_language(ui_lang: Option<&str>) -> (&'static str, &'static str) {
    let tag = ui_lang.unwrap_or_default().trim().replace('_', "-").to_ascii_lowercase();
    match tag.as_str() {
        "en" | "en-us" | "en-gb" => ("en", "English"),
        "zh-cn" | "zh" | "zh-hans" | "zh-sg" => ("zh-CN", "Simplified Chinese"),
        "zh-tw" | "zh-hant" | "zh-hk" => ("zh-TW", "Traditional Chinese"),
        "ko" | "ko-kr" => ("ko", "Korean"),
        _ => ("ja", "Japanese"),
    }
}

/// One warning or diagnostic to summarize.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningInput {
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub position: Option<String>,
}

/// Identical or repeated warnings folded into one row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarningGroup {
    /// Grouping key: level, source and the message with numbers replaced by `#`.
    pub key: String,
    pub level: String,
    pub source: String,
    /// The first message of the group, verbatim.
    pub sample: String,
    pub count: usize,
    /// Distinct positions (at most [`MAX_GROUP_POSITIONS`]).
    pub positions: Vec<String>,
}

pub const MAX_GROUP_POSITIONS: usize = 5;

fn normalize_warning_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_digits = false;
    let mut in_space = false;
    for ch in text.trim().chars() {
        if ch.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
            in_space = false;
        } else if ch.is_whitespace() {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
            in_digits = false;
        } else {
            out.push(ch);
            in_digits = false;
            in_space = false;
        }
    }
    out
}

/// Groups identical / repeated warnings (numbers such as line numbers or counts are ignored),
/// most frequent first, keeping first-seen order between equal counts.
pub fn group_warnings(items: &[WarningInput]) -> Vec<WarningGroup> {
    let mut groups: Vec<WarningGroup> = Vec::new();
    for item in items {
        let source = item.source.clone().unwrap_or_default();
        let key = format!("{}|{}|{}", item.level, source, normalize_warning_text(&item.message));
        let index = match groups.iter().position(|group| group.key == key) {
            Some(index) => index,
            None => {
                groups.push(WarningGroup {
                    key, level: item.level.clone(), source, sample: item.message.trim().to_owned(), count: 0, positions: Vec::new(),
                });
                groups.len() - 1
            }
        };
        let group = &mut groups[index];
        group.count += 1;
        if let Some(position) = item.position.as_deref().map(str::trim).filter(|p| !p.is_empty())
            && group.positions.len() < MAX_GROUP_POSITIONS
            && !group.positions.iter().any(|p| p == position)
        {
            group.positions.push(position.to_owned());
        }
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.count));
    groups
}

/// Error envelope of the v0.1.8 commands (`Result<T, IpcError>`). `message.code` equals `code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcError {
    /// Stable machine code, e.g. "patch.mismatch". Never localized.
    pub code: String,
    /// Localizable message (same shape as the existing `UiMessage`).
    pub message: UiMessage,
    /// Optional game-relative file the error is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// True when retrying the same request can succeed without user action (I/O lock, busy).
    #[serde(default)]
    pub retryable: bool,
}

impl IpcError {
    pub fn new(code: impl Into<String>, params: Vec<String>, fallback_ja: impl Into<String>) -> Self {
        let code = code.into();
        Self { message: UiMessage::new(code.clone(), params, fallback_ja), code, file: None, retryable: false }
    }

    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    pub fn retryable(mut self) -> Self {
        self.retryable = true;
        self
    }
}

impl From<String> for IpcError {
    fn from(error: String) -> Self {
        Self::new("internal", vec![error.clone()], error)
    }
}

impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message.fallback_ja)
    }
}

impl std::error::Error for IpcError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_llm_error_covers_every_error_kind_and_recovery() {
        let cases = vec![
            (
                LlmError::Cancelled,
                LlmErrorKind::Cancelled,
                "llm.error.cancelled",
                None,
                false,
                0usize,
            ),
            (
                LlmError::Preempted,
                LlmErrorKind::Preempted,
                "llm.error.preempted",
                None,
                false,
                0,
            ),
            (
                LlmError::PolicyBlocked("https://api.example.com".into()),
                LlmErrorKind::PolicyBlocked,
                "llm.error.policy_blocked",
                Some(RecoveryAction::OpenLlmSettings),
                false,
                1,
            ),
            (
                LlmError::ValidationFailed("schema mismatch".into()),
                LlmErrorKind::ValidationFailed,
                "llm.error.validation_failed",
                Some(RecoveryAction::Retry),
                false,
                1,
            ),
            (
                LlmError::InvalidConfig("モデル名が指定されていません".into()),
                LlmErrorKind::InvalidConfig,
                "llm.error.invalid_config",
                Some(RecoveryAction::OpenLlmSettings),
                false,
                1,
            ),
            (
                LlmError::InvalidConfig("ComfyUI のチェックポイントが見つかりません".into()),
                LlmErrorKind::InvalidConfig,
                "llm.error.invalid_config",
                Some(RecoveryAction::OpenComfySettings),
                false,
                1,
            ),
            (
                LlmError::Http("operation timed out".into()),
                LlmErrorKind::Timeout,
                "llm.error.timeout",
                Some(RecoveryAction::Retry),
                true,
                1,
            ),
            (
                LlmError::Http("tcp connect error: connection refused".into()),
                LlmErrorKind::ConnectionRefused,
                "llm.error.connection_refused",
                Some(RecoveryAction::SwitchOffline),
                true,
                1,
            ),
            (
                LlmError::Api {
                    status: 401,
                    message: "bad key".into(),
                },
                LlmErrorKind::Unauthorized,
                "llm.error.unauthorized",
                Some(RecoveryAction::OpenLlmSettings),
                false,
                2,
            ),
            (
                LlmError::Api {
                    status: 429,
                    message: "too many requests".into(),
                },
                LlmErrorKind::RateLimited,
                "llm.error.rate_limited",
                Some(RecoveryAction::Retry),
                true,
                2,
            ),
            (
                LlmError::Api {
                    status: 503,
                    message: "service unavailable".into(),
                },
                LlmErrorKind::ServerError,
                "llm.error.server_error",
                Some(RecoveryAction::Retry),
                true,
                2,
            ),
            (
                LlmError::Api {
                    status: 404,
                    message: "model not found".into(),
                },
                LlmErrorKind::ModelNotFound,
                "llm.error.model_not_found",
                Some(RecoveryAction::RefreshModels),
                false,
                1,
            ),
            (
                LlmError::Api {
                    status: 400,
                    message: "maximum context length exceeded".into(),
                },
                LlmErrorKind::ContextLengthExceeded,
                "llm.error.context_length_exceeded",
                Some(RecoveryAction::OpenLlmSettings),
                false,
                1,
            ),
            (
                LlmError::ValidationFailed("empty content after reasoning".into()),
                LlmErrorKind::EmptyContent,
                "llm.error.empty_content",
                Some(RecoveryAction::OpenLlmSettings),
                false,
                1,
            ),
            (
                LlmError::Http("unexpected EOF".into()),
                LlmErrorKind::Http,
                "llm.error.http",
                Some(RecoveryAction::Retry),
                true,
                1,
            ),
            (
                LlmError::Api {
                    status: 400,
                    message: "bad request".into(),
                },
                LlmErrorKind::Api,
                "llm.error.api",
                Some(RecoveryAction::OpenLlmSettings),
                false,
                2,
            ),
            (
                LlmError::Parse("invalid JSON".into()),
                LlmErrorKind::Parse,
                "llm.error.parse",
                Some(RecoveryAction::Retry),
                false,
                1,
            ),
            (
                LlmError::Io("permission denied".into()),
                LlmErrorKind::Io,
                "llm.error.io",
                None,
                false,
                1,
            ),
        ];

        for (err, kind, code, recovery, retryable, param_len) in cases {
            let detail = classify_llm_error(&err);
            assert_eq!(detail.kind, kind, "kind mismatch for {err:?}");
            assert_eq!(detail.message.code, code, "code mismatch for {err:?}");
            assert_eq!(detail.recovery, recovery, "recovery mismatch for {err:?}");
            assert_eq!(detail.retryable, retryable, "retryable mismatch for {err:?}");
            assert_eq!(
                detail.message.params.len(),
                param_len,
                "params len mismatch for {err:?}"
            );
            assert!(
                !detail.message.fallback_ja.trim().is_empty(),
                "empty fallback_ja for {err:?}"
            );
        }
    }

    #[test]
    fn recovery_action_and_ui_error_detail_serialize_cleanly() {
        let detail = classify_llm_error(&LlmError::Api {
            status: 404,
            message: "model not found".into(),
        });
        let value = serde_json::to_value(&detail).unwrap();
        assert_eq!(value["kind"], "model_not_found");
        assert_eq!(value["recovery"], "refresh_models");
        assert_eq!(value["retryable"], false);
        assert_eq!(value["message"]["code"], "llm.error.model_not_found");

        let comfy_detail = classify_llm_error(&LlmError::InvalidConfig(
            "UNETLoader モードでは外部 CLIP の指定が必要です".into(),
        ));
        let comfy_value = serde_json::to_value(&comfy_detail).unwrap();
        assert_eq!(comfy_value["recovery"], "open_comfy_settings");

        let offline_value = serde_json::to_value(RecoveryAction::SwitchOffline).unwrap();
        assert_eq!(offline_value, "switch_offline");
    }

    #[test]
    fn empty_content_variant_maps_to_empty_content_detail() {
        let detail = classify_llm_error(&LlmError::EmptyContent { finish_reason: Some("length".into()), reasoning_chars: 40 });
        assert_eq!(detail.kind, LlmErrorKind::EmptyContent);
        assert_eq!(detail.recovery, Some(RecoveryAction::OpenLlmSettings));
        assert!(detail.message.params[0].contains("finish_reason=length"));
    }

    #[test]
    fn comfy_errors_get_comfy_codes_and_recovery() {
        let cases = [
            (LlmError::Http("ComfyUI の画像生成がタイムアウトしました".into()), "comfy.error.timeout", RecoveryAction::Retry, true),
            (LlmError::Http("tcp connect error: connection refused".into()), "comfy.error.connection_refused", RecoveryAction::OpenComfySettings, true),
            (LlmError::Api { status: 400, message: "ComfyUI ノードエラー: value_not_in_list ckpt_name".into() }, "comfy.error.missing_model", RecoveryAction::OpenComfySettings, false),
            (LlmError::Api { status: 500, message: "CUDA out of memory".into() }, "comfy.error.server_error", RecoveryAction::Retry, true),
            (LlmError::Api { status: 400, message: "prompt has no outputs".into() }, "comfy.error.api", RecoveryAction::OpenComfySettings, false),
        ];
        for (err, code, recovery, retryable) in cases {
            let detail = classify_comfy_error_detail(&err);
            assert_eq!(detail.message.code, code, "{err:?}");
            assert_eq!(detail.recovery, Some(recovery), "{err:?}");
            assert_eq!(detail.retryable, retryable, "{err:?}");
        }
        assert_eq!(classify_comfy_error_detail(&LlmError::Cancelled).message.code, "llm.error.cancelled");
    }

    #[test]
    fn warnings_map_to_stable_codes() {
        let warning = LlmWarning::new(LlmWarningKind::ResponseFormatFallback, "fallback");
        assert_eq!(llm_warning_message(&warning).code, "llm.warning.response_format_fallback");
        assert_eq!(llm_warning_message(&LlmWarning::new(LlmWarningKind::OutputTruncated, "t")).code, "llm.warning.output_truncated");
        let truncated = context_truncated_message("translate", 4096);
        assert_eq!(truncated.params, ["translate", "4096"]);
        let runtime = runtime_warning_message(&LlmRuntimeWarning {
            code: "llm.memory.parse_failed", path: "a/save00.sav.llm_mem.json".into(), detail: "EOF".into(), message: "壊れています".into(),
        });
        assert_eq!(runtime.code, "llm.memory.parse_failed");
        assert_eq!(runtime.params[1], "EOF");
        assert_eq!(runtime.fallback_ja, "壊れています");
    }

    #[test]
    fn explanation_language_supports_five_languages_and_defaults_to_japanese() {
        assert_eq!(explanation_language(None), ("ja", "Japanese"));
        assert_eq!(explanation_language(Some("EN-us")), ("en", "English"));
        assert_eq!(explanation_language(Some("zh-CN")), ("zh-CN", "Simplified Chinese"));
        assert_eq!(explanation_language(Some("zh_TW")), ("zh-TW", "Traditional Chinese"));
        assert_eq!(explanation_language(Some("ko")), ("ko", "Korean"));
        assert_eq!(explanation_language(Some("fr")), ("ja", "Japanese"));
    }

    #[test]
    fn group_warnings_folds_repeats_ignoring_numbers() {
        let item = |level: &str, message: &str, position: Option<&str>| WarningInput {
            level: level.into(), message: message.into(), source: None, position: position.map(str::to_owned),
        };
        let groups = group_warnings(&[
            item("Warn", "未定義の変数 A:1", Some("A.ERB:10")),
            item("Error", "構文エラー", None),
            item("Warn", "未定義の変数 A:2", Some("A.ERB:12")),
            item("Warn", "未定義の変数  A:30", Some("A.ERB:10")),
        ]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].count, 3);
        assert_eq!(groups[0].sample, "未定義の変数 A:1");
        assert_eq!(groups[0].positions, ["A.ERB:10", "A.ERB:12"]);
        assert_eq!(groups[1].level, "Error");
        assert!(group_warnings(&[]).is_empty());
    }
}
