pub mod ai;
pub mod commands;
pub mod cpu_image;
pub mod diag_analysis;
pub mod diag_batch;
pub mod diag_report;
pub mod diag_patch;
pub mod editor_open;
pub mod erb_reload;
pub mod patch_apply;
pub mod sidecar;
pub mod recent;
pub mod session;
pub mod ui_error;
pub mod ui_state;
pub mod updater;

use commands::*;
use session::{StartupArgs, handle_emuera_asset_request};
use tauri::{
    AppHandle, Emitter, Manager, Theme, Wry,
    http::Response,
    menu::{Menu, MenuBuilder, MenuItem, MenuItemBuilder, Submenu, SubmenuBuilder},
    window::Color,
};

/// Event the frontend listens to; the payload is the menu item id (an `actions` key in app.mjs).
pub const MENU_EVENT: &str = "menu-action";

/// Languages currently offered in the native Settings → Language submenu.
pub const ENABLED_MENU_LANGS: &[UiLang] =
    &[UiLang::En, UiLang::Ja, UiLang::ZhCn, UiLang::ZhTw, UiLang::Ko];

/// Supported UI languages for the native menu and localization tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLang {
    Ja,
    En,
    ZhCn,
    ZhTw,
    Ko,
}

impl UiLang {
    pub const ALL: [Self; 5] = [Self::Ja, Self::En, Self::ZhCn, Self::ZhTw, Self::Ko];

    /// Parses a BCP-47 language tag (case-insensitive), defaulting to `Ja`.
    pub fn from_code(lang: &str) -> Self {
        let normalized = lang.trim().to_ascii_lowercase().replace('_', "-");
        let mut parts = normalized.split('-').filter(|s| !s.is_empty());
        match parts.next() {
            Some("en") => Self::En,
            Some("ko") => Self::Ko,
            Some("zh") => {
                let rest: Vec<&str> = parts.collect();
                if rest.contains(&"hans") {
                    Self::ZhCn
                } else if rest.contains(&"hant")
                    || rest.iter().any(|p| matches!(*p, "tw" | "hk" | "mo"))
                {
                    Self::ZhTw
                } else {
                    Self::ZhCn
                }
            }
            _ => Self::Ja,
        }
    }

    pub const fn menu_id(self) -> &'static str {
        match self {
            Self::Ja => "lang-ja",
            Self::En => "lang-en",
            Self::ZhCn => "lang-zh-cn",
            Self::ZhTw => "lang-zh-tw",
            Self::Ko => "lang-ko",
        }
    }

    pub const fn native_label(self) -> &'static str {
        match self {
            Self::Ja => "日本語",
            Self::En => "English",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::Ko => "한국어",
        }
    }

    pub const fn labels(self) -> &'static MenuLabels {
        match self {
            Self::Ja => &MENU_JA,
            Self::En => &MENU_EN,
            Self::ZhCn => &MENU_ZH_CN,
            Self::ZhTw => &MENU_ZH_TW,
            Self::Ko => &MENU_KO,
        }
    }
}

/// Complete localized strings for every native menu and submenu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuLabels {
    pub file: &'static str,
    pub open: &'static str,
    pub launcher: &'static str,
    pub title: &'static str,
    pub reload: &'static str,
    pub reboot: &'static str,
    pub savelog: &'static str,
    pub cliplog: &'static str,
    pub exit: &'static str,
    pub view: &'static str,
    pub search: &'static str,
    pub latest: &'static str,
    pub warnings: &'static str,
    pub zoom_in: &'static str,
    pub zoom_out: &'static str,
    pub zoom_reset: &'static str,
    pub ai_drawer: &'static str,
    pub ai_subtitle: &'static str,
    pub settings: &'static str,
    pub config: &'static str,
    pub macro_menu: &'static str,
    pub llm: &'static str,
    pub language: &'static str,
    pub update: &'static str,
    pub macro_group_menu: &'static str,
    pub macro_group_prefix: &'static str,
    pub debug: &'static str,
    pub debug_window: &'static str,
}

