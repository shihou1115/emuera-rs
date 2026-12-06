pub mod ai;
pub mod commands;
pub mod sidecar;
pub mod recent;
pub mod session;
pub mod updater;

use commands::*;
use session::{StartupArgs, handle_emuera_asset_request};
use tauri::{
    AppHandle, Emitter, Manager, Theme, Wry,
    http::Response,
    menu::{Menu, MenuBuilder, MenuItem, MenuItemBuilder, SubmenuBuilder},
    window::Color,
};

/// Event the frontend listens to; the payload is the menu item id (an `actions` key in app.mjs).
pub const MENU_EVENT: &str = "menu-action";

/// Menu label with a right-aligned shortcut hint. Shortcuts are handled by the frontend
/// (so INPUTMOUSEKEY can still receive every key), so they are not registered natively.
fn label(text: &str, shortcut: &str) -> String {
    if shortcut.is_empty() { text.to_owned() } else { format!("{text}\t{shortcut}") }
}

fn build_menu(app: &AppHandle) -> tauri::Result<(Menu<Wry>, MenuItem<Wry>)> {
    let item = |id: &str, text: &str, shortcut: &str| MenuItemBuilder::with_id(id, label(text, shortcut)).build(app);
    let file = SubmenuBuilder::new(app, "ファイル(&F)")
        .item(&item("open", "ゲームを開く(&O)…", "Ctrl+O")?)
        .item(&item("launcher", "最近遊んだゲーム(&L)", "")?)
        .separator()
        .item(&item("title", "タイトルへ戻る(&T)", "Ctrl+T")?)
        .item(&item("reload", "ERB再読込(&R)", "Ctrl+R")?)
        .item(&item("reboot", "再起動(&B)", "Ctrl+Shift+R")?)
        .separator()
        .item(&item("savelog", "ログ保存(&S)", "Ctrl+S")?)
        .item(&item("cliplog", "ログをクリップボードにコピー(&C)", "")?)
        .separator()
        .close_window_with_text("終了(&X)")
        .build()?;
    let mut groups = SubmenuBuilder::new(app, "マクログループ(&G)");
    for g in 0..10 {
        groups = groups.item(&item(&format!("macro-group-{g}"), &format!("グループ {g}"), &format!("Ctrl+{g}"))?);
    }
    let view = SubmenuBuilder::new(app, "表示(&V)")
        .item(&item("search", "ログを検索(&F)", "Ctrl+F")?)
        .item(&item("latest", "最新の行へ移動(&E)", "Ctrl+End")?)
        .item(&item("warnings", "警告・エラー一覧(&W)", "Ctrl+Shift+W")?)
        .separator()
        .item(&item("zoom-in", "拡大(&I)", "Ctrl++")?)
        .item(&item("zoom-out", "縮小(&U)", "Ctrl+-")?)
        .item(&item("zoom-reset", "等倍に戻す(&Z)", "")?)
        .separator()
        .item(&item("ai-drawer", "AI アシストパネル(&A)", "")?)
        .item(&item("ai-subtitle", "AI ライブ字幕(&L)", "")?)
        .build()?;
    let settings = SubmenuBuilder::new(app, "設定(&S)")
        .item(&item("config", "コンフィグ(&C)…", "Ctrl+,")?)
        .item(&item("macro", "キーボードマクロ(&M)…", "")?)
        .item(&item("llm", "LLM 接続設定(&L)…", "")?)
        .separator()
        .item(&item("update", "アップデートを確認(&U)…", "")?)
        .item(&groups.build()?)
        .build()?;
    let debug_item = MenuItemBuilder::with_id("debug", "デバッグウィンドウ(&D)…").enabled(false).build(app)?;
    let debug = SubmenuBuilder::new(app, "デバッグ(&D)").item(&debug_item).build()?;
    let menu = MenuBuilder::new(app).items(&[&file, &view, &settings, &debug]).build()?;
    Ok((menu, debug_item))
}

