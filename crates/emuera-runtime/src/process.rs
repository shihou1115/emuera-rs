//! `Process`: owns the game data, console and interpreter position. No global state.
//!
//! Script execution follows `Process.ScriptProc.cs` / `Instraction.Child.cs` / `Process.State.cs`.
//! Convention: [`ProcessState::current_line`] is the line that will execute *next*. The original
//! keeps the line that executed last and calls `ShiftNextLine` before running it; therefore an
//! original `state.JumpTo(x)` followed by the implicit shift is expressed here as
//! "continue after `x`" ([`continue_after`]).

use emuera_content::{CbgState, ContentStore};
use emuera_console::CbgViewSnapshot;
use crate::console::{ExecConsole, InputRequest, InputResponse, InputType, RuntimeConsole};
use crate::llm::{AsyncLlmKind, AsyncLlmRequest, AsyncLlmResponse, AsyncLlmStatus, LlmMemoryStore, LlmRuntimeState};
use crate::console::{LlmConsoleQuery, LlmQueries};
use crate::save_load::{self, EraDataState};
use crate::state::{
    BeginType, CallFrame, LoopRuntimeState, PendingScriptInput, PrivateSlot, ProcessState,
    ResolvedRefTarget, SystemStateCode,
};
use crate::{exec_ops, system_proc};
use emuera_core::{
    Config, DiagnosticSink, EmueraError, PositionRef, RenameMap, ReplaceConfig, ScriptPosition,
    Sfmt19937,
};
use emuera_data::{
    ConstantData, GameBase, UserDefCharaArray, UserDefScope, UserDefinedVarDef, UserDefinedVarStorage,
    VariableCode, VariableData,
};
use emuera_script::VarLengths;
use emuera_script::var_eval::{get_var_int, get_var_value, plus_var_int, set_var_int, set_var_str};
use emuera_script::{
    CallArgValue, ConvertedCallArgs, EvalContext, EvalEnv, EvalEnvRef, Expr, ErbLoader,
    ErbLoadOptions, FunctionCode, FunctionLabel, GraphicsCall, HeaderFileLoader,
    IdentifierDictionary, InstructionArg, InstructionNode, LabelId, LineId, LineKind, ParseContext,
    Program, RefSource, ResolvedVariable, UserCallArg, UserCallExpr, UserMethodInvoker, Value,
    ValueType, VarTarget, VariableRef, VarsRef, build_instruction_arg, convert_call_args,
    eval_case_match, eval_expr, eval_int, eval_str, eval_str_form, parse_expression_str,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// All loaded, mutable game data (`GlobalStatic` replacement).
pub struct RuntimeGame {
    pub contents: ContentStore,
    pub config: Config,
    pub setting: emuera_core::SettingJson,
    pub replace: ReplaceConfig,
    pub constant: ConstantData,
    pub var_data: VariableData,
    pub idents: IdentifierDictionary,
    pub program: Program,
    pub diag: DiagnosticSink,
    pub rng: Sfmt19937,
    pub game_dir: PathBuf,
    pub save_dir: Option<PathBuf>,
    pub debug_mode: bool,
}

impl RuntimeGame {
    pub fn load_from_dir(
        game_dir: &Path, save_dir: Option<PathBuf>, debug_mode: bool, analysis_mode: bool,
    ) -> Result<Self, EmueraError> {
        Self::load_with_options(game_dir, save_dir, debug_mode, analysis_mode, false, &mut Vec::new())
    }

    pub fn load_with_options(
        exe_dir: &Path, save_dir: Option<PathBuf>, debug_mode: bool, analysis_mode: bool,
        force_reduce_all: bool, warnings: &mut Vec<emuera_core::Warning>,
    ) -> Result<Self, EmueraError> {
        let resolved_dir = emuera_core::resolve_game_dir(exe_dir);
        let data_layout = resolved_dir.as_path() != exe_dir;
        let exe_dir = resolved_dir.as_path();
        let csv_dir = emuera_core::ci_join(exe_dir, "csv");
        let erb_dir = emuera_core::ci_join(exe_dir, "erb");
        if !csv_dir.is_dir() {
            return Err(EmueraError::exe(format!("csv folder not found: {}", csv_dir.display())));
        }
        if !erb_dir.is_dir() {
            return Err(EmueraError::exe(format!("erb folder not found: {}", erb_dir.display())));
        }

        let mut diag = DiagnosticSink::new(1, analysis_mode);
        let config_dir = save_dir
            .as_deref()
            .filter(|sdir| *sdir != exe_dir && sdir.join("emuera.config").is_file())
            .unwrap_or(exe_dir);
        let mut config = Config::load_from_dir(config_dir, &csv_dir, analysis_mode, &mut diag)?;
        diag.min_level = config.display_warning_level;

        let mut replace = ReplaceConfig::default();
        if config.use_replace_file && !analysis_mode {
            replace.load_from_file(&emuera_core::ci_join(&csv_dir, "_Replace.csv"), config.use_language, &mut diag)?;
        }

        let rename = if config.use_rename_file {
            RenameMap::load_from_file(&emuera_core::ci_join(&csv_dir, "_Rename.csv"), config.use_language)?
        } else {
            RenameMap::default()
        };

        if debug_mode {
            diag.min_level = emuera_core::WarningLevel::Info.as_i32();
        }
        let setting = emuera_core::SettingJson::load_from_dir(exe_dir, &mut diag);
        config.emuera_net_vvii = setting.emuera_net_vvii || data_layout;
        config.use_scoped_variable_instruction = setting.use_scoped_variable_instruction;
        let mut contents = ContentStore::default();
        contents.load_contents(exe_dir, &config, &mut diag)?;
        let game_base = GameBase::load_from_csv(&emuera_core::ci_join(&csv_dir, "GAMEBASE.CSV"), &config, &mut diag)?;
        let mut constant = ConstantData::load_data(&csv_dir, &config, &mut diag)?;
        let mut var_data = VariableData::new(game_base, &constant, &replace);
        let mut idents = IdentifierDictionary::new(&config, &constant);
        let erh_result = HeaderFileLoader::load_header_files(
            &erb_dir,
            &config,
            &replace,
            &rename,
            &constant,
            &mut var_data,
            &mut idents,
            &mut diag,
        )?;

        if !erh_result.had_error
            && let Err(error) = HeaderFileLoader::load_erd_files(
                &csv_dir, &erb_dir, &config, &var_data, &mut constant, &mut diag,
            )
        {
            warnings.extend(diag.drain());
            return Err(error);
        }

        let program = ErbLoader::load_erb_dir(
            &erb_dir, &config, &replace, &rename, &constant, &mut var_data, &mut idents,
            &mut diag, ErbLoadOptions { debug_mode, analysis_mode, force_reduce_all },
        );
        // C# Process.Initialize ignores `noError` from LoadErbFiles and still begins TITLE: lines
        // with load errors are marked `is_error` and only fail when executed. Only a failed load or
        // a broken ERH header stops start-up; other diagnostics stay in `diag` for the host to show.
        if program.is_err() || erh_result.had_error {
            warnings.extend(diag.drain());
            program?;
            return Err(EmueraError::exe("script loading reported errors"));
        }
        let (program, _) = program?;
        Ok(Self {
            config, setting, replace, constant, var_data, idents, program, diag, contents,
            rng: Sfmt19937::from_seed(1), game_dir: exe_dir.to_owned(), save_dir, debug_mode,
        })
    }
}

/// Why [`Process::run`] returned control to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// The script needs input; answer with [`Process::submit_input`].
    WaitInput(InputRequest),
    /// `WAIT`-style delay in milliseconds (`REDRAW`/`AWAIT`).
    Await { ms: i64 },
    AwaitAsync(AsyncLlmRequest),
    Quit,
    StepLimitReached { steps: u64 },
}

/// Result of a single [`Process::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepResult {
    Continue,
    WaitInput(InputRequest),
    Await { ms: i64 },
    AwaitAsync(AsyncLlmRequest),
    Quit,
}

/// `Process.GetValue`: maximum nesting of `#FUNCTION` calls.
const MAX_METHOD_STACK: usize = 100;

