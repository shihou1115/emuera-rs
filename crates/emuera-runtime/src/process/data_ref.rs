use super::*;

// =====================================================================================
// PRINTDATA / STRDATA
// =====================================================================================

/// Choices of a `PRINTDATA`/`STRDATA` block: each is the list of `DATA`/`DATAFORM` lines.
pub(super) fn collect_data_choices(program: &Program, label: LabelId, open: usize, end: usize) -> Vec<Vec<usize>> {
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

pub(super) fn data_line_texts(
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

pub(super) fn exec_print_data(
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

pub(super) fn exec_str_data(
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

pub(super) fn exec_ref(
    env: &mut ExecEnv<'_>,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    let InstructionArg::Ref(r) = arg else {
        return Err(missing_link(FunctionCode::REF));
    };
    let VarTarget::UserPrivate { name: dst_name, .. } = &r.dst.target else {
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
    if matches!(r.src, RefSource::Name(_)) {
        env.vars.set_result(i64::from(ok));
    }
    shift(env)
}

/// `REFBYNAME`: looks `name` up like the parser would; `None` when absent or type-incompatible.
pub(super) fn resolve_ref_by_name(env: &ExecEnv<'_>, name: &str, dst: &VariableRef) -> Option<ResolvedRefTarget> {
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
