//! Non-flow instruction execution.

use crate::chara_ops::{self, Operand};
use crate::console::InputType;
use crate::{AsyncLlmKind, AsyncLlmRequest, AsyncLlmStatus, CompactJsonSchema};
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use crate::process::{ExecEnv, StepResult};
use crate::state::PendingScriptInput;
use emuera_core::{EmueraError, OperatorCode, PositionRef, Sfmt19937};
use emuera_data::{CharacterPrintKind, CsvNameTable, VariableCode};
use emuera_script::{
    eval_expr, eval_int, eval_str_form, Expr, FunctionCode, InstructionArg, PrintKind, PrintVItem, Program, Value,
};

/// Position of the line being executed, borrowed from the program (not from `env`), so it can
/// be held while `env` is used mutably.
pub(crate) fn position<'p>(env: &ExecEnv<'p>) -> Option<PositionRef<'p>> {
    let line = env.state.current_line()?;
    let program: &'p Program = env.program;
    let fl = program.labels.get(line.label.0)?;
    let l = fl.lines().get(line.index)?;
    Some(PositionRef::new(fl.position.filename(), l.line_no))
}

fn display(value: Value) -> String {
    match value {
        Value::Int(n) => n.to_string(),
        Value::Str(s) => s,
    }
}

fn text_at<'p>(
    env: &mut ExecEnv<'p>,
    arg: &InstructionArg,
    pos: Option<PositionRef<'p>>,
) -> Result<String, EmueraError> {
    use InstructionArg::*;
    env.with_eval_ctx(pos, |ctx| match arg {
        RawStr(s) => Ok(s.to_string()),
        StrForm(form) => eval_str_form(form, ctx),
        Str(expr) | Int(expr) => Ok(display(eval_expr(expr, ctx)?)),
        PrintImg(pi) if !pi.srcs.is_empty() => Ok(display(eval_expr(&pi.srcs[0], ctx)?)),
        OptStr(Some(expr)) => Ok(display(eval_expr(expr, ctx)?)),
        OptStr(None) | Void => Ok(String::new()),
        PrintV(items) => {
            let mut result = String::new();
            for item in items {
                match item {
                    PrintVItem::RawStr(s) => result.push_str(s),
                    PrintVItem::Expr(expr) => result.push_str(&display(eval_expr(expr, ctx)?)),
                }
            }
            Ok(result)
        }
        _ => Err(EmueraError::code("Expected a text argument")),
    })
}

pub(crate) fn ints(env: &mut ExecEnv<'_>, arg: &InstructionArg) -> Result<Vec<i64>, EmueraError> {
    let pos = position(env);
    ints_at(env, arg, pos)
}

fn ints_at<'p>(
    env: &mut ExecEnv<'p>,
    arg: &InstructionArg,
    pos: Option<PositionRef<'p>>,
) -> Result<Vec<i64>, EmueraError> {
    use InstructionArg::*;
    env.with_eval_ctx(pos, |ctx| match arg {
        Int(expr) | OptInt(Some(expr)) => Ok(vec![eval_int(expr, ctx)?]),
        IntVec(exprs) => exprs.iter().map(|e| eval_int(e, ctx)).collect(),
        Void | OptInt(None) => Ok(Vec::new()),
        _ => Err(EmueraError::code("Expected integer arguments")),
    })
}

pub(crate) fn exec_non_flow_instruction(
    env: &mut ExecEnv<'_>,
    code: FunctionCode,
    arg: &InstructionArg,
) -> Result<StepResult, EmueraError> {
    let pos = position(env);
    exec_non_flow_instruction_at(env, code, arg, pos)
}