pub struct Process {
    pub cbg: CbgState,
    anime_start: std::time::Instant,
    cbg_events: Vec<CbgViewSnapshot>,
    pub(crate) game: RuntimeGame,
    pub(crate) console: Box<dyn RuntimeConsole>,
    pub(crate) state: ProcessState,
    pub(crate) pending: Option<InputRequest>,
    pub(crate) last_response: Option<InputResponse>,
    pub(crate) next_request_id: u64,
    pub(crate) total_steps: u64,
    pub(crate) quit: bool,
    pub(crate) llm_state: LlmRuntimeState,
}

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
        self.state.begin_forced(BeginType::Title);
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

    fn clear_cbg(&mut self) {
        self.cbg.clear();
        self.cbg_events.clear();
        self.console.emit_cbg_changed(CbgViewSnapshot::default());
    }

    /// Forces `BEGIN TITLE` (system start).
    pub fn begin_title(&mut self) -> Result<(), EmueraError> {
        self.state.begin_forced(BeginType::Title);
        Ok(())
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
            steps += 1;
            self.total_steps += 1;
            match self.step()? {
                StepResult::Continue => {}
                StepResult::WaitInput(req) => {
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
        for snapshot in self.cbg_events.drain(..) {
            self.console.emit_cbg_changed(snapshot);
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
        &self,
        var: &VariableRef,
    ) -> Result<ResolvedRefTarget, EmueraError> {
        resolve_ref_core(&self.state, &self.game.program, &self.game.idents, var)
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

/// Shared execution environment borrowed either from [`Process`] or re-entrantly from
/// [`RuntimeMethodInvoker`] during `#FUNCTION` / `#FUNCTIONS` evaluation.
pub(crate) struct ExecEnv<'a> {
    pub config: &'a Config,
    pub replace: &'a ReplaceConfig,
    pub constant: &'a ConstantData,
    pub vars: &'a mut VariableData,
    pub rng: &'a mut Sfmt19937,
    pub idents: &'a IdentifierDictionary,
    pub program: &'a Program,
    pub diag: &'a mut DiagnosticSink,
    pub console: ExecConsole<'a>,
    pub contents: &'a mut ContentStore,
    pub cbg: &'a mut CbgState,
    pub cbg_events: &'a mut Vec<CbgViewSnapshot>,
    /// アニメーション時刻の起点 (`now_ms()` で経過ミリ秒)。
    pub anime_start: std::time::Instant,
    pub state: &'a mut ProcessState,
    pub game_dir: &'a Path,
    pub save_dir: Option<&'a Path>,
    pub debug_mode: bool,
    pub next_request_id: &'a mut u64,
    pub llm: &'a mut LlmRuntimeState,
    pub in_method: bool,
}

impl ExecEnv<'_> {
    pub(crate) fn save_base_dir(&self) -> &Path {
        self.save_dir.unwrap_or(self.game_dir)
    }

    pub(crate) fn new_request(&mut self, input_type: InputType) -> InputRequest {
        let id = *self.next_request_id;
        *self.next_request_id += 1;
        InputRequest::new(id, input_type)
    }

    pub(crate) fn request_script_input(
        &mut self,
        req: InputRequest,
        kind: PendingScriptInput,
    ) -> Result<StepResult, EmueraError> {
        if self.in_method {
            return Err(EmueraError::code(
                "#FUNCTION中で入力待ち命令を実行することはできません",
            ));
        }
        if matches!(kind, PendingScriptInput::Wait) {
            self.state.need_wait_after_eventcomend = false;
        }
        self.state.pending_input_kind = Some(kind);
        Ok(StepResult::WaitInput(req))
    }

    pub(crate) fn with_eval_ctx<R>(
        &mut self,
        position: Option<PositionRef<'_>>,
        f: impl FnOnce(&mut EvalContext<'_>) -> R,
    ) -> R {
        // Private `#DIM` definitions belong to the label currently executing (for event frames the
        // current label differs from the first one).
        let def_label = self.state.current_frame().map(|fr| {
            debug_assert_eq!(self.program.get_label(fr.current_label).key.as_ref(), fr.local_key.as_str());
            fr.current_label
        });
        let current_function_key = def_label.map(|id| self.program.get_label(id).key.as_ref());
        let private_var_defs = def_label.map(|id| self.program.get_label(id).private_vars());
        let save_base = self.save_dir.unwrap_or(self.game_dir);
        let llm_queries = self.idents.llm_enabled().then(|| {
            RefCell::new(LlmQueries::new(self.llm))
        });
        let mut llm_console = llm_queries.as_ref().map(|llm| LlmConsoleQuery { inner: &mut *self.console, llm });
        let console = if let Some(query) = &mut llm_console {
            query as &mut dyn emuera_script::ConsoleQuery
        } else {
            &mut *self.console
        };
        let mut invoker = RuntimeMethodInvoker {
            program: self.program,
            contents: self.contents,
            cbg: self.cbg,
            cbg_events: self.cbg_events,
            anime_start: self.anime_start,
            game_dir: self.game_dir,
            state: &mut *self.state,
            save_dir: self.save_dir,
            debug_mode: self.debug_mode,
            next_request_id: &mut *self.next_request_id,
            llm: self.llm,
            llm_queries: llm_queries.as_ref(),
        };
        let mut ctx = EvalContext {
            config: self.config,
            replace: self.replace,
            constant: self.constant,
            vars: VarsRef::ReadWrite(self.vars),
            rng: &mut *self.rng,
            idents: self.idents,
            diag: &mut *self.diag,
            console,
            user_methods: Some(&mut invoker),
            current_function_key,
            private_var_defs,
            game_dir: Some(save_base),
            position,
        };
        let result = f(&mut ctx);
        if let ExecConsole::Runtime(console) = &mut self.console {
            for snapshot in self.cbg_events.drain(..) {
                console.emit_cbg_changed(snapshot);
            }
        }
        result
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn eval_with_runtime<R>(
        &mut self,
        position: Option<PositionRef<'_>>,
        f: impl FnOnce(&mut EvalContext<'_>) -> Result<R, EmueraError>,
    ) -> Result<R, EmueraError> {
        self.with_eval_ctx(position, f)
    }

    /// Resolves the storage `var` designates in the current frame, chasing `REF` bindings (which
    /// are stored already resolved, so a chain through several caller frames ends in one lookup).
    pub(crate) fn resolve_var_ref_target(
        &self,
        var: &VariableRef,
    ) -> Result<ResolvedRefTarget, EmueraError> {
        resolve_ref_core(self.state, self.program, self.idents, var)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_private_slot(&self, frame_depth: usize, name: &str) -> Option<&PrivateSlot> {
        frame_private(self.state, self.program, frame_depth, name)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_private_slot_mut(
        &mut self,
        frame_depth: usize,
        name: &str,
    ) -> Option<&mut PrivateSlot> {
        frame_private_mut(self.state, self.program, frame_depth, name)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_static_private_slot(
        &self,
        label: LabelId,
        name: &str,
    ) -> Option<&PrivateSlot> {
        let index = private_index(self.program, label, name)?;
        self.state.static_privates.get(label, index)
    }

    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn get_static_private_slot_mut(
        &mut self,
        label: LabelId,
        name: &str,
    ) -> Option<&mut PrivateSlot> {
        let index = private_index(self.program, label, name)?;
        self.state.static_privates.get_mut(label, index)
    }

    /// Static private slot, created with its `#DIM` initial values on first use.
    #[allow(dead_code)] // consumed by Wave 2 exec_ops/chara_ops
    pub(crate) fn ensure_static_private_slot(
        &mut self,
        label: LabelId,
        name: &str,
    ) -> Result<&mut PrivateSlot, EmueraError> {
        let (index, _, def) = self.program.get_label(label).private_vars().get_full(name).ok_or_else(|| {
            EmueraError::code(format!("プライベート変数 {name} の定義が見つかりません"))
        })?;
        Ok(self.state.static_privates.get_or_insert_with(label, index, || slot_from_def(def)))
    }
}

/// Re-entrant [`UserMethodInvoker`] backing `#FUNCTION`/`#FUNCTIONS`, `#DIM`, `CHKDATA`, etc.
pub(crate) struct RuntimeMethodInvoker<'a> {
    contents: &'a mut ContentStore,
    cbg: &'a mut CbgState,
    cbg_events: &'a mut Vec<CbgViewSnapshot>,
    anime_start: std::time::Instant,
    game_dir: &'a Path,
    pub program: &'a Program,
    pub state: &'a mut ProcessState,
    pub save_dir: Option<&'a Path>,
    pub debug_mode: bool,
    pub next_request_id: &'a mut u64,
    pub llm: &'a mut LlmRuntimeState,
    llm_queries: Option<&'a RefCell<LlmQueries>>,
}

impl RuntimeMethodInvoker<'_> {
    pub(crate) fn exec_env<'b>(&'b mut self, env: &'b mut EvalEnv<'_>) -> ExecEnv<'b> {
        ExecEnv {
            config: env.config,
            replace: env.replace,
            constant: env.constant,
            vars: &mut *env.vars,
            rng: &mut *env.rng,
            idents: env.idents,
            program: self.program,
            diag: &mut *env.diag,
            console: ExecConsole::Query(&mut *env.console),
            contents: self.contents,
            cbg: self.cbg,
            cbg_events: self.cbg_events,
            anime_start: self.anime_start,
            state: &mut *self.state,
            game_dir: self.game_dir,
            save_dir: self.save_dir,
            debug_mode: self.debug_mode,
            next_request_id: &mut *self.next_request_id,
            llm: self.llm,
            in_method: true,
        }
    }

    fn data_dir<'p>(&'p self, game_dir: Option<&'p Path>) -> &'p Path {
        self.save_dir
            .unwrap_or_else(|| game_dir.unwrap_or_else(|| Path::new(".")))
    }
}

fn graphics_id(value: i64) -> Result<i32, EmueraError> {
    i32::try_from(value).ok().filter(|id| *id >= 0)
        .ok_or_else(|| EmueraError::code(format!("Graphics ID out of range: {value}")))
}

fn coordinate(value: i64) -> Result<i32, EmueraError> {
    i32::try_from(value).map_err(|_| EmueraError::code(format!("Coordinate out of range: {value}")))
}

fn graphics_rect(x: i64, y: i64, w: i64, h: i64) -> Result<emuera_content::Rect, EmueraError> {
    if w == 0 || h == 0 {
        return Err(EmueraError::code("Graphics rectangle must have nonzero dimensions"));
    }
    Ok(emuera_content::Rect::new(coordinate(x)?, coordinate(y)?, coordinate(w)?, coordinate(h)?))
}

fn image_size(value: i64) -> Result<i32, EmueraError> {
    if !(1..=i64::from(emuera_content::MAX_IMAGE_SIZE)).contains(&value) {
        return Err(EmueraError::code(format!("Image dimension out of range: {value}")));
    }
    Ok(value as i32)
}

fn argb(value: i64) -> Result<u32, EmueraError> {
    u32::try_from(value).map_err(|_| EmueraError::code(format!("ARGB color out of range: {value}")))
}

fn graphics_size(contents: &ContentStore, id: i32) -> Option<(i32, i32)> {
    contents.graphics(id)?.bitmap().map(|image| (image.width() as i32, image.height() as i32))
}

fn in_image(x: i32, y: i32, (w, h): (i32, i32)) -> bool {
    (0..w).contains(&x) && (0..h).contains(&y)
}

fn sprite_position(sprite: &mut emuera_content::Sprite) -> &mut (i32, i32) {
    use emuera_content::Sprite::*;
    match sprite {
        SpriteF(sprite) => &mut sprite.dest_base_pos,
        SpriteG(sprite) => &mut sprite.dest_base_pos,
        SpriteAnime(sprite) => &mut sprite.dest_base_pos,
    }
}

impl RuntimeMethodInvoker<'_> {
    fn execute_graphics(&mut self, call: GraphicsCall, env: &EvalEnv<'_>) -> Result<i64, EmueraError> {
        use emuera_content::{Rect, Sprite, SpriteAnime as Animation, SpriteG, SpriteSource, load_image_from_path};
        use GraphicsCall::*;

        if env.config.text_drawing_mode == emuera_core::TextDrawingMode::WinApi
            && !matches!(call, CbgClear | CbgRemoveRange { .. } | CbgClearButton | CbgRemoveBMap |
                CbgSetSprite { .. } | SpriteCreated { .. } | SpriteWidth { .. } | SpriteHeight { .. } |
                SpritePosX { .. } | SpritePosY { .. } | SpriteMove { .. } | SpriteSetPos { .. } |
                SpriteGetColor { .. } | SpriteDispose { .. })
        {
            return Err(EmueraError::code("Graphics method unavailable in WINAPI drawing mode"));
        }

        let save_base = self.save_dir.unwrap_or(self.game_dir);
        let contents = &mut *self.contents;
        match call {
            // ---------------- EM+EE Phase 5 drawing / queries
            GDrawText { id, text, x, y } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                let image = contents.graphics(id).expect("created graphics");
                let (name, size) = image.font.clone()
                    .unwrap_or_else(|| (env.config.font_name.clone(), env.config.font_size));
                let style = image.font_style;
                let pen = image.pen;
                let color = image.brush.unwrap_or(0xff00_0000 | env.config.fore_color.to_packed_i64() as u32);
                let Some(font) = contents.fonts.resolve(&name) else { return Ok(0) };
                if let Some(bitmap) = contents.graphics_mut(id).bitmap_mut() {
                    let outline = pen.map(|(c, w)| (c, i64::from(w)));
                    emuera_content::draw_text_outlined(bitmap, &font, &text, x, y, size as f32, style, color, outline);
                }
                Ok(1)
            }
            GDrawLine { id, x0, y0, x1, y1 } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let (x0, y0, x1, y1) = (coordinate(x0)?, coordinate(y0)?, coordinate(x1)?, coordinate(y1)?);
                let image = contents.graphics_mut(id);
                let (color, width) = image.pen.unwrap_or((0xff00_0000 | env.config.fore_color.to_packed_i64() as u32, 1));
                let (dash, cap) = image.dash;
                if let Some(bitmap) = image.bitmap_mut() {
                    emuera_content::draw_line(bitmap, x0, y0, x1, y1, color, width, dash, cap);
                }
                Ok(1)
            }
            GDashStyle { id, style, cap } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                contents.graphics_mut(id).dash = (i32::try_from(style).unwrap_or(0), i32::try_from(cap).unwrap_or(0));
                Ok(1)
            }
            GDrawGWithRotate { id, src_id, angle, x, y } => {
                let (id, src_id) = (graphics_id(id)?, graphics_id(src_id)?);
                let Some((w, h)) = graphics_size(contents, id) else { return Ok(0) };
                let Some(src) = contents.graphics(src_id).and_then(|g| g.bitmap()).cloned() else { return Ok(0) };
                let cx = x.map_or(f64::from(w) / 2.0, |v| v as f64);
                let cy = y.map_or(f64::from(h) / 2.0, |v| v as f64);
                if let Some(bitmap) = contents.graphics_mut(id).bitmap_mut() {
                    emuera_content::draw_rotated(bitmap, &src, angle as f64, cx, cy);
                }
                Ok(1)
            }
            GGetFontSize { id } | GGetFontStyle { id } | GGetPen { id } | GGetPenWidth { id } | GGetBrush { id } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let image = contents.graphics(id).expect("created graphics");
                let fore = 0xff00_0000 | env.config.fore_color.to_packed_i64() as u32;
                let back = 0xff00_0000 | env.config.back_color.to_packed_i64() as u32;
                Ok(match call {
                    GGetFontSize { .. } => image.font.as_ref().map_or(0, |f| i64::from(f.1)),
                    GGetFontStyle { .. } => i64::from(image.font_style),
                    GGetPen { .. } => i64::from(image.pen.map_or(fore, |p| p.0)),
                    GGetPenWidth { .. } => i64::from(image.pen.map_or(1, |p| p.1)),
                    _ => i64::from(image.brush.unwrap_or(back)),
                })
            }
            GTextSize { text, font, size, style, height } => {
                let Some(font) = contents.fonts.resolve(&font) else { return Ok(0) };
                let (w, h) = emuera_content::measure_text(&font, &text, size.clamp(1, 4096) as f32, (style & 0xF) as i32);
                Ok(i64::from(if height { h } else { w }))
            }
            SpriteDisposeAll { include_csv } => Ok(contents.sprite_dispose_all(include_csv) as i64),
            GCreated { id } | GWidth { id } | GHeight { id } => {
                let Some((w, h)) = graphics_size(contents, graphics_id(id)?) else { return Ok(0) };
                Ok(match call { GWidth { .. } => i64::from(w), GHeight { .. } => i64::from(h), _ => 1 })
            }
            GCreate { id, width, height } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_some() { return Ok(0) }
                contents.graphics_mut(id).g_create(image_size(width)?, image_size(height)?)?;
                Ok(1)
            }
            GCreateFromFile { id, path } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_some() { return Ok(0) }
                let Ok(image) = load_image_from_path(emuera_core::ci_join(self.game_dir, "resources").join(path)) else { return Ok(0) };
                if image_size(i64::from(image.width())).is_err() || image_size(i64::from(image.height())).is_err() {
                    return Ok(0);
                }
                contents.graphics_mut(id).g_create_from_image(image);
                Ok(1)
            }
            GDispose { id } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                contents.graphics_mut(id).g_dispose();
                Ok(1)
            }
            GGetColor { id, x, y } => {
                let id = graphics_id(id)?;
                let Some(size) = graphics_size(contents, id) else { return Ok(-1) };
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                if !in_image(x, y, size) { return Ok(-1) }
                Ok(i64::from(contents.graphics(id).expect("created graphics").g_get_color(x, y)))
            }
            GClear { id, .. } | GFillRectangle { id, .. } | GSetColor { id, .. } |
            GSetBrush { id, .. } | GSetFont { id, .. } | GSetPen { id, .. } => {
                let id = graphics_id(id)?;
                let Some(size) = graphics_size(contents, id) else { return Ok(0) };
                let image = contents.graphics_mut(id);
                match call {
                    GClear { argb: color, .. } => image.g_clear(argb(color)?),
                    GFillRectangle { x, y, w, h, .. } => image.g_fill_rectangle(
                        graphics_rect(x, y, w, h)?, 0xff00_0000 | env.config.back_color.to_packed_i64() as u32,
                    ),
                    GSetColor { argb: color, x, y, .. } => {
                        let color = argb(color)?;
                        let (x, y) = (coordinate(x)?, coordinate(y)?);
                        if !in_image(x, y, size) { return Ok(0) }
                        image.g_set_color(color, x, y);
                    }
                    GSetBrush { argb: color, .. } => image.brush = Some(argb(color)?),
                    GSetFont { name, size, style, .. } => {
                        let Ok(size) = i32::try_from(size) else { return Ok(0) };
                        if size <= 0 { return Ok(0) }
                        image.font = Some((name, size));
                        image.font_style = i32::try_from(style).unwrap_or(0) & 0xF;
                    }
                    GSetPen { argb: color, width, .. } => image.pen = Some((argb(color)?, coordinate(width)?)),
                    _ => unreachable!(),
                }
                Ok(1)
            }
            GDrawSprite { id, name, x, y, size, color_matrix } => {
                let id = graphics_id(id)?;
                let Some((w, h)) = contents.sprite_size(&name) else { return Ok(0) };
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let dest = match size {
                    Some((w, h)) => graphics_rect(x, y, w, h)?,
                    None => Rect::new(coordinate(x)?, coordinate(y)?, w, h),
                };
                contents.draw_sprite(id, &name, dest, color_matrix.as_ref(), self.anime_start.elapsed().as_millis() as u64);
                Ok(1)
            }
            GDrawG { id, src_id, dest_x, dest_y, dest_w, dest_h, src_x, src_y, src_w, src_h, color_matrix } => {
                let (id, src_id) = (graphics_id(id)?, graphics_id(src_id)?);
                if graphics_size(contents, id).is_none() || graphics_size(contents, src_id).is_none() {
                    return Ok(0);
                }
                let dest = graphics_rect(dest_x, dest_y, dest_w, dest_h)?;
                let src = graphics_rect(src_x, src_y, src_w, src_h)?;
                contents.draw_graphics(id, src_id, dest, src, color_matrix.as_ref());
                Ok(1)
            }
            GDrawGWithMask { id, src_id, mask_id, dest_x, dest_y } => {
                let (id, src_id, mask_id) = (graphics_id(id)?, graphics_id(src_id)?, graphics_id(mask_id)?);
                let Some((dw, dh)) = graphics_size(contents, id) else { return Ok(0) };
                let Some((sw, sh)) = graphics_size(contents, src_id) else { return Ok(0) };
                let (x, y) = (coordinate(dest_x)?, coordinate(dest_y)?);
                if graphics_size(contents, mask_id) != Some((sw, sh))
                    || x < 0 || y < 0 || x > dw - sw || y > dh - sh
                {
                    return Ok(0);
                }
                contents.draw_graphics_with_mask(id, src_id, mask_id, x, y);
                Ok(1)
            }
            GSave { id, file_no } | GLoad { id, file_no } => {
                let id = graphics_id(id)?;
                if !(0..=i64::from(i32::MAX)).contains(&file_no) { return Ok(0) }
                let saving = matches!(call, GSave { .. });
                if graphics_size(contents, id).is_some() != saving { return Ok(0) }
                let dir = save_load::resolve_sav_dir(save_base, env.config);
                let path = dir.join(format!("img{file_no:04}.png"));
                if saving {
                    let saved = std::fs::create_dir_all(dir).is_ok()
                        && contents.graphics(id).expect("created graphics").g_save_png(path).is_ok();
                    return Ok(i64::from(saved));
                }
                let Ok(image) = load_image_from_path(path) else { return Ok(0) };
                if image_size(i64::from(image.width())).is_err() || image_size(i64::from(image.height())).is_err() {
                    return Ok(0);
                }
                contents.graphics_mut(id).g_create_from_image(image);
                Ok(1)
            }
            SpriteCreate { name, gid, rect } => {
                if name.is_empty() || contents.sprite_size(&name).is_some() { return Ok(0) }
                let gid = graphics_id(gid)?;
                let Some((w, h)) = graphics_size(contents, gid) else { return Ok(0) };
                let rect = match rect {
                    Some((x, y, rw, rh)) => {
                        let rect = graphics_rect(x, y, rw, rh)?;
                        // M1 parity: Creator.Method.cs:3465 checks only the far edge (X+W, Y+H) in [0, size].
                        if !end_fits(x, rw, w) || !end_fits(y, rh, h) {
                            return Err(EmueraError::code("Sprite rectangle outside graphics image"));
                        }
                        rect
                    }
                    None => Rect::new(0, 0, w, h),
                };
                let sprite = SpriteG::new(contents.graphics(gid).expect("created graphics"), rect);
                contents.insert_sprite(&name, Sprite::SpriteG(sprite));
                Ok(1)
            }
            SpriteCreated { name } => Ok(i64::from(contents.sprite_size(&name).is_some())),
            SpriteDispose { name } => Ok(i64::from(
                contents.sprite_size(&name).is_some() && contents.sprite_dispose(&name),
            )),
            SpriteWidth { ref name } | SpriteHeight { ref name } => {
                let (w, h) = contents.sprite_size(name).unwrap_or_default();
                Ok(i64::from(if matches!(call, SpriteWidth { .. }) { w } else { h }))
            }
            SpritePosX { ref name } | SpritePosY { ref name } => {
                if contents.sprite_size(name).is_none() { return Ok(0) }
                let (x, y) = *sprite_position(contents.sprite_mut(name).expect("created sprite"));
                Ok(i64::from(if matches!(call, SpritePosX { .. }) { x } else { y }))
            }
            SpriteMove { ref name, x, y } | SpriteSetPos { ref name, x, y } => {
                if contents.sprite_size(name).is_none() { return Ok(0) }
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                let pos = sprite_position(contents.sprite_mut(name).expect("created sprite"));
                *pos = if matches!(call, SpriteMove { .. }) {
                    (pos.0.wrapping_add(x), pos.1.wrapping_add(y))
                } else { (x, y) };
                Ok(1)
            }
            SpriteGetColor { name, x, y } => {
                let Some(size) = contents.sprite_size(&name) else { return Ok(-1) };
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                if !in_image(x, y, size) { return Ok(-1) }
                contents.sprite_get_color(&name, x, y).map(i64::from)
            }
            SpriteAnimeCreate { name, width, height } => {
                if name.is_empty() || contents.sprite_size(&name).is_some() { return Ok(0) }
                contents.insert_sprite(&name, Sprite::SpriteAnime(Animation::new(image_size(width)?, image_size(height)?)));
                Ok(1)
            }
            SpriteAnimeAddFrame { name, gid, x, y, w, h, offset_x, offset_y, delay } => {
                let gid = graphics_id(gid)?;
                let Some((gw, gh)) = graphics_size(contents, gid) else { return Ok(0) };
                if w <= 0 || h <= 0 || !fits_axis(x, w, gw) || !fits_axis(y, h, gh)
                    || !(1..=i64::from(i32::MAX)).contains(&delay)
                { return Ok(0) }
                let epoch = contents.graphics(gid).expect("created graphics").epoch;
                let Some(Sprite::SpriteAnime(sprite)) = contents.sprite_mut(&name) else { return Ok(0) };
                sprite.add_frame(SpriteSource::Graphics { id: gid, epoch },
                    graphics_rect(x, y, w, h)?, (coordinate(offset_x)?, coordinate(offset_y)?), delay as i32);
                Ok(1)
            }
            CbgSetG { .. } | CbgSetSprite { .. } | CbgSetBMapG { .. } | CbgSetButtonSprite { .. } |
            CbgClear | CbgClearButton | CbgRemoveRange { .. } | CbgRemoveBMap => self.execute_cbg(call),
        }
    }

    fn execute_cbg(&mut self, call: GraphicsCall) -> Result<i64, EmueraError> {
        use GraphicsCall::*;
        let cbg = &mut *self.cbg;
        let contents = &*self.contents;
        match call {
            CbgClear => cbg.clear(),
            CbgClearButton => cbg.clear_button(),
            CbgRemoveRange { zmin, zmax } => cbg.clear_range(zmin as i32, zmax as i32),
            CbgRemoveBMap => cbg.clear_bmap(),
            CbgSetBMapG { gid } => {
                let gid = graphics_id(gid)?;
                let Some(g) = contents.graphics(gid).filter(|g| g.is_created()) else { return Ok(0) };
                cbg.set_button_map_with_epoch(gid, g.epoch);
            }
            CbgSetG { gid, x, y, zdepth } => {
                let gid = graphics_id(gid)?;
                let Some(g) = contents.graphics(gid).filter(|g| g.is_created()) else { return Ok(0) };
                cbg.set_graphics_with_epoch(gid, Some(g.epoch), coordinate(x)?, coordinate(y)?, coordinate(zdepth)?)?;
            }
            CbgSetSprite { name, x, y, zdepth } => {
                if contents.sprite_size(&name).is_none() { return Ok(0) }
                cbg.set_sprite(&name, coordinate(x)?, coordinate(y)?, coordinate(zdepth)?)?;
            }
            CbgSetButtonSprite { button, img_n, img_b, x, y, zdepth, tooltip } => {
                if !(0..=0xff_ffff).contains(&button) { return Ok(0) }
                let (x, y, zdepth) = (coordinate(x)?, coordinate(y)?, coordinate(zdepth)?);
                if zdepth == 0 { return Err(EmueraError::code("CBG zdepth 0 is reserved for text")) }
                let normal = contents.sprite_size(&img_n).map(|_| img_n.as_str());
                let highlighted = contents.sprite_size(&img_b).map(|_| img_b.as_str());
                cbg.set_button_sprite(button as i32, normal, highlighted, x, y, zdepth, tooltip.as_deref())?;
            }
            _ => unreachable!(),
        }
        self.cbg_events.push(cbg_view(cbg, contents));
        Ok(1)
    }
}

fn fits_axis(start: i64, length: i64, size: i32) -> bool {
    let bounds = 0..=i64::from(size);
    bounds.contains(&start) && start.checked_add(length).is_some_and(|end| bounds.contains(&end))
}

fn end_fits(start: i64, length: i64, size: i32) -> bool {
    let bounds = 0..=i64::from(size);
    start.checked_add(length).is_some_and(|end| bounds.contains(&end))
}

fn cbg_view(cbg: &CbgState, contents: &ContentStore) -> CbgViewSnapshot {
    use emuera_console::{CbgLayerKind, CbgLayerView};
    let layers = cbg.entries().iter().filter(|entry| entry.zdepth != 0).map(|entry| {
        let (kind, size, dest_base_pos) = if let Some(id) = entry.graphics_id {
            let size = contents
                .graphics(id)
                .filter(|g| g.is_created() && entry.graphics_epoch.is_none_or(|e| g.epoch == e))
                .and_then(|g| g.bitmap())
                .map(|b| (b.width() as i32, b.height() as i32));
            (CbgLayerKind::Graphics { id }, size, (0, 0))
        } else {
            let name = entry.sprite.clone().unwrap_or_default();
            let size = contents.sprite_base_size(&name)
                .or_else(|| contents.sprite_base_size(entry.highlighted_sprite.as_deref()?));
            let pos = contents.sprite_pos(&name).unwrap_or((0, 0));
            (CbgLayerKind::Sprite { name, button_name: entry.highlighted_sprite.clone() }, size, pos)
        };
        let (width, height) = size.unwrap_or_default();
        CbgLayerView {
            kind, x: entry.x, y: entry.y, dest_base_pos, zdepth: entry.zdepth,
            is_button: entry.button.is_some(), button_value: entry.button.unwrap_or_default(),
            tooltip: entry.tooltip.clone(), width, height,
        }
    }).collect();
    CbgViewSnapshot { layers, has_button_map: cbg.has_active_button_map(contents) }
}

