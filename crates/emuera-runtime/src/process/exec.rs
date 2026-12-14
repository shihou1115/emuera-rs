use super::*;

// =====================================================================================
// Script stepping
// =====================================================================================

/// Executes the line at `state.current_line()` (or handles the end of the current function).
pub(crate) fn step_env(env: &mut ExecEnv<'_>) -> Result<StepResult, EmueraError> {
    let program = env.program;
    if env.state.current_frame().is_none() {
        return Ok(StepResult::Continue);
    }
    let Some(line_id) = env.state.current_line() else {
        function_end(env);
        return Ok(StepResult::Continue);
    };
    let fl = program.get_label(line_id.label);
    let Some(line) = fl.lines().get(line_id.index) else {
        function_end(env);
        return Ok(StepResult::Continue);
    };
    // 性能: 位置と関数名は複製せず参照で渡す (毎ステップの確保を避ける)。
    let pos = PositionRef::new(fl.position.filename(), line.line_no);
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
        LineKind::Instruction(node) => {
            if !node.is_error && node.code.is_debug() && !env.debug_mode {
                shift(env)
            } else {
                match instruction_arg(env, fl, node, pos) {
                    Ok(arg) => exec_instruction(env, line_id, node, arg, pos),
                    Err(e) => Err(e),
                }
            }
        }
    };
    result.map_err(|e| attach_pos(e, Some(pos)))
}

/// The parsed argument of `node`, building (and caching on the node) on first execution.
pub(super) fn instruction_arg<'n>(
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
            build_instruction_arg(node.code, node.raw_arg(fl.raw_arg_buf()), ctx, debug_mode)
        })
    })
}

/// Falling off the end of a function (`NullLine` / next `FunctionLabelLine`).
pub(super) fn function_end(env: &mut ExecEnv<'_>) {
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
pub(super) fn do_return(env: &mut ExecEnv<'_>, ret: i64) {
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
            env.console.emit_set_is_skip(env.state.skip_print());
        }
        return;
    }
}

pub(super) fn exec_instruction<'p>(
    env: &mut ExecEnv<'p>,
    line_id: LineId,
    node: &InstructionNode,
    arg: &InstructionArg,
    pos: PositionRef<'p>,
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
            "{}命令は#FUNCTION中で使うことはできません",
            code.canonical_name()
        )));
    }
    // C# Process.runScriptProc: `if (skipPrint && func.Function.IsPrint())` skips the line
    // without building or evaluating its argument.
    if env.state.skip_print() && code.is_skipped_while_skipping_print() {
        return shift(env);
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
            let len = env.program.get_label(label).lines().len();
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
                // C# hands the SingleTerm back as is; the caller reads `Int`/`Str` of the other
                // type as 0 / null.
                InstructionArg::ReturnF(Some(e)) => match (ev_val(env, pos, e)?, ty) {
                    (Value::Str(_), ValueType::Int) => Value::Int(0),
                    (Value::Int(_), ValueType::Str) => Value::Str(String::new()),
                    (v, _) => v,
                },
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
            env.state.skip_disp = false;
            env.state.calltrain_active = false;
            env.state.calltrain_count = 0;
            env.state.calltrain_index = 0;
            env.state.calltrain_commands.clear();
            env.console.emit_set_is_skip(false);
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
            // C# NOSKIP: saveSkip = skipPrint; skipPrint = false.
            env.state.save_skip = env.state.skip_disp;
            env.state.skip_disp = false;
            env.console.emit_set_is_skip(env.state.skip_print());
            shift(env)
        }
        C::ENDNOSKIP => {
            // C# ENDNOSKIP: if (saveSkip) skipPrint = true.
            if env.state.save_skip {
                env.state.skip_disp = true;
            }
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
                    let bound: smallvec::SmallVec<[BoundArg; 4]> =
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
            if env.state.calltrain_active {
                env.state.calltrain_active = false;
                env.state.calltrain_count = 0;
                env.state.calltrain_index = 0;
                env.state.calltrain_commands.clear();
                env.state.skip_disp = false;
                env.console.emit_set_is_skip(env.state.skip_print());
            }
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
            match exec_ops::exec_non_flow_instruction_at(env, code, arg, Some(pos))? {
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

pub(super) fn to_u32_arg(value: i64, func: &str, argnum: usize) -> Result<i64, EmueraError> {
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
pub(super) fn parse_int_text(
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

pub(super) fn coerce_value(v: Value, ty: ValueType) -> Result<Value, EmueraError> {
    match (v, ty) {
        (Value::Int(i), ValueType::Int) => Ok(Value::Int(i)),
        (Value::Str(s), ValueType::Str) => Ok(Value::Str(s)),
        (Value::Int(i), ValueType::Str) => Ok(Value::Str(i.to_string())),
        (Value::Str(_), ValueType::Int) => {
            Err(EmueraError::code("文字列型の値を整数型として扱うことはできません"))
        }
    }
}
