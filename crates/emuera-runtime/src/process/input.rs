use super::*;

// =====================================================================================
// Input
// =====================================================================================

pub(super) fn input_skip_check(env: &mut ExecEnv<'_>) -> Result<bool, EmueraError> {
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

pub(super) fn store_input_default(vars: &mut VariableData, index: usize, value: Value) {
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

pub(super) fn input_flag(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, expr: Option<&Expr>) -> Result<bool, EmueraError> {
    Ok(expr.map(|expr| ev_int(env, pos, expr)).transpose()?.unwrap_or(0) != 0)
}

pub(super) fn exec_input(
    env: &mut ExecEnv<'_>,
    code: FunctionCode,
    arg: &InstructionArg,
    pos: PositionRef<'_>,
) -> Result<StepResult, EmueraError> {
    use FunctionCode as C;
    if code == C::INPUTANY {
        if input_skip_check(env)? {
            return shift(env);
        }
        let req = env.new_request(InputType::AnyValue);
        return env.request_script_input(req, PendingScriptInput::InputAny);
    }
    let button = matches!(code, C::BINPUT | C::BINPUTS | C::ONEBINPUT | C::ONEBINPUTS);
    if let InstructionArg::Input(inp) = arg {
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
        if env.state.skip_print() {
            if let Some(value) = default {
                store_input_default(env.vars, 0, value);
                return shift(env);
            }
            if input_skip_check(env)? {
                return shift(env);
            }
        }
        if button && let ExecConsole::Runtime(console) = &mut env.console {
            console.flush_pending_line();
        }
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
                if env.state.skip_print() {
                    store_input_default(env.vars, 0, Value::Str(def));
                    return shift(env);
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
                if env.state.skip_print() {
                    store_input_default(env.vars, 0, Value::Int(def));
                    return shift(env);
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

pub(super) fn first_digit(v: i64) -> i64 {
    v.unsigned_abs()
        .to_string()
        .chars()
        .next()
        .and_then(|c| c.to_digit(10))
        .map_or(v, i64::from)
}

/// Code of the instruction the script is waiting on (input lines stay current while waiting).
pub(super) fn waiting_code(env: &ExecEnv<'_>) -> Option<FunctionCode> {
    let line = env.state.current_line()?;
    node_at(env.program, line.label, line.index).map(|n| n.code)
}

/// Applies a submitted response to the script variables (`InputInteger` / `InputString` /
/// `InputResult5`), echoing value inputs like `doInputToEmueraProgram`.
pub(super) fn apply_script_input(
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
            // `AllowLongInputByMouse`: ONEINPUT keeps a multi-character value only when it came
            // from a clicked button (C# `PressEnterKey(changedByMouse)`), and only when enabled.
            let long_by_mouse = env.config.allow_long_input_by_mouse
                && (matches!(kind, PendingScriptInput::BInputInt { .. })
                    || matches!(&env.console, ExecConsole::Runtime(c) if c.matches_active_int_button(value)));
            if one && !timed_out && !long_by_mouse && !(0..=9).contains(&value) {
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
            let long_by_mouse = env.config.allow_long_input_by_mouse
                && (matches!(kind, PendingScriptInput::BInputStr { .. })
                    || matches!(&env.console, ExecConsole::Runtime(c) if c.matches_active_str_button(&value)));
            if one && !timed_out && !long_by_mouse {
                value = value.chars().take(1).collect();
            }
            env.console.emit_set_is_timeout(timed_out);
            // C# echoes with Print(str) + PrintFlush(false); an empty string adds no line.
            if !value.is_empty() {
                env.console.emit_print(&value);
                env.console.emit_new_line();
            }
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
                    if env.config.emuera_net_vvii {
                        env.vars.set_results_at(5, results.as_deref().unwrap_or(""));
                    } else if let Some(value) = results {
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