impl UserMethodInvoker for RuntimeMethodInvoker<'_> {
    fn graphics_font_name(&self, id: i64) -> String {
        i32::try_from(id)
            .ok()
            .and_then(|id| self.contents.graphics(id))
            .and_then(|g| g.font.as_ref().map(|f| f.0.clone()))
            .unwrap_or_default()
    }

    fn function_kind(&self, name: &str, ignore_case: bool) -> i64 {
        let label = self.program.find_label_by_name(name, ignore_case).map(|id| self.program.get_label(id));
        match label.map(|l| l.method_return_type) {
            None => 0,
            Some(None) => 1,
            Some(Some(ValueType::Int)) => 2,
            Some(Some(ValueType::Str)) => 3,
        }
    }

    fn function_names(&self) -> &[String] {
        self.program.sorted_function_names()
    }

    fn exe_dir(&self) -> Option<&Path> {
        Some(self.game_dir)
    }

    fn doing_function(&self) -> String {
        self.state
            .current_frame()
            .map(|fr| self.program.get_label(fr.current_label).name.to_string())
            .unwrap_or_default()
    }

    fn call_graphics(
        &mut self,
        call: GraphicsCall,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        self.execute_graphics(call, env).map_err(|err| attach_pos(err, env.position))
    }

    /// `Process.GetValue(SuperUserDefinedMethodTerm)`.
    fn call_user_method(
        &mut self,
        name: &str,
        args: &[Option<UserCallArg>],
        env: &mut EvalEnv<'_>,
    ) -> Result<Value, EmueraError> {
        let pos_ref = env.position;
        if self.state.method_stack >= MAX_METHOD_STACK {
            return Err(err_at(
                "関数の呼び出しスタックが溢れました(無限に再帰呼び出しされていませんか？)",
                pos_ref,
            ));
        }
        let program = self.program;
        let key = env.idents.norm_func(name);
        let Some(id) = program.resolve_non_event(&key) else {
            return Err(err_at(format!("式中関数\"@{name}\"が見つかりません"), pos_ref));
        };
        let label = program.get_label(id);
        let Some(ret_type) = label.method_return_type else {
            return Err(err_at(
                format!("関数@{}は#FUNCTION(S)が定義されていないため式中で呼び出せません", label.name),
                pos_ref,
            ));
        };
        if label.is_error {
            return Err(err_at(
                label
                    .err_message()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("関数@{}は読込時にエラーがあります", label.name)),
                pos_ref,
            ));
        }

        let llm_queries = self.llm_queries;
        let mut exec = self.exec_env(env);
        let bound =
            bind_user_call_args(&mut exec, label, args).map_err(|e| attach_pos(e, pos_ref))?;

        let saved_min = exec.state.current_min;
        let saved_line = exec.state.current_line();
        let saved_ret = exec.state.method_return.take();
        exec.state.method_stack += 1;
        exec.state.current_min = exec.state.function_count();

        let result = run_method(&mut exec, id, label, saved_line, bound, ret_type);

        if result.is_err() {
            let min = exec.state.current_min;
            exec.state.frames_mut().truncate(min);
        }
        exec.state.current_min = saved_min;
        exec.state.set_current_line(saved_line);
        exec.state.method_return = saved_ret;
        exec.state.method_stack -= 1;
        // A #FUNCTION can change exposed variables before the surrounding expression reads them.
        if let Some(queries) = llm_queries {
            *queries.borrow_mut() = LlmQueries::new(exec.llm);
        }
        result
    }

    fn get_private_var(
        &self,
        name: &str,
        indices: &[i64],
        env: &EvalEnvRef<'_>,
    ) -> Result<Value, EmueraError> {
        let pos = env.position;
        let (frame, label_id, index, key, def) = private_ctx(self.state, self.program, env.idents, name)
            .map_err(|e| attach_pos(e, pos))?;
        if def.is_ref {
            let label = self.program.get_label(label_id);
            let target = bound_ref(frame, label, env.idents, key).ok_or_else(|| {
                err_at(format!("参照型変数{name}は何も参照していません"), pos)
            })?;
            return ref_get(target, indices, env.vars, env.constant, self.state, self.program)
                .map_err(|e| attach_pos(e, pos));
        }
        let r = if def.is_const {
            def_default_get(def, indices)
        } else if def.scope == UserDefScope::PrivateDynamic {
            match frame.privates.get(index) {
                Some(slot) => slot.get(indices),
                None => def_default_get(def, indices),
            }
        } else {
            match self.state.static_privates.get(label_id, index) {
                Some(slot) => slot.get(indices),
                None => def_default_get(def, indices),
            }
        };
        r.map_err(|e| attach_pos(e, pos))
    }

    fn set_private_var(
        &mut self,
        name: &str,
        indices: &[i64],
        value: Value,
        env: &mut EvalEnv<'_>,
    ) -> Result<(), EmueraError> {
        let pos = env.position.map(PositionRef::to_owned);
        set_private_impl(self.state, self.program, env, name, indices, value)
            .map_err(|e| attach_pos(e, pos.as_ref().map(ScriptPosition::as_ref)))
    }

    fn plus_private_var(
        &mut self,
        name: &str,
        indices: &[i64],
        delta: i64,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        // 高速経路: 通常の DYNAMIC 整数プライベート変数 (FOR のカウンタ、`X += n` など) は
        // スロットを直接 1 回で読み書きする (位置情報の複製と 2 度の名前解決を避ける)。
        // STATIC (関数の #DIM の既定) も同様に、既存スロットがあれば直接更新する。
        let fast_slot = match private_ctx(self.state, self.program, env.idents, name) {
            Ok((_, label_id, index, _, def)) if !def.is_ref && !def.is_const => {
                if def.scope == UserDefScope::PrivateDynamic {
                    self.state.current_frame_mut().and_then(|frame| frame.privates.get_mut(index))
                } else {
                    self.state.static_privates.get_mut(label_id, index)
                }
            }
            _ => None,
        };
        if let Some(slot) = fast_slot
            && !slot.is_str
        {
            let off = slot.offset(indices).map_err(|e| attach_pos(e, env.position))?;
            let next = slot.ints[off].wrapping_add(delta);
            slot.ints[off] = next;
            return Ok(next);
        }
        let cur = {
            let r = EvalEnvRef {
                config: env.config,
                replace: env.replace,
                constant: env.constant,
                vars: &*env.vars,
                idents: env.idents,
                console: &*env.console,
                game_dir: env.game_dir,
                position: env.position,
            };
            self.get_private_var(name, indices, &r)?.as_int()?
        };
        let next = cur.wrapping_add(delta);
        self.set_private_var(name, indices, Value::Int(next), env)?;
        Ok(next)
    }

    fn private_var_lengths(
        &self,
        name: &str,
        env: &EvalEnvRef<'_>,
    ) -> Result<VarLengths, EmueraError> {
        let pos = env.position;
        let (frame, label_id, index, key, def) = private_ctx(self.state, self.program, env.idents, name)
            .map_err(|e| attach_pos(e, pos))?;
        if def.is_ref {
            let label = self.program.get_label(label_id);
            let target = bound_ref(frame, label, env.idents, key).ok_or_else(|| {
                err_at(format!("参照型変数{name}は何も参照していません"), pos)
            })?;
            return ref_lengths(target, env.vars, env.constant, self.state, self.program)
                .map_err(|e| attach_pos(e, pos));
        }
        if def.scope == UserDefScope::PrivateDynamic
            && let Some(slot) = frame.privates.get(index)
        {
            return Ok(VarLengths::from_slice(&slot.lengths));
        }
        Ok(VarLengths::from_slice(&def.lengths))
    }

    fn chk_data(&mut self, slot: i64, env: &mut EvalEnv<'_>) -> Result<i64, EmueraError> {
        if slot < 0 {
            return Err(err_at(
                format!("CHKDATAの引数に負の値({slot})が指定されました"),
                env.position,
            ));
        }
        if slot > i64::from(i32::MAX) {
            return Err(err_at(
                format!("CHKDATAの引数({slot})が大きすぎます"),
                env.position,
            ));
        }
        let base = self.data_dir(env.game_dir).to_path_buf();
        let result = save_load::check_data(&base, slot, env.config, env.vars);
        env.vars.set_results(result.data_message);
        Ok(data_state_code(result.state))
    }

    fn chk_chara_data(&mut self, name: &str, env: &mut EvalEnv<'_>) -> Result<i64, EmueraError> {
        let base = self.data_dir(env.game_dir).to_path_buf();
        let result = save_load::check_chara_data(&base, name, env.config, env.vars);
        env.vars.set_results(result.data_message);
        Ok(data_state_code(result.state))
    }

    fn find_chara_data(
        &mut self,
        pattern: &str,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        let base = self.data_dir(env.game_dir).to_path_buf();
        let files = save_load::get_dat_files(&base, true, pattern)
            .map_err(|e| attach_pos(e, env.position))?;
        let results = env.vars.str_1d_mut(VariableCode::RESULTS);
        for (dst, src) in results.iter_mut().zip(files.iter()) {
            *dst = Some(src.clone());
        }
        Ok(files.len() as i64)
    }
}

// =====================================================================================
// Error / position helpers
// =====================================================================================

/// Fills in `pos` when the error does not carry a position yet.
fn attach_pos(e: EmueraError, pos: Option<PositionRef<'_>>) -> EmueraError {
    let Some(pos) = pos else {
        return e;
    };
    match e {
        EmueraError::Code {
            message,
            position: None,
        } => EmueraError::Code {
            message,
            position: Some(pos.to_owned()),
        },
        EmueraError::Exe {
            message,
            position: None,
        } => EmueraError::Exe {
            message,
            position: Some(pos.to_owned()),
        },
        EmueraError::NotImpl {
            message,
            position: None,
        } => EmueraError::NotImpl {
            message,
            position: Some(pos.to_owned()),
        },
        EmueraError::IdentifierNotFound {
            name,
            message,
            position: None,
        } => EmueraError::IdentifierNotFound {
            name,
            message,
            position: Some(pos.to_owned()),
        },
        other => other,
    }
}

fn err_at(message: impl Into<String>, pos: Option<PositionRef<'_>>) -> EmueraError {
    EmueraError::Code {
        message: message.into(),
        position: pos.map(PositionRef::to_owned),
    }
}

fn current_position<'p>(env: &ExecEnv<'p>) -> Option<PositionRef<'p>> {
    let line = env.state.current_line()?;
    line_pos(env.program, line.label, line.index)
}

fn data_state_code(state: EraDataState) -> i64 {
    match state {
        EraDataState::Ok => 0,
        EraDataState::FileNotFound => 1,
        EraDataState::GameCodeMismatch => 2,
        EraDataState::VersionMismatch => 3,
        EraDataState::InvalidFile => 4,
    }
}

fn default_value(ty: ValueType) -> Value {
    match ty {
        ValueType::Int => Value::Int(0),
        ValueType::Str => Value::Str(String::new()),
    }
}

/// `FORCEKANA` conversion applied by `PRINTDATAK*` (`ExpressionMediator.ConvertStringType`).
fn convert_kana(text: String, mode: i64) -> String {
    let text = if mode == 3 {
        emuera_core::to_full_width(&text)
    } else {
        text
    };
    match mode {
        1 => text
            .chars()
            .map(|ch| match ch {
                '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309E}' => {
                    char::from_u32(ch as u32 + 0x60).unwrap_or(ch)
                }
                _ => ch,
            })
            .collect(),
        2 | 3 => text
            .chars()
            .map(|ch| match ch {
                '\u{30A1}'..='\u{30F6}' | '\u{30FD}'..='\u{30FE}' => {
                    char::from_u32(ch as u32 - 0x60).unwrap_or(ch)
                }
                _ => ch,
            })
            .collect(),
        _ => text,
    }
}

// =====================================================================================
// Line navigation helpers
// =====================================================================================

fn node_at(program: &Program, label: LabelId, index: usize) -> Option<&InstructionNode> {
    program
        .get_label(label)
        .lines
        .get(index)
        .and_then(|l| l.as_instruction())
}

fn line_pos(program: &Program, label: LabelId, index: usize) -> Option<PositionRef<'_>> {
    let fl = program.labels.get(label.0)?;
    let line = fl.lines.get(index)?;
    Some(PositionRef::new(&fl.position.filename, line.line_no))
}

fn pos_of(program: &Program, label: LabelId, index: usize) -> PositionRef<'_> {
    program.get_label(label).line_pos_ref(index)
}

/// Original `state.JumpTo(line idx)` + implicit `ShiftNextLine`: resume after line `idx`.
fn continue_after(env: &mut ExecEnv<'_>, label: LabelId, idx: usize) {
    let program = env.program;
    env.state.jump_to(LineId { label, index: idx });
    env.state.shift_next_line(program);
}

fn shift(env: &mut ExecEnv<'_>) -> Result<StepResult, EmueraError> {
    let program = env.program;
    env.state.shift_next_line(program);
    Ok(StepResult::Continue)
}

fn missing_link(code: FunctionCode) -> EmueraError {
    EmueraError::code(format!(
        "命令{}の対応する行が見つかりません(構文エラー)",
        code.canonical_name()
    ))
}

