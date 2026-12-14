use super::*;

impl Process {
    pub fn new(game: RuntimeGame, mut console: Box<dyn RuntimeConsole>) -> Self {
        console.configure(&game.config, &game.replace);
        Self {
            game,
            cbg: CbgState::default(),
            anime_start: std::time::Instant::now(),
            cbg_events: Vec::new(),
            console,
            state: ProcessState::new(),
            pending: None,
            last_response: None,
            next_request_id: 0,
            total_steps: 0,
            quit: false,
            llm_state: LlmRuntimeState::default(),
        }
    }

    pub fn contents(&self) -> &ContentStore { &self.game.contents }
    pub fn contents_mut(&mut self) -> &mut ContentStore { &mut self.game.contents }
    pub fn cbg(&self) -> &CbgState { &self.cbg }
    pub fn cbg_hit_test(&self, mouse_x: i32, mouse_y: i32, client_height: i32) -> i32 {
        self.cbg.hit_test(mouse_x, mouse_y, client_height, &self.game.contents).unwrap_or(-1)
    }
    pub fn now_ms(&self) -> u64 { self.anime_start.elapsed().as_millis() as u64 }

    pub fn goto_title(&mut self) {
        self.llm_state.clear_transient();
        self.llm_state.memory = LlmMemoryStore::default();
        self.game.contents.unload_graphic_list();
        // M3 parity: GotoTitle clears display & unloads graphics objects, keeping CBG CSV sprites.
        self.console.emit_cbg_changed(cbg_view(&self.cbg, &self.game.contents));
        self.console.clear_display();
        self.console.reset_style();
        self.pending = None;
        self.last_response = None;
        self.quit = false;
        self.state.pending_input_kind = None;
        self.state.skip_disp = false;
        self.state.calltrain_active = false;
        self.state.calltrain_count = 0;
        self.state.calltrain_index = 0;
        self.state.calltrain_commands.clear();
        self.console.set_is_skip(false);
        self.state.begin_forced(BeginType::Title);
    }

    /// Differential ERB hot reload: re-reads the sources and, when it is safe for the running
    /// call stack, swaps in the new function bodies. Variables, characters, RNG, console, call
    /// frames and pending input are left as they are.
    pub fn hot_reload_erb(&mut self, baseline: &crate::hot_reload::SourceFingerprint) -> crate::hot_reload::HotReload {
        crate::hot_reload::hot_reload(&mut self.game, &self.state, baseline)
    }

    pub fn unload_all_contents(&mut self) {
        self.game.contents.unload_contents();
        self.clear_cbg();
    }

    /// Moves the parsed program out (leaving an empty one) so a host can free it on another
    /// thread: a large variant has millions of lines and freeing them takes most of a second.
    /// The process must not run any more script afterwards.
    pub fn take_program(&mut self) -> Program {
        std::mem::take(&mut self.game.program)
    }

    pub(super) fn clear_cbg(&mut self) {
        self.cbg.clear();
        self.cbg_events.clear();
        self.console.emit_cbg_changed(CbgViewSnapshot::default());
    }

