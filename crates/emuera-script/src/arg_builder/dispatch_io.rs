use crate::argument::{
    BgImageArg, DtColumnOptionsArg, InputArg, InstructionArg, PowerArg, PrintImgArg, RefArg,
    RefSource, SaveCharaArg, SaveDataArg, SaveVarArg, TInputArg, TWaitArg, TextAlignment,
    match_ref_type,
};
use crate::ast::{Expr, VarTarget, VariableRef};
use crate::eval::restructure;
use crate::instruction::{ArgKind, FunctionCode};
use crate::parser::{ArgsEndWith, ParseContext, TermEndWith, parse_expression};
use crate::value::{EvalContext, ValueType};
use emuera_core::{
    EmueraError, FormStrEndWith, LexAnalyzeFlag, LexicalAnalyzer, PositionRef, StringStream,
    WarningLevel,
};
use super::call_set::*;
use super::parse::*;

/// Control-flow, call/goto, input, save/load and drawing instruction arms.
pub(super) fn build_io_arg(
    kind: ArgKind,
    code: FunctionCode,
    raw_arg: &str,
    ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<InstructionArg, EmueraError> {
    let fn_name = code.canonical_name();
    match kind {
        ArgKind::SpReturn => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::Return(Box::new([])));
            }
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            let mut out = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                out.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::Return(out.into_boxed_slice()))
        }
        ArgKind::SpReturnForm => {
            if raw_arg.is_empty() {
                return Ok(InstructionArg::ReturnForm(Box::new([])));
            }
            let mut st = StringStream::new(raw_arg);
            let mut forms = Vec::new();
            loop {
                let sf = parse_form_str_stream(&mut st, FormStrEndWith::Comma, ctx, debug_mode)?;
                forms.push(sf);
                if st.current() == ',' {
                    st.shift_next();
                    continue;
                }
                break;
            }
            Ok(InstructionArg::ReturnForm(forms.into_boxed_slice()))
        }
        ArgKind::SpReturnF => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            if wc.eol() {
                return Ok(InstructionArg::ReturnF(None));
            }
            let expr = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: ctx.position.map(PositionRef::to_owned),
                };
                parse_expression(&mut wc, TermEndWith::EOL, &mut pctx)?
                    .ok_or_else(|| EmueraError::code("RETURNFの引数が不正です"))?
            };
            if !wc.eol() {
                return Err(EmueraError::code("RETURNFに余分な引数があります"));
            }
            let expr = match expr {
                Expr::Var(mut v) => {
                    fold_var_indices(&mut v, ctx)?;
                    Expr::Var(v)
                }
                other => restructure(other, ctx)?,
            };
            Ok(InstructionArg::ReturnF(Some(expr)))
        }
        ArgKind::SpCall | ArgKind::SpJump | ArgKind::SpCallF => {
            parse_call_like_arg(raw_arg, false, false, ctx, debug_mode)
        }
        ArgKind::SpCallForm | ArgKind::SpJumpForm | ArgKind::SpCallFormF | ArgKind::SpFunc => {
            parse_call_like_arg(raw_arg, true, code == FunctionCode::FUNC, ctx, debug_mode)
        }
        ArgKind::SpGoto => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let id = read_target_ident(&mut st, &opts);
            if id.is_empty() {
                return Err(EmueraError::code(format!(
                    "{fn_name}にジャンプ先ラベル名が指定されていません"
                )));
            }
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code(format!(
                    "{fn_name}の後に余分な文字があります"
                )));
            }
            Ok(InstructionArg::Goto {
                label: Box::new(Expr::Str(id.into_boxed_str())),
                is_form: false,
            })
        }
        ArgKind::SpGotoForm => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let sf = parse_form_str_stream(
                &mut st,
                FormStrEndWith::LeftParenthesisBracketCommaSemicolon,
                ctx,
                debug_mode,
            )?;
            let mut sf = sf;
            trim_form_name_end(&mut sf);
            if sf.literals.iter().all(|s| s.is_empty()) && sf.parts.is_empty() {
                return Err(EmueraError::code(format!(
                    "{fn_name}にジャンプ先ラベルが指定されていません"
                )));
            }
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code(format!(
                    "{fn_name}の後に不正な文字があります"
                )));
            }
            Ok(InstructionArg::Goto {
                label: Box::new(Expr::StrForm(Box::new(sf))),
                is_form: true,
            })
        }
        ArgKind::SpCallEvent => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let id = read_target_ident(&mut st, &opts);
            if id.is_empty() {
                return Err(EmueraError::code("CALLEVENTにイベント名が指定されていません"));
            }
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code("CALLEVENTの後に余分な文字があります"));
            }
            Ok(InstructionArg::CallEvent {
                sub_name: id.into_boxed_str(),
            })
        }
        ArgKind::SpInput => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_len_range(&args, 0, 3, fn_name)?;
            Ok(InstructionArg::Input(Box::new(InputArg {
                default_val: opt_int_at(&args, 0, fn_name)?,
                mouse: opt_int_at(&args, 1, fn_name)?,
                can_skip: opt_int_at(&args, 2, fn_name)?,
                is_str: false,
            })))
        }
        ArgKind::SpInputS => {
            let mut st = StringStream::new(raw_arg.trim());
            let default_val = parse_form_or_expr(&mut st, true, ctx, debug_mode)?;
            let mut args = Vec::new();
            if st.current() == ',' {
                st.shift_next();
                let mut wc = analyse_eol(
                    &st.substring_from_current(), LexAnalyzeFlag::NONE, ctx, debug_mode,
                )?;
                args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
                check_len_range(&args, 0, 2, fn_name)?;
            }
            Ok(InstructionArg::Input(Box::new(InputArg {
                default_val,
                mouse: opt_int_at(&args, 0, fn_name)?,
                can_skip: opt_int_at(&args, 1, fn_name)?,
                is_str: true,
            })))
        }
        ArgKind::SpSetBgImage | ArgKind::SpRemoveBgImage => {
            let max_args = if code.arg_kind() == ArgKind::SpSetBgImage { 3 } else { 1 };
            let mut st = StringStream::new(raw_arg.trim());
            let mut args = Vec::new();
            loop {
                let arg = parse_form_or_expr(&mut st, false, ctx, debug_mode)?;
                args.push(arg);
                check_len_range(&args, 1, max_args, fn_name)?;
                if st.current() != ',' {
                    break;
                }
                st.shift_next();
            }
            let mut args = args.into_iter();
            let sprite = args.next().flatten()
                .ok_or_else(|| EmueraError::code(format!("{fn_name} requires a sprite")))?;
            Ok(InstructionArg::BgImage(Box::new(BgImageArg {
                sprite,
                depth: args.next().flatten(),
                opacity: args.next().flatten(),
            })))
        }
        ArgKind::SpTInput => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_len_range(&args, 2, 6, fn_name)?;
            let timeout = require_int_at(&args, 0, fn_name)?;
            let default_val = require_int_at(&args, 1, fn_name)?;
            let disp_time = opt_int_at(&args, 2, fn_name)?.unwrap_or(Expr::Int(1));
            let timeout_msg = opt_str_at(&args, 3, fn_name)?;
            Ok(InstructionArg::TInput(Box::new(TInputArg {
                timeout,
                default_val,
                disp_time,
                timeout_msg,
                mouse: opt_int_at(&args, 4, fn_name)?,
                can_skip: opt_int_at(&args, 5, fn_name)?,
                is_str: false,
            })))
        }
        ArgKind::SpTInputS => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            check_len_range(&args, 2, 6, fn_name)?;
            let timeout = require_int_at(&args, 0, fn_name)?;
            let default_val = require_str_at(&args, 1, fn_name)?;
            let disp_time = opt_int_at(&args, 2, fn_name)?.unwrap_or(Expr::Int(1));
            let timeout_msg = opt_str_at(&args, 3, fn_name)?;
            Ok(InstructionArg::TInput(Box::new(TInputArg {
                timeout,
                default_val,
                disp_time,
                timeout_msg,
                mouse: opt_int_at(&args, 4, fn_name)?,
                can_skip: opt_int_at(&args, 5, fn_name)?,
                is_str: true,
            })))
        }
        ArgKind::SpTWait => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            Ok(InstructionArg::TWait(Box::new(TWaitArg {
                time: require_int_at(&args, 0, fn_name)?,
                force: require_int_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpSaveData => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 2, 2, fn_name, ctx)?;
            Ok(InstructionArg::SaveData(Box::new(SaveDataArg {
                slot: require_int_at(&args, 0, fn_name)?,
                desc: require_str_at(&args, 1, fn_name)?,
            })))
        }
        ArgKind::SpSaveChara => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 3, usize::MAX, fn_name)?;
            let filename = require_str_at(&args, 0, fn_name)?;
            let desc = require_str_at(&args, 1, fn_name)?;
            let mut charas = Vec::with_capacity(args.len() - 2);
            for i in 2..args.len() {
                charas.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::SaveChara(Box::new(SaveCharaArg {
                filename,
                desc,
                charas: charas.into_boxed_slice(),
            })))
        }
        ArgKind::SpSaveVar => {
            // C# SP_SAVEVAR_ArgumentBuilder: checkArgumentType (string, string, any...) and then
            // getChangeableVariable plus the save-specific variable checks.
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, true, ctx)?;
            if args.len() < 3 {
                return Err(EmueraError::code("引数が足りません"));
            }
            for (i, arg) in args.iter().enumerate() {
                let Some(e) = arg else {
                    return Err(EmueraError::code(format!("第{}引数を認識できません", i + 1)));
                };
                if i < 2 && e.value_type() != ValueType::Str {
                    return Err(EmueraError::code(format!("第{}引数の型が正しくありません", i + 1)));
                }
            }
            let filename = require_str_at(&args, 0, fn_name)?;
            let desc = require_str_at(&args, 1, fn_name)?;
            let mut vars: Vec<VariableRef> = Vec::with_capacity(args.len() - 2);
            for (i, arg) in args.into_iter().enumerate().skip(2) {
                let n = i + 1;
                let var = match arg.expect("checked above") {
                    // A `#DIM CONST` reference folds to its value, so C# sees no variable.
                    Expr::Var(v) if !(v.is_const && !v.is_calc) => *v,
                    _ => return Err(EmueraError::code(format!("第{n}引数に変数以外を指定することはできません"))),
                };
                let message = if var.is_const {
                    format!("第{n}引数に変更できない変数を指定することはできません")
                } else if var.is_chara {
                    format!("キャラクタ変数{}はセーブできません(キャラクタ変数のSAVEにはSAVECHARAを使用します)", var.name())
                } else if matches!(var.target, VarTarget::UserPrivate { .. }) {
                    format!("プライベート変数{}はセーブできません", var.name())
                } else if var.var_code().is_some_and(|c| c.is_local()) {
                    format!("ローカル変数{}はセーブできません", var.name())
                } else if var.is_calc {
                    "疑似変数はセーブできません".to_owned()
                } else if var.is_ref {
                    "参照型変数はセーブできません".to_owned()
                } else {
                    vars.push(var);
                    continue;
                };
                return Err(EmueraError::code(format!("{fn_name}命令:{message}")));
            }
            for (i, a) in vars.iter().enumerate() {
                if vars[i + 1..].iter().any(|b| b.target == a.target) {
                    ctx.diag.warn(
                        format!("{fn_name}命令:変数{}を二度以上保存しようとしています", a.name()),
                        ctx.position.map(PositionRef::to_owned),
                        WarningLevel::Warn,
                    );
                    return Err(EmueraError::code("命令の引数解析中に特定できないエラーが発生"));
                }
            }
            Ok(InstructionArg::SaveVar(Box::new(SaveVarArg {
                filename,
                desc,
                vars: vars.into_boxed_slice(),
            })))
        }
        ArgKind::SpRef => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            let dst = expect_var(require_arg_at(&args, 0, fn_name)?, "REFの第1引数")?;
            if !dst.is_ref {
                return Err(EmueraError::code(format!(
                    "REFの第1引数{}は参照型変数(REF)でなければなりません",
                    dst.name()
                )));
            }
            let src = expect_var(require_arg_at(&args, 1, fn_name)?, "REFの第2引数")?;
            match_ref_type(dst.value_type, dst.dimensions, dst.is_chara, &src)?;
            Ok(InstructionArg::Ref(Box::new(RefArg {
                dst,
                src: RefSource::Var(src),
            })))
        }
        ArgKind::SpRefByName => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 2, 2, fn_name)?;
            let dst = expect_var(require_arg_at(&args, 0, fn_name)?, "REFBYNAMEの第1引数")?;
            if !dst.is_ref {
                return Err(EmueraError::code(format!(
                    "REFBYNAMEの第1引数{}は参照型変数(REF)でなければなりません",
                    dst.name()
                )));
            }
            let name = require_str_at(&args, 1, fn_name)?;
            Ok(InstructionArg::Ref(Box::new(RefArg {
                dst,
                src: RefSource::Name(name),
            })))
        }
        ArgKind::SpAlignment => {
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let kw = LexicalAnalyzer::read_first_identifier(&mut st, &opts)?;
            let align = match kw.to_ascii_uppercase().as_str() {
                "LEFT" => TextAlignment::Left,
                "CENTER" => TextAlignment::Center,
                "RIGHT" => TextAlignment::Right,
                _ => {
                    return Err(EmueraError::code(format!(
                        "ALIGNMENTのキーワード\"{kw}\"は未定義です"
                    )));
                }
            };
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() && st.current() != ';' {
                return Err(EmueraError::code("ALIGNMENTの後に余分な文字があります"));
            }
            Ok(InstructionArg::Alignment(align))
        }
        ArgKind::SpPrintRect => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 1, 4, fn_name)?;
            let mut ints = Vec::with_capacity(args.len());
            for i in 0..args.len() {
                ints.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::IntVec(ints.into_boxed_slice()))
        }
        ArgKind::SpPrintImg => {
            // EM+EE: PRINT_IMG src / src, w, h, ypos / src, srcb, w, h, ypos / src, srcb, srcm, w, h, ypos
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_len_range(&args, 1, 6, fn_name)?;
            let n_str = args
                .iter()
                .take(3)
                .take_while(|a| a.as_ref().is_some_and(|e| e.value_type() == ValueType::Str))
                .count()
                .max(1);
            let mut srcs = Vec::with_capacity(n_str);
            for i in 0..n_str {
                srcs.push(require_str_at(&args, i, fn_name)?);
            }
            if args.len() - n_str > 3 {
                return Err(EmueraError::code(format!("{fn_name}の引数が多すぎます")));
            }
            let mut dims = Vec::with_capacity(args.len() - n_str);
            for i in n_str..args.len() {
                dims.push(require_int_at(&args, i, fn_name)?);
            }
            Ok(InstructionArg::PrintImg(Box::new(PrintImgArg {
                srcs: srcs.into_boxed_slice(),
                dims: dims.into_boxed_slice(),
            })))
        }
        ArgKind::SpVarSize => {
            // SP_VAR: 変数名をそのまま読む (式として評価しない)。参照型・プライベート変数も可。
            let mut st = StringStream::new(raw_arg);
            let opts = lex_opts(ctx, debug_mode);
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            let name = LexicalAnalyzer::read_single_identifier(&mut st, &opts)?;
            if name.is_empty() {
                return Err(EmueraError::code("第１引数を読み取ることができません"));
            }
            let resolved = ctx.idents.resolve_variable(&name, None, ctx.private_var_defs)?;
            let not_array = match resolved {
                None => return Err(EmueraError::code("第１引数に変数以外を指定することはできません")),
                Some(crate::ResolvedVariable::Builtin(code) | crate::ResolvedVariable::Local(code)) => {
                    !(code.is_array_1d() || code.is_array_2d() || code.is_array_3d())
                        || code == emuera_data::VariableCode::RAND
                }
                Some(_) => false,
            };
            if not_array {
                return Err(EmueraError::code("第１引数に配列でない変数を指定することはできません"));
            }
            LexicalAnalyzer::skip_white_space(&mut st, &opts);
            if !st.eos() {
                ctx.diag.warn(
                    format!("{fn_name}命令:引数の後に余分な文字があります"),
                    ctx.position.map(PositionRef::to_owned),
                    WarningLevel::Warn,
                );
            }
            Ok(InstructionArg::RawStr(name.into_boxed_str()))
        }
        ArgKind::SpPower => {
            let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut args = parse_and_fold_args(&mut wc, ArgsEndWith::EoL, false, ctx)?;
            check_arg_count(&mut args, 3, 3, fn_name, ctx)?;
            let dst = expect_writable_var(
                require_arg_at(&args, 0, fn_name)?,
                false,
                Some(ValueType::Int),
                "POWERの第1引数",
                ctx,
            )?;
            let base = require_int_at(&args, 1, fn_name)?;
            let exp = require_int_at(&args, 2, fn_name)?;
            Ok(InstructionArg::Power(Box::new(PowerArg { dst, base, exp })))
        }
        ArgKind::SpDtColumnOptions => {
            use crate::instruction::DtColumnOption;
                        let mut wc = analyse_eol(raw_arg, LexAnalyzeFlag::NONE, ctx, debug_mode)?;
            let mut pctx = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: ctx.private_var_defs,
                position: ctx.position.map(PositionRef::to_owned),
            };
            let missing = || EmueraError::code("DT_COLUMN_OPTIONS requires a table, column, and option/value pairs");
            let mut expression = |wc: &mut _| {
                parse_expression(wc, TermEndWith::COMMA, &mut pctx)?.ok_or_else(missing)
            };
            let comma = |wc: &mut emuera_core::WordCollection| {
                if wc.current_word().word_type() != ',' {
                    return Err(missing());
                }
                wc.shift_next();
                Ok(())
            };
            let dt = expression(&mut wc)?;
            comma(&mut wc)?;
            let column = expression(&mut wc)?;
            if dt.value_type() != ValueType::Str || column.value_type() != ValueType::Str {
                return Err(EmueraError::code("DT_COLUMN_OPTIONS expects string table and column names"));
            }
            let mut options = Vec::new();
            loop {
                comma(&mut wc)?;
                let option = match wc.current_word() {
                    emuera_core::Word::Identifier(id) if id.eq_ignore_ascii_case("DEFAULT") => DtColumnOption::Default,
                    _ => return Err(EmueraError::code("Unknown DT_COLUMN_OPTIONS keyword")),
                };
                wc.shift_next();
                comma(&mut wc)?;
                options.push((option, expression(&mut wc)?));
                if wc.eol() { break; }
            }
            Ok(InstructionArg::DtColumnOptions(Box::new(DtColumnOptionsArg {
                dt,
                column,
                options: options.into_boxed_slice(),
            })))
        }
        _ => unreachable!("arg kind routed to the wrong builder group"),
    }
}
