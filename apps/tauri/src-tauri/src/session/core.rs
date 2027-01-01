use std::{collections::BTreeSet, fs, path::{Path, PathBuf}, time::{Duration, Instant, SystemTime}};

use emuera_console::{CbgViewSnapshot, FrontendEvent, SoundCommand};
use emuera_core::{Config, ScriptPosition, Warning, decode_era_bytes, encode_era_str};
use emuera_core::key_macro::{KeyMacroStore, MAX_FKEY, MAX_GROUP};
use emuera_runtime::{HeadlessConsole, InputRequest, InputResponse, InputType, Process, RunOutcome, RuntimeGame, SystemStateCode};
use emuera_runtime::HotReloadOutcome;
use crate::erb_reload::{ReloadErbMode, ReloadErbReport, ReloadErbResult, ReloadFallbackReason, ReloadOutcome, saturating_u32};

use super::*;

impl AppSession {
    pub fn new() -> Self { Self::default() }

    pub(crate) fn set_error(&mut self, msg: impl Into<String>) {
        self.error = Some(msg.into());
    }

    pub(crate) fn recover_from_panic(&mut self, message: &str) -> Self {
        self.advance_epoch();
        let mut recovered = Self {
            session_epoch: self.session_epoch, llm_enabled: self.llm_enabled, comfyui_enabled: self.comfyui_enabled,
            debug_mode: self.debug_mode, save_dir: self.save_dir.clone(), ..Self::default()
        };
        recovered.set_error(message);
        recovered
    }

    pub fn from_startup(args: StartupArgs) -> Self {
        Self::from_startup_with_ai(args, false, false)
    }

    pub(crate) fn from_startup_with_ai(args: StartupArgs, llm_enabled: bool, comfyui_enabled: bool) -> Self {
        let mut session = Self { llm_enabled, comfyui_enabled, debug_mode: args.debug_mode, save_dir: args.save_dir.clone(), ..Self::default() };
        session.load_startup_game(args);
        session
    }

    pub(crate) fn load_startup_game(&mut self, args: StartupArgs) {
        if let Some(game_dir) = args.game_dir {
            self.load_game(game_dir, args.save_dir, args.debug_mode);
        }
    }

    pub fn process_mut(&mut self) -> Option<&mut Process> { self.process.as_mut() }

    pub(super) fn config(&self) -> Config {
        self.process.as_ref().map(|p| p.game().config.clone()).unwrap_or_default()
    }

    pub(super) fn effective_client_size(&self) -> (i32, i32) {
        let c = self.config();
        (self.client_width.unwrap_or(c.window_x), self.client_height.unwrap_or(c.window_y))
    }

    pub(super) fn current_asset_version(&self) -> u64 {
        let content_rev = self.process.as_ref().map_or(0, |p| p.contents().asset_revision());
        self.load_seq.saturating_mul(1_000_000).saturating_add(content_rev)
    }

    pub(super) fn pending(&self) -> Option<InputRequest> {
        if self.quit { return None; }
        self.process.as_ref()?.pending_input().cloned()
    }

    pub fn set_llm_enabled(&mut self, enabled: bool) {
        self.llm_enabled = enabled;
        if let Some(process) = self.process.as_mut() {
            process.set_llm_ready(enabled);
        }
    }

    pub fn set_comfyui_enabled(&mut self, enabled: bool) {
        self.comfyui_enabled = enabled;
        if let Some(process) = self.process.as_mut() {
            process.set_comfyui_ready(enabled);
        }
    }

    pub fn snapshot_async_llm(&self) -> Option<(u64, emuera_runtime::AsyncLlmRequest)> {
        Some((self.session_epoch, self.process.as_ref()?.pending_async()?.clone()))
    }

    pub fn has_async_llm(&self, epoch: u64, request_id: u64) -> bool {
        self.session_epoch == epoch && self.process.as_ref().and_then(Process::pending_async)
            .is_some_and(|req| req.request_id == request_id)
    }

    pub fn push_async_llm_chunk(&mut self, epoch: u64, request_id: u64, chunk: &str) -> bool {
        self.has_async_llm(epoch, request_id) && self.process.as_mut()
            .is_some_and(|process| process.append_async_stream_chunk(request_id, chunk))
    }

    pub fn apply_async_llm(&mut self, epoch: u64, response: emuera_runtime::AsyncLlmResponse) -> Option<StepBatch> {
        if !self.has_async_llm(epoch, response.request_id) || !self.process.as_mut()
            .is_some_and(|process| process.submit_async_llm_result(response))
        {
            return None;
        }
        Some(self.continue_run())
    }