pub fn run() {
    updater::cleanup_old_update_files();
    let args = StartupArgs::parse(std::env::args_os());
    tauri::Builder::default()
        .manage(UiState::default())
        .manage(ai::AiHub::default())
        .manage(updater::UpdaterState::default())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let ai_cfg = llm_config_file(&handle).ok()
                .and_then(|path| emuera_llm::load_config(&path).ok())
                .unwrap_or_default();
            let (temp_primary, temp_fallback) = ai::resolve_comfy_temp_dir(
                std::env::current_exe().ok().as_deref(),
                handle.path().app_data_dir().ok().as_deref(),
            );
            app.state::<ai::AiHub>().set_comfy_temp_dirs(temp_primary, temp_fallback);
            app.state::<ai::AiHub>().set_appearance_dir(
                handle.path().app_data_dir().ok().map(|dir| dir.join("comfy_appearance")),
            );
            app.manage(SessionHost::new_with_ai(args, ai_cfg.enabled, ai_cfg.comfyui.enabled));
            if let Some(window) = app.get_webview_window("main") {
                let (menu, debug_item) = build_menu(&handle)?;
                window.set_menu(menu)?;
                let ui = app.state::<UiState>();
                if let Ok(mut slot) = ui.debug_item.lock() {
                    *slot = Some(debug_item);
                }
                // Keep transparent/Mica disabled when using the native Win32 menu bar: muda paints
                // WM_UAHDRAWMENU/WM_UAHDRAWMENUITEM with GDI (alpha = 0), which DWM composites as
                // invisible on screen when DwmEnableBlurBehindWindow is active. UiState::mica stays
                // false so the frontend renders opaque chrome over a matching OS theme background.
                let bg = match window.theme().ok() {
                    Some(Theme::Light) => Color(243, 243, 243, 255),
                    _ => Color(32, 32, 32, 255),
                };
                let _ = window.set_background_color(Some(bg));
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            let _ = app.emit(MENU_EVENT, event.id().0.clone());
        })
        .register_asynchronous_uri_scheme_protocol("emuera", |ctx, request, responder| {
            let path = request.uri().path().to_owned();
            let raw_path = path.split('?').next().unwrap_or_default();
            if let Some(id) = raw_path.strip_prefix("/comfy/") {
                let valid = !id.is_empty()
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
                let asset = if valid {
                    ctx.app_handle().state::<ai::AiHub>().get_comfy_image(id)
                } else {
                    None
                };
                let (status, content_type, body) = match asset {
                    Some((bytes, mime)) => (200, mime, bytes),
                    None => (404, "text/plain".to_owned(), b"Not Found".to_vec()),
                };
                if let Ok(resp) = Response::builder()
                    .status(status)
                    .header("Content-Type", content_type)
                    .header("Cache-Control", "no-store")
                    .body(body)
                {
                    responder.respond(resp);
                }
                return;
            }
            ctx.app_handle().state::<SessionHost>().call_async(
                move |session| {
                    let now_ms = session.process_mut().map(|process| process.now_ms()).unwrap_or_default();
                    Ok(handle_emuera_asset_request(session, &path, now_ms))
                },
                move |asset| {
                    let (status, content_type, cache_control, body) = match asset {
                        Ok(asset) => (asset.status, asset.content_type, asset.cache_control, asset.body),
                        Err(error) => (503, "text/plain", "no-store", error.into_bytes()),
                    };
                    if let Ok(resp) = Response::builder()
                        .status(status)
                        .header("Content-Type", content_type)
                        .header("Cache-Control", cache_control)
                        .body(body)
                    {
                        responder.respond(resp);
                    }
                },
            );
        })
        .invoke_handler(tauri::generate_handler![
            minimize_window,
            pick_game_dir,
            get_session_state,
            load_game,
            submit_text_input,
            submit_primitive_input,
            submit_timeout,
            continue_run,
            goto_title,
            reboot_game,
            reload_erb,
            get_config,
            get_macros,
            get_plain_log,
            save_config,
            set_macro,
            output_log,
            get_debug_state,
            run_debug_command,
            load_watch_list,
            save_watch_list,
            update_host_input,
            get_recent_games,
            remove_recent_game,
            resolve_game_dir,
            get_ui_env,
            sync_menu,
            get_llm_config,
            save_llm_config,
            resolve_async_llm,
            cancel_async_llm,
            list_llm_models,
            llm_status,
            test_llm_connection,
            cancel_llm_request,
            get_llm_traces,
            explain_diagnostic,
            suggest_debug_watches,
            analyze_debug_trace,
            filter_choices,
            draft_key_macro,
            semantic_search_log,
            explain_term,
            translate_text,
            get_story_bookmarks,
            update_story_bookmark,
            test_comfyui_connection,
            list_comfyui_checkpoints,
            list_comfyui_models,
            suggest_comfyui_preset,
            generate_scene_prompt,
            get_scene_characters,
            save_character_appearance,
            danbooru_search,
            danbooru_translate_names,
            danbooru_pick,
            danbooru_forget,
            danbooru_dict_summary,
            danbooru_prefetch_start,
            danbooru_prefetch_cancel,
            draft_character_appearance,
            generate_comfyui_image,
            list_comfyui_images,
            clear_comfyui_images,
            save_comfyui_image,
            check_for_updates,
            apply_update,
            cancel_update,
            open_release_page,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Emuera");
}

#[cfg(test)]
mod tests {
    #[test]
    fn main_window_is_not_transparent_for_native_menu_visibility() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("valid tauri.conf.json");
        let main = conf["app"]["windows"]
            .as_array()
            .and_then(|windows| windows.iter().find(|w| w["label"] == "main"))
            .expect("main window config");
        assert_ne!(
            main.get("transparent").and_then(serde_json::Value::as_bool),
            Some(true),
            "transparent: true makes Win32/muda GDI menu bar text invisible on Windows 11"
        );
    }
}
