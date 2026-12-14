use super::*;

// =====================================================================================
// Calls
// =====================================================================================

/// Argument value bound to one formal parameter at call time.
pub(super) enum BoundArg {
    Val(Value),
    Ref(ResolvedRefTarget),
    /// System call without arguments: the parameter keeps its current value.
    Skip,
}

/// Evaluates `CALL` arguments (already converted against the formal parameters) in the caller.
pub(super) fn bind_converted(
    env: &mut ExecEnv<'_>,
    pos: PositionRef<'_>,
    conv: &ConvertedCallArgs,
) -> Result<smallvec::SmallVec<[BoundArg; 4]>, EmueraError> {
    let mut out = smallvec::SmallVec::with_capacity(conv.values.len());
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
pub(super) fn bind_user_call_args(
    env: &mut ExecEnv<'_>,
    label: &FunctionLabel,
    args: &[Option<UserCallArg>],
) -> Result<smallvec::SmallVec<[BoundArg; 4]>, EmueraError> {
    if args.len() > label.params.len() {
        return Err(EmueraError::code(format!(
            "関数@{}に指定された引数が多すぎます({}/{})",
            label.name,
            args.len(),
            label.params.len()
        )));
    }
    let mut out = smallvec::SmallVec::with_capacity(label.params.len());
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
pub(super) fn def_default_get(def: &UserDefinedVarDef, indices: &[i64]) -> Result<Value, EmueraError> {
    let off = PrivateSlot::offset_for(&def.lengths, indices)?;
    Ok(if def.is_str {
        Value::Str(def.default_str.get(off).cloned().unwrap_or_default())
    } else {
        Value::Int(def.default_int.get(off).copied().unwrap_or(0))
    })
}

pub(super) fn slot_from_def(def: &UserDefinedVarDef) -> PrivateSlot {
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
pub(super) fn reset_frame_for_label(frame: &mut CallFrame, label: &FunctionLabel) {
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
pub(super) fn enter_frame(
    env: &mut ExecEnv<'_>,
    mut frame: CallFrame,
    bound: smallvec::SmallVec<[BoundArg; 4]>,
) -> Result<(), EmueraError> {
    let program = env.program;
    let label = program.get_label(frame.current_label);
    reset_frame_for_label(&mut frame, label);
    frame.ref_args.resize(label.params.len(), None);
    let mut values = smallvec::SmallVec::<[(usize, Value); 4]>::new();
    for (i, (param, b)) in label.params.iter().zip(bound).enumerate() {
        match b {
            BoundArg::Ref(target) => {
                if let VarTarget::UserPrivate { name: n, .. } = &param.var.target {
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
pub(super) fn run_method(
    exec: &mut ExecEnv<'_>,
    id: LabelId,
    label: &FunctionLabel,
    return_line: Option<LineId>,
    bound: smallvec::SmallVec<[BoundArg; 4]>,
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

pub(super) fn push_system_call(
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
        enter_frame(env, frame, smallvec::SmallVec::new())?;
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
            let mut out = smallvec::SmallVec::with_capacity(label.params.len());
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
pub(super) fn check_callable(label: &FunctionLabel) -> Result<(), EmueraError> {
    if label.method_return_type.is_some() {
        return Err(EmueraError::code(format!(
            "#FUNCTION(S)が定義された関数@{}({}:{}行目)に対し通常のCALLが行われました",
            label.name, label.position.filename(), label.position.line_no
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

pub(super) fn is_jump_code(code: FunctionCode) -> bool {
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
pub(super) fn catch_target(program: &Program, label: LabelId, open: usize, node: &InstructionNode) -> Option<usize> {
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
/// Whether a GOTO label argument is constant (C# `Argument.IsConst` after restructuring).
fn is_constant_label(expr: &emuera_script::Expr) -> bool {
    use emuera_script::{Expr, StrFormPart};
    let literal = |e: &Expr| matches!(e, Expr::Int(_) | Expr::Str(_));
    match expr {
        Expr::Str(_) => true,
        Expr::StrForm(sf) => sf.parts.iter().all(|part| match part {
            StrFormPart::IntExpr { expr, width, .. } | StrFormPart::StrExpr { expr, width, .. } => {
                literal(expr) && width.as_deref().is_none_or(literal)
            }
            _ => false,
        }),
        _ => false,
    }
}

pub(super) fn try_failed(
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

pub(super) enum CallTarget {
    Label(LabelId),
    Event(String),
}

/// Resolves a (normalized) call target; `Err` for illegal targets, `Ok(None)` when absent.
pub(super) fn resolve_call_target(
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
pub(super) fn enter_call_target(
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
            enter_frame(env, frame, smallvec::SmallVec::new())?;
            Ok(true)
        }
    }
}

pub(super) fn exec_call(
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

pub(super) fn exec_try_call_list(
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
pub(super) fn find_goto_label(env: &ExecEnv<'_>, label: LabelId, name: &str) -> Option<usize> {
    let fl = env.program.get_label(label);
    let key = env.idents.norm_func(name);
    let goto_labels = fl.goto_labels();
    goto_labels
        .get(&key)
        .or_else(|| goto_labels.get(name))
        .copied()
}

pub(super) fn exec_goto(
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
            .lines()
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
        // C# GOTO_Instruction: a constant label (folded at load) with no target just returns,
        // so the next line runs; only a computed label falls back to JumpToEndCatch.
        let folded = env.with_eval_ctx(Some(pos), |ctx| emuera_script::restructure(name_expr.clone(), ctx))?;
        if is_constant_label(&folded) {
            return shift(env);
        }
        return try_failed(env, line_id, node);
    };
    if env
        .program
        .get_label(label)
        .lines()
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

pub(super) fn exec_try_goto_list(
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

pub(super) fn exec_call_event(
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
                sub_name, l.position.filename(), l.position.line_no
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
    enter_frame(env, frame, smallvec::SmallVec::new())?;
    Ok(StepResult::Continue)
}

/// `CALLF` / `CALLFORMF`: evaluates an expression function and discards its value.
pub(super) fn exec_callf(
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
