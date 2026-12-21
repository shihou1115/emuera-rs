use super::*;

impl AiHub {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn authorize_decision(
        &self,
        decision: SendDecision,
        request: (&str, &str, u64),
        approval: RemoteApproval<'_>,
        payload_binding: &str,
        model: &str,
        api_key: &str,
        bundled: Option<BundledAutoApproval>,
    ) -> Result<(), RemoteSendDenied> {
        let (endpoint, preview) = match decision {
            SendDecision::Allowed => return Ok(()),
            SendDecision::BlockedRemote { .. } => return Err(RemoteSendDenied::Blocked),
            SendDecision::NeedsConfirmation { endpoint, preview } => (endpoint, preview),
        };
        // Only the two steps of a confirmed combined run may skip their own confirmation.
        if bundled.is_some() && matches!(request.0, "generate_scene_prompt" | "comfyui_generate") {
            return Ok(());
        }
        let endpoint = tauri::Url::parse(&endpoint).map_or(endpoint, |url| url.to_string());
        let binding = self.confirmation_hasher.hash_one((
            request, &endpoint, &preview, payload_binding, model, api_key,
        ));
        let now = Instant::now();
        let mut pending = self.confirmations.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|entry| entry.expires > now);
        if approval.allow_remote
            && let Some(token) = approval.confirm_token
            && let Some(index) = pending.iter().position(|entry| entry.token == token && entry.binding == binding)
        {
            pending.remove(index);
            return Ok(());
        }
        let token = loop {
            match new_confirmation_token() {
                Ok(token) if !pending.iter().any(|entry| entry.token == token) => break token,
                Ok(_) => continue,
                Err(error) => return Err(RemoteSendDenied::Error(error.to_string())),
            }
        };
        if pending.len() == MAX_CONFIRMATIONS {
            pending.pop_front();
        }
        pending.push_back(PendingConfirmation { token: token.clone(), expires: now + CONFIRMATION_TTL, binding });
        Err(RemoteSendDenied::Confirmation(RemoteConfirmationPrompt {
            endpoint: redact_prompt(&endpoint, &[api_key]), preview, confirm_token: Some(token),
        }))
    }

    pub(crate) fn authorize(
        &self, config: &LlmConfig, request: (&str, &str, u64), approval: RemoteApproval<'_>,
        preview: &str, payload_binding: &str,
    ) -> Result<(), RemoteSendDenied> {
        self.authorize_with_bundled(config, request, approval, preview, payload_binding, None)
    }

    pub(crate) fn authorize_with_bundled(
        &self, config: &LlmConfig, request: (&str, &str, u64), approval: RemoteApproval<'_>,
        preview: &str, payload_binding: &str, bundled: Option<BundledAutoApproval>,
    ) -> Result<(), RemoteSendDenied> {
        self.authorize_decision(
            evaluate_send_policy(config, false, preview),
            request,
            approval,
            payload_binding,
            &config.model,
            &config.api_key,
            bundled,
        )
    }

    pub(crate) fn authorize_comfyui(
        &self, config: &ComfyUiConfig, request: (&str, &str, u64), approval: RemoteApproval<'_>,
        preview: &str, payload_binding: &str,
    ) -> Result<(), RemoteSendDenied> {
        self.authorize_comfyui_with_bundled(config, request, approval, preview, payload_binding, None)
    }

    pub(crate) fn authorize_comfyui_with_bundled(
        &self, config: &ComfyUiConfig, request: (&str, &str, u64), approval: RemoteApproval<'_>,
        preview: &str, payload_binding: &str, bundled: Option<BundledAutoApproval>,
    ) -> Result<(), RemoteSendDenied> {
        let model_key = format!(
            "{:?}|{}|{}|{}|{}|{}",
            config.loader_mode,
            config.checkpoint,
            config.unet_name,
            config.clip_name,
            config.clip_name2,
            config.vae_name,
        );
        self.authorize_decision(
            evaluate_comfyui_send_policy(config, false, preview),
            request,
            approval,
            payload_binding,
            &model_key,
            &config.api_key,
            bundled,
        )
    }

    /// Authorizes a combined `auto_prompt` + ComfyUI generation flow with a single confirmation
    /// token when ComfyUI (with or without LLM) requires remote confirmation, preventing token
    /// conflict and infinite approval loops between the two remote steps.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn authorize_auto_comfyui(
        &self,
        llm_cfg: &LlmConfig,
        comfy_cfg: &ComfyUiConfig,
        request_id: &str,
        epoch: u64,
        instruction: Option<&str>,
        req: &ComfyGenerateRequest,
        approval: RemoteApproval<'_>,
    ) -> Result<Option<BundledAutoApproval>, RemoteSendDenied> {
        let profile = if llm_cfg.profile_override("image_prompt").is_some() {
            Some("image_prompt")
        } else if llm_cfg.profile_override("structured_json").is_some() {
            Some("structured_json")
        } else {
            None
        };
        let resolved_llm = llm_cfg.resolve_profile(profile);
        let llm_decision = evaluate_send_policy(&resolved_llm, false, "");
        let comfy_decision = evaluate_comfyui_send_policy(comfy_cfg, false, "");
        if matches!(llm_decision, SendDecision::BlockedRemote { .. })
            || matches!(comfy_decision, SendDecision::BlockedRemote { .. })
        {
            return Err(RemoteSendDenied::Blocked);
        }
        let SendDecision::NeedsConfirmation { endpoint: comfy_endpoint, .. } = comfy_decision else {
            return Ok(None);
        };
        let secrets = [
            llm_cfg.api_key.as_str(),
            resolved_llm.api_key.as_str(),
            comfy_cfg.api_key.as_str(),
        ];
        let comfy_ep_redacted = crate::diag_report::redact_credentials(&comfy_endpoint, &secrets);
        let (combined_endpoint, preview) = match llm_decision {
            SendDecision::NeedsConfirmation { endpoint: llm_endpoint, .. } => {
                let llm_ep_redacted = crate::diag_report::redact_credentials(&llm_endpoint, &secrets);
                (
                    format!("{llm_ep_redacted} → {comfy_ep_redacted}"),
                    format!(
                        "場面ログからプロンプトを生成し、ComfyUI で画像を生成します。\nLLM: {llm_ep_redacted}\nComfyUI: {comfy_ep_redacted}"
                    ),
                )
            }
            _ => (
                comfy_ep_redacted.clone(),
                format!(
                    "場面ログからプロンプトを生成し、ComfyUI で画像を生成します。\nComfyUI: {comfy_ep_redacted}"
                ),
            ),
        };
        let binding = json!([
            instruction.unwrap_or_default(),
            req.negative,
            req.width,
            req.height,
            req.steps,
            req.cfg,
            req.seed,
            resolved_llm.base_url,
            resolved_llm.model,
            comfy_cfg.base_url,
            comfy_cfg.checkpoint,
            comfy_cfg.workflow_json,
            comfy_cfg.loras,
        ])
        .to_string();
        let combined_model = format!("{}|{}", resolved_llm.model, comfy_cfg.checkpoint);
        let combined_key = format!("{}|{}", resolved_llm.api_key, comfy_cfg.api_key);
        self.authorize_decision(
            SendDecision::NeedsConfirmation {
                endpoint: combined_endpoint,
                preview,
            },
            ("generate_comfyui_image_auto", request_id, epoch),
            approval,
            &binding,
            &combined_model,
            &combined_key,
            None,
        )?;
        Ok(Some(BundledAutoApproval(())))
    }

    pub fn get_comfy_image(&self, id: &str) -> Option<(Vec<u8>, String)> {
        self.comfy_images.lock().unwrap_or_else(|e| e.into_inner()).get(id)
    }

    pub fn list_comfy_images(&self) -> Vec<ComfyImageResult> {
        self.comfy_images.lock().unwrap_or_else(|e| e.into_inner()).list()
    }

    pub fn clear_comfy_images(&self) {
        self.comfy_images.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn set_comfy_temp_dirs(&self, primary: Option<PathBuf>, fallback: Option<PathBuf>) {
        *self.comfy_temp_dirs.lock().unwrap_or_else(|e| e.into_inner()) = (primary, fallback);
    }

    pub fn set_appearance_dir(&self, dir: Option<PathBuf>) {
        *self.appearance_dir.lock().unwrap_or_else(|e| e.into_inner()) = dir;
    }

    pub(super) fn appearance_path(&self, variant: &str) -> Option<PathBuf> {
        let dir = self.appearance_dir.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        Some(emuera_llm::AppearanceBook::file_path(&dir, variant))
    }

    /// The saved appearance tags for `variant`; unreadable or missing files read as empty.
    pub fn appearance_book(&self, variant: &str) -> emuera_llm::AppearanceBook {
        let _guard = self.appearance_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.appearance_path(variant)
            .and_then(|path| emuera_llm::AppearanceBook::load(&path).ok())
            .unwrap_or_default()
    }

    /// Saves one character's tags (empty removes them) and returns the cleaned tags.
    pub fn save_appearance(&self, variant: &str, name: &str, tags: &str) -> Result<String, String> {
        let _guard = self.appearance_lock.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.appearance_path(variant).ok_or("外見タグの保存先が設定されていません。")?;
        let mut book = emuera_llm::AppearanceBook::load(&path)
            .map_err(|e| format!("外見タグのファイルを読み込めません ({}): {e}", path.display()))?;
        book.set(name, tags);
        book.save(&path).map_err(|e| format!("外見タグを保存できません ({}): {e}", path.display()))?;
        Ok(book.get(name).unwrap_or_default().to_owned())
    }

    pub(super) fn danbooru_path(&self) -> Option<PathBuf> {
        let dir = self.appearance_dir.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        Some(emuera_llm::DanbooruDict::file_path(&dir))
    }

    /// The local Danbooru dictionary; unreadable or missing files read as empty.
    pub fn danbooru_dict(&self) -> emuera_llm::DanbooruDict {
        let _guard = self.danbooru_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.danbooru_path()
            .and_then(|path| emuera_llm::DanbooruDict::load(&path).ok())
            .unwrap_or_default()
    }

    /// Loads, changes and saves the Danbooru dictionary under one lock.
    pub fn update_danbooru_dict<T>(&self, change: impl FnOnce(&mut emuera_llm::DanbooruDict) -> T) -> Result<T, String> {
        let _guard = self.danbooru_lock.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.danbooru_path().ok_or("Danbooru 辞書の保存先が設定されていません。")?;
        let mut dict = emuera_llm::DanbooruDict::load(&path)
            .map_err(|e| format!("Danbooru 辞書を読み込めません ({}): {e}", path.display()))?;
        let out = change(&mut dict);
        dict.save(&path).map_err(|e| format!("Danbooru 辞書を保存できません ({}): {e}", path.display()))?;
        Ok(out)
    }

    /// Marks a bulk prefetch as running and returns its cancel flag; `None` if one already runs.
    pub fn begin_danbooru_prefetch(&self) -> Option<std::sync::Arc<std::sync::atomic::AtomicBool>> {
        let mut slot = self.danbooru_prefetch.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return None;
        }
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        *slot = Some(flag.clone());
        Some(flag)
    }

    pub fn end_danbooru_prefetch(&self) {
        *self.danbooru_prefetch.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn danbooru_prefetch_running(&self) -> bool {
        self.danbooru_prefetch.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Asks the running bulk prefetch to stop; false when none runs.
    pub fn cancel_danbooru_prefetch(&self) -> bool {
        match &*self.danbooru_prefetch.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(flag) => {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn save_temp_comfy_image(
        &self,
        variant: &str,
        tag: &str,
        seed: u64,
        mime_type: &str,
        bytes: &[u8],
        temp_max_files: u32,
        temp_max_mb: u32,
    ) -> Option<PathBuf> {
        let (primary, fallback) = self
            .comfy_temp_dirs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let saved = persist_comfy_temp_image(
            primary.as_deref(),
            fallback.as_deref(),
            variant,
            tag,
            seed,
            mime_type,
            bytes,
        )?;
        if (temp_max_files > 0 || temp_max_mb > 0)
            && let Some(dir) = saved.parent()
        {
            rotate_comfy_temp_dir(dir, Some(&saved), temp_max_files, temp_max_mb);
        }
        Some(saved)
    }

    /// Creates and returns the active ComfyUI temporary image folder (variant subfolder when
    /// `variant` is provided), falling back from `primary` to `fallback`.
    pub fn resolve_active_comfy_temp_dir(&self, variant: Option<&str>) -> Option<PathBuf> {
        let (primary, fallback) = self
            .comfy_temp_dirs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut roots = Vec::with_capacity(2);
        if let Some(p) = primary {
            roots.push(p);
        }
        if let Some(f) = fallback
            && !roots.contains(&f)
        {
            roots.push(f);
        }
        for root in roots {
            let dir = match variant.map(|v| sanitize_path_segment(v, 64)).filter(|s| !s.is_empty()) {
                Some(safe) => root.join(safe),
                None => root,
            };
            if fs::create_dir_all(&dir).is_ok() {
                return Some(dir);
            }
        }
        None
    }

    pub fn cancel(&self, id: &str) -> bool { self.registry.cancel(id) }

    /// Sends a 1-token request so a local server loads the model before the first AI feature
    /// needs it. Low priority and preemptible: any real request takes the GPU first.
    pub async fn warmup(&self, config: &LlmConfig) {
        if !config.enabled || !config.warmup_on_load || !config.is_loopback() || config.model.trim().is_empty() {
            return;
        }
        let cancel = CancelToken::new();
        let Ok(_permit) = self.scheduler.acquire(true, LlmPriority::Low, Some(&cancel), true).await else { return };
        let Ok(client) = LlmClient::new(config.clone()) else { return };
        let mut request = ChatRequest::new(vec![ChatMessage::user("ok")]);
        request.max_tokens = Some(1);
        let _ = client.chat_cancellable(request, Some(&cancel)).await;
    }

    pub fn set_player_names(&self, names: Vec<String>) {
        *self.player_names.lock().unwrap_or_else(|e| e.into_inner()) = names;
    }

    /// `text` with the player's names masked when the config asks for it.
    pub(super) fn mask_player(&self, config: &LlmConfig, text: &str) -> String {
        if !config.mask_sensitive {
            return text.to_owned();
        }
        mask_player_names(text, &self.player_names.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(crate) fn register<'a>(&'a self, id: &'a str) -> Option<(CancelToken, RegisteredRequest<'a>)> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if !active.insert(id.to_owned()) {
            return None;
        }
        let token = self.registry.register(id);
        Some((token.clone(), RegisteredRequest { hub: self, id, token }))
    }

    pub fn traces(&self) -> Vec<LlmTraceEntry> {
        self.traces.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
    }

    pub(super) fn push_trace(&self, trace: LlmTraceEntry) {
        let mut traces = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        traces.push_front(trace);
        traces.truncate(MAX_TRACES);
    }

    pub fn circuit_status(&self) -> LlmCircuitStatus {
        self.circuit.lock().unwrap_or_else(|e| e.into_inner()).status.clone()
    }

    pub fn circuit_paused(&self) -> bool {
        self.circuit.lock().unwrap_or_else(|e| e.into_inner()).status.paused
    }

    pub fn circuit_generation(&self) -> u64 {
        self.circuit.lock().unwrap_or_else(|e| e.into_inner()).generation
    }

    /// Closes the consecutive-failure circuit breaker so background requests resume, advancing its
    /// generation so stale in-flight outcomes started before reset cannot re-open it.
    pub fn reset_circuit(&self) -> LlmCircuitStatus {
        let mut circuit = self.circuit.lock().unwrap_or_else(|e| e.into_inner());
        circuit.generation = circuit.generation.wrapping_add(1);
        circuit.status = LlmCircuitStatus { threshold: CIRCUIT_FAILURE_THRESHOLD, ..LlmCircuitStatus::default() };
        circuit.status.clone()
    }

    /// Records the result of an LLM request: a success closes the breaker, a transient/offline
    /// failure counts toward it, other failures (bad config, schema errors, …) leave it as is.
    pub fn record_circuit(&self, result: Result<(), &UiErrorDetail>) {
        let mut circuit = self.circuit.lock().unwrap_or_else(|e| e.into_inner());
        update_circuit_status(&mut circuit.status, result);
    }

    /// Like [`Self::record_circuit`], ignoring outcomes whose request began before a circuit reset.
    pub fn record_circuit_for_generation(&self, expected_generation: u64, result: Result<(), &UiErrorDetail>) {
        let mut circuit = self.circuit.lock().unwrap_or_else(|e| e.into_inner());
        if circuit.generation != expected_generation {
            return;
        }
        update_circuit_status(&mut circuit.status, result);
    }

    /// Keeps `.llm_mem.json` warnings taken from the game process for the warning summary.
    pub fn record_runtime_warnings(&self, warnings: &[UiMessage]) {
        let mut stored = self.runtime_warnings.lock().unwrap_or_else(|e| e.into_inner());
        for warning in warnings {
            if stored.len() == MAX_RUNTIME_WARNINGS {
                stored.pop_front();
            }
            stored.push_back(warning.clone());
        }
    }

    /// Groups runtime sidecar warnings, trace warnings and trace errors.
    pub fn warning_summary(&self) -> WarningSummary {
        let mut items: Vec<WarningInput> = self.runtime_warnings.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .map(|message| WarningInput { level: "Warn".into(), message: message.fallback_ja.clone(),
                source: Some("llm_memory".into()), position: message.params.first().cloned() })
            .collect();
        for trace in self.traces.lock().unwrap_or_else(|e| e.into_inner()).iter().rev() {
            items.extend(trace.warnings.iter().map(|warning| WarningInput {
                level: "Warn".into(), message: warning.fallback_ja.clone(), source: Some(trace.feature.clone()), position: None,
            }));
            if let Some(error) = &trace.error {
                let message = trace.error_detail.as_ref().map_or_else(|| error.clone(), |detail| detail.message.fallback_ja.clone());
                items.push(WarningInput { level: "Error".into(), message, source: Some(trace.feature.clone()), position: None });
            }
        }
        WarningSummary { total: items.len(), groups: group_warnings(&items) }
    }
}