fn ev_int(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<i64, EmueraError> {
    env.with_eval_ctx(Some(pos), |ctx| eval_int(e, ctx))
}

fn ev_str(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<String, EmueraError> {
    env.with_eval_ctx(Some(pos), |ctx| eval_str(e, ctx))
}

fn ev_val(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<Value, EmueraError> {
    env.with_eval_ctx(Some(pos), |ctx| eval_expr(e, ctx))
}

/// String form of a call / goto target name (`Expr::Str` constant or `%FORM%`).
fn ev_name(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<String, EmueraError> {
    match e {
        Expr::Str(s) => Ok(s.to_string()),
        Expr::StrForm(sf) => env.with_eval_ctx(Some(pos), |ctx| eval_str_form(sf, ctx)),
        other => ev_str(env, pos, other),
    }
}

fn arg_text(
    env: &mut ExecEnv<'_>,
    pos: PositionRef<'_>,
    arg: &InstructionArg,
) -> Result<String, EmueraError> {
    match arg {
        InstructionArg::RawStr(s) => Ok(s.to_string()),
        InstructionArg::StrForm(sf) => {
            env.with_eval_ctx(Some(pos), |ctx| eval_str_form(sf, ctx))
        }
        InstructionArg::Str(e) | InstructionArg::OptStr(Some(e)) => ev_str(env, pos, e),
        _ => Ok(String::new()),
    }
}

/// `COUNT:0`, the implicit counter of `REPEAT`.
fn count_var() -> VariableRef {
    VariableRef {
        target: VarTarget::Builtin(VariableCode::COUNT),
        args: Box::new([Expr::Int(0)]),
        is_no_arg: false,
        value_type: ValueType::Int,
        is_const: false,
        is_calc: false,
        is_chara: false,
        is_ref: false,
        dimensions: 1,
    }
}

fn loop_continues(step: i64, end: i64, counter: i64) -> bool {
    (step > 0 && end > counter) || (step < 0 && end < counter)
}

// =====================================================================================
// Script stepping
// =====================================================================================

/// Executes the line at `state.current_line()` (or handles the end of the current function).
pub(crate) fn step_env(env: &mut ExecEnv<'_>) -> Result<StepResult, EmueraError> {
    let program = env.program;
    if env.state.current_frame().is_none() {
        return Ok(StepResult::Continue);
    }
    let line_id = match env.state.current_line() {
        Some(l) if l.index < program.get_label(l.label).lines.len() => l,
        _ => {
            function_end(env);
            return Ok(StepResult::Continue);
        }
    };
    let fl = program.get_label(line_id.label);
    let line = &fl.lines[line_id.index];
    // 性能: 位置と関数名は複製せず参照で渡す (毎ステップの確保を避ける)。
    let pos = PositionRef::new(&fl.position.filename, line.line_no);
    if let Some(frame) = env.state.current_frame() {
        env.console.emit_set_position(Some(pos), &frame.name);
    }
    let result = match &line.kind {
        // `$LABEL` line: nothing to do (`continue` in `runScriptProc`).
        LineKind::GotoLabel(_) => shift(env),
        LineKind::Invalid(inv) => Err(EmueraError::code(if inv.message.is_empty() {
            "読込に失敗した行が実行されました。エラーの詳細は読込時の警告を参照してください。"
                .to_string()
        } else {
            inv.message.to_string()
        })),
        LineKind::Instruction(node) => match instruction_arg(env, fl, node, pos) {
            Ok(arg) => exec_instruction(env, line_id, node, arg, pos),
            Err(e) => Err(e),
        },
    };
    result.map_err(|e| attach_pos(e, Some(pos)))
}

/// The parsed argument of `node`, building (and caching on the node) on first execution.
fn instruction_arg<'n>(
    env: &mut ExecEnv<'_>,
    fl: &FunctionLabel,
    node: &'n InstructionNode,
    pos: PositionRef<'_>,
) -> Result<&'n InstructionArg, EmueraError> {
    static VOID: InstructionArg = InstructionArg::Void;
    if let Some(arg) = node.arg.get() {
        return Ok(arg);
    }
    if node.is_error || (node.code.is_debug() && !env.debug_mode) {
        return Ok(&VOID);
    }
    let debug_mode = env.debug_mode;
    node.arg.get_or_try_init(|| {
        env.with_eval_ctx(Some(pos), |ctx| {
            build_instruction_arg(node.code, node.raw_arg(&fl.raw_arg_buf), ctx, debug_mode)
        })
    })
}

/// Falling off the end of a function (`NullLine` / next `FunctionLabelLine`).
fn function_end(env: &mut ExecEnv<'_>) {
    let program = env.program;
    let Some(frame) = env.state.current_frame() else {
        return;
    };
    if frame.is_method {
        let ty = program
            .get_label(frame.top_label)
            .method_return_type
            .unwrap_or(ValueType::Int);
        env.state.return_f(default_value(ty));
        return;
    }
    env.vars.set_result(0);
    do_return(env, 0);
}

/// `ProcessState.Return(ret)`.
fn do_return(env: &mut ExecEnv<'_>, ret: i64) {
    let program = env.program;
    loop {
        if env.state.function_count() <= env.state.current_min {
            return;
        }
        let Some(frame) = env.state.current_frame() else {
            return;
        };
        if frame.is_method {
            let ty = program
                .get_label(frame.top_label)
                .method_return_type
                .unwrap_or(ValueType::Int);
            env.state.return_f(default_value(ty));
            return;
        }
        if frame.is_jump {
            // JUMP: discard this frame and immediately RETURN from the caller as well.
            env.state.frames_mut().pop();
            continue;
        }
        if frame.is_event {
            let single = program.get_label(frame.current_label).is_single;
            let frame = env.state.current_frame_mut().expect("checked above");
            let next = if single && ret == 1 {
                frame.shift_event_next_group()
            } else {
                frame.shift_event_next()
            };
            if let Some(next_label) = next {
                reset_frame_for_label(frame, program.get_label(next_label));
                env.state.jump_to(LineId {
                    label: next_label,
                    index: 0,
                });
                return;
            }
        }
        env.state.pop_frame();
        if env.state.current_line().is_some() {
            env.state.shift_next_line(program);
        } else if env.state.frames().is_empty() && env.state.is_begun() {
            env.state.begin();
        }
        return;
    }
}

fn exec_instruction(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    use FunctionCode as C;
    if node.is_error {
        return Err(EmueraError::code(
            node.err_message()
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    "読込に失敗した行が実行されました。エラーの詳細は読込時の警告を参照してください。"
                        .to_string()
                }),
        ));
    }
    let code = node.code;
    if code.is_debug() && !env.debug_mode {
        return shift(env);
    }
    if env.in_method && !code.is_method_safe() {
        return Err(EmueraError::code(format!(
            "#FUNCTION指定された関数の中で命令{}は使用できません",
            code.canonical_name()
        )));
    }
    let label = line_id.label;
    let idx = line_id.index;

    match code {
        // ---------------- structured control flow ----------------
        C::IF => exec_if(env, line_id, node),
        C::ELSEIF | C::ELSE | C::CASE | C::CASEELSE | C::CATCH => {
            // Reached by falling out of the previous branch: leave the block.
            let end = node.jump_to_end().ok_or_else(|| missing_link(code))?;
            continue_after(env, label, end);
            Ok(StepResult::Continue)
        }
        C::ENDIF
        | C::ENDSELECT
        | C::ENDCATCH
        | C::DO
        | C::FUNC
        | C::ENDFUNC
        | C::DATA
        | C::DATAFORM
        | C::ENDDATA
        | C::DATALIST
        | C::ENDLIST => shift(env),
        C::SIF => {
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            if ev_int(env, pos, e)? != 0 {
                return shift(env);
            }
            let len = env.program.get_label(label).lines.len();
            match node.jump_to_line() {
                Some(target) if target < len => env.state.jump_to(LineId {
                    label,
                    index: target,
                }),
                Some(_) => env.state.set_current_line(None),
                None => {
                    let program = env.program;
                    env.state.shift_next_line(program);
                    env.state.shift_next_line(program);
                }
            }
            Ok(StepResult::Continue)
        }
        C::SELECTCASE => exec_select_case(env, line_id, node, arg, pos),
        C::REPEAT | C::FOR => exec_loop_head(env, line_id, node, arg, pos),
        C::REND | C::NEXT => exec_loop_tail(env, line_id, node, pos),
        C::WHILE => {
            let close = node.jump_to_line().ok_or_else(|| missing_link(code))?;
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            if ev_int(env, pos, e)? != 0 {
                shift(env)
            } else {
                continue_after(env, label, close);
                Ok(StepResult::Continue)
            }
        }
        C::WEND => {
            let head = node.jump_to_line().ok_or_else(|| missing_link(code))?;
            if loop_head_cond(env, label, head)? {
                continue_after(env, label, head);
                Ok(StepResult::Continue)
            } else {
                shift(env)
            }
        }
        C::LOOP => {
            let head = node.jump_to_line().ok_or_else(|| missing_link(code))?;
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            if ev_int(env, pos, e)? != 0 {
                continue_after(env, label, head);
                Ok(StepResult::Continue)
            } else {
                shift(env)
            }
        }
        C::BREAK => exec_break(env, line_id, node, pos),
        C::CONTINUE => exec_continue(env, line_id, node, pos),

        // ---------------- returns ----------------
        C::RETURN => {
            let values = match arg {
                InstructionArg::Return(exprs) if !exprs.is_empty() => {
                    let mut out = Vec::with_capacity(exprs.len());
                    for e in exprs {
                        out.push(ev_int(env, pos, e)?);
                    }
                    out
                }
                _ => Vec::new(),
            };
            if values.is_empty() {
                env.vars.set_result(0);
                do_return(env, 0);
            } else {
                env.vars.set_result_x(&values);
                let ret = env.vars.result();
                do_return(env, ret);
            }
            Ok(StepResult::Continue)
        }
        C::RETURNFORM => {
            let mut values = Vec::new();
            if let InstructionArg::ReturnForm(forms) = arg {
                for sf in forms {
                    let s = env.with_eval_ctx(Some(pos), |ctx| eval_str_form(sf, ctx))?;
                    for piece in s.split(',') {
                        let piece = piece.trim();
                        if piece.is_empty() {
                            continue;
                        }
                        values.push(parse_int_text(env, pos, piece)?);
                    }
                }
            }
            if values.is_empty() {
                values.push(0);
            }
            env.vars.set_result_x(&values);
            let ret = env.vars.result();
            do_return(env, ret);
            Ok(StepResult::Continue)
        }
        C::RETURNF => {
            let program = env.program;
            let frame = env
                .state
                .current_frame()
                .ok_or_else(|| EmueraError::exe("実行中の関数が存在しません"))?;
            if !frame.is_method {
                return Err(EmueraError::code(
                    "#FUNCTION指定のない関数でRETURNFが使用されています",
                ));
            }
            let ty = program
                .get_label(frame.top_label)
                .method_return_type
                .unwrap_or(ValueType::Int);
            let value = match arg {
                InstructionArg::ReturnF(Some(e)) => coerce_value(ev_val(env, pos, e)?, ty)?,
                _ => default_value(ty),
            };
            env.state.return_f(value);
            Ok(StepResult::Continue)
        }
        C::RESTART => {
            env.state.jump_to(LineId { label, index: 0 });
            Ok(StepResult::Continue)
        }

        // ---------------- calls / jumps / gotos ----------------
        C::CALL
        | C::CALLFORM
        | C::TRYCALL
        | C::TRYCALLFORM
        | C::TRYCCALL
        | C::TRYCCALLFORM
        | C::JUMP
        | C::JUMPFORM
        | C::TRYJUMP
        | C::TRYJUMPFORM
        | C::TRYCJUMP
        | C::TRYCJUMPFORM => exec_call(env, line_id, node, arg, pos),
        C::TRYCALLLIST | C::TRYJUMPLIST => exec_try_call_list(env, line_id, node),
        C::TRYGOTOLIST => exec_try_goto_list(env, line_id, node),
        C::GOTO | C::GOTOFORM | C::TRYGOTO | C::TRYGOTOFORM | C::TRYCGOTO | C::TRYCGOTOFORM => {
            exec_goto(env, line_id, node, arg, pos)
        }
        C::CALLEVENT => exec_call_event(env, line_id, node, arg),
        C::CALLF | C::CALLFORMF => exec_callf(env, arg, pos, false),
        C::TRYCALLF | C::TRYCALLFORMF => exec_callf(env, arg, pos, true),

        // ---------------- data lists ----------------
        C::PRINTDATA
        | C::PRINTDATAL
        | C::PRINTDATAW
        | C::PRINTDATAK
        | C::PRINTDATAKL
        | C::PRINTDATAKW
        | C::PRINTDATAD
        | C::PRINTDATADL
        | C::PRINTDATADW => exec_print_data(env, line_id, node, arg, pos),
        C::STRDATA => exec_str_data(env, line_id, node, arg, pos),

        // ---------------- references ----------------
        C::REF | C::REFBYNAME => exec_ref(env, arg, pos),

        // ---------------- input / wait ----------------
        C::WAIT | C::FORCEWAIT | C::WAITANYKEY | C::TWAIT => {
            if env.state.skip_print() {
                return shift(env);
            }
            let req = match (code, arg) {
                (C::TWAIT, InstructionArg::TWait(tw)) => {
                    let t = ev_int(env, pos, &tw.time)?;
                    let f = ev_int(env, pos, &tw.force)?;
                    let mut req = env.new_request(if f != 0 {
                        InputType::Void
                    } else {
                        InputType::EnterKey
                    });
                    req.timelimit = t;
                    req
                }
                (C::WAITANYKEY, _) => env.new_request(InputType::AnyKey),
                (C::FORCEWAIT, _) => {
                    let mut req = env.new_request(InputType::EnterKey);
                    req.stop_messkip = true;
                    req
                }
                _ => env.new_request(InputType::EnterKey),
            };
            env.request_script_input(req, PendingScriptInput::Wait)
        }
        C::INPUT
        | C::INPUTS
        | C::ONEINPUT
        | C::ONEINPUTS
        | C::TINPUT
        | C::TINPUTS
        | C::TONEINPUT
        | C::TONEINPUTS | C::BINPUT | C::BINPUTS | C::ONEBINPUT | C::ONEBINPUTS | C::INPUTANY => exec_input(env, code, arg, pos),
        C::INPUTMOUSEKEY => {
            let time = match arg {
                InstructionArg::OptInt(Some(e)) => ev_int(env, pos, e)?,
                _ => 0,
            };
            let mut req = env.new_request(InputType::PrimitiveMouseKey);
            if time > 0 {
                req.timelimit = time;
            }
            env.request_script_input(req, PendingScriptInput::MouseKey)
        }
        C::AWAIT => {
            let ms = match arg {
                InstructionArg::OptInt(Some(e)) => {
                    let ms = ev_int(env, pos, e)?;
                    if ms < 0 {
                        return Err(EmueraError::code(format!(
                            "AWAIT命令:負の値({ms})が指定されました"
                        )));
                    }
                    if ms > 10000 {
                        return Err(EmueraError::code(format!(
                            "AWAIT命令:10秒以上の待機時間({ms} ms)が指定されました"
                        )));
                    }
                    ms
                }
                _ => -1,
            };
            if env.in_method {
                return Err(EmueraError::code(
                    "#FUNCTION中で入力待ち命令を実行することはできません",
                ));
            }
            shift(env)?;
            Ok(StepResult::Await { ms })
        }

        // ---------------- system / save / load ----------------
        C::BEGIN | C::FORCE_BEGIN => {
            let keyword = match arg {
                InstructionArg::RawStr(s) => {
                    let trimmed = s.trim();
                    if env.config.ic_function {
                        trimmed.to_ascii_uppercase()
                    } else {
                        trimmed.to_string()
                    }
                }
                _ => String::new(),
            };
            // EM+EE (v55/v56 binaries) runs plain BEGIN as `SetBegin(keyword, force: true)`,
            // so e.g. erablue's `@SHOW_SHOP` → `CALL TRAIN_MAIN` → `BEGIN ABLUP` works there.
            // Emuera.NET (VVII) and 1824 keep the `__CAN_BEGIN__` state check.
            if code == C::FORCE_BEGIN || !env.config.emuera_net_vvii {
                env.state.force_begin_keyword(&keyword)?;
            } else {
                env.state.set_begin_keyword(&keyword)?;
            }
            do_return(env, 0);
            env.console.emit_reset_style();
            Ok(StepResult::Continue)
        }
        C::QUIT | C::FORCE_QUIT | C::QUIT_AND_RESTART | C::FORCE_QUIT_AND_RESTART => {
            env.state.restart_requested = matches!(code, C::QUIT_AND_RESTART | C::FORCE_QUIT_AND_RESTART);
            shift(env)?;
            Ok(StepResult::Quit)
        }
        C::THROW => {
            let msg = arg_text(env, pos, arg)?;
            Err(EmueraError::code_at(msg, pos.to_owned()))
        }
        C::SAVEGAME | C::LOADGAME => {
            if !env.state.system_state().can_save() {
                let func = env
                    .state
                    .frames()
                    .last()
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                return Err(EmueraError::code(format!(
                    "@{func}中でSAVEGAME/LOADGAME命令を実行することはできません"
                )));
            }
            // `saveCurrentState(true)`: the backup resumes after this line once the save/load
            // screen restores it; the live state has no active function (`Clone()` drops them).
            let program = env.program;
            env.state.shift_next_line(program);
            env.state.save_backup();
            let min = env.state.current_min;
            env.state.frames_mut().truncate(min);
            env.state.save_load_data(code == C::SAVEGAME);
            Ok(StepResult::Continue)
        }
        C::SAVEDATA => {
            let InstructionArg::SaveData(sd) = arg else {
                return Err(missing_link(code));
            };
            let slot = ev_int(env, pos, &sd.slot)?;
            if slot < 0 {
                return Err(EmueraError::code(format!(
                    "SAVEDATAの引数に負の値({slot})が指定されました"
                )));
            }
            if slot > i64::from(i32::MAX) {
                return Err(EmueraError::code(format!(
                    "SAVEDATAの引数({slot})が大きすぎます"
                )));
            }
            let desc = ev_str(env, pos, &sd.desc)?;
            if desc.contains('\n') {
                return Err(EmueraError::code(
                    "SAVEDATAのセーブテキストに改行文字が与えられました（セーブデータが破損するため改行文字は使えません）",
                ));
            }
            let base = env.save_base_dir().to_path_buf();
            match save_load::save_to(&base, slot, &desc, env.config, env.constant, env.vars) {
                Ok(()) => {
                    if env.idents.llm_enabled() {
                        let path = save_load::save_file_path(&base, env.config, slot)?;
                        env.llm.save_memory(&path);
                    }
                }
                Err(e @ EmueraError::NotImpl { .. }) => return Err(e),
                Err(_) => {
                    env.console
                        .emit_print("SAVEDATA命令によるセーブ中に予期しないエラーが発生しました");
                    env.console.emit_new_line();
                }
            }
            shift(env)
        }
        C::LOADDATA => {
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            let slot = ev_int(env, pos, e)?;
            if slot < 0 {
                return Err(EmueraError::code(format!(
                    "LOADDATAの引数に負の値({slot})が指定されました"
                )));
            }
            if slot > i64::from(i32::MAX) {
                return Err(EmueraError::code(format!(
                    "LOADDATAの引数({slot})が大きすぎます"
                )));
            }
            let base = env.save_base_dir().to_path_buf();
            let result = save_load::check_data(&base, slot, env.config, env.vars);
            if result.state != EraDataState::Ok {
                return Err(EmueraError::code("不正なデータをロードしようとしました"));
            }
            save_load::load_from(
                &base,
                slot,
                env.config,
                env.replace,
                env.constant,
                env.idents,
                env.vars,
            )?;
            env.llm.load_memory(&save_load::save_file_path(&base, env.config, slot)?, env.idents.llm_enabled());
            env.state.reset_static_privates();
            env.state.clear_function_list();
            env.state.set_current_line(None);
            env.state
                .set_system_state(SystemStateCode::LoadDataDataLoaded);
            Ok(StepResult::Continue)
        }
        C::DELDATA => {
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            let slot = to_u32_arg(ev_int(env, pos, e)?, "DELDATA", 1)?;
            let base = env.save_base_dir().to_path_buf();
            save_load::del_data(&base, slot, env.config)?;
            if env.idents.llm_enabled() {
                LlmMemoryStore::remove_for_sav(&save_load::save_file_path(&base, env.config, slot)?)?;
            }
            shift(env)
        }
        C::SAVEGLOBAL => {
            let base = env.save_base_dir().to_path_buf();
            save_load::save_global(&base, env.config, env.constant, env.vars)?;
            shift(env)
        }
        C::LOADGLOBAL => {
            let base = env.save_base_dir().to_path_buf();
            let ok = save_load::load_global(&base, env.config, env.constant, env.idents, env.vars)?;
            env.vars.set_result(i64::from(ok));
            shift(env)
        }
        C::RESETDATA => {
            env.llm.clear_transient();
            env.llm.memory = LlmMemoryStore::default();
            env.vars.reset_data(env.constant, env.replace);
            env.state.reset_static_privates();
            env.console.emit_reset_style();
            shift(env)
        }
        C::RESETGLOBAL => {
            env.vars.reset_global_with_ext(env.constant);
            shift(env)
        }
        C::SAVECHARA => {
            let InstructionArg::SaveChara(sc) = arg else {
                return Err(missing_link(code));
            };
            let file = ev_str(env, pos, &sc.filename)?;
            let desc = ev_str(env, pos, &sc.desc)?;
            let chara_num = env.vars.characters.len() as i64;
            let mut list: Vec<usize> = Vec::with_capacity(sc.charas.len());
            for (i, e) in sc.charas.iter().enumerate() {
                let v = to_u32_arg(ev_int(env, pos, e)?, "SAVECHARA", i + 3)?;
                if v >= chara_num {
                    return Err(EmueraError::code(format!(
                        "SAVECHARAの第{}引数の値がキャラ登録番号の範囲を超えています",
                        i + 3
                    )));
                }
                let v = v as usize;
                if list.contains(&v) {
                    return Err(EmueraError::code(format!(
                        "同一のキャラ登録番号({v})が複数回指定されました"
                    )));
                }
                list.push(v);
            }
            let base = env.save_base_dir().to_path_buf();
            save_load::save_chara(&base, &file, &desc, &list, env.config, env.vars)?;
            shift(env)
        }
        C::LOADCHARA => {
            let file = match arg {
                InstructionArg::Str(e) => ev_str(env, pos, e)?,
                other => arg_text(env, pos, other)?,
            };
            let base = env.save_base_dir().to_path_buf();
            let ok = save_load::load_chara(
                &base,
                &file,
                env.config,
                env.constant,
                env.idents,
                env.vars,
            )?;
            env.vars.set_result(i64::from(ok));
            shift(env)
        }
        C::SKIPDISP => {
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            let v = ev_int(env, pos, e)?;
            env.state.skip_disp = v != 0;
            env.vars.set_result(i64::from(env.state.skip_disp));
            env.console.emit_set_is_skip(env.state.skip_print());
            shift(env)
        }
        C::NOSKIP => {
            if node.jump_to_end().is_none() {
                return Err(EmueraError::code("対応するENDNOSKIPのないNOSKIPです"));
            }
            env.state.noskip_depth += 1;
            env.console.emit_set_is_skip(env.state.skip_print());
            shift(env)
        }
        C::ENDNOSKIP => {
            env.state.noskip_depth = env.state.noskip_depth.saturating_sub(1);
            env.console.emit_set_is_skip(env.state.skip_print());
            shift(env)
        }
        C::CALLTRAIN => {
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            let count = ev_int(env, pos, e)?;
            if count < 0 {
                return Err(EmueraError::code(
                    "CALLTRAIN命令の引数に負の値は指定できません",
                ));
            }
            let selectcom = env.vars.int_1d(VariableCode::SELECTCOM);
            if count >= selectcom.len() as i64 {
                return Err(EmueraError::code(
                    "CALLTRAIN命令の引数の値がSELECTCOMの要素数を超えています",
                ));
            }
            env.state.calltrain_commands =
                selectcom[1..=count as usize].to_vec();
            env.state.calltrain_active = true;
            env.state.calltrain_count = count;
            env.state.calltrain_index = 0;
            shift(env)
        }
        C::STOPCALLTRAIN => {
            if env.state.calltrain_active {
                env.state.calltrain_active = false;
                env.state.calltrain_count = 0;
                env.state.calltrain_index = 0;
                env.state.calltrain_commands.clear();
                let key = env.idents.norm_func("CALLTRAINEND");
                if let Some(id) = env.program.resolve_non_event(&key) {
                    let label = env.program.get_label(id);
                    check_callable(label)?;
                    let bound: Vec<BoundArg> =
                        label.params.iter().map(|_| BoundArg::Skip).collect();
                    let frame = CallFrame::new_call(
                        label.name.as_ref(),
                        id,
                        label.key.as_ref(),
                        Some(line_id),
                    );
                    enter_frame(env, frame, bound)?;
                    env.state.skip_disp = false;
                    env.console.emit_set_is_skip(env.state.skip_print());
                    return Ok(StepResult::Continue);
                }
                env.state.skip_disp = false;
                env.console.emit_set_is_skip(env.state.skip_print());
            }
            shift(env)
        }
        C::DOTRAIN => {
            match env.state.system_state() {
                SystemStateCode::TrainCallEventTrain
                | SystemStateCode::TrainCallShowStatus
                | SystemStateCode::TrainCallShowUserCom
                | SystemStateCode::TrainCallEventComEnd => {}
                other => {
                    return Err(EmueraError::code(format!(
                        "DOTRAIN命令をこの位置で実行することはできません({other:?})"
                    )));
                }
            }
            env.state.calltrain_active = false;
            env.state.calltrain_count = 0;
            env.state.calltrain_index = 0;
            env.state.calltrain_commands.clear();
            let InstructionArg::Int(e) = arg else {
                return Err(missing_link(code));
            };
            let train = ev_int(env, pos, e)?;
            if train < 0 {
                return Err(EmueraError::code("DOTRAIN命令に0未満の値が渡されました"));
            }
            let train_len = env.with_eval_ctx(Some(pos), |ctx| {
                emuera_script::var_eval::builtin_var_lengths(VariableCode::TRAINNAME, ctx)
            })?;
            if train as usize >= train_len.first().copied().unwrap_or(0) {
                return Err(EmueraError::code(
                    "DOTRAIN命令にTRAINNAMEの配列数以上の値が渡されました",
                ));
            }
            // `doTrainSelectCom`: system_proc reads it from `train_com_index` in TrainDoTrain.
            env.state.train_com_index = train as usize;
            env.state.set_system_state(SystemStateCode::TrainDoTrain);
            shift(env)
        }

        // ---------------- everything else ----------------
        _ => {
            let _ = idx;
            match exec_ops::exec_non_flow_instruction(env, code, arg)? {
                StepResult::Continue => shift(env),
                StepResult::WaitInput(req) => Ok(StepResult::WaitInput(req)),
                StepResult::Await { ms } => {
                    shift(env)?;
                    Ok(StepResult::Await { ms })
                }
                StepResult::AwaitAsync(req) => {
                    shift(env)?;
                    Ok(StepResult::AwaitAsync(req))
                }
                StepResult::Quit => Ok(StepResult::Quit),
            }
        }
    }
}

fn to_u32_arg(value: i64, func: &str, argnum: usize) -> Result<i64, EmueraError> {
    if value < 0 {
        return Err(EmueraError::code(format!(
            "{func}の第{argnum}引数に負の値({value})が指定されました"
        )));
    }
    if value > i64::from(i32::MAX) {
        return Err(EmueraError::code(format!(
            "{func}の第{argnum}引数の値({value})が大きすぎます"
        )));
    }
    Ok(value)
}

/// Parses one `RETURNFORM` item: a plain integer, or an integer expression.
fn parse_int_text(
    env: &mut ExecEnv<'_>,
    pos: PositionRef<'_>,
    text: &str,
) -> Result<i64, EmueraError> {
    if let Ok(v) = text.parse::<i64>() {
        return Ok(v);
    }
    env.with_eval_ctx(Some(pos), |ctx| {
        let expr = {
            let mut pctx = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: &mut *ctx.diag,
                allow_private_vars: ctx.private_var_defs,
                position: ctx.position.map(PositionRef::to_owned),
            };
            parse_expression_str(text, &mut pctx)?
        };
        if expr.value_type() != ValueType::Int {
            return Err(EmueraError::code(format!(
                "RETURNFORMの引数\"{text}\"が整数式ではありません"
            )));
        }
        eval_int(&expr, ctx)
    })
}

fn coerce_value(v: Value, ty: ValueType) -> Result<Value, EmueraError> {
    match (v, ty) {
        (Value::Int(i), ValueType::Int) => Ok(Value::Int(i)),
        (Value::Str(s), ValueType::Str) => Ok(Value::Str(s)),
        (Value::Int(i), ValueType::Str) => Ok(Value::Str(i.to_string())),
        (Value::Str(_), ValueType::Int) => {
            Err(EmueraError::code("文字列型の値を整数型として扱うことはできません"))
        }
    }
}

// ---------------- IF / SELECTCASE ----------------

fn exec_if(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let label = line_id.label;
    let mut idx = line_id.index;
    let mut cur = node;
    loop {
        match cur.code {
            FunctionCode::IF | FunctionCode::ELSEIF => {
                let pos = pos_of(program, label, idx);
                if cur.is_error {
                    return Err(EmueraError::code_at(
                        cur.err_message().unwrap_or_default(),
                        pos.to_owned(),
                    ));
                }
                let InstructionArg::Int(e) =
                    instruction_arg(env, program.get_label(label), cur, pos)
                        .map_err(|err| attach_pos(err, Some(pos)))?
                else {
                    return Err(missing_link(cur.code));
                };
                if ev_int(env, pos, e).map_err(|err| attach_pos(err, Some(pos)))? != 0 {
                    continue_after(env, label, idx);
                    return Ok(StepResult::Continue);
                }
                let next = cur.jump_to_line().ok_or_else(|| missing_link(cur.code))?;
                idx = next;
                cur = node_at(program, label, next).ok_or_else(|| missing_link(FunctionCode::IF))?;
            }
            FunctionCode::ELSE | FunctionCode::ENDIF => {
                continue_after(env, label, idx);
                return Ok(StepResult::Continue);
            }
            other => return Err(missing_link(other)),
        }
    }
}

fn exec_select_case(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let label = line_id.label;
    let InstructionArg::SelectCase(sel) = arg else {
        return Err(missing_link(FunctionCode::SELECTCASE));
    };
    let value = ev_val(env, pos, sel)?;
    for &case_idx in node.case_jumps() {
        let case_idx = case_idx as usize;
        let Some(case_node) = node_at(program, label, case_idx) else {
            continue;
        };
        if case_node.is_error {
            continue;
        }
        match case_node.code {
            FunctionCode::CASE => {
                let case_pos = line_pos(program, label, case_idx).unwrap_or(pos);
                let InstructionArg::Case(cases) =
                    instruction_arg(env, program.get_label(label), case_node, case_pos)
                        .map_err(|e| attach_pos(e, Some(case_pos)))?
                else {
                    continue;
                };
                let matched = env.with_eval_ctx(Some(case_pos), |ctx| {
                    for c in cases {
                        if eval_case_match(&value, c, ctx)? {
                            return Ok(true);
                        }
                    }
                    Ok::<bool, EmueraError>(false)
                });
                if matched.map_err(|e| attach_pos(e, Some(case_pos)))? {
                    continue_after(env, label, case_idx);
                    return Ok(StepResult::Continue);
                }
            }
            _ => {
                // CASEELSE or ENDSELECT
                continue_after(env, label, case_idx);
                return Ok(StepResult::Continue);
            }
        }
    }
    match node.jump_to_end() {
        Some(end) => continue_after(env, label, end),
        None => return Err(missing_link(FunctionCode::SELECTCASE)),
    }
    Ok(StepResult::Continue)
}

// ---------------- loops ----------------