    pub(super) fn pending_async_view(&self) -> Option<PendingAsyncLlm> {
        use emuera_runtime::AsyncLlmKind;
        let request = self.process.as_ref()?.pending_async()?;
        let (kind, prompt) = match &request.kind {
            AsyncLlmKind::Chat { prompt, .. } => ("chat", prompt),
            AsyncLlmKind::Stream { prompt, .. } => ("stream", prompt),
            AsyncLlmKind::Json { prompt, .. } => ("json", prompt),
            AsyncLlmKind::MemorySearch { query, .. } => ("memory_search", query),
            AsyncLlmKind::ImageGen { prompt, .. } => ("image_gen", prompt),
        };
        Some(PendingAsyncLlm {
            request_id: request.request_id,
            kind: kind.into(),
            prompt_preview: prompt.chars().take(160).collect(),
            stream: kind == "stream",
        })
    }

    pub(super) fn storage_root(&self) -> SessionResult<&Path> {
        self.save_dir.as_deref().or(self.game_dir.as_deref()).ok_or_else(|| "No game directory".into())
    }

    pub fn load_seq(&self) -> u64 { self.load_seq }

    /// The script's SETTITLE, else GAMEBASE.CSV's window title (C# `MainWindow.Text =
    /// GameBase.ScriptWindowTitle` at startup), else "Emuera".
    pub(super) fn window_title(&self) -> String {
        let Some(process) = self.process.as_ref() else { return "Emuera".into(); };
        process.console().window_title().map(str::to_owned)
            .unwrap_or_else(|| process.game().var_data.game_base.window_title.clone())
    }

    pub fn window_geometry(&self) -> Option<WindowGeometry> {
        self.process.as_ref()?;
        Some(WindowGeometry::from_config(&self.config(), self.window_title()))
    }

    pub fn get_session_state(&self) -> SessionSnapshot {
        let c = self.config();
        let console = self.process.as_ref().map(Process::console);
        self.warnings_sent.set(self.warnings.len());
        SessionSnapshot {
            epoch: self.session_epoch, pending_async: self.pending_async_view(),
            ai_input_sensitive: self.choice_filter_input_sensitive(),
            loaded: console.is_some(), game_dir: self.game_dir.clone(), save_dir: self.save_dir.clone(),
            debug_mode: self.debug_mode, title: self.window_title(),
            bg_color: self.bg_color.unwrap_or(c.back_color), fore_color: c.fore_color, focus_color: c.focus_color,
            log_color: c.log_color, font_name: c.font_name, font_size: c.font_size, line_height: c.line_height,
            text_drawing_mode: c.text_drawing_mode.to_string(),
            window_x: c.window_x, window_y: c.window_y, sizable_window: c.sizable_window,
            set_window_pos: c.set_window_pos, window_pos_x: c.window_pos_x, window_pos_y: c.window_pos_y,
            window_maximized: c.window_maximized, scroll_height: c.scroll_height, max_log: c.max_log,
            use_mouse: c.use_mouse, use_menu: c.use_menu, use_key_macro: c.use_key_macro,
            use_debug_command: c.use_debug_command, allow_long_input_by_mouse: c.allow_long_input_by_mouse,
            lines: console.map(|c| c.display_lines().to_vec()).unwrap_or_default(),
            tooltip: self.tooltip.clone(), cbg: self.cbg.clone(), anime_timer_ms: self.anime_timer_ms,
            asset_version: self.current_asset_version(), asset_base_url: ASSET_BASE_URL, pending_input: self.pending(),
            running: matches!(self.outcome, Some(RunOutcome::Await { .. } | RunOutcome::StepLimitReached { .. })),
            quit: self.quit, error: self.error.clone(), warnings: self.warnings.clone(),
            bg_images: self.process.as_ref().map(|p| p.console().bg_images().to_vec()).unwrap_or_default(),
            html_island: self.process.as_ref().map(|p| p.console().html_island().to_vec()).unwrap_or_default(),
            source_revision: self.source_revision, dirty_sources: self.dirty_sources.iter().cloned().collect(),
        }
    }