pub(crate) fn exec_non_flow_instruction_at<'p>(
    env: &mut ExecEnv<'p>,
    code: FunctionCode,
    arg: &InstructionArg,
    pos: Option<PositionRef<'p>>,
) -> Result<StepResult, EmueraError> {
    use FunctionCode::*;
    match code {
        LLM_CHAT | LLM_STREAM | LLM_JSON | LLM_CANCEL | LLM_MEM_ADD | LLM_MEM_DELETE | LLM_MEM_CLEAR | LLM_MEM_SEARCH | LLM_HISTORY_ADD | LLM_HISTORY_CLEAR | LLM_HISTORY_POP | LLM_IMAGE => {
            return exec_llm(env, code, arg, pos);
        }
        PRINT | PRINTL | PRINTW | PRINTV | PRINTVL | PRINTVW | PRINTS | PRINTSL | PRINTSW
        | PRINTFORM | PRINTFORML | PRINTFORMW | PRINTFORMS | PRINTFORMSL | PRINTFORMSW
        | PRINTK | PRINTKL | PRINTKW | PRINTVK | PRINTVKL | PRINTVKW | PRINTSK | PRINTSKL
        | PRINTSKW | PRINTFORMK | PRINTFORMKL | PRINTFORMKW | PRINTFORMSK | PRINTFORMSKL
        | PRINTFORMSKW | PRINTD | PRINTDL | PRINTDW | PRINTVD | PRINTVDL | PRINTVDW
        | PRINTSD | PRINTSDL | PRINTSDW | PRINTFORMD | PRINTFORMDL | PRINTFORMDW
        | PRINTFORMSD | PRINTFORMSDL | PRINTFORMSDW | PRINTSINGLE | PRINTSINGLEV
        | PRINTSINGLES | PRINTSINGLEFORM | PRINTSINGLEFORMS | PRINTSINGLEK | PRINTSINGLEVK
        | PRINTSINGLESK | PRINTSINGLEFORMK | PRINTSINGLEFORMSK | PRINTSINGLED | PRINTSINGLEVD
        | PRINTSINGLESD | PRINTSINGLEFORMD | PRINTSINGLEFORMSD | PRINTC | PRINTLC
        | PRINTFORMC | PRINTFORMLC | PRINTCK | PRINTLCK | PRINTFORMCK | PRINTFORMLCK
        | PRINTCD | PRINTLCD | PRINTFORMCD | PRINTFORMLCD | PRINTPLAIN | PRINTPLAINFORM => {
            if env.state.skip_print() {
                return Ok(StepResult::Continue);
            }
            let props = code.print_props().expect("PRINT code has print_props");
            let s = print_text(env, arg, props.dynamic_form, pos)?;
            env.console.emit_set_use_user_style(true);
            let s = if props.kana {
                convert_kana(s, env.state.force_kana)
            } else {
                s
            };
            env.console.emit_set_use_set_color_style(!props.default_color);
            match props.kind {
                PrintKind::Plain => env.console.emit_print_plain(&s),
                PrintKind::Single => env.console.emit_print_single_line(&s),
                PrintKind::ColumnRight => env.console.emit_print_c(&s, true, env.config),
                PrintKind::ColumnLeft => env.console.emit_print_c(&s, false, env.config),
                PrintKind::Normal => env.console.emit_print(&s),
            }
            env.console.emit_set_use_user_style(true);
            env.console.emit_set_use_set_color_style(true);
            if props.newline {
                env.console.emit_new_line();
            }
            if props.wait {
                let req = env.new_request(InputType::EnterKey);
                return env.request_script_input(req, PendingScriptInput::Wait);
            }
        }
        PRINTN | PRINTVN | PRINTSN | PRINTFORMN | PRINTFORMSN => {
            if env.state.skip_print() {
                return Ok(StepResult::Continue);
            }
            let value = print_text(env, arg, code == PRINTFORMSN, pos)?;
            env.console.emit_set_use_user_style(true);
            env.console.emit_set_use_set_color_style(true);
            env.console.emit_print(&value);
            let mut req = env.new_request(InputType::EnterKey);
            req.flush_before_wait = false;
            return env.request_script_input(req, PendingScriptInput::Wait);
        }
        SKIPLOG => {
            let skip = ints_at(env, arg, pos)?.first().copied().unwrap_or(0) != 0;
            env.console.emit_set_messkip(skip);
        }
        HTML_PRINT_ISLAND_CLEAR => {
            let layer = ints_at(env, arg, pos)?.first().copied();
            env.console.emit_clear_html_island(layer);
        }
        TOOLTIP_SETFONT => {
            let name = text_at(env, arg, pos)?;
            env.console.emit_set_tooltip_font(&name);
        }
        TOOLTIP_SETFONTSIZE => {
            let size = ints_at(env, arg, pos)?.first().copied().unwrap_or(0);
            let size = i32::try_from(size).ok().filter(|size| *size > 0)
                .ok_or_else(|| EmueraError::code("TOOLTIP_SETFONTSIZE requires a positive i32"))?;
            env.console.emit_set_tooltip_font_size(size);
        }
        TOOLTIP_CUSTOM | TOOLTIP_FORMAT | TOOLTIP_IMG => {
            let value = ints_at(env, arg, pos)?.first().copied().unwrap_or(0);
            match code {
                TOOLTIP_CUSTOM => env.console.emit_set_tooltip_custom(value != 0),
                TOOLTIP_FORMAT => env.console.emit_set_tooltip_format(value.clamp(0, 2) as i32),
                _ => env.console.emit_set_tooltip_img(value != 0),
            }
        }
        SETBGIMAGE | REMOVEBGIMAGE => {
            let InstructionArg::BgImage(bg) = arg else {
                return Err(EmueraError::exe("Missing background image arguments"));
            };
            let name = env.with_eval_ctx(pos, |ctx| emuera_script::eval_str(&bg.sprite, ctx))?;
            if code == REMOVEBGIMAGE {
                env.console.emit_remove_bg_image(&name);
            } else {
                let (depth, opacity) = env.with_eval_ctx(pos, |ctx| {
                    let depth = bg.depth.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?.unwrap_or(0);
                    let opacity = bg.opacity.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?.unwrap_or(255);
                    Ok::<_, EmueraError>((depth, opacity))
                })?;
                if !name.is_empty() && env.contents.sprite_base_size(&name).is_some() {
                    env.console.emit_add_bg_image(&name, depth, opacity.clamp(0, 255) as f32 / 255.0);
                }
            }
        }
        CLEARBGIMAGE => env.console.emit_clear_bg_image(),
        PRINTBUTTON | PRINTBUTTONC | PRINTBUTTONLC | HTML_PRINT | HTML_PRINT_ISLAND | PRINT_IMG | PRINT_RECT
        | PRINT_SPACE | DRAWLINE | DRAWLINEFORM | CUSTOMDRAWLINE | BAR | BARL | PRINT_ABL | PRINT_TALENT
        | PRINT_MARK | PRINT_EXP | PRINT_PALAM | PRINT_ITEM | PRINT_SHOPITEM | REUSELASTLINE => {
            if !env.state.skip_print() {
                print_extra(env, code, arg, pos)?;
            }
        }
        Null => {}
        Method => {
            if let InstructionArg::MethodExpr(expr) = arg {
                // C# METHOD_Instruction: an expression method called as a statement
                // stores its return value in RESULT (Int) or RESULTS (Str).
                match env.with_eval_ctx(pos, |ctx| eval_expr(expr, ctx))? {
                    Value::Int(v) => env.vars.set_result(v),
                    Value::Str(s) => env.vars.set_results(s),
                }
            }
        }
        DT_COLUMN_OPTIONS => {
            use emuera_data::em_ext::datatable::DtCell;
            use emuera_script::instruction::DtColumnOption;
            let InstructionArg::DtColumnOptions(dt_opts) = arg else {
                return Err(EmueraError::exe("Missing DT_COLUMN_OPTIONS arguments"));
            };
            env.with_eval_ctx(pos, |ctx| {
                let name = emuera_script::eval_str(&dt_opts.dt, ctx)?;
                let column = emuera_script::eval_str(&dt_opts.column, ctx)?;
                let has_column = ctx.vars.em_ext.data_tables.get(&name)
                    .is_some_and(|table| table.column_type_int(&column).is_some());
                if !has_column {
                    ctx.vars.as_mut()?.set_result(0);
                    return Ok(());
                }
                if column.eq_ignore_ascii_case("id") {
                    return Err(EmueraError::code("DTCanNotEditIdColumn"));
                }
                for (option, expr) in &dt_opts.options {
                    match option {
                        DtColumnOption::Default => {
                            let value = match eval_expr(expr, ctx)? {
                                Value::Int(n) => DtCell::Int(n),
                                Value::Str(s) => DtCell::Str(s),
                            };
                            let vars = ctx.vars.as_mut()?;
                            let Some(table) = vars.em_ext.data_tables.get_mut(&name) else {
                                vars.set_result(0);
                                return Ok(());
                            };
                            table.set_column_default(&column, value)
                                .map_err(|err| EmueraError::code(err.to_string()))?;
                        }
                    }
                }
                ctx.vars.as_mut()?.set_result(1);
                Ok(())
            })?;
        }
        Set | TIMES | SWAP | SETBIT | CLEARBIT | INVERTBIT | POWER => mutate(env, code, arg, pos)?,
        VARSET | CVARSET | ARRAYSHIFT | ARRAYREMOVE | ARRAYSORT | ARRAYSORTLOCALE | MATCHALL | ARRAYCOPY | SPLIT
        | HTML_TAGSPLIT | ADDCHARA | ADDSPCHARA | ADDDEFCHARA | ADDVOIDCHARA | DELCHARA
        | DELALLCHARA | PICKUPCHARA | SWAPCHARA | COPYCHARA | ADDCOPYCHARA | SORTCHARA
        | UPCHECK | CUPCHECK | RESET_STAIN => {
            return chara_ops::exec_chara_or_array_instruction(env, code, arg);
        }
        FORCEKANA => {
            let mode = ints_at(env, arg, pos)?
                .first()
                .copied()
                .ok_or_else(|| EmueraError::code("FORCEKANAの引数が不足しています"))?;
            if !(0..=3).contains(&mode) {
                return Err(EmueraError::code("命令FORCEKANAの引数が指定可能な範囲(0～3)を超えています"));
            }
            env.state.force_kana = mode;
        }
        CLEARLINE => {
            let count = ints_at(env, arg, pos)?.first().copied().unwrap_or(1).max(0);
            env.console.emit_clear_lines(count as usize);
        }
        CLEARTEXTBOX => env.console.emit_clear_text_box(),
        SETCOLOR | SETBGCOLOR | SETCOLORBYNAME | SETBGCOLORBYNAME => {
            let color = match arg {
                InstructionArg::Color { args } => {
                    let values = env.with_eval_ctx(pos, |ctx| {
                        args.iter().map(|e| eval_int(e, ctx)).collect::<Result<Vec<_>, _>>()
                    })?;
                    // C# ScriptProc SETCOLOR/SETBGCOLOR: the packed form is masked, the
                    // component form is range-checked (both instructions say "SETCOLOR").
                    match values.as_slice() {
                        [packed] => *packed & 0xFF_FFFF,
                        [r, g, b] => {
                            if *r < 0 || *g < 0 || *b < 0 {
                                return Err(EmueraError::code("SETCOLORの引数に0未満の値が指定されました"));
                            }
                            if *r > 255 || *g > 255 || *b > 255 {
                                return Err(EmueraError::code("SETCOLORの引数に255を超える値が指定されました"));
                            }
                            (r << 16) | (g << 8) | b
                        }
                        _ => return Err(EmueraError::code("Invalid RGB color")),
                    }
                }
                InstructionArg::ColorByName(name) => {
                    if name.eq_ignore_ascii_case("transparent") {
                        return Err(EmueraError::code("無色透明(Transparent)は色として指定できません"));
                    }
                    let expr = emuera_script::Expr::BuiltinCall {
                        id: emuera_script::BuiltinMethodId::ColorFromName,
                        args: Box::new([Some(emuera_script::Expr::Str(name.clone()))]),
                        return_type: emuera_script::ValueType::Int,
                    };
                    let color = env.with_eval_ctx(pos, |ctx| eval_int(&expr, ctx))?;
                    // C# ArgumentBuilder (built when the line first runs): Color.FromName with
                    // alpha 0 is an unknown name.
                    if color < 0 {
                        return Err(EmueraError::code(format!("指定された色名\"{name}\"は無効な色名です")));
                    }
                    color
                }
                _ => return Err(EmueraError::code("Expected a color")),
            };
            if matches!(code, SETCOLOR | SETCOLORBYNAME) {
                env.console.emit_set_color(color);
            } else {
                env.console.emit_set_bg_color(color);
            }
        }
        RESETCOLOR => env.console.emit_reset_color(),
        RESETBGCOLOR => env.console.emit_reset_bg_color(),
        FONTBOLD => {
            let style = env.console.font_style() | 1;
            env.console.emit_set_font_style(style);
        }
        FONTITALIC => {
            let style = env.console.font_style() | 2;
            env.console.emit_set_font_style(style);
        }
        FONTREGULAR => env.console.emit_set_font_style(0),
        FONTSTYLE => {
            let style = ints_at(env, arg, pos)?.first().copied().unwrap_or(0) & 0xf;
            env.console.emit_set_font_style(style);
        }
        SETFONT => {
            let name = text_at(env, arg, pos)?;
            env.console.emit_set_font((!name.is_empty()).then_some(name.as_str()));
        }
        ALIGNMENT => {
            if let InstructionArg::Alignment(align) = arg {
                env.console.emit_set_alignment(*align);
            }
        }
        REDRAW => {
            let redraw = ints_at(env, arg, pos)?.first().copied().unwrap_or(1);
            env.console.emit_set_redraw(redraw & 1 != 0);
        }
        TOOLTIP_SETCOLOR => {
            if let InstructionArg::TooltipColor(tc) = arg {
                let (fg, bg) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((eval_int(&tc.fg, ctx)?, eval_int(&tc.bg, ctx)?)))?;
                if !(0..=0xFFFFFF).contains(&fg) {
                    return Err(EmueraError::code("第１引数が色を表す整数の範囲外です"));
                }
                if !(0..=0xFFFFFF).contains(&bg) {
                    return Err(EmueraError::code("第２引数が色を表す整数の範囲外です"));
                }
                env.console.emit_set_tooltip_color(fg, bg);
            }
        }
        TOOLTIP_SETDELAY | TOOLTIP_SETDURATION => {
            let raw = ints_at(env, arg, pos)?
                .first()
                .copied()
                .ok_or_else(|| EmueraError::code("TOOLTIP設定の引数が不足しています"))?;
            if !(0..=i64::from(i32::MAX)).contains(&raw) {
                return Err(EmueraError::code("引数の値が適切な範囲外です"));
            }
            let ms = raw as i32;
            if code == TOOLTIP_SETDELAY {
                env.console.emit_set_tooltip_delay(ms);
            } else {
                env.console.emit_set_tooltip_duration(ms.min(i32::from(i16::MAX)));
            }
        }
        DEBUGPRINT | DEBUGPRINTL | DEBUGPRINTFORM | DEBUGPRINTFORML | DEBUGCLEAR | ASSERT => {
            if env.debug_mode {
                match code {
                    DEBUGCLEAR => env.console.emit_debug_clear(),
                    ASSERT => {
                        let cond = ints_at(env, arg, pos)?
                            .first()
                            .copied()
                            .ok_or_else(|| EmueraError::code("ASSERTの引数が不足しています"))?;
                        if cond == 0 {
                            return Err(EmueraError::code("ASSERT文の引数が0です"));
                        }
                    }
                    _ => {
                        let s = text_at(env, arg, pos)?;
                        env.console.emit_debug_print(&s);
                        if matches!(code, DEBUGPRINTL | DEBUGPRINTFORML) {
                            env.console.emit_debug_new_line();
                        }
                    }
                }
            }
        }
        PUTFORM => {
            let s = text_at(env, arg, pos)?;
            let mut saved = env.vars.savedata_text().to_owned();
            saved.push_str(&s);
            env.vars.set_savedata_text(saved);
        }
        OUTPUTLOG => {
            let (file, hide_info) = match arg {
                InstructionArg::StrOptInt(soi) => (soi.text.as_ref(), soi.int.as_ref()),
                _ => (None, None),
            };
            let (name, hide_info) = env.with_eval_ctx(pos, |ctx| -> Result<_, EmueraError> {
                let name = file.map(|e| emuera_script::eval_str(e, ctx)).transpose()?.unwrap_or_default();
                let hide = hide_info.map(|e| eval_int(e, ctx)).transpose()?.unwrap_or(0) != 0;
                Ok((name, hide))
            })?;
            // EM+EE: the file name (and sub-folders) may be given; parent folders (`..`) are refused.
            let rel = std::path::Path::new(&name);
            if rel.is_absolute()
                || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
            {
                return Err(EmueraError::code(format!("OUTPUTLOG: 不正なファイル名です: {name}")));
            }
            let path = if name.is_empty() { env.save_base_dir().join("emuera.log") } else { env.save_base_dir().join(rel) };
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if env.console.emit_output_log(&path, hide_info, env.config)? {
                // C# EmueraConsole.OutputLog: PrintSystemLine after a successful write.
                let shown = if name.is_empty() { "emuera.log" } else { name.as_str() };
                env.console.emit_set_use_user_style(false);
                env.console.emit_print_single_line(&format!("※※※ログファイルを{shown}に出力しました※※※"));
            }
        }
        RANDOMIZE => {
            let seed = ints_at(env, arg, pos)?.first().copied().unwrap_or(0);
            *env.rng = Sfmt19937::from_seed(seed);
        }
        DUMPRAND => {
            let state = env.rng.get_rand();
            let dst = env.vars.int_1d_mut(VariableCode::RANDDATA);
            let len = dst.len().min(state.len());
            dst[..len].copy_from_slice(&state[..len]);
        }
        INITRAND => env.rng.set_rand(env.vars.int_1d(VariableCode::RANDDATA))?,
        GETTIME => {
            let now = chrono::Local::now();
            let result = now.format("%Y%m%d%H%M%S%3f").to_string().parse().map_err(|_| EmueraError::code("Date out of range"))?;
            env.vars.set_result(result);
            env.vars.set_results(now.format("%Y/%m/%d %H:%M:%S").to_string());
        }
        STRLEN | STRLENFORM | STRLENU | STRLENFORMU => {
            let s = text_at(env, arg, pos)?;
            let length = if matches!(code, STRLENU | STRLENFORMU) {
                s.encode_utf16().count()
            } else {
                emuera_core::strlen_lang(&s, env.config.use_language)
            };
            env.vars.set_result(length as i64);
        }
        PRINTCPERLINE | SAVENOS => {
            let val = if code == PRINTCPERLINE {
                i64::from(env.config.print_c_per_line)
            } else {
                i64::from(env.config.save_data_nos)
            };
            if let InstructionArg::OptionalVar(Some(var)) = arg {
                Operand::resolve(env, var)?.write(env, Value::Int(val))?;
            } else {
                env.vars.set_result(val);
            }
        }
        ENCODETOUNI => {
            let s = text_at(env, arg, pos)?;
            // C# checks the UTF-16 length against RESULT's size minus the length slot.
            let utf16_len = s.encode_utf16().count();
            let max = env.vars.int_1d(VariableCode::RESULT).len().saturating_sub(1);
            if utf16_len > max {
                return Err(EmueraError::code(format!(
                    "ENCODETOUNIの引数が長すぎます（現在{utf16_len}文字。最大{max}文字まで）"
                )));
            }
            let mut values = vec![0];
            values.extend(s.chars().map(|c| i64::from(u32::from(c))));
            values[0] = values.len() as i64 - 1;
            env.vars.set_result_x(&values);
        }
        VARSIZE => {
            let name = text_at(env, arg, pos)?;
            let var = chara_ops::named_var(env, &name)?;
            let sizes = Operand::resolve(env, &var)?.lengths(env)?;
            let mut values = Vec::with_capacity(3);
            for &size in sizes.iter() {
                values.push(size as i64);
            }
            env.vars.set_result_x(&values);
        }
        SAVEVAR | LOADVAR => {
            return Err(EmueraError::NotImpl {
                message: format!("{} is unavailable in Emuera 1824+v24", code.canonical_name()),
                position: pos.map(PositionRef::to_owned),
            });
        }
        CALL | CALLFORM | CALLF | CALLFORMF | CALLEVENT | TRYCALL | TRYCALLFORM
        | TRYCCALL | TRYCCALLFORM | TRYCALLLIST | JUMP | JUMPFORM | TRYJUMP | TRYJUMPFORM
        | TRYCJUMP | TRYCJUMPFORM | TRYJUMPLIST | GOTO | GOTOFORM | TRYGOTO | TRYGOTOFORM
        | TRYCGOTO | TRYCGOTOFORM | TRYGOTOLIST | RETURN | RETURNF | RETURNFORM | RESTART
        | IF | ELSE | ELSEIF | ENDIF | SIF | SELECTCASE | CASE | CASEELSE | ENDSELECT
        | FOR | NEXT | WHILE | WEND | REPEAT | REND | DO | LOOP | BREAK | CONTINUE | CATCH
        | ENDCATCH | FUNC | ENDFUNC | PRINTDATA | PRINTDATAL | PRINTDATAW | PRINTDATAK
        | PRINTDATAKL | PRINTDATAKW | PRINTDATAD | PRINTDATADL | PRINTDATADW | STRDATA
        | DATA | DATAFORM | ENDDATA | DATALIST | ENDLIST | REF | REFBYNAME | BEGIN | QUIT
        | THROW | SAVEGAME | LOADGAME | SAVEDATA | LOADDATA | DELDATA | SAVEGLOBAL | LOADGLOBAL
        | SAVECHARA | LOADCHARA | RESETDATA | RESETGLOBAL | CALLTRAIN | STOPCALLTRAIN | DOTRAIN
        | INPUT | INPUTS | TINPUT | TINPUTS | ONEINPUT | ONEINPUTS | TONEINPUT | TONEINPUTS
        | BINPUT | BINPUTS | ONEBINPUT | ONEBINPUTS | INPUTANY
        | WAIT | FORCEWAIT | WAITANYKEY | TWAIT | AWAIT | INPUTMOUSEKEY | SKIPDISP | NOSKIP
        | ENDNOSKIP | QUIT_AND_RESTART | FORCE_QUIT | FORCE_QUIT_AND_RESTART | FORCE_BEGIN | TRYCALLF
        | TRYCALLFORMF => return Err(EmueraError::code(format!("{} requires process dispatch", code.canonical_name()))),
        // EM+EE: the variable was registered as a DYNAMIC private `#DIM` at load time.
        VARI | VARS => {}
        PLAYSOUND => {
            let (file, count) = match arg {
                InstructionArg::StrOptInt(soi) => (soi.text.as_ref(), soi.int.as_ref()),
                _ => (None, None),
            };
            let (file, count) = env.with_eval_ctx(pos, |ctx| -> Result<_, EmueraError> {
                let file = file.map(|e| emuera_script::eval_str(e, ctx)).transpose()?.unwrap_or_default();
                let count = count.map(|e| eval_int(e, ctx)).transpose()?.unwrap_or(1);
                Ok((file, count))
            })?;
            env.console.emit_sound(emuera_core::SoundCommand::PlaySound { file, count });
        }
        PLAYBGM => {
            let file = text_at(env, arg, pos)?;
            env.console.emit_sound(emuera_core::SoundCommand::PlayBgm { file });
        }
        STOPSOUND => env.console.emit_sound(emuera_core::SoundCommand::StopSound),
        STOPBGM => env.console.emit_sound(emuera_core::SoundCommand::StopBgm),
        SETSOUNDVOLUME | SETBGMVOLUME => {
            let volume = ints_at(env, arg, pos)?.first().copied().unwrap_or(100).clamp(0, 100);
            env.console.emit_sound(if code == SETSOUNDVOLUME {
                emuera_core::SoundCommand::SoundVolume(volume)
            } else {
                emuera_core::SoundCommand::BgmVolume(volume)
            });
        }
        BITMAP_CACHE_ENABLE => {
            ints_at(env, arg, pos)?;
        }
        // No network access: report "not allowed by config" (4) or "could not reach the URL" (3).
        UPDATECHECK => env.vars.set_result(if env.config.forbid_update_check { 4 } else { 3 }),
        CALLSHARP => {
            return Err(EmueraError::code("CALLSHARP(.NETプラグイン呼び出し)はemuera-rsでは使用できません"));
        }
    }
    Ok(StepResult::Continue)
}


