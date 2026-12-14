use crate::argument::{CallArgBindings, InstructionArg, call_arg_bindings};
use crate::ast::Expr;
use crate::instruction::{FunctionCode, match_close_name};
use crate::program::{FunctionLabel, LabelId, LineKind, Program};
use emuera_core::{Config, DiagnosticSink, DisplayWarningFlag, ScriptPosition, WarningLevel};
use crate::ident::IdentifierDictionary;
use crate::value::ValueType;

#[derive(Debug)]
struct NestFrame {
    open_idx: usize,
    code: FunctionCode,
    branches: Vec<usize>,
    in_else_or_catch: bool,
    has_case: bool,
    /// DATA / DATAFORM / closed DATALIST entries directly inside a PRINTDATA / STRDATA.
    data_count: usize,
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
                    // C# SIF_Instruction.SetJumpTo reports on (and marks) the SIF line.
                    let msg = "SIF文の次の行をラベル行にすることはできません";
                    let sif_pos = ScriptPosition::new(file.clone(), fl.lines[sif_idx].line_no);
                    diag.warn(msg, Some(sif_pos), WarningLevel::Error);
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
                        "{}命令は#FUNCTION中で使うことはできません",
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
                        // C# SIF_Instruction.SetJumpTo reports on (and marks) the SIF line.
                        let msg = format!(
                            "SIF文の次の行を{}文にすることはできません",
                            code.canonical_name()
                        );
                        let sif_pos = ScriptPosition::new(file.clone(), fl.lines[sif_idx].line_no);
                        diag.warn(&msg, Some(sif_pos), WarningLevel::Error);
                        if let Some(n) = fl.lines[sif_idx].as_instruction_mut() {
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

                if code == FunctionCode::NOSKIP
                    && stack.iter().any(|f| f.code == FunctionCode::NOSKIP)
                {
                    // C# ErbLoader: a nested NOSKIP is an error and is not pushed.
                    let msg = "NOSKIP系命令が入れ子にされています";
                    diag.warn(msg, Some(pos()), WarningLevel::Error);
                    if let Some(n) = fl.lines[idx].as_instruction_mut() {
                        n.mark_error(msg);
                    }
                    continue;
                }

                if code == FunctionCode::DATALIST
                    && !stack.last().is_some_and(|f| f.code.is_data_container())
                {
                    // C# ErbLoader: DATALIST needs an enclosing PRINTDATA/STRDATA.
                    let msg = "対応するPRINTDATA系命令のないDATALISTです";
                    diag.warn(msg, Some(pos()), WarningLevel::Error);
                    if let Some(n) = fl.lines[idx].as_instruction_mut() {
                        n.mark_error(msg);
                    }
                    continue;
                }

                if code == FunctionCode::REPEAT {
                    // C# ErbLoader warns once for every enclosing REPEAT (they share COUNT).
                    for _ in stack.iter().filter(|f| f.code == FunctionCode::REPEAT) {
                        diag.warn(
                            "REPEAT文が入れ子にされています（無限ループの恐れがあります）",
                            Some(pos()),
                            WarningLevel::Warn,
                        );
                    }
                }
                if matches!(code, FunctionCode::DATA | FunctionCode::DATAFORM)
                    && let Some(top) = stack.last_mut()
                    && top.code.is_data_container()
                {
                    top.data_count += 1;
                }

                if code.is_block_opener() {
                    stack.push(NestFrame {
                        open_idx: idx,
                        code,
                        branches: vec![idx],
                        in_else_or_catch: false,
                        has_case: false,
                        data_count: 0,
                    });
                    continue;
                }

                match code {
                    FunctionCode::ELSE | FunctionCode::ELSEIF => {
                        if let Some(top) = stack.last_mut()
                            && top.code == FunctionCode::IF
                        {
                            // C# ErbLoader: a branch after ELSE is only a level-1 warning and is
                            // still added (it can never be reached).
                            if top.in_else_or_catch {
                                let msg = format!(
                                    "ELSE文より後で{}文が使われました",
                                    code.canonical_name()
                                );
                                diag.warn(&msg, Some(pos()), WarningLevel::Warn);
                            }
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
                        } else {
                            let msg = format!("IF～ENDIFの外で{}文が使われました", code.canonical_name());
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
                            let msg = "対応するIFの無いENDIF文です";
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
                                    "CASEELSE文より後で{}文が使われました",
                                    code.canonical_name()
                                );
                                diag.warn(&msg, Some(pos()), WarningLevel::Warn);
                            }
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
                        } else {
                            let msg = format!(
                                "SELECTCASE～ENDSELECTの外で{}文が使われました",
                                code.canonical_name()
                            );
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
                            let msg = "対応するSELECTCASEの無いENDSELECT文です";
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
                                // C# ErbLoader: "対応する{parent}の無い{name}文です".
                                "対応する{}の無い{}文です",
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
                            // C# ErbLoader.cs:1051 wording.
                            let msg = format!(
                                "REPEAT, FOR, WHILE, DOの中以外で{}文が使われました",
                                code.canonical_name()
                            );
                            diag.warn(&msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::CATCH => {
                        // C# pops the TRYC line, points it at this CATCH and pushes the CATCH,
                        // which ENDCATCH then closes.
                        if let Some(top) = stack.last()
                            && top.code.is_try_c()
                        {
                            let frame = stack.pop().unwrap();
                            if let Some(tn) = fl.lines[frame.open_idx].as_instruction_mut() {
                                tn.set_jump_to_end(Some(idx));
                            }
                            stack.push(NestFrame {
                                open_idx: idx,
                                code,
                                branches: vec![idx],
                                in_else_or_catch: false,
                                has_case: false,
                                data_count: 0,
                            });
                        } else {
                            let msg = "対応するTRYC系命令がありません";
                            diag.warn(msg, Some(pos()), WarningLevel::Error);
                            if let Some(n) = fl.lines[idx].as_instruction_mut() {
                                n.mark_error(msg);
                            }
                        }
                    }
                    FunctionCode::ENDCATCH => {
                        if let Some(top) = stack.last()
                            && top.code == FunctionCode::CATCH
                        {
                            let frame = stack.pop().unwrap();
                            for b in frame.branches {
                                if let Some(bn) = fl.lines[b].as_instruction_mut() {
                                    bn.set_jump_to_end(Some(idx));
                                }
                            }
                        } else {
                            let msg = "対応するCATCHのないENDCATCHです";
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
                            let msg = "対応するNOSKIP系命令のないENDNOSKIPです";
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
                            if let Some(parent) = stack.last_mut()
                                && parent.code.is_data_container()
                            {
                                parent.data_count += 1;
                            }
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
                            if frame.data_count == 0 {
                                let msg = format!(
                                    "{}命令に表示データがありません（この命令は無視されます）",
                                    frame.code.canonical_name()
                                );
                                diag.warn(&msg, Some(pos()), WarningLevel::Warn);
                            }
                            if let Some(open_node) = fl.lines[frame.open_idx].as_instruction_mut()
                            {
                                open_node.set_jump_to_line(Some(idx));
                                open_node.set_jump_to_end(Some(idx));
                            }
                        } else {
                            let msg = "対応するPRINTDATA系命令もしくはSTRDATAのないENDDATAです";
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
                            let msg = "対応するTRYCALLLIST系命令のないENDFUNCです";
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
                                "対応するPRINTDATA系命令のない{}です",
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
                            let msg = "対応するTRYCALLLIST系命令のないFUNCです";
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
        let msg = "SIF文の次の行がありません";
        diag.warn(msg, Some(pos), WarningLevel::Error);
        if let Some(n) = fl.lines[sif_idx].as_instruction_mut() {
            n.mark_error(msg);
        }
    }

    // C# pops the nest stack, so the innermost unclosed block is reported first.
    for unclosed in stack.into_iter().rev() {
        let pos = fl.pos_for_line(fl.lines[unclosed.open_idx].line_no);
        let closer = match_close_name(unclosed.code);
        let msg = format!(
            "{}に対応する{}が見つかりません",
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
    for line_idx in 0..program.labels[label_id.0].lines.len() {
        // Decide from borrowed arguments first: cloning each linked argument to edit the line
        // afterwards was most of this pass.
        let Some(link) = link_of(program, label_id, line_idx, config, idents, drop_linked_goto_arg) else {
            continue;
        };
        let fl = &mut program.labels[label_id.0];
        let pos = matches!(link, Link::Error(_) | Link::NotFound(_)).then(|| fl.line_position(line_idx));
        let Some(node) = fl.lines[line_idx].as_instruction_mut() else { continue };
        match link {
            Link::Line { target, drop_arg } => {
                node.set_jump_to_line(Some(target));
                if drop_arg {
                    node.arg.set(InstructionArg::Void);
                }
            }
            Link::Label { target, bindings, clear_args } => {
                node.set_jump_to_label(Some(target));
                if let Some(bindings) = bindings
                    && let Some(InstructionArg::Call(call)) = node.arg.get_mut()
                {
                    call.converted = Some(if clear_args {
                        bindings.bind_moved(std::mem::take(&mut call.args))
                    } else {
                        bindings.bind_cloned(&call.args)
                    });
                }
            }
            Link::Event(key) => node.set_jump_to_event(Some(key)),
            Link::Error(msg) => {
                diag.warn(&msg, pos, WarningLevel::Error);
                node.mark_error(msg);
            }
            Link::NotFound(msg) => {
                // C# ErbLoader.printFunctionNotFoundWarning: the line becomes an error line
                // (level 2); FunctionNotFoundWarning only controls whether it is displayed.
                // CALLF reports through ParserMediator.Warn directly, ignoring the flag.
                if let Some(pos) = pos
                    && (node.code == FunctionCode::CALLF
                        || !matches!(config.function_not_found_warning, DisplayWarningFlag::Ignore))
                {
                    diag.warn(&msg, Some(pos), WarningLevel::Error);
                }
                node.mark_error(msg);
            }
        }
    }
}

/// What [`set_jump_to_label`] does to one line.
enum Link {
    /// `GOTO` to a `$label` line, dropping the argument once linked.
    Line { target: usize, drop_arg: bool },
    /// Call of a non-event function, whose converted arguments replace the call arguments
    /// (`clear_args`) or sit beside them.
    Label { target: LabelId, bindings: Option<CallArgBindings>, clear_args: bool },
    Event(String),
    /// Marks the line as an error.
    Error(String),
    /// A warning according to `FunctionNotFoundWarning`.
    NotFound(String),
}

fn link_of(
    program: &Program,
    label_id: LabelId,
    line_idx: usize,
    config: &Config,
    idents: &IdentifierDictionary,
    drop_linked_goto_arg: bool,
) -> Option<Link> {
    let fl = &program.labels[label_id.0];
    let node = fl.lines[line_idx].as_instruction()?;
    // Only these codes are linked (IF/ENDIF/CASE... make up most lines of a large variant).
    if node.is_error || !node.code.is_link_checked() {
        return None;
    }
    let arg = node.arg.get()?;
    let code = node.code;
    match code {
        FunctionCode::GOTO | FunctionCode::TRYGOTO | FunctionCode::TRYCGOTO => {
            let InstructionArg::Goto { label, is_form: false } = arg else { return None };
            let Expr::Str(target_name) = &**label else { return None };
            let target_key = idents.norm_func(target_name);
            if let Some(&target) = fl.goto_labels().get(&target_key) {
                let target_ok = !fl.lines.get(target).is_some_and(|l| l.is_error());
                Some(Link::Line { target, drop_arg: drop_linked_goto_arg && target_ok })
            } else {
                (code == FunctionCode::GOTO)
                    .then(|| Link::Error(format!("指定されたラベル名\"${target_name}\"は現在の関数内に存在しません")))
            }
        }
        FunctionCode::RETURNF => {
            let Some(expected_ty) = fl.method_return_type else {
                return Some(Link::Error("RETURNFは#FUNCTION以外では使用できません".into()));
            };
            // C# RETURNF_Instruction.SetJumpTo checks the type only when the argument was
            // already parsed at load (ReduceArgumentOnLoad); otherwise the line just runs.
            match arg {
                InstructionArg::ReturnF(Some(expr)) if !drop_linked_goto_arg && expr.value_type() != expected_ty => {
                    Some(Link::Error(if expected_ty == ValueType::Int {
                        "#FUNCTIONで始まる関数の戻り値に文字列型が指定されました".into()
                    } else {
                        "#FUCNTIONSで始まる関数の戻り値に数値型が指定されました".into()
                    }))
                }
                _ => None,
            }
        }
        FunctionCode::CALLEVENT => {
            let InstructionArg::CallEvent { sub_name } = arg else { return None };
            let key = idents.norm_func(sub_name);
            if program.event_labels.contains_key(&key) {
                Some(Link::Event(key))
            } else {
                (!idents.is_event_label_name(sub_name))
                    .then(|| Link::Error(format!("CALLEVENTの対象\"{sub_name}\"はイベント関数ではありません")))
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
            let InstructionArg::Call(call_arg) = arg else { return None };
            let Expr::Str(target_name) = &call_arg.name else { return None };
            if call_arg.is_form {
                return None;
            }
            let key = idents.norm_func(target_name);
            if let Some(target) = program.non_event_labels.get(&key).copied() {
                let target_fn = &program.labels[target.0];
                let is_target_method = target_fn.method_return_type.is_some();
                if is_callf && !is_target_method {
                    return Some(Link::Error(format!(
                        "{}の対象@{target_name}が#FUNCTION/#FUNCTIONS関数ではありません",
                        code.canonical_name()
                    )));
                }
                if !is_callf && is_target_method {
                    return Some(Link::Error(format!(
                        "関数@{target_name}は#FUNCTION指定されているためCALLでは呼び出せません"
                    )));
                }
                if target_fn.is_error {
                    return Some(Link::Label { target, bindings: None, clear_args: false });
                }
                Some(match call_arg_bindings(&target_fn.params, &call_arg.args, target_name, config) {
                    Ok(bindings) => Link::Label { target, bindings: Some(bindings), clear_args: !is_callf },
                    Err(e) => Link::Error(e.to_string()),
                })
            } else if !is_callf && config.compati_call_event && program.event_labels.contains_key(&key) {
                Some(Link::Event(key))
            } else {
                (!code.is_try()).then(|| Link::NotFound(format!("指定された関数名\"@{target_name}\"は存在しません")))
            }
        }
        FunctionCode::FUNC => {
            let InstructionArg::Call(call_arg) = arg else { return None };
            let Expr::StrForm(sf) = &call_arg.name else { return None };
            if !sf.parts.is_empty() {
                return None;
            }
            let target_name = sf.literals.join("");
            let target = program.non_event_labels.get(&idents.norm_func(&target_name)).copied()?;
            let target_fn = &program.labels[target.0];
            if target_fn.method_return_type.is_some() || target_fn.is_error {
                return None;
            }
            let bindings = call_arg_bindings(&target_fn.params, &call_arg.args, &target_name, config).ok()?;
            Some(Link::Label { target, bindings: Some(bindings), clear_args: true })
        }
        _ => None,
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
