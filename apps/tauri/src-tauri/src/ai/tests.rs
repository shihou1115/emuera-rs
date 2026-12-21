use super::*;

#[test]
fn player_names_are_masked_longest_first_skipping_generic_words() {
    let names = vec!["ミナ".to_owned(), "ミナ・ハル".to_owned(), "あなた".to_owned(), "A".to_owned()];
    assert_eq!(mask_player_names("ミナ・ハルとミナ、あなたとA", &names), "<player>と<player>、あなたとA");
    assert_eq!(mask_player_names("変更なし", &[]), "変更なし");
}

#[test]
fn subtitle_memory_sends_only_new_translatable_lines() {
    let mut memory = SubtitleMemory::default();
    let screen = "＝＝＝＝＝\n[0] 戦う\n  HP 12/30\n123\n[0] 戦う";
    let fresh = memory.fresh_lines("ja", screen);
    assert_eq!(fresh, ["[0] 戦う", "  HP 12/30"], "frames and numbers are skipped, duplicates collapsed");
    memory.remember("ja", &fresh);
    assert!(memory.fresh_lines("ja", screen).is_empty(), "a redraw sends nothing");
    assert_eq!(memory.fresh_lines("ja", "[0] 戦う\n[1] 逃げる"), ["[1] 逃げる"]);
    assert_eq!(memory.fresh_lines("en", screen).len(), 2, "another language starts over");
}

#[test]
fn language_codes_map_to_names() {
    assert_eq!(language_name("ja"), "Japanese");
    assert_eq!(language_name("zh-TW"), "Traditional Chinese");
    assert_eq!(language_name("Esperanto"), "Esperanto");
}

#[test]
fn confirmation_registry_expires_and_evicts_tokens() {
    let hub = AiHub::default();
    let config = LlmConfig {
        base_url: "https://example.invalid/v1".into(), remote_policy: emuera_llm::RemotePolicy::ConfirmRemote,
        ..LlmConfig::default()
    };
    let request = ("test", "request", 1);
    let issue = |approval| {
        let Err(RemoteSendDenied::Confirmation(prompt)) = hub.authorize(&config, request, approval, "preview", "") else {
            panic!("expected a confirmation prompt");
        };
        prompt.confirm_token.unwrap()
    };
    let expired = issue(RemoteApproval::default());
    hub.confirmations.lock().unwrap().front_mut().unwrap().expires = Instant::now();
    let fresh = issue(RemoteApproval { allow_remote: true, confirm_token: Some(&expired) });
    assert_ne!(expired, fresh);

    for _ in 0..MAX_CONFIRMATIONS {
        issue(RemoteApproval::default());
    }
    assert_eq!(hub.confirmations.lock().unwrap().len(), MAX_CONFIRMATIONS);
    let after_eviction = issue(RemoteApproval { allow_remote: true, confirm_token: Some(&fresh) });
    assert_ne!(fresh, after_eviction);
    assert!(hub.authorize(&config, request, RemoteApproval {
        allow_remote: true, confirm_token: Some(&after_eviction),
    }, "preview", "").is_ok());
}

fn confirm_remote_configs() -> (LlmConfig, ComfyUiConfig) {
    let llm = LlmConfig {
        base_url: "https://llm.example.invalid/v1".into(),
        remote_policy: emuera_llm::RemotePolicy::ConfirmRemote,
        ..LlmConfig::default()
    };
    let comfy = ComfyUiConfig {
        enabled: true,
        base_url: "https://comfy.example.invalid:8188".into(),
        remote_policy: emuera_llm::RemotePolicy::ConfirmRemote,
        ..ComfyUiConfig::default()
    };
    (llm, comfy)
}

