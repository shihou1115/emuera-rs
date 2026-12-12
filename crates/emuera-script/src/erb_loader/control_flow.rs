use crate::argument::{InstructionArg, convert_call_args};
use crate::ast::Expr;
use crate::instruction::{FunctionCode, match_close_name};
use crate::program::{FunctionLabel, LabelId, LineKind, Program};
use emuera_core::{Config, DiagnosticSink, DisplayWarningFlag, ScriptPosition, WarningLevel};
use crate::ident::IdentifierDictionary;
use super::pass3::is_link_checked_code;

#[derive(Debug)]
struct NestFrame {
    open_idx: usize,
    code: FunctionCode,
    branches: Vec<usize>,
    in_else_or_catch: bool,
    has_case: bool,
}

impl NestFrame {
    fn is_loop(&self) -> bool {
        matches!(
            self.code,
            FunctionCode::REPEAT | FunctionCode::FOR | FunctionCode::WHILE | FunctionCode::DO
        )
    }
}

pub(super) fn nest_check_label(fl: &mut FunctionLabel, diag: &mut DiagnosticSink) {
    let mut stack: Vec<NestFrame> = Vec::new();
    let mut pending_sif: Option<usize> = None;
    let is_method = fl.method_return_type.is_some();
    let file = fl.position.filename().clone();

    let line_len = fl.lines.len();
    for idx in 0..line_len {
        let line_no = fl.lines[idx].line_no;
        let pos = || ScriptPosition::new(file.clone(), line_no);
        match &fl.lines[idx].kind {
            LineKind::GotoLabel { .. } => {
                if let Some(sif_idx) = pending_sif.take() {
                    let msg = "SIF文の次の行に$ラベルを置くことはできません";
                    diag.warn(msg, Some(pos()), WarningLevel::Error);
                    if let Some(node) = fl.lines[sif_idx].as_instruction_mut() {
                        node.mark_error(msg);
                    }
                }
                if let Some(top) = stack.last()
                    && (top.code.is_data_container()
                        || top.code == FunctionCode::DATALIST
                        || top.code.is_try_list())
                {
                    let msg = format!(
                        "{}の中に$ラベルを置くことはできません",
                        top.code.canonical_name()
                    );
                    diag.warn(&msg, Some(pos()), WarningLevel::Error);
                }
                continue;
            }
            LineKind::Invalid { .. } => {
                pending_sif.take();
                continue;
            }
            LineKind::Instruction(node) => {
                let code = node.code;
                let already_err = node.is_error;
                if already_err {
                    pending_sif.take();
                    continue;
                }

                if is_method && !code.is_method_safe() {
                    let msg = format!(
                        "#FUNCTION指定された関数の中で命令{}は使用できません",
                        code.canonical_name()
                    );
                    diag.warn(&msg, Some(pos()), WarningLevel::Error);
                    if let Some(n) = fl.lines[idx].as_instruction_mut() {
                        n.mark_error(msg);
                    }
                }

                // Check `SIF` immediately before this line
                if let Some(sif_idx) = pending_sif.take() {
                    if code.is_sif_forbidden() {
                        let msg = format!(
                            "SIF文の次の行に命令{}を置くことはできません",
                            code.canonical_name()
                        );
                        diag.warn(&msg, Some(pos()), WarningLevel::Error);
                        if let Some(n) = fl.lines[idx].as_instruction_mut() {
                            n.mark_error(msg);
                        }
                    } else if let Some(sif_node) = fl.lines[sif_idx].as_instruction_mut() {
                        sif_node.set_jump_to_line(Some(idx + 1));
                    }
                }

                // Restrict lines inside PRINTDATA / STRDATA / DATALIST / TRY*LIST
                if let Some(top) = stack.last() {
                    if top.code.is_data_container()
                        && !matches!(
                            code,
                            FunctionCode::DATA
                                | FunctionCode::DATAFORM
                                | FunctionCode::DATALIST
                                | FunctionCode::ENDDATA
                        )
                    {
                        let msg = format!(
                            "{}とENDDATAの間にはDATA/DATAFORM/DATALIST以外の命令を置けません",
                            top.code.canonical_name()
                        );
                        diag.warn(&msg, Some(pos()), WarningLevel::Error);
                        if let Some(n) = fl.lines[idx].as_instruction_mut() {
                            n.mark_error(msg);
                        }
                        continue;
                    }
                    if top.code == FunctionCode::DATALIST
                        && !matches!(
                            code,
                            FunctionCode::DATA | FunctionCode::DATAFORM | FunctionCode::ENDLIST
                        )
                    {
                        let msg = "DATALISTとENDLISTの間にはDATA/DATAFORM以外の命令を置けません";
                        diag.warn(msg, Some(pos()), WarningLevel::Error);
                        if let Some(n) = fl.lines[idx].as_instruction_mut() {
                            n.mark_error(msg);
                        }
                        continue;
                    }
                    if top.code.is_try_list()
                        && !matches!(code, FunctionCode::FUNC | FunctionCode::ENDFUNC)
                    {
                        let msg = format!(
                            "{}とENDFUNCの間にはFUNC以外の命令を置けません",
                            top.code.canonical_name()
                        );
                        diag.warn(&msg, Some(pos()), WarningLevel::Error);
                        if let Some(n) = fl.lines[idx].as_instruction_mut() {
                            n.mark_error(msg);
                        }
                        continue;
                    }
                }

                if code == FunctionCode::SIF {
                    pending_sif = Some(idx);
                    continue;
                }

                if code.is_block_opener() {
                    stack.push(NestFrame {
                        open_idx: idx,
                        code,
                        branches: vec![idx],
                        in_else_or_catch: false,
                        has_case: false,
                    });
                    continue;
                }

                match code {
                    FunctionCode::ELSE | FunctionCode::ELSEIF => {
                        if let Some(top) = stack.last_mut()
                            && top.code == FunctionCode::IF
                        {
                            if top.in_else_or_catch {
                                let msg =
                                    format!("ELSEの後に{}が置かれています", code.canonical_name());
                                diag.warn(&msg, Some(pos()), WarningLevel::Error);
                                if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                    n.mark_error(msg);
                                }
                            } else {
                                if let Some(&prev_branch) = top.branches.last()
                                    && let Some(prev_node) =
                                        fl.lines[prev_branch].as_instruction_mut()
                                {
                                    prev_node.set_jump_to_line(Some(idx));
                                }
                                top.branches.push(idx);
                                if code == FunctionCode::ELSE {
                                    top.in_else_or_catch = true;
                                }
                            }
                        } else {
                            let msg = format!("対応するIFのない{}です", code.canonical_name());
                            diag.warn(&msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDIF => {
                        if let Some(top) = stack.last()
                            && top.code == FunctionCode::IF
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(&prev_branch) = frame.branches.last()
                                && let Some(prev_node) =
                                    fl.lines[prev_branch].as_instruction_mut()
                            {
                                prev_node.set_jump_to_line(Some(idx));
                            }
                            for b in frame.branches {
                                if let Some(b_node) = fl.lines[b].as_instruction_mut() {
                                    b_node.set_jump_to_end(Some(idx));
                                }
                            }
                        } else {
                            let msg = "対応するIFのないENDIFです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::CASE | FunctionCode::CASEELSE => {
                        if let Some(top) = stack.last_mut()
                            && top.code == FunctionCode::SELECTCASE
                        {
                            if top.in_else_or_catch {
                                let msg = format!(
                                    "CASEELSEの後に{}が置かれています",
                                    code.canonical_name()
                                );
                                diag.warn(&msg, Some(pos()), WarningLevel::Error);
                                if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                    n.mark_error(msg);
                                }
                            } else {
                                if let Some(&prev_branch) = top.branches.last()
                                    && let Some(prev_node) =
                                        fl.lines[prev_branch].as_instruction_mut()
                                {
                                    prev_node.set_jump_to_line(Some(idx));
                                }
                                top.branches.push(idx);
                                top.has_case = true;
                                if code == FunctionCode::CASEELSE {
                                    top.in_else_or_catch = true;
                                }
                            }
                        } else {
                            let msg =
                                format!("対応するSELECTCASEのない{}です", code.canonical_name());
                            diag.warn(&msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDSELECT => {
                        if let Some(top) = stack.last()
                            && top.code == FunctionCode::SELECTCASE
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(&prev_branch) = frame.branches.last()
                                && let Some(prev_node) =
                                    fl.lines[prev_branch].as_instruction_mut()
                            {
                                prev_node.set_jump_to_line(Some(idx));
                            }
                            if let Some(sel_node) = fl.lines[frame.open_idx].as_instruction_mut() {
                                // branches[0] is SELECTCASE itself. Build the dispatch
                                // table once, including the no-match destination.
                                sel_node.set_case_jumps(&frame.branches[1..], Some(idx));
                            }
                            for b in frame.branches {
                                if let Some(b_node) = fl.lines[b].as_instruction_mut() {
                                    b_node.set_jump_to_end(Some(idx));
                                }
                            }
                        } else {
                            let msg = "対応するSELECTCASEのないENDSELECTです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::REND
                    | FunctionCode::NEXT
                    | FunctionCode::WEND
                    | FunctionCode::LOOP => {
                        let expected = match code {
                            FunctionCode::REND => FunctionCode::REPEAT,
                            FunctionCode::NEXT => FunctionCode::FOR,
                            FunctionCode::WEND => FunctionCode::WHILE,
                            FunctionCode::LOOP => FunctionCode::DO,
                            _ => unreachable!(),
                        };
                        if let Some(top) = stack.last()
                            && top.code == expected
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(open_node) = fl.lines[frame.open_idx].as_instruction_mut()
                            {
                                open_node.set_jump_to_line(Some(idx));
                                open_node.set_jump_to_end(Some(idx));
                            }
                            for &b in &frame.branches {
                                if b != frame.open_idx
                                    && let Some(bn) = fl.lines[b].as_instruction_mut()
                                {
                                    if matches!(
                                        bn.code,
                                        FunctionCode::BREAK | FunctionCode::CONTINUE
                                    ) {
                                        bn.set_jump_to_line(Some(idx));
                                    }
                                    bn.set_jump_to_end(Some(idx));
                                }
                            }
                            if let Some(close_node) = fl.lines[idx].as_instruction_mut() {
                                close_node.set_jump_to_line(Some(frame.open_idx));
                            }
                        } else {
                            let msg = format!(
                                "対応する{}のない{}です",
                                expected.canonical_name(),
                                code.canonical_name()
                            );
                            diag.warn(&msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::BREAK | FunctionCode::CONTINUE => {
                        if let Some(loop_frame) = stack.iter_mut().rev().find(|f| f.is_loop()) {
                            loop_frame.branches.push(idx);
                        } else {
                            let msg = format!(
                                "ループ外で{}が使用されています",
                                code.canonical_name()
                            );
                            diag.warn(&msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::CATCH => {
                        if let Some(top) = stack.last_mut()
                            && top.code.is_try_c()
                        {
                            if top.in_else_or_catch {
                                let msg = "CATCHが重複しています";
                                diag.warn(msg, Some(pos()), WarningLevel::Error);
                                if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                    n.mark_error(msg);
                                }
                            } else {
                                top.in_else_or_catch = true;
                                top.branches.push(idx);
                            }
                        } else {
                            let msg = "対応するTRYC*のないCATCHです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDCATCH => {
                        if let Some(top) = stack.last()
                            && top.code.is_try_c()
                        {
                            let frame = stack.pop().unwrap();
                            for b in frame.branches {
                                if let Some(bn) = fl.lines[b].as_instruction_mut() {
                                    bn.set_jump_to_end(Some(idx));
                                }
                            }
                        } else {
                            let msg = "対応するTRYC*のないENDCATCHです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDNOSKIP => {
                        if let Some(top) = stack.last()
                            && top.code == FunctionCode::NOSKIP
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(open_node) = fl.lines[frame.open_idx].as_instruction_mut()
                            {
                                open_node.set_jump_to_line(Some(idx));
                                open_node.set_jump_to_end(Some(idx));
                            }
                        } else {
                            let msg = "対応するNOSKIPのないENDNOSKIPです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDLIST => {
                        if let Some(top) = stack.last()
                            && top.code == FunctionCode::DATALIST
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(open_node) = fl.lines[frame.open_idx].as_instruction_mut()
                            {
                                open_node.set_jump_to_line(Some(idx));
                                open_node.set_jump_to_end(Some(idx));
                            }
                        } else {
                            let msg = "対応するDATALISTのないENDLISTです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDDATA => {
                        if let Some(top) = stack.last()
                            && top.code.is_data_container()
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(open_node) = fl.lines[frame.open_idx].as_instruction_mut()
                            {
                                open_node.set_jump_to_line(Some(idx));
                                open_node.set_jump_to_end(Some(idx));
                            }
                        } else {
                            let msg = "対応するPRINTDATA/STRDATAのないENDDATAです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDFUNC => {
                        if let Some(top) = stack.last()
                            && top.code.is_try_list()
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(open_node) = fl.lines[frame.open_idx].as_instruction_mut()
                            {
                                open_node.set_jump_to_line(Some(idx));
                                open_node.set_jump_to_end(Some(idx));
                            }
                        } else {
                            let msg = "対応するTRY*LISTのないENDFUNCです";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::DATA | FunctionCode::DATAFORM => {
                        let in_data = stack.last().is_some_and(|f| {
                            f.code.is_data_container() || f.code == FunctionCode::DATALIST
                        });
                        if !in_data {
                            let msg = format!(
                                "PRINTDATA/STRDATA/DATALISTの外で{}が使用されています",
                                code.canonical_name()
                            );
                            diag.warn(&msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::FUNC => {
                        let in_list = stack.last().is_some_and(|f| f.code.is_try_list());
                        if !in_list {
                            let msg = "TRY*LISTの外でFUNCが使用されています";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if let Some(sif_idx) = pending_sif {
        let pos = fl.pos_for_line(fl.lines[sif_idx].line_no);
        let msg = "SIF文の直後に関数が終了しています";
        diag.warn(msg, Some(pos), WarningLevel::Error);
        if let Some(n) = fl.lines[sif_idx].as_instruction_mut() {
            n.mark_error(msg);
        }
    }

    for unclosed in stack {
        let pos = fl.pos_for_line(fl.lines[unclosed.open_idx].line_no);
        let closer = match_close_name(unclosed.code);
        let msg = format!(
            "{}に対応する{}がありません",
            unclosed.code.canonical_name(),
            closer
        );
        diag.warn(&msg, Some(pos), WarningLevel::Error);
        if let Some(n) = fl.lines[unclosed.open_idx].as_instruction_mut() {
            if unclosed.code == FunctionCode::SELECTCASE {
                n.set_case_jumps(&unclosed.branches[1..], None);
            }
            n.mark_error(msg);
        }
    }
}

pub(super) fn set_jump_to_label(
    program: &mut Program,
    label_id: LabelId,
    config: &Config,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    drop_linked_goto_arg: bool,
) {
    let line_len = program.labels[label_id.0].lines.len();
    let method_ret_type = program.labels[label_id.0].method_return_type;
    let goto_labels = program.labels[label_id.0].goto_labels();
    let goto_map = (!goto_labels.is_empty()).then(|| goto_labels.clone());

    for line_idx in 0..line_len {
        let (pos, code, arg_opt) = {
            let fl = &program.labels[label_id.0];
            let line = &fl.lines[line_idx];
            let Some(node) = line.as_instruction() else {
                continue;
            };
            // Only these codes are linked below; skip the rest before cloning their argument
            // (IF/ENDIF/CASE... make up most lines of a large variant).
            if node.is_error || !is_link_checked_code(node.code) {
                continue;
            }
            (fl.line_position(line_idx), node.code, node.arg.get().cloned())
        };

        let Some(arg) = arg_opt else {
            continue;
        };

        match code {
            FunctionCode::GOTO | FunctionCode::TRYGOTO | FunctionCode::TRYCGOTO => {
                if let InstructionArg::Goto {
                    label,
                    is_form: false,
                } = arg
                    && let Expr::Str(target_name) = *label
                {
                    let target_key = idents.norm_func(&target_name);
                    if let Some(&target_idx) = goto_map.as_ref().and_then(|labels| labels.get(&target_key)) {
                        let target_ok = !program.labels[label_id.0]
                            .lines
                            .get(target_idx)
                            .is_some_and(|l| l.is_error());
                        if let Some(node) =
                            program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.set_jump_to_line(Some(target_idx));
                            if drop_linked_goto_arg && target_ok {
                                node.arg.set(InstructionArg::Void);
                            }
                        }
                    } else if code == FunctionCode::GOTO {
                        let msg = format!("ジャンプ先ラベル\"${target_name}\"が見つかりません");
                        diag.warn(&msg, Some(pos), WarningLevel::Error);
                        if let Some(node) =
                            program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.mark_error(msg);
                        }
                    }
                }
            }
            FunctionCode::RETURNF => {
                let Some(expected_ty) = method_ret_type else {
                    let msg = "#FUNCTION指定のない関数でRETURNFが使用されています";
                    diag.warn(msg, Some(pos), WarningLevel::Error);
                    if let Some(node) =
                        program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                    {
                        node.mark_error(msg);
                    }
                    continue;
                };
                if let InstructionArg::ReturnF(Some(expr)) = &arg
                    && expr.value_type() != expected_ty
                {
                    let msg = format!(
                        "RETURNFの戻り値の型が関数の型({expected_ty:?})と一致しません"
                    );
                    diag.warn(&msg, Some(pos), WarningLevel::Error);
                    if let Some(node) =
                        program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                    {
                        node.mark_error(msg);
                    }
                }
            }
            FunctionCode::CALLEVENT => {
                if let InstructionArg::CallEvent { sub_name } = &arg {
                    let key = idents.norm_func(sub_name);
                    if program.event_labels.contains_key(&key) {
                        if let Some(node) =
                            program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.set_jump_to_event(Some(key));
                        }
                    } else if !idents.is_event_label_name(sub_name) {
                        let msg =
                            format!("CALLEVENTの対象\"{sub_name}\"はイベント関数ではありません");
                        diag.warn(&msg, Some(pos), WarningLevel::Error);
                        if let Some(node) =
                            program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.mark_error(msg);
                        }
                    }
                }
            }
            FunctionCode::CALL
            | FunctionCode::JUMP
            | FunctionCode::TRYCALL
            | FunctionCode::TRYJUMP
            | FunctionCode::TRYCCALL
            | FunctionCode::TRYCJUMP
            | FunctionCode::CALLF
            | FunctionCode::TRYCALLF => {
                let is_callf = matches!(code, FunctionCode::CALLF | FunctionCode::TRYCALLF);
                if let InstructionArg::Call(call_arg) = &arg
                    && !call_arg.is_form
                    && let Expr::Str(target_name) = &call_arg.name
                {
                    let args = &call_arg.args;
                    let key = idents.norm_func(target_name);
                    if let Some(target_id) = program.non_event_labels.get(&key).copied() {
                        let target_fn = &program.labels[target_id.0];
                        let is_target_method = target_fn.method_return_type.is_some();
                        if is_callf && !is_target_method {
                            let msg = format!(
                                "{}の対象@{target_name}が#FUNCTION/#FUNCTIONS関数ではありません",
                                code.canonical_name()
                            );
                            diag.warn(&msg, Some(pos), WarningLevel::Error);
                            if let Some(node) =
                                program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                            {
                                node.mark_error(msg);
                            }
                            continue;
                        }
                        if !is_callf && is_target_method {
                            let msg = format!(
                                "関数@{target_name}は#FUNCTION指定されているためCALLでは呼び出せません"
                            );
                            diag.warn(&msg, Some(pos), WarningLevel::Error);
                            if let Some(node) =
                                program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                            {
                                node.mark_error(msg);
                            }
                            continue;
                        }
                        if !target_fn.is_error {
                            match convert_call_args(&target_fn.params, args, target_name, config) {
                                Ok(converted) => {
                                    if let Some(node) = program.labels[label_id.0].lines[line_idx]
                                        .as_instruction_mut()
                                    {
                                        node.set_jump_to_label(Some(target_id));
                                        if let Some(InstructionArg::Call(call_mut)) =
                                            node.arg.get_mut()
                                        {
                                            call_mut.converted = Some(converted);
                                            if !is_callf {
                                                call_mut.args = Box::new([]);
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    diag.warn(&msg, Some(pos), WarningLevel::Error);
                                    if let Some(node) = program.labels[label_id.0].lines[line_idx]
                                        .as_instruction_mut()
                                    {
                                        node.mark_error(msg);
                                    }
                                }
                            }
                        } else if let Some(node) =
                            program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.set_jump_to_label(Some(target_id));
                        }
                    } else if !is_callf
                        && config.compati_call_event
                        && program.event_labels.contains_key(&key)
                    {
                        if let Some(node) =
                            program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.set_jump_to_event(Some(key));
                        }
                    } else if !code.is_try() {
                        warn_with_flag(
                            diag,
                            config.function_not_found_warning,
                            format!("呼び出し先関数@{target_name}が見つかりません"),
                            pos,
                        );
                    }
                }
            }
            FunctionCode::FUNC => {
                if let InstructionArg::Call(call_arg) = &arg
                    && let Expr::StrForm(sf) = &call_arg.name
                    && sf.parts.is_empty()
                {
                    let args = &call_arg.args;
                    let target_name = sf.literals.join("");
                    let key = idents.norm_func(&target_name);
                    if let Some(target_id) = program.non_event_labels.get(&key).copied() {
                        let target_fn = &program.labels[target_id.0];
                        if target_fn.method_return_type.is_none()
                            && !target_fn.is_error
                            && let Ok(converted) =
                                convert_call_args(&target_fn.params, args, &target_name, config)
                            && let Some(node) =
                                program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                        {
                            node.set_jump_to_label(Some(target_id));
                            if let Some(InstructionArg::Call(call_mut)) = node.arg.get_mut() {
                                call_mut.converted = Some(converted);
                                call_mut.args = Box::new([]);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn warn_with_flag(
    diag: &mut DiagnosticSink,
    flag: DisplayWarningFlag,
    msg: String,
    pos: ScriptPosition,
) {
    match flag {
        DisplayWarningFlag::Ignore => {}
        DisplayWarningFlag::Later | DisplayWarningFlag::Once | DisplayWarningFlag::Display => {
            diag.warn(msg, Some(pos), WarningLevel::Warn);
        }
    }
}