    /// Forces `BEGIN TITLE` (system start).
    pub fn begin_title(&mut self) -> Result<(), EmueraError> {
        // C# Process.Initialize (Process.cs:124-128): without DisplayReport the console starts
        // with the LoadLabel line ("Now Loading..."), which stays in the display history.
        if !self.game.config.display_report {
            self.console.print_single_line(&self.game.replace.load_label);
        }
        self.print_load_warnings();
        if let Some(header_error) = self.game.program.header_load_error.clone() {
            const STOP: &str = "ERHの読み込み中にエラーが発生したため処理を終了しました";
            self.console.set_use_user_style(false);
            self.console.print_single_line(STOP);
            return Err(EmueraError::Code {
                message: header_error.message,
                position: Some(emuera_core::ScriptPosition::new(
                    std::sync::Arc::<str>::from(header_error.file.as_str()),
                    i32::try_from(header_error.line_no).unwrap_or(i32::MAX),
                )),
            });
        }
        // C# Process.BeginTitle (Process.SystemProc.cs:152): a load that set ErbLoader's
        // `noError` to false stops here unless CompatiErrorLine is on.
        if let Some(load_error) = self.game.program.load_error.clone()
            && !self.game.config.compati_error_line
        {
            self.console.set_use_user_style(false);
            for line in [
                "ERBコードに解釈不可能な行があるためEmueraを終了します",
                "※互換性オプション「解釈不可能な行があっても実行する」により強制的に動作させることができます",
                "emuera.logにログを出力します",
            ] {
                self.console.print_single_line(line);
            }
            let log = self.game.game_dir.join("emuera.log");
            if self.console.output_log(&log, false, &self.game.config)? {
                self.console.print_single_line("※※※ログファイルをemuera.logに出力しました※※※");
            }
            self.console.print_single_line("エンターキーもしくはクリックで終了します");
            return Err(EmueraError::Code {
                message: "ERBコードに解釈不可能な行があるためEmueraを終了します".to_owned(),
                position: Some(emuera_core::ScriptPosition::new(
                    std::sync::Arc::<str>::from(load_error.file.as_str()),
                    i32::try_from(load_error.line_no).unwrap_or(i32::MAX),
                )),
            });
        }
        self.state.begin_forced(BeginType::Title);
        self.console.set_is_skip(self.state.skip_print());
        Ok(())
    }

    /// C# ParserMediator.FlushWarningList -> EmueraConsole.PrintWarning: load warnings at or
    /// above DisplayWarningLevel go to the console as `警告Lv{n}:{file}:{line}行目:{message}`,
    /// followed by the raw source line (Process.printRawLine).
    fn print_load_warnings(&mut self) {
        let min = self.game.config.display_warning_level;
        let lang = self.game.config.use_language;
        let mut cache: rustc_hash::FxHashMap<String, Vec<String>> = Default::default();
        let warnings: Vec<_> = self.game.diag.warnings().iter()
            .filter(|w| w.level.as_i32() >= min)
            .cloned()
            .collect();
        for w in warnings {
            let level = w.level.as_i32();
            self.console.set_use_user_style(false);
            let Some(pos) = w.position.as_ref() else {
                self.console.print_single_line(&format!("警告Lv{level}:{}", w.message));
                continue;
            };
            if pos.line_no < 0 {
                self.console.print_single_line(&format!("警告Lv{level}:{}:{}", pos.filename, w.message));
                continue;
            }
            self.console.print_single_line(&format!(
                "警告Lv{level}:{}:{}行目:{}", pos.filename, pos.line_no, w.message
            ));
            let file = pos.filename.to_string();
            let lines = cache.entry(file.clone()).or_insert_with(|| {
                let lower = file.to_ascii_lowercase();
                // C# Process.getRawTextFormFilewithLine reads only .erb and .csv files.
                let dir = if lower.ends_with(".erb") {
                    "erb"
                } else if lower.ends_with(".csv") {
                    "csv"
                } else {
                    return Vec::new();
                };
                let base = emuera_core::ci_join(&self.game.game_dir, dir);
                let path = emuera_core::ci_join(&base, &file.replace('\\', "/"));
                std::fs::read(path)
                    .map(|bytes| emuera_core::decode_era_bytes(&bytes, lang)
                        .lines().map(str::to_owned).collect())
                    .unwrap_or_default()
            });
            if pos.line_no > 0
                && let Some(raw) = lines.get(pos.line_no as usize - 1)
                && !raw.is_empty()
            {
                let raw = raw.clone();
                self.console.set_use_user_style(false);
                self.console.print_single_line(&raw);
            }
        }
    }

    pub fn set_llm_ready(&mut self, ready: bool) {
        self.llm_state.ready = ready;
    }

    pub fn set_comfyui_ready(&mut self, ready: bool) {
        self.llm_state.comfyui_ready = ready;
    }

    /// Drains `.llm_mem.json` load/save/parse warnings raised since the previous call, so the
    /// host can show them instead of the failure staying silent.
    pub fn take_llm_warnings(&mut self) -> Vec<crate::llm::LlmRuntimeWarning> {
        self.llm_state.take_warnings()
    }

