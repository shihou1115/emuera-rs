use crate::ai::*;
use emuera_llm::LlmConfig;
use serde_json::json;
use tauri::{AppHandle, State};

use crate::session::*;
use super::*;

pub(super) fn object_schema(properties: &[(&str, serde_json::Value)]) -> serde_json::Value {
    let fields: serde_json::Map<_, _> = properties.iter()
        .map(|(name, schema)| ((*name).to_owned(), schema.clone())).collect();
    json!({"type": "object", "required": fields.keys().collect::<Vec<_>>(),
        "properties": fields, "additionalProperties": false})
}

macro_rules! phase_two_request {
    ($config:expr, $id:expr, $feature:literal, $snapshot:expr, $approval:expr, $context:expr, $path:expr, $priority:ident, $preemptible:expr) => {
        AiRequest { config: &$config, id: &$id, feature: $feature, epoch: $snapshot.epoch,
            allow_remote: $approval.allow_remote, confirm_token: $approval.confirm_token, context: &$context, redact: &[$path.as_ref()],
            priority: emuera_llm::LlmPriority::$priority, preemptible: $preemptible }
    };
}

/// Error for a structured LLM reply whose JSON shape slipped past schema validation.
pub const AI_MALFORMED_RESPONSE: &str = "AI response had an unexpected shape";

/// Keeps at most 8 watch entries under `key` and returns their expressions, or `None` when the
/// reply is not the expected array of strings (or `{"expr": string}` objects when `suggested`).
pub fn ai_watch_exprs(data: &mut serde_json::Value, key: &str, suggested: bool) -> Option<Vec<String>> {
    let watches = data.get_mut(key)?.as_array_mut()?;
    watches.truncate(8);
    watches.iter().map(|item| {
        let expr = if suggested { item.get("expr")? } else { item };
        expr.as_str().map(str::to_owned)
    }).collect()
}

/// Drops `matches` whose value is not a visible button (or repeats one) and records the count in
/// `dropped_hallucinations`. `false` when `matches` is not an array.
pub fn retain_visible_choice_matches(data: &mut serde_json::Value, visible: &std::collections::HashSet<&str>) -> bool {
    let Some(matches) = data.get_mut("matches").and_then(serde_json::Value::as_array_mut) else { return false };
    let count = matches.len();
    let mut seen = std::collections::HashSet::new();
    matches.retain(|item| item.get("value").and_then(serde_json::Value::as_str).is_some_and(|value|
        visible.contains(value) && seen.insert(value.to_owned())));
    let dropped = count - matches.len();
    data["dropped_hallucinations"] = json!(dropped);
    true
}

/// Strips control characters and surrounding blanks from `sequence`, noting it in `cautions`.
/// `false` when `sequence` is not a string or `cautions` is not an array.
pub fn sanitize_key_macro_draft(data: &mut serde_json::Value) -> bool {
    let Some(original) = data.get("sequence").and_then(serde_json::Value::as_str) else { return false };
    let replaced: String = original.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = replaced.trim().to_owned();
    if clean != original {
        let Some(cautions) = data.get_mut("cautions").and_then(serde_json::Value::as_array_mut) else { return false };
        cautions.push(json!("制御文字または前後の空白を除去しました。"));
    }
    data["sequence"] = json!(clean);
    true
}

