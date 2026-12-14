use std::{fmt::Write, path::Path};

use emuera_core::{Config, ConfigCode, EmueraError, PositionRef};
use emuera_script::{
    FunctionCode, ParseContext, ParsedLine, build_instruction_arg, eval_expr, parse_expression_str,
    parse_line,
};

use crate::{
    exec_ops::{exec_non_flow_instruction, position},
    process::Process,
};

impl Process {
    pub fn eval_debug_expr(&mut self, expr_str: &str) -> Result<String, EmueraError> {
        let saved_state = self.state.clone();
        let mut env = self.exec_env();
        let pos = position(&env);
        let res = env.with_eval_ctx(pos, |ctx| {
            let expr = parse_expression_str(expr_str, &mut ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: ctx.private_var_defs,
                position: ctx.position.map(PositionRef::to_owned),
            })?;
            Ok(eval_expr(&expr, ctx)?.to_string())
        });
        if res.is_ok() {
            self.state.restore_debug_control(saved_state);
        } else {
            self.state = saved_state;
        }
        res
    }

    pub fn run_debug_command(
        &mut self,
        cmd: &str,
        output_debug_console: bool,
    ) -> Result<Option<String>, EmueraError> {
        let saved_state = self.state.clone();
        let res = self.run_debug_command_inner(cmd, output_debug_console);
        if res.is_ok() {
            self.state.restore_debug_control(saved_state);
        } else {
            self.state = saved_state;
        }
        res
    }

    fn run_debug_command_inner(
        &mut self,
        cmd: &str,
        output_debug_console: bool,
    ) -> Result<Option<String>, EmueraError> {
        let cmd = cmd.trim_start();
        let parsed = if cmd.starts_with(['@', '"', '\\']) {
            ParsedLine::Null
        } else {
            parse_line(cmd, &self.game.config, &self.game.idents, &mut self.game.diag, None, true)
        };
        match parsed {
            ParsedLine::Instruction { code, raw_arg } => {
                use FunctionCode as C;
                let name = code.canonical_name();
                let waits = code.is_wait_input() || (name.starts_with("PRINT") && name.ends_with('W'));
                if code.is_flow_control()
                    || waits
                    || code.is_partial()
                    || !code.is_method_safe()
                    || matches!(code, C::PUTFORM | C::UPCHECK | C::CUPCHECK | C::SAVEDATA)
                {
                    return Err(EmueraError::code(format!(
                        "{name}命令は使用できません"
                    )));
                }
                let mut env = self.exec_env();
                env.debug_mode = true;
                let pos = position(&env);
                let arg = env.with_eval_ctx(pos, |ctx| {
                    build_instruction_arg(code, &raw_arg, ctx, true)
                });
                let arg = match arg {
                    Ok(arg) => arg,
                    // The line parser also uses Set for expressions it cannot classify.
                    Err(err) if code == C::Set => {
                        return self.print_debug_expression(cmd, output_debug_console).or(Err(err));
                    }
                    Err(err) => return Err(err),
                };
                exec_non_flow_instruction(&mut env, code, &arg)?;
                if code == C::Set && !output_debug_console {
                    self.console.print_single_line(cmd);
                }
                Ok(None)
            }
            ParsedLine::Null | ParsedLine::Invalid { .. } => {
                self.print_debug_expression(cmd, output_debug_console)
            }
            _ => Err(EmueraError::code("デバッグコマンドで使用できるのは代入文か命令文だけです")),
        }
    }

    fn print_debug_expression(
        &mut self,
        cmd: &str,
        output_debug_console: bool,
    ) -> Result<Option<String>, EmueraError> {
        let text = self.eval_debug_expr(cmd)?;
        if output_debug_console {
            self.console.debug_print(&text);
            self.console.debug_new_line();
        } else {
            self.console.print(&text);
            self.console.new_line();
        }
        Ok(Some(text))
    }

    pub fn debug_trace_text(&self) -> String {
        let mut result = String::from("*実行中の行\n");
        if let Some(line) = self.state.current_line()
            && let Some(label) = self.game.program.labels.get(line.label.0)
            && let Some(instruction) = label.lines().get(line.index)
        {
            let _ = writeln!(
                result,
                "ファイル名:{}\n行番号:{} 関数名:{}\n",
                label.position.filename(), instruction.line_no, label.name
            );
        } else {
            result.push_str("ファイル名:なし\n行番号:なし 関数名:なし\n\n");
        }
        result.push_str("*スタックトレース\n");
        for frame in self.state.frames().iter().rev() {
            let label = self.game.program.get_label(frame.current_label);
            let kind = if frame.is_jump { "JUMP" } else { "CALL" };
            let _ = writeln!(result, "{kind} :@{}:{}行目", label.name, label.position);
        }
        result
    }

    pub fn output_log(&self, path: &Path, hide_info: bool) -> Result<bool, EmueraError> {
        self.console.output_log(path, hide_info, &self.game.config)
    }

    pub fn apply_config_live(&mut self, mut new_config: Config) {
        let old = &self.game.config;
        new_config.fixed_items.clone_from(&old.fixed_items);
        preserve_fixed_fields(&mut new_config, old);
        new_config.recompute_derived(self.game.diag.analysis_mode, None);
        preserve_fixed_fields(&mut new_config, old);
        self.game.config = new_config;
        self.console.configure(&self.game.config, &self.game.replace);
    }
}