fn print_extra<'p>(
    env: &mut ExecEnv<'p>,
    code: FunctionCode,
    arg: &InstructionArg,
    pos: Option<PositionRef<'p>>,
) -> Result<(), EmueraError> {
    use FunctionCode::*;
    match (code, arg) {
        (PRINTBUTTON | PRINTBUTTONC | PRINTBUTTONLC, InstructionArg::PrintButton(pb)) => {
            let (s, value) = env.with_eval_ctx(pos, |ctx| {
                Ok::<_, EmueraError>((emuera_script::eval_str(&pb.text, ctx)?, eval_expr(&pb.val, ctx)?))
            })?;
            env.console.emit_set_use_user_style(true);
            env.console.emit_set_use_set_color_style(true);
            let s = s.replace('\n', "");
            match (code, value) {
                (PRINTBUTTON, Value::Int(n)) => env.console.emit_print_button_int(&s, n),
                (PRINTBUTTON, Value::Str(v)) => env.console.emit_print_button_str(&s, &v),
                (_, Value::Int(n)) => env.console.emit_print_button_c_int(
                    &s, n, code == PRINTBUTTONC, env.config,
                ),
                (_, Value::Str(v)) => env.console.emit_print_button_c_str(
                    &s, &v, code == PRINTBUTTONC, env.config,
                ),
            }
        }
        (HTML_PRINT | HTML_PRINT_ISLAND, InstructionArg::HtmlPrint(hp)) => {
            let (html, second) = env.with_eval_ctx(pos, |ctx| {
                Ok::<_, EmueraError>((emuera_script::eval_str(&hp.html, ctx)?, hp.no_newline.as_ref().map(|e| eval_int(e, ctx)).transpose()?.unwrap_or(0)))
            })?;
            let contents = &*env.contents;
            match &mut env.console {
                crate::console::ExecConsole::Runtime(console) if code == HTML_PRINT_ISLAND =>
                    console.print_html_island_with_sprites(&html, second, Some(&crate::console::ContentSprites(contents)))?,
                crate::console::ExecConsole::Query(console) if code == HTML_PRINT_ISLAND =>
                    console.emit_print_html_island(&html, second, Some(&|name| contents.sprite_base_size(name)))?,
                crate::console::ExecConsole::Runtime(console) => console.print_html_with_sprites(
                    &html, second != 0, Some(&crate::console::ContentSprites(contents)),
                )?,
                crate::console::ExecConsole::Query(console) => console.emit_print_html_with_lookup(
                    &html, second != 0, Some(&|s| contents.sprite_base_size(s)),
                )?,
            }
        }
        (PRINT_IMG, InstructionArg::PrintImg(pi)) if pi.srcs.len() > 1 || !pi.dims.is_empty() => {
            // EM+EE 拡張形式は HTML_PRINT の <img> タグと等価 (改行しない)。
            let (srcs, dims) = env.with_eval_ctx(pos, |ctx| {
                let srcs = pi.srcs.iter().map(|e| emuera_script::eval_str(e, ctx)).collect::<Result<Vec<_>, _>>()?;
                let dims = pi.dims.iter().map(|e| eval_int(e, ctx)).collect::<Result<Vec<_>, _>>()?;
                Ok::<_, EmueraError>((srcs, dims))
            })?;
            let mut html = String::from("<img");
            for (attr, value) in ["src", "srcb", "srcm"].iter().zip(&srcs) {
                html.push_str(&format!(" {attr}='{}'", emuera_console::html::escape(value)));
            }
            for (attr, value) in ["width", "height", "ypos"].iter().zip(&dims) {
                html.push_str(&format!(" {attr}='{value}'"));
            }
            html.push('>');
            let contents = &*env.contents;
            match &mut env.console {
                crate::console::ExecConsole::Runtime(console) => console.print_html_with_sprites(
                    &html, true, Some(&crate::console::ContentSprites(contents)),
                )?,
                crate::console::ExecConsole::Query(console) => console.emit_print_html_with_lookup(
                    &html, true, Some(&|s| contents.sprite_base_size(s)),
                )?,
            }
        }
        (PRINT_IMG | DRAWLINEFORM | CUSTOMDRAWLINE | REUSELASTLINE, _) => {
            let s = text_at(env, arg, pos)?;
            let contents = &*env.contents;
            match code {
                PRINT_IMG => match &mut env.console {
                    crate::console::ExecConsole::Runtime(console) => console.print_img_with_sprites(
                        &s, Some(&crate::console::ContentSprites(contents)),
                    ),
                    crate::console::ExecConsole::Query(console) => console.emit_print_img_with_lookup(
                        &s, Some(&|name| contents.sprite_base_size(name)),
                    ),
                },
                DRAWLINEFORM | CUSTOMDRAWLINE => {
                    env.console.emit_draw_custom_line(&s, env.config)?;
                    env.console.emit_new_line();
                }
                _ => env.console.emit_print_temporary_line(&s),
            }
        }
        (DRAWLINE, _) => {
            env.console.emit_draw_line(env.config);
            env.console.emit_new_line();
        }
        (PRINT_SPACE | PRINT_RECT, _) => {
            // C# toUInt32inArg: each argument is evaluated and checked before the next one.
            let name = code.canonical_name();
            let to_u32 = |value: i64, n: usize| -> Result<i32, EmueraError> {
                if value < 0 {
                    Err(EmueraError::code(format!("{name}の第{n}引数に負の値({value})が指定されました")))
                } else {
                    i32::try_from(value)
                        .map_err(|_| EmueraError::code(format!("{name}の第{n}引数の値({value})が大きすぎます")))
                }
            };
            let params = env.with_eval_ctx(pos, |ctx| match arg {
                InstructionArg::Int(expr) | InstructionArg::OptInt(Some(expr)) => Ok(vec![to_u32(eval_int(expr, ctx)?, 1)?]),
                InstructionArg::IntVec(exprs) => exprs
                    .iter()
                    .enumerate()
                    .map(|(i, e)| to_u32(eval_int(e, ctx)?, i + 1))
                    .collect(),
                InstructionArg::Void | InstructionArg::OptInt(None) => Ok(Vec::new()),
                _ => Err(EmueraError::code("Expected integer arguments")),
            })?;
            env.console.emit_print_shape(if code == PRINT_SPACE { "space" } else { "rect" }, &params);
        }
        (BAR | BARL, InstructionArg::Bar(b)) => {
            let (val, max, width) = env.with_eval_ctx(pos, |ctx| {
                Ok::<_, EmueraError>((eval_int(&b.val, ctx)?, eval_int(&b.max, ctx)?, eval_int(&b.width, ctx)?))
            })?;
            if max <= 0 {
                return Err(EmueraError::code("BARの最大値が正の値ではありません"));
            }
            if width <= 0 {
                return Err(EmueraError::code("BARの長さが正の値ではありません"));
            }
            if width >= 100 {
                return Err(EmueraError::code("BARが長すぎます"));
            }
            let filled = emuera_script::methods::string::bar_filled_count(val, max, width);
            let s = format!("[{}{}]", env.replace.bar_char1.to_string().repeat(filled),
                env.replace.bar_char2.to_string().repeat(width as usize - filled));
            env.console.emit_print(&s);
            if code == BARL {
                env.console.emit_new_line();
            }
        }
        (PRINT_ABL | PRINT_TALENT | PRINT_MARK | PRINT_EXP, _) => {
            let target = ints_at(env, arg, pos)?
                .first()
                .copied()
                .ok_or_else(|| EmueraError::code("キャラクタ番号が指定されていません"))?;
            let kind = match code {
                PRINT_ABL => CharacterPrintKind::Abl,
                PRINT_TALENT => CharacterPrintKind::Talent,
                PRINT_MARK => CharacterPrintKind::Mark,
                _ => CharacterPrintKind::Exp,
            };
            let s = env.vars.get_character_data_string(target, kind, env.constant)?;
            env.console.emit_print(&s);
            env.console.emit_new_line();
        }
        (PRINT_PALAM, _) => {
            let raw = ints_at(env, arg, pos)?
                .first()
                .copied()
                .ok_or_else(|| EmueraError::code("キャラクタ番号が指定されていません"))?;
            let index = usize::try_from(raw)
                .map_err(|_| EmueraError::code("存在しない登録キャラクタを参照しようとしました"))?;
            let chara = env.vars.characters.get(index).ok_or_else(|| EmueraError::code("存在しない登録キャラクタを参照しようとしました"))?;
            let len = chara.data_integer_array[VariableCode::PALAM.slot_index()].len();
            let mut count = 0i32;
            for i in 0..len.min(100) {
                if let Some(s) = env.vars.get_character_param_string(index as i64, i, env.constant)? {
                    env.console.emit_print_c(&s, true, env.config);
                    count += 1;
                    if env.config.print_c_per_line > 0 && count % env.config.print_c_per_line == 0 {
                        env.console.emit_new_line();
                    }
                }
            }
            if !env.console.line_is_empty() {
                env.console.emit_new_line();
            }
        }
        (PRINT_ITEM, _) => {
            env.console.emit_print(&env.vars.get_having_items_string(env.constant));
            env.console.emit_new_line();
        }
        (PRINT_SHOPITEM, _) => {
            let mut count = 0i32;
            for (i, (name, price)) in env.constant.csv_name_list(CsvNameTable::Item).iter().zip(&env.constant.item_price).enumerate() {
                if env.vars.item_sales(i as i64, env.constant) {
                    let label = &env.replace.money_label;
                    let price = if env.replace.money_first { format!("{label}{price}") } else { format!("{price}{label}") };
                    let name = name.as_deref().unwrap_or_default();
                    env.console.emit_print_c(&format!("[{i}] {name}({price})"), false, env.config);
                    count += 1;
                    if env.config.print_c_per_line > 0 && count % env.config.print_c_per_line == 0 {
                        env.console.emit_new_line();
                    }
                }
            }
            if !env.console.line_is_empty() {
                env.console.emit_new_line();
            }
        }
        _ => return Err(EmueraError::code("Invalid print arguments")),
    }
    Ok(())
}

