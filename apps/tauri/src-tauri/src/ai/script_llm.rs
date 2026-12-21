use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct AsyncLlmChunkEvent {
    pub request_id: u64,
    pub delta_content: String,
    pub epoch: u64,
}

pub(crate) enum ScriptLlmOutcome {
    Confirmation(RemoteConfirmationPrompt),
    Completed(AsyncLlmResponse),
}

pub(crate) fn script_request_id(request_id: u64) -> String {
    format!("async-{request_id}")
}

/// Token budget of the conversation history sent with a script request.
pub(super) const SCRIPT_HISTORY_TOKENS: usize = 3072;
/// Token budget of the system prompt sent with a script request.
pub(super) const SCRIPT_SYSTEM_TOKENS: usize = 2048;

impl AiHub {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn run_script_llm(
        &self, base_config: &LlmConfig, request: AsyncLlmRequest, epoch: u64, variant: &str,
        approval: RemoteApproval<'_>, cancel: &CancelToken, mut emit_chunk: impl FnMut(String),
    ) -> ScriptLlmOutcome {
        let id = request.request_id;
        let completed = ScriptLlmOutcome::Completed;
        if let AsyncLlmKind::ImageGen { prompt, negative, width, height, seed, sprite_name, .. } = &request.kind {
            if !base_config.comfyui.enabled {
                return completed(AsyncLlmResponse::offline(id, "ComfyUI is disabled"));
            }
            let req = ComfyGenerateRequest {
                prompt: prompt.clone(),
                negative: (!negative.is_empty()).then(|| negative.clone()),
                width: *width,
                height: *height,
                seed: *seed,
                ..Default::default()
            };
            let outcome = self
                .run_comfyui_raw(
                    &base_config.comfyui,
                    "script_image",
                    &script_request_id(id),
                    epoch,
                    approval,
                    None,
                    &req,
                    cancel,
                    |_| {},
                )
                .await;
            if let Some(confirm) = outcome.needs_confirmation {
                return ScriptLlmOutcome::Confirmation(confirm);
            }
            if outcome.blocked_remote {
                return completed(AsyncLlmResponse::err(
                    id,
                    AsyncLlmStatus::RemoteBlocked,
                    "Remote ComfyUI blocked by policy",
                ));
            }
            if outcome.cancelled {
                return completed(AsyncLlmResponse::err(
                    id,
                    AsyncLlmStatus::Cancelled,
                    "cancelled",
                ));
            }
            return completed(match outcome.data {
                Some(img) => {
                    let tag = if sprite_name.trim().is_empty() {
                        "script".to_owned()
                    } else {
                        format!("script_{}", sprite_name.trim())
                    };
                    let _ = self.save_temp_comfy_image(
                        variant,
                        &tag,
                        img.seed,
                        &img.mime_type,
                        &img.bytes,
                        base_config.comfyui.temp_max_files,
                        base_config.comfyui.temp_max_mb,
                    );
                    let mut resp = AsyncLlmResponse::ok(id, img.filename);
                    resp.image_bytes = Some(img.bytes);
                    resp
                }
                None => {
                    let status = if outcome.error_detail.as_ref().is_some_and(|d| d.kind == LlmErrorKind::Timeout) {
                        AsyncLlmStatus::Timeout
                    } else {
                        AsyncLlmStatus::OfflineOrError
                    };
                    let msg = outcome.error.unwrap_or_else(|| "ComfyUI image generation failed".into());
                    AsyncLlmResponse::err(id, status, msg)
                }
            });
        }
        let kind = request.kind;
        let (profile, system, prompt, max_tokens) = match &kind {
            AsyncLlmKind::Chat { prompt, system, max_tokens, profile }
            | AsyncLlmKind::Stream { prompt, system, max_tokens, profile }
            | AsyncLlmKind::Json { prompt, system, max_tokens, profile, .. } =>
                (profile.as_str(), system.as_str(), prompt.as_str(), *max_tokens),
            AsyncLlmKind::MemorySearch { query, .. } => ("embedding", "", query.as_str(), None),
            AsyncLlmKind::ImageGen { .. } => unreachable!(),
        };
        let config = base_config.resolve_profile(Some(profile));
        if !config.enabled {
            return completed(AsyncLlmResponse::offline(id, "LLM is disabled"));
        }
        let secrets = [base_config.api_key.as_str(), config.api_key.as_str()];
        let system = if matches!(kind, AsyncLlmKind::MemorySearch { .. }) {
            ""
        } else if system.is_empty() {
            &config.system_prompt
        } else {
            system
        };
        let prompt = trim_to_token_budget(&redact_prompt(prompt, &secrets), 4096);
        let system = trim_to_token_budget(&redact_prompt(system, &secrets), SCRIPT_SYSTEM_TOKENS);
        // LLM_* の thread 引数: その会話の履歴を、新しいものから予算内で送る。
        let history_texts: Vec<(String, String)> = request.history.as_ref().map(|history| {
            history.turns.iter().map(|turn| (turn.role.clone(), redact_prompt(&turn.text, &secrets))).collect()
        }).unwrap_or_default();
        let history_messages = emuera_llm::bounded_history(
            history_texts.iter().map(|(role, text)| (role.as_str(), text.as_str())), SCRIPT_HISTORY_TOKENS,
        );
        let memory_context: Vec<_> = match &kind {
            AsyncLlmKind::MemorySearch { entries, .. } => {
                bounded_embedding_context(entries.iter().map(|entry| entry.text.as_str()), 4096, &secrets)
            }
            _ => Vec::new(),
        };
        let schema = match &kind {
            AsyncLlmKind::Json { schema, .. } => Some(schema.to_json_schema()),
            _ => None,
        };
        if schema.as_ref().is_some_and(|schema| emuera_llm::estimate_tokens(&schema.to_string()) > 4096) {
            return completed(AsyncLlmResponse::err(id, AsyncLlmStatus::SchemaError, "LLM JSON schema exceeds the token budget"));
        }
        let feature = match &kind {
            AsyncLlmKind::Chat { .. } => "script_chat",
            AsyncLlmKind::Stream { .. } => "script_stream",
            AsyncLlmKind::Json { .. } => "script_json",
            AsyncLlmKind::MemorySearch { .. } => "script_memory_search",
            AsyncLlmKind::ImageGen { .. } => unreachable!(),
        };
        let summary = |text: &str| trim_to_token_budget(text, 240);
        let mut preview = format!(
            "{feature}\nSystem: {}\nPrompt: {}",
            summary(&system), summary(&prompt),
        );
        if !memory_context.is_empty() {
            let sample = summary(&memory_context.join("\n"));
            preview.push_str(&format!("\nMemory context ({} entries): {sample}", memory_context.len()));
        }
        if let AsyncLlmKind::Json { schema_dsl, .. } = &kind {
            preview.push_str(&format!("\nSchema keys and bounds: {}", summary(&redact_prompt(schema_dsl, &secrets))));
        }
        if !history_messages.is_empty() {
            let sample = summary(&history_messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>().join("\n"));
            preview.push_str(&format!("\nConversation history ({} messages): {sample}", history_messages.len()));
        }
        let binding = json!([system, prompt, memory_context, schema, max_tokens, history_messages]).to_string();
        if let Err(decision) = self.authorize(&config, (feature, &script_request_id(id), epoch), approval, &preview, &binding) {
            return match decision {
                RemoteSendDenied::Confirmation(mut prompt) => {
                    prompt.endpoint = redact_prompt(&prompt.endpoint, &secrets);
                    ScriptLlmOutcome::Confirmation(prompt)
                }
                RemoteSendDenied::Blocked => completed(AsyncLlmResponse::err(
                    id, AsyncLlmStatus::RemoteBlocked, "Remote LLM blocked by policy",
                )),
                RemoteSendDenied::Error(error) => completed(AsyncLlmResponse::offline(id, error)),
            };
        }
        let memory = matches!(kind, AsyncLlmKind::MemorySearch { .. });
        let priority = if memory { LlmPriority::Low } else { LlmPriority::High };
        let result = async {
            let _permit = self.scheduler.acquire(config.is_loopback(), priority, Some(cancel), memory).await?;
            let mut client_config = config.clone();
            client_config.system_prompt.clear();
            let client = LlmClient::new(client_config)?.with_remote_confirmation();
            let mut messages = Vec::new();
            if !system.is_empty() {
                messages.push(ChatMessage::system(system));
            }
            messages.extend(history_messages);
            messages.push(ChatMessage::user(prompt.clone()));
            let mut chat = ChatRequest::new(messages);
            chat.max_tokens = max_tokens.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
            match &kind {
                AsyncLlmKind::Chat { .. } => {
                    let response = client.chat_cancellable(chat, Some(cancel)).await?;
                    Ok(AsyncLlmResponse::ok(id, response.content))
                }
                AsyncLlmKind::Stream { .. } => {
                    let response = client.chat_stream(chat, Some(cancel), |chunk| {
                        if !chunk.delta_content.is_empty() && !cancel.is_cancelled() {
                            emit_chunk(chunk.delta_content);
                        }
                    }).await?;
                    Ok(AsyncLlmResponse::ok(id, response.content))
                }
                AsyncLlmKind::Json { schema: fields, .. } => {
                    chat.response_format = Some(ResponseFormat::JsonSchema {
                        name: "llm_json".into(), schema: schema.expect("schema prepared for LLM_JSON"), strict: true,
                    });
                    let reply = client.chat_json::<serde_json::Value, _>(chat,
                        |value| fields.validate_and_clamp(value).map(|_| ()), Some(cancel)).await?;
                    let mut response = AsyncLlmResponse::ok(id, reply.raw);
                    response.json_fields = fields.validate_and_clamp(&reply.validated_json)
                        .map_err(LlmError::ValidationFailed)?;
                    Ok(response)
                }
                AsyncLlmKind::MemorySearch { query, entries, top_k, .. } => {
                    if entries.is_empty() || *top_k == 0 {
                        return Ok(AsyncLlmResponse::ok(id, ""));
                    }
                    let input = std::iter::once(prompt).chain(memory_context).collect();
                    let response = client.embed(emuera_llm::EmbeddingRequest {
                        input, model: None, profile: None,
                    }, Some(cancel)).await;
                    match response {
                        Ok(response) if response.embeddings.len() == entries.len() + 1
                            && !response.embeddings[0].is_empty()
                            && response.embeddings.iter().all(|v| v.len() == response.embeddings[0].len()) =>
                        {
                            let scores = response.embeddings[1..].iter().map(|vector|
                                emuera_llm::cosine_similarity(&response.embeddings[0], vector));
                            Ok(memory_response(id, entries, *top_k, scores))
                        }
                        Err(error @ (LlmError::Cancelled | LlmError::PolicyBlocked(_))) => Err(error),
                        _ => Ok(memory_keyword_response(id, query, entries, *top_k)),
                    }
                }
                AsyncLlmKind::ImageGen { .. } => unreachable!(),
            }
        };
        let timeout = std::time::Duration::from_secs(config.timeout_secs);
        let started = Instant::now();
        let result = tokio::time::timeout(timeout, result).await;
        completed(if cancel.error() == Some(LlmError::Cancelled) {
            AsyncLlmResponse::err(id, AsyncLlmStatus::Cancelled, "cancelled")
        } else if cancel.error() == Some(LlmError::Preempted)
            && let AsyncLlmKind::MemorySearch { query, entries, top_k, .. } = &kind
        {
            memory_keyword_response(id, query, entries, *top_k)
        } else {
            match result {
                Ok(Ok(response)) => response,
                Ok(Err(error)) => {
                    let status = match &error {
                        LlmError::Cancelled => AsyncLlmStatus::Cancelled,
                        LlmError::PolicyBlocked(_) => AsyncLlmStatus::RemoteBlocked,
                        LlmError::ValidationFailed(_) => AsyncLlmStatus::SchemaError,
                        error if error.kind() == LlmErrorKind::Timeout
                            || started.elapsed() >= timeout => AsyncLlmStatus::Timeout,
                        _ => AsyncLlmStatus::OfflineOrError,
                    };
                    AsyncLlmResponse::err(id, status, redact_prompt(&error.to_string(), &secrets))
                }
                Err(_) => AsyncLlmResponse::err(id, AsyncLlmStatus::Timeout, "LLM request timed out"),
            }
        })
    }
}

