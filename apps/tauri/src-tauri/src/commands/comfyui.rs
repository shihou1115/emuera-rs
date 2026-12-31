use std::sync::mpsc;
use crate::ai::*;
use emuera_llm::{
    ComfyConnectionTestResult, ComfyGenerateRequest, ComfyLoaderMode, ComfyModelCatalog,
    ComfyPresetSuggestion, ComfyUiClient, ComfyUiConfig,
    LlmConfig, compose_prompts, suggest_comfy_preset,
    APPEARANCE_DRAFT_INSTRUCTION,
    clean_appearance_tags, ensure_appearance, resolve_prompt_style,
    scene_prompt_instruction,
};
use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;

use crate::session::*;
use super::*;

#[tauri::command(rename_all = "snake_case")]
pub async fn list_comfyui_checkpoints(
    app: AppHandle, hub: State<'_, AiHub>, config: ComfyUiConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<Vec<String>>> {
    list_comfyui_checkpoints_with_config(
        &hub,
        &llm_config_file(&app)?,
        config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn list_comfyui_checkpoints_with_config(
    hub: &AiHub,
    saved_path: &std::path::Path,
    config: ComfyUiConfig,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<Vec<String>>> {
    let config = comfy_connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize_comfyui(
        &config,
        ("list_comfyui_checkpoints", "", 0),
        approval,
        "ComfyUI のチェックポイント一覧を取得します。",
        "",
    ) {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = ComfyUiClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    match client.list_checkpoints().await {
        Ok(checkpoints) => Ok(AiCallOutcome::success(0, checkpoints)),
        Err(error) => Ok(AiCallOutcome::empty(0)
            .fail(crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_comfyui_models(
    app: AppHandle, hub: State<'_, AiHub>, config: ComfyUiConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ComfyModelCatalog>> {
    list_comfyui_models_with_config(
        &hub,
        &llm_config_file(&app)?,
        config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn list_comfyui_models_with_config(
    hub: &AiHub,
    saved_path: &std::path::Path,
    config: ComfyUiConfig,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ComfyModelCatalog>> {
    let config = comfy_connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize_comfyui(
        &config,
        ("list_comfyui_models", "", 0),
        approval,
        "ComfyUI のモデル・CLIP・VAE・サンプラー一覧を取得します。",
        "",
    ) {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = ComfyUiClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    match client.list_models().await {
        Ok(catalog) => Ok(AiCallOutcome::success(0, catalog)),
        Err(error) => Ok(AiCallOutcome::empty(0)
            .fail(crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn suggest_comfyui_preset(
    loader_mode: ComfyLoaderMode,
    model_name: String,
    catalog: ComfyModelCatalog,
) -> ComfyPresetSuggestion {
    suggest_comfy_preset(loader_mode, &model_name, &catalog)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_comfyui_connection(
    app: AppHandle, hub: State<'_, AiHub>, config: ComfyUiConfig,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ComfyConnectionTestResult>> {
    test_comfyui_connection_with_config(
        &hub,
        &llm_config_file(&app)?,
        config,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn test_comfyui_connection_with_config(
    hub: &AiHub,
    saved_path: &std::path::Path,
    config: ComfyUiConfig,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ComfyConnectionTestResult>> {
    let config = comfy_connection_config(saved_path, config)?;
    if let Err(outcome) = hub.authorize_comfyui(
        &config,
        ("test_comfyui_connection", "", 0),
        approval,
        "ComfyUI サーバーの稼働状態とチェックポイント一覧を取得します。",
        "",
    ) {
        return Ok(outcome.into_outcome(0));
    }
    let api_key = config.api_key.clone();
    let client = ComfyUiClient::new(config)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &[api_key.as_str()]))?
        .with_remote_confirmation();
    Ok(AiCallOutcome::success(0, client.test_connection().await))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn generate_scene_prompt(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    instruction: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ScenePromptResult>> {
    generate_scene_prompt_with_config(
        &host,
        &hub,
        get_llm_config(app),
        request_id,
        instruction,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn generate_scene_prompt_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    instruction: Option<String>,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ScenePromptResult>> {
    generate_scene_prompt_inner(host, hub, config, request_id, instruction, approval, None).await
}

/// `bundled` is only ever `Some` inside [`generate_comfyui_image_with_config`], after the user
/// confirmed the combined auto-prompt + ComfyUI run.
pub(super) async fn generate_scene_prompt_inner(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    instruction: Option<String>,
    approval: RemoteApproval<'_>,
    bundled: Option<BundledAutoApproval>,
) -> SessionResult<AiCallOutcome<ScenePromptResult>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(28, 3000))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("ゲームが読み込まれていません。")).await;
    }
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let style = resolve_prompt_style(&config.comfyui);
    let variant = variant_folder_name(snapshot.game_dir.as_deref(), &snapshot.title);
    let book = hub.appearance_book(&variant);
    let danbooru = hub.danbooru_dict();
    // Only characters known to be in the scene; `other` is filler that would invite wrong people.
    let scene: Vec<_> = snapshot.characters.iter().filter(|c| c.role != "other").collect();
    // Saved tags first, then the Danbooru dictionary, then the game's own CSTR tags.
    let appearance_of = |c: &CharaBriefSnapshot| {
        book.get(&c.name)
            .map(str::to_owned)
            .or_else(|| danbooru.appearance_for(&variant, &c.name).map(|a| a.prompt_tags()))
            .unwrap_or_else(|| clean_appearance_tags(&c.image_tags))
    };
    let chars: Vec<_> = scene
        .iter()
        .map(|c| json!({
            "name": c.name,
            "callname": c.callname,
            "role": c.role,
            "appearance": appearance_of(c),
            "traits": c.talents.iter().take(30).collect::<Vec<_>>(),
        }))
        .collect();
    let main_appearance = scene.iter().find(|c| c.role == "target").map(|c| appearance_of(c)).unwrap_or_default();
    let context = json!({
        "title": snapshot.title,
        "hint": instruction.as_deref().unwrap_or("").trim(),
        "prompt_style": style.as_str(),
        "characters": chars,
        "outfit_hint": snapshot.outfit_hint,
        "plain_tail": if snapshot.scene_tail.is_empty() { &snapshot.plain_tail } else { &snapshot.scene_tail },
    })
    .to_string();
    let string = json!({"type": "string"});
    let schema = object_schema(&[
        ("prompt", string.clone()),
        ("negative", string.clone()),
        ("summary_ja", string),
    ]);
    sync_player_names(host, hub).await;
    let outcome = hub
        .structured_with_bundled_approval(
            &phase_two_request!(
                config,
                request_id,
                "generate_scene_prompt",
                snapshot,
                approval,
                context,
                path,
                High,
                false
            ),
            &scene_prompt_instruction(style),
            schema,
            || None,
            bundled,
        )
        .await;

    let comfy_cfg = config.comfyui.clone();
    let mapped = outcome.map(|data| {
        let raw_prompt = ensure_appearance(data["prompt"].as_str().unwrap_or_default(), style, &main_appearance);
        let llm_negative = data["negative"].as_str().unwrap_or_default().trim().to_owned();
        let summary_ja = data["summary_ja"].as_str().unwrap_or_default().trim().to_owned();
        let model = data["model"].as_str().unwrap_or_default().to_owned();
        let elapsed_ms = data["elapsed_ms"].as_u64().unwrap_or_default();

        let (prompt, base_neg) = compose_prompts(
            &comfy_cfg,
            &ComfyGenerateRequest { prompt: raw_prompt, ..Default::default() },
        );
        let negative = match (base_neg.is_empty(), llm_negative.is_empty()) {
            (true, true) => String::new(),
            (false, true) => base_neg,
            (true, false) => llm_negative,
            (false, false) => {
                if base_neg.to_ascii_lowercase().contains(&llm_negative.to_ascii_lowercase()) {
                    base_neg
                } else {
                    format!("{base_neg}, {llm_negative}")
                }
            }
        };
        ScenePromptResult { prompt, negative, summary_ja, model, elapsed_ms, prompt_style: style.as_str().into() }
    });
    reconcile_ai_outcome(host, mapped).await
}

/// Characters in the current scene (MASTER excluded) with their game and saved appearance tags.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_scene_characters(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
) -> SessionResult<SceneCharactersResult> {
    scene_characters_with_config(&host, &hub, &get_llm_config(app).await?.comfyui)
}

pub fn scene_characters_with_config(
    host: &SessionHost, hub: &AiHub, comfy: &ComfyUiConfig,
) -> SessionResult<SceneCharactersResult> {
    let snapshot = host.call(|session| Ok(session.snapshot_player_context(0, 0)))?;
    let variant = variant_folder_name(snapshot.game_dir.as_deref(), &snapshot.title);
    let book = hub.appearance_book(&variant);
    let danbooru = hub.danbooru_dict();
    let style = resolve_prompt_style(comfy);
    let characters = snapshot.characters.iter()
        .filter(|c| !matches!(c.role.as_str(), "player" | "other") && !c.name.is_empty())
        .map(|c| SceneCharacterAppearance {
            name: c.name.clone(),
            callname: c.callname.clone(),
            role: c.role.clone(),
            game_tags: clean_appearance_tags(&c.image_tags),
            user_tags: book.get(&c.name).unwrap_or_default().to_owned(),
            danbooru_tag: danbooru.mapping(&variant, &c.name).map(str::to_owned),
            danbooru_tags: danbooru.appearance_for(&variant, &c.name).map(|a| a.prompt_tags()).unwrap_or_default(),
        })
        .collect();
    Ok(SceneCharactersResult {
        variant, prompt_style: style.as_str().into(), prompt_style_label: style.label_ja().into(), characters,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_character_appearance(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>, name: String, tags: String,
) -> SessionResult<String> {
    save_character_appearance_with(&host, &hub, &name, &tags)
}

pub fn save_character_appearance_with(host: &SessionHost, hub: &AiHub, name: &str, tags: &str) -> SessionResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("キャラクター名が空です。".into());
    }
    let (_, game_dir, title) = host.call(|session| Ok(session.variant_context()))?;
    hub.save_appearance(&variant_folder_name(game_dir.as_deref(), &title), name, tags)
}

/// Asks the LLM for one character's appearance tags (not saved; the player edits and saves).
#[tauri::command(rename_all = "snake_case")]
pub async fn draft_character_appearance(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String, name: String,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<AppearanceDraft>> {
    draft_character_appearance_with_config(
        &host,
        &hub,
        get_llm_config(app),
        request_id,
        name,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn draft_character_appearance_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    name: String,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<AppearanceDraft>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(0, 0))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("ゲームが読み込まれていません。")).await;
    }
    let Some(chara) = snapshot.characters.iter().find(|c| c.name == name.trim()) else {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("そのキャラクターは現在の場面にいません。")).await;
    };
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({
        "title": snapshot.title,
        "name": chara.name,
        "callname": chara.callname,
        "traits": chara.talents.iter().take(40).collect::<Vec<_>>(),
    })
    .to_string();
    let string = json!({"type": "string"});
    let schema = object_schema(&[("tags", string.clone()), ("note_ja", string)]);
    sync_player_names(host, hub).await;
    let outcome = hub
        .structured(
            &phase_two_request!(
                config,
                request_id,
                "draft_character_appearance",
                snapshot,
                approval,
                context,
                path,
                High,
                false
            ),
            APPEARANCE_DRAFT_INSTRUCTION,
            schema,
            || None,
        )
        .await;
    let mapped = outcome.map(|data| AppearanceDraft {
        tags: clean_appearance_tags(data["tags"].as_str().unwrap_or_default()),
        note_ja: data["note_ja"].as_str().unwrap_or_default().trim().to_owned(),
        model: data["model"].as_str().unwrap_or_default().to_owned(),
    });
    reconcile_ai_outcome(host, mapped).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn generate_comfyui_image(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
    request_id: String, prompt: Option<String>, negative: Option<String>,
    width: Option<u32>, height: Option<u32>, seed: Option<i64>,
    auto_prompt: Option<bool>, instruction: Option<String>, quality: Option<emuera_llm::CpuImageQuality>,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ComfyImageResult>> {
    let config = get_llm_config(app.clone()).await;
    generate_comfyui_image_with_config(
        &host,
        &hub,
        async { config },
        request_id,
        ComfyGenerateRequest {
            prompt: prompt.unwrap_or_default(),
            negative,
            width,
            height,
            seed,
            quality,
            ..Default::default()
        },
        auto_prompt.unwrap_or(false),
        instruction,
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
        move |event| { let _ = app.emit("comfyui-progress", event); },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn generate_comfyui_image_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    mut req: ComfyGenerateRequest,
    auto_prompt: bool,
    instruction: Option<String>,
    approval: RemoteApproval<'_>,
    emit: impl Fn(ComfyProgressEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<ComfyImageResult>> {
    let (epoch, game_dir, title) = host.call_await(|session| Ok(session.variant_context())).await?;
    let variant = variant_folder_name(game_dir.as_deref(), &title);
    let config = config.await?;
    let mut summary_ja = None;
    let mut bundled = None;

    if auto_prompt && req.prompt.trim().is_empty() {
        match hub.authorize_auto_comfyui(
            &config,
            &config.comfyui,
            &request_id,
            epoch,
            instruction.as_deref(),
            &req,
            approval,
        ) {
            Ok(proof) => bundled = proof,
            Err(decision) => return reconcile_ai_outcome(host, decision.into_outcome(epoch)).await,
        }
        emit(ComfyProgressEvent {
            request_id: request_id.clone(),
            stage: "prompting".into(),
            message: "場面ログから画像プロンプトを生成中…".into(),
            epoch,
            step: None,
            max_steps: None,
        });
        let cfg_clone = config.clone();
        let drafted = generate_scene_prompt_inner(
            host,
            hub,
            async { Ok(cfg_clone) },
            request_id.clone(),
            instruction,
            approval,
            bundled,
        )
        .await?;
        let Some(prompt_data) = drafted.data else {
            return Ok(AiCallOutcome {
                ok: drafted.ok,
                data: None,
                needs_confirmation: drafted.needs_confirmation,
                blocked_remote: drafted.blocked_remote,
                cancelled: drafted.cancelled,
                fallback_used: drafted.fallback_used,
                epoch: drafted.epoch,
                error: drafted.error,
                warnings: drafted.warnings,
                error_detail: drafted.error_detail,
                circuit_paused: drafted.circuit_paused,
            });
        };
        req.prompt = prompt_data.prompt;
        if req.negative.as_deref().map(str::trim).unwrap_or("").is_empty() && !prompt_data.negative.is_empty() {
            req.negative = Some(prompt_data.negative);
        }
        if !prompt_data.summary_ja.is_empty() {
            summary_ja = Some(prompt_data.summary_ja);
        }
    }

    if req.prompt.trim().is_empty() {
        return reconcile_ai_outcome(
            host,
            AiCallOutcome::empty(epoch).fail("画像生成プロンプトが空です。プロンプトを入力するか「プロンプト作成」を使用してください。"),
        ).await;
    }

    let outcome = hub
        .generate_comfyui_panel(
            &config.comfyui,
            &request_id,
            epoch,
            &variant,
            approval,
            bundled,
            req,
            summary_ja,
            |progress| {
                emit(ComfyProgressEvent {
                    request_id: request_id.clone(),
                    stage: progress.stage,
                    message: progress.message,
                    epoch,
                    step: progress.step,
                    max_steps: progress.max_steps,
                });
            },
        )
        .await;
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_comfyui_images(hub: State<'_, AiHub>) -> SessionResult<Vec<ComfyImageResult>> {
    Ok(hub.list_comfy_images())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clear_comfyui_images(hub: State<'_, AiHub>) -> SessionResult<()> {
    hub.clear_comfy_images();
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_comfyui_temp_dir(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>,
) -> SessionResult<String> {
    let mut launcher = crate::editor_open::SystemLauncher;
    open_comfyui_temp_dir_with(&host, &hub, &mut launcher)
}

pub fn open_comfyui_temp_dir_with(
    host: &SessionHost, hub: &AiHub, launcher: &mut dyn crate::editor_open::Launcher,
) -> SessionResult<String> {
    let (loaded, game_dir, title) = host.call(|session| {
        let (_, dir, title) = session.variant_context();
        Ok((session.is_loaded(), dir, title))
    })?;
    let variant = loaded.then(|| variant_folder_name(game_dir.as_deref(), &title));
    let dir = hub
        .resolve_active_comfy_temp_dir(variant.as_deref())
        .ok_or_else(|| "一時画像保存フォルダの作成または特定に失敗しました。".to_owned())?;
    let program = crate::editor_open::os_default_program()
        .ok_or_else(|| "フォルダを開くための OS 既定アプリが見つかりません。".to_owned())?;
    let dir_str = dir.to_string_lossy().into_owned();
    let cwd = dir.parent().unwrap_or(dir.as_path());
    launcher
        .launch(&program, std::slice::from_ref(&dir_str), cwd)
        .map_err(|e| format!("一時画像保存フォルダを開けませんでした: {e}"))?;
    Ok(dir_str)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_comfyui_image(app: AppHandle, hub: State<'_, AiHub>, image_id: String) -> SessionResult<Option<String>> {
    let Some((bytes, mime_type)) = hub.get_comfy_image(&image_id) else {
        return Err("指定された画像が見つかりません（履歴から削除済みの可能性があります）".into());
    };
    let ext = match mime_type.as_str() {
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        _ => "png",
    };
    let default_name = format!("{image_id}.{ext}");
    let (send, receive) = mpsc::sync_channel(1);
    app.dialog()
        .file()
        .set_file_name(&default_name)
        .add_filter("Image", &["png", "webp", "jpg", "jpeg", "gif"])
        .save_file(move |file| {
            let _ = send.send(file);
        });
    let chosen = tauri::async_runtime::spawn_blocking(move || receive.recv().ok().flatten())
        .await
        .map_err(|error| error.to_string())?;
    let Some(file_path) = chosen else {
        return Ok(None);
    };
    let path = file_path.into_path().map_err(|error| error.to_string())?;
    std::fs::write(&path, &bytes).map_err(|error| format!("画像の保存に失敗しました: {error}"))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}