impl MenuLabels {
    pub const fn all_fields(&self) -> [&'static str; 28] {
        [
            self.file,
            self.open,
            self.launcher,
            self.title,
            self.reload,
            self.reboot,
            self.savelog,
            self.cliplog,
            self.exit,
            self.view,
            self.search,
            self.latest,
            self.warnings,
            self.zoom_in,
            self.zoom_out,
            self.zoom_reset,
            self.ai_drawer,
            self.ai_subtitle,
            self.settings,
            self.config,
            self.macro_menu,
            self.llm,
            self.language,
            self.update,
            self.macro_group_menu,
            self.macro_group_prefix,
            self.debug,
            self.debug_window,
        ]
    }
}

const MENU_JA: MenuLabels = MenuLabels {
    file: "ファイル(&F)",
    open: "ゲームを開く(&O)…",
    launcher: "最近遊んだゲーム(&L)",
    title: "タイトルへ戻る(&T)",
    reload: "ERB再読込(&R)",
    reboot: "再起動(&B)",
    savelog: "ログ保存(&S)",
    cliplog: "ログをクリップボードにコピー(&C)",
    exit: "終了(&X)",
    view: "表示(&V)",
    search: "ログを検索(&F)",
    latest: "最新の行へ移動(&E)",
    warnings: "警告・エラー一覧(&W)",
    zoom_in: "拡大(&I)",
    zoom_out: "縮小(&U)",
    zoom_reset: "等倍に戻す(&Z)",
    ai_drawer: "AI アシストパネル(&A)",
    ai_subtitle: "AI 画面翻訳・字幕(&L)",
    settings: "設定(&S)",
    config: "コンフィグ(&C)…",
    macro_menu: "キーボードマクロ(&M)…",
    llm: "LLM 接続設定(&L)…",
    language: "言語 / Language(&N)",
    update: "アップデートを確認(&U)…",
    macro_group_menu: "マクログループ(&G)",
    macro_group_prefix: "グループ",
    debug: "デバッグ(&D)",
    debug_window: "デバッグウィンドウ(&D)…",
};

const MENU_EN: MenuLabels = MenuLabels {
    file: "&File",
    open: "&Open game…",
    launcher: "Recently p&layed",
    title: "Return to &title",
    reload: "&Reload ERB",
    reboot: "Re&boot",
    savelog: "&Save log",
    cliplog: "&Copy log to clipboard",
    exit: "E&xit",
    view: "&View",
    search: "&Find in log",
    latest: "Go to the lat&est line",
    warnings: "&Warnings and errors",
    zoom_in: "Zoom &in",
    zoom_out: "Zoom o&ut",
    zoom_reset: "Reset &zoom",
    ai_drawer: "&AI assist panel",
    ai_subtitle: "AI screen trans&lation / subtitles",
    settings: "&Settings",
    config: "&Configuration…",
    macro_menu: "Keyboard &macros…",
    llm: "&LLM connection…",
    language: "Language / 言語(&N)",
    update: "Check for &updates…",
    macro_group_menu: "Macro &group",
    macro_group_prefix: "Group",
    debug: "&Debug",
    debug_window: "&Debug window…",
};

const MENU_ZH_CN: MenuLabels = MenuLabels {
    file: "文件(&F)",
    open: "打开游戏(&O)…",
    launcher: "最近游玩的游戏(&L)",
    title: "返回标题画面(&T)",
    reload: "重新加载 ERB(&R)",
    reboot: "重启游戏(&B)",
    savelog: "保存日志(&S)",
    cliplog: "将日志复制到剪贴板(&C)",
    exit: "退出(&X)",
    view: "视图(&V)",
    search: "搜索日志(&F)",
    latest: "跳转到最新行(&E)",
    warnings: "警告与错误列表(&W)",
    zoom_in: "放大(&I)",
    zoom_out: "缩小(&U)",
    zoom_reset: "重置缩放(&Z)",
    ai_drawer: "AI 辅助面板(&A)",
    ai_subtitle: "AI 画面翻译・字幕(&L)",
    settings: "设置(&S)",
    config: "配置(&C)…",
    macro_menu: "键盘宏(&M)…",
    llm: "LLM 连接设置(&L)…",
    language: "语言 / Language(&N)",
    update: "检查更新(&U)…",
    macro_group_menu: "宏组(&G)",
    macro_group_prefix: "分组",
    debug: "调试(&D)",
    debug_window: "调试窗口(&D)…",
};