/// Runs the combined confirmation round trip and returns the bundled approval proof.
fn confirmed_bundle(hub: &AiHub, llm: &LlmConfig, comfy: &ComfyUiConfig, id: &str, epoch: u64) -> BundledAutoApproval {
    let req = ComfyGenerateRequest::default();
    let Err(RemoteSendDenied::Confirmation(prompt)) =
        hub.authorize_auto_comfyui(llm, comfy, id, epoch, None, &req, RemoteApproval::default())
    else {
        panic!("expected a combined confirmation prompt");
    };
    let token = prompt.confirm_token.unwrap();
    let approval = RemoteApproval { allow_remote: true, confirm_token: Some(&token) };
    let Ok(Some(bundled)) = hub.authorize_auto_comfyui(llm, comfy, id, epoch, None, &req, approval) else {
        panic!("confirmed combined run must return a proof");
    };
    bundled
}

#[test]
fn bundled_auto_approval_is_not_shared_by_request_id_and_epoch() {
    let hub = AiHub::default();
    let (llm, comfy) = confirm_remote_configs();
    let _bundled = confirmed_bundle(&hub, &llm, &comfy, "req-1", 7);
    // While the combined run holds its proof, an independent call with the same
    // `(request_id, epoch)` but no proof must still ask for its own confirmation.
    for feature in ["generate_scene_prompt", "comfyui_generate"] {
        assert!(matches!(
            hub.authorize(&llm, (feature, "req-1", 7), RemoteApproval::default(), "p", ""),
            Err(RemoteSendDenied::Confirmation(_))
        ), "{feature}");
        assert!(matches!(
            hub.authorize_comfyui(&comfy, (feature, "req-1", 7), RemoteApproval::default(), "p", ""),
            Err(RemoteSendDenied::Confirmation(_))
        ), "{feature}");
    }
}

#[test]
fn bundled_auto_approval_covers_only_its_two_steps_and_never_blocked_remote() {
    let hub = AiHub::default();
    let (llm, comfy) = confirm_remote_configs();
    let bundled = Some(confirmed_bundle(&hub, &llm, &comfy, "req-2", 3));
    for feature in ["generate_scene_prompt", "comfyui_generate"] {
        assert!(hub.authorize_with_bundled(&llm, (feature, "req-2", 3), RemoteApproval::default(), "p", "", bundled).is_ok(), "{feature}");
        assert!(hub.authorize_comfyui_with_bundled(&comfy, (feature, "other", 9), RemoteApproval::default(), "p", "", bundled).is_ok(), "{feature}");
    }
    for feature in ["explain_term", "script_image", "generate_comfyui_image_auto", "list_llm_models"] {
        assert!(matches!(
            hub.authorize_with_bundled(&llm, (feature, "req-2", 3), RemoteApproval::default(), "p", "", bundled),
            Err(RemoteSendDenied::Confirmation(_))
        ), "{feature}");
        assert!(matches!(
            hub.authorize_comfyui_with_bundled(&comfy, (feature, "req-2", 3), RemoteApproval::default(), "p", "", bundled),
            Err(RemoteSendDenied::Confirmation(_))
        ), "{feature}");
    }
    let blocked_llm = LlmConfig { remote_policy: emuera_llm::RemotePolicy::LocalOnly, ..llm.clone() };
    let blocked_comfy = ComfyUiConfig { remote_policy: emuera_llm::RemotePolicy::LocalOnly, ..comfy.clone() };
    for feature in ["generate_scene_prompt", "comfyui_generate"] {
        assert!(matches!(
            hub.authorize_with_bundled(&blocked_llm, (feature, "req-2", 3), RemoteApproval::default(), "p", "", bundled),
            Err(RemoteSendDenied::Blocked)
        ), "{feature}");
        assert!(matches!(
            hub.authorize_comfyui_with_bundled(&blocked_comfy, (feature, "req-2", 3), RemoteApproval::default(), "p", "", bundled),
            Err(RemoteSendDenied::Blocked)
        ), "{feature}");
    }
    // A local ComfyUI needs no confirmation, so no proof is handed out.
    let local = ComfyUiConfig { base_url: "http://127.0.0.1:8188".into(), ..comfy };
    let local_llm = LlmConfig { base_url: "http://127.0.0.1:1234/v1".into(), ..llm };
    assert!(matches!(
        hub.authorize_auto_comfyui(&local_llm, &local, "req-3", 1, None, &ComfyGenerateRequest::default(), RemoteApproval::default()),
        Ok(None)
    ));
}