/// Minimum output token budget for structured JSON responses so reasoning or longer
/// payloads are not truncated by the 512-token chat default, while keeping larger user overrides.
pub(crate) fn structured_max_tokens(config: &LlmConfig, min_non_reasoning: u32, min_reasoning: u32) -> Option<u32> {
    let floor = if matches!(config.reasoning_effort, None | Some(ReasoningEffort::None)) {
        min_non_reasoning
    } else {
        min_reasoning
    };
    Some(config.max_tokens.unwrap_or(0).max(floor))
}

/// System instruction of `explain_diagnostic` for the requested UI language.
pub(crate) fn diagnostic_instruction(ui_lang: Option<&str>) -> String {
    let (_, language) = explanation_language(ui_lang);
    format!(concat!(
        "Explain the ERB diagnostic in {language}. ",
        "Base summary and root_cause strictly on the diagnostic message, the exact Diagnostic line, and the provided static analysis; ",
        "never invent causes not present on that line (such as EOF or missing double quotes). ",
        "ERB syntax note: in PRINTFORM*/DATAFORM instructions, the argument is an unquoted format string (not \"...\") ",
        "where %expr% interpolates a string expression, {{expr}} interpolates an integer expression, ",
        "and literal % or {{ must be escaped as \\% or \\{{. ",
        "The game runs on emuera-rs (a Rust port of Emuera). ",
        "Return only JSON with: summary and root_cause (concise 1-2 sentence strings in {language}); ",
        "fix_location: \"script\" when the diagnostic line has an ERB error (such as an unclosed % or {{, unknown name/typo, wrong argument count, or invalid expression); ",
        "\"config\" for settings/compatibility options; ",
        "\"engine\" ONLY when the line is demonstrably valid ERB in original Emuera and emuera-rs rejected it incompatibly (never choose \"engine\" merely because a line is long or contains variable expansions; describe the engine issue in root_cause); ",
        "\"ignorable\" (harmless; say why); confidence: \"low\", \"medium\" or \"high\"; ",
        "edits: an array of {{file, line_start, line_end, original, replacement}} where file is the game-relative path shown in the context, ",
        "line_start and line_end are the 1-based inclusive lines of original, original is copied verbatim from the given source lines ",
        "(without the leading \"N: \" line numbers) and replacement is the text that replaces those lines; ",
        "make each edit the smallest change that fixes the problem, one edit per location (including related diagnostics when the same fix applies); ",
        "return an empty edits array when unsure, when the source lines are not given, or when fix_location is engine or ignorable; ",
        "patch_snippet: always \"\" (the app builds the diff from edits); ",
        "cautions: an array of concise strings in {language}."), language = language)
}

