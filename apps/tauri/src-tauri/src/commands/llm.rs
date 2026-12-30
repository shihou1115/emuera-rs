use std::{path::PathBuf, time::{SystemTime, UNIX_EPOCH}};
use emuera_core::ScriptPosition;
use crate::ai::*;
use crate::diag_analysis::DiagnosticAnalysis;
use crate::sidecar::{self, SlotBookmark, StoryBookmarks};
use emuera_llm::{
    ComfyUiConfig, ConnectionTestResult, LlmClient,
    LlmConfig, ModelInfo,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::session::*;
use super::*;

pub(crate) fn llm_config_file(app: &AppHandle) -> SessionResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map(|d| d.join(emuera_llm::LLM_CONFIG_FILE_NAME))
        .map_err(|e| e.to_string())
}

/// Connection state shown in the status bar.
#[derive(Debug, Clone, Serialize)]
pub struct LlmStatus {
    /// `disabled` / `online` / `offline` / `model_missing` / `no_model` / `remote` (an external
    /// endpoint that is not contacted without the "always allow" policy).
    pub state: &'static str,
    pub endpoint: String,
    pub model: String,
    pub models_count: Option<usize>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn llm_status(app: AppHandle, warmup: Option<bool>) -> SessionResult<LlmStatus> {
    let config = get_llm_config(app.clone()).await?;
    let mut status = LlmStatus {
        state: "disabled", endpoint: config.normalized_base_url().unwrap_or_else(|_| config.base_url.clone()),
        model: config.model.trim().to_owned(), models_count: None, elapsed_ms: 0, error: None,
    };
    if !config.enabled {
        return Ok(status);
    }
    if !config.is_loopback() && config.remote_policy != emuera_llm::RemotePolicy::AllowRemote {
        status.state = "remote";
        return Ok(status);
    }
    // A short timeout: this only asks for the model list.
    let probe = LlmConfig { timeout_secs: config.timeout_secs.min(5), ..config.clone() };
    let started = std::time::Instant::now();
    let listed = match LlmClient::new(probe) {
        Ok(client) => client.with_remote_confirmation().list_models().await,
        Err(error) => Err(error),
    };
    status.elapsed_ms = started.elapsed().as_millis() as u64;
    match listed {
        Ok(models) => {
            status.models_count = Some(models.len());
            status.state = if status.model.is_empty() {
                "no_model"
            } else if models.iter().any(|m| m.id == status.model) {
                "online"
            } else {
                "model_missing"
            };
        }
        Err(error) => {
            status.state = "offline";
            status.error = Some(redact_prompt(&error.to_string(), &[config.api_key.as_str()]));
        }
    }
    if warmup.unwrap_or_default() && matches!(status.state, "online" | "model_missing") {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            app.state::<AiHub>().warmup(&config).await;
        });
    }
    Ok(status)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_config(app: AppHandle) -> SessionResult<LlmConfig> {
    let path = llm_config_file(&app)?;
    emuera_llm::load_config(&path).map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_llm_config(app: AppHandle, host: State<'_, SessionHost>, config: LlmConfig) -> SessionResult<LlmConfig> {
    let path = llm_config_file(&app)?;
    emuera_llm::save_config(&path, &config).map_err(|e| e.to_string())?;
    let enabled = config.enabled;
    let hub = app.try_state::<AiHub>();
    let comfy_enabled = hub.as_ref().map_or(config.comfyui.enabled, |hub| hub.cpu_image.image_ready(&config.comfyui));
    host.call_await(move |session| {
        session.set_llm_enabled(enabled);
        session.set_comfyui_enabled(comfy_enabled);
        Ok(())
    }).await?;
    if let Some(hub) = hub {
        hub.reset_circuit();
    }
    Ok(config)
}

pub(super) fn strictest_policy(a: emuera_llm::RemotePolicy, b: emuera_llm::RemotePolicy) -> emuera_llm::RemotePolicy {
    use emuera_llm::RemotePolicy::*;
    match (a, b) {
        (LocalOnly, _) | (_, LocalOnly) => LocalOnly,
        (ConfirmRemote, _) | (_, ConfirmRemote) => ConfirmRemote,
        _ => AllowRemote,
    }
}

pub(super) fn connection_config(path: &std::path::Path, mut draft: LlmConfig) -> SessionResult<LlmConfig> {
    let saved = emuera_llm::load_config(path).map_err(|error| error.to_string())?;
    draft.remote_policy = strictest_policy(saved.remote_policy, draft.remote_policy);
    Ok(draft)
}

pub(super) fn comfy_connection_config(path: &std::path::Path, mut draft: ComfyUiConfig) -> SessionResult<ComfyUiConfig> {
    let saved = emuera_llm::load_config(path).map_err(|error| error.to_string())?;
    draft.remote_policy = strictest_policy(saved.comfyui.remote_policy, draft.remote_policy);
    Ok(draft)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_llm_models(
    app: AppHandle, hub: State<'_, AiHub>, config: LlmConfig, profile: Option<String>,
    allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<Vec<ModelInfo>>> {
    list_llm_models_for_profile_with_config(&hub, &llm_config_file(&app)?, config, profile.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn list_llm_models_with_config(
    hub: &AiHub, saved_path: &std::path::Path, config: LlmConfig, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<Vec<ModelInfo>>> {
    list_llm_models_for_profile_with_config(hub, saved_path, config, None, approval).await
}

pub async fn list_llm_models_for_profile_with_config(
    hub: &AiHub, saved_path: &std::path::Path, config: LlmConfig, profile: Option<&str>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<Vec<ModelInfo>>> {
    let profile = profile.map(str::trim).filter(|s| !s.is_empty());
    let base = connection_config(saved_path, config)?;
    let resolved = base.resolve_profile(profile);
    let resolved_api_key = resolved.api_key.clone();
    let secrets = [base.api_key.as_str(), resolved_api_key.as_str()];
    let preview = match profile {
        Some(name) => format!("プロファイル「{}」のモデル一覧を取得します。", redact_prompt(name, &secrets)),
        None => "モデル一覧を取得します。".to_owned(),
    };
    if let Err(mut denied) = hub.authorize(&resolved, ("list_llm_models", profile.unwrap_or(""), 0), approval, &preview, "") {
        if let crate::ai::RemoteSendDenied::Confirmation(prompt) = &mut denied {
            prompt.endpoint = redact_prompt(&prompt.endpoint, &secrets);
        }
        return Ok(denied.into_outcome(0));
    }
    let client = LlmClient::new(resolved)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &secrets))?
        .with_remote_confirmation();
    match client.list_models().await {
        Ok(models) => Ok(AiCallOutcome::success(0, models)),
        Err(error) => Ok(AiCallOutcome::empty(0)
            .fail(crate::diag_report::redact_credentials(&error.to_string(), &secrets))),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_llm_connection(
    app: AppHandle, hub: State<'_, AiHub>, config: LlmConfig, prompt: Option<String>,
    profile: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<ConnectionTestResult>> {
    test_llm_connection_for_profile_with_config(&hub, &llm_config_file(&app)?, config, prompt, profile.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn test_llm_connection_with_config(
    hub: &AiHub, saved_path: &std::path::Path, config: LlmConfig, prompt: Option<String>,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ConnectionTestResult>> {
    test_llm_connection_for_profile_with_config(hub, saved_path, config, prompt, None, approval).await
}

pub async fn test_llm_connection_for_profile_with_config(
    hub: &AiHub, saved_path: &std::path::Path, config: LlmConfig, prompt: Option<String>,
    profile: Option<&str>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<ConnectionTestResult>> {
    let profile = profile.map(str::trim).filter(|s| !s.is_empty());
    let base = connection_config(saved_path, config)?;
    let mut resolved = base.resolve_profile(profile);
    let resolved_api_key = resolved.api_key.clone();
    let secrets = [base.api_key.as_str(), resolved_api_key.as_str()];
    let redact = |text: &str| emuera_llm::trim_to_token_budget(&redact_prompt(text, &secrets), 512);
    let system = redact(&resolved.system_prompt);
    let prompt = prompt.as_deref().map(str::trim).filter(|prompt| !prompt.is_empty()).map(redact);
    let head = match profile {
        Some(name) => format!("プロファイル「{}」のモデル一覧を取得し、接続をテストします。", redact_prompt(name, &secrets)),
        None => "モデル一覧を取得し、接続をテストします。".to_owned(),
    };
    let preview = format!("{head}\nSystem: {system}\nPrompt: {}",
        prompt.as_deref().unwrap_or("（既定のテストメッセージ）"));
    resolved.system_prompt = system;
    if let Err(mut denied) = hub.authorize(&resolved, ("test_llm_connection", profile.unwrap_or(""), 0), approval, &preview, "") {
        if let crate::ai::RemoteSendDenied::Confirmation(prompt) = &mut denied {
            prompt.endpoint = redact_prompt(&prompt.endpoint, &secrets);
        }
        return Ok(denied.into_outcome(0));
    }
    let client = LlmClient::new(resolved)
        .map_err(|error| crate::diag_report::redact_credentials(&error.to_string(), &secrets))?
        .with_remote_confirmation();
    let mut result = client.test_connection(prompt.as_deref()).await;
    if let Some(err) = result.error.take() {
        result.error = Some(crate::diag_report::redact_credentials(&err, &secrets));
    }
    Ok(AiCallOutcome::success(0, result))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn resolve_async_llm(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
    request_id: u64, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<StepBatch>> {
    let config = get_llm_config(app.clone()).await;
    resolve_async_llm_with_config(&host, &hub, config, request_id, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }, move |event| {
        let _ = app.emit("llm-async-chunk", event);
    }).await
}

pub async fn resolve_async_llm_with_config(
    host: &SessionHost, hub: &AiHub, config: SessionResult<LlmConfig>, request_id: u64,
    approval: RemoteApproval<'_>, emit: impl Fn(AsyncLlmChunkEvent) + Send + Sync + 'static,
) -> SessionResult<AiCallOutcome<StepBatch>> {
    let (epoch, request, game_dir, title) = host.call_await(move |session| {
        let (epoch, req) = session.snapshot_async_llm().filter(|(_, req)| req.request_id == request_id)
            .ok_or_else(|| "Async LLM request is no longer pending".to_owned())?;
        let (_, game_dir, title) = session.variant_context();
        Ok((epoch, req, game_dir, title))
    }).await?;
    let variant = variant_folder_name(game_dir.as_deref(), &title);
    let registry_id = script_request_id(request_id);
    let Some((cancel, _registration)) = hub.register(&registry_id) else {
        return Ok(AiCallOutcome::empty(epoch));
    };
    if !host.call_await(move |session| Ok(session.has_async_llm(epoch, request_id))).await? {
        return Ok(AiCallOutcome::empty(epoch));
    }
    let result = match config {
        Ok(config) => {
            let emit = std::sync::Arc::new(emit);
            hub.run_script_llm(&config, request, epoch, &variant, approval, &cancel, |delta_content| {
                let chunk = delta_content.clone();
                let emit = std::sync::Arc::clone(&emit);
                host.call_async(
                    move |session| Ok(session.push_async_llm_chunk(epoch, request_id, &chunk)),
                    move |result| {
                        if result == Ok(true) {
                            emit(AsyncLlmChunkEvent { request_id, delta_content, epoch });
                        }
                    },
                );
            }).await
        }
        Err(error) => ScriptLlmOutcome::Completed(emuera_runtime::AsyncLlmResponse::offline(request_id, error)),
    };
    let mut outcome = AiCallOutcome::empty(epoch);
    match result {
        ScriptLlmOutcome::Confirmation(prompt) => outcome.needs_confirmation = Some(prompt),
        ScriptLlmOutcome::Completed(response) => {
            outcome.blocked_remote = response.status == emuera_runtime::AsyncLlmStatus::RemoteBlocked;
            outcome.cancelled = response.status == emuera_runtime::AsyncLlmStatus::Cancelled;
            // The session queue applies the final response after all previously queued chunks.
            let (send, receive) = tokio::sync::oneshot::channel();
            host.call_async(move |session| Ok(session.apply_async_llm(epoch, response)), move |result| {
                let _ = send.send(result);
            });
            outcome.data = receive.await.map_err(|_| "Session worker stopped".to_owned())??;
            outcome.ok = outcome.data.is_some() && !outcome.blocked_remote && !outcome.cancelled;
        }
    }
    Ok(outcome)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_async_llm(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: u64, reason: Option<String>,
) -> SessionResult<StepBatch> {
    cancel_async_llm_with_host(&host, &hub, request_id, reason)
}

pub fn cancel_async_llm_with_host(
    host: &SessionHost, hub: &AiHub, request_id: u64, reason: Option<String>,
) -> SessionResult<StepBatch> {
    let batch = host.call(move |session| {
        use emuera_runtime::{AsyncLlmResponse, AsyncLlmStatus};
        let reason = reason.as_deref().unwrap_or("cancelled");
        let status = if reason.eq_ignore_ascii_case("declined") || reason.eq_ignore_ascii_case("blocked") {
            AsyncLlmStatus::RemoteBlocked
        } else {
            AsyncLlmStatus::Cancelled
        };
        let response = AsyncLlmResponse::err(request_id, status, reason.chars().take(512).collect::<String>());
        session.apply_async_llm(session.session_epoch(), response)
            .ok_or_else(|| "Async LLM request is no longer pending".into())
    });
    hub.cancel(&script_request_id(request_id));
    batch
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_llm_request(hub: State<'_, AiHub>, request_id: String) -> SessionResult<bool> {
    Ok(hub.cancel(&request_id))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_traces(hub: State<'_, AiHub>) -> SessionResult<Vec<LlmTraceEntry>> {
    Ok(hub.traces())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_circuit_status(hub: State<'_, AiHub>) -> SessionResult<LlmCircuitStatus> {
    Ok(hub.circuit_status())
}

/// Closes the consecutive-failure circuit breaker so background live subtitles resume.
#[tauri::command(rename_all = "snake_case")]
pub async fn reset_llm_circuit(hub: State<'_, AiHub>) -> SessionResult<LlmCircuitStatus> {
    Ok(hub.reset_circuit())
}

/// Takes the `.llm_mem.json` load/save/parse warnings raised by the game since the last call.
#[tauri::command(rename_all = "snake_case")]
pub async fn take_llm_warnings(host: State<'_, SessionHost>, hub: State<'_, AiHub>) -> SessionResult<Vec<crate::ui_error::UiMessage>> {
    take_llm_warnings_with_host(&host, &hub)
}

pub fn take_llm_warnings_with_host(host: &SessionHost, hub: &AiHub) -> SessionResult<Vec<crate::ui_error::UiMessage>> {
    let warnings = host.call(|session| Ok(session.process_mut().map(|process| process.take_llm_warnings()).unwrap_or_default()))?;
    let messages: Vec<_> = warnings.iter().map(crate::ui_error::runtime_warning_message).collect();
    hub.record_runtime_warnings(&messages);
    Ok(messages)
}

/// Grouped summary of LLM warnings: memory sidecar problems, trace warnings and trace errors.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_llm_warning_summary(host: State<'_, SessionHost>, hub: State<'_, AiHub>) -> SessionResult<WarningSummary> {
    take_llm_warnings_with_host(&host, &hub)?;
    Ok(hub.warning_summary())
}

/// Groups identical / repeated diagnostics supplied by the frontend.
#[tauri::command(rename_all = "snake_case")]
pub async fn summarize_warnings(items: Vec<crate::ui_error::WarningInput>) -> SessionResult<WarningSummary> {
    Ok(WarningSummary { total: items.len(), groups: crate::ui_error::group_warnings(&items) })
}

#[tauri::command(rename_all = "snake_case")]
pub fn analyze_diagnostic(
    host: State<'_, SessionHost>, level: String, message: String, position: Option<ScriptPosition>,
) -> SessionResult<DiagnosticAnalysis> {
    host.call(move |session| Ok(session.analyze_diagnostic(&level, &message, position.as_ref())))
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn explain_diagnostic(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    level: String, message: String, position: Option<ScriptPosition>, allow_remote: Option<bool>, confirm_token: Option<String>,
    ui_lang: Option<String>, related: Option<Vec<crate::diag_patch::RelatedDiagnostic>>,
) -> SessionResult<AiCallOutcome<DiagnosticExplanation>> {
    let (snapshot, context) = host.call_await(move |session| {
        Ok(diagnostic_context(session, &level, &message, position.as_ref(), related.as_deref().unwrap_or_default()))
    }).await?;
    let config = get_llm_config(app).await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    sync_player_names(&host, &hub).await;
    let outcome = hub.explain_diagnostic(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config: &config, id: &request_id, feature: "explain_diagnostic", epoch: snapshot.epoch,
        allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, ui_lang.as_deref()).await;
    let mut outcome = reconcile_ai_outcome(&host, outcome).await?;
    if let Some(data) = outcome.data.as_mut().filter(|data| !data.edits.is_empty()) {
        let edits = data.edits.clone();
        let (verified, diff) = host.call_await(move |session| {
            Ok(crate::diag_patch::verify_with_diff(&edits, |file| session.read_game_source_file(file)))
        }).await?;
        data.verified_edits = verified;
        data.unified_diff = diff;
    }
    Ok(outcome)
}

/// The `explain_diagnostic` context: the diagnostic, the offline analysis (function excerpt,
/// identifiers, …), the ±20 source lines when the analysis has no function excerpt, related
/// `#DIM`/`#DIMS`/function definitions, and up to [`crate::diag_patch::MAX_RELATED`] related
/// diagnostics with their source lines.
pub(super) fn diagnostic_context(
    session: &AppSession, level: &str, message: &str, position: Option<&ScriptPosition>,
    related: &[crate::diag_patch::RelatedDiagnostic],
) -> (DiagnosticContextSnapshot, String) {
    use crate::diag_patch::{DiagnosticPrompt, RelatedSource, compose_diagnostic_context, select_related};
    let mut snapshot = session.snapshot_diagnostic_context(position, 20);
    snapshot.related_definitions = session.collect_related_definitions(message, position, &snapshot.source_excerpt, 12);
    let analysis = session.analyze_diagnostic(level, message, position);
    let (kept, related_omitted) = select_related(message, position, related);
    let related: Vec<RelatedSource> = kept.into_iter().map(|item| {
        let line = session.snapshot_diagnostic_context(item.position.as_ref(), 0);
        RelatedSource {
            message: item.message.clone(),
            file: line.resolved_file.or_else(|| item.position.as_ref().map(|pos| pos.filename.to_string())),
            line: item.position.as_ref().and_then(|pos| usize::try_from(pos.line_no).ok()).filter(|line| *line > 0),
            source_line: line.source_excerpt,
        }
    }).collect();
    let context = compose_diagnostic_context(&DiagnosticPrompt {
        title: &snapshot.title, level, message, file: snapshot.resolved_file.as_deref().or(analysis.resolved_file.as_deref()), excerpt: &snapshot.source_excerpt,
        analysis: &analysis.format_for_llm(), has_function_excerpt: analysis.function.is_some(),
        related: &related, related_omitted, related_definitions: &snapshot.related_definitions,
    });
    (snapshot, context)
}

/// Outcome of a background request skipped because the circuit breaker is open.
pub fn circuit_paused_outcome<T>(epoch: u64, status: &LlmCircuitStatus) -> AiCallOutcome<T> {
    let message = crate::ui_error::UiMessage::new(
        "llm.circuit.paused",
        vec![status.consecutive_failures.to_string()],
        format!("LLM への接続に {} 回続けて失敗したため、リアルタイム字幕を一時停止しました", status.consecutive_failures),
    );
    let mut outcome = AiCallOutcome::empty(epoch).fail(message.fallback_ja.clone());
    outcome.circuit_paused = true;
    outcome.error_detail = Some(status.last_error.clone().map_or_else(
        || crate::ui_error::UiErrorDetail {
            kind: emuera_llm::LlmErrorKind::ConnectionRefused, message: message.clone(),
            recovery: Some(crate::ui_error::RecoveryAction::Retry), retryable: true,
        },
        |mut detail| { detail.message = message.clone(); detail },
    ));
    outcome
}

/// Hands the MASTER's names to the hub so `mask_sensitive` can mask them in prompts.
pub(super) async fn sync_player_names(host: &SessionHost, hub: &AiHub) {
    if let Ok(names) = host.call_await(|session| Ok(session.player_names())).await {
        hub.set_player_names(names);
    }
}

pub(super) async fn reconcile_ai_outcome<T>(host: &SessionHost, outcome: AiCallOutcome<T>) -> SessionResult<AiCallOutcome<T>> {
    if outcome.ok && host.call_await(|session| Ok(session.session_epoch())).await? != outcome.epoch {
        return Ok(outcome.fail("Game session changed"));
    }
    Ok(outcome)
}

pub(super) fn emit_stream(app: &AppHandle, event: LlmStreamEvent) {
    let _ = app.emit("llm-stream", event);
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn explain_term(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    selected_text: String, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<TextAiResult>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(12, 2000))).await?;
    let config = get_llm_config(app.clone()).await?;
    let (_, lang) = crate::ui_error::explanation_language(ui_lang.as_deref());
    let context = format!("Game: {}\nRecent text:\n{}\nSelected term:\n{selected_text}", snapshot.title, snapshot.plain_tail);
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let instruction = format!("Explain the selected term in {lang} using the available context. Mark uncertainty and avoid spoilers.");
    sync_player_names(&host, &hub).await;
    let outcome = hub.stream_text(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config: &config, id: &request_id, feature: "explain_term", epoch: snapshot.epoch,
        allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, &instruction, |event| emit_stream(&app, event)).await;
    reconcile_ai_outcome(&host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn ask_scene_question(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    question: String, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<TextAiResult>> {
    let config = get_llm_config(app.clone()).await?;
    ask_scene_question_with_config(&host, &hub, &config, &request_id, &question, ui_lang.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
        |event| emit_stream(&app, event)).await
}

#[allow(clippy::too_many_arguments)]
pub async fn ask_scene_question_with_config(
    host: &SessionHost, hub: &AiHub, config: &LlmConfig, request_id: &str, question: &str,
    ui_lang: Option<&str>, approval: RemoteApproval<'_>, emit: impl Fn(LlmStreamEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<TextAiResult>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(24, 2400))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No game loaded")).await;
    }
    let question = question.trim();
    if question.is_empty() {
        return Ok(AiCallOutcome::empty(snapshot.epoch).fail("質問を入力してください"));
    }
    let characters = snapshot.characters.iter().map(|c| {
        let attrs: Vec<&str> = c.attributes.iter().take(6).map(String::as_str).collect();
        let role = if c.role.is_empty() { "other" } else { c.role.as_str() };
        if attrs.is_empty() {
            format!("- {} ({}) [{role}]", c.name, c.callname)
        } else {
            format!("- {} ({}) [{role}]: {}", c.name, c.callname, attrs.join(", "))
        }
    }).collect::<Vec<_>>().join("\n");
    let choices = snapshot.buttons.iter().take(24)
        .map(|b| format!("- {} ({})", b.label, b.value))
        .collect::<Vec<_>>().join("\n");
    let context = format!(
        "Game: {}\nCharacters:\n{characters}\nVisible choices:\n{choices}\nRecent text:\n{}\nQuestion:\n{question}",
        snapshot.title, snapshot.plain_tail
    );
    let (_, lang) = crate::ui_error::explanation_language(ui_lang);
    let instruction = format!(
        "Answer the player's question about the current game scene concisely in {lang} using only the provided context. Mark uncertainty and avoid spoilers."
    );
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    sync_player_names(host, hub).await;
    let outcome = hub.stream_text(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config, id: request_id, feature: "ask_scene_question", epoch: snapshot.epoch,
        allow_remote: approval.allow_remote, confirm_token: approval.confirm_token, context: &context, redact: &[path.as_ref()],
    }, &instruction, emit).await;
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_translation_glossary(app: AppHandle, host: State<'_, SessionHost>) -> SessionResult<sidecar::TranslationGlossary> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    get_translation_glossary_in_dir(&app_data, &host).await
}

pub async fn get_translation_glossary_in_dir(
    app_data: &std::path::Path, host: &SessionHost,
) -> SessionResult<sidecar::TranslationGlossary> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = snapshot.game_dir else { return Ok(sidecar::TranslationGlossary::default()) };
    sidecar::load_glossary(app_data, &dir).map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_translation_glossary(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, entries: Vec<sidecar::GlossaryEntry>,
) -> SessionResult<sidecar::TranslationGlossary> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    save_translation_glossary_in_dir(&app_data, &host, &hub, entries).await
}

pub async fn save_translation_glossary_in_dir(
    app_data: &std::path::Path, host: &SessionHost, hub: &AiHub, entries: Vec<sidecar::GlossaryEntry>,
) -> SessionResult<sidecar::TranslationGlossary> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = snapshot.game_dir else { return Err("No game loaded".into()) };
    let clean = sidecar::validate_glossary_entries(&entries)?;
    let _guard = hub.glossary.lock().unwrap_or_else(|e| e.into_inner());
    let glossary = sidecar::TranslationGlossary {
        game_key: sidecar::game_key(&dir),
        entries: clean,
        updated_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
    };
    sidecar::save_glossary(app_data, &dir, &glossary).map_err(|e| e.to_string())?;
    Ok(glossary)
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn translate_text(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    screen_lines: Option<Vec<String>>,
    text_override: Option<String>, since_line: Option<usize>, target_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<TranslationResult>> {
    let config = get_llm_config(app.clone()).await?;
    let app_data = app.path().app_data_dir().ok();
    translate_batch(&host, &hub, &config, app_data.as_deref(), &request_id,
        screen_lines, text_override, since_line, target_lang.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
        |event| emit_stream(&app, event)).await
}

#[allow(clippy::too_many_arguments)]
pub async fn translate_text_with_config(
    host: &SessionHost, hub: &AiHub, config: &LlmConfig, app_data: Option<&std::path::Path>,
    request_id: &str, text_override: Option<String>, since_line: Option<usize>, target_lang: Option<&str>,
    approval: RemoteApproval<'_>, emit: impl Fn(LlmStreamEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<TranslationResult>> {
    translate_batch(host, hub, config, app_data, request_id, None, text_override, since_line, target_lang, approval, emit).await
}

/// Translates the text cells on screen: numbered records, streamed one whole record at a time.
#[allow(clippy::too_many_arguments)]
pub async fn translate_screen_with_config(
    host: &SessionHost, hub: &AiHub, config: &LlmConfig, app_data: Option<&std::path::Path>,
    request_id: &str, lines: Vec<String>, target_lang: Option<&str>,
    approval: RemoteApproval<'_>, emit: impl Fn(LlmStreamEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<TranslationResult>> {
    translate_batch(host, hub, config, app_data, request_id, Some(lines), None, None, target_lang, approval, emit).await
}

pub(super) fn number_screen_lines(lines: &[String]) -> SessionResult<String> {
    if lines.is_empty() || lines.len() > 40 {
        return Err("画面翻訳は一度に 1〜40 件までです".into());
    }
    let mut remaining = 1200;
    let mut numbered = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let length = line.chars().take(remaining + 1).count();
        if length > remaining || line.trim().is_empty()
            || line.contains(['\r', '\n', '\u{2028}', '\u{2029}'])
        {
            return Err("画面翻訳は各項目 1 行、合計 1200 文字以内で指定してください".into());
        }
        remaining -= length;
        numbered.push(format!("{}|{line}", i + 1));
    }
    Ok(numbered.join("\n"))
}

/// Puts the player's name back into numbered translations (`mask_sensitive` sends a placeholder).
pub(super) fn restore_player_names(text: &str, lines: &[String], names: &[String]) -> String {
    text.split_inclusive('\n').map(|record| {
        if !record.contains(PLAYER_PLACEHOLDER) {
            return record.to_owned();
        }
        let source = record.split(['|', '｜']).next()
            .and_then(|id| id.trim().parse::<usize>().ok())
            .and_then(|id| lines.get(id.wrapping_sub(1)));
        let name = source.and_then(|source| names.iter()
            .filter(|name| name.chars().count() >= 2 && source.contains(name.as_str()))
            .max_by_key(|name| name.len()));
        name.map_or_else(|| record.to_owned(), |name| record.replace(PLAYER_PLACEHOLDER, name))
    }).collect()
}

/// The newest lines within the budget: live subtitles are about what just happened, and a long
/// backlog would only delay them.
pub(super) fn newest_lines(lines: &[&str]) -> Vec<String> {
    let mut remaining = 1200usize;
    let mut kept: Vec<String> = lines.iter().rev().take(40).map_while(|line| {
        remaining = remaining.checked_sub(line.chars().count())?;
        Some((*line).to_owned())
    }).collect();
    if kept.is_empty() {
        kept.extend(lines.last().map(|line| (*line).to_owned()));
    }
    kept.reverse();
    kept
}

pub(super) fn keep_complete_screen_lines(text: &mut String) {
    text.truncate(text.rfind('\n').map_or(0, |index| index + 1));
}

#[allow(clippy::too_many_arguments)]
async fn translate_batch(
    host: &SessionHost, hub: &AiHub, config: &LlmConfig, app_data: Option<&std::path::Path>,
    request_id: &str, screen_lines: Option<Vec<String>>, text_override: Option<String>, since_line: Option<usize>, target_lang: Option<&str>,
    approval: RemoteApproval<'_>, emit: impl Fn(LlmStreamEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<TranslationResult>> {
    let screen = screen_lines.is_some();
    if screen && (text_override.is_some() || since_line.is_some()) {
        return Err("画面翻訳と選択翻訳・字幕差分は同時に指定できません".into());
    }
    let numbered = screen_lines.as_deref().map(number_screen_lines).transpose()?;
    let snapshot = host.call_await(move |session| Ok(if screen {
        session.snapshot_translation_metadata()
    } else {
        session.snapshot_turn_delta(since_line.unwrap_or_default())
    })).await?;
    let lang = target_lang.filter(|lang| !lang.trim().is_empty()).map(str::to_owned).unwrap_or_else(|| config.translate_lang.clone());
    let target = crate::ai::language_name(&lang).to_owned();
    // Live subtitles (no explicit text): send only lines that were not translated before.
    let subtitle = !screen && text_override.is_none();
    let mut source_text = numbered.or(text_override).unwrap_or(snapshot.new_lines_text);
    let mut fresh_lines: Vec<String> = Vec::new();
    if subtitle {
        let mut memory = hub.subtitles.lock().unwrap_or_else(|e| e.into_inner());
        fresh_lines = newest_lines(&memory.fresh_lines(&lang, &source_text));
        let unchanged = fresh_lines.is_empty() && !source_text.trim().is_empty();
        source_text = fresh_lines.join("\n");
        if unchanged {
            let mut outcome = AiCallOutcome::empty(snapshot.epoch);
            outcome.ok = true;
            outcome.data = Some(TranslationResult { source_text, translated_text: String::new(),
                total_lines: snapshot.total_lines, model: String::new(), elapsed_ms: 0, unchanged: true });
            return Ok(outcome);
        }
    }
    if source_text.trim().is_empty() {
        let mut outcome = AiCallOutcome::empty(snapshot.epoch);
        outcome.ok = true;
        outcome.data = Some(TranslationResult { source_text, translated_text: String::new(),
            total_lines: snapshot.total_lines, model: String::new(), elapsed_ms: 0, unchanged: false });
        return Ok(outcome);
    }
    // Background live subtitles stop after repeated transient failures until the user resumes.
    if (subtitle || screen) && hub.circuit_paused() {
        return Ok(circuit_paused_outcome(snapshot.epoch, &hub.circuit_status()));
    }
    let glossary_block = app_data
        .zip(snapshot.game_dir.as_deref())
        .and_then(|(app_data, dir)| sidecar::load_glossary(app_data, dir).ok())
        .map(|glossary| {
            let selected = sidecar::select_glossary_for_text(&glossary.entries, &source_text, 400);
            selected.into_iter().map(sidecar::format_glossary_entry).collect::<Vec<_>>().join("\n")
        })
        .filter(|block| !block.is_empty())
        .map(|block| format!("\nGlossary (use these translations consistently):\n{block}"))
        .unwrap_or_default();
    let context = format!("Target language: {target}\nCharacter names: {}{glossary_block}\nSource:\n{source_text}", snapshot.glossary_names.join(", "));
    let instruction = if screen {
        "Translate the text after each | into the target language. Return one line per input in order. Copy the ID and | once at the start only. Never append IDs to translations. Be concise. Preserve names, tags, numbers and symbols. No commentary or Markdown."
    } else {
        "Translate only the source text into the specified target language. Preserve names and line breaks."
    };
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let player_names = host.call_await(|session| Ok(session.player_names())).await.unwrap_or_default();
    hub.set_player_names(player_names.clone());
    let screen_lines = screen_lines.unwrap_or_default();
    // Screen rows are painted one by one, so forward whole records only.
    let partial = std::sync::Mutex::new(String::new());
    let emit = |mut event: LlmStreamEvent| {
        if screen && !event.delta_content.is_empty() {
            let mut partial = partial.lock().unwrap_or_else(|e| e.into_inner());
            partial.push_str(&event.delta_content);
            let rest = partial.rfind('\n').map(|end| partial.split_off(end + 1));
            event.delta_content = match rest {
                Some(rest) => restore_player_names(&std::mem::replace(&mut *partial, rest), &screen_lines, &player_names),
                None => return,
            };
        }
        emit(event);
    };
    // The reply is about as long as the source; a fixed limit would cut long screens off.
    let needed = 256 + 16 * source_text.lines().count() as u32 + 3 * source_text.chars().count() as u32;
    let own_temperature = config.profile_override("translate").is_some_and(|profile| profile.temperature.is_some());
    let outcome = hub.stream_text_tuned(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config, id: request_id, feature: "translate", epoch: snapshot.epoch,
        allow_remote: approval.allow_remote, confirm_token: approval.confirm_token, context: &context, redact: &[path.as_ref()],
    }, instruction, |config, request| {
        if screen || subtitle {
            request.max_tokens = structured_max_tokens(config, needed.min(4096), needed.min(4096) + 2048);
        }
        if screen && !own_temperature {
            request.temperature = Some(0.2);
        }
    }, emit).await;
    let truncated = outcome.warnings.iter().any(|warning| warning.code == "llm.warning.output_truncated");
    if subtitle && outcome.ok && !truncated {
        let lines: Vec<&str> = fresh_lines.iter().map(String::as_str).collect();
        hub.subtitles.lock().unwrap_or_else(|e| e.into_inner()).remember(&lang, &lines);
    }
    // A length-limited reply can end mid-word. Commit only newline-terminated rows in that case.
    reconcile_ai_outcome(host, outcome.map(|mut result| {
        if screen {
            if truncated {
                keep_complete_screen_lines(&mut result.text);
            }
            result.text = restore_player_names(&result.text, &screen_lines, &player_names);
        }
        TranslationResult { source_text, translated_text: result.text, total_lines: snapshot.total_lines,
            model: result.model, elapsed_ms: result.elapsed_ms, unchanged: false }
    })).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_story_bookmarks(app: AppHandle, host: State<'_, SessionHost>) -> SessionResult<StoryBookmarks> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = snapshot.game_dir else { return Ok(StoryBookmarks::default()) };
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    sidecar::load_bookmarks(&app_data, &dir, &snapshot.title).map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_story_bookmark(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>,
    summary: String, slot_key: Option<String>,
) -> SessionResult<StoryBookmarks> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    save_story_bookmark_in_dir(&app_data, &host, &hub, summary, slot_key).await
}

pub async fn save_story_bookmark_in_dir(
    app_data: &std::path::Path, host: &SessionHost, hub: &AiHub,
    summary: String, slot_key: Option<String>,
) -> SessionResult<StoryBookmarks> {
    let identity = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = identity.game_dir else { return Err("No game loaded".into()) };
    let summary = summary.trim().to_owned();
    if summary.chars().count() > sidecar::MAX_BOOKMARK_SUMMARY_CHARS {
        return Err("あらすじは 8000 文字以内で入力してください".into());
    }
    let _guard = hub.bookmarks.lock().unwrap_or_else(|e| e.into_inner());
    let mut bookmarks = sidecar::load_bookmarks(app_data, &dir, &identity.title).map_err(|e| e.to_string())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    bookmarks.game_title = identity.title;
    bookmarks.record_summary(summary, None, now, "manual");
    if let Some(slot_key) = slot_key {
        bookmarks.slots.insert(slot_key.clone(), SlotBookmark {
            slot_key, summary: bookmarks.rolling_summary.clone(), updated_at: now,
        });
    }
    sidecar::save_bookmarks(app_data, &dir, &bookmarks).map_err(|e| e.to_string())?;
    Ok(bookmarks)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn restore_story_bookmark(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, index: usize,
) -> SessionResult<StoryBookmarks> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    restore_story_bookmark_in_dir(&app_data, &host, &hub, index).await
}

pub async fn restore_story_bookmark_in_dir(
    app_data: &std::path::Path, host: &SessionHost, hub: &AiHub, index: usize,
) -> SessionResult<StoryBookmarks> {
    let identity = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = identity.game_dir else { return Err("No game loaded".into()) };
    let _guard = hub.bookmarks.lock().unwrap_or_else(|e| e.into_inner());
    let mut bookmarks = sidecar::load_bookmarks(app_data, &dir, &identity.title).map_err(|e| e.to_string())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    bookmarks.restore_revision(index, now)?;
    sidecar::save_bookmarks(app_data, &dir, &bookmarks).map_err(|e| e.to_string())?;
    Ok(bookmarks)
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn update_story_bookmark(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    slot_key: Option<String>, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<StoryBookmarks>> {
    let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let config = get_llm_config(app.clone()).await?;
    update_bookmark(&host, &hub, BookmarkRequest {
        app_data: &app_data, config: &config, request_id: &request_id,
        slot_key, ui_lang: ui_lang.as_deref(), allow_remote: allow_remote.unwrap_or_default(), confirm_token,
    }, |event| emit_stream(&app, event)).await
}

pub struct BookmarkRequest<'a> {
    pub app_data: &'a std::path::Path,
    pub config: &'a LlmConfig,
    pub request_id: &'a str,
    pub slot_key: Option<String>,
    pub ui_lang: Option<&'a str>,
    pub allow_remote: bool,
    pub confirm_token: Option<String>,
}

pub async fn update_bookmark(
    host: &SessionHost, hub: &AiHub, request: BookmarkRequest<'_>,
    emit: impl Fn(LlmStreamEvent) + Send + Sync,
) -> SessionResult<AiCallOutcome<StoryBookmarks>> {
    let BookmarkRequest { app_data, config, request_id, slot_key, ui_lang, allow_remote, confirm_token } = request;
    let identity = host.call_await(|session| Ok(session.snapshot_diagnostic_context(None, 0))).await?;
    let Some(dir) = identity.game_dir else { return Ok(AiCallOutcome::empty(identity.epoch).fail("No game loaded")) };
    let baseline = sidecar::load_bookmarks(app_data, &dir, &identity.title).map_err(|e| e.to_string())?;
    let since = baseline.last_summarized_lines;
    let snapshot = host.call_await(move |session| {
        let delta = session.snapshot_turn_delta(since);
        Ok(if delta.total_lines < since { session.snapshot_turn_delta(0) } else { delta })
    }).await?;
    if !snapshot.loaded || snapshot.epoch != identity.epoch {
        return Ok(AiCallOutcome::empty(identity.epoch).fail("Game session changed"));
    }
    let context = format!("Game: {}\nPrevious summary:\n{}\nNew events:\n{}",
        snapshot.title, baseline.rolling_summary, snapshot.new_lines_text);
    let path = dir.to_string_lossy();
    let (_, lang) = crate::ui_error::explanation_language(ui_lang);
    let instruction = format!("Update the story recap in {lang} from the previous summary and new events. Return only the concise recap.");
    sync_player_names(host, hub).await;
    let mut outcome = hub.stream_text(&AiRequest { priority: emuera_llm::LlmPriority::High, preemptible: false,
        config, id: request_id, feature: "update_story_bookmark", epoch: snapshot.epoch,
        allow_remote, confirm_token: confirm_token.as_deref(), context: &context, redact: &[path.as_ref()],
    }, &instruction, emit).await;
    let result = outcome.data.take();
    let mut outcome = outcome.map(|_| StoryBookmarks::default());
    let Some(result) = result else { return Ok(outcome) };
    if result.text.trim().is_empty() {
        return Ok(outcome.fail("The generated story summary is empty"));
    }

    if host.call_await(|session| Ok(session.session_epoch())).await? != snapshot.epoch {
        return Ok(outcome.fail("Game session changed"));
    }
    let _guard = hub.bookmarks.lock().unwrap_or_else(|e| e.into_inner());
    if sidecar::load_bookmarks(app_data, &dir, &snapshot.title).map_err(|e| e.to_string())? != baseline {
        return Ok(outcome.fail("Story bookmarks changed during inference"));
    }
    let mut bookmarks = baseline;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    bookmarks.game_title = snapshot.title;
    bookmarks.record_summary(result.text, Some(snapshot.total_lines), now, "ai");
    if let Some(slot_key) = slot_key {
        bookmarks.slots.insert(slot_key.clone(), SlotBookmark {
            slot_key, summary: bookmarks.rolling_summary.clone(), updated_at: now,
        });
    }
    sidecar::save_bookmarks(app_data, &dir, &bookmarks).map_err(|e| e.to_string())?;
    outcome.data = Some(bookmarks);
    Ok(outcome)
}