    pub fn pending_async(&self) -> Option<&AsyncLlmRequest> {
        self.llm_state.pending.as_ref()
    }

    pub fn append_async_stream_chunk(&mut self, request_id: u64, chunk: &str) -> bool {
        if !self.pending_async().is_some_and(|req| {
            req.request_id == request_id && matches!(req.kind, AsyncLlmKind::Stream { .. })
        }) {
            return false;
        }
        if !chunk.is_empty() {
            self.console.emit_print(chunk);
            self.llm_state.stream_printed = true;
        }
        true
    }

    pub fn submit_async_llm_result(&mut self, response: AsyncLlmResponse) -> bool {
        let state = &mut self.llm_state;
        if state.pending.as_ref().is_none_or(|req| req.request_id != response.request_id) {
            return false;
        }
        let req = state.pending.take().expect("matching async request");
        let ok = response.status == AsyncLlmStatus::Ok;
        // A request naming a thread continues that conversation: keep the exchange.
        if ok
            && let Some(history) = &req.history
            && let Some(prompt) = req.kind.prompt()
        {
            state.memory.history_add(&history.thread, "user", prompt);
            state.memory.history_add(&history.thread, "assistant", &response.text);
        }
        let status = response.status as i64;
        state.last_error = if ok { String::new() } else {
            response.error.unwrap_or_else(|| format!("{:?}", response.status))
        };
        let vars = &mut self.game.var_data;
        match req.kind {
            AsyncLlmKind::MemorySearch { top_k, .. } => {
                let results = vars.str_1d_mut(VariableCode::RESULTS);
                results.fill(None);
                let count = if ok {
                    let count = top_k.min(results.len()).min(response.search_hits.len());
                    for (slot, hit) in results.iter_mut().zip(response.search_hits).take(count) {
                        *slot = Some(hit);
                    }
                    count as i64
                } else {
                    -status
                };
                vars.set_result(count);
            }
            AsyncLlmKind::ImageGen { gid, sprite_name, .. } => {
                if ok {
                    let decoded = response
                        .image_bytes
                        .as_deref()
                        .ok_or_else(|| "ComfyUI の応答に画像データがありません".to_owned())
                        .and_then(|bytes| {
                            emuera_content::load_image_from_memory(bytes)
                                .map_err(|e| format!("生成画像のデコードに失敗しました: {e}"))
                        });
                    match decoded {
                        Ok(rgba) => {
                            let w_ok = i32::try_from(rgba.width())
                                .ok()
                                .filter(|&w| (1..=emuera_content::MAX_IMAGE_SIZE).contains(&w));
                            let h_ok = i32::try_from(rgba.height())
                                .ok()
                                .filter(|&h| (1..=emuera_content::MAX_IMAGE_SIZE).contains(&h));
                            if let (Some(w), Some(h)) = (w_ok, h_ok) {
                                let contents = &mut self.game.contents;
                                contents.graphics_mut(gid).g_create_from_image(rgba);
                                if !sprite_name.is_empty() {
                                    let sprite = emuera_content::SpriteG::new(
                                        contents.graphics(gid).expect("created graphics"),
                                        emuera_content::Rect::new(0, 0, w, h),
                                    );
                                    contents.insert_sprite(
                                        &sprite_name,
                                        emuera_content::Sprite::SpriteG(sprite),
                                    );
                                }
                                vars.set_result(0);
                                vars.set_results(if !sprite_name.is_empty() {
                                    sprite_name
                                } else {
                                    response.text
                                });
                            } else {
                                state.last_error = "生成画像のサイズが許容範囲外です".into();
                                vars.set_result(AsyncLlmStatus::OfflineOrError as i64);
                                vars.set_results("");
                            }
                        }
                        Err(err) => {
                            state.last_error = err;
                            vars.set_result(AsyncLlmStatus::OfflineOrError as i64);
                            vars.set_results("");
                        }
                    }
                } else {
                    vars.set_result(status);
                    vars.set_results("");
                }
            }
            kind => {
                if matches!(kind, AsyncLlmKind::Json { .. }) {
                    state.last_json = if ok { response.json_fields } else { Default::default() };
                }
                if matches!(kind, AsyncLlmKind::Stream { .. }) {
                    if ok && !state.stream_printed && !response.stream_printed {
                        self.console.emit_print(&response.text);
                    }
                    if ok || state.stream_printed || response.stream_printed {
                        self.console.emit_new_line();
                    }
                }
                vars.set_result(status);
                vars.set_results(response.text);
            }
        }
        state.stream_printed = false;
        true
    }

