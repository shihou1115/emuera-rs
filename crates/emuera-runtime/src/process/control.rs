use super::*;

// ---------------- IF / SELECTCASE ----------------

pub(super) fn exec_if(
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

pub(super) fn exec_select_case(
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

pub(super) fn exec_loop_head(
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
pub(super) fn advance_loop(
    env: &mut ExecEnv<'_>,
    head: usize,
    pos: PositionRef<'_>,
) -> Result<Option<bool>, EmueraError> {
    let Some(frame) = env.state.current_frame_mut() else {
        return Ok(None);
    };
    let Some(loop_idx) = frame.loop_states.position_rev(head) else {
        return Ok(None);
    };
    let st = frame.loop_states.get_at(loop_idx).expect("checked loop index");
    if let VarTarget::UserPrivate { name, slot } = &st.var.target
        && st.var.is_mutable_int()
        && matches!(st.var.args.as_ref(), [Expr::Int(0)])
    {
        let (step, end, label, index) = (st.step, st.end, frame.current_label, *slot as usize);
        if let Some(scope) = linked_int_scope(env.program, label, name, index) {
            if scope == UserDefScope::PrivateDynamic {
                if let Some(value) = frame.privates.get_mut(index).and_then(|s| s.scalar_int_mut()) {
                    let next = value.wrapping_add(step);
                    *value = next;
                    let cont = loop_continues(step, end, next);
                    if cont {
                        if let Some(st) = frame.loop_states.get_at_mut(loop_idx) {
                            st.counter = next;
                        }
                    } else {
                        frame.loop_states.remove_at(loop_idx);
                    }
                    return Ok(Some(cont));
                }
            } else if let Some(value) = env
                .state
                .static_privates
                .get_mut(label, index)
                .and_then(|s| s.scalar_int_mut())
            {
                let next = value.wrapping_add(step);
                *value = next;
                let cont = loop_continues(step, end, next);
                if let Some(frame) = env.state.current_frame_mut() {
                    if cont {
                        if let Some(st) = frame.loop_states.get_at_mut(loop_idx) {
                            st.counter = next;
                        }
                    } else {
                        frame.loop_states.remove_at(loop_idx);
                    }
                }
                return Ok(Some(cont));
            }
        }
    }
    let st = env
        .state
        .current_frame()
        .and_then(|f| f.loop_states.get_at(loop_idx))
        .expect("checked loop index");
    let (var, step, end) = (st.var.clone(), st.step, st.end);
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

pub(super) fn exec_loop_tail(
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

pub(super) fn loop_head_cond(env: &mut ExecEnv<'_>, label: LabelId, head: usize) -> Result<bool, EmueraError> {
    let program = env.program;
    let head_node = node_at(program, label, head).ok_or_else(|| missing_link(FunctionCode::WHILE))?;
    let pos = pos_of(program, label, head);
    let InstructionArg::Int(e) = instruction_arg(env, program.get_label(label), head_node, pos)?
    else {
        return Err(missing_link(head_node.code));
    };
    Ok(ev_int(env, pos, e)? != 0)
}

pub(super) fn exec_break(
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

pub(super) fn exec_continue(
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
            let lpos = line_pos(program, label, close).unwrap_or(pos);
            // C# CONTINUE_Instruction: an error LOOP line throws CodeEE(tFunc.ErrMes, tFunc.Position),
            // so a LOOP argument that fails to build (C# folds `LOOP 1 / 0` at load) is reported
            // at the LOOP line, not at the CONTINUE.
            if loop_node.is_error {
                return Err(EmueraError::code_at(
                    loop_node.err_message().unwrap_or_default(),
                    lpos.to_owned(),
                ));
            }
            let arg = instruction_arg(env, program.get_label(label), loop_node, lpos).map_err(|e| match e {
                EmueraError::Code { message, position: None } => EmueraError::code_at(message, lpos.to_owned()),
                other => other,
            })?;
            let InstructionArg::Int(e) = arg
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