fn exec_llm<'p>(
    env: &mut ExecEnv<'p>,
    code: FunctionCode,
    arg: &InstructionArg,
    pos: Option<PositionRef<'p>>,
) -> Result<StepResult, EmueraError> {
    use emuera_script::eval_str;
    if env.in_method {
        return Err(EmueraError::code("LLM instructions cannot run inside #FUNCTION"));
    }
    let mut history = None;
    let kind = match (code, arg) {
        (FunctionCode::LLM_CANCEL, InstructionArg::Void) => {
            env.llm.pending = None;
            env.llm.last_error = "cancelled".into();
            env.vars.set_result(AsyncLlmStatus::Cancelled as i64);
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_MEM_ADD, InstructionArg::LlmMemAdd(a)) => {
            let (key, text, importance) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((
                eval_str(&a.key, ctx)?,
                eval_str(&a.text, ctx)?,
                a.importance.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?.unwrap_or(0),
            )))?;
            let added = env.llm.memory.remember(key, text, importance);
            env.vars.set_result(i64::from(added));
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_MEM_DELETE, InstructionArg::LlmMemDelete(a)) => {
            let key = env.with_eval_ctx(pos, |ctx| eval_str(&a.key, ctx))?;
            let removed = env.llm.memory.delete(&key);
            env.vars.set_result(i64::from(removed));
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_MEM_CLEAR, InstructionArg::LlmMemClear(a)) => {
            let scope = env.with_eval_ctx(pos, |ctx| a.scope.as_ref().map(|expr| eval_str(expr, ctx)).transpose())?;
            let removed = env.llm.memory.clear(scope.as_deref());
            env.vars.set_result(removed as i64);
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_HISTORY_ADD, InstructionArg::LlmHistoryAdd(a)) => {
            let (thread, role, text) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((
                eval_str(&a.thread, ctx)?, eval_str(&a.role, ctx)?, eval_str(&a.text, ctx)?,
            )))?;
            let added = env.llm.memory.history_add(&thread, &role, &text);
            env.vars.set_result(i64::from(added));
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_HISTORY_CLEAR, InstructionArg::LlmHistoryClear(a)) => {
            let thread = env.with_eval_ctx(pos, |ctx| a.thread.as_ref().map(|expr| eval_str(expr, ctx)).transpose())?;
            env.llm.memory.history_clear(thread.as_deref());
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_HISTORY_POP, InstructionArg::LlmHistoryPop(a)) => {
            let (thread, count) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((
                eval_str(&a.thread, ctx)?,
                a.count.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?.unwrap_or(1),
            )))?;
            let removed = if count <= 0 {
                0
            } else {
                env.llm.memory.history_pop(&thread, usize::try_from(count).unwrap_or(usize::MAX))
            };
            env.vars.set_result(removed as i64);
            return Ok(StepResult::Continue);
        }
        (FunctionCode::LLM_MEM_SEARCH, InstructionArg::LlmMemSearch(a)) => {
            let (query, top_k, scope) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((
                eval_str(&a.query, ctx)?,
                a.top_k.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?.unwrap_or(5),
                a.scope.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
            )))?;
            let top_k = top_k.max(0).min(env.vars.str_1d(VariableCode::RESULTS).len() as i64) as usize;
            let entries = env.llm.memory.entries().iter()
                .filter(|entry| entry.key.starts_with(&scope)).cloned().collect();
            AsyncLlmKind::MemorySearch { query, top_k, scope, entries }
        }
        (FunctionCode::LLM_CHAT | FunctionCode::LLM_STREAM | FunctionCode::LLM_JSON,
            InstructionArg::LlmRequest(a)) => {
            let (prompt, schema_dsl, system, max_tokens, profile, thread) = env.with_eval_ctx(pos, |ctx| {
                Ok::<_, EmueraError>((
                    eval_str(&a.prompt, ctx)?,
                    a.schema.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
                    a.system.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
                    a.max_tokens.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?,
                    a.profile.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
                    a.thread.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
                ))
            })?;
            if !thread.is_empty() {
                history = Some(crate::llm::LlmHistory { turns: env.llm.memory.history(&thread).to_vec(), thread });
            }
            match code {
                FunctionCode::LLM_CHAT => AsyncLlmKind::Chat { prompt, system, max_tokens, profile },
                FunctionCode::LLM_STREAM => AsyncLlmKind::Stream { prompt, system, max_tokens, profile },
                _ => {
                    let schema = match CompactJsonSchema::parse(&schema_dsl) {
                        Ok(schema) => schema,
                        Err(error) => {
                            env.llm.last_error = error;
                            env.llm.last_json.clear();
                            env.vars.set_result(AsyncLlmStatus::SchemaError as i64);
                            env.vars.set_results("");
                            return Ok(StepResult::Continue);
                        }
                    };
                    AsyncLlmKind::Json { prompt, schema_dsl, schema, system, max_tokens, profile }
                }
            }
        }
        (FunctionCode::LLM_IMAGE, InstructionArg::LlmImage(a)) => {
            let (prompt, gid_raw, sprite_name, negative, width, height, seed) = env.with_eval_ctx(pos, |ctx| {
                Ok::<_, EmueraError>((
                    eval_str(&a.prompt, ctx)?,
                    eval_int(&a.gid, ctx)?,
                    a.sprite_name.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
                    a.negative.as_ref().map(|expr| eval_str(expr, ctx)).transpose()?.unwrap_or_default(),
                    a.width.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?,
                    a.height.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?,
                    a.seed.as_ref().map(|expr| eval_int(expr, ctx)).transpose()?,
                ))
            })?;
            let Some(gid) = i32::try_from(gid_raw).ok().filter(|&id| id >= 0) else {
                env.llm.last_error = format!("不正なグラフィックスIDです: {gid_raw}");
                env.vars.set_result(AsyncLlmStatus::OfflineOrError as i64);
                env.vars.set_results("");
                return Ok(StepResult::Continue);
            };
            let width = width.filter(|&v| v > 0).and_then(|v| u32::try_from(v).ok());
            let height = height.filter(|&v| v > 0).and_then(|v| u32::try_from(v).ok());
            let seed = seed.filter(|&v| v >= 0);
            AsyncLlmKind::ImageGen {
                prompt,
                gid,
                sprite_name,
                negative,
                width,
                height,
                seed,
            }
        }
        _ => return Err(EmueraError::code("Invalid LLM instruction arguments")),
    };
    // Distinct across process replacements so stale frontend requests cannot target a rebooted game.
    static NEXT_ASYNC_ID: AtomicU64 = AtomicU64::new(1);
    let request_id = NEXT_ASYNC_ID.fetch_add(1, Ordering::Relaxed);
    Ok(StepResult::AwaitAsync(AsyncLlmRequest { request_id, kind, history }))
}