fn exec_loop_head(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let label = line_id.label;
    let close = node.jump_to_line().ok_or_else(|| missing_link(node.code))?;
    let (var, start_e, end_e, step_e) = match arg {
        InstructionArg::For(f) => (f.var.clone(), Some(&f.start), &f.end, f.step.as_ref()),
        InstructionArg::Int(end) => {
            if node.code == FunctionCode::REPEAT && env.idents.is_forbidden_var(VariableCode::COUNT) {
                return Err(EmueraError::code(
                    "呼び出された変数\"COUNT\"は設定により使用が禁止されています",
                ));
            }
            (count_var(), None, end, None)
        }
        _ => return Err(missing_link(node.code)),
    };
    let (counter, end, step) = env.with_eval_ctx(Some(pos), |ctx| {
        let start = match start_e {
            Some(e) => eval_int(e, ctx)?,
            None => 0,
        };
        set_var_int(&var, start, ctx)?;
        let end = eval_int(end_e, ctx)?;
        let step = match step_e {
            Some(e) => eval_int(e, ctx)?,
            None => 1,
        };
        let counter = get_var_int(&var, ctx)?;
        Ok::<_, EmueraError>((counter, end, step))
    })?;
    let enter = loop_continues(step, end, counter);
    if let Some(frame) = env.state.current_frame_mut() {
        if enter {
            frame.loop_states.insert(
                line_id.index,
                LoopRuntimeState {
                    head: line_id,
                    var: std::sync::Arc::new(var),
                    counter,
                    end,
                    step,
                },
            );
        } else {
            frame.loop_states.remove(&line_id.index);
        }
    }
    if enter {
        shift(env)
    } else {
        continue_after(env, label, close);
        Ok(StepResult::Continue)
    }
}

/// Advances the counter of the `FOR`/`REPEAT` at `head`; returns whether the loop continues, or
/// `None` when the loop has no runtime state (entered without passing its head).
fn advance_loop(
    env: &mut ExecEnv<'_>,
    head: usize,
    pos: PositionRef<'_>,
) -> Result<Option<bool>, EmueraError> {
    // NEXT/REND は毎周回ここを通る。ループ変数は Arc で共有しているので、状態を取り出さずに
    // 参照だけ複製して評価し、カウンタをその場で更新する。
    let Some((var, step, end)) = env
        .state
        .current_frame()
        .and_then(|f| f.loop_states.get(&head))
        .map(|st| (st.var.clone(), st.step, st.end))
    else {
        return Ok(None);
    };
    let counter = env.with_eval_ctx(Some(pos), |ctx| plus_var_int(&var, step, ctx))?;
    let cont = loop_continues(step, end, counter);
    if let Some(frame) = env.state.current_frame_mut() {
        if cont {
            if let Some(st) = frame.loop_states.get_mut(&head) {
                st.counter = counter;
            }
        } else {
            frame.loop_states.remove(&head);
        }
    }
    Ok(Some(cont))
}

fn exec_loop_tail(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let head = node.jump_to_line().ok_or_else(|| missing_link(node.code))?;
    match advance_loop(env, head, pos)? {
        Some(true) => {
            continue_after(env, line_id.label, head);
            Ok(StepResult::Continue)
        }
        _ => shift(env),
    }
}

fn loop_head_cond(env: &mut ExecEnv<'_>, label: LabelId, head: usize) -> Result<bool, EmueraError> {
    let program = env.program;
    let head_node = node_at(program, label, head).ok_or_else(|| missing_link(FunctionCode::WHILE))?;
    let pos = pos_of(program, label, head);
    let InstructionArg::Int(e) = instruction_arg(env, program.get_label(label), head_node, pos)?
    else {
        return Err(missing_link(head_node.code));
    };
    Ok(ev_int(env, pos, e)? != 0)
}

fn exec_break(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let label = line_id.label;
    let close = node.jump_to_line().ok_or_else(|| missing_link(node.code))?;
    let head = node_at(program, label, close)
        .and_then(|n| n.jump_to_line())
        .ok_or_else(|| missing_link(node.code))?;
    let head_code = node_at(program, label, head).map(|n| n.code);
    if matches!(head_code, Some(FunctionCode::REPEAT | FunctionCode::FOR)) {
        // eramaker compatibility: COUNT advances on BREAK as well.
        if let Some(st) = env
            .state
            .current_frame()
            .and_then(|f| f.loop_states.get(&head))
            .cloned()
        {
            env.with_eval_ctx(Some(pos), |ctx| plus_var_int(&st.var, st.step, ctx))?;
        }
    }
    if let Some(frame) = env.state.current_frame_mut() {
        frame.loop_states.remove(&head);
    }
    continue_after(env, label, close);
    Ok(StepResult::Continue)
}

fn exec_continue(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let label = line_id.label;
    let close = node.jump_to_line().ok_or_else(|| missing_link(node.code))?;
    let head = node_at(program, label, close)
        .and_then(|n| n.jump_to_line())
        .ok_or_else(|| missing_link(node.code))?;
    let head_code = node_at(program, label, head)
        .map(|n| n.code)
        .ok_or_else(|| missing_link(node.code))?;
    let cont = match head_code {
        FunctionCode::REPEAT | FunctionCode::FOR => {
            advance_loop(env, head, pos)?.unwrap_or(false)
        }
        FunctionCode::WHILE => loop_head_cond(env, label, head)?,
        FunctionCode::DO => {
            let loop_node = node_at(program, label, close).ok_or_else(|| missing_link(node.code))?;
            if loop_node.is_error {
                return Err(EmueraError::code(
                    loop_node.err_message().unwrap_or_default(),
                ));
            }
            let lpos = line_pos(program, label, close).unwrap_or(pos);
            let InstructionArg::Int(e) =
                instruction_arg(env, program.get_label(label), loop_node, lpos)?
            else {
                return Err(missing_link(FunctionCode::LOOP));
            };
            ev_int(env, lpos, e)? != 0
        }
        _ => return Err(EmueraError::exe("異常なCONTINUE")),
    };
    if cont {
        continue_after(env, label, head);
    } else {
        continue_after(env, label, close);
    }
    Ok(StepResult::Continue)
}

// =====================================================================================
// Calls
// =====================================================================================

/// Argument value bound to one formal parameter at call time.
enum BoundArg {
    Val(Value),
    Ref(ResolvedRefTarget),
    /// System call without arguments: the parameter keeps its current value.
    Skip,
}

/// Evaluates `CALL` arguments (already converted against the formal parameters) in the caller.
fn bind_converted(
    env: &mut ExecEnv<'_>,
    pos: PositionRef<'_>,
    conv: &ConvertedCallArgs,
) -> Result<Vec<BoundArg>, EmueraError> {
    let mut out = Vec::with_capacity(conv.values.len());
    for val in &conv.values {
        out.push(match val {
            CallArgValue::Expr(e) => BoundArg::Val(ev_val(env, pos, e)?),
            CallArgValue::AutoToStr(e) => BoundArg::Val(Value::Str(ev_int(env, pos, e)?.to_string())),
            CallArgValue::DefaultInt(v) => BoundArg::Val(Value::Int(*v)),
            CallArgValue::DefaultStr(s) => BoundArg::Val(Value::Str(s.to_string())),
            CallArgValue::RefVar(v) => BoundArg::Ref(env.resolve_var_ref_target(v)?),
        });
    }
    Ok(out)
}

/// Binds expression-function arguments (`UserCallArg`) to `label`'s formal parameters.
fn bind_user_call_args(
    env: &mut ExecEnv<'_>,
    label: &FunctionLabel,
    args: &[Option<UserCallArg>],
) -> Result<Vec<BoundArg>, EmueraError> {
    if args.len() > label.params.len() {
        return Err(EmueraError::code(format!(
            "関数@{}に指定された引数が多すぎます({}/{})",
            label.name,
            args.len(),
            label.params.len()
        )));
    }
    let mut out = Vec::with_capacity(label.params.len());
    for (i, p) in label.params.iter().enumerate() {
        let ty = p.var.value_type;
        let bound = match args.get(i).and_then(|a| a.as_ref()) {
            Some(UserCallArg::Ref(v)) if p.is_ref => BoundArg::Ref(env.resolve_var_ref_target(v)?),
            Some(UserCallArg::Ref(v)) => {
                let val = env.with_eval_ctx(None, |ctx| get_var_value(v, ctx))?;
                BoundArg::Val(coerce_value(val, ty)?)
            }
            Some(UserCallArg::Val(_)) if p.is_ref => {
                return Err(EmueraError::code(format!(
                    "関数@{}の第{}引数は参照型変数のため変数を指定してください",
                    label.name,
                    i + 1
                )));
            }
            Some(UserCallArg::Val(v)) => BoundArg::Val(coerce_value(v.clone(), ty)?),
            None if p.is_ref => {
                return Err(EmueraError::code(format!(
                    "関数@{}の第{}引数が省略されています",
                    label.name,
                    i + 1
                )));
            }
            None => BoundArg::Val(p.default_val.clone().unwrap_or_else(|| default_value(ty))),
        };
        out.push(bound);
    }
    Ok(out)
}

/// 未確保スロットの読み出し: 定義の初期値をそのまま返す ([`slot_from_def`] で配列全体を作って捨てない)。
fn def_default_get(def: &UserDefinedVarDef, indices: &[i64]) -> Result<Value, EmueraError> {
    let off = PrivateSlot::offset_for(&def.lengths, indices)?;
    Ok(if def.is_str {
        Value::Str(def.default_str.get(off).cloned().unwrap_or_default())
    } else {
        Value::Int(def.default_int.get(off).copied().unwrap_or(0))
    })
}

fn slot_from_def(def: &UserDefinedVarDef) -> PrivateSlot {
    let mut slot = PrivateSlot::new(def.is_str, def.lengths.clone());
    if def.is_str {
        for (dst, src) in slot.strs.iter_mut().zip(&def.default_str) {
            *dst = Some(src.clone());
        }
    } else {
        for (dst, src) in slot.ints.iter_mut().zip(&def.default_int) {
            *dst = *src;
        }
    }
    slot
}

/// `FunctionLabelLine.In()`: fresh dynamic privates and per-label runtime state.
fn reset_frame_for_label(frame: &mut CallFrame, label: &FunctionLabel) {
    frame.privates.clear();
    for (index, def) in label.private_vars().values().enumerate() {
        if def.scope == UserDefScope::PrivateDynamic && !def.is_ref && !def.is_const {
            frame.privates.insert(index, slot_from_def(def));
        }
    }
    frame.ref_binds.clear();
    frame.ref_args.clear();
    frame.loops.clear();
    frame.loop_states.clear();
}

/// `ProcessState.IntoFunction`: initializes privates, binds `REF` parameters, pushes the frame
/// and assigns value parameters inside the new frame.
fn enter_frame(
    env: &mut ExecEnv<'_>,
    mut frame: CallFrame,
    bound: Vec<BoundArg>,
) -> Result<(), EmueraError> {
    let program = env.program;
    let label = program.get_label(frame.current_label);
    reset_frame_for_label(&mut frame, label);
    frame.ref_args = vec![None; label.params.len()];
    let mut values: Vec<(usize, Value)> = Vec::new();
    for (i, (param, b)) in label.params.iter().zip(bound).enumerate() {
        match b {
            BoundArg::Ref(target) => {
                if let VarTarget::UserPrivate(n) = &param.var.target {
                    frame
                        .ref_binds
                        .insert(env.idents.norm_var(n), Some(target.clone()));
                }
                frame.ref_args[i] = Some(target);
            }
            BoundArg::Val(v) => values.push((i, v)),
            BoundArg::Skip => {}
        }
    }
    env.state.push_frame(frame);
    if values.is_empty() {
        return Ok(());
    }
    let pos = label.position.as_ref();
    for (i, v) in values {
        let var = &label.params[i].var;
        env.with_eval_ctx(Some(pos), |ctx| match (var.value_type, v) {
            (ValueType::Int, Value::Int(x)) => set_var_int(var, x, ctx),
            (ValueType::Str, Value::Str(s)) => set_var_str(var, s, ctx),
            (ValueType::Str, Value::Int(x)) => set_var_str(var, x.to_string(), ctx),
            (ValueType::Int, Value::Str(_)) => Err(EmueraError::code(format!(
                "関数@{}の第{}引数の型が一致しません",
                label.name,
                i + 1
            ))),
        })?;
    }
    Ok(())
}

/// Executes a `#FUNCTION` frame to completion (`runScriptProc` inside `GetValue`).
fn run_method(
    exec: &mut ExecEnv<'_>,
    id: LabelId,
    label: &FunctionLabel,
    return_line: Option<LineId>,
    bound: Vec<BoundArg>,
    ret_type: ValueType,
) -> Result<Value, EmueraError> {
    let mut frame = CallFrame::new_call(label.name.as_ref(), id, label.key.as_ref(), return_line);
    frame.is_method = true;
    enter_frame(exec, frame, bound)?;
    while exec.state.function_count() > exec.state.current_min {
        match step_env(exec)? {
            StepResult::Continue => {}
            _ => {
                return Err(EmueraError::code(format!(
                    "#FUNCTION関数@{}の中で入力待ち・終了等の命令は実行できません",
                    label.name
                )));
            }
        }
    }
    match exec.state.method_return.take() {
        Some(v) => coerce_value(v, ret_type),
        None => Ok(default_value(ret_type)),
    }
}

fn push_system_call(
    env: &mut ExecEnv<'_>,
    name: &str,
    is_event: bool,
    args: Option<&[Value]>,
) -> Result<bool, EmueraError> {
    let program = env.program;
    let key = env.idents.norm_func(name);
    if is_event {
        let Some(bucket) = program.event_bucket(&key) else {
            return Ok(false);
        };
        let Some(frame) = CallFrame::new_event(name, bucket, key.clone(), None) else {
            return Ok(false);
        };
        enter_frame(env, frame, Vec::new())?;
        return Ok(true);
    }
    let Some(id) = program.resolve_non_event(&key) else {
        return Ok(false);
    };
    let label = program.get_label(id);
    check_callable(label)?;
    let bound = match args {
        None => label.params.iter().map(|_| BoundArg::Skip).collect(),
        Some(values) => {
            if values.len() > label.params.len() {
                return Err(EmueraError::code(format!(
                    "関数@{}に指定された引数が多すぎます({}/{})",
                    label.name,
                    values.len(),
                    label.params.len()
                )));
            }
            let mut out = Vec::with_capacity(label.params.len());
            for (i, p) in label.params.iter().enumerate() {
                out.push(match values.get(i) {
                    Some(_) if p.is_ref => {
                        return Err(EmueraError::code(format!(
                            "関数@{}の第{}引数は参照型のためシステムから値を渡せません",
                            label.name,
                            i + 1
                        )));
                    }
                    Some(v) => BoundArg::Val(coerce_value(v.clone(), p.var.value_type)?),
                    None if p.is_ref => BoundArg::Skip,
                    None => BoundArg::Val(
                        p.default_val
                            .clone()
                            .unwrap_or_else(|| default_value(p.var.value_type)),
                    ),
                });
            }
            out
        }
    };
    let frame = CallFrame::new_call(label.name.as_ref(), id, label.key.as_ref(), None);
    enter_frame(env, frame, bound)?;
    Ok(true)
}

/// `CalledFunction.CallFunction` validity checks for a non-event target.
fn check_callable(label: &FunctionLabel) -> Result<(), EmueraError> {
    if label.method_return_type.is_some() {
        return Err(EmueraError::code(format!(
            "#FUNCTION(S)が定義された関数@{}({}:{}行目)に対し通常のCALLが行われました",
            label.name, label.position.filename, label.position.line_no
        )));
    }
    if label.is_error {
        return Err(EmueraError::code(
            label
                .err_message()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("関数@{}は読込時にエラーがあります", label.name)),
        ));
    }
    Ok(())
}

fn is_jump_code(code: FunctionCode) -> bool {
    matches!(
        code,
        FunctionCode::JUMP
            | FunctionCode::JUMPFORM
            | FunctionCode::TRYJUMP
            | FunctionCode::TRYJUMPFORM
            | FunctionCode::TRYCJUMP
            | FunctionCode::TRYCJUMPFORM
            | FunctionCode::TRYJUMPLIST
    )
}

/// `TRYC*` failure target: the `CATCH` line of the block (resume after it), else `ENDCATCH`.
fn catch_target(program: &Program, label: LabelId, open: usize, node: &InstructionNode) -> Option<usize> {
    let end = node.jump_to_end()?;
    for i in open + 1..end {
        if let Some(n) = node_at(program, label, i)
            && n.code == FunctionCode::CATCH
            && n.jump_to_end() == Some(end)
        {
            return Some(i);
        }
    }
    Some(end)
}

/// A missing call/goto target under `TRY*`: skip (or enter the `CATCH` block for `TRYC*`).
fn try_failed(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
) -> Result<StepResult, EmueraError> {
    if node.code.is_try_c() {
        let target = catch_target(env.program, line_id.label, line_id.index, node)
            .ok_or_else(|| missing_link(node.code))?;
        continue_after(env, line_id.label, target);
        Ok(StepResult::Continue)
    } else {
        shift(env)
    }
}

enum CallTarget {
    Label(LabelId),
    Event(String),
}

/// Resolves a (normalized) call target; `Err` for illegal targets, `Ok(None)` when absent.
fn resolve_call_target(
    env: &ExecEnv<'_>,
    node: Option<&InstructionNode>,
    name: &str,
    key: &str,
) -> Result<Option<CallTarget>, EmueraError> {
    if let Some(n) = node {
        if let Some(id) = n.jump_to_label() {
            return Ok(Some(CallTarget::Label(id)));
        }
        if let Some(ev) = n.jump_to_event() {
            return Ok(Some(CallTarget::Event(ev.to_owned())));
        }
    }
    if let Some(id) = env.program.resolve_non_event(key) {
        return Ok(Some(CallTarget::Label(id)));
    }
    if env.program.event_bucket(key).is_some() {
        if env.config.compati_call_event {
            return Ok(Some(CallTarget::Event(key.to_string())));
        }
        return Err(EmueraError::code(format!(
            "イベント関数@{name}に対し通常のCALLが行われました(このエラーは互換性オプション「CompatiCallEvent」により無視できます)"
        )));
    }
    Ok(None)
}

/// Pushes the frame for a resolved call target; `false` when an event target has no labels.
#[allow(clippy::too_many_arguments)]
fn enter_call_target(
    env: &mut ExecEnv<'_>,
    pos: PositionRef<'_>,
    target: CallTarget,
    fname: &str,
    args: &[Option<Expr>],
    converted: Option<&ConvertedCallArgs>,
    return_address: LineId,
    is_jump: bool,
) -> Result<bool, EmueraError> {
    let program = env.program;
    match target {
        CallTarget::Label(id) => {
            let label = program.get_label(id);
            check_callable(label)?;
            let conv_owned;
            let conv = match converted {
                Some(c) => c,
                None => {
                    conv_owned = convert_call_args(&label.params, args, fname, env.config)?;
                    &conv_owned
                }
            };
            let bound = bind_converted(env, pos, conv)?;
            let mut frame =
                CallFrame::new_call(label.name.as_ref(), id, label.key.as_ref(), Some(return_address));
            frame.is_jump = is_jump;
            enter_frame(env, frame, bound)?;
            Ok(true)
        }
        CallTarget::Event(key) => {
            let Some(bucket) = program.event_bucket(&key) else {
                return Ok(false);
            };
            if env.state.is_event_running() {
                return Err(EmueraError::code(
                    "EVENT関数の解決前にCALLEVENT命令が行われました",
                ));
            }
            let Some(mut frame) =
                CallFrame::new_event(fname, bucket, key.clone(), Some(return_address))
            else {
                return Ok(false);
            };
            frame.is_jump = is_jump;
            enter_frame(env, frame, Vec::new())?;
            Ok(true)
        }
    }
}

fn exec_call(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let InstructionArg::Call(call_arg) = arg else {
        return Err(missing_link(node.code));
    };
    let name = &call_arg.name;
    let args = &call_arg.args;
    let converted = &call_arg.converted;
    let fname = ev_name(env, pos, name)?;
    let key = env.idents.norm_func(&fname);
    let is_const = matches!(name, Expr::Str(_));
    let target = resolve_call_target(env, is_const.then_some(node), &fname, &key)?;
    let Some(target) = target else {
        if !node.code.is_try() {
            return Err(EmueraError::code(format!("関数\"@{fname}\"が見つかりません")));
        }
        return try_failed(env, line_id, node);
    };
    let conv = if is_const { converted.as_ref() } else { None };
    if !enter_call_target(
        env,
        pos,
        target,
        &fname,
        args,
        conv,
        line_id,
        is_jump_code(node.code),
    )? {
        if node.code.is_try() {
            return try_failed(env, line_id, node);
        }
        return shift(env);
    }
    Ok(StepResult::Continue)
}

fn exec_try_call_list(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let label = line_id.label;
    let end = node.jump_to_end().ok_or_else(|| missing_link(node.code))?;
    let is_jump = is_jump_code(node.code);
    for i in line_id.index + 1..end {
        let Some(item) = node_at(program, label, i) else {
            continue;
        };
        if item.code != FunctionCode::FUNC || item.is_error {
            continue;
        }
        let ipos = pos_of(program, label, i);
        let InstructionArg::Call(call_arg) =
            instruction_arg(env, program.get_label(label), item, ipos)
                .map_err(|e| attach_pos(e, Some(ipos)))?
        else {
            continue;
        };
        let fname = ev_name(env, ipos, &call_arg.name)?;
        let key = env.idents.norm_func(&fname);
        let item_jump = item.jump_to_label();
        let Some(id) = (match item_jump {
            Some(id) if call_arg.converted.is_some() => Some(id),
            _ => program.resolve_non_event(&key),
        }) else {
            continue;
        };
        let conv = if item_jump == Some(id) {
            call_arg.converted.as_ref()
        } else {
            None
        };
        // Return address is ENDFUNC: execution resumes after the list.
        let ret = LineId { label, index: end };
        enter_call_target(
            env,
            ipos,
            CallTarget::Label(id),
            &fname,
            &call_arg.args,
            conv,
            ret,
            is_jump,
        )
        .map_err(|e| attach_pos(e, Some(ipos)))?;
        return Ok(StepResult::Continue);
    }
    continue_after(env, label, end);
    Ok(StepResult::Continue)
}

