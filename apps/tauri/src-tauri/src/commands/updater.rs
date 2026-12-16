use tauri::{AppHandle, Emitter, State};

use crate::session::*;

#[tauri::command(rename_all = "snake_case")]
pub async fn check_for_updates(
    updater: State<'_, crate::updater::UpdaterState>,
) -> SessionResult<crate::updater::UpdateCheckResult> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("実行ファイルのパス取得に失敗しました: {e}"))?;
    crate::updater::check_for_updates_with(
        &crate::updater::UpdaterClient::production(),
        &updater,
        env!("CARGO_PKG_VERSION"),
        &exe,
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn apply_update(
    app: AppHandle,
    updater: State<'_, crate::updater::UpdaterState>,
    tag_name: String,
) -> SessionResult<crate::updater::ApplyUpdateResult> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("実行ファイルのパス取得に失敗しました: {e}"))?;
    let app_emit = app.clone();
    let mut res = crate::updater::apply_update_with(
        &crate::updater::UpdaterClient::production(),
        &updater,
        &tag_name,
        &exe,
        move |ev| {
            let _ = app_emit.emit("updater-progress", ev);
        },
    )
    .await?;

    if crate::updater::spawn_restarted_exe_after_exit(&exe).is_ok() {
        let _ = app.emit(
            "updater-progress",
            crate::updater::UpdateProgressEvent {
                stage: "restarting".to_owned(),
                message: "新しいバージョンを起動しています…".to_owned(),
                downloaded_bytes: 0,
                total_bytes: None,
            },
        );
        res.restarting = true;
        let app_exit = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            app_exit.exit(0);
        });
    }
    Ok(res)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_update(
    updater: State<'_, crate::updater::UpdaterState>,
) -> SessionResult<bool> {
    Ok(updater.cancel_active())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_release_page(url: String) -> SessionResult<()> {
    crate::updater::open_release_page_in_browser(&url)
}
