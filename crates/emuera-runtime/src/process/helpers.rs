use super::*;

// =====================================================================================
// Error / position helpers
// =====================================================================================

/// Fills in `pos` when the error does not carry a position yet.
pub(super) fn attach_pos(e: EmueraError, pos: Option<PositionRef<'_>>) -> EmueraError {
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
        EmueraError::Unexpected {
            message,
            position: None,
        } => EmueraError::Unexpected {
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

pub(super) fn err_at(message: impl Into<String>, pos: Option<PositionRef<'_>>) -> EmueraError {
    EmueraError::Code {
        message: message.into(),
        position: pos.map(PositionRef::to_owned),
    }
}

pub(super) fn current_position<'p>(env: &ExecEnv<'p>) -> Option<PositionRef<'p>> {
    let line = env.state.current_line()?;
    line_pos(env.program, line.label, line.index)
}

pub(super) fn data_state_code(state: EraDataState) -> i64 {
    match state {
        EraDataState::Ok => 0,
        EraDataState::FileNotFound => 1,
        EraDataState::GameCodeMismatch => 2,
        EraDataState::VersionMismatch => 3,
        EraDataState::InvalidFile => 4,
    }
}

pub(super) fn default_value(ty: ValueType) -> Value {
    match ty {
        ValueType::Int => Value::Int(0),
        ValueType::Str => Value::Str(String::new()),
    }
}

/// `FORCEKANA` conversion applied by `PRINTDATAK*` (`ExpressionMediator.ConvertStringType`).
pub(super) fn convert_kana(text: String, mode: i64) -> String {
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

pub(super) fn node_at(program: &Program, label: LabelId, index: usize) -> Option<&InstructionNode> {
    program
        .get_label(label)
        .lines()
        .get(index)
        .and_then(|l| l.as_instruction())
}

pub(super) fn line_pos(program: &Program, label: LabelId, index: usize) -> Option<PositionRef<'_>> {
    let fl = program.labels.get(label.0)?;
    let line = fl.lines().get(index)?;
    Some(PositionRef::new(fl.position.filename(), line.line_no))
}

pub(super) fn pos_of(program: &Program, label: LabelId, index: usize) -> PositionRef<'_> {
    program.get_label(label).line_pos_ref(index)
}

/// Original `state.JumpTo(line idx)` + implicit `ShiftNextLine`: resume after line `idx`.
pub(super) fn continue_after(env: &mut ExecEnv<'_>, label: LabelId, idx: usize) {
    let program = env.program;
    env.state.jump_to(LineId { label, index: idx });
    env.state.shift_next_line(program);
}

pub(super) fn shift(env: &mut ExecEnv<'_>) -> Result<StepResult, EmueraError> {
    let program = env.program;
    env.state.shift_next_line(program);
    Ok(StepResult::Continue)
}

pub(super) fn missing_link(code: FunctionCode) -> EmueraError {
    EmueraError::code(format!(
        "命令{}の対応する行が見つかりません(構文エラー)",
        code.canonical_name()
    ))
}

pub(super) fn ev_int(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<i64, EmueraError> {
    env.with_eval_ctx(Some(pos), |ctx| eval_int(e, ctx))
}

pub(super) fn ev_str(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<String, EmueraError> {
    env.with_eval_ctx(Some(pos), |ctx| eval_str(e, ctx))
}

pub(super) fn ev_val(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<Value, EmueraError> {
    env.with_eval_ctx(Some(pos), |ctx| eval_expr(e, ctx))
}

/// String form of a call / goto target name (`Expr::Str` constant or `%FORM%`).
pub(super) fn ev_name(env: &mut ExecEnv<'_>, pos: PositionRef<'_>, e: &Expr) -> Result<String, EmueraError> {
    match e {
        Expr::Str(s) => Ok(s.to_string()),
        Expr::StrForm(sf) => env.with_eval_ctx(Some(pos), |ctx| eval_str_form(sf, ctx)),
        other => ev_str(env, pos, other),
    }
}

pub(super) fn arg_text(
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
pub(super) fn count_var() -> VariableRef {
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

pub(super) fn loop_continues(step: i64, end: i64, counter: i64) -> bool {
    (step > 0 && end > counter) || (step < 0 && end < counter)
}