#[tokio::test]
async fn duplicate_stream_does_not_emit_completion_for_active_request() {
    let hub = AiHub::default();
    let config = LlmConfig { enabled: true, ..LlmConfig::default() };
    let (_cancel, _active) = hub.register("active").unwrap();
    let request = AiRequest {
        config: &config, feature: "explain_term", id: "active", epoch: 0, allow_remote: false,
        confirm_token: None, context: "text", redact: &[], priority: LlmPriority::High, preemptible: false,
    };
    let outcome = hub.stream_text(&request, "explain", |_| panic!("duplicate emitted an event")).await;
    assert_eq!(outcome.error.as_deref(), Some(DUPLICATE_REQUEST));
}

/// Serves one canned HTTP response per connection, in order.
async fn spawn_canned_llm(responses: Vec<(&'static str, &'static str)>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for (status, body) in responses {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).await.unwrap_or(0);
                if n == 0 { break; }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf);
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end].lines()
                        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + length { break; }
                }
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    format!("http://{addr}/v1")
}

#[tokio::test]
async fn response_format_fallback_warning_is_kept_when_the_fallback_call_fails() {
    let base_url = spawn_canned_llm(vec![
        ("400 Bad Request", r#"{"error":{"message":"'response_format.type' must be 'text'"}}"#),
        ("401 Unauthorized", r#"{"error":{"message":"bad key"}}"#),
    ]).await;
    let hub = AiHub::default();
    let config = LlmConfig { enabled: true, base_url, model: "m".into(), ..LlmConfig::default() };
    let request = AiRequest {
        config: &config, feature: "draft_key_macro", id: "fallback-fails", epoch: 0, allow_remote: false,
        confirm_token: None, context: "text", redact: &[], priority: LlmPriority::High, preemptible: false,
    };
    let outcome = hub.structured(&request, "draft", json!({"type": "object"}), || None).await;
    assert!(!outcome.ok);
    assert_eq!(outcome.error_detail.as_ref().map(|d| d.kind), Some(emuera_llm::LlmErrorKind::Unauthorized));
    let codes = |warnings: &[UiMessage]| warnings.iter().map(|w| w.code.clone()).collect::<Vec<_>>();
    assert_eq!(codes(&outcome.warnings), ["llm.warning.response_format_fallback"]);
    let trace = hub.traces().pop().expect("a trace is recorded");
    assert_eq!(codes(&trace.warnings), ["llm.warning.response_format_fallback"]);
    assert!(trace.error.is_some());
}

struct TempCleanup(PathBuf);

impl Drop for TempCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_local_test_dir(tag: &str) -> TempCleanup {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "emuera-ai-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&root).unwrap();
    TempCleanup(root)
}

#[test]
fn resolve_comfy_temp_dir_distinguishes_cargo_target_from_portable_install() {
    let ws = make_local_test_dir("ws");
    fs::write(ws.0.join("Cargo.toml"), "[workspace]\n").unwrap();
    let app_data = ws.0.join("appdata");

    // target/release/emuera-tauri.exe -> workspace root/temp_images
    let rel_exe = ws.0.join("target").join("release").join("emuera-tauri.exe");
    let (primary, fallback) = resolve_comfy_temp_dir(Some(&rel_exe), Some(&app_data));
    assert_eq!(primary, Some(ws.0.join(COMFY_TEMP_DIR_NAME)));
    assert_eq!(fallback, Some(app_data.join(COMFY_TEMP_DIR_NAME)));

    // target/x86_64-pc-windows-msvc/debug/emuera-tauri.exe -> workspace root/temp_images
    let triple_exe = ws.0.join("target").join("x86_64-pc-windows-msvc").join("debug").join("emuera-tauri.exe");
    let (primary_triple, _) = resolve_comfy_temp_dir(Some(&triple_exe), Some(&app_data));
    assert_eq!(primary_triple, Some(ws.0.join(COMFY_TEMP_DIR_NAME)));

    // Portable folder without target/Cargo.toml -> exe folder/temp_images
    let portable_exe = ws.0.join("portable").join("emuera-tauri.exe");
    let (portable_primary, _) = resolve_comfy_temp_dir(Some(&portable_exe), Some(&app_data));
    assert_eq!(portable_primary, Some(ws.0.join("portable").join(COMFY_TEMP_DIR_NAME)));
}

#[test]
fn variant_folder_name_sanitizes_and_falls_back() {
    assert_eq!(variant_folder_name(Some(Path::new("games").join("喫茶ひだまり").as_path()), "Emuera"), "喫茶ひだまり");
    // Joined as text: `Path::join("a:b*c?d")` reads `a:` as a drive on Windows and replaces the path.
    let invalid = format!("games{}a:b*c?d", std::path::MAIN_SEPARATOR);
    assert_eq!(variant_folder_name(Some(Path::new(&invalid)), "Title"), "a_b_c_d");
    assert_eq!(variant_folder_name(Some(Path::new("games").join("CON").as_path()), "Title"), "_CON");
    assert_eq!(variant_folder_name(None, "My Variant"), "My Variant");
    assert_eq!(variant_folder_name(None, "Emuera"), "_default");
    assert_eq!(variant_folder_name(None, "..."), "_default");
}

#[test]
fn persist_comfy_temp_image_saves_under_variant_and_avoids_overwrite() {
    let root = make_local_test_dir("persist");
    let primary = root.0.join(COMFY_TEMP_DIR_NAME);
    let fallback = root.0.join("fallback_temp");
    let p1 = persist_comfy_temp_image(Some(&primary), Some(&fallback), "llm-demo", "panel", 42, "image/png", b"png-a").unwrap();
    let p2 = persist_comfy_temp_image(Some(&primary), Some(&fallback), "llm-demo", "panel", 42, "image/webp", b"webp-b").unwrap();
    assert_eq!(p1.parent(), Some(primary.join("llm-demo").as_path()));
    assert_ne!(p1, p2);
    assert_eq!(fs::read(&p1).unwrap(), b"png-a");
    assert_eq!(fs::read(&p2).unwrap(), b"webp-b");
    assert_eq!(p2.extension().and_then(|s| s.to_str()), Some("webp"));
    assert!(!fallback.exists());

    // Invalid root falls back cleanly to fallback_root
    let missing_as_file = root.0.join("blocker");
    fs::write(&missing_as_file, b"file").unwrap();
    let p3 = persist_comfy_temp_image(Some(&missing_as_file), Some(&fallback), "con", "script_HERO", 9, "image/jpeg", b"jpg-c").unwrap();
    assert_eq!(p3.parent(), Some(fallback.join("_con").as_path()));
    assert_eq!(fs::read(&p3).unwrap(), b"jpg-c");
}

#[test]
fn rotate_comfy_temp_dir_prunes_oldest_and_respects_keep_file_and_non_images() {
    let root = make_local_test_dir("rotate");
    let dir = root.0.join("variant");
    fs::create_dir_all(dir.join("sub")).unwrap();
    let f1 = dir.join("20260101_000001_000_panel_seed1.png");
    let f2 = dir.join("20260101_000002_000_panel_seed2.png");
    let f3 = dir.join("20260101_000003_000_panel_seed3.webp");
    let note = dir.join("notes.txt");
    fs::write(&f1, vec![1u8; 600_000]).unwrap();
    fs::write(&f2, vec![2u8; 600_000]).unwrap();
    fs::write(&f3, vec![3u8; 600_000]).unwrap();
    fs::write(&note, b"keep-me").unwrap();

    // 0/0 disables rotation
    assert_eq!(rotate_comfy_temp_dir(&dir, None, 0, 0), 0);
    assert!(f1.exists() && f2.exists() && f3.exists());

    // Keep-file protection: even if f1 is marked keep, f2 is deleted to reach 2 files
    assert_eq!(rotate_comfy_temp_dir(&dir, Some(&f1), 2, 0), 1);
    assert!(f1.exists() && !f2.exists() && f3.exists() && note.exists() && dir.join("sub").is_dir());

    // Size cap: 1 MB allows only 1 of the two 600 KB images
    assert_eq!(rotate_comfy_temp_dir(&dir, Some(&f3), 0, 1), 1);
    assert!(!f1.exists() && f3.exists() && note.exists());
}

fn detail(kind: LlmErrorKind) -> UiErrorDetail {
    UiErrorDetail { kind, message: UiMessage::new("x", Vec::new(), "x"), recovery: None, retryable: true }
}

#[test]
fn circuit_opens_after_three_transient_failures_and_resets() {
    let hub = AiHub::default();
    hub.record_circuit(Err(&detail(LlmErrorKind::ConnectionRefused)));
    hub.record_circuit(Err(&detail(LlmErrorKind::Timeout)));
    assert!(!hub.circuit_paused());
    hub.record_circuit(Err(&detail(LlmErrorKind::InvalidConfig)));
    assert_eq!(hub.circuit_status().consecutive_failures, 2, "config errors do not count");
    hub.record_circuit(Err(&detail(LlmErrorKind::ServerError)));
    let status = hub.circuit_status();
    assert!(status.paused);
    assert_eq!(status.threshold, CIRCUIT_FAILURE_THRESHOLD);
    assert_eq!(status.last_error.unwrap().kind, LlmErrorKind::ServerError);
    let reset = hub.reset_circuit();
    assert!(!reset.paused);
    assert_eq!(reset.consecutive_failures, 0);
    hub.record_circuit(Err(&detail(LlmErrorKind::Http)));
    hub.record_circuit(Ok(()));
    assert_eq!(hub.circuit_status().consecutive_failures, 0);
}

#[test]
fn diagnostic_instruction_follows_ui_language() {
    assert!(diagnostic_instruction(None).contains("in Japanese"));
    assert!(diagnostic_instruction(Some("en")).contains("in English"));
    assert!(diagnostic_instruction(Some("zh-TW")).contains("in Traditional Chinese"));
    assert!(diagnostic_instruction(Some("ko")).contains("in Korean"));
    let instruction = diagnostic_instruction(Some("en"));
    assert!(instruction.contains("{file, line_start, line_end, original, replacement}"), "{instruction}");
    assert!(instruction.contains("emuera-rs") && instruction.contains("verbatim"));
    assert!(instruction.contains("PRINTFORM*/DATAFORM") && instruction.contains("unclosed %"));
}

#[test]
fn structured_max_tokens_applies_floor_and_keeps_higher_user_values() {
    let mut cfg = LlmConfig { max_tokens: Some(512), reasoning_effort: Some(ReasoningEffort::None), ..LlmConfig::default() };
    assert_eq!(structured_max_tokens(&cfg, 1024, 2048), Some(1024));
    assert_eq!(structured_max_tokens(&cfg, 2048, 4096), Some(2048));
    cfg.reasoning_effort = Some(ReasoningEffort::Low);
    assert_eq!(structured_max_tokens(&cfg, 1024, 2048), Some(2048));
    assert_eq!(structured_max_tokens(&cfg, 2048, 4096), Some(4096));
    cfg.max_tokens = Some(8192);
    assert_eq!(structured_max_tokens(&cfg, 2048, 4096), Some(8192));
}

#[test]
fn diagnostic_schema_is_strict_and_lists_every_model_field() {
    let schema = diagnostic_schema();
    let required: Vec<_> = schema["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    let properties = schema["properties"].as_object().unwrap();
    assert_eq!(required.len(), properties.len());
    assert!(required.iter().all(|name| properties.contains_key(*name)));
    assert!(!properties.contains_key("verified_edits") && !properties.contains_key("unified_diff"));
    assert_eq!(schema["properties"]["edits"]["items"]["additionalProperties"], json!(false));
    assert_eq!(schema["properties"]["fix_location"]["enum"], json!(["script", "config", "engine", "ignorable"]));
}

#[test]
fn diagnostic_explanation_tolerates_missing_or_odd_new_fields() {
    // The pre-1-B shape (json-mode fallback models may still answer like this).
    let old: DiagnosticExplanation = serde_json::from_value(json!({
        "summary": "s", "root_cause": "r", "patch_snippet": "PRINTL x", "cautions": [],
    })).unwrap();
    assert_eq!((old.fix_location, old.confidence), (FixLocation::Script, Confidence::Low));
    assert!(old.edits.is_empty() && old.verified_edits.is_empty() && old.unified_diff.is_empty());
    assert_eq!(old.patch_snippet, "PRINTL x");

    let mut odd: DiagnosticExplanation = serde_json::from_value(json!({
        "summary": "s", "root_cause": "r", "cautions": [], "fix_location": "Engine", "confidence": "very",
        "edits": [{"file": "ERB/A.ERB", "line_start": 3, "line_end": 3, "original": "X", "replacement": "Y"}, "bogus"],
        "verified_edits": [], "unified_diff": "forged",
    })).unwrap();
    assert_eq!((odd.fix_location, odd.confidence, odd.edits.len()), (FixLocation::Engine, Confidence::Low, 1));
    odd.normalize();
    assert!(odd.edits.is_empty(), "engine answers never carry edits");
    assert!(odd.unified_diff.is_empty(), "backend-only fields are cleared");

    let mut script: DiagnosticExplanation = serde_json::from_value(json!({
        "summary": "s", "root_cause": "r", "patch_snippet": "free text", "cautions": [], "fix_location": "script",
        "confidence": "high", "edits": [{"file": "ERB/A.ERB", "line_start": 3, "line_end": 3, "original": "X", "replacement": "Y"}],
        "extra": null, "edits_extra": 1,
    })).unwrap();
    script.normalize();
    assert_eq!(script.confidence, Confidence::High);
    assert_eq!(script.patch_snippet, "--- a/ERB/A.ERB\n+++ b/ERB/A.ERB\n@@ -3,1 +3,1 @@\n-X\n+Y\n");
    let serialized = serde_json::to_value(&script).unwrap();
    assert_eq!(serialized["fix_location"], json!("script"));
    assert_eq!(serialized["edits"][0]["line_start"], json!(3));
}

#[test]
fn redact_detail_masks_secrets_in_params_and_fallback() {
    let detail = classify_llm_error(&LlmError::Api { status: 401, message: "bad key sk-abc".into() });
    let masked = redact_detail(detail, &["sk-abc"]);
    assert!(masked.message.params.iter().all(|p| !p.contains("sk-abc")));
    assert!(!masked.message.fallback_ja.contains("sk-abc"));
}

#[test]
fn warning_summary_groups_runtime_and_trace_warnings_with_trace_cap() {
    let hub = AiHub::default();
    let warning = UiMessage::new("llm.memory.parse_failed", vec!["a.json".into()], "LLM メモリが壊れています");
    hub.record_runtime_warnings(&[warning.clone(), warning]);
    for i in 0..(MAX_TRACES + 5) {
        hub.push_trace(LlmTraceEntry {
            request_id: format!("r{i}"), feature: "translate".into(), profile: None, model: String::new(), is_remote: false,
            prompt_summary: String::new(), raw_snippet: String::new(), validated_snippet: String::new(), elapsed_ms: 0,
            fallback_reason: None, epoch: 0, error: Some(format!("timeout {i}")),
            warnings: vec![UiMessage::new("llm.warning.output_truncated", Vec::new(), "打ち切り")], error_detail: None,
            prompt_tokens: None, completion_tokens: None, tokens_per_sec: None,
        });
    }
    assert_eq!(hub.traces().len(), MAX_TRACES);
    let summary = hub.warning_summary();
    assert_eq!(summary.total, 2 + MAX_TRACES * 2);
    assert_eq!(summary.groups.len(), 3);
    assert!(summary.groups.iter().any(|g| g.source == "llm_memory" && g.count == 2));
    assert!(summary.groups.iter().any(|g| g.level == "Error" && g.count == MAX_TRACES));
}

#[test]
fn stale_circuit_generation_is_ignored_after_reset() {
    let hub = AiHub::default();
    let stale_gen = hub.circuit_generation();
    hub.record_circuit_for_generation(stale_gen, Err(&detail(LlmErrorKind::Timeout)));
    assert_eq!(hub.circuit_status().consecutive_failures, 1);

    let reset = hub.reset_circuit();
    assert_eq!(reset.consecutive_failures, 0);
    let active_gen = hub.circuit_generation();
    assert_ne!(active_gen, stale_gen);

    for _ in 0..CIRCUIT_FAILURE_THRESHOLD {
        hub.record_circuit_for_generation(stale_gen, Err(&detail(LlmErrorKind::ServerError)));
    }
    assert_eq!(hub.circuit_status().consecutive_failures, 0, "stale failures must not affect reset circuit");
    assert!(!hub.circuit_paused());

    hub.record_circuit_for_generation(active_gen, Err(&detail(LlmErrorKind::ServerError)));
    assert_eq!(hub.circuit_status().consecutive_failures, 1);
}

#[tokio::test]
async fn cancelled_infer_preserves_warnings_in_outcome_and_trace() {
    let hub = AiHub::default();
    let config = LlmConfig { enabled: true, ..LlmConfig::default() };
    let request = AiRequest {
        config: &config, feature: "draft_key_macro", id: "cancelled-fallback", epoch: 0, allow_remote: false,
        confirm_token: None, context: "text", redact: &[], priority: LlmPriority::High, preemptible: false,
    };
    let outcome = hub.infer(&request, "draft", |_client, _req, cancel| async move {
        cancel.cancel();
        let warnings = vec![LlmWarning::new(
            emuera_llm::LlmWarningKind::ResponseFormatFallback,
            "fallback before cancel",
        )];
        Err::<Inference<serde_json::Value>, _>(InferError::with_warnings(LlmError::Http("aborted".into()), warnings))
    }).await;
    assert!(outcome.cancelled);
    assert_eq!(outcome.warnings.len(), 1);
    assert_eq!(outcome.warnings[0].code, "llm.warning.response_format_fallback");
    let trace = hub.traces().pop().expect("cancelled trace is recorded");
    assert_eq!(trace.warnings.len(), 1);
    assert_eq!(trace.warnings[0].code, "llm.warning.response_format_fallback");
}

#[test]
fn compute_tokens_per_sec_handles_zero_and_valid_values() {
    use super::infer::compute_tokens_per_sec;
    assert_eq!(compute_tokens_per_sec(0, 100), None);
    assert_eq!(compute_tokens_per_sec(50, 0), None);
    let tps = compute_tokens_per_sec(100, 2000).unwrap();
    assert!((tps - 50.0).abs() < 0.01, "{tps}");
}

#[test]
fn trace_entry_deserializes_legacy_json_without_usage_fields() {
    let legacy = r#"{
        "request_id": "r1",
        "feature": "translate",
        "profile": null,
        "model": "m",
        "is_remote": false,
        "prompt_summary": "",
        "raw_snippet": "",
        "validated_snippet": "",
        "elapsed_ms": 120,
        "fallback_reason": null,
        "epoch": 1,
        "error": null
    }"#;
    let entry: LlmTraceEntry = serde_json::from_str(legacy).unwrap();
    assert_eq!(entry.prompt_tokens, None);
    assert_eq!(entry.completion_tokens, None);
    assert_eq!(entry.tokens_per_sec, None);
    assert_eq!(entry.elapsed_ms, 120);
}
