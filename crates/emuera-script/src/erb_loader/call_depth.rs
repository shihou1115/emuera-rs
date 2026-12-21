use crate::argument::{CallArgValue, InstructionArg};
use crate::ast::{CaseExpr, Expr, StrFormExpr, StrFormPart, VariableRef};
use crate::program::{LabelId, Program};
use emuera_core::{Config, DiagnosticSink, DisplayWarningFlag};
use std::collections::VecDeque;
use crate::ident::IdentifierDictionary;
use super::control_flow::warn_with_flag;

pub(super) fn compute_call_depth_and_warn(
    program: &mut Program,
    config: &Config,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    use_call_form: bool,
    extra_user_calls: &[Vec<String>],
) {
    let mut queue: VecDeque<LabelId> = VecDeque::new();
    for label in &mut program.labels {
        if !label.is_error && !label.is_overloaded && (label.is_system || label.is_event) {
            label.set_depth(Some(0));
            label.is_called = true;
            queue.push_back(label.id);
        }
    }

    while let Some(caller_id) = queue.pop_front() {
        let caller_depth = program.labels[caller_id.0].depth().unwrap_or(0);
        let mut outgoing: Vec<LabelId> = Vec::new();
        let mut user_call_names: Vec<String> = extra_user_calls
            .get(caller_id.0)
            .cloned()
            .unwrap_or_default();

        for line in &program.labels[caller_id.0].lines {
            let Some(node) = line.as_instruction() else {
                continue;
            };
            if let Some(target_id) = node.jump_to_label() {
                outgoing.push(target_id);
            }
            if let Some(event_key) = node.jump_to_event()
                && let Some(bucket) = program.event_labels.get(event_key)
            {
                outgoing.extend(bucket.ordered_labels());
            }
            if let Some(arg) = node.arg.get() {
                collect_arg_user_calls(arg, &mut user_call_names);
            }
        }

        for name_key in user_call_names {
            let norm = idents.norm_func(&name_key);
            if let Some(target_id) = program.non_event_labels.get(&norm).copied() {
                outgoing.push(target_id);
            }
        }

        for target_id in outgoing {
            let target = &mut program.labels[target_id.0];
            target.is_called = true;
            if target.depth().is_none() {
                target.set_depth(Some(caller_depth + 1));
                queue.push_back(target_id);
            }
        }
    }

    if !use_call_form
        && !config.ignore_uncalled_function
        && config.function_not_called_warning != DisplayWarningFlag::Ignore
    {
        for label in &program.labels {
            if !label.is_error
                && !label.is_overloaded
                && !label.is_system
                && !label.is_event
                && !label.is_called
            {
                warn_with_flag(
                    diag,
                    config.function_not_called_warning,
                    format!("関数@{}は一度も呼び出されていません", label.name),
                    label.position.to_position(),
                );
            }
        }
    }
}

fn collect_var_user_calls(v: &VariableRef, out: &mut Vec<String>) {
    for a in &v.args {
        collect_expr_user_calls(a, out);
    }
}

fn collect_form_user_calls(sf: &StrFormExpr, out: &mut Vec<String>) {
    for part in &sf.parts {
        match part {
            StrFormPart::IntExpr { expr, width, .. }
            | StrFormPart::StrExpr { expr, width, .. } => {
                collect_expr_user_calls(expr, out);
                if let Some(w) = width {
                    collect_expr_user_calls(w, out);
                }
            }
            StrFormPart::Ternary { cond, left, right } => {
                collect_expr_user_calls(cond, out);
                collect_form_user_calls(left, out);
                collect_form_user_calls(right, out);
            }
            StrFormPart::TripleSymbol(_) => {}
        }
    }
}

fn collect_expr_user_calls(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::UserCall(u) => {
            out.push(u.name.to_string());
            for a in u.args.iter().flatten() {
                collect_expr_user_calls(a, out);
            }
        }
        Expr::BuiltinCall { args, .. } => {
            for a in args.iter().flatten() {
                collect_expr_user_calls(a, out);
            }
        }
        Expr::Var(v) => collect_var_user_calls(v, out),
        Expr::StrForm(sf) => collect_form_user_calls(sf, out),
        Expr::Unary { operand, .. } | Expr::UnaryAfter { operand, .. } => {
            collect_expr_user_calls(operand, out);
        }
        Expr::Binary { lhs, rhs, .. } => {
            collect_expr_user_calls(lhs, out);
            collect_expr_user_calls(rhs, out);
        }
        Expr::Ternary(t) => {
            collect_expr_user_calls(&t.cond, out);
            collect_expr_user_calls(&t.then_expr, out);
            collect_expr_user_calls(&t.else_expr, out);
        }
        Expr::VarStrArg { str_expr, .. } => collect_expr_user_calls(str_expr, out),
        Expr::ErdStrArg(e) => collect_expr_user_calls(&e.str_expr, out),
        Expr::Int(_) | Expr::Str(_) | Expr::Null => {}
    }
}