/// `$label` lookup in the label currently executing (`CalledFunction.CallLabel`).
fn find_goto_label(env: &ExecEnv<'_>, label: LabelId, name: &str) -> Option<usize> {
    let fl = env.program.get_label(label);
    let key = env.idents.norm_func(name);
    let goto_labels = fl.goto_labels();
    goto_labels
        .get(&key)
        .or_else(|| goto_labels.get(name))
        .copied()
}

fn exec_goto(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let label = line_id.label;
    if let Some(target) = node.jump_to_line()
        && !env
            .program
            .get_label(label)
            .lines
            .get(target)
            .is_some_and(|l| l.is_error())
    {
        env.state.jump_to(LineId {
            label,
            index: target,
        });
        return Ok(StepResult::Continue);
    }
    let name_expr = match arg {
        InstructionArg::Goto { label, .. } => label,
        InstructionArg::Call(c) => &c.name,
        _ => return Err(missing_link(node.code)),
    };
    let lname = ev_name(env, pos, name_expr)?;
    let Some(target) = find_goto_label(env, label, &lname) else {
        if !node.code.is_try() {
            return Err(EmueraError::code(format!(
                "指定されたラベル名\"${lname}\"は現在の関数内に存在しません"
            )));
        }
        return try_failed(env, line_id, node);
    };
    if env
        .program
        .get_label(label)
        .lines
        .get(target)
        .is_some_and(|l| l.is_error())
    {
        return Err(EmueraError::code(format!(
            "指定されたラベル名\"${lname}\"は無効な$ラベル行です"
        )));
    }
    env.state.jump_to(LineId {
        label,
        index: target,
    });
    Ok(StepResult::Continue)
}

fn exec_try_goto_list(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let label = line_id.label;
    let end = node.jump_to_end().ok_or_else(|| missing_link(node.code))?;
    for i in line_id.index + 1..end {
        let Some(item) = node_at(program, label, i) else {
            continue;
        };
        if item.code != FunctionCode::FUNC || item.is_error {
            continue;
        }
        let ipos = pos_of(program, label, i);
        let InstructionArg::Call(call_arg) =
            instruction_arg(env, program.get_label(label), item, ipos)
                .map_err(|e| attach_pos(e, Some(ipos)))?
        else {
            continue;
        };
        let lname = ev_name(env, ipos, &call_arg.name)?;
        if let Some(target) = find_goto_label(env, label, &lname) {
            env.state.jump_to(LineId {
                label,
                index: target,
            });
            return Ok(StepResult::Continue);
        }
    }
    continue_after(env, label, end);
    Ok(StepResult::Continue)
}

fn exec_call_event(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
) -> Result<StepResult, EmueraError> {
    let program = env.program;
    let sub_name = match arg {
        InstructionArg::CallEvent { sub_name } => sub_name.to_string(),
        _ => return Err(missing_link(node.code)),
    };
    let key = node
        .jump_to_event()
        .map(str::to_owned)
        .unwrap_or_else(|| env.idents.norm_func(&sub_name));
    let Some(bucket) = program.event_bucket(&key) else {
        if let Some(id) = program.resolve_non_event(&key) {
            let l = program.get_label(id);
            return Err(EmueraError::code(format!(
                "イベント関数でない関数@{}({}:{}行目)に対しEVENT呼び出しが行われました",
                sub_name, l.position.filename, l.position.line_no
            )));
        }
        return shift(env);
    };
    if env.state.is_event_running() {
        return Err(EmueraError::code(
            "EVENT関数の解決前にCALLEVENT命令が行われました",
        ));
    }
    let Some(frame) = CallFrame::new_event(sub_name, bucket, key.clone(), Some(line_id)) else {
        return shift(env);
    };
    enter_frame(env, frame, Vec::new())?;
    Ok(StepResult::Continue)
}

/// `CALLF` / `CALLFORMF`: evaluates an expression function and discards its value.
fn exec_callf(
    env: &mut ExecEnv<'_>,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
    try_call: bool,
) -> Result<StepResult, EmueraError> {
    let InstructionArg::Call(call_arg) = arg else {
        return Err(missing_link(FunctionCode::CALLF));
    };
    let fname = ev_name(env, pos, &call_arg.name)?;
    let key = env.idents.norm_func(&fname);
    let user_ret = env
        .program
        .resolve_non_event(&key)
        .and_then(|id| env.program.get_label(id).method_return_type)
        .or_else(|| env.idents.get_user_method_type(&fname));
    let expr = if let Some(return_type) = user_ret {
        Expr::UserCall(Box::new(UserCallExpr {
            name: fname.clone().into_boxed_str(),
            args: call_arg.args.clone(),
            return_type,
        }))
    } else if let Some(id) = env.idents.get_builtin_method(&fname) {
        emuera_script::methods::check_builtin_args(id, &fname, &call_arg.args, env.idents)?;
        Expr::BuiltinCall {
            id,
            args: call_arg.args.clone(),
            return_type: id.return_type(),
        }
    } else if try_call {
        // EM+EE TRYCALLF / TRYCALLFORMF: a missing function is silently skipped.
        return shift(env);
    } else {
        return Err(EmueraError::code(format!("式中関数\"@{fname}\"が見つかりません")));
    };
    ev_val(env, pos, &expr)?;
    shift(env)
}

// =====================================================================================
// PRINTDATA / STRDATA
// =====================================================================================

/// Choices of a `PRINTDATA`/`STRDATA` block: each is the list of `DATA`/`DATAFORM` lines.
fn collect_data_choices(program: &Program, label: LabelId, open: usize, end: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    let mut i = open + 1;
    while i < end {
        match node_at(program, label, i).map(|n| n.code) {
            Some(FunctionCode::DATA | FunctionCode::DATAFORM) => {
                out.push(vec![i]);
                i += 1;
            }
            Some(FunctionCode::DATALIST) => {
                let mut group = Vec::new();
                i += 1;
                while i < end {
                    match node_at(program, label, i).map(|n| n.code) {
                        Some(FunctionCode::ENDLIST) => break,
                        Some(FunctionCode::DATA | FunctionCode::DATAFORM) => group.push(i),
                        _ => {}
                    }
                    i += 1;
                }
                out.push(group);
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

fn data_line_texts(
    env: &mut ExecEnv<'_>,
    label: LabelId,
    lines: &[usize],
) -> Result<Vec<String>, EmueraError> {
    let program = env.program;
    let mut out = Vec::with_capacity(lines.len());
    for &li in lines {
        let pos = pos_of(program, label, li);
        let node = node_at(program, label, li).ok_or_else(|| missing_link(FunctionCode::DATA))?;
        if node.is_error {
            return Err(EmueraError::code_at(
                node.err_message().unwrap_or_default(),
                pos.to_owned(),
            ));
        }
        let arg = instruction_arg(env, program.get_label(label), node, pos)
            .map_err(|e| attach_pos(e, Some(pos)))?;
        let text = arg_text(env, pos, arg).map_err(|e| attach_pos(e, Some(pos)))?;
        out.push(text);
    }
    Ok(out)
}

fn exec_print_data(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    use FunctionCode as C;
    let label = line_id.label;
    let end = node.jump_to_end().ok_or_else(|| missing_link(node.code))?;
    if env.state.skip_print() {
        continue_after(env, label, end);
        return Ok(StepResult::Continue);
    }
    let choices = collect_data_choices(env.program, label, line_id.index, end);
    if choices.is_empty() {
        continue_after(env, label, end);
        return Ok(StepResult::Continue);
    }
    let choice = env.rng.next_i64_max(choices.len() as i64)? as usize;
    if let InstructionArg::PrintData(Some(var)) = arg {
        env.with_eval_ctx(Some(pos), |ctx| set_var_int(var, choice as i64, ctx))?;
    }
    let code = node.code;
    let is_k = matches!(code, C::PRINTDATAK | C::PRINTDATAKL | C::PRINTDATAKW);
    let is_d = matches!(code, C::PRINTDATAD | C::PRINTDATADL | C::PRINTDATADW);
    let is_w = matches!(code, C::PRINTDATAW | C::PRINTDATAKW | C::PRINTDATADW);
    let is_l = matches!(code, C::PRINTDATAL | C::PRINTDATAKL | C::PRINTDATADL);
    let texts = data_line_texts(env, label, &choices[choice])?;
    env.console.emit_set_use_user_style(true);
    env.console.emit_set_use_set_color_style(!is_d);
    let n = texts.len();
    for (i, text) in texts.into_iter().enumerate() {
        let text = if is_k {
            convert_kana(text, env.state.force_kana)
        } else {
            text
        };
        env.console.emit_print(&text);
        if i + 1 < n {
            env.console.emit_new_line();
        }
    }
    if is_l || is_w {
        env.console.emit_new_line();
    }
    env.console.emit_set_use_set_color_style(true);
    if is_w {
        // Wait at ENDDATA; the consuming step resumes after it.
        env.state.jump_to(LineId { label, index: end });
        let req = env.new_request(InputType::EnterKey);
        return env.request_script_input(req, PendingScriptInput::Wait);
    }
    continue_after(env, label, end);
    Ok(StepResult::Continue)
}

fn exec_str_data(
    env: &mut ExecEnv<'_>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let label = line_id.label;
    let end = node.jump_to_end().ok_or_else(|| missing_link(node.code))?;
    let choices = collect_data_choices(env.program, label, line_id.index, end);
    if choices.is_empty() {
        continue_after(env, label, end);
        return Ok(StepResult::Continue);
    }
    let choice = env.rng.next_i64_max(choices.len() as i64)? as usize;
    let text = data_line_texts(env, label, &choices[choice])?.join("\n");
    let InstructionArg::StrData(var) = arg else {
        return Err(missing_link(node.code));
    };
    env.with_eval_ctx(Some(pos), |ctx| set_var_str(var, text, ctx))?;
    continue_after(env, label, end);
    Ok(StepResult::Continue)
}

// =====================================================================================
// REF / REFBYNAME
// =====================================================================================

fn exec_ref(
    env: &mut ExecEnv<'_>,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let InstructionArg::Ref(r) = arg else {
        return Err(missing_link(FunctionCode::REF));
    };
    let VarTarget::UserPrivate(dst_name) = &r.dst.target else {
        return Err(EmueraError::code(format!(
            "REFの第1引数{}は参照型変数(REF)でなければなりません",
            r.dst.name()
        )));
    };
    let target = match &r.src {
        RefSource::Var(v) => Some(env.resolve_var_ref_target(v)?),
        RefSource::Name(e) => {
            let name = ev_str(env, pos, e)?;
            resolve_ref_by_name(env, name.trim(), &r.dst)
        }
    };
    let ok = target.is_some();
    let key = env.idents.norm_var(dst_name);
    let frame = env
        .state
        .current_frame_mut()
        .ok_or_else(|| EmueraError::exe("実行中の関数が存在しません"))?;
    frame.ref_binds.insert(key, target);
    env.vars.set_result(i64::from(ok));
    shift(env)
}

/// `REFBYNAME`: looks `name` up like the parser would; `None` when absent or type-incompatible.
fn resolve_ref_by_name(env: &ExecEnv<'_>, name: &str, dst: &VariableRef) -> Option<ResolvedRefTarget> {
    let frame = env.state.current_frame()?;
    let depth = env.state.frames().len() - 1;
    let label = env.program.get_label(frame.current_label);
    let resolved = env
        .idents
        .resolve_variable(name, None, Some(label.private_vars()))
        .ok()??;
    let (ty, dims, chara, is_const, target) = match resolved {
        ResolvedVariable::Builtin(code) | ResolvedVariable::Local(code) => {
            let ty = if code.is_int() {
                ValueType::Int
            } else {
                ValueType::Str
            };
            let target = if code.is_local() {
                ResolvedRefTarget::Local {
                    code,
                    key: frame.local_key.clone(),
                }
            } else {
                ResolvedRefTarget::Builtin { code, chara: None }
            };
            let dims = if code.is_local() { 1 } else { code.dimensions() };
            (
                ty,
                dims,
                code.is_chara(),
                code.is_const() || code.is_calc() || code.is_unchangeable(),
                target,
            )
        }
        ResolvedVariable::UserGlobal(def) => (
            if def.is_str { ValueType::Str } else { ValueType::Int },
            def.lengths.len() as u8,
            false,
            def.is_const,
            ResolvedRefTarget::UserGlobal { name: def.name },
        ),
        ResolvedVariable::UserChara { slot, def } => (
            if def.is_str { ValueType::Str } else { ValueType::Int },
            def.lengths.len() as u8,
            true,
            def.is_const,
            ResolvedRefTarget::UserChara {
                name: def.name,
                slot,
                chara: usize::MAX,
            },
        ),
        ResolvedVariable::UserPrivate(def) => {
            let key = env.idents.norm_var(&def.name);
            let target = if def.is_ref {
                bound_ref(frame, label, env.idents, &key)?.clone()
            } else if def.scope == UserDefScope::PrivateDynamic {
                ResolvedRefTarget::UserPrivate {
                    frame_depth: depth,
                    name: key,
                }
            } else {
                ResolvedRefTarget::StaticPrivate {
                    label: frame.current_label,
                    name: key,
                }
            };
            (
                if def.is_str { ValueType::Str } else { ValueType::Int },
                def.lengths.len() as u8,
                def.chara_data,
                def.is_const,
                target,
            )
        }
    };
    if is_const || ty != dst.value_type || dims != dst.dimensions || chara != dst.is_chara {
        return None;
    }
    Some(target)
}

// =====================================================================================
// Input
// =====================================================================================

fn input_skip_check(env: &mut ExecEnv<'_>) -> Result<bool, EmueraError> {
    if !env.state.skip_print() {
        return Ok(false);
    }
    if env.state.skip_disp && !env.state.calltrain_active {
        return Err(EmueraError::code(
            "表示スキップ中にデフォルト値を持たないINPUTに遭遇しました。INPUTに必要な処理をNOSKIP～ENDNOSKIPで囲むか、SKIPDISP 0～SKIPDISP 1で囲ってください。無限ループに入る可能性が高いため実行を終了します",
        ));
    }
    Ok(true)
}

fn store_input_default(vars: &mut VariableData, index: usize, value: Value) {
    match value {
        Value::Int(value) => {
            if let Some(slot) = vars.int_1d_mut(VariableCode::RESULT).get_mut(index) {
                *slot = value;
            }
        }
        Value::Str(value) => {
            if let Some(slot) = vars.str_1d_mut(VariableCode::RESULTS).get_mut(index) {
                *slot = Some(value);
            }
        }
    }
}

pub(crate) fn store_mouse_input(vars: &mut VariableData, mouse_button: i64, modifiers: i64) {
    if mouse_button != 0 {
        let result = vars.int_1d_mut(VariableCode::RESULT);
        for (slot, value) in result.iter_mut().skip(1).zip([mouse_button, modifiers]) {
            *slot = value;
        }
    }
}

fn input_flag(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, expr: Option<&Expr>) -> Result<bool, EmueraError> {
    Ok(expr.map(|expr| ev_int(env, pos, expr)).transpose()?.unwrap_or(0) != 0)
}

fn exec_input(
    env: &mut ExecEnv<'_>,
    code: FunctionCode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    use FunctionCode as C;
    if input_skip_check(env)? {
        return shift(env);
    }
    if code == C::INPUTANY {
        let req = env.new_request(InputType::AnyValue);
        return env.request_script_input(req, PendingScriptInput::InputAny);
    }
    let button = matches!(code, C::BINPUT | C::BINPUTS | C::ONEBINPUT | C::ONEBINPUTS);
    if let InstructionArg::Input(inp) = arg {
        if button && let ExecConsole::Runtime(console) = &mut env.console {
            console.flush_pending_line();
        }
        let mouse = input_flag(env, pos, inp.mouse.as_ref())?;
        let skip = input_flag(env, pos, inp.can_skip.as_ref())? && env.console.messkip();
        let one = matches!(code, C::ONEINPUT | C::ONEINPUTS | C::ONEBINPUT | C::ONEBINPUTS);
        let default = inp.default_val.as_ref().map(|expr| {
            if inp.is_str {
                let value = ev_str(env, pos, expr)?;
                Ok::<_, EmueraError>(Value::Str(if one { value.chars().take(1).collect() } else { value }))
            } else {
                let value = ev_int(env, pos, expr)?;
                Ok(Value::Int(if one && value > 9 { first_digit(value) } else { value }))
            }
        }).transpose()?;
        let no_buttons = button && !skip && match &env.console {
            ExecConsole::Runtime(console) => !console.has_active_button(!inp.is_str),
            ExecConsole::Query(_) => true,
        };
        if skip || no_buttons {
            let value = match default {
                Some(value) => value,
                None if button => return Err(EmueraError::code(format!(
                    "{}: {}", code.canonical_name(),
                    if skip { "スキップするにはデフォルト値が必要です" } else { "選択可能なボタンが存在しません" }
                ))),
                None if inp.is_str => Value::Str(String::new()),
                None => Value::Int(0),
            };
            if skip && mouse {
                store_input_default(env.vars, 1, value.clone());
            }
            if button || !mouse {
                store_input_default(env.vars, 0, value);
            }
            return shift(env);
        }
        let (input_type, kind) = match (button, inp.is_str) {
            (true, true) => (InputType::StrButton, PendingScriptInput::BInputStr { mouse }),
            (true, false) => (InputType::IntButton, PendingScriptInput::BInputInt { mouse }),
            (false, true) => (InputType::StrValue, PendingScriptInput::InputStr { mouse }),
            (false, false) => (InputType::IntValue, PendingScriptInput::InputInt { mouse }),
        };
        let mut req = env.new_request(input_type);
        req.one_input = one;
        req.mouse_input = mouse;
        match default {
            Some(Value::Str(value)) if button || !one || !value.is_empty() => {
                req.has_def_value = true;
                req.def_str_value = value;
            }
            Some(Value::Int(value)) if button || !one || value >= 0 => {
                req.has_def_value = true;
                req.def_int_value = value;
            }
            _ => {}
        }
        return env.request_script_input(req, kind);
    }
    match (code, arg) {
        (
            C::TINPUT | C::TONEINPUT | C::TINPUTS | C::TONEINPUTS,
            InstructionArg::TInput(t),
        ) => {
            let one = matches!(code, C::TONEINPUT | C::TONEINPUTS);
            let mouse = input_flag(env, pos, t.mouse.as_ref())?;
            let skip = input_flag(env, pos, t.can_skip.as_ref())? && env.console.messkip();
            let time = ev_int(env, pos, &t.timeout)?;
            let disp = ev_int(env, pos, &t.disp_time)?;
            let msg = match &t.timeout_msg {
                Some(e) => ev_str(env, pos, e)?,
                None => env.replace.timeup_label.clone(),
            };
            if t.is_str {
                let mut def = ev_str(env, pos, &t.default_val)?;
                if one {
                    def = def.chars().take(1).collect();
                }
                if skip {
                    store_input_default(env.vars, usize::from(mouse), Value::Str(def));
                    return shift(env);
                }
                let mut req = env.new_request(InputType::StrValue);
                req.one_input = one;
                req.mouse_input = mouse;
                req.has_def_value = true;
                req.def_str_value = def.clone();
                req.timelimit = time;
                req.display_time = disp != 0;
                req.time_up_mes = msg.clone();
                env.request_script_input(
                    req,
                    PendingScriptInput::TInputStr {
                        def,
                        timeout_msg: msg,
                        mouse,
                    },
                )
            } else {
                let mut def = ev_int(env, pos, &t.default_val)?;
                if one {
                    def = def.unsigned_abs().min(i64::MAX as u64) as i64;
                    if def >= 10 {
                        def = first_digit(def);
                    }
                }
                if skip {
                    store_input_default(env.vars, usize::from(mouse), Value::Int(def));
                    return shift(env);
                }
                let mut req = env.new_request(InputType::IntValue);
                req.one_input = one;
                req.mouse_input = mouse;
                req.has_def_value = true;
                req.def_int_value = def;
                req.timelimit = time;
                req.display_time = disp != 0;
                req.time_up_mes = msg.clone();
                env.request_script_input(
                    req,
                    PendingScriptInput::TInputInt {
                        def,
                        timeout_msg: msg,
                        mouse,
                    },
                )
            }
        }
        _ => Err(missing_link(code)),
    }
}

fn first_digit(v: i64) -> i64 {
    v.unsigned_abs()
        .to_string()
        .chars()
        .next()
        .and_then(|c| c.to_digit(10))
        .map_or(v, i64::from)
}

/// Code of the instruction the script is waiting on (input lines stay current while waiting).
fn waiting_code(env: &ExecEnv<'_>) -> Option<FunctionCode> {
    let line = env.state.current_line()?;
    node_at(env.program, line.label, line.index).map(|n| n.code)
}

/// Applies a submitted response to the script variables (`InputInteger` / `InputString` /
/// `InputResult5`), echoing value inputs like `doInputToEmueraProgram`.
fn apply_script_input(
    env: &mut ExecEnv<'_>,
    kind: PendingScriptInput,
    resp: InputResponse,
) -> Result<(), EmueraError> {
    let one = matches!(
        waiting_code(env),
        Some(
            FunctionCode::ONEINPUT
                | FunctionCode::ONEINPUTS
                | FunctionCode::TONEINPUT
                | FunctionCode::TONEINPUTS
                | FunctionCode::ONEBINPUT
                | FunctionCode::ONEBINPUTS
        )
    );
    let timed_out = resp == InputResponse::Timeout;
    let mouse = match &resp {
        InputResponse::IntMouse { mouse_button, modifiers, .. }
        | InputResponse::StrMouse { mouse_button, modifiers, .. } => (*mouse_button, *modifiers),
        _ => (0, 0),
    };
    match kind {
        PendingScriptInput::Wait => {
            env.console.emit_set_is_timeout(timed_out);
        }
        PendingScriptInput::InputInt { .. } | PendingScriptInput::TInputInt { .. } | PendingScriptInput::BInputInt { .. } => {
            let mut value = match (&kind, resp) {
                (PendingScriptInput::TInputInt { def, timeout_msg, .. }, InputResponse::Timeout) => {
                    if !timeout_msg.is_empty() {
                        env.console.emit_print_single_line(timeout_msg);
                    }
                    *def
                }
                (_, InputResponse::Int(v) | InputResponse::IntMouse { value: v, .. }) => v,
                (_, InputResponse::Str(s)) => s.trim().parse::<i64>().map_err(|_| {
                    EmueraError::code(format!("整数の入力が必要ですが\"{s}\"が入力されました"))
                })?,
                (_, other) => {
                    return Err(EmueraError::code(format!(
                        "整数の入力が必要ですが不正な入力({other:?})が与えられました"
                    )));
                }
            };
            if one && !(0..=9).contains(&value) {
                value = first_digit(value);
            }
            env.console.emit_set_is_timeout(timed_out);
            env.vars.set_result(value);
            store_mouse_input(env.vars, mouse.0, mouse.1);
            env.console.emit_print(&value.to_string());
            env.console.emit_new_line();
        }
        PendingScriptInput::InputStr { .. } | PendingScriptInput::TInputStr { .. } | PendingScriptInput::BInputStr { .. } => {
            let mut value = match (&kind, resp) {
                (PendingScriptInput::TInputStr { def, timeout_msg, .. }, InputResponse::Timeout) => {
                    if !timeout_msg.is_empty() {
                        env.console.emit_print_single_line(timeout_msg);
                    }
                    def.clone()
                }
                (_, InputResponse::Str(s) | InputResponse::StrMouse { value: s, .. }) => s,
                (_, InputResponse::Int(v)) => v.to_string(),
                (_, _) => String::new(),
            };
            if one {
                value = value.chars().take(1).collect();
            }
            env.console.emit_set_is_timeout(timed_out);
            env.console.emit_print(&value);
            env.console.emit_new_line();
            env.vars.set_results(value);
            store_mouse_input(env.vars, mouse.0, mouse.1);
        }
        PendingScriptInput::InputAny => {
            let text = match resp {
                InputResponse::Int(value) | InputResponse::IntMouse { value, .. } => {
                    env.vars.set_result(value);
                    value.to_string()
                }
                InputResponse::Str(value) | InputResponse::StrMouse { value, .. } => {
                    if let Ok(number) = value.trim().parse::<i64>() {
                        env.vars.set_result(number);
                    } else {
                        env.vars.set_results(value.clone());
                    }
                    value
                }
                _ => return Err(EmueraError::code("Invalid INPUTANY response")),
            };
            env.console.emit_print(&text);
            env.console.emit_new_line();
        }
        PendingScriptInput::MouseKey => {
            let values = match resp {
                InputResponse::MouseKey {
                    result0,
                    result1,
                    result2,
                    result3,
                    result4,
                    result5,
                    results,
                } => {
                    if let Some(value) = results {
                        env.vars.set_results(value);
                    }
                    [result0, result1, result2, result3, result4, result5]
                }
                // `endTimer`: a primitive wait that timed out reports type 4.
                InputResponse::Timeout => [4, 0, 0, 0, 0, 0],
                other => {
                    return Err(EmueraError::code(format!(
                        "INPUTMOUSEKEYに対して不正な入力({other:?})が与えられました"
                    )));
                }
            };
            env.console.emit_set_is_timeout(timed_out);
            env.vars.set_result_x(&values);
        }
        PendingScriptInput::System => {}
    }
    Ok(())
}

// =====================================================================================
// REF resolution & private variable storage
// =====================================================================================

/// `(slot index, key, definition)` of private `name` in `label`.
fn find_private<'p>(
    program: &'p Program,
    idents: &IdentifierDictionary,
    label: LabelId,
    name: &str,
) -> Option<(usize, &'p str, &'p UserDefinedVarDef)> {
    // 性能: 変数アクセスのたびに呼ばれるため、まず生の名前で引き (キーは正規化済みで冪等なので
    // 一致すれば同じ変数)、外れた時だけ正規化した名前を作る。キーは定義表から借用する。
    let defs = program.get_label(label).private_vars();
    // Most functions declare a handful of privates: comparing the few keys (length first) beats
    // hashing the name.
    if defs.len() <= 8 {
        if let Some((i, (k, d))) = defs.iter().enumerate().find(|(_, (k, _))| k.as_str() == name) {
            return Some((i, k.as_str(), d));
        }
    } else if let Some((i, k, d)) = defs.get_full(name) {
        return Some((i, k.as_str(), d));
    }
    defs.get_full(idents.norm_var(name).as_str()).map(|(i, k, d)| (i, k.as_str(), d))
}

/// Slot index of the private `name` (a normalized key) in `label`.
fn private_index(program: &Program, label: LabelId, name: &str) -> Option<usize> {
    program.get_label(label).private_vars().get_index_of(name)
}

/// Dynamic private `name` of the frame at `depth` (indexed by that frame's current label).
fn frame_private<'s>(state: &'s ProcessState, program: &Program, depth: usize, name: &str) -> Option<&'s PrivateSlot> {
    let frame = state.frames().get(depth)?;
    frame.privates.get(private_index(program, frame.current_label, name)?)
}

