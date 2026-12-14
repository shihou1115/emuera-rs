use super::*;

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
        if let ExecConsole::Runtime(console) = &mut self.console
            && !self.cbg_events.is_empty()
        {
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
        &mut self,
        var: &VariableRef,
    ) -> Result<ResolvedRefTarget, EmueraError> {
        let evaluated_chara = if var.is_chara && !var.is_no_arg {
            let c = match var.args.first() {
                Some(expr) => self.with_eval_ctx(None, |ctx| eval_int(expr, ctx))?,
                None => self.vars.target(),
            };
            Some(chk_chara(c, self.vars.characters.len(), var.name())?)
        } else {
            None
        };
        resolve_ref_core(
            self.state,
            self.program,
            self.idents,
            self.vars,
            var,
            evaluated_chara,
            false,
        )
    }

    /// Resolves `var` for `Operand::resolve` (which evaluates indices itself and may inspect
    /// read-only arrays for operations like `VARSIZE` or `ARRAYCOPY`).
    pub(crate) fn resolve_operand_ref_target(
        &self,
        var: &VariableRef,
    ) -> Result<ResolvedRefTarget, EmueraError> {
        resolve_ref_core(self.state, self.program, self.idents, self.vars, var, None, true)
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