fn mutate<'p>(
    env: &mut ExecEnv<'p>,
    code: FunctionCode,
    arg: &InstructionArg,
    pos: Option<PositionRef<'p>>,
) -> Result<(), EmueraError> {
    use InstructionArg::*;
    match arg {
        Set(set) if !set.is_array_set && (set.raw_str.is_some() || set.rhs.len() <= 1) => {
            // 高速経路 (C# SET_Instruction と同じ順序): 右辺を評価してから左辺の添字を評価して代入する。
            // 1 つの評価コンテキストで済ませ、Operand::resolve による変数参照の複製を避ける。
            // 複合代入 `X op= e` は C# と同じく `X op e` を評価して代入する (左辺の読み出し → 右辺)。
            let (lhs, op, rhs, raw_str) = (&set.lhs, set.op, &set.rhs, &set.raw_str);
            env.with_eval_ctx(pos, |ctx| {
                use emuera_script::var_eval::{get_var_value, set_var_int, set_var_str};
                // C# SpSetArgument.AddConst (`++X`, `--X`, `X += c`, `X -= c`) adds through
                // PlusValue, evaluating the destination's indices once; other compound
                // assignments read and then write the variable, evaluating them twice.
                let add_const = matches!(op, OperatorCode::Increment | OperatorCode::Decrement)
                    || (matches!(op, OperatorCode::Plus | OperatorCode::Minus)
                        && lhs.value_type == emuera_script::ValueType::Int
                        && matches!(rhs.first(), Some(emuera_script::Expr::Int(_))));
                let pinned;
                let lhs = if add_const && lhs.args.iter().any(|a| !a.is_const_literal()) {
                    let mut v = lhs.clone();
                    for a in v.args.iter_mut() {
                        if !a.is_const_literal() {
                            *a = literal(eval_expr(a, ctx)?);
                        }
                    }
                    pinned = v;
                    &pinned
                } else {
                    lhs
                };
                let value = if let Some(form) = raw_str {
                    Value::Str(eval_str_form(form, ctx)?)
                } else if matches!(op, OperatorCode::Assignment | OperatorCode::AssignmentStr) {
                    let expr = rhs.first().ok_or_else(|| EmueraError::code("Missing assignment value"))?;
                    eval_expr(expr, ctx)?
                } else if matches!(op, OperatorCode::Increment | OperatorCode::Decrement) {
                    let n = get_var_value(lhs, ctx)?.as_int()?;
                    Value::Int(if op == OperatorCode::Increment { n.wrapping_add(1) } else { n.wrapping_sub(1) })
                } else {
                    let expr = rhs.first().ok_or_else(|| EmueraError::code("Missing assignment value"))?;
                    // `X /= e` / `X %= e` evaluate `e` (and reject zero) before reading X.
                    let (previous, value) = if matches!(op, OperatorCode::Div | OperatorCode::Mod) {
                        let value = eval_expr(expr, ctx)?;
                        if value.as_int().ok() == Some(0) {
                            return Err(EmueraError::code("0による除算が行なわれました"));
                        }
                        (get_var_value(lhs, ctx)?, value)
                    } else {
                        let previous = get_var_value(lhs, ctx)?;
                        (previous, eval_expr(expr, ctx)?)
                    };
                    let combined = emuera_script::make_binary_expr(op, literal(previous), literal(value))?;
                    eval_expr(&combined, ctx)?
                };
                match value {
                    Value::Int(n) if lhs.value_type == emuera_script::ValueType::Int => set_var_int(lhs, n, ctx),
                    Value::Str(s) if lhs.value_type == emuera_script::ValueType::Str => set_var_str(lhs, s, ctx),
                    _ => Err(EmueraError::code(format!("変数{}の型と代入する値の型が一致しません", lhs.name()))),
                }
            })?;
        }
        Set(set) => {
            let (lhs, op, rhs, raw_str, is_array_set) = (&set.lhs, set.op, &set.rhs, &set.raw_str, set.is_array_set);
            let plain = matches!(op, OperatorCode::Assignment | OperatorCode::AssignmentStr);
            // C# SET_Instruction evaluates every value of `X:i = a, b` before it resolves the
            // destination (VariableDest.SetValue(values)).
            let values_first = is_array_set || (plain && rhs.len() > 1);
            let early_dst = if values_first { None } else { Some(Operand::resolve(env, lhs)?) };
            let values = env.with_eval_ctx(pos, |ctx| {
                if let Some(form) = raw_str {
                    return Ok(vec![Value::Str(eval_str_form(form, ctx)?)]);
                }
                rhs.iter().map(|expr| eval_expr(expr, ctx)).collect::<Result<Vec<_>, _>>()
            })?;
            let dst = match early_dst {
                Some(dst) => dst,
                None => Operand::resolve(env, lhs)?,
            };
            if is_array_set || plain {
                if values.len() <= 1 && !is_array_set {
                    let value = values.into_iter().next().ok_or_else(|| EmueraError::code("Missing assignment value"))?;
                    dst.write(env, value)?;
                } else {
                    dst.write_consecutive(env, values)?;
                }
            } else {
                let previous = dst.read(env)?;
                let next = if matches!(op, OperatorCode::Increment | OperatorCode::Decrement) {
                    let n = previous.as_int()?;
                    Value::Int(if op == OperatorCode::Increment { n.wrapping_add(1) } else { n.wrapping_sub(1) })
                } else {
                    let value = values.into_iter().next().ok_or_else(|| EmueraError::code("Missing assignment value"))?;
                    let lhs = literal(previous);
                    let rhs = literal(value);
                    let expr = emuera_script::make_binary_expr(op, lhs, rhs)?;
                    env.with_eval_ctx(pos, |ctx| eval_expr(&expr, ctx))?
                };
                dst.write(env, next)?;
            }
        }
        Times(t) => {
            // C# TIMES_Instruction reads with GetIntValue and writes with SetValue, so the
            // destination's subscripts are evaluated once for each access.
            let n = Operand::resolve(env, &t.var)?.read(env)?.as_int()?;
            let next = if env.config.times_not_rigorous_calculation {
                dotnet_f64_to_i64((n as f64) * t.coeff)
            } else {
                times_decimal(n, t.coeff)
            };
            Operand::resolve(env, &t.var)?.write(env, Value::Int(next))?;
        }
        Swap(sw) => {
            let a = Operand::resolve(env, &sw.lhs)?;
            let b = Operand::resolve(env, &sw.rhs)?;
            let x = a.read(env)?;
            let y = b.read(env)?;
            a.validate(env, &y)?;
            b.validate(env, &x)?;
            a.write(env, y)?;
            b.write(env, x)?;
        }
        BitOp(bo) => {
            // C# SETBIT_Instruction: for each bit argument, evaluate it, check the range, then
            // read and write the variable (its indices are evaluated by each access).
            env.with_eval_ctx(pos, |ctx| {
                use emuera_script::var_eval::{get_var_value, set_var_int};
                for e in bo.bits.iter() {
                    let bit = eval_int(e, ctx)?;
                    if !(0..64).contains(&bit) {
                        return Err(EmueraError::code("第2引数がビットのレンジ(0から63)を超えています"));
                    }
                    let mut value = get_var_value(&bo.var, ctx)?.as_int()?;
                    let mask = 1_i64 << bit;
                    match code {
                        FunctionCode::SETBIT => value |= mask,
                        FunctionCode::CLEARBIT => value &= !mask,
                        _ => value ^= mask,
                    }
                    set_var_int(&bo.var, value, ctx)?;
                }
                Ok::<_, EmueraError>(())
            })?;
        }
        Power(p) => {
            // C# ScriptProc POWER: X, Y, the range checks, then VariableDest.SetValue (which
            // evaluates the destination's subscripts last).
            let (base, exp) = env.with_eval_ctx(pos, |ctx| Ok::<_, EmueraError>((eval_int(&p.base, ctx)?, eval_int(&p.exp, ctx)?)))?;
            let value = emuera_script::methods::math::checked_f64_to_i64((base as f64).powf(exp as f64), "累乗")?;
            Operand::resolve(env, &p.dst)?.write(env, Value::Int(value))?;
        }
        _ => return Err(EmueraError::code("Invalid mutation arguments")),
    }
    Ok(())
}