pub(super) fn collect_arg_user_calls(arg: &InstructionArg, out: &mut Vec<String>) {
    match arg {
        InstructionArg::Void
        | InstructionArg::RawStr(_)
        | InstructionArg::CallEvent { .. }
        | InstructionArg::ColorByName(_)
        | InstructionArg::Alignment(_) => {}
        InstructionArg::Int(e)
        | InstructionArg::Str(e)
        | InstructionArg::MethodExpr(e)
        | InstructionArg::SelectCase(e) => collect_expr_user_calls(e, out),
        InstructionArg::OptInt(Some(e))
        | InstructionArg::OptStr(Some(e))
        | InstructionArg::ReturnF(Some(e)) => collect_expr_user_calls(e, out),
        InstructionArg::StrOptInt(a) => {
            a.text
                .iter()
                .chain(a.int.iter())
                .for_each(|e| collect_expr_user_calls(e, out));
        }
        InstructionArg::OptionalVar(Some(v)) => collect_var_user_calls(v, out),
        InstructionArg::OptInt(None)
        | InstructionArg::OptionalVar(None)
        | InstructionArg::OptStr(None)
        | InstructionArg::ReturnF(None) => {}
        InstructionArg::PrintImg(a) => {
            for e in a.srcs.iter().chain(&a.dims) {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::IntVec(v) | InstructionArg::Return(v) => {
            for e in v {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::StrForm(sf) => collect_form_user_calls(sf, out),
        InstructionArg::ReturnForm(v) => {
            for sf in v {
                collect_form_user_calls(sf, out);
            }
        }
        InstructionArg::Set(a) => {
            collect_var_user_calls(&a.lhs, out);
            for e in &a.rhs {
                collect_expr_user_calls(e, out);
            }
            if let Some(sf) = &a.raw_str {
                collect_form_user_calls(sf, out);
            }
        }
        InstructionArg::Call(a) => {
            collect_expr_user_calls(&a.name, out);
            for arg_expr in a.args.iter().flatten() {
                collect_expr_user_calls(arg_expr, out);
            }
            if let Some(conv) = &a.converted {
                for val in &conv.values {
                    match val {
                        CallArgValue::Expr(e) | CallArgValue::AutoToStr(e) => {
                            collect_expr_user_calls(e, out);
                        }
                        CallArgValue::RefVar(v) => collect_var_user_calls(v, out),
                        CallArgValue::DefaultInt(_) | CallArgValue::DefaultStr(_) => {}
                    }
                }
            }
        }
        InstructionArg::Goto { label, .. } => collect_expr_user_calls(label, out),
        InstructionArg::PrintV(items) => {
            for it in items {
                if let crate::argument::PrintVItem::Expr(e) = it {
                    collect_expr_user_calls(e, out);
                }
            }
        }
        InstructionArg::PrintButton(a) => {
            collect_expr_user_calls(&a.text, out);
            collect_expr_user_calls(&a.val, out);
        }
        InstructionArg::Times(a) => collect_var_user_calls(&a.var, out),
        InstructionArg::StrData(var) => collect_var_user_calls(var, out),
        InstructionArg::PrintData(Some(var)) => collect_var_user_calls(var, out),
        InstructionArg::PrintData(None) => {}
        InstructionArg::Bar(a) => {
            collect_expr_user_calls(&a.val, out);
            collect_expr_user_calls(&a.max, out);
            collect_expr_user_calls(&a.width, out);
        }
        InstructionArg::Swap(a) => {
            collect_var_user_calls(&a.lhs, out);
            collect_var_user_calls(&a.rhs, out);
        }
        InstructionArg::BitOp(a) => {
            collect_var_user_calls(&a.var, out);
            for b in &a.bits {
                collect_expr_user_calls(b, out);
            }
        }
        InstructionArg::VarSet(a) => {
            collect_var_user_calls(&a.var, out);
            for e in [&a.val, &a.start, &a.end].into_iter().flatten() {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::CVarSet(a) => {
            collect_var_user_calls(&a.var, out);
            for e in [&a.index, &a.val, &a.start, &a.end].into_iter().flatten() {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::ArrayShift(a) => {
            collect_var_user_calls(&a.var, out);
            collect_expr_user_calls(&a.shift, out);
            collect_expr_user_calls(&a.fill, out);
            for e in [&a.start, &a.count].into_iter().flatten() {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::ArrayRemove(a) => {
            collect_var_user_calls(&a.var, out);
            collect_expr_user_calls(&a.start, out);
            collect_expr_user_calls(&a.count, out);
        }
        InstructionArg::ArraySort(a) => {
            collect_var_user_calls(&a.var, out);
            for e in [&a.start, &a.count, &a.locale].into_iter().flatten() {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::MatchAll(a) => {
            collect_var_user_calls(&a.var, out);
            collect_expr_user_calls(&a.value, out);
            for e in [&a.start, &a.end].into_iter().flatten() {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::ArrayCopy(a) => {
            collect_expr_user_calls(&a.src, out);
            collect_expr_user_calls(&a.dst, out);
        }
        InstructionArg::Split(a) => {
            collect_expr_user_calls(&a.src, out);
            collect_expr_user_calls(&a.sep, out);
            collect_var_user_calls(&a.dst, out);
            if let Some(cv) = &a.count_var {
                collect_var_user_calls(cv, out);
            }
        }
        InstructionArg::HtmlTagSplit(a) => {
            collect_expr_user_calls(&a.src, out);
            if let Some(dst) = &a.dst {
                collect_var_user_calls(dst, out);
            }
            if let Some(cv) = &a.count_var {
                collect_var_user_calls(cv, out);
            }
        }
        InstructionArg::HtmlPrint(a) => {
            collect_expr_user_calls(&a.html, out);
            if let Some(nn) = &a.no_newline {
                collect_expr_user_calls(nn, out);
            }
        }
        InstructionArg::SortChara(a) => {
            if let Some((var, _)) = &a.sort_key {
                collect_var_user_calls(var, out);
            }
        }
        InstructionArg::For(a) => {
            collect_var_user_calls(&a.var, out);
            collect_expr_user_calls(&a.start, out);
            collect_expr_user_calls(&a.end, out);
            if let Some(e) = &a.step {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::Case(cases) => {
            for c in cases {
                match c {
                    CaseExpr::Normal(e) => collect_expr_user_calls(e, out),
                    CaseExpr::To { left, right } => {
                        collect_expr_user_calls(left, out);
                        collect_expr_user_calls(right, out);
                    }
                    CaseExpr::Is { rhs, .. } => collect_expr_user_calls(rhs, out),
                }
            }
        }
        InstructionArg::Input(a) => {
            for expr in [&a.default_val, &a.mouse, &a.can_skip].into_iter().flatten() {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::TInput(a) => {
            collect_expr_user_calls(&a.timeout, out);
            collect_expr_user_calls(&a.default_val, out);
            collect_expr_user_calls(&a.disp_time, out);
            for expr in [&a.timeout_msg, &a.mouse, &a.can_skip]
                .into_iter()
                .flatten()
            {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::BgImage(a) => {
            collect_expr_user_calls(&a.sprite, out);
            for expr in [&a.depth, &a.opacity].into_iter().flatten() {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::TWait(a) => {
            collect_expr_user_calls(&a.time, out);
            collect_expr_user_calls(&a.force, out);
        }
        InstructionArg::Color { args } => {
            for e in args {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::TooltipColor(a) => {
            collect_expr_user_calls(&a.fg, out);
            collect_expr_user_calls(&a.bg, out);
        }
        InstructionArg::SaveData(a) => {
            collect_expr_user_calls(&a.slot, out);
            collect_expr_user_calls(&a.desc, out);
        }
        InstructionArg::SaveChara(a) => {
            collect_expr_user_calls(&a.filename, out);
            collect_expr_user_calls(&a.desc, out);
            for e in &a.charas {
                collect_expr_user_calls(e, out);
            }
        }
        InstructionArg::SaveVar(a) => {
            collect_expr_user_calls(&a.filename, out);
            collect_expr_user_calls(&a.desc, out);
            for v in &a.vars {
                collect_var_user_calls(v, out);
            }
        }
        InstructionArg::Ref(a) => {
            collect_var_user_calls(&a.dst, out);
            match &a.src {
                crate::argument::RefSource::Var(v) => collect_var_user_calls(v, out),
                crate::argument::RefSource::Name(e) => collect_expr_user_calls(e, out),
            }
        }
        InstructionArg::Power(a) => {
            collect_var_user_calls(&a.dst, out);
            collect_expr_user_calls(&a.base, out);
            collect_expr_user_calls(&a.exp, out);
        }
        InstructionArg::LlmRequest(a) => {
            collect_expr_user_calls(&a.prompt, out);
            for expr in [&a.schema, &a.system, &a.max_tokens, &a.profile, &a.thread]
                .into_iter()
                .flatten()
            {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmHistoryAdd(a) => {
            for expr in [&a.thread, &a.role, &a.text] {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmHistoryClear(a) => {
            if let Some(expr) = &a.thread {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmHistoryPop(a) => {
            collect_expr_user_calls(&a.thread, out);
            if let Some(expr) = &a.count {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::DtColumnOptions(a) => {
            collect_expr_user_calls(&a.dt, out);
            collect_expr_user_calls(&a.column, out);
            for (_, expr) in &a.options {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmMemAdd(a) => {
            collect_expr_user_calls(&a.key, out);
            collect_expr_user_calls(&a.text, out);
            if let Some(expr) = &a.importance {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmMemDelete(a) => {
            collect_expr_user_calls(&a.key, out);
        }
        InstructionArg::LlmMemClear(a) => {
            if let Some(expr) = &a.scope {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmMemSearch(a) => {
            collect_expr_user_calls(&a.query, out);
            for expr in [&a.top_k, &a.scope].into_iter().flatten() {
                collect_expr_user_calls(expr, out);
            }
        }
        InstructionArg::LlmImage(a) => {
            collect_expr_user_calls(&a.prompt, out);
            collect_expr_user_calls(&a.gid, out);
            for expr in [&a.sprite_name, &a.negative, &a.width, &a.height, &a.seed]
                .into_iter()
                .flatten()
            {
                collect_expr_user_calls(expr, out);
            }
        }
    }
}
