use std::time::Instant;

use serde::{Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{CancelToken, ChatMessage, ChatRequest, ChatUsage, LlmClient, LlmError, LlmWarning, LlmWarningKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResponseFormat {
    JsonObject,
    JsonSchema { name: String, schema: Value, strict: bool },
}

impl Serialize for ResponseFormat {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::JsonObject => json!({"type": "json_object"}),
            Self::JsonSchema { name, schema, strict } => json!({
                "type": "json_schema",
                "json_schema": {"name": name, "schema": schema, "strict": strict},
            }),
        }.serialize(serializer)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructuredResponse<T> {
    pub value: T,
    pub raw: String,
    pub validated_json: Value,
    pub retries: u8,
    pub model: String,
    pub usage: Option<ChatUsage>,
    pub elapsed_ms: u64,
    /// Non-fatal conditions (JSON-mode fallback, retries, truncation, schema repair).
    pub warnings: Vec<LlmWarning>,
}

/// Parses JSON from a model reply: the whole text, a fenced code block, or the first object.
pub fn parse_json_lenient(text: &str) -> Result<Value, String> {
    parse_json(text).map_err(|e| e.to_string())
}

fn parse_json(text: &str) -> Result<Value, serde_json::Error> {
    let error = match serde_json::from_str(text) {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    for fenced in text.split("```").skip(1).step_by(2) {
        let candidate = if let Some((first_line, rest)) = fenced.split_once('\n') {
            let tag = first_line.trim();
            if tag.is_empty() || tag.eq_ignore_ascii_case("json") || tag.eq_ignore_ascii_case("jsonc") {
                rest
            } else {
                fenced
            }
        } else {
            fenced
        };
        if let Ok(value) = serde_json::from_str(candidate.trim()) {
            return Ok(value);
        }
        let trimmed = fenced.trim_start();
        if trimmed.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("json")) {
            let rest = &trimmed[4..];
            if let Ok(value) = serde_json::from_str(rest.trim()) {
                return Ok(value);
            }
        }
    }
    for (start, _) in text.match_indices('{') {
        // The JSON parser handles balanced braces and escapes inside strings.
        match serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>().next() {
            Some(Ok(value)) => return Ok(value),
            // A broken or truncated JSON object (`{"...`) must not yield one of its nested
            // objects as the answer. Braces in prose (`{name}`) are skipped.
            _ if text[start + 1..].trim_start().starts_with('"') => break,
            _ => {}
        }
    }
    Err(error)
}

impl LlmClient {
    pub async fn chat_json<T, V>(
        &self,
        request: ChatRequest,
        validator: V,
        cancel: Option<&CancelToken>,
    ) -> Result<StructuredResponse<T>, LlmError>
    where
        T: DeserializeOwned,
        V: Fn(&Value) -> Result<(), String>,
    {
        let mut warnings = Vec::new();
        self.chat_json_collecting_warnings(request, validator, cancel, &mut warnings).await
    }

    /// Like [`Self::chat_json`], but also pushes every warning into `warnings` as it is raised, so
    /// callers keep them (e.g. a `response_format` fallback) when the request ultimately fails.
    /// On success the returned [`StructuredResponse::warnings`] holds the same (deduplicated) list.
    pub async fn chat_json_collecting_warnings<T, V>(
        &self,
        mut request: ChatRequest,
        validator: V,
        cancel: Option<&CancelToken>,
        warnings: &mut Vec<LlmWarning>,
    ) -> Result<StructuredResponse<T>, LlmError>
    where
        T: DeserializeOwned,
        V: Fn(&Value) -> Result<(), String>,
    {
        let started = Instant::now();
        let mut response = self.chat_collecting_warnings(request.clone(), cancel, warnings).await?;
        let validate = |raw: &str| {
            let json = parse_json(raw).map_err(|e| e.to_string())?;
            validator(&json)?;
            let value = serde_json::from_value(json.clone()).map_err(|e| e.to_string())?;
            Ok((value, json))
        };
        let (value, validated_json, retries) = match validate(&response.content) {
            Ok((value, json)) => (value, json, 0),
            Err(error) => {
                warnings.push(LlmWarning::new(
                    LlmWarningKind::SchemaRepair,
                    format!("構造化出力が検証に失敗したため修正を依頼しました: {error}"),
                ));
                if response.finish_reason.as_deref() == Some("length") {
                    let effective_max = request.max_tokens
                        .or_else(|| self.resolve_client(request.profile.as_deref()).ok().and_then(|c| c.config().max_tokens))
                        .or(self.config().max_tokens)
                        .unwrap_or(512);
                    let raised_max = effective_max.saturating_mul(2).max(2048).min(effective_max.max(8192));
                    request.max_tokens = Some(raised_max);
                    request.messages.push(ChatMessage::user(
                        "Your previous JSON output was cut off before completion. Answer the original request again as a single complete, concise JSON object matching the schema. Do not mention the truncation in your answer.",
                    ));
                } else {
                    request.messages.push(ChatMessage::assistant(response.content));
                    request.messages.push(ChatMessage::user(format!(
                        "Your previous JSON output failed schema/JSON validation ({error}). Do not describe or mention this JSON formatting error in your answer; answer the original request again as a single valid JSON object matching the requested schema."
                    )));
                }
                response = self.chat_collecting_warnings(request, cancel, warnings).await?;
                let (value, json) = validate(&response.content).map_err(LlmError::ValidationFailed)?;
                (value, json, 1)
            }
        };
        warnings.dedup();
        let warnings = warnings.clone();
        Ok(StructuredResponse {
            value,
            raw: response.content,
            validated_json,
            retries,
            model: response.model,
            usage: response.usage,
            elapsed_ms: started.elapsed().as_millis() as u64,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenient_json_parsing_extracts_fenced_and_embedded_objects() {
        assert_eq!(parse_json_lenient(r#"{"a":1}"#).unwrap(), json!({"a": 1}));
        assert_eq!(parse_json_lenient("```json\n{\"a\":2}\n```").unwrap(), json!({"a": 2}));
        assert_eq!(parse_json_lenient("Sure: {\"a\":3} done").unwrap(), json!({"a": 3}));
        assert!(parse_json_lenient("no json here").is_err());
        assert_eq!(parse_json_lenient("Hi {name}: {\"a\":4}").unwrap(), json!({"a": 4}));
        assert_eq!(parse_json_lenient("{{\"a\":5}}").unwrap(), json!({"a": 5}));
        assert_eq!(parse_json_lenient("```JSON\n{\"a\":6}\n```").unwrap(), json!({"a": 6}));
        // Truncated or malformed outer objects are errors, not their inner objects.
        assert!(parse_json_lenient(r#"{"a": {"b": 1}, "c": "#).is_err());
        assert!(parse_json_lenient(r#"{"a": {"b": 1},}"#).is_err());
    }
}
