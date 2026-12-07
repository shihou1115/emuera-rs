use crate::argument::FunctionParam;
use crate::ast::{Expr, VarTarget};
use crate::parser::{ArgsEndWith, ParseContext, TermEndWith, parse_arguments, parse_expression};
use crate::program::Program;
use crate::value::{EvalContext, HeadlessConsoleQuery, Value, ValueType, VarsRef};
use emuera_core::{Config, DiagnosticSink, EmueraError, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer, ReplaceConfig, Sfmt19937, StringStream, WarningLevel};
use emuera_data::{ConstantData, VariableCode, VariableData};
use std::collections::HashSet;
use crate::eval::restructure;
use crate::ident::IdentifierDictionary;
use super::ErbLoadOptions;
use super::pass1::warn_erd_identifier_duplicate;

#[allow(clippy::too_many_arguments)]
pub(super) fn set_labels_arg(
    program: &mut Program,
    raw_arg_texts: Vec<Option<String>>,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &mut VariableData,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    opts: ErbLoadOptions,
) {
    let mut rng = Sfmt19937::from_seed(0);
    let mut console = HeadlessConsoleQuery::default();
    let lex_opts = LexOptions {
        system_allow_full_space: config.system_allow_full_space,
        system_ignore_triple_symbol: config.system_ignore_triple_symbol,
        debug_mode: opts.debug_mode,
        use_macro: idents.use_macro(),
        has_rename_dic: false,
    };

    for (fl, raw_arg_opt) in program.labels.iter_mut().zip(raw_arg_texts) {
        let Some(raw_arg_text) = raw_arg_opt.filter(|s| !s.is_empty()) else {
            continue;
        };
        if fl.is_error {
            continue;
        }
        let mut st = StringStream::new(&raw_arg_text);
        LexicalAnalyzer::skip_white_space(&mut st, &lex_opts);
        if st.eos() || st.current() == ';' {
            continue;
        }

        if fl.is_event {
            let msg = format!("イベント関数@{} に引数は設定できません", fl.name);
            diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
            fl.mark_error(msg);
            continue;
        }
        if fl.is_system {
            diag.warn(
                format!("システム関数@{} に引数が設定されています", fl.name),
                Some(fl.position.to_position()),
                WarningLevel::Warn,
            );
        }

        let lex_res = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::ALLOW_ASSIGNMENT,
            &lex_opts,
            idents,
            Some((diag, Some(&fl.position.to_position()))),
        );
        let mut wc = match lex_res {
            Ok(w) => w,
            Err(e) => {
                diag.warn(e.to_string(), Some(fl.position.to_position()), WarningLevel::Error);
                fl.mark_error(e.to_string());
                continue;
            }
        };

        // Optional `[subNames]` before `(` or `,`
        if wc.current_word().word_type() == '[' {
            wc.shift_next();
            let sub_res = {
                let mut pctx = ParseContext {
                    config,
                    constant,
                    idents,
                    diag,
                    allow_private_vars: Some(fl.private_vars()),
                    position: Some(fl.position.to_position()),
                };
                parse_arguments(&mut wc, ArgsEndWith::RightBracket, false, &mut pctx)
            };
            match sub_res {
                Ok(subs) => {
                    if subs.is_empty() {
                        let msg = format!("関数@{}の[]内の引数は空にできません", fl.name);
                        diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                        fl.mark_error(msg);
                        continue;
                    }
                    let mut sub_err: Option<String> = None;
                    {
                        let mut eval_ctx = EvalContext {
                            config,
                            replace,
                            constant,
                            vars: VarsRef::ReadWrite(vars),
                            rng: &mut rng,
                            idents,
                            diag,
                            console: &mut console,
                            user_methods: None,
                            current_function_key: Some(fl.key.as_ref()),
                            private_var_defs: Some(fl.private_vars()),
                            game_dir: None,
                            position: Some(fl.position.as_ref()),
                        };
                        for item in subs {
                            let Some(e) = item else {
                                sub_err = Some(format!(
                                    "関数@{}の[]内の引数は省略できません",
                                    fl.name
                                ));
                                break;
                            };
                            match restructure(e, &mut eval_ctx) {
                                Ok(Expr::Int(_)) | Ok(Expr::Str(_)) => {}
                                Ok(_) => {
                                    sub_err = Some(format!(
                                        "関数@{}の[]内の引数は定数のみ指定できます",
                                        fl.name
                                    ));
                                    break;
                                }
                                Err(err) => {
                                    sub_err = Some(err.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(msg) = sub_err {
                        diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                        fl.mark_error(msg);
                        continue;
                    }
                }
                Err(e) => {
                    diag.warn(e.to_string(), Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(e.to_string());
                    continue;
                }
            }
            if wc.eol() {
                continue;
            }
        }

        let opener = wc.current_word().word_type();
        let close_char = match opener {
            '(' => ')',
            ',' => '\0',
            _ => {
                let msg = format!("関数@{}の引数の書式が間違っています", fl.name);
                diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                fl.mark_error(msg);
                continue;
            }
        };
        wc.shift_next();

        let mut params = Vec::new();
        let mut seen_vars: HashSet<String> = HashSet::new();
        let mut max_arg_len: usize = 0;
        let mut max_args_len: usize = 0;
        let mut failed = false;

        loop {
            if close_char != '\0' && wc.current_word().word_type() == close_char {
                wc.shift_next();
                if !wc.eol() {
                    let msg = format!("関数@{}の引数閉じカッコの後に余分な文字があります", fl.name);
                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                }
                break;
            }
            if wc.eol() {
                if close_char != '\0' {
                    let msg = format!("関数@{}の引数に対応する'{close_char}'がありません", fl.name);
                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                }
                break;
            }

            let term_end = if opener == '(' {
                TermEndWith::RIGHT_PAREN_COMMA_ASSIGNMENT
            } else {
                TermEndWith::COMMA_ASSIGNMENT
            };
            let has_explicit_subscript = matches!(
                wc.collection.get(wc.pointer + 1).map(|e| &e.word),
                Some(emuera_core::Word::Symbol(':'))
            );
            let var_expr = {
                let mut pctx = ParseContext {
                    config,
                    constant,
                    idents,
                    diag,
                    allow_private_vars: Some(fl.private_vars()),
                    position: Some(fl.position.to_position()),
                };
                parse_expression(&mut wc, term_end, &mut pctx)
            };
            let var = match var_expr {
                Ok(Some(Expr::Var(mut v))) => {
                    let fold_res: Result<(), EmueraError> = {
                        let mut eval_ctx = EvalContext {
                            config,
                            replace,
                            constant,
                            vars: VarsRef::ReadWrite(vars),
                            rng: &mut rng,
                            idents,
                            diag,
                            console: &mut console,
                            user_methods: None,
                            current_function_key: Some(fl.key.as_ref()),
                            private_var_defs: Some(fl.private_vars()),
                            game_dir: None,
                            position: Some(fl.position.as_ref()),
                        };
                        let mut res = Ok(());
                        for a in v.args.iter_mut() {
                            let taken = std::mem::replace(a, Expr::Null);
                            match restructure(taken, &mut eval_ctx) {
                                Ok(folded) => *a = folded,
                                Err(e) => {
                                    res = Err(e);
                                    break;
                                }
                            }
                        }
                        res
                    };
                    if let Err(e) = fold_res {
                        diag.warn(e.to_string(), Some(fl.position.to_position()), WarningLevel::Error);
                        fl.mark_error(e.to_string());
                        failed = true;
                        break;
                    }
                    v
                }
                Ok(_) => {
                    let msg = format!("関数@{}の引数には代入可能な変数を指定してください", fl.name);
                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                    break;
                }
                Err(e) => {
                    diag.warn(e.to_string(), Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(e.to_string());
                    failed = true;
                    break;
                }
            };

            if var.is_calc || var.is_const {
                let msg = format!("関数@{}の引数には代入可能な変数を指定してください({})", fl.name, var.name());
                diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }
            if !var.is_ref && var.is_no_arg && (var.dimensions > 1 || var.is_chara) {
                let msg = format!("関数@{}の配列引数{}の要素が指定されていません", fl.name, var.name());
                diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }

            if var.is_ref && has_explicit_subscript {
                let msg = format!(
                    "関数@{}の参照型引数{}に添え字は指定できません",
                    fl.name,
                    var.name()
                );
                diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }

            // Formal variable indices must be constant
            if !var.is_ref
                && var
                    .args
                    .iter()
                    .any(|a| !matches!(a, Expr::Int(_)))
            {
                let msg = format!("関数@{}の引数の添え字には定数を指定してください", fl.name);
                diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }

            if config.check_duplicate_identifier {
                warn_erd_identifier_duplicate(var.name(), constant, diag, &fl.position.to_position());
            }

            // Track ARG/ARGS required minimum length (`LabelDictionary.SortLabels`)
            match var.target {
                VarTarget::Local {
                    code: VariableCode::ARG,
                    ..
                } => {
                    if let [Expr::Int(i)] = var.args.as_ref() {
                        if !(0..1_000_000).contains(i) {
                            let msg = format!(
                                "関数@{}のARG添え字({})が許容範囲(0〜999999)外です",
                                fl.name, i
                            );
                            diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                            fl.mark_error(msg);
                            failed = true;
                            break;
                        }
                        max_arg_len = max_arg_len.max(*i as usize + 1);
                    }
                }
                VarTarget::Local {
                    code: VariableCode::ARGS,
                    ..
                } => {
                    if let [Expr::Int(i)] = var.args.as_ref() {
                        if !(0..1_000_000).contains(i) {
                            let msg = format!(
                                "関数@{}のARGS添え字({})が許容範囲(0〜999999)外です",
                                fl.name, i
                            );
                            diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                            fl.mark_error(msg);
                            failed = true;
                            break;
                        }
                        max_args_len = max_args_len.max(*i as usize + 1);
                    }
                }
                _ => {}
            }

            // Duplicate check (`checkSameTerm` Lv1 warning)
            let sig_key = format!("{}::{:?}", var.name(), var.args);
            if !seen_vars.insert(sig_key) {
                diag.warn(
                    format!("関数@{}の引数{}が重複して指定されています", fl.name, var.name()),
                    Some(fl.position.to_position()),
                    WarningLevel::Warn,
                );
            }

            let can_def = matches!(
                var.target,
                VarTarget::Local {
                    code: VariableCode::ARG | VariableCode::ARGS,
                    ..
                } | VarTarget::UserPrivate { .. }
            );

            let mut default_val = None;
            if wc.current_word().word_type() == '=' {
                if !can_def {
                    let msg = format!(
                        "関数@{}の引数の初期値を定義できるのは\"ARG\"、\"ARGS\"またはプライベート変数のみです",
                        fl.name
                    );
                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                    break;
                }
                if var.is_ref {
                    let msg = format!(
                        "関数@{}の参照型引数{}に初期値は定義できません",
                        fl.name, var.name()
                    );
                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                    break;
                }
                wc.shift_next();
                let def_end = if opener == '(' {
                    TermEndWith::RIGHT_PAREN_COMMA
                } else {
                    TermEndWith::COMMA
                };
                let def_expr = {
                    let mut pctx = ParseContext {
                        config,
                        constant,
                        idents,
                        diag,
                        allow_private_vars: Some(fl.private_vars()),
                        position: Some(fl.position.to_position()),
                    };
                    parse_expression(&mut wc, def_end, &mut pctx)
                };
                match def_expr {
                    Ok(Some(e)) => {
                        let folded = {
                            let mut eval_ctx = EvalContext {
                                config,
                                replace,
                                constant,
                                vars: VarsRef::ReadWrite(vars),
                                rng: &mut rng,
                                idents,
                                diag,
                                console: &mut console,
                                user_methods: None,
                                current_function_key: Some(fl.key.as_ref()),
                                private_var_defs: Some(fl.private_vars()),
                                game_dir: None,
                                position: Some(fl.position.as_ref()),
                            };
                            restructure(e, &mut eval_ctx)
                        };
                        match folded {
                            Ok(Expr::Int(i)) => {
                                if var.value_type != ValueType::Int {
                                    let msg = format!(
                                        "関数@{}の引数{}の型と初期値の型が一致していません",
                                        fl.name, var.name()
                                    );
                                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                                    fl.mark_error(msg);
                                    failed = true;
                                    break;
                                }
                                default_val = Some(Value::Int(i));
                            }
                            Ok(Expr::Str(s)) => {
                                if var.value_type != ValueType::Str {
                                    let msg = format!(
                                        "関数@{}の引数{}の型と初期値の型が一致していません",
                                        fl.name, var.name()
                                    );
                                    diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                                    fl.mark_error(msg);
                                    failed = true;
                                    break;
                                }
                                default_val = Some(Value::Str(s.into_string()));
                            }
                            Ok(_) => {
                                let msg = format!(
                                    "関数@{}の引数の初期値には定数のみを指定できます",
                                    fl.name
                                );
                                diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                                fl.mark_error(msg);
                                failed = true;
                                break;
                            }
                            Err(err) => {
                                diag.warn(err.to_string(), Some(fl.position.to_position()), WarningLevel::Error);
                                fl.mark_error(err.to_string());
                                failed = true;
                                break;
                            }
                        }
                    }
                    Ok(None) => {
                        let msg = format!(
                            "関数@{}の引数{}の'='の後に初期値がありません",
                            fl.name, var.name()
                        );
                        diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
                        fl.mark_error(msg);
                        failed = true;
                        break;
                    }
                    Err(err) => {
                        diag.warn(err.to_string(), Some(fl.position.to_position()), WarningLevel::Error);
                        fl.mark_error(err.to_string());
                        failed = true;
                        break;
                    }
                }
            } else if can_def && !var.is_ref {
                // Emuera 1.824 (`ErbLoader.cs:578-587`): ARG / ARGS / private #DIM formal params
                // receive implicit default `0` or `""` even without explicit `= ...`.
                default_val = Some(match var.value_type {
                    ValueType::Int => Value::Int(0),
                    ValueType::Str => Value::Str(String::new()),
                });
            }

            let is_ref = var.is_ref;
            let ref_dims = var.dimensions;
            let ref_is_chara = var.is_chara;
            params.push(FunctionParam {
                var: *var,
                default_val,
                is_ref,
                ref_dims,
                ref_is_chara,
            });

            if wc.current_word().word_type() == ',' {
                wc.shift_next();
                continue;
            }
            if close_char != '\0' && wc.current_word().word_type() == close_char {
                continue;
            }
            if close_char == '\0' && wc.eol() {
                break;
            }
            let msg = format!("関数@{}の引数リストの区切りが不正です", fl.name);
            diag.warn(&msg, Some(fl.position.to_position()), WarningLevel::Error);
            fl.mark_error(msg);
            failed = true;
            break;
        }

        if !failed {
            fl.params = params.into_boxed_slice();
            if max_arg_len > 0 {
                let def_arg = constant.variable_int_array_length[VariableCode::ARG.slot_index()];
                if max_arg_len > def_arg {
                    fl.set_arg_length(Some(max_arg_len));
                }
            }
            if max_args_len > 0 {
                let def_args = constant.variable_str_array_length[VariableCode::ARGS.slot_index()];
                if max_args_len > def_args {
                    fl.set_args_length(Some(max_args_len));
                }
            }
        }
    }
}

pub(super) fn resize_function_locals(program: &Program, vars: &mut VariableData) {
    for fl in &program.labels {
        if fl.is_error {
            continue;
        }
        if let Some(len) = fl.local_length() {
            vars.local_ints
                .insert_linked(VariableCode::LOCAL, fl.key.as_ref(), fl.local_slot, vec![0; len]);
        }
        if let Some(len) = fl.locals_length() {
            vars.local_strs
                .insert_linked(VariableCode::LOCALS, fl.key.as_ref(), fl.local_slot, vec![None; len]);
        }
        if let Some(len) = fl.arg_length() {
            vars.local_ints
                .insert_linked(VariableCode::ARG, fl.key.as_ref(), fl.local_slot, vec![0; len]);
        }
        if let Some(len) = fl.args_length() {
            vars.local_strs
                .insert_linked(VariableCode::ARGS, fl.key.as_ref(), fl.local_slot, vec![None; len]);
        }
    }
}