pub(super) async fn validate_ai_watches(
    host: &SessionHost, outcome: AiCallOutcome<serde_json::Value>, suggested: bool,
    config: &LlmConfig, game_dir: &str,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let mut outcome = reconcile_ai_outcome(host, outcome).await?;
    let Some(data) = &mut outcome.data else { return Ok(outcome) };
    let key = if suggested { "suggestions" } else { "suggested_watches" };
    let Some(exprs) = ai_watch_exprs(data, key, suggested) else {
        return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
    };
    let epoch = outcome.epoch;
    let validation = host.call_await(move |session| Ok(
        (session.session_epoch() == epoch).then(|| session.dry_run_debug_expressions(&exprs))
    )).await?;
    let Some(validation) = validation else { return Ok(outcome.fail("Game session changed")) };
    let Some(watches) = outcome.data.as_mut().and_then(|data| data.get_mut(key)).and_then(serde_json::Value::as_array_mut) else {
        return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
    };
    let resolved = config.resolve_profile(Some("structured_json"));
    let secrets = [game_dir, config.api_key.as_str(), resolved.api_key.as_str()];
    for (item, result) in watches.iter_mut().zip(validation) {
        if !suggested {
            *item = json!({"expr": result.expr});
        }
        item["valid"] = json!(result.ok);
        item["preview_value"] = json!(result.ok.then_some(&result.value_or_error));
        item["validation_error"] = json!((!result.ok).then(|| redact_prompt(&result.value_or_error, &secrets)));
    }
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn suggest_debug_watches(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    goal: String, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    suggest_debug_watches_in_lang_with_config(&host, &hub, get_llm_config(app), request_id, goal, ui_lang.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn suggest_debug_watches_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    suggest_debug_watches_in_lang_with_config(host, hub, config, request_id, goal, None, approval).await
}

pub async fn suggest_debug_watches_in_lang_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, ui_lang: Option<&str>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let (snapshot, game_dir, goal) = host.call_await(move |session| Ok((
        session.snapshot_debug_metadata(&goal, 48), session.snapshot_diagnostic_context(None, 0).game_dir, goal,
    ))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No game loaded")).await;
    }
    let config = config.await?;
    let path = game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({"goal": goal, "debug": snapshot}).to_string();
    let string = json!({"type": "string"});
    let watch = object_schema(&[("expr", string.clone()), ("label", string.clone()), ("reason", string.clone())]);
    let schema = object_schema(&[("summary", string), ("suggestions", json!({"type": "array", "items": watch, "maxItems": 8}))]);
    let (_, lang) = crate::ui_error::explanation_language(ui_lang);
    let instruction = format!("Suggest up to 8 read-only ERB watch expressions. Use {lang} for the summary, labels and reasons.");
    sync_player_names(host, hub).await;
    let outcome = hub.structured(&phase_two_request!(config, request_id, "suggest_debug_watches", snapshot,
        approval, context, path, High, false), &instruction, schema, || None).await;
    validate_ai_watches(host, outcome, true, &config, &path).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn analyze_debug_trace(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    question: Option<String>, watch_exprs: Option<Vec<String>>, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    analyze_debug_trace_in_lang_with_config(&host, &hub, get_llm_config(app), request_id, question, watch_exprs, ui_lang.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn analyze_debug_trace_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    question: Option<String>, watch_exprs: Option<Vec<String>>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    analyze_debug_trace_in_lang_with_config(host, hub, config, request_id, question, watch_exprs, None, approval).await
}

#[allow(clippy::too_many_arguments)]
pub async fn analyze_debug_trace_in_lang_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    question: Option<String>, watch_exprs: Option<Vec<String>>, ui_lang: Option<&str>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let watch_exprs = watch_exprs.map(|mut expressions| {
        expressions.truncate(8);
        expressions
    });
    let (snapshot, player, watches, question) = host.call_await(move |session| Ok((
        session.snapshot_debug_metadata(question.as_deref().unwrap_or_default(), 48),
        session.snapshot_player_context(16, 2000),
        session.dry_run_debug_expressions(watch_exprs.as_deref().unwrap_or_default()), question,
    ))).await?;
    if !snapshot.loaded {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No game loaded")).await;
    }
    let config = config.await?;
    let path = player.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({"question": question, "watches": watches, "plain_tail": player.plain_tail, "debug": snapshot}).to_string();
    let string = json!({"type": "string"});
    let strings = json!({"type": "array", "items": string});
    let hypothesis = object_schema(&[("cause", string.clone()), ("evidence", string.clone()),
        ("confidence", json!({"type": "string", "enum": ["high", "medium", "low"]}))]);
    let schema = object_schema(&[("summary", string), ("hypotheses", json!({"type": "array", "items": hypothesis})),
        ("suggested_watches", json!({"type": "array", "items": {"type": "string"}, "maxItems": 8})), ("cautions", strings)]);
    let (_, lang) = crate::ui_error::explanation_language(ui_lang);
    let instruction = format!("Analyze the ERB trace in {lang}. Tie hypotheses to evidence and propose read-only watch expressions.");
    sync_player_names(host, hub).await;
    let outcome = hub.structured(&phase_two_request!(config, request_id, "analyze_debug_trace", snapshot,
        approval, context, path, High, false), &instruction, schema, || None).await;
    validate_ai_watches(host, outcome, false, &config, &path).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn filter_choices(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    goal: String, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    filter_choices_in_lang_with_config(&host, &hub, get_llm_config(app), request_id, goal, ui_lang.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn filter_choices_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    filter_choices_in_lang_with_config(host, hub, config, request_id, goal, None, approval).await
}

pub async fn filter_choices_in_lang_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, ui_lang: Option<&str>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let (snapshot, sensitive_input) = host.call_await(|session| Ok((
        session.snapshot_player_context(20, 2400), session.choice_filter_input_sensitive(),
    ))).await?;
    if !snapshot.loaded || snapshot.pending_input.is_none() {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch).fail("No pending game input")).await;
    }
    if sensitive_input {
        return reconcile_ai_outcome(host, AiCallOutcome::empty(snapshot.epoch)
            .fail("時間制限入力またはマウス/キー入力中は選択肢フィルタを使用できません")).await;
    }
    if snapshot.buttons.is_empty() {
        return reconcile_ai_outcome(host, AiCallOutcome::success(snapshot.epoch,
            json!({"summary": "", "matches": [], "dropped_hallucinations": 0, "model": "", "elapsed_ms": 0}))).await;
    }
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let buttons: Vec<_> = snapshot.buttons.iter().enumerate().map(|(index, button)| json!({
        "index": index, "text": button.label, "value": button.value, "is_integer": button.is_integer,
    })).collect();
    let context = json!({"goal": goal, "buttons": buttons, "plain_tail": snapshot.plain_tail}).to_string();
    let string = json!({"type": "string"});
    let item = object_schema(&[("value", string.clone()), ("label", string.clone()),
        ("reason", string.clone()), ("score", json!({"type": "number"}))]);
    let schema = object_schema(&[("summary", string), ("matches", json!({"type": "array", "items": item}))]);
    let (_, lang) = crate::ui_error::explanation_language(ui_lang);
    let instruction = format!("Rank visible choices for the goal. Write the summary and reasons in {lang}, and copy each selected value exactly.");
    sync_player_names(host, hub).await;
    let mut outcome = hub.structured(&phase_two_request!(config, request_id, "filter_choices", snapshot,
        approval, context, path, High, false), &instruction, schema, || {
            let mut ranked: Vec<_> = snapshot.buttons.iter().map(|button|
                (button, emuera_llm::keyword_ngram_score(&goal, &format!("{} {}", button.label, button.value)))).collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut seen = std::collections::HashSet::new();
            let matches: Vec<_> = ranked.into_iter().filter(|(button, score)| *score > 0.0 && seen.insert(&button.value))
                .map(|(button, score)| json!({"value": button.value, "label": button.label,
                    "reason": "Keyword match", "score": score})).collect();
            Some(json!({"summary": "Keyword matching", "matches": matches}))
        }).await;
    if let Some(data) = &mut outcome.data {
        let visible: std::collections::HashSet<_> = snapshot.buttons.iter().map(|button| button.value.as_str()).collect();
        if !retain_visible_choice_matches(data, &visible) {
            return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
        }
    }
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn draft_key_macro(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    goal: String, ui_lang: Option<String>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    draft_key_macro_in_lang_with_config(&host, &hub, get_llm_config(app), request_id, goal, ui_lang.as_deref(),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn draft_key_macro_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    draft_key_macro_in_lang_with_config(host, hub, config, request_id, goal, None, approval).await
}

pub async fn draft_key_macro_in_lang_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    goal: String, ui_lang: Option<&str>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_player_context(20, 2000))).await?;
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({"goal": goal, "title": snapshot.title, "plain_tail": snapshot.plain_tail}).to_string();
    let string = json!({"type": "string"});
    let schema = object_schema(&[("summary", string.clone()), ("sequence", string.clone()),
        ("explanation", string.clone()), ("cautions", json!({"type": "array", "items": string}))]);
    let (_, lang) = crate::ui_error::explanation_language(ui_lang);
    let instruction = format!("Draft a single-line Emuera key macro and explain it in {lang}.");
    sync_player_names(host, hub).await;
    let mut outcome = hub.structured(&phase_two_request!(config, request_id, "draft_key_macro", snapshot,
        approval, context, path, High, false), &instruction, schema, || None).await;
    if let Some(data) = &mut outcome.data
        && !sanitize_key_macro_draft(data)
    {
        return reconcile_ai_outcome(host, outcome.fail(AI_MALFORMED_RESPONSE)).await;
    }
    reconcile_ai_outcome(host, outcome).await
}

#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn semantic_search_log(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    query: String, max_results: Option<usize>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    semantic_search_log_with_config(&host, &hub, get_llm_config(app), request_id, query, max_results, RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() }).await
}

pub async fn semantic_search_log_with_config(
    host: &SessionHost, hub: &AiHub, config: impl std::future::Future<Output = SessionResult<LlmConfig>>, request_id: String,
    query: String, max_results: Option<usize>, approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<serde_json::Value>> {
    let snapshot = host.call_await(|session| Ok(session.snapshot_search_chunks(120))).await?;
    if query.trim().is_empty() || snapshot.chunks.is_empty() {
        return reconcile_ai_outcome(host, AiCallOutcome::success(snapshot.epoch, json!({
            "query": query, "mode": "keyword_ngram", "hits": [], "model": "", "elapsed_ms": 0,
        }))).await;
    }
    let config = config.await?;
    let path = snapshot.game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = "";
    sync_player_names(host, hub).await;
    let outcome = hub.search(&phase_two_request!(config, request_id, "semantic_search_log", snapshot,
        approval, context, path, Low, true), &query, &snapshot.chunks, max_results.unwrap_or(10).clamp(1, 50)).await;
    reconcile_ai_outcome(host, outcome).await
}
