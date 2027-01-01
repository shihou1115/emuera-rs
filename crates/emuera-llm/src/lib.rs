//! OpenAI-compatible HTTP LLM client and configuration store.

mod client;
mod comfy_prompt;
mod comfyui;
mod config;
mod cpu_image;
mod danbooru;

pub use danbooru::{
    DANBOORU_BASE_URL, DANBOORU_DICT_FILE_NAME, DanbooruAppearance, DanbooruCandidate, DanbooruClient, DanbooruDict,
    DanbooruTranslation, NAME_TRANSLATION_INSTRUCTION, exact_candidate, kana_to_romaji, normalize_tag, title_copyright, translated_candidate, select_appearance_tags, tag_to_prompt,
};
pub use client::{
    ChatMessage, ChatRequest, ChatResponse, ChatResult, ChatRole, ChatUsage, ConnectionTestResult, LlmClient,
    LlmError, LlmErrorKind, LlmWarning, LlmWarningKind, ModelInfo,
};
pub use comfyui::{
    ComfyConnectionTestResult, ComfyGenerateRequest, ComfyGeneratedImage, ComfyLatentType,
    ComfyLoaderMode, ComfyLoraConfig, ComfyModelCatalog, ComfyPresetSuggestion, ComfyProgress,
    ComfySavedPreset, ComfyUiClient, ComfyUiConfig, MAX_COMFY_IMAGE_BYTES, MAX_COMFY_LORAS,
    MAX_COMFY_SAVED_PRESET_NAME_CHARS, MAX_COMFY_SAVED_PRESETS, MAX_COMFY_TEMP_FILES,
    MAX_COMFY_TEMP_MB, build_workflow_prompt, classify_comfy_error, compose_prompts,
    evaluate_comfyui_send_policy, needs_external_components, resolve_seed, suggest_comfy_preset,
};
pub use cpu_image::{
    CPU_IMAGE_MODEL_NAME, CPU_IMAGE_TIMEOUT_SECS, CpuImageClient, CpuImageConfig, CpuImageQuality, ImageEngine,
    build_cpu_image_request,
};
pub use comfy_prompt::{
    APPEARANCE_DRAFT_INSTRUCTION, AppearanceBook, PromptStyle, active_model_name, clean_appearance_tags,
    detect_prompt_style, ensure_appearance, resolve_prompt_style, scene_prompt_instruction, scene_negative, solo_scene_prompt, multiple_subjects,
};
mod embeddings;
mod policy;
mod scheduler;
mod stream;
mod structured;

pub use config::{
    LLM_CONFIG_FILE_NAME, LlmConfig, LlmProfileOverride, LlmSavedPreset,
    MAX_SAVED_PRESET_NAME_CHARS, MAX_SAVED_PRESETS, ReasoningEffort, RemotePolicy,
    load_config, save_config,
};
pub use embeddings::{EmbeddingRequest, EmbeddingResponse, cosine_similarity, keyword_ngram_score};
pub use policy::{SendDecision, bounded_history, estimate_tokens, evaluate_send_policy, sanitize_for_prompt, trim_head_to_token_budget, trim_to_token_budget, wrap_untrusted};
pub use scheduler::{CancelToken, LlmPermit, LlmPriority, LlmScheduler, RequestRegistry};
pub use stream::StreamChunk;
pub use structured::{ResponseFormat, StructuredResponse, parse_json_lenient};