/// Strict JSON schema of `explain_diagnostic` (`verified_edits` / `unified_diff` are filled by the backend).
pub(crate) fn diagnostic_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "summary": { "type": "string" },
            "root_cause": { "type": "string" },
            "fix_location": { "type": "string", "enum": ["script", "config", "engine", "ignorable"] },
            "confidence": { "type": "string", "enum": ["low", "medium", "high"] },
            "edits": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "file": { "type": "string" },
                        "line_start": { "type": "integer", "minimum": 1 },
                        "line_end": { "type": "integer", "minimum": 1 },
                        "original": { "type": "string" },
                        "replacement": { "type": "string" }
                    },
                    "required": ["file", "line_start", "line_end", "original", "replacement"],
                    "additionalProperties": false
                }
            },
            "patch_snippet": { "type": "string" },
            "cautions": { "type": "array", "items": { "type": "string" } }
        },
        "required": ["summary", "root_cause", "fix_location", "confidence", "edits", "patch_snippet", "cautions"],
        "additionalProperties": false
    })
}

pub(super) fn bounded_embedding_context<'a>(
    entries: impl ExactSizeIterator<Item = &'a str>, budget: usize, secrets: &[&str],
) -> Vec<String> {
    let mut remaining_budget = budget;
    let mut remaining_entries = entries.len();
    entries.map(|entry| {
        let entry = trim_to_token_budget(&redact_prompt(entry, secrets), remaining_budget / remaining_entries);
        remaining_budget -= emuera_llm::estimate_tokens(&entry);
        remaining_entries -= 1;
        entry
    }).collect()
}

