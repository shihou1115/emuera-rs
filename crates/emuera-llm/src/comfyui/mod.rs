mod client;
mod config;
mod presets;
mod workflow;

#[cfg(test)]
mod tests;

pub use client::{ComfyUiClient, classify_comfy_error};
pub use config::{
    ComfyConnectionTestResult, ComfyGenerateRequest, ComfyGeneratedImage, ComfyProgress,
    ComfyUiConfig, MAX_COMFY_IMAGE_BYTES, evaluate_comfyui_send_policy,
};
pub use presets::{
    ComfyLatentType, ComfyLoaderMode, ComfyModelCatalog, ComfyPresetSuggestion,
    needs_external_components, suggest_comfy_preset,
};
pub use workflow::{build_workflow_prompt, compose_prompts, resolve_seed};