    /// Runs until input is needed, the process quits or `step_limit` steps were executed.
    pub fn run(&mut self, step_limit: u64) -> Result<RunOutcome, EmueraError> {
        if self.quit {
            return Ok(RunOutcome::Quit);
        }
        if let Some(req) = self.pending_async() {
            return Ok(RunOutcome::AwaitAsync(req.clone()));
        }
        if let Some(req) = &self.pending {
            return Ok(RunOutcome::WaitInput(req.clone()));
        }
        let mut steps = 0u64;
        while steps < step_limit {
            let result = if !self.state.script_end() && self.state.pending_input_kind.is_none() {
                let mut inner_steps = 0u64;
                let step_outcome = {
                    let mut env = self.exec_env();
                    loop {
                        if steps + inner_steps >= step_limit
                            || env.state.script_end()
                            || env.state.pending_input_kind.is_some()
                        {
                            break Ok(StepResult::Continue);
                        }
                        inner_steps += 1;
                        match step_env(&mut env) {
                            Ok(StepResult::Continue) => {
                                if !env.cbg_events.is_empty() {
                                    break Ok(StepResult::Continue);
                                }
                            }
                            Ok(other) => break Ok(other),
                            Err(err) => break Err(err),
                        }
                    }
                };
                steps += inner_steps;
                self.total_steps += inner_steps;
                if !self.cbg_events.is_empty() {
                    for snapshot in self.cbg_events.drain(..) {
                        self.console.emit_cbg_changed(snapshot);
                    }
                }
                step_outcome?
            } else {
                steps += 1;
                self.total_steps += 1;
                self.step()?
            };
            match result {
                StepResult::Continue => {}
                StepResult::WaitInput(req) => {
                    self.game.contents.compact_idle_graphics();
                    self.console.on_wait_input(&req);
                    self.pending = Some(req.clone());
                    return Ok(RunOutcome::WaitInput(req));
                }
                StepResult::Await { ms } => return Ok(RunOutcome::Await { ms }),
                StepResult::AwaitAsync(req) => {
                    self.console.flush_pending_line();
                    self.llm_state.pending = Some(req.clone());
                    return Ok(RunOutcome::AwaitAsync(req));
                }
                StepResult::Quit => {
                    self.quit = true;
                    return Ok(RunOutcome::Quit);
                }
            }
        }
        Ok(RunOutcome::StepLimitReached { steps })
    }

    /// One scheduling step: either a system-flow step (no active call) or one script line.
    pub(crate) fn step(&mut self) -> Result<StepResult, EmueraError> {
        let result = if self.state.script_end() {
            system_proc::run_system_step(self)
        } else {
            self.exec_script_step()
        };
        if !self.cbg_events.is_empty() {
            for snapshot in self.cbg_events.drain(..) {
                self.console.emit_cbg_changed(snapshot);
            }
        }
        result
    }

    /// Executes one script line (or consumes the answer to a pending script input first).
    pub(crate) fn exec_script_step(&mut self) -> Result<StepResult, EmueraError> {
        if let Some(kind) = self.state.pending_input_kind.clone()
            && kind != PendingScriptInput::System
        {
            let Some(resp) = self.take_response() else {
                return Err(EmueraError::exe(
                    "スクリプトが入力待ち状態ですが入力が与えられていません",
                ));
            };
            self.state.pending_input_kind = None;
            let mut env = self.exec_env();
            let pos = current_position(&env);
            apply_script_input(&mut env, kind, resp).map_err(|e| attach_pos(e, pos))?;
            let program = env.program;
            env.state.shift_next_line(program);
            return Ok(StepResult::Continue);
        }
        let mut env = self.exec_env();
        step_env(&mut env)
    }

