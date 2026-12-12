use super::*;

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


impl UserMethodInvoker for RuntimeMethodInvoker<'_> {
    fn private_int_at_zero(&self, name: &str, slot: u32) -> Option<i64> {
        let frame = self.state.current_frame()?;
        let index = slot as usize;
        let scope = linked_int_scope(self.program, frame.current_label, name, index)?;
        let data = if scope == UserDefScope::PrivateDynamic {
            frame.privates.get(index)?
        } else {
            self.state.static_privates.get(frame.current_label, index)?
        };
        data.offset(&[0]).ok()?;
        data.ints.first().copied()
    }

    fn current_local_slot(&self) -> u32 {
        self.state.current_frame().map_or(u32::MAX, |frame| self.program.get_label(frame.current_label).local_slot)
    }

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
        let Some(id) = program.resolve_method_call(
            self.state.current_line(), name, env.idents.ic_function(), |n| env.idents.norm_func(n),
        ) else {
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
        self.get_private_var_at(name, u32::MAX, indices, env)
    }

    fn get_private_var_at(
        &self,
        name: &str,
        slot: u32,
        indices: &[i64],
        env: &EvalEnvRef<'_>,
    ) -> Result<Value, EmueraError> {
        let pos = env.position;
        let (frame, label_id, index, key, def) = private_ctx(self.state, self.program, env.idents, name, slot)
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
        self.set_private_var_at(name, u32::MAX, indices, value, env)
    }

    fn set_private_var_at(
        &mut self,
        name: &str,
        slot: u32,
        indices: &[i64],
        value: Value,
        env: &mut EvalEnv<'_>,
    ) -> Result<(), EmueraError> {
        let pos = env.position.map(PositionRef::to_owned);
        set_private_impl(self.state, self.program, env, name, slot, indices, value)
            .map_err(|e| attach_pos(e, pos.as_ref().map(ScriptPosition::as_ref)))
    }

    fn plus_private_var(
        &mut self,
        name: &str,
        indices: &[i64],
        delta: i64,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        self.plus_private_var_at(name, u32::MAX, indices, delta, env)
    }

    fn plus_private_var_at(
        &mut self,
        name: &str,
        slot: u32,
        indices: &[i64],
        delta: i64,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        // 高速経路: 通常の DYNAMIC 整数プライベート変数 (FOR のカウンタ、`X += n` など) は
        // スロットを直接 1 回で読み書きする (位置情報の複製と 2 度の名前解決を避ける)。
        // STATIC (関数の #DIM の既定) も同様に、既存スロットがあれば直接更新する。
        let fast_slot = match private_ctx(self.state, self.program, env.idents, name, slot) {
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
            self.get_private_var_at(name, slot, indices, &r)?.as_int()?
        };
        let next = cur.wrapping_add(delta);
        self.set_private_var_at(name, slot, indices, Value::Int(next), env)?;
        Ok(next)
    }

    fn private_var_lengths(
        &self,
        name: &str,
        env: &EvalEnvRef<'_>,
    ) -> Result<VarLengths, EmueraError> {
        self.private_var_lengths_at(name, u32::MAX, env)
    }

    fn private_var_lengths_at(
        &self,
        name: &str,
        slot: u32,
        env: &EvalEnvRef<'_>,
    ) -> Result<VarLengths, EmueraError> {
        let pos = env.position;
        let (frame, label_id, index, key, def) = private_ctx(self.state, self.program, env.idents, name, slot)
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