const MENU_ZH_TW: MenuLabels = MenuLabels {
    file: "檔案(&F)",
    open: "開啟遊戲(&O)…",
    launcher: "最近遊玩的遊戲(&L)",
    title: "返回標題畫面(&T)",
    reload: "重新載入 ERB(&R)",
    reboot: "重新啟動(&B)",
    savelog: "儲存紀錄(&S)",
    cliplog: "將紀錄複製到剪貼簿(&C)",
    exit: "結束(&X)",
    view: "檢視(&V)",
    search: "搜尋紀錄(&F)",
    latest: "移至最新行(&E)",
    warnings: "警告與錯誤列表(&W)",
    zoom_in: "放大(&I)",
    zoom_out: "縮小(&U)",
    zoom_reset: "重設縮放(&Z)",
    ai_drawer: "AI 輔助面板(&A)",
    ai_subtitle: "AI 畫面翻譯・字幕(&L)",
    settings: "設定(&S)",
    config: "組態設定(&C)…",
    macro_menu: "鍵盤巨集(&M)…",
    llm: "LLM 連線設定(&L)…",
    language: "語言 / Language(&N)",
    update: "檢查更新(&U)…",
    macro_group_menu: "巨集群組(&G)",
    macro_group_prefix: "群組",
    debug: "除錯(&D)",
    debug_window: "除錯視窗(&D)…",
};

const MENU_KO: MenuLabels = MenuLabels {
    file: "파일(&F)",
    open: "게임 열기(&O)…",
    launcher: "최근 플레이한 게임(&L)",
    title: "타이틀로 돌아가기(&T)",
    reload: "ERB 다시 불러오기(&R)",
    reboot: "재시작(&B)",
    savelog: "로그 저장(&S)",
    cliplog: "로그를 클립보드에 복사(&C)",
    exit: "종료(&X)",
    view: "보기(&V)",
    search: "로그 검색(&F)",
    latest: "최신 줄로 이동(&E)",
    warnings: "경고 및 오류 목록(&W)",
    zoom_in: "확대(&I)",
    zoom_out: "축소(&U)",
    zoom_reset: "원래 크기로(&Z)",
    ai_drawer: "AI 어시스트 패널(&A)",
    ai_subtitle: "AI 화면 번역・자막(&L)",
    settings: "설정(&S)",
    config: "환경 설정(&C)…",
    macro_menu: "키보드 매크로(&M)…",
    llm: "LLM 연결 설정(&L)…",
    language: "언어 / Language(&N)",
    update: "업데이트 확인(&U)…",
    macro_group_menu: "매크로 그룹(&G)",
    macro_group_prefix: "그룹",
    debug: "디버그(&D)",
    debug_window: "디버그 창(&D)…",
};

/// Menu label with a right-aligned shortcut hint. Shortcuts are handled by the frontend
/// (so INPUTMOUSEKEY can still receive every key), so they are not registered natively.
fn label(text: &str, shortcut: &str) -> String {
    if shortcut.is_empty() { text.to_owned() } else { format!("{text}\t{shortcut}") }
}

/// Builds the Settings → Language submenu from the provided list of `UiLang` variants.
pub fn build_language_submenu(
    app: &AppHandle,
    title: &str,
    langs: &[UiLang],
) -> tauri::Result<Submenu<Wry>> {
    let mut builder = SubmenuBuilder::new(app, title);
    for lang in langs {
        let item = MenuItemBuilder::with_id(lang.menu_id(), lang.native_label()).build(app)?;
        builder = builder.item(&item);
    }
    builder.build()
}