    /// Answers the pending [`InputRequest`].
    pub fn submit_input(&mut self, response: InputResponse) -> Result<(), EmueraError> {
        let Some(req) = &self.pending else {
            return Err(EmueraError::code("入力要求が存在しません"));
        };
        // C# EmueraConsole.doInputToEmueraProgram: an empty line takes the default value when
        // one is set and no input timer is running.
        let response = match response {
            InputResponse::Str(s) if s.is_empty() && req.has_def_value && req.timelimit <= 0 => {
                match req.input_type {
                    InputType::IntValue | InputType::IntButton => InputResponse::Int(req.def_int_value),
                    InputType::StrValue | InputType::StrButton => InputResponse::Str(req.def_str_value.clone()),
                    _ => InputResponse::Str(s),
                }
            }
            other => other,
        };
        if !req.accepts(&response) {
            return Err(EmueraError::code(format!(
                "入力要求(ID {})に対して不正な入力種別です",
                req.id
            )));
        }
        let valid_button = match (&self.state.pending_input_kind, &response) {
            (Some(PendingScriptInput::BInputInt { .. }), InputResponse::Int(value) | InputResponse::IntMouse { value, .. }) =>
                self.console.matches_active_int_button(*value),
            (Some(PendingScriptInput::BInputStr { .. }), InputResponse::Str(value) | InputResponse::StrMouse { value, .. }) =>
                self.console.matches_active_str_button(value),
            _ => true,
        };
        if !valid_button {
            return Err(EmueraError::code("選択可能なボタンの値ではありません"));
        }
        self.pending = None;
        self.last_response = Some(response);
        Ok(())
    }

    pub fn pending_input(&self) -> Option<&InputRequest> {
        self.pending.as_ref()
    }

    /// True after `QUIT_AND_RESTART` / `FORCE_QUIT_AND_RESTART`: the host should reboot the game.
    pub fn restart_requested(&self) -> bool {
        self.state.restart_requested
    }

    pub fn state(&self) -> &ProcessState {
        &self.state
    }

    pub fn game(&self) -> &RuntimeGame {
        &self.game
    }

    pub fn game_mut(&mut self) -> &mut RuntimeGame {
        &mut self.game
    }

    pub fn total_steps(&self) -> u64 {
        self.total_steps
    }

    pub fn console(&self) -> &dyn RuntimeConsole {
        self.console.as_ref()
    }

    pub fn console_mut(&mut self) -> &mut dyn RuntimeConsole {
        self.console.as_mut()
    }

    // ---- pub(crate) helpers for system_proc / exec_ops / chara_ops ----

    /// Allocates a fresh [`InputRequest`] with a unique id.
    #[allow(dead_code)] // consumed by Wave 2 system_proc/exec_ops
    pub(crate) fn new_request(&mut self, input_type: InputType) -> InputRequest {
        let id = self.next_request_id;
        self.next_request_id += 1;
        InputRequest::new(id, input_type)
    }

    /// Takes the last submitted response (consumed by the waiting system/exec step).
    pub(crate) fn take_response(&mut self) -> Option<InputResponse> {
        self.last_response.take()
    }