pub(super) fn memory_response(
    id: u64, entries: &[LlmMemoryEntry], top_k: usize, scores: impl Iterator<Item = f32>,
) -> AsyncLlmResponse {
    let mut ranked: Vec<_> = entries.iter().zip(scores).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1)
        .then_with(|| b.0.importance.cmp(&a.0.importance))
        .then_with(|| b.0.created_turn.cmp(&a.0.created_turn)));
    let mut response = AsyncLlmResponse::ok(id, "");
    response.search_hits = ranked.into_iter().take(top_k).map(|(entry, _)| entry.text.clone()).collect();
    response
}

pub(super) fn memory_keyword_response(id: u64, query: &str, entries: &[LlmMemoryEntry], top_k: usize) -> AsyncLlmResponse {
    memory_response(id, entries, top_k, entries.iter().map(|entry|
        emuera_llm::keyword_ngram_score(query, &entry.text)))
}

pub(super) fn matches_schema(value: &serde_json::Value, schema: &serde_json::Value) -> bool {
    match schema["type"].as_str() {
        Some("object") => value.as_object().zip(schema["properties"].as_object()).is_some_and(|(object, properties)| {
            object.len() == properties.len() && properties.iter().all(|(name, child)|
                object.get(name).is_some_and(|item| matches_schema(item, child)))
        }),
        Some("array") => value.as_array().is_some_and(|items| items.iter().all(|item| matches_schema(item, &schema["items"]))),
        Some("string") => value.is_string() && schema["enum"].as_array().is_none_or(|items| items.contains(value)),
        Some("number") => value.is_number(),
        _ => false,
    }
}

pub(crate) fn redact_prompt(text: &str, secrets: &[&str]) -> String {
    let mut forms = Vec::new();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        for form in [secret.to_string(), secret.replace('\\', "/")] {
            let encoded = json!(form).to_string();
            forms.push(encoded[1..encoded.len() - 1].to_owned());
            forms.push(form);
        }
    }
    forms.sort_unstable_by_key(|secret| std::cmp::Reverse(secret.len()));
    forms.dedup();
    let mut masked = String::new();
    let mut rest = text;
    while let Some((offset, secret)) = forms.iter().filter_map(|secret|
        rest.find(secret).map(|offset| (offset, secret))).min_by_key(|(offset, _)| *offset) {
        masked.push_str(&rest[..offset]);
        masked.push_str("<redacted_name>");
        rest = &rest[offset + secret.len()..];
    }
    masked.push_str(rest);
    sanitize_for_prompt(&masked, &[])
}