fn literal(value: Value) -> emuera_script::Expr {
    match value {
        Value::Int(n) => emuera_script::Expr::Int(n),
        Value::Str(s) => emuera_script::Expr::Str(s.into()),
    }
}

fn convert_kana(text: Cow<'_, str>, mode: i64) -> Cow<'_, str> {
    let text = if mode == 3 { Cow::Owned(emuera_core::to_full_width(&text)) } else { text };
    match mode {
        1 => Cow::Owned(text.chars().map(|ch| match ch {
            '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309E}' => char::from_u32(ch as u32 + 0x60).unwrap_or(ch),
            _ => ch,
        }).collect()),
        // VB StrConv(Hiragana) (LCMapString) leaves ヴ as katakana (Survey KANALITERAL213).
        2 | 3 => Cow::Owned(text.chars().map(|ch| match ch {
            '\u{30F4}' => ch,
            '\u{30A1}'..='\u{30F6}' | '\u{30FD}'..='\u{30FE}' => char::from_u32(ch as u32 - 0x60).unwrap_or(ch),
            _ => ch,
        }).collect()),
        _ => text,
    }
}

fn print_text<'a, 'p>(
    env: &mut ExecEnv<'p>,
    arg: &'a InstructionArg,
    dynamic_form: bool,
    pos: Option<PositionRef<'p>>,
) -> Result<Cow<'a, str>, EmueraError> {
    if !dynamic_form {
        return match arg {
            InstructionArg::RawStr(s) | InstructionArg::Str(Expr::Str(s)) => Ok(Cow::Borrowed(s)),
            _ => text_at(env, arg, pos).map(Cow::Owned),
        };
    }
    let source = text_at(env, arg, pos)?;
    env.with_eval_ctx(pos, |ctx| {
        let mut escaped = String::new();
        let mut chars = source.chars().peekable();
        while let Some(ch) = chars.next() {
            escaped.push(ch);
            if ch == '\\' {
                match chars.peek().copied() {
                    Some('\\' | '{' | '}' | '%' | '@') => escaped.push(chars.next().unwrap()),
                    _ => escaped.push('\\'),
                }
            }
        }
        let form = emuera_script::parse_str_form_str(&escaped, &mut emuera_script::ParseContext {
            config: ctx.config,
            constant: ctx.constant,
            idents: ctx.idents,
            diag: ctx.diag,
            allow_private_vars: ctx.private_var_defs,
            position: ctx.position.map(PositionRef::to_owned),
        })?;
        eval_str_form(&form, ctx).map(Cow::Owned)
    })
}