    /// Borrows disjoint execution fields into an [`ExecEnv`] for top-level script execution.
    pub(crate) fn exec_env(&mut self) -> ExecEnv<'_> {
        // 性能: 現在時刻は GDRAWSPRITE のアニメーションでしか使わないので、毎ステップ読まずに起点だけ渡す。
        let anime_start = self.anime_start;
        let RuntimeGame {
            contents,
            config,
            replace,
            constant,
            var_data,
            idents,
            program,
            diag,
            rng,
            game_dir,
            save_dir,
            debug_mode,
            ..
        } = &mut self.game;
        ExecEnv {
            config,
            replace,
            constant,
            vars: var_data,
            rng,
            idents,
            program,
            diag,
            console: ExecConsole::Runtime(self.console.as_mut()),
            contents,
            cbg: &mut self.cbg,
            cbg_events: &mut self.cbg_events,
            anime_start,
            state: &mut self.state,
            game_dir: game_dir.as_path(),
            save_dir: save_dir.as_deref(),
            debug_mode: *debug_mode,
            next_request_id: &mut self.next_request_id,
            llm: &mut self.llm_state,
            in_method: false,
        }
    }

    /// Builds an [`EvalContext`] over disjoint fields of `self` for the current call frame.
    #[allow(dead_code)] // consumed by Wave 2 system_proc/exec_ops
    pub(crate) fn with_eval_ctx<R>(&mut self, f: impl FnOnce(&mut EvalContext<'_>) -> R) -> R {
        self.exec_env().with_eval_ctx(None, f)
    }

    /// Directory root under which `sav/` and `dat/` live (`save_dir` override or `game_dir`).
    #[allow(dead_code)] // consumed by Wave 2 system_proc/save_load/process
    pub(crate) fn save_base_dir(&self) -> &Path {
        self.game
            .save_dir
            .as_deref()
            .unwrap_or(self.game.game_dir.as_path())
    }

    /// `Process.callFunction(name, force: false, isEvent)`: enters a system-called function with no
    /// arguments (`return_address = None`). Returns `false` when no such function exists.
    #[allow(dead_code)] // consumed by Wave 2 system_proc
    pub(crate) fn call_system_label(
        &mut self,
        name: &str,
        is_event: bool,
    ) -> Result<bool, EmueraError> {
        let mut env = self.exec_env();
        push_system_call(&mut env, name, is_event, None)
    }

    /// Like [`Self::call_system_label`] (non-event) but binds `args` to the formal parameters
    /// positionally; omitted parameters receive their defaults.
    #[allow(dead_code)] // consumed by Wave 2 system_proc
    pub(crate) fn call_system_label_with_args(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<bool, EmueraError> {
        let mut env = self.exec_env();
        push_system_call(&mut env, name, false, Some(args))
    }

    #[allow(dead_code)] // consumed by Wave 2 system_proc
    pub(crate) fn request_system_input(&mut self, req: InputRequest) -> StepResult {
        self.request_script_input(req, PendingScriptInput::System)
    }

    #[allow(dead_code)] // consumed by Wave 2 process/exec_ops/system_proc
    pub(crate) fn request_script_input(
        &mut self,
        req: InputRequest,
        kind: PendingScriptInput,
    ) -> StepResult {
        self.state.pending_input_kind = Some(kind);
        StepResult::WaitInput(req)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops/system_proc
    pub(crate) fn eval_with_runtime<R>(
        &mut self,
        f: impl FnOnce(&mut EvalContext<'_>) -> Result<R, EmueraError>,
    ) -> Result<R, EmueraError> {
        self.exec_env().with_eval_ctx(None, f)
    }

    /// Resolves the storage a `REF` argument / `REF` statement source refers to, in the context of
    /// the current call frame.
    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn resolve_var_ref_target(
        &mut self,
        var: &VariableRef,
    ) -> Result<ResolvedRefTarget, EmueraError> {
        self.exec_env().resolve_var_ref_target(var)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_private_slot(&self, frame_depth: usize, name: &str) -> Option<&PrivateSlot> {
        frame_private(&self.state, &self.game.program, frame_depth, name)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_private_slot_mut(
        &mut self,
        frame_depth: usize,
        name: &str,
    ) -> Option<&mut PrivateSlot> {
        frame_private_mut(&mut self.state, &self.game.program, frame_depth, name)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_static_private_slot(&self, label: LabelId, name: &str) -> Option<&PrivateSlot> {
        let index = private_index(&self.game.program, label, name)?;
        self.state.static_privates.get(label, index)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_static_private_slot_mut(
        &mut self,
        label: LabelId,
        name: &str,
    ) -> Option<&mut PrivateSlot> {
        let index = private_index(&self.game.program, label, name)?;
        self.state.static_privates.get_mut(label, index)
    }
}