fn preserve_fixed_fields(new: &mut Config, old: &Config) {
    macro_rules! copy_fixed {
        ($($code:ident => $field:ident),* $(,)?) => {
            for code in &old.fixed_items {
                match code {
                    $(ConfigCode::$code => new.$field.clone_from(&old.$field),)*
                    _ => {}
                }
            }
        };
    }
    copy_fixed! {
        IgnoreCase => ignore_case,
        ForbidUpdateCheck => forbid_update_check,
        UseERD => use_erd,
        VarsizeDimConfig => varsize_dim_config,
        CheckDuplicateIdentifier => check_duplicate_identifier,
        ReplaceContinuationBR => replace_continuation_br,
        ValidExtension => valid_extension,
        ZipSaveData => zip_save_data,
        UseRenameFile => use_rename_file,
        UseReplaceFile => use_replace_file,
        UseMouse => use_mouse,
        UseMenu => use_menu,
        UseDebugCommand => use_debug_command,
        AllowMultipleInstances => allow_multiple_instances,
        AutoSave => auto_save,
        UseKeyMacro => use_key_macro,
        SizableWindow => sizable_window,
        TextDrawingMode => text_drawing_mode,
        WindowX => window_x,
        WindowY => window_y,
        WindowPosX => window_pos_x,
        WindowPosY => window_pos_y,
        SetWindowPos => set_window_pos,
        WindowMaximixed => window_maximized,
        MaxLog => max_log,
        PrintCPerLine => print_c_per_line,
        PrintCLength => print_c_length,
        FontName => font_name,
        FontSize => font_size,
        LineHeight => line_height,
        ForeColor => fore_color,
        BackColor => back_color,
        FocusColor => focus_color,
        LogColor => log_color,
        FPS => fps,
        SkipFrame => skip_frame,
        ScrollHeight => scroll_height,
        InfiniteLoopAlertTime => infinite_loop_alert_time,
        DisplayWarningLevel => display_warning_level,
        DisplayReport => display_report,
        ReduceArgumentOnLoad => reduce_argument_on_load,
        IgnoreUncalledFunction => ignore_uncalled_function,
        FunctionNotFoundWarning => function_not_found_warning,
        FunctionNotCalledWarning => function_not_called_warning,
        ChangeMasterNameIfDebug => change_master_name_if_debug,
        ButtonWrap => button_wrap,
        SearchSubdirectory => search_subdirectory,
        SortWithFilename => sort_with_filename,
        LastKey => last_key,
        SaveDataNos => save_data_nos,
        WarnBackCompatibility => warn_back_compatibility,
        AllowFunctionOverloading => allow_function_overloading,
        WarnFunctionOverloading => warn_function_overloading,
        TextEditor => text_editor,
        EditorType => editor_type,
        EditorArgument => editor_argument,
        WarnNormalFunctionOverloading => warn_normal_function_overloading,
        CompatiErrorLine => compati_error_line,
        CompatiCALLNAME => compati_callname,
        UseSaveFolder => use_save_folder,
        CompatiRAND => compati_rand,
        CompatiFunctionNoignoreCase => compati_function_noignore_case,
        SystemAllowFullSpace => system_allow_full_space,
        SystemSaveInUTF8 => system_save_in_utf8,
        CompatiLinefeedAs1739 => compati_linefeed_as_1739,
        UseLanguage => use_language,
        AllowLongInputByMouse => allow_long_input_by_mouse,
        CompatiCallEvent => compati_call_event,
        CompatiSPChara => compati_sp_chara,
        SystemSaveInBinary => system_save_in_binary,
        CompatiFuncArgOptional => compati_func_arg_optional,
        CompatiFuncArgAutoConvert => compati_func_arg_auto_convert,
        SystemIgnoreTripleSymbol => system_ignore_triple_symbol,
        TimesNotRigorousCalculation => times_not_rigorous_calculation,
        SystemNoTarget => system_no_target,
        SystemIgnoreStringSet => system_ignore_string_set,
    }
}
