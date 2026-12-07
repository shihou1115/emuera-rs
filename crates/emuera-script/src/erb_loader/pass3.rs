use crate::argument::InstructionArg;
use crate::instruction::FunctionCode;
use crate::program::{FunctionLabel, LabelId, LineKind, LogicalLine, Program, empty_private_vars};
use crate::value::{EvalContext, HeadlessConsoleQuery, VarsRef};
use emuera_core::{Config, DiagnosticSink, PositionRef, ReduceArgumentOnLoadFlag, ReplaceConfig, Sfmt19937, WarningLevel};
use emuera_core::parallel::{WORKER_STACK_SIZE, worker_count};
use emuera_data::{ConstantData, VariableCode, VariableData};
use crate::arg_builder::build_instruction_arg;
use crate::ident::IdentifierDictionary;
use super::ErbLoadOptions;
use super::control_flow::{nest_check_label, set_jump_to_label};
use super::call_depth::{collect_arg_user_calls, compute_call_depth_and_warn};

#[allow(clippy::too_many_arguments)]
pub(super) fn check_script(
    program: &mut Program,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &VariableData,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    opts: ErbLoadOptions,
) {
    let need_reduce = opts.force_reduce_all
        || opts.analysis_mode
        || matches!(config.reduce_argument_on_load, ReduceArgumentOnLoadFlag::Yes);
    // Every label starts from a freshly seeded generator; copying one is much cheaper than seeding.
    let seeded_rng = Sfmt19937::from_seed(0);
    let env = ArgCheckEnv {
        config,
        replace,
        constant,
        idents,
        opts,
        need_reduce,
        seeded_rng: &seeded_rng,
    };
    let label_count = program.labels.len();
    let mut use_call_form = false;
    let mut extra_user_calls = vec![Vec::new(); label_count];

    // Steps A/B only read `vars` (enforced via `VarsRef::ReadOnly`), so workers share `&VariableData`
    // without cloning it. Diagnostics are replayed in label order afterwards.
    const CHUNK: usize = 256;
    const MAX_WORKERS: usize = 8;
    let workers = worker_count(label_count / CHUNK, MAX_WORKERS);
    if workers <= 1 {
        for (idx, fl) in program.labels.iter_mut().enumerate() {
            use_call_form |= check_label_args(fl, &env, vars, diag, &mut extra_user_calls[idx]);
        }
    } else {
        let (min_level, analysis_mode) = (diag.min_level, diag.analysis_mode);
        let queue = std::sync::Mutex::new(program.labels.chunks_mut(CHUNK).enumerate());
        let results = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let work = || {
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                        let Some((chunk_idx, chunk)) = next else {
                            break;
                        };
                        let base = chunk_idx * CHUNK;
                        let mut local = DiagnosticSink::new(min_level, analysis_mode);
                        let mut chunk_call_form = false;
                        let mut chunk_user_calls = Vec::new();
                        for (offset, fl) in chunk.iter_mut().enumerate() {
                            let mut calls = Vec::new();
                            chunk_call_form |=
                                check_label_args(fl, &env, vars, &mut local, &mut calls);
                            if !calls.is_empty() {
                                chunk_user_calls.push((base + offset, calls));
                            }
                        }
                        results.lock().unwrap_or_else(|e| e.into_inner()).push((
                            chunk_idx,
                            local.drain(),
                            chunk_call_form,
                            chunk_user_calls,
                        ));
                    }
                };
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK_SIZE)
                    .spawn_scoped(scope, work)
                    .expect("failed to spawn loader thread");
            }
        });
        let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
        results.sort_by_key(|(chunk_idx, ..)| *chunk_idx);
        for (_, warnings, chunk_call_form, chunk_user_calls) in results {
            use_call_form |= chunk_call_form;
            for w in warnings {
                diag.warn(w.message, w.position, w.level);
            }
            for (idx, calls) in chunk_user_calls {
                extra_user_calls[idx] = calls;
            }
        }
    }

    // Step C: setJumpTo
    for label_idx in 0..label_count {
        if program.labels[label_idx].is_error {
            continue;
        }
        set_jump_to_label(
            program,
            LabelId(label_idx),
            config,
            idents,
            diag,
            !need_reduce,
        );
    }

    // Step D: BFS call graph depth & uncalled warnings
    compute_call_depth_and_warn(
        program,
        config,
        idents,
        diag,
        use_call_form,
        &extra_user_calls,
    );
}

