mod client;
mod config;
mod presets;
mod workflow;

#[cfg(test)]
mod tests;

pub use client::{ComfyUiClient, classify_comfy_error};
pub use config::{
    ComfyConnectionTestResult, ComfyGenerateRequest, ComfyGeneratedImage, ComfyLoraConfig,
    ComfyProgress, ComfySavedPreset, ComfyUiConfig, MAX_COMFY_IMAGE_BYTES, MAX_COMFY_LORAS,
    MAX_COMFY_SAVED_PRESET_NAME_CHARS, MAX_COMFY_SAVED_PRESETS, MAX_COMFY_TEMP_FILES,
    MAX_COMFY_TEMP_MB, evaluate_comfyui_send_policy,
};
pub use presets::{
    ComfyLatentType, ComfyLoaderMode, ComfyModelCatalog, ComfyPresetSuggestion,
    needs_external_components, suggest_comfy_preset,
};
pub use workflow::{build_workflow_prompt, compose_prompts, resolve_seed};