/// Builds the native menu. `lang` is the interface language chosen in the frontend (`"ja"` / `"en"` /
/// `"zh-CN"` / `"zh-TW"` / `"ko"`); the frontend sends it with `set_menu_language`, which rebuilds the menu.
pub fn build_menu(app: &AppHandle, lang: &str) -> tauri::Result<(Menu<Wry>, MenuItem<Wry>)> {
    let m = UiLang::from_code(lang).labels();
    let item = |id: &str, text: &str, shortcut: &str| MenuItemBuilder::with_id(id, label(text, shortcut)).build(app);
    let file = SubmenuBuilder::new(app, m.file)
        .item(&item("open", m.open, "Ctrl+O")?)
        .item(&item("launcher", m.launcher, "")?)
        .separator()
        .item(&item("title", m.title, "Ctrl+T")?)
        .item(&item("reload", m.reload, "Ctrl+R")?)
        .item(&item("reboot", m.reboot, "Ctrl+Shift+R")?)
        .separator()
        .item(&item("savelog", m.savelog, "Ctrl+S")?)
        .item(&item("cliplog", m.cliplog, "")?)
        .separator()
        .close_window_with_text(m.exit)
        .build()?;
    let mut groups = SubmenuBuilder::new(app, m.macro_group_menu);
    for g in 0..10 {
        let text = format!("{} {g}", m.macro_group_prefix);
        groups = groups.item(&item(&format!("macro-group-{g}"), &text, &format!("Ctrl+{g}"))?);
    }
    let view = SubmenuBuilder::new(app, m.view)
        .item(&item("search", m.search, "Ctrl+F")?)
        .item(&item("latest", m.latest, "Ctrl+End")?)
        .item(&item("warnings", m.warnings, "Ctrl+Shift+W")?)
        .separator()
        .item(&item("zoom-in", m.zoom_in, "Ctrl++")?)
        .item(&item("zoom-out", m.zoom_out, "Ctrl+-")?)
        .item(&item("zoom-reset", m.zoom_reset, "")?)
        .separator()
        .item(&item("ai-drawer", m.ai_drawer, "")?)
        .item(&item("ai-subtitle", m.ai_subtitle, "Ctrl+L")?)
        .build()?;
    // The language names are written in their own language, so every user can recognize theirs.
    let language = build_language_submenu(app, m.language, ENABLED_MENU_LANGS)?;
    let settings = SubmenuBuilder::new(app, m.settings)
        .item(&item("config", m.config, "Ctrl+,")?)
        .item(&item("macro", m.macro_menu, "")?)
        .item(&item("llm", m.llm, "")?)
        .item(&language)
        .separator()
        .item(&item("update", m.update, "")?)
        .item(&groups.build()?)
        .build()?;
    let debug_item = MenuItemBuilder::with_id("debug", m.debug_window).enabled(false).build(app)?;
    let debug = SubmenuBuilder::new(app, m.debug).item(&debug_item).build()?;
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
        .manage(ui_state::UiStateStore::default())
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
            let image_ready = {
                let hub = app.state::<ai::AiHub>();
                hub.cpu_image.set_root(handle.path().app_data_dir().ok().map(|dir| dir.join("cpu_image")));
                hub.cpu_image.image_ready(&ai_cfg.comfyui)
            };
            app.manage(SessionHost::new_with_ai_and_data_dir(
                args,
                ai_cfg.enabled,
                image_ready,
                handle.path().app_data_dir().ok(),
            ));
            if let Some(window) = app.get_webview_window("main") {
                let (menu, debug_item) = build_menu(&handle, "ja")?;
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
                // v0.1.8 E: restore the saved window geometry (clamped to the connected monitors).
                // The window starts hidden ("visible": false) so it never flashes at the default spot.
                if let Ok(dir) = handle.path().app_data_dir() {
                    ui_state::restore_main_window(&window, &app.state::<ui_state::UiStateStore>(), dir);
                } else {
                    let _ = window.show();
                    app.state::<ui_state::UiStateStore>().start_tracking();
                }
            }
            Ok(())
        })
        .on_window_event(ui_state::on_window_event)
        .on_menu_event(|app, event| {
            let _ = app.emit(MENU_EVENT, event.id().0.clone());
        })
        .register_asynchronous_uri_scheme_protocol("emuera", |ctx, request, responder| {
            let path = request
                .uri()
                .path_and_query()
                .map_or_else(|| request.uri().path().to_owned(), |pq| pq.as_str().to_owned());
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
            pick_editor_executable,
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
            export_diagnostic_report,
            get_debug_state,
            run_debug_command,
            load_watch_list,
            save_watch_list,
            update_host_input,
            get_recent_games,
            remove_recent_game,
            resolve_game_dir,
            get_bundled_demo_path,
            get_ui_env,
            sync_menu,
            set_menu_language,
            get_llm_config,
            save_llm_config,
            resolve_async_llm,
            cancel_async_llm,
            list_llm_models,
            llm_status,
            test_llm_connection,
            cancel_llm_request,
            get_llm_traces,
            get_llm_circuit_status,
            reset_llm_circuit,
            take_llm_warnings,
            get_llm_warning_summary,
            summarize_warnings,
            analyze_diagnostic,
            explain_diagnostic,
            patch_apply::preview_diagnostic_patch,
            patch_apply::apply_diagnostic_patch,
            patch_apply::undo_diagnostic_patch,
            patch_apply::list_patch_history,
            diag_batch::analyze_diagnostics_batch,
            editor_open::get_editor_settings,
            editor_open::save_editor_settings,
            editor_open::open_source_location,
            suggest_debug_watches,
            analyze_debug_trace,
            filter_choices,
            draft_key_macro,
            semantic_search_log,
            explain_term,
            ask_scene_question,
            get_translation_glossary,
            save_translation_glossary,
            translate_text,
            get_story_bookmarks,
            save_story_bookmark,
            restore_story_bookmark,
            update_story_bookmark,
            test_comfyui_connection,
            list_comfyui_checkpoints,
            list_comfyui_models,
            suggest_comfyui_preset,
            generate_scene_prompt,
            get_scene_characters,
            save_scene_log,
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
            cpu_image_status,
            cpu_image_install,
            cpu_image_cancel_install,
            cpu_image_remove,
            list_comfyui_images,
            clear_comfyui_images,
            open_comfyui_temp_dir,
            save_comfyui_image,
            check_for_updates,
            apply_update,
            cancel_update,
            open_release_page,
            ui_state::get_ui_state,
            ui_state::save_ui_state,
        ])
        .build(tauri::generate_context!())
        .expect("failed to run Emuera")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<ai::AiHub>().cpu_image.shutdown();
            }
        });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use super::{ENABLED_MENU_LANGS, UiLang};

    #[test]
    fn ui_lang_from_code_parses_all_variants_and_defaults_to_ja() {
        assert_eq!(UiLang::from_code("ja"), UiLang::Ja);
        assert_eq!(UiLang::from_code("JA-jp"), UiLang::Ja);
        assert_eq!(UiLang::from_code("en"), UiLang::En);
        assert_eq!(UiLang::from_code("en-US"), UiLang::En);
        assert_eq!(UiLang::from_code("zh-CN"), UiLang::ZhCn);
        assert_eq!(UiLang::from_code("zh-hans"), UiLang::ZhCn);
        assert_eq!(UiLang::from_code("zh-SG"), UiLang::ZhCn);
        assert_eq!(UiLang::from_code("zh"), UiLang::ZhCn);
        assert_eq!(UiLang::from_code("zh-TW"), UiLang::ZhTw);
        assert_eq!(UiLang::from_code("zh-Hant"), UiLang::ZhTw);
        assert_eq!(UiLang::from_code("zh-HK"), UiLang::ZhTw);
        assert_eq!(UiLang::from_code("zh_MO"), UiLang::ZhTw);
        assert_eq!(UiLang::from_code("ko"), UiLang::Ko);
        assert_eq!(UiLang::from_code("ko-KR"), UiLang::Ko);
        assert_eq!(UiLang::from_code("fr-FR"), UiLang::Ja);
        assert_eq!(UiLang::from_code(""), UiLang::Ja);
    }

    #[test]
    fn all_five_ui_langs_have_complete_and_distinct_menu_labels() {
        let mut menu_ids = HashSet::new();
        let mut native_labels = HashSet::new();
        let mut label_tables = Vec::new();
        let mut top_level_titles = HashSet::new();

        for lang in UiLang::ALL {
            assert!(menu_ids.insert(lang.menu_id()), "duplicate menu_id for {lang:?}");
            assert!(lang.menu_id().starts_with("lang-"));
            let native = lang.native_label();
            assert!(!native.trim().is_empty());
            assert!(native_labels.insert(native), "duplicate native_label for {lang:?}");

            let labels = lang.labels();
            for (idx, field) in labels.all_fields().into_iter().enumerate() {
                assert!(!field.trim().is_empty(), "empty field #{idx} for {lang:?}");
            }
            assert!(!label_tables.contains(labels), "duplicate MenuLabels table for {lang:?}");
            label_tables.push(*labels);
            assert!(
                top_level_titles.insert((labels.file, labels.view, labels.settings, labels.debug)),
                "duplicate top-level menu tuple for {lang:?}"
            );
        }

        assert_eq!(menu_ids.len(), 5);
        assert_eq!(native_labels.len(), 5);
        assert_eq!(
            ENABLED_MENU_LANGS,
            &[UiLang::En, UiLang::Ja, UiLang::ZhCn, UiLang::ZhTw, UiLang::Ko]
        );
    }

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