/// C# `unchecked((Int64)double)` on x64 (cvttsd2si): NaN and values outside the Int64 range
/// give Int64.MinValue instead of saturating like Rust's `as`.
fn dotnet_f64_to_i64(d: f64) -> i64 {
    if d.is_nan() || d >= 9_223_372_036_854_775_808.0 || d < -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else {
        d as i64
    }
}

fn times_decimal(n: i64, coeff: f64) -> i64 {
    let fallback = || dotnet_f64_to_i64((n as f64) * coeff);
    if !coeff.is_finite() {
        return fallback();
    }
    if n == 0 || coeff == 0.0 {
        return 0;
    }
    let text = format!("{coeff}");
    let (coeff_neg, rest) = match text.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, text.strip_prefix('+').unwrap_or(&text)),
    };
    let (mantissa_str, explicit_exp) = match rest.find(['e', 'E']) {
        Some(idx) => {
            let Ok(exp) = rest[idx + 1..].parse::<i32>() else {
                return fallback();
            };
            (&rest[..idx], exp)
        }
        None => (rest, 0),
    };
    let (int_part, frac_part) = match mantissa_str.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa_str, ""),
    };
    let combined: String = int_part.chars().chain(frac_part.chars()).collect();
    let trimmed_end = combined.trim_end_matches('0');
    let stripped_zeros = combined.len() - trimmed_end.len();
    let sig = trimmed_end.trim_start_matches('0');
    if sig.is_empty() {
        return 0;
    }
    let (digits, extra_dropped) = if sig.len() > 19 {
        (&sig[..19], (sig.len() - 19) as i32)
    } else {
        (sig, 0)
    };
    let Ok(mantissa) = digits.parse::<u128>() else {
        return fallback();
    };
    let exp10 =
        explicit_exp - (frac_part.len() as i32) + (stripped_zeros as i32) + extra_dropped;
    let Some(mut scaled) = u128::from(n.unsigned_abs()).checked_mul(mantissa) else {
        return fallback();
    };
    if exp10 >= 0 {
        let Some(pow) = 10u128.checked_pow(exp10 as u32) else {
            return fallback();
        };
        let Some(v) = scaled.checked_mul(pow) else {
            return fallback();
        };
        scaled = v;
    } else {
        let shift = (-exp10) as u32;
        if let Some(pow) = 10u128.checked_pow(shift) {
            scaled /= pow;
        } else {
            scaled = 0;
        }
    }
    let neg = (n < 0) ^ coeff_neg;
    if neg {
        if scaled == (1u128 << 63) {
            return i64::MIN;
        }
        match i64::try_from(scaled) {
            Ok(v) => -v,
            Err(_) => fallback(),
        }
    } else {
        i64::try_from(scaled).unwrap_or_else(|_| fallback())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::HeadlessConsole;
    use crate::state::ProcessState;
    use emuera_core::{Config, DiagnosticSink, ReplaceConfig};
    use emuera_data::{ConstantData, GameBase, VariableData};
    use emuera_script::{IdentifierDictionary, Program};
    use std::path::Path;

    #[test]
    fn wait_print_skips_output_and_requests_only_when_visible() {
        let config = Config::default();
        let replace = ReplaceConfig::default();
        let constant = ConstantData::default();
        let mut vars = VariableData::new(GameBase::default(), &constant, &replace);
        let idents = IdentifierDictionary::new(&config, &constant);
        let mut console = HeadlessConsole::new();
        let mut state = ProcessState::new();
        let mut request_id = 42;
        let mut env = ExecEnv {
            config: &config,
            replace: &replace,
            constant: &constant,
            vars: &mut vars,
            rng: &mut Sfmt19937::from_seed(0),
            idents: &idents,
            program: &Program::default(),
            diag: &mut DiagnosticSink::new(0, false),
            console: crate::console::ExecConsole::Runtime(&mut console),
            contents: &mut emuera_content::ContentStore::default(),
            cbg: &mut emuera_content::CbgState::default(),
            cbg_events: &mut Vec::new(),
            anime_start: std::time::Instant::now(),
            state: &mut state,
            game_dir: Path::new("."),
            save_dir: None,
            debug_mode: false,
            next_request_id: &mut request_id,
            llm: &mut crate::llm::LlmRuntimeState::default(),
            in_method: false,
        };
        let arg = InstructionArg::RawStr("message".into());
        env.state.skip_disp = true;
        assert_eq!(
            exec_non_flow_instruction(&mut env, FunctionCode::PRINTW, &arg).unwrap(),
            StepResult::Continue,
        );
        assert_eq!(*env.next_request_id, 42);
        assert!(env.state.pending_input_kind.is_none());

        env.state.skip_disp = false;
        let result = exec_non_flow_instruction(&mut env, FunctionCode::PRINTW, &arg).unwrap();
        assert_eq!(result, StepResult::WaitInput(crate::console::InputRequest::new(42, InputType::EnterKey)));
        assert!(matches!(env.state.pending_input_kind, Some(PendingScriptInput::Wait)));
        assert_eq!(env.state.current_line(), None);
        assert_eq!(console.take_all_lines(), vec!["message"]);
    }

    #[test]
    fn times_decimal_matches_csharp_exact_multiplication() {
        // Survey TIMES_INT64_MAX_X2_MODE_*: the overflow falls back to (Int64)(double).
        assert_eq!(times_decimal(i64::MAX, 2.0), i64::MIN);
        assert_eq!(dotnet_f64_to_i64((i64::MAX as f64) * 2.0), i64::MIN);
        assert_eq!(dotnet_f64_to_i64(-1.5), -1);
        assert_eq!(times_decimal(100, 0.29), 29);
        assert_eq!(times_decimal(-100, 0.29), -29);
        assert_eq!(times_decimal(100, -0.29), -29);
        assert_eq!(times_decimal(-100, -0.29), 29);
        assert_eq!(times_decimal(10_000, 1e-4), 1);
        assert_eq!(times_decimal(3, 0.5), 1);
        assert_eq!(times_decimal(0, 0.29), 0);
    }
}
