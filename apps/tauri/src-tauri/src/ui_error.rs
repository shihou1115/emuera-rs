use emuera_llm::{LlmError, LlmErrorKind};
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
}