fn frame_private_mut<'s>(
    state: &'s mut ProcessState,
    program: &Program,
    depth: usize,
    name: &str,
) -> Option<&'s mut PrivateSlot> {
    let frame = state.frames_mut().get_mut(depth)?;
    let index = private_index(program, frame.current_label, name)?;
    frame.privates.get_mut(index)
}

/// Target a `REF` private is bound to in `frame` (`REF` statement or `REF` parameter).
fn bound_ref<'s>(
    frame: &'s CallFrame,
    label: &FunctionLabel,
    idents: &IdentifierDictionary,
    key: &str,
) -> Option<&'s ResolvedRefTarget> {
    if let Some(bind) = frame.ref_binds.get(key) {
        return bind.as_ref();
    }
    for (i, p) in label.params.iter().enumerate() {
        if p.is_ref
            && let VarTarget::UserPrivate(n) = &p.var.target
            && idents.norm_var(n) == key
            && let Some(Some(t)) = frame.ref_args.get(i)
        {
            return Some(t);
        }
    }
    None
}

/// Current frame, its label, normalized key and definition of private `name`.
fn private_ctx<'s, 'p>(
    state: &'s ProcessState,
    program: &'p Program,
    idents: &IdentifierDictionary,
    name: &str,
) -> Result<(&'s CallFrame, LabelId, usize, &'p str, &'p UserDefinedVarDef), EmueraError> {
    let frame = state.current_frame().ok_or_else(|| {
        EmueraError::code(format!(
            "実行中の関数が存在しないためプライベート変数{name}を参照できません"
        ))
    })?;
    let label = frame.current_label;
    let (index, key, def) = find_private(program, idents, label, name).ok_or_else(|| {
        EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
    })?;
    Ok((frame, label, index, key, def))
}

fn set_private_impl(
    state: &mut ProcessState,
    program: &Program,
    env: &mut EvalEnv<'_>,
    name: &str,
    indices: &[i64],
    value: Value,
) -> Result<(), EmueraError> {
    let (label_id, index, key, def) = {
        let (_, label_id, index, key, def) = private_ctx(state, program, env.idents, name)?;
        (label_id, index, key, def)
    };
    if def.is_const {
        return Err(EmueraError::code(format!(
            "読み取り専用の変数{name}に代入しようとしました"
        )));
    }
    if def.is_ref {
        let target = {
            let frame = state.current_frame().expect("checked by private_ctx");
            bound_ref(frame, program.get_label(label_id), env.idents, key)
                .cloned()
                .ok_or_else(|| EmueraError::code(format!("参照型変数{name}は何も参照していません")))?
        };
        return ref_set(&target, indices, value, env.vars, env.constant, state, program);
    }
    if def.scope == UserDefScope::PrivateDynamic {
        let frame = state.current_frame_mut().expect("checked by private_ctx");
        frame.privates.get_or_insert_with(index, || slot_from_def(def)).set(indices, value)
    } else {
        state
            .static_privates
            .get_or_insert_with(label_id, index, || slot_from_def(def))
            .set(indices, value)
    }
}

/// Resolves `var` to the storage it designates in the current frame.
fn resolve_ref_core(
    state: &ProcessState,
    program: &Program,
    idents: &IdentifierDictionary,
    var: &VariableRef,
) -> Result<ResolvedRefTarget, EmueraError> {
    let const_chara = || -> Option<usize> {
        if !var.is_chara {
            return None;
        }
        match var.args.first() {
            Some(Expr::Int(c)) if *c >= 0 && !var.is_no_arg => Some(*c as usize),
            _ => None,
        }
    };
    Ok(match &var.target {
        VarTarget::Builtin(code) => ResolvedRefTarget::Builtin {
            code: *code,
            chara: if code.is_chara() { const_chara() } else { None },
        },
        VarTarget::Local { code, sub_key } => {
            let key = match sub_key {
                Some(k) if !k.is_empty() => k.to_string(),
                _ => state
                    .current_frame()
                    .map(|f| f.local_key.clone())
                    .ok_or_else(|| {
                        EmueraError::code(format!(
                            "実行中の関数が存在しないため{}を参照できません",
                            code.canonical_name()
                        ))
                    })?,
            };
            ResolvedRefTarget::Local { code: *code, key }
        }
        VarTarget::UserGlobal(name) => ResolvedRefTarget::UserGlobal { name: name.to_string() },
        VarTarget::UserChara { name, slot } => ResolvedRefTarget::UserChara {
            name: name.to_string(),
            slot: *slot as usize,
            chara: const_chara().unwrap_or(usize::MAX),
        },
        VarTarget::UserPrivate(name) => {
            let (frame, label_id, _, key, def) = private_ctx(state, program, idents, name)?;
            if def.is_ref {
                bound_ref(frame, program.get_label(label_id), idents, key)
                    .cloned()
                    .ok_or_else(|| {
                        EmueraError::code(format!("参照型変数{name}は何も参照していません"))
                    })?
            } else if def.scope == UserDefScope::PrivateDynamic && !def.is_const {
                ResolvedRefTarget::UserPrivate {
                    frame_depth: state.frames().len() - 1,
                    name: key.to_owned(),
                }
            } else {
                ResolvedRefTarget::StaticPrivate {
                    label: label_id,
                    name: key.to_owned(),
                }
            }
        }
    })
}

fn chk(v: i64, len: usize, name: &str, arg_no: usize) -> Result<usize, EmueraError> {
    if v < 0 || (v as usize) >= len {
        return Err(EmueraError::code(format!(
            "配列変数{name}の第{arg_no}引数({v})は配列の範囲外です"
        )));
    }
    Ok(v as usize)
}

fn chk_chara(v: i64, len: usize, name: &str) -> Result<usize, EmueraError> {
    if v < 0 || (v as usize) >= len {
        return Err(EmueraError::code(format!(
            "キャラクタ配列変数{name}の第１引数({v})はキャラ登録番号の範囲外です"
        )));
    }
    Ok(v as usize)
}

fn ix(indices: &[i64], k: usize) -> i64 {
    indices.get(k).copied().unwrap_or(0)
}

/// Splits a character-variable access into (character index, element indices).
/// `fixed == None` (or `usize::MAX`) means the character index is the first element of `indices`.
fn split_chara<'i>(
    fixed: Option<usize>,
    indices: &'i [i64],
    elem_dims: usize,
    chara_count: usize,
    name: &str,
) -> Result<(usize, &'i [i64]), EmueraError> {
    match fixed {
        Some(c) if c != usize::MAX => {
            if c >= chara_count {
                return Err(chk_chara(c as i64, chara_count, name).unwrap_err());
            }
            let rest = if indices.len() > elem_dims {
                &indices[indices.len() - elem_dims..]
            } else {
                indices
            };
            Ok((c, rest))
        }
        _ => {
            let c = chk_chara(ix(indices, 0), chara_count, name)?;
            Ok((c, indices.get(1..).unwrap_or(&[])))
        }
    }
}

fn builtin_elem_dims(code: VariableCode) -> usize {
    if code.is_array_3d() {
        3
    } else if code.is_array_2d() {
        2
    } else if code.is_array_1d() {
        1
    } else {
        0
    }
}

fn type_mismatch(name: &str) -> EmueraError {
    EmueraError::code(format!("変数{name}に型の異なる値を代入しようとしました"))
}

fn ref_get(
    target: &ResolvedRefTarget,
    indices: &[i64],
    vars: &VariableData,
    constant: &ConstantData,
    state: &ProcessState,
    program: &Program,
) -> Result<Value, EmueraError> {
    match target {
        ResolvedRefTarget::Builtin { code, chara } => {
            let code = *code;
            let name = code.canonical_name();
            let s = code.slot_index();
            if code.is_chara() {
                let (c, r) =
                    split_chara(*chara, indices, builtin_elem_dims(code), vars.characters.len(), name)?;
                let ch = &vars.characters[c];
                return Ok(if code.is_int() {
                    Value::Int(if code.is_array_2d() {
                        let a = &ch.data_integer_array_2d[s];
                        let (i, j) = (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                        a.get(i, j).copied().unwrap_or(0)
                    } else if code.is_array_1d() {
                        let a = &ch.data_integer_array[s];
                        a[chk(ix(r, 0), a.len(), name, 2)?]
                    } else {
                        ch.data_integer[s]
                    })
                } else {
                    Value::Str(if code.is_array_2d() {
                        let a = &ch.data_string_array_2d[s];
                        let (i, j) = (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                        a.get(i, j).cloned().flatten().unwrap_or_default()
                    } else if code.is_array_1d() {
                        let a = &ch.data_string_array[s];
                        a[chk(ix(r, 0), a.len(), name, 2)?].clone().unwrap_or_default()
                    } else {
                        ch.data_string[s].clone().unwrap_or_default()
                    })
                });
            }
            let r = indices;
            Ok(if code.is_int() {
                Value::Int(if code.is_array_3d() {
                    let a = &vars.data_integer_array_3d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.get(i, j, k).copied().unwrap_or(0)
                } else if code.is_array_2d() {
                    let a = &vars.data_integer_array_2d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.get(i, j).copied().unwrap_or(0)
                } else if code.is_array_1d() {
                    let a = &vars.data_integer_array[s];
                    a[chk(ix(r, 0), a.len(), name, 1)?]
                } else {
                    vars.data_integer[s]
                })
            } else {
                Value::Str(if code.is_array_3d() {
                    let a = &vars.data_string_array_3d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.get(i, j, k).cloned().flatten().unwrap_or_default()
                } else if code.is_array_2d() {
                    let a = &vars.data_string_array_2d[s];
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.get(i, j).cloned().flatten().unwrap_or_default()
                } else if code.is_array_1d() {
                    let a = &vars.data_string_array[s];
                    a[chk(ix(r, 0), a.len(), name, 1)?].clone().unwrap_or_default()
                } else {
                    vars.data_string[s].clone().unwrap_or_default()
                })
            })
        }
        ResolvedRefTarget::Local { code, key } => {
            let name = code.canonical_name();
            let k = (*code, key.clone());
            if code.is_int() {
                let len = vars
                    .local_ints
                    .get(&k)
                    .map_or(constant.variable_int_array_length[code.slot_index()], Vec::len);
                let i = chk(ix(indices, 0), len, name, 1)?;
                Ok(Value::Int(
                    vars.local_ints.get(&k).and_then(|v| v.get(i)).copied().unwrap_or(0),
                ))
            } else {
                let len = vars
                    .local_strs
                    .get(&k)
                    .map_or(constant.variable_str_array_length[code.slot_index()], Vec::len);
                let i = chk(ix(indices, 0), len, name, 1)?;
                Ok(Value::Str(
                    vars.local_strs
                        .get(&k)
                        .and_then(|v| v.get(i))
                        .cloned()
                        .flatten()
                        .unwrap_or_default(),
                ))
            }
        }
        ResolvedRefTarget::UserGlobal { name } => {
            let storage = vars
                .user_def_storage
                .get(name)
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            let r = indices;
            Ok(match storage {
                UserDefinedVarStorage::Int1D(v) => Value::Int(v[chk(ix(r, 0), v.len(), name, 1)?]),
                UserDefinedVarStorage::Int2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    Value::Int(a.get(i, j).copied().unwrap_or(0))
                }
                UserDefinedVarStorage::Int3D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    Value::Int(a.get(i, j, k).copied().unwrap_or(0))
                }
                UserDefinedVarStorage::Str1D(v) => Value::Str(
                    v[chk(ix(r, 0), v.len(), name, 1)?].clone().unwrap_or_default(),
                ),
                UserDefinedVarStorage::Str2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    Value::Str(a.get(i, j).cloned().flatten().unwrap_or_default())
                }
                UserDefinedVarStorage::Str3D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    Value::Str(a.get(i, j, k).cloned().flatten().unwrap_or_default())
                }
            })
        }
        ResolvedRefTarget::UserChara { name, slot, chara } => {
            let dims = vars
                .user_def_chara_defs
                .get(*slot)
                .map_or(1, |d| d.lengths.len());
            let (c, r) = split_chara(Some(*chara), indices, dims, vars.characters.len(), name)?;
            let arr = vars.characters[c]
                .user_def_vars
                .get(*slot)
                .ok_or_else(|| EmueraError::exe("未登録キャラ変数"))?;
            Ok(match arr {
                UserDefCharaArray::Int1D(v) => Value::Int(v[chk(ix(r, 0), v.len(), name, 2)?]),
                UserDefCharaArray::Int2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    Value::Int(a.get(i, j).copied().unwrap_or(0))
                }
                UserDefCharaArray::Str1D(v) => Value::Str(
                    v[chk(ix(r, 0), v.len(), name, 2)?].clone().unwrap_or_default(),
                ),
                UserDefCharaArray::Str2D(a) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    Value::Str(a.get(i, j).cloned().flatten().unwrap_or_default())
                }
            })
        }
        ResolvedRefTarget::StaticPrivate { label, name } => {
            let (index, _, def) = program.get_label(*label).private_vars().get_full(name).ok_or_else(|| {
                EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
            })?;
            match state.static_privates.get(*label, index) {
                Some(slot) => slot.get(indices),
                None => def_default_get(def, indices),
            }
        }
        ResolvedRefTarget::UserPrivate { frame_depth, name } => frame_private(state, program, *frame_depth, name)
            .ok_or_else(|| EmueraError::code(format!("参照先の変数{name}は既に解放されています")))?
            .get(indices),
    }
}