    pub fn load_game(&mut self, game_dir: PathBuf, save_dir: Option<PathBuf>, debug_mode: bool) -> SessionSnapshot {
        self.advance_epoch();
        self.light_turn = LightTurn::default();
        if let Some(mut previous) = self.process.take() {
            previous.unload_all_contents();
            // 大きなバリアントでは数百万行分の解放に 1 秒近くかかるので、読み込みを待たせないよう別スレッドで捨てる。
            let program = previous.take_program();
            std::thread::spawn(move || {
                drop(program);
                emuera_core::reclaim_memory();
            });
        }
        // Emuera.NET 配置 (exe の隣の Data/ に csv・erb) ではデータフォルダを基準にする。
        let game_dir = emuera_core::resolve_game_dir(&game_dir);
        let macro_path = save_dir.as_ref().unwrap_or(&game_dir).join("macro.txt");
        self.game_dir = Some(game_dir.clone());
        self.save_dir = save_dir.clone();
        self.debug_mode = debug_mode;
        self.warnings.clear();
        self.macros = KeyMacroStore::new();
        self.error = None;
        self.outcome = None;
        self.await_until = None;
        self.quit = false;
        self.anime_timer_ms = 0;
        self.client_width = None;
        self.client_height = None;
        self.bg_color = None;
        self.tooltip = None;
        self.cbg = CbgViewSnapshot::default();
        self.load_seq = self.load_seq.saturating_add(1);
        self.source_fingerprint = None;
        self.reload_parse_warnings.clear();
        self.source_revision = 0;
        self.dirty_sources.clear();
        crate::patch_apply::on_game_loaded(&game_dir);

        match RuntimeGame::load_with_options(&game_dir, save_dir, debug_mode, false, false, &mut self.warnings) {
            Ok(mut game) => {
                self.source_fingerprint = game.source_fingerprint(game.diag.warnings().to_vec()).ok();
                self.warnings.extend(game.diag.drain());
                let mut console = HeadlessConsole::new();
                console.set_record_output_events(false);
                self.tooltip = Some(console.tooltip().clone());
                if let Err(error) = self.macros.load_from_file(&macro_path, game.config.use_language) {
                    self.warnings.push(Warning { message: error.to_string(), position: None, level: emuera_core::WarningLevel::Warn });
                }
                if self.client_width.is_some() || self.client_height.is_some() {
                    use emuera_runtime::RuntimeConsole;
                    console.set_client_size(
                        self.client_width.unwrap_or(game.config.window_x),
                        self.client_height.unwrap_or(game.config.window_y),
                    );
                }
                let mut process = Process::new(game, Box::new(console));
                process.set_llm_ready(self.llm_enabled);
                process.set_comfyui_ready(self.comfyui_enabled);
                match process.begin_title() {
                    Ok(()) => {
                        self.process = Some(process);
                        self.continue_run();
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        self.get_session_state()
    }

    pub(super) fn take_events(&mut self) -> Vec<FrontendEvent> {
        let Some(process) = self.process.as_mut() else { return Vec::new(); };
        let events = process.console_mut().take_frontend_events();
        for event in &events {
            match event {
                FrontendEvent::SetAnimeTimer(ms) => self.anime_timer_ms = *ms,
                FrontendEvent::SetBgColor(color) => self.bg_color = Some(*color),
                FrontendEvent::SetTooltipStyle(style) => self.tooltip = Some(style.clone()),
                FrontendEvent::UpdateCbg(cbg) => self.cbg = cbg.clone(),
                _ => {}
            }
        }
        events
    }

    pub(super) fn batch_with_events(&mut self, events: Vec<FrontendEvent>, rejected: bool, error: Option<String>) -> StepBatch {
        let sent = self.warnings_sent.get().min(self.warnings.len());
        let warnings = self.warnings[sent..].to_vec();
        // A warning repeated every step would otherwise grow for the whole session (and every
        // snapshot clones the list). The frontend keeps only the newest 500 anyway.
        if self.warnings.len() > MAX_SESSION_WARNINGS + MAX_SESSION_WARNINGS / 4 {
            let cut = self.warnings.len() - MAX_SESSION_WARNINGS;
            self.warnings.drain(..cut);
        }
        self.warnings_sent.set(self.warnings.len());
        StepBatch {
            epoch: self.session_epoch, pending_async: self.pending_async_view(),
            ai_input_sensitive: self.choice_filter_input_sensitive(),
            warnings,
            events, pending_input: self.pending(), rejected, quit: self.quit, error,
            await_ms: self.await_until.map(|until| {
                let ms = until.saturating_duration_since(Instant::now()).as_nanos().div_ceil(1_000_000);
                ms.min(i64::MAX as u128) as i64
            }),
            step_limit_reached: matches!(self.outcome, Some(RunOutcome::StepLimitReached { .. })),
            anime_timer_ms: self.anime_timer_ms, asset_version: self.current_asset_version(), asset_base_url: ASSET_BASE_URL,
        }
    }

    pub(super) fn batch(&mut self, rejected: bool, error: Option<String>) -> StepBatch {
        let events = self.take_events();
        self.batch_with_events(events, rejected, error)
    }

    pub fn continue_run(&mut self) -> StepBatch {
        if self.await_until.is_some_and(|until| until > Instant::now()) {
            return self.batch(false, self.error.clone());
        }
        let previous_await = self.await_until.take();
        let previous_outcome = self.outcome.clone();
        let previous_error = self.error.clone();
        if !self.quit && let Some(process) = self.process.as_mut() {
            let steps = process.total_steps();
            let previous_slot = process.game().var_data.last_load_no;
            match process.run(self.step_budget) {
                Ok(outcome) => {
                    self.quit = outcome == RunOutcome::Quit;
                    if let RunOutcome::Await { ms } = outcome {
                        self.await_until = Instant::now().checked_add(Duration::from_millis(ms.max(0) as u64));
                    }
                    self.outcome = Some(outcome);
                    self.error = None;
                }
                Err(error) => {
                    self.error = Some(error.to_string());
                    self.outcome = None;
                }
            }
            if previous_slot != process.game().var_data.last_load_no {
                self.light_turn = LightTurn::default();
            }
            self.warnings.extend(process.game_mut().diag.drain());
            if steps != process.total_steps() || previous_await != self.await_until
                || previous_outcome != self.outcome || previous_error != self.error
            {
                self.advance_epoch();
            }
        }
        if self.quit && self.process.as_ref().is_some_and(Process::restart_requested) {
            return self.reboot_batch();
        }
        self.batch(false, self.error.clone())
    }

    /// Reboots the game and describes the fresh screen as frontend events (`@REBOOT`,
    /// EM+EE `QUIT_AND_RESTART`).
    pub(super) fn reboot_batch(&mut self) -> StepBatch {
        let snap = self.reboot_game();
        let mut events = reboot_stop_sound_events();
        events.extend([
            FrontendEvent::ClearDisplay,
            FrontendEvent::SetTitle(snap.title),
            FrontendEvent::SetBgColor(snap.bg_color),
            FrontendEvent::UpdateCbg(snap.cbg),
            FrontendEvent::SetAnimeTimer(snap.anime_timer_ms),
        ]);
        if let Some(tip) = snap.tooltip {
            events.push(FrontendEvent::SetTooltipStyle(tip));
        }
        if !snap.lines.is_empty() {
            events.push(FrontendEvent::PrintLines(snap.lines));
        }
        self.batch_with_events(events, false, snap.error)
    }

    pub(super) fn submit(&mut self, response: InputResponse, mes_skip: bool) -> StepBatch {
        self.submit_with_button(response, mes_skip, false)
    }

    fn submit_with_button(&mut self, response: InputResponse, mes_skip: bool, primitive_button: bool) -> StepBatch {
        if self.pending().is_none() { return self.batch(true, None); }
        // `pending()` implies a process, but never panic on the IPC path if that ever changes.
        let Some(process) = self.process.as_mut() else { return self.batch(true, None); };
        let console = process.console();
        let turn = if matches!(process.state().system_state(), SystemStateCode::LoadGameWaitInput | SystemStateCode::LoadGameOpenningWaitInput) {
            // Also cover reloading the same slot, where last_load_no does not change.
            Some(LightTurn::default())
        } else {
            LightTurn::capture(console.display_lines(), console.last_button_generation(), &response, primitive_button)
        };
        if let Err(error) = process.submit_input(response) {
            return self.batch(true, Some(error.to_string()));
        }
        if let Some(turn) = turn {
            self.light_turn = turn;
        }
        process.console_mut().set_messkip(mes_skip);
        self.advance_epoch();
        self.continue_run()
    }

    pub(super) fn handle_system_command(&mut self, text: &str, request: &InputRequest) -> StepBatch {
        if request.timelimit >= 0 {
            return self.batch(false, Some("タイマー系命令の待ち時間中はコマンドを入力できません".into()));
        }
        if let Some(process) = self.process.as_mut() {
            process.console_mut().print(text);
            process.console_mut().new_line();
        }
        self.advance_epoch();
        let cmd = &text[1..];
        let trimmed = cmd.trim();
        if trimmed.eq_ignore_ascii_case("REBOOT") {
            return self.reboot_batch();
        }
        if trimmed.eq_ignore_ascii_case("OUTPUT") || trimmed.eq_ignore_ascii_case("OUTPUTLOG") {
            let err = self.storage_root().map(|r| r.join("emuera.log"))
                .and_then(|path| self.write_log_file(&path, false).map(|_| ())).err();
            return self.batch(false, err);
        }
        if trimmed.eq_ignore_ascii_case("QUIT") || trimmed.eq_ignore_ascii_case("EXIT") {
            self.quit = true;
            self.outcome = None;
            return self.batch(false, None);
        }
        if trimmed.eq_ignore_ascii_case("CONFIG") {
            return self.batch(false, None);
        }
        if trimmed.eq_ignore_ascii_case("DEBUG") {
            let err = (!self.debug_mode).then(|| "デバッグウインドウは-Debug引数付きで起動したときのみ使えます".to_string());
            return self.batch(false, err);
        }
        if !self.config().use_debug_command {
            return self.batch(false, Some("デバッグコマンドを使用できない設定になっています".into()));
        }
        let err = self.execute_debug(cmd, false).err();
        self.batch(false, err)
    }

    pub fn submit_text_input(&mut self, text: String, mes_skip: bool, by_mouse: bool) -> StepBatch {
        let Some(first_request) = self.pending() else { return self.batch(true, None); };
        // H4 / v20 parity: @ system commands only run for keyboard input, length > 1, non-OneInput.
        if !by_mouse && text.starts_with('@') && text.chars().count() > 1 && !first_request.one_input {
            return self.handle_system_command(&text, &first_request);
        }
        if !by_mouse && first_request.input_type == InputType::Void {
            return self.batch(false, None);
        }

        let cfg = self.config();
        let pieces: Vec<String> = if by_mouse {
            vec![text]
        } else {
            let expanded = if text.contains('(') { parse_input_str(&text) } else { text };
            split_macro_pieces(&expanded)
        };

        let mut all_events = Vec::new();
        for piece_raw in pieces {
            let Some(request) = self.pending() else { break; };
            if request.input_type == InputType::Void {
                break;
            }
            let has_skip_esc = !by_mouse && piece_raw.contains("\\e");
            let mut piece = if has_skip_esc { piece_raw.replace("\\e", "") } else { piece_raw };
            if request.one_input && (!cfg.allow_long_input_by_mouse || !by_mouse) {
                piece = piece.chars().take(1).collect();
            }
            let piece_skip = (mes_skip || has_skip_esc) && !request.stop_messkip;
            let response = match parse_single_response(&request, piece) {
                Ok(resp) => resp,
                Err(err_msg) => return self.batch_with_events(all_events, true, Some(err_msg)),
            };
            let mut batch = self.submit(response, piece_skip);
            all_events.append(&mut batch.events);
            if batch.rejected || batch.error.is_some() || batch.quit || batch.await_ms.is_some() {
                return self.batch_with_events(all_events, batch.rejected, batch.error);
            }
            if piece_skip {
                for _ in 0..256 {
                    let Some(next) = self.pending() else { break; };
                    if next.need_value || next.stop_messkip {
                        break;
                    }
                    let resp = if next.input_type == InputType::AnyKey { InputResponse::AnyKey } else { InputResponse::Enter };
                    let mut next_batch = self.submit(resp, true);
                    all_events.append(&mut next_batch.events);
                    if next_batch.rejected || next_batch.error.is_some() || next_batch.quit || next_batch.await_ms.is_some() {
                        return self.batch_with_events(all_events, next_batch.rejected, next_batch.error);
                    }
                }
            }
            if self.pending().is_none() {
                break;
            }
        }
        self.batch_with_events(all_events, false, self.error.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_primitive_input(
        &mut self,
        kind: i64,
        key_or_button: i64,
        modifiers: Option<i64>,
        x: Option<i64>,
        y: Option<i64>,
        button_int: Option<i64>,
        button_str: Option<String>,
    ) -> StepBatch {
        let (_w, height) = self.effective_client_size();
        let px = x.unwrap_or(i64::from(self.mouse_pos.0));
        let py_top = y.unwrap_or(i64::from(self.mouse_pos.1));
        let py_bottom = py_top - i64::from(height);
        // An off-button click also reports result5 = 0. Keep it distinct from clicking [0].
        let primitive_button = button_int.is_some() || button_str.is_some();
        let response = match kind {
            1 => {
                let cbg_hit = self.process.as_ref().map_or(-1, |p| p.cbg_hit_test(px as i32, py_top as i32, height));
                let (result5, results) = match (button_int, button_str) {
                    (Some(v), _) => (v, None),
                    (None, Some(s)) => (0, Some(s)),
                    (None, None) => (0, None),
                };
                InputResponse::MouseKey {
                    result0: 1, result1: key_or_button, result2: px, result3: py_bottom, result4: i64::from(cbg_hit), result5, results,
                }
            }
            2 => InputResponse::MouseKey {
                result0: 2, result1: key_or_button, result2: px, result3: py_bottom, result4: 0, result5: 0, results: None,
            },
            3 => InputResponse::MouseKey {
                result0: 3, result1: key_or_button, result2: key_or_button | modifiers.unwrap_or(0), result3: 0, result4: 0, result5: 0, results: None,
            },
            _ => return self.batch(true, Some("不正なプリミティブ入力種別です。".into())),
        };
        self.submit_with_button(response, false, primitive_button)
    }

    pub fn submit_timeout(&mut self, request_id: u64) -> StepBatch {
        if self.pending().is_none_or(|request| request.id != request_id || request.timelimit < 0) {
            return self.batch(true, None);
        }
        self.submit(InputResponse::Timeout, false)
    }

    pub fn goto_title(&mut self) -> SessionSnapshot {
        self.light_turn = LightTurn::default();
        if let Some(process) = self.process.as_mut() {
            process.goto_title();
            self.advance_epoch();
            self.await_until = None;
            self.quit = false;
            self.continue_run();
        }
        self.get_session_state()
    }

    pub fn reboot_game(&mut self) -> SessionSnapshot {
        match self.game_dir.clone() {
            Some(dir) => self.load_game(dir, self.save_dir.clone(), self.debug_mode),
            None => self.get_session_state(),
        }
    }

    /// Differential reload with automatic fallback; see [`Self::reload_erb_with`].
    pub fn reload_erb(&mut self) -> SessionSnapshot { self.reload_erb_with(ReloadErbMode::Differential).snapshot }

    pub fn update_host_input(&mut self, input: HostInput) -> HostState {
        if let Some(width) = input.client_width { self.client_width = Some(width); }
        if let Some(height) = input.client_height { self.client_height = Some(height); }
        if let Some(mx) = input.mouse_x { self.mouse_pos.0 = mx; }
        if let Some(my) = input.mouse_y { self.mouse_pos.1 = my; }
        let (width, height) = self.effective_client_size();
        let Some(process) = self.process.as_mut() else { return HostState { cbg_hit: -1 }; };
        let (mx, my_top) = self.mouse_pos;
        let console = process.console_mut();
        // H2: C# GetMousePosition subtracts ClientHeight (bottom-left MOUSEY <= 0).
        console.set_mouse_pos(mx, my_top - height);
        console.set_client_size(width, height);
        if let Some(active) = input.is_active { console.set_active(active); }
        if let Some(skip) = input.mes_skip { console.set_messkip(skip); }
        if let Some(text) = input.text_box { console.set_text_box_from_host(text); }
        if let Some(text) = input.hovered_button { console.set_hovered_button(text); }
        if let (Some(vk), Some(down)) = (input.vk, input.key_down) { console.set_key_state(vk, down); }
        HostState { cbg_hit: process.cbg_hit_test(mx, my_top, height) }
    }

    pub fn get_config(&self) -> ConfigState {
        let config = self.config();
        let mut fixed_keys: Vec<_> = config.fixed_items.iter().map(|code| code.code_name().into()).collect();
        fixed_keys.sort();
        ConfigState { config, fixed_keys, defaults: Config::default() }
    }

    pub fn save_config(&mut self, config: Config, reboot: bool) -> SessionResult<SessionSnapshot> {
        let root = self.storage_root()?.to_path_buf();
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let path = root.join("emuera.config");
        let process = self.process.as_mut().ok_or("No game loaded")?;
        let previous = process.game().config.clone();
        process.apply_config_live(config);
        if let Err(error) = process.game().config.save_to_file(&path) {
            process.apply_config_live(previous);
            return Err(error.to_string());
        }
        self.advance_epoch();
        self.bg_color = None;
        self.take_events();
        Ok(if reboot { self.reboot_game() } else { self.get_session_state() })
    }

    pub fn get_macros(&self) -> MacroState {
        MacroState { groups: self.macros.groups().to_vec(), macros: self.macros.macros_by_group() }
    }

    pub fn set_macro(&mut self, group: usize, fkey: usize, text: &str) -> SessionResult<MacroState> {
        if group >= MAX_GROUP || fkey >= MAX_FKEY || text.contains(['\r', '\n']) { return Err("Invalid macro".into()); }
        let root = self.storage_root()?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let mut macros = self.macros.clone();
        macros.set_macro(fkey, group, text);
        macros.save_to_file(&root.join("macro.txt"), self.config().use_language).map_err(|e| e.to_string())?;
        self.macros = macros;
        Ok(self.get_macros())
    }

    pub fn load_watch_list(&self) -> SessionResult<Vec<String>> {
        match fs::read(self.storage_root()?.join("debug/watchlist.csv")) {
            Ok(bytes) => Ok(decode_era_bytes(&bytes, self.config().use_language).lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save_watch_list(&self, exprs: &[String]) -> SessionResult<()> {
        if exprs.iter().any(|expr| expr.contains(['\r', '\n'])) { return Err("Invalid watch expression".into()); }
        let dir = self.storage_root()?.join("debug");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut content = exprs.join("\r\n");
        if !content.is_empty() {
            content.push_str("\r\n");
        }
        fs::write(dir.join("watchlist.csv"), encode_era_str(&content, false, self.config().use_language)).map_err(|e| e.to_string())
    }

    pub fn get_debug_state(&mut self, watch_exprs: Vec<String>) -> DebugState {
        let mut state = DebugState { enabled: false, trace: String::new(), console_log: String::new(), watches: Vec::new() };
        if let Some(process) = self.process.as_mut().filter(|_| self.debug_mode) {
            state.enabled = true;
            state.trace = process.debug_trace_text();
            state.console_log = process.console().debug_console_log();
            state.watches = watch_exprs.into_iter().map(|expr| {
                let value = process.eval_debug_expr(&expr).unwrap_or_else(|e| e.to_string());
                Watch { expr, value }
            }).collect();
        }
        state
    }

    pub(super) fn execute_debug(&mut self, command: &str, debug_console: bool) -> SessionResult<Option<String>> {
        self.advance_epoch();
        let process = self.process.as_mut().ok_or("No game loaded")?;
        process.run_debug_command(command, debug_console).map_err(|e| e.to_string())
    }

    pub fn run_debug_command(&mut self, command: &str, output_debug_console: bool) -> DebugResponse {
        let result = if self.debug_mode || self.config().use_debug_command {
            self.execute_debug(command.strip_prefix('@').unwrap_or(command), output_debug_console)
        } else { Err("Debug commands are disabled".into()) };
        DebugResponse {
            ok: result.is_ok(), message: result.unwrap_or_else(Some), events: self.take_events(),
            debug_console_log: self.process.as_ref().map(|p| p.console().debug_console_log()).unwrap_or_default(),
        }
    }

    pub fn get_plain_log(&self) -> String {
        self.process.as_ref().map(|p| p.console().plain_log_text()).unwrap_or_default()
    }

    pub(super) fn write_log_file(&self, path: &Path, hide_info: bool) -> SessionResult<SavedLog> {
        let process = self.process.as_ref().ok_or("No game loaded")?;
        if !process.output_log(path, hide_info).map_err(|e| e.to_string())? {
            return Err("No log was written".into());
        }
        Ok(SavedLog { saved_path: path.to_owned() })
    }

    pub fn output_log(&self, hide_info: bool) -> SessionResult<SavedLog> {
        let root = self.storage_root()?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        self.write_log_file(&root.join(log_filename(SystemTime::now())), hide_info)
    }
}


// ---- v0.1.8 Track C ----
impl AppSession {
    /// `reload_erb` (docs/V0_1_8_CONTRACTS.md §3). A differential reload that cannot be applied
    /// safely falls back to [`Self::reboot_game`]; a script error keeps the running program.
    /// The session epoch only advances when the game is rebooted.
    pub fn reload_erb_with(&mut self, mode: ReloadErbMode) -> ReloadErbResult {
        let started = Instant::now();
        let mut report = ReloadErbReport::new(mode);
        let (fallback, detail) = match mode {
            ReloadErbMode::Full => (Some(ReloadFallbackReason::Requested), None),
            ReloadErbMode::Differential => self.differential_reload(&mut report),
        };
        let snapshot = match fallback {
            Some(reason) => {
                report.outcome = ReloadOutcome::FullReboot;
                report.fallback_reason = Some(reason);
                let mut snapshot = self.reboot_game();
                report.warning_count = saturating_u32(snapshot.warnings.len());
                if let Some(detail) = detail {
                    self.warnings.push(Warning {
                        message: format!("差分再読込の内部エラー: {detail}"), position: None,
                        level: emuera_core::WarningLevel::Warn,
                    });
                    snapshot = self.get_session_state();
                }
                snapshot
            }
            None => self.get_session_state(),
        };
        report.elapsed_ms = saturating_u32(started.elapsed().as_millis());
        ReloadErbResult { snapshot, report }
    }

    /// Returns why a full reboot is needed (and the cause of an internal failure), or `None`
    /// when `report` already describes the result.
    pub(super) fn differential_reload(&mut self, report: &mut ReloadErbReport) -> (Option<ReloadFallbackReason>, Option<String>) {
        let quit = self.quit;
        let Some(process) = self.process.as_mut().filter(|_| !quit) else {
            return (Some(ReloadFallbackReason::NotRunning), None);
        };
        let Some(baseline) = self.source_fingerprint.as_ref() else {
            return (Some(ReloadFallbackReason::Internal), Some("読込時のファイル情報がありません".into()));
        };
        let reload = process.hot_reload_erb(baseline);
        report.set_changed_files(reload.changed_files);
        // Every outcome below supersedes the previous parse error's warnings (Rejected reboots).
        let previous_parse = std::mem::take(&mut self.reload_parse_warnings);
        if !previous_parse.is_empty() {
            self.warnings.retain(|w| !previous_parse.contains(w));
        }
        match reload.outcome {
            HotReloadOutcome::NoChanges => {
                self.dirty_sources.clear();
            }
            HotReloadOutcome::Swapped { fingerprint, swapped_functions, warnings } => {
                report.outcome = ReloadOutcome::Differential;
                report.set_swapped_functions(swapped_functions);
                report.warning_count = saturating_u32(warnings.len());
                // Replace the previous load's script warnings, so fixed ones disappear.
                let stale: Vec<&Warning> = baseline.load_warnings().iter()
                    .filter(|w| emuera_runtime::hot_reload::is_script_warning(w)).collect();
                self.warnings.retain(|w| !stale.contains(&w));
                self.warnings.extend(warnings);
                self.source_fingerprint = Some(fingerprint);
                self.dirty_sources.clear();
                crate::diag_batch::clear_memo();
            }
            HotReloadOutcome::ParseError { new_warnings } => {
                report.fallback_reason = Some(ReloadFallbackReason::ParseError);
                report.warning_count = saturating_u32(new_warnings.len());
                self.reload_parse_warnings.clone_from(&new_warnings);
                self.warnings.extend(new_warnings);
            }
            HotReloadOutcome::Rejected { reason, blocking_functions, detail } => {
                report.set_blocking_functions(blocking_functions);
                return (Some(reason.into()), detail);
            }
        }
        (None, None)
    }
}

/// Events that silence BGM and sound effects before a reboot's fresh screen is shown.
pub(super) fn reboot_stop_sound_events() -> Vec<FrontendEvent> {
    vec![FrontendEvent::Sound(SoundCommand::StopSound), FrontendEvent::Sound(SoundCommand::StopBgm)]
}


// ---- v0.1.8 Track B ----
impl AppSession {
    /// The resolved game directory (after `emuera_core::resolve_game_dir`).
    pub fn game_dir(&self) -> Option<&Path> { self.game_dir.as_deref() }

    pub fn save_dir(&self) -> Option<&Path> { self.save_dir.as_deref() }

    pub fn source_revision(&self) -> u64 { self.source_revision }

    pub fn dirty_sources(&self) -> &BTreeSet<String> { &self.dirty_sources }

    /// `UseLanguage` of the loaded game (the default config when none is loaded).
    pub fn use_language(&self) -> emuera_core::UseLanguage {
        self.process.as_ref().map_or_else(|| Config::default().use_language, |p| p.game().config.use_language)
    }

    /// `Program::generation` of the loaded program (0 when none is loaded).
    pub fn program_generation(&self) -> u64 {
        self.process.as_ref().map_or(0, |p| p.game().program.generation())
    }

    /// Records files written by a patch apply / undo and bumps `source_revision`.
    pub fn note_sources_written(&mut self, files: impl IntoIterator<Item = String>) -> u64 {
        self.dirty_sources.extend(files);
        self.source_revision = self.source_revision.saturating_add(1);
        self.source_revision
    }

    /// [`AppSession::analyze_diagnostic`] with a caller-provided source reader, so a batch can share
    /// one read per file. `read` must behave like [`AppSession::read_game_source_file`].
    pub fn analyze_diagnostic_with_reader(
        &self, message: &str, position: Option<&ScriptPosition>, read: impl Fn(&str) -> Option<(String, String)>,
    ) -> crate::diag_analysis::DiagnosticAnalysis {
        crate::diag_analysis::analyze(message, position, self.game_dir.as_deref(), self.process.as_ref().map(Process::game), read)
    }
}
