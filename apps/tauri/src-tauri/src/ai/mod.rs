use std::{
    collections::{HashSet, VecDeque},
    fs::{self, OpenOptions},
    future::Future,
    hash::{BuildHasher, RandomState},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use emuera_llm::{
    CancelToken, ChatMessage, ChatRequest, ComfyGenerateRequest, ComfyGeneratedImage, ComfyProgress,
    ComfyUiClient, ComfyUiConfig, LlmClient, LlmConfig, LlmError, LlmErrorKind, LlmPriority, LlmScheduler,
    LlmWarning, ReasoningEffort, RequestRegistry, ResponseFormat, SendDecision, compose_prompts, evaluate_comfyui_send_policy,
    evaluate_send_policy, sanitize_for_prompt, trim_head_to_token_budget, trim_to_token_budget,
    wrap_untrusted,
};
use emuera_runtime::{AsyncLlmKind, AsyncLlmRequest, AsyncLlmResponse, AsyncLlmStatus, LlmMemoryEntry};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::diag_patch::{PatchEdit, VerifiedEdit, edits_snippet};
use crate::ui_error::{
    UiErrorDetail, UiMessage, WarningGroup, WarningInput, classify_comfy_error_detail, classify_cpu_image_error_detail, classify_llm_error,
    context_truncated_message, explanation_language, group_warnings, llm_warning_message,
};

mod comfy_temp;
mod hub;
mod infer;
mod script_llm;
mod storage;
#[cfg(test)]
mod tests;
mod types;

pub use self::types::*;
pub use self::comfy_temp::*;
pub use self::hub::*;
pub use self::script_llm::*;