fn ref_set(
    target: &ResolvedRefTarget,
    indices: &[i64],
    value: Value,
    vars: &mut VariableData,
    constant: &ConstantData,
    state: &mut ProcessState,
    program: &Program,
) -> Result<(), EmueraError> {
    match target {
        ResolvedRefTarget::Builtin { code, chara } => {
            let code = *code;
            let name = code.canonical_name();
            let s = code.slot_index();
            if code.is_const() || code.is_calc() {
                return Err(EmueraError::code(format!(
                    "読み取り専用の変数{name}に代入しようとしました"
                )));
            }
            if code.is_chara() {
                let n = vars.characters.len();
                let (c, r) = split_chara(*chara, indices, builtin_elem_dims(code), n, name)?;
                let ch = &mut vars.characters[c];
                match value {
                    Value::Int(x) if code.is_int() => {
                        if code.is_array_2d() {
                            let a = &mut ch.data_integer_array_2d[s];
                            let (i, j) =
                                (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                            a.set(i, j, x);
                        } else if code.is_array_1d() {
                            let a = &mut ch.data_integer_array[s];
                            let i = chk(ix(r, 0), a.len(), name, 2)?;
                            a[i] = x;
                        } else {
                            ch.data_integer[s] = x;
                        }
                    }
                    Value::Str(x) if code.is_str() => {
                        if code.is_array_2d() {
                            let a = &mut ch.data_string_array_2d[s];
                            let (i, j) =
                                (chk(ix(r, 0), a.d0, name, 2)?, chk(ix(r, 1), a.d1, name, 3)?);
                            a.set(i, j, Some(x));
                        } else if code.is_array_1d() {
                            let a = &mut ch.data_string_array[s];
                            let i = chk(ix(r, 0), a.len(), name, 2)?;
                            a[i] = Some(x);
                        } else {
                            ch.data_string[s] = Some(x);
                        }
                    }
                    _ => return Err(type_mismatch(name)),
                }
                return Ok(());
            }
            let r = indices;
            match value {
                Value::Int(x) if code.is_int() => {
                    if code.is_array_3d() {
                        let a = &mut vars.data_integer_array_3d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        let k = chk(ix(r, 2), a.d2, name, 3)?;
                        a.set(i, j, k, x);
                    } else if code.is_array_2d() {
                        let a = &mut vars.data_integer_array_2d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        a.set(i, j, x);
                    } else if code.is_array_1d() {
                        let a = &mut vars.data_integer_array[s];
                        let i = chk(ix(r, 0), a.len(), name, 1)?;
                        a[i] = x;
                    } else {
                        vars.data_integer[s] = x;
                    }
                }
                Value::Str(x) if code.is_str() => {
                    if code.is_array_3d() {
                        let a = &mut vars.data_string_array_3d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        let k = chk(ix(r, 2), a.d2, name, 3)?;
                        a.set(i, j, k, Some(x));
                    } else if code.is_array_2d() {
                        let a = &mut vars.data_string_array_2d[s];
                        let i = chk(ix(r, 0), a.d0, name, 1)?;
                        let j = chk(ix(r, 1), a.d1, name, 2)?;
                        a.set(i, j, Some(x));
                    } else if code.is_array_1d() {
                        let a = &mut vars.data_string_array[s];
                        let i = chk(ix(r, 0), a.len(), name, 1)?;
                        a[i] = Some(x);
                    } else {
                        vars.data_string[s] = Some(x);
                    }
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::Local { code, key } => {
            let name = code.canonical_name();
            let k = (*code, key.clone());
            match value {
                Value::Int(x) if code.is_int() => {
                    let def_len = constant.variable_int_array_length[code.slot_index()];
                    let v = vars.local_ints.get_or_insert_with(&k, || vec![0; def_len]);
                    let i = chk(ix(indices, 0), v.len(), name, 1)?;
                    v[i] = x;
                }
                Value::Str(x) if code.is_str() => {
                    let def_len = constant.variable_str_array_length[code.slot_index()];
                    let v = vars.local_strs.get_or_insert_with(&k, || vec![None; def_len]);
                    let i = chk(ix(indices, 0), v.len(), name, 1)?;
                    v[i] = Some(x);
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::UserGlobal { name } => {
            let storage = vars
                .user_def_storage
                .get_mut(name)
                .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}")))?;
            let r = indices;
            match (storage, value) {
                (UserDefinedVarStorage::Int1D(v), Value::Int(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 1)?;
                    v[i] = x;
                }
                (UserDefinedVarStorage::Int2D(a), Value::Int(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.set(i, j, x);
                }
                (UserDefinedVarStorage::Int3D(a), Value::Int(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.set(i, j, k, x);
                }
                (UserDefinedVarStorage::Str1D(v), Value::Str(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 1)?;
                    v[i] = Some(x);
                }
                (UserDefinedVarStorage::Str2D(a), Value::Str(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    a.set(i, j, Some(x));
                }
                (UserDefinedVarStorage::Str3D(a), Value::Str(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 1)?;
                    let j = chk(ix(r, 1), a.d1, name, 2)?;
                    let k = chk(ix(r, 2), a.d2, name, 3)?;
                    a.set(i, j, k, Some(x));
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::UserChara { name, slot, chara } => {
            let dims = vars
                .user_def_chara_defs
                .get(*slot)
                .map_or(1, |d| d.lengths.len());
            let n = vars.characters.len();
            let (c, r) = split_chara(Some(*chara), indices, dims, n, name)?;
            let arr = vars.characters[c]
                .user_def_vars
                .get_mut(*slot)
                .ok_or_else(|| EmueraError::exe("未登録キャラ変数"))?;
            match (arr, value) {
                (UserDefCharaArray::Int1D(v), Value::Int(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 2)?;
                    v[i] = x;
                }
                (UserDefCharaArray::Int2D(a), Value::Int(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    a.set(i, j, x);
                }
                (UserDefCharaArray::Str1D(v), Value::Str(x)) => {
                    let i = chk(ix(r, 0), v.len(), name, 2)?;
                    v[i] = Some(x);
                }
                (UserDefCharaArray::Str2D(a), Value::Str(x)) => {
                    let i = chk(ix(r, 0), a.d0, name, 2)?;
                    let j = chk(ix(r, 1), a.d1, name, 3)?;
                    a.set(i, j, Some(x));
                }
                _ => return Err(type_mismatch(name)),
            }
            Ok(())
        }
        ResolvedRefTarget::StaticPrivate { label, name } => {
            let (index, _, def) = program.get_label(*label).private_vars().get_full(name).ok_or_else(|| {
                EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
            })?;
            state
                .static_privates
                .get_or_insert_with(*label, index, || slot_from_def(def))
                .set(indices, value)
        }
        ResolvedRefTarget::UserPrivate { frame_depth, name } => frame_private_mut(state, program, *frame_depth, name)
            .ok_or_else(|| EmueraError::code(format!("参照先の変数{name}は既に解放されています")))?
            .set(indices, value),
    }
}

fn ref_lengths(
    target: &ResolvedRefTarget,
    vars: &VariableData,
    constant: &ConstantData,
    state: &ProcessState,
    program: &Program,
) -> Result<VarLengths, EmueraError> {
    match target {
        ResolvedRefTarget::Builtin { code, .. } => {
            let code = *code;
            let s = code.slot_index();
            Ok(if code.is_chara() {
                if code.is_array_2d() {
                    let (a, b) = if code.is_int() {
                        constant.character_int_array_2d_length[s]
                    } else {
                        constant.character_str_array_2d_length[s]
                    };
                    VarLengths::from_2(a, b)
                } else if code.is_array_1d() {
                    VarLengths::from_1(if code.is_int() {
                        constant.character_int_array_length[s]
                    } else {
                        constant.character_str_array_length[s]
                    })
                } else {
                    VarLengths::from_slice(&[])
                }
            } else if code.is_array_3d() {
                if code.is_int() {
                    let a = &vars.data_integer_array_3d[s];
                    VarLengths::from_3(a.d0, a.d1, a.d2)
                } else {
                    let a = &vars.data_string_array_3d[s];
                    VarLengths::from_3(a.d0, a.d1, a.d2)
                }
            } else if code.is_array_2d() {
                if code.is_int() {
                    let a = &vars.data_integer_array_2d[s];
                    VarLengths::from_2(a.d0, a.d1)
                } else {
                    let a = &vars.data_string_array_2d[s];
                    VarLengths::from_2(a.d0, a.d1)
                }
            } else if code.is_array_1d() {
                VarLengths::from_1(if code.is_int() {
                    vars.data_integer_array[s].len()
                } else {
                    vars.data_string_array[s].len()
                })
            } else {
                VarLengths::from_slice(&[])
            })
        }
        ResolvedRefTarget::Local { code, key } => {
            let k = (*code, key.as_str());
            Ok(VarLengths::from_1(if code.is_int() {
                vars.local_ints
                    .get(&k)
                    .map_or(constant.variable_int_array_length[code.slot_index()], Vec::len)
            } else {
                vars.local_strs
                    .get(&k)
                    .map_or(constant.variable_str_array_length[code.slot_index()], Vec::len)
            }))
        }
        ResolvedRefTarget::UserGlobal { name } => vars
            .user_def_defs
            .iter()
            .find(|d| &d.name == name)
            .map(|d| VarLengths::from_slice(&d.lengths))
            .ok_or_else(|| EmueraError::exe(format!("未登録変数: {name}"))),
        ResolvedRefTarget::UserChara { slot, .. } => vars
            .user_def_chara_defs
            .get(*slot)
            .map(|d| VarLengths::from_slice(&d.lengths))
            .ok_or_else(|| EmueraError::exe("未登録キャラ変数")),
        ResolvedRefTarget::StaticPrivate { label, name } => {
            let (index, _, def) = program.get_label(*label).private_vars().get_full(name).ok_or_else(|| {
                EmueraError::code(format!("プライベート変数{name}の定義が見つかりません"))
            })?;
            Ok(state.static_privates.get(*label, index).map_or_else(|| VarLengths::from_slice(&def.lengths), |slot| VarLengths::from_slice(&slot.lengths)))
        }
        ResolvedRefTarget::UserPrivate { frame_depth, name } => frame_private(state, program, *frame_depth, name)
            .map(|s| VarLengths::from_slice(&s.lengths))
            .ok_or_else(|| EmueraError::code(format!("参照先の変数{name}は既に解放されています"))),
    }
}

#[cfg(test)]
mod phase7_tests {
    use super::*;
    use crate::{DisplayPart, FrontendEvent, HeadlessConsole};

    fn game() -> RuntimeGame {
        let config = Config::default();
        let constant = ConstantData::default();
        let replace = ReplaceConfig::default();
        RuntimeGame {
            setting: emuera_core::SettingJson::default(),
            contents: ContentStore::default(),
            var_data: VariableData::new(GameBase::default(), &constant, &replace),
            idents: IdentifierDictionary::new(&config, &constant),
            config, replace, constant,
            program: Program::default(),
            diag: DiagnosticSink::new(0, false),
            rng: Sfmt19937::from_seed(1),
            game_dir: PathBuf::from("."),
            save_dir: None,
            debug_mode: false,
        }
    }

    fn eval(process: &mut Process, src: &str) -> Result<i64, EmueraError> {
        process.with_eval_ctx(|ctx| {
            let mut parse = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: None,
                position: None,
            };
            let expr = parse_expression_str(src, &mut parse)?;
            eval_int(&expr, ctx)
        })
    }

    #[test]
    fn phase3_table_commands_preserve_auxiliary_results() {
        let mut process = Process::new(game(), Box::new(HeadlessConsole::new()));
        let execute = |process: &mut Process, code, text| {
            let arg = process.with_eval_ctx(|ctx| emuera_script::build_instruction_arg(code, text, ctx, false))?;
            exec_ops::exec_non_flow_instruction(&mut process.exec_env(), code, &arg)?;
            Ok::<_, EmueraError>(())
        };
        let options = FunctionCode::DT_COLUMN_OPTIONS;
        let method = FunctionCode::Method;
        execute(&mut process, options, r#""missing","n",DEFAULT,4"#).unwrap();
        assert_eq!(eval(&mut process, "RESULT:0").unwrap(), 0);
        execute(&mut process, method, r#"DT_CREATE "t""#).unwrap();
        execute(&mut process, method, r#"DT_COLUMN_ADD "t","n","int16",0"#).unwrap();
        assert!(execute(&mut process, options, r#""t","id",DEFAULT,5"#).unwrap_err()
            .to_string().contains("DTCanNotEditIdColumn"));
        assert!(execute(&mut process, options, r#""t","n",DEFAULT,"bad""#).is_err());
        execute(&mut process, options, r#""t","n",DEFAULT,42"#).unwrap();
        execute(&mut process, method, r#"DT_ROW_ADD "t""#).unwrap();
        let row = eval(&mut process, "RESULT:0").unwrap();
        execute(&mut process, method, r#"DT_SELECT "t","n = 42""#).unwrap();
        assert_eq!(eval(&mut process, "RESULT:0").unwrap(), 1);
        assert_eq!(eval(&mut process, "RESULT:1").unwrap(), row);
        execute(&mut process, method, r#"DT_TOXML "t""#).unwrap();
        assert_eq!(eval(&mut process, r#"DT_FROMXML("copy",RESULTS:1,RESULTS:0)"#).unwrap(), 1);
        assert_eq!(eval(&mut process, r#"DT_CELL_GET("copy",0,"n")"#).unwrap(), 42);
    }

    #[test]
    fn debug_commands_preserve_suspended_execution_and_route_output() {
        let mut game = game();
        let id = LabelId(0);
        let mut label = FunctionLabel::new(
            id,
            "TEST",
            "TEST",
            ScriptPosition::new("test.erb", 1),
            0,
            false,
            false,
        );
        label.lines = Box::new([emuera_script::LogicalLine {
            line_no: 2,
            kind: LineKind::Instruction(InstructionNode::new(FunctionCode::WAIT)),
        }]);
        label.private_vars_mut().insert("WATCH_VALUE".into(), UserDefinedVarDef {
            name: "WATCH_VALUE".into(),
            is_str: false,
            is_savedata: false,
            is_global: false,
            is_const: false,
            is_ref: false,
            chara_data: false,
            scope: UserDefScope::PrivateDynamic,
            lengths: vec![1],
            default_int: vec![17],
            default_str: Vec::new(),
        });
        let mut frame = CallFrame::new_call("TEST", id, "TEST", None);
        reset_frame_for_label(&mut frame, &label);
        game.program.labels.push(label);
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        assert!(process.debug_trace_text().contains("ファイル名:なし"));
        process.state.push_frame(frame);
        process.state.set_current_line(Some(LineId { label: id, index: 0 }));
        process.pending = Some(InputRequest::new(12, InputType::EnterKey));
        let state = process.state.clone();
        let pending = process.pending.clone();

        assert_eq!(process.run_debug_command("RESULT = 12", false).unwrap(), None);
        assert_eq!(process.eval_debug_expr("RESULT + 3").unwrap(), "15");
        assert_eq!(process.eval_debug_expr("WATCH_VALUE + 1").unwrap(), "18");
        assert_eq!(process.run_debug_command("RESULT + 3", true).unwrap(), Some("15".into()));
        assert_eq!(process.run_debug_command(r#""文字列""#, false).unwrap(), Some("文字列".into()));
        process.run_debug_command("DEBUGPRINT tail", true).unwrap();
        assert_eq!(process.console.debug_console_log(), "15\ntail");
        assert_eq!(process.console.plain_log_text(), "RESULT = 12\n文字列");

        for command in ["RETURN 0", "WAIT", "PRINTW x", "PUTFORM x", "UPCHECK", "CUPCHECK", "SAVEDATA", "PRINTVL 1 / 0"] {
            assert!(process.run_debug_command(command, true).is_err(), "{command}");
        }
        assert_eq!(process.state, state);
        assert_eq!(process.pending, pending);
        assert_eq!(process.debug_trace_text(), "*実行中の行\nファイル名:test.erb\n行番号:2 関数名:TEST\n\n*スタックトレース\nCALL :@TEST:test.erb:1行目\n");
    }

    #[test]
    fn live_config_preserves_locked_fields_and_configures_console() {
        let mut game = game();
        game.config.window_x = 811;
        game.config.fixed_items.insert(emuera_core::ConfigCode::WindowX);
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        let new_config = Config { window_x: 901, window_y: 701, ..Config::default() };
        process.apply_config_live(new_config);
        assert_eq!(process.game.config.window_x, 811);
        assert_eq!(process.game.config.window_y, 701);
        assert!(process.game.config.fixed_items.contains(&emuera_core::ConfigCode::WindowX));
    }

    #[test]
    fn host_console_queries_report_position_focus_and_key_edges() {
        let mut console = HeadlessConsole::new();
        let host: &mut dyn RuntimeConsole = &mut console;
        let config = Config::default();
        assert_eq!(host.as_query_mut().client_width(&config), i64::from(config.window_x));
        host.set_mouse_pos(34, -25);
        host.set_client_size(640, 0);
        host.set_messkip(true);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key(65), 0);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 0);
        host.set_active(true);
        let query = host.as_query_mut();
        assert!(query.is_active() && query.messkip());
        assert_eq!((query.mouse_x(), query.mouse_y()), (34, -25));
        assert_eq!((query.client_width(&config), query.client_height(&config)), (640, 0));
        assert_eq!(query.get_key_triggered(65), 1);
        assert_eq!(query.get_key_triggered(65), 0);
        assert_eq!(query.get_key(65), 1);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 0);
        host.set_key_state(65, false);
        assert_eq!(host.as_query_mut().get_key(65), 0);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key(65), 1);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 0);
        host.set_key_state(65, false);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 1);
        for invalid in [-1, 256, i64::MAX] {
            assert_eq!(host.as_query_mut().get_key(invalid), 0);
            assert_eq!(host.as_query_mut().get_key_triggered(invalid), 0);
        }
    }

    #[test]
    fn script_methods_read_host_state() {
        let mut process = Process::new(game(), Box::new(HeadlessConsole::new()));
        process.console.set_mouse_pos(31, -17);
        process.console.set_key_state(65, true);
        assert_eq!(eval(&mut process, "GETKEY(65)").unwrap(), 0);
        assert_eq!(eval(&mut process, "ISACTIVE()").unwrap(), 0);
        process.console.set_active(true);
        assert_eq!(eval(&mut process, "GETKEYTRIGGERED(65)").unwrap(), 1);
        assert_eq!(eval(&mut process, "GETKEYTRIGGERED(65)").unwrap(), 0);
        assert_eq!(eval(&mut process, "GETKEY(65)").unwrap(), 1);
        assert_eq!(eval(&mut process, "MOUSEX()").unwrap(), 31);
        assert_eq!(eval(&mut process, "MOUSEY()").unwrap(), -17);
        assert_eq!(eval(&mut process, "ISACTIVE()").unwrap(), 1);
    }

    #[test]
    fn winapi_blocks_graphics_and_allows_sprite_queries_and_cbg_clear() {
        let mut game = game();
        game.config.text_drawing_mode = emuera_core::TextDrawingMode::WinApi;
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        assert_eq!(eval(&mut process, "SPRITECREATED(\"missing\")").unwrap(), 0);
        assert_eq!(eval(&mut process, "CBGCLEAR()").unwrap(), 1);
        assert!(eval(&mut process, "GCREATED(0)").unwrap_err().to_string().contains("WINAPI"));
    }

    #[test]
    fn title_discards_dynamic_graphics_and_detaches_cbg_graphics() {
        let mut process = Process::new(game(), Box::new(HeadlessConsole::new()));
        assert_eq!(eval(&mut process, "GCREATE(1, 4, 2)").unwrap(), 1);
        assert_eq!(eval(&mut process, "SPRITECREATE(\"image\", 1)").unwrap(), 1);
        assert_eq!(eval(&mut process, "CBGSETG(1, 0, 0, 10)").unwrap(), 1);
        assert_eq!(process.cbg().entries().len(), 2);
        process.goto_title();
        // M3 parity: CBG entries stay across GotoTitle while graphics slots become detached/uncreated.
        assert_eq!(process.cbg().entries().len(), 2);
        assert_eq!(eval(&mut process, "GCREATED(1)").unwrap(), 0);
        assert_eq!(eval(&mut process, "SPRITECREATED(\"image\")").unwrap(), 0);
    }

    #[test]
    fn headless_console_resolves_images_and_publishes_events() {
        let mut game = game();
        let graphics = game.contents.graphics_mut(1);
        graphics.g_create(4, 2).unwrap();
        let sprite = emuera_content::SpriteG::new(graphics, emuera_content::Rect::new(0, 0, 4, 2));
        game.contents.insert_sprite("test", emuera_content::Sprite::SpriteG(sprite));
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        let mut console = HeadlessConsole::new();
        {
            let mut env = process.exec_env();
            env.console = ExecConsole::Runtime(&mut console);
            exec_ops::exec_non_flow_instruction(
                &mut env, FunctionCode::PRINT_IMG, &InstructionArg::RawStr("test".into()),
            ).unwrap();
            env.console.emit_new_line();
            exec_ops::exec_non_flow_instruction(
                &mut env, FunctionCode::HTML_PRINT, &InstructionArg::HtmlPrint(Box::new(emuera_script::HtmlPrintArg {
                    html: Expr::Str("<img src='test'>".into()),
                    no_newline: None,
                })),
            ).unwrap();
        }
        console.emit_cbg_changed(CbgViewSnapshot::default());
        console.emit_set_anime_timer(40);
        assert_eq!(console.display_lines().len(), 2);
        for line in console.display_lines() {
            let DisplayPart::Image(image) = &line.buttons[0].parts[0] else { panic!("expected image") };
            assert!(!image.missing);
            assert_eq!(image.width, image.dest_h * 2);
        }
        assert!(console.frontend_events().ends_with(&[
            FrontendEvent::UpdateCbg(CbgViewSnapshot::default()),
            FrontendEvent::SetAnimeTimer(40),
        ]));
    }
}
