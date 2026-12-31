use tauri::{AppHandle, Emitter, State};

use super::*;
use crate::{ai::AiHub, cpu_image::{CpuImageStatus, INSTALL_CANCELLED}, session::*};

/// Tells the running game whether `LLM_IMAGE` can draw now.
async fn sync_image_ready(app: &AppHandle, host: &SessionHost, hub: &AiHub) -> SessionResult<()> {
    let ready = hub.cpu_image.image_ready(&get_llm_config(app.clone()).await?.comfyui);
    host.call_await(move |session| { session.set_comfyui_enabled(ready); Ok(()) }).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn cpu_image_status(hub: State<'_, AiHub>) -> CpuImageStatus {
    hub.cpu_image.status()
}

/// Downloads the engine and its models. `accept_license` must be the user's own choice: Anima is
/// for non-commercial use only. Returns false when the user cancelled.
#[tauri::command(rename_all = "snake_case")]
pub async fn cpu_image_install(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, accept_license: bool,
) -> SessionResult<bool> {
    if !accept_license {
        return Err("モデルのライセンスへの同意が必要です".into());
    }
    let progress = app.clone();
    match hub.cpu_image.install(move |event| { let _ = progress.emit("cpu-image-install-progress", event); }).await {
        Ok(()) => {}
        Err(error) if error == INSTALL_CANCELLED => return Ok(false),
        Err(error) => return Err(error),
    }
    sync_image_ready(&app, &host, &hub).await?;
    Ok(true)
}

#[tauri::command(rename_all = "snake_case")]
pub fn cpu_image_cancel_install(hub: State<'_, AiHub>) -> bool {
    hub.cpu_image.cancel_install()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cpu_image_remove(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
) -> SessionResult<CpuImageStatus> {
    let removed = hub.cpu_image.remove().await;
    sync_image_ready(&app, &host, &hub).await?;
    removed?;
    Ok(hub.cpu_image.status())
}