pub(super) fn is_link_checked_code(code: FunctionCode) -> bool {
    matches!(
        code,
        FunctionCode::GOTO
            | FunctionCode::TRYGOTO
            | FunctionCode::TRYCGOTO
            | FunctionCode::RETURNF
            | FunctionCode::CALLEVENT
            | FunctionCode::CALL
            | FunctionCode::JUMP
            | FunctionCode::TRYCALL
            | FunctionCode::TRYJUMP
            | FunctionCode::TRYCCALL
            | FunctionCode::TRYCJUMP
            | FunctionCode::CALLF
            | FunctionCode::TRYCALLF
            | FunctionCode::FUNC
    )
}

/// Read-only inputs of Pass 3 steps A/B.
struct ArgCheckEnv<'a> {
    config: &'a Config,
    replace: &'a ReplaceConfig,
    constant: &'a ConstantData,
    idents: &'a IdentifierDictionary,
    opts: ErbLoadOptions,
    need_reduce: bool,
    seeded_rng: &'a Sfmt19937,
}

/// Pass 3 steps A (nest check & control-flow linking) and B (argument building) for one label.
/// Returns whether the label uses a `CALLFORM`-like instruction.
fn check_label_args(
    fl: &mut FunctionLabel,
    env: &ArgCheckEnv<'_>,
    vars: &VariableData,
    diag: &mut DiagnosticSink,
    extra_user_calls: &mut Vec<String>,
) -> bool {
    if fl.is_error {
        return false;
    }
    let opts = env.opts;
    let mut use_call_form = false;

    // Step A: nestCheck & control-flow linking within the function
    nest_check_label(fl, diag);

    // Step B: setArgument
    let mut rng = env.seeded_rng.clone();
    let mut console = HeadlessConsoleQuery::default();
    let FunctionLabel {
        lines,
        raw_arg_buf,
        cold,
        key,
        position,
        ..
    } = fl;
    let private_var_defs = match cold.as_deref() {
        Some(c) => &c.private_vars,
        None => empty_private_vars(),
    };
    for line in lines.iter_mut() {
        let LogicalLine { line_no, kind } = line;
        let line_no = *line_no;
        let LineKind::Instruction(node) = kind else {
            continue;
        };
        if node.is_error {
            continue;
        }
        if matches!(
            node.code,
            FunctionCode::CALLFORM
                | FunctionCode::JUMPFORM
                | FunctionCode::TRYCALLFORM
                | FunctionCode::TRYJUMPFORM
                | FunctionCode::TRYCCALLFORM
                | FunctionCode::TRYCJUMPFORM
                | FunctionCode::CALLFORMF
                | FunctionCode::TRYCALLFORMF
                | FunctionCode::TRYCALLLIST
                | FunctionCode::TRYJUMPLIST
        ) {
            use_call_form = true;
        }
        let pos_ref = PositionRef::new(position.filename(), line_no);
        if node.code == FunctionCode::REPEAT && env.idents.is_forbidden_var(VariableCode::COUNT) {
            diag.warn(
                "COUNTの使用が禁止されているためREPEAT命令は実行時にエラーになります",
                Some(pos_ref.to_owned()),
                WarningLevel::Warn,
            );
        }
        let wanted = !(node.code.is_debug() && !opts.debug_mode)
            && (env.need_reduce || node.code.is_flow_control() || node.code.is_force_set_arg());
        if !wanted {
            continue;
        }
        let built = {
            let mut eval_ctx = EvalContext {
                config: env.config,
                replace: env.replace,
                constant: env.constant,
                vars: VarsRef::ReadOnly(vars),
                rng: &mut rng,
                idents: env.idents,
                diag: &mut *diag,
                console: &mut console,
                user_methods: None,
                current_function_key: Some(key.as_ref()),
                private_var_defs: Some(private_var_defs),
                game_dir: None,
                position: Some(pos_ref),
            };
            build_instruction_arg(
                node.code,
                node.raw_arg(raw_arg_buf),
                &mut eval_ctx,
                opts.debug_mode,
            )
        };
        match built {
            Ok(arg) => {
                if env.need_reduce
                    || matches!(arg, InstructionArg::Void)
                    || is_link_checked_code(node.code)
                {
                    node.set_arg(arg);
                } else {
                    collect_arg_user_calls(&arg, extra_user_calls);
                }
            }
            Err(e) => {
                let msg = e.to_string();
                diag.warn(&msg, Some(pos_ref.to_owned()), WarningLevel::Error);
                node.mark_error(msg);
            }
        }
    }
    fl.compact_raw_arg_buf();
    use_call_form
}
