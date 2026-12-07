//! System flow outside script calls (`Process.SystemProc.cs`): title, BEGIN states, save/load
//! screens.
//!
//! Each [`SystemStateCode`] has one handler that runs when the call stack is empty
//! ([`ProcessState::script_end`](crate::state::ProcessState::script_end)). A handler either calls
//! the next `@LABEL` (pushing a frame, so the following steps run script lines) and returns
//! [`StepResult::Continue`], or requests input and returns [`StepResult::WaitInput`].
//!
//! Where the original keeps private `Process` fields, this port stores them in
//! [`ProcessState`](crate::state::ProcessState):
//!
//! | original            | here                                                                   |
//! |---------------------|------------------------------------------------------------------------|
//! | `isCTrain`          | `calltrain_active`                                                     |
//! | `coms.Count`        | `calltrain_count` (the commands themselves are read lazily from        |
//! |                     | `SELECTCOM:(i+1)`)                                                     |
//! | `count`             | `calltrain_index`                                                      |
//! | `skipPrint`         | `skip_disp`                                                            |
//! | `NeedWaitToEventComEnd` | `need_wait_after_eventcomend`                                      |
//! | `doTrainSelectCom`  | `train_com_index`                                                      |
//! | `page`              | `save_load_page`                                                       |
//! | `saveTarget`        | `save_target_slot`                                                     |
//! | `comAble[]`, `lastCalledComable`, `lastAddCom` | `com_able_list` = `comAble[0..n]` followed by |
//! |                     | `[lastCalledComable, lastAddCom]`                                      |
//!
//! `dataIsAvailable[]` is not stored: the availability of a slot is re-probed with
//! [`save_load::check_data`] whenever it is needed.

use crate::console::{ButtonValue, ConsoleAlign, InputType};
use crate::process::{Process, StepResult};
use crate::save_load::{self, EraDataState};
use crate::state::{PendingScriptInput, SystemStateCode};
use emuera_core::EmueraError;
use emuera_data::CsvNameTable;

type Step = Result<StepResult, EmueraError>;

/// Slot used by the automatic save (`AutoSaveIndex`).
const AUTO_SAVE_INDEX: i64 = 99;
/// Slots shown per page of the save/load screen.
const SLOTS_PER_PAGE: i64 = 20;
const INVALID_VALUE: &str = "無効な値です";

/// Runs one system-flow step when no script function is active.
pub(crate) fn run_system_step(proc: &mut Process) -> Result<StepResult, EmueraError> {
    use SystemStateCode as S;

    // An "any key" wait that a handler requested while a script frame was queued is finished
    // once we get here; discard its response.
    if matches!(
        proc.state.pending_input_kind,
        Some(PendingScriptInput::Wait)
    ) {
        proc.state.pending_input_kind = None;
        let _ = proc.take_response();
    }

    match proc.state.system_state() {
        S::TitleBegin => begin_title(proc),
        S::Openning => with_int(proc, end_openning),
        S::FirstBegin => begin_first(proc),
        S::OpenningTitleLoadgame => begin_title(proc),

        S::TrainBegin => begin_train(proc),
        S::TrainCallEventTrain => end_call_event_train(proc),
        S::TrainCallShowStatus => end_call_show_status(proc),
        S::TrainCallComAbleXX => end_call_com_able_xx(proc),
        S::TrainCallShowUserCom => end_call_show_usercom(proc),
        S::TrainWaitInput => with_int(proc, train_wait_input),
        S::TrainCallEventCom => end_event_com(proc),
        S::TrainCallComXX => end_call_com_xx(proc),
        S::TrainCallSourceCheck => end_call_source_check(proc),
        S::TrainCallEventComEnd => end_call_event_com_end(proc),
        S::TrainDoTrain => do_train(proc),

        S::AfterTrainBegin => begin_after_train(proc),

        S::AblupBegin => begin_ablup(proc),
        S::AblupCallShowJuel => end_call_show_juel(proc),
        S::AblupCallShowAblupSelect => end_call_show_ablup_select(proc),
        S::AblupWaitInput => with_int(proc, ablup_wait_input),
        S::AblupCallAblupXX => end_call_ablup_xx(proc),

        S::TurnendBegin => begin_turnend(proc),

        S::ShopBegin => begin_shop(proc),
        S::ShopCallEventShop => end_call_event_shop(proc),
        S::ShopCallShowShop => end_call_show_shop(proc),
        S::ShopWaitInput => with_int(proc, shop_wait_input),
        S::ShopCallEventBuy => end_call_event_buy(proc),

        S::SaveGameBegin => begin_save_game(proc),
        S::SaveGameWaitInput => with_int(proc, save_game_wait_input),
        S::SaveGameWaitInputOverwrite => with_int(proc, save_game_wait_input_overwrite),
        S::SaveGameCallSaveInfo => end_call_save_info(proc),

        S::LoadGameBegin => begin_load_game(proc),
        S::LoadGameWaitInput => with_int(proc, |p, r| load_game_wait_input(p, r, false)),
        S::LoadGameOpenningBegin => begin_load_game_opening(proc),
        S::LoadGameOpenningWaitInput => with_int(proc, |p, r| load_game_wait_input(p, r, true)),

        S::AutoSaveCallSaveInfo | S::AutoSaveSkipped => end_auto_save_call_save_info(proc),
        S::AutoSaveCallUniqueAutosave => end_auto_save(proc),

        S::LoadDataDataLoaded => begin_data_loaded(proc),
        S::LoadDataCallSystemLoad => end_system_load(proc),
        S::LoadDataCallEventLoad => end_auto_save(proc),

        S::SystemReloaderb => {
            load_prev_state(proc);
            apply_pending_begin(proc)
        }
        S::Normal => {
            if proc.state.is_begun() {
                proc.state.begin();
                sync_skip(proc);
                Ok(StepResult::Continue)
            } else {
                Err(EmueraError::code("予期しないスクリプト終端です"))
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

/// `callFunction(name, force: false, isEvent)`: `true` when the label exists and was entered.
fn call(proc: &mut Process, name: &str, is_event: bool) -> Result<bool, EmueraError> {
    proc.call_system_label(name, is_event)
}

/// `callFunction(name, force: true, isEvent)`: a missing label is an error.
fn call_forced(proc: &mut Process, name: &str, is_event: bool) -> Result<(), EmueraError> {
    if call(proc, name, is_event)? {
        Ok(())
    } else {
        Err(EmueraError::code(format!(
            "関数\"@{name}\"が見つかりません"
        )))
    }
}

fn set_state(proc: &mut Process, state: SystemStateCode) {
    proc.state.set_system_state(state);
}

/// `setWaitInput`: numeric system input.
fn wait_int(proc: &mut Process) -> StepResult {
    let flow = proc.console.flow_input_state();
    if (flow.active || flow.is_str) && (flow.force_skip || (flow.can_skip && proc.console.messkip())) {
        if flow.is_str {
            proc.game.var_data.set_results(flow.def_str);
        }
        proc.state.pending_input_kind = Some(PendingScriptInput::System);
        proc.last_response = Some(crate::console::InputResponse::Int(flow.def_int));
        return StepResult::Continue;
    }
    let mut req = proc.new_request(if flow.is_str { InputType::StrValue } else { InputType::IntValue });
    req.has_def_value = flow.active;
    req.def_int_value = flow.def_int;
    req.def_str_value = flow.def_str;
    req.mouse_input = flow.mouse_input;
    proc.request_system_input(req)
}

/// `setWait` (`ReadAnyKey`). Deliberately not registered in `pending_input_kind`: a frame may
/// already be queued behind it and the script engine must not mistake it for a `WAIT` line.
fn wait_any_key(proc: &mut Process) -> StepResult {
    let req = proc.new_request(InputType::AnyKey);
    StepResult::WaitInput(req)
}

/// Consumes the answer of a pending system input.
fn take_system_int(proc: &mut Process) -> Option<i64> {
    proc.state.pending_input_kind = None;
    use crate::console::InputResponse;
    let flow = proc.console.flow_input_state();
    match proc.take_response()? {
        InputResponse::Int(value) => Some(value),
        InputResponse::IntMouse { value, mouse_button, modifiers } => {
            crate::process::store_mouse_input(&mut proc.game.var_data, mouse_button, modifiers);
            Some(value)
        }
        InputResponse::Str(value) if flow.is_str => {
            proc.game.var_data.set_results(value);
            Some(flow.def_int)
        }
        InputResponse::StrMouse { value, mouse_button, modifiers } if flow.is_str => {
            proc.game.var_data.set_results(value);
            crate::process::store_mouse_input(&mut proc.game.var_data, mouse_button, modifiers);
            Some(flow.def_int)
        }
        _ => None,
    }
}

/// Runs `f` with the answer of the pending system input; asks again when there is none.
fn with_int(proc: &mut Process, f: impl FnOnce(&mut Process, i64) -> Step) -> Step {
    match take_system_int(proc) {
        Some(r) => f(proc, r),
        None => Ok(wait_int(proc)),
    }
}

fn print_error(proc: &mut Process, message: &str) {
    proc.console.print_single_line(message);
}

/// `console.deleteLine(1); console.PrintTemporaryLine(msg);`
fn replace_last_line_with_temp(proc: &mut Process, message: &str) {
    proc.console.clear_lines(1);
    proc.console.print_temporary_line(message);
}

/// `console.LastLineIsTemporary`.
fn last_line_is_temporary(proc: &Process) -> bool {
    proc.console.last_line_is_temporary()
}

fn now_text() -> String {
    format!("{} ", chrono::Local::now().format("%Y/%m/%d %H:%M:%S"))
}

/// `loadPrevState`: abandons the current (cloned) state and goes back to the saved one.
fn load_prev_state(proc: &mut Process) {
    proc.state.clear_function_list();
    proc.state.restore_backup();
}

/// `deletePrevState`: drops the newest saved state without going back to it.
fn delete_prev_state(proc: &mut Process) {
    if proc.state.backup_depth() == 0 {
        return;
    }
    let sys = proc.state.system_state();
    proc.state.restore_backup();
    proc.state.clear_function_list();
    proc.state.current_min = 0;
    proc.state.set_current_line(None);
    proc.state.set_system_state(sys);
}

/// `deleteAllPrevState`.
fn delete_all_prev_state(proc: &mut Process) {
    while proc.state.backup_depth() > 0 {
        delete_prev_state(proc);
    }
}

fn sync_skip(proc: &mut Process) {
    proc.console.set_is_skip(proc.state.skip_print());
}

/// `ClearCommands`: ends `CALLTRAIN` mode; `true` when `@CALLTRAINEND` was entered.
fn clear_commands(proc: &mut Process) -> Result<bool, EmueraError> {
    proc.state.calltrain_active = false;
    proc.state.calltrain_count = 0;
    proc.state.calltrain_index = 0;
    proc.state.calltrain_commands.clear();
    proc.state.skip_disp = true;
    sync_skip(proc);
    call(proc, "CALLTRAINEND", false)
}

/// The common prologue "`if (isCTrain) if (ClearCommands()) return;`".
fn leave_calltrain(proc: &mut Process) -> Result<bool, EmueraError> {
    if proc.state.calltrain_active {
        return clear_commands(proc);
    }
    Ok(false)
}

fn apply_pending_begin(proc: &mut Process) -> Step {
    if proc.state.is_begun() {
        proc.state.begin();
        sync_skip(proc);
    }
    Ok(StepResult::Continue)
}

// ---------------------------------------------------------------------------------------------
// title / first
// ---------------------------------------------------------------------------------------------

fn begin_title(proc: &mut Process) -> Step {
    if leave_calltrain(proc)? {
        return Ok(StepResult::Continue);
    }
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    proc.console.reset_style();
    delete_all_prev_state(proc);
    if proc.game.diag.analysis_mode {
        proc.console
            .print_single_line("ファイル解析終了：Analysis.logに出力します");
        return Ok(StepResult::Quit);
    }
    if call(proc, "SYSTEM_TITLE", false)? {
        set_state(proc, SystemStateCode::Normal);
        return Ok(StepResult::Continue);
    }

    // default title screen
    let cfg = &proc.game.config;
    let gb = &proc.game.var_data.game_base;
    let con = &mut proc.console;
    con.draw_line(cfg);
    con.new_line();
    con.style_mut().align = ConsoleAlign::Center;
    con.print_single_line(&gb.title);
    if gb.version != 0 {
        con.print_single_line(&gb.version_text());
    }
    con.print_single_line(&gb.author);
    con.print_single_line(&format!("({})", gb.year));
    con.new_line();
    con.print_single_line(&gb.detail);
    con.style_mut().align = ConsoleAlign::Left;

    con.draw_line(cfg);
    con.new_line();
    let (s0, s1) = (
        proc.game.replace.title_menu_string0.as_str(),
        proc.game.replace.title_menu_string1.as_str(),
    );
    con.print_button(&format!("[0] {s0}"), ButtonValue::Int(0));
    con.new_line();
    con.print_button(&format!("[1] {s1}"), ButtonValue::Int(1));
    con.new_line();
    Ok(opening_input(proc))
}

/// `openingInput`.
fn opening_input(proc: &mut Process) -> StepResult {
    let req = proc.new_request(InputType::IntButton);
    set_state(proc, SystemStateCode::Openning);
    proc.request_system_input(req)
}

fn end_openning(proc: &mut Process, result: i64) -> Step {
    match result {
        0 => {
            // [0] start a new game
            let g = &mut proc.game;
            g.var_data.reset_data(&g.constant, &g.replace);
            g.var_data
                .add_character_from_csv_no(0, &g.constant, &g.replace);
            let default_character = g.var_data.game_base.default_character;
            if default_character > 0 {
                g.var_data
                    .add_character_from_csv_no(default_character, &g.constant, &g.replace);
            }
            proc.state.reset_static_privates();
            proc.console.draw_line(&proc.game.config);
            proc.console.new_line();
            begin_first(proc)
        }
        1 => {
            if call(proc, "TITLE_LOADGAME", false)? {
                set_state(proc, SystemStateCode::OpenningTitleLoadgame);
                Ok(StepResult::Continue)
            } else {
                begin_load_game_opening(proc)
            }
        }
        _ => {
            replace_last_line_with_temp(proc, INVALID_VALUE);
            Ok(opening_input(proc))
        }
    }
}

fn begin_first(proc: &mut Process) -> Step {
    set_state(proc, SystemStateCode::Normal);
    if leave_calltrain(proc)? {
        return Ok(StepResult::Continue);
    }
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    call_forced(proc, "EVENTFIRST", true)?;
    Ok(StepResult::Continue)
}

// ---------------------------------------------------------------------------------------------
// train
// ---------------------------------------------------------------------------------------------

fn train_names(proc: &Process) -> Vec<Option<String>> {
    proc.game
        .constant
        .csv_name_list(CsvNameTable::Train)
        .to_vec()
}

/// `getTrainComString`: `"{name}[{no,3}]"`.
fn train_com_string(name: &str, com_no: i64) -> String {
    format!("{name}[{com_no:>3}]")
}

/// `comAble` plus the walk state (`lastCalledComable`, `lastAddCom`).
fn load_com_state(proc: &Process, n: usize) -> (Vec<i64>, i64, i64) {
    let l = &proc.state.com_able_list;
    if l.len() == n + 2 {
        (l[..n].to_vec(), l[n], l[n + 1])
    } else {
        (vec![-1; n], -1, -1)
    }
}

fn store_com_state(proc: &mut Process, mut list: Vec<i64>, last_called: i64, last_add: i64) {
    list.push(last_called);
    list.push(last_add);
    proc.state.com_able_list = list;
}

/// The `idx`-th queued `CALLTRAIN` command (`coms[idx]`).
fn calltrain_command(proc: &Process, idx: usize) -> i64 {
    proc.state
        .calltrain_commands
        .get(idx)
        .copied()
        .unwrap_or(-1)
}

fn begin_train(proc: &mut Process) -> Step {
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    let g = &mut proc.game;
    g.var_data.update_in_begin_train(&g.replace);
    set_state(proc, SystemStateCode::TrainCallEventTrain);
    if !call(proc, "EVENTTRAIN", true)? {
        return end_call_event_train(proc);
    }
    Ok(StepResult::Continue)
}

fn end_call_event_train(proc: &mut Process) -> Step {
    let next = proc.game.var_data.nextcom();
    if next >= 0 {
        set_state(proc, SystemStateCode::TrainCallEventCom);
        proc.game.var_data.set_selectcom(next);
        proc.game.var_data.set_nextcom(-1);
        return call_event_com(proc);
    }
    if proc.state.calltrain_active {
        proc.state.skip_disp = true;
        sync_skip(proc);
    }
    set_state(proc, SystemStateCode::TrainCallShowStatus);
    call_forced(proc, "SHOW_STATUS", false)?;
    Ok(StepResult::Continue)
}

fn end_call_show_status(proc: &mut Process) -> Step {
    set_state(proc, SystemStateCode::TrainCallComAbleXX);
    let n = train_names(proc).len();
    store_com_state(proc, vec![-1; n], -1, -1);
    end_call_com_able_xx(proc)
}

fn print_com_choice(proc: &mut Process, names: &[Option<String>], com: i64, index: i64) {
    let name = names
        .get(com as usize)
        .and_then(|n| n.as_deref())
        .unwrap_or("");
    let text = train_com_string(name, index);
    proc.console.print_c(&text, true, &proc.game.config);
    let per_line = proc.game.config.print_c_per_line;
    if per_line > 0 && (index + 1) % i64::from(per_line) == 0 {
        proc.console.new_line();
    }
}

fn end_call_com_able_xx(proc: &mut Process) -> Step {
    let names = train_names(proc);
    let n = names.len();
    let (mut list, mut last, mut add) = load_com_state(proc, n);
    let in_ctrain = proc.state.calltrain_active;

    // Result of the previous @COM_ABLExx: RESULT == 0 only advances the displayed number.
    if last >= 0 && names.get(last as usize).is_some_and(Option::is_some) {
        add += 1;
        if proc.game.var_data.result() != 0 {
            if let Some(slot) = list.get_mut(add as usize) {
                *slot = last;
            }
            if !in_ctrain {
                print_com_choice(proc, &names, last, add);
            }
        }
    }

    loop {
        last += 1;
        if last as usize >= n {
            break;
        }
        if names[last as usize].is_none() {
            continue;
        }
        let com_name = format!("COM_ABLE{last}");
        // The walk state must be stored before the callee runs.
        store_com_state(proc, list.clone(), last, add);
        if !call(proc, &com_name, false)? {
            // No @COM_ABLExx: behaves like `RETURN 1` (or 0 by the COMABLE_DEFAULT setting).
            add += 1;
            if proc.game.replace.com_able_default == 0 {
                continue;
            }
            if let Some(slot) = list.get_mut(add as usize) {
                *slot = last;
            }
            if !in_ctrain {
                print_com_choice(proc, &names, last, add);
            }
            continue;
        }
        return Ok(StepResult::Continue);
    }

    // everything examined: SHOW_USERCOM
    if !proc.console.line_is_empty() {
        proc.console.new_line();
    }
    store_com_state(proc, list, last, add);
    set_state(proc, SystemStateCode::TrainCallShowUserCom);
    call_forced(proc, "SHOW_USERCOM", false)?;
    Ok(StepResult::Continue)
}

fn end_call_show_usercom(proc: &mut Process) -> Step {
    proc.state.skip_disp = false;
    sync_skip(proc);
    proc.game.var_data.update_after_show_usercom();
    if proc.state.calltrain_active {
        let count = proc.state.calltrain_count.max(0) as usize;
        let idx = proc.state.calltrain_index;
        if idx < count {
            let com = calltrain_command(proc, idx);
            proc.state.calltrain_index = idx + 1;
            return train_wait_input(proc, com);
        }
        // every queued command is already consumed: fall back to interactive input
        proc.state.calltrain_active = false;
        proc.state.calltrain_commands.clear();
    }
    set_state(proc, SystemStateCode::TrainWaitInput);
    Ok(wait_int(proc))
}

fn train_wait_input(proc: &mut Process, system_result: i64) -> Step {
    let n = train_names(proc).len();
    let (com_able, _, _) = load_com_state(proc, n);
    let in_ctrain = proc.state.calltrain_active;
    let mut select_com = -1;
    if !in_ctrain {
        if system_result >= 0 && (system_result as usize) < n {
            select_com = com_able[system_result as usize];
        }
    } else {
        if com_able.contains(&system_result) {
            select_com = system_result;
        }
        let msg = format!(
            "＜コマンド連続実行：{}/{}＞",
            proc.state.calltrain_index, proc.state.calltrain_count
        );
        proc.console.print_single_line(&msg);
    }
    if select_com >= 0 {
        proc.game.var_data.set_selectcom(select_com);
        call_event_com(proc)
    } else {
        if in_ctrain {
            proc.console.print_single_line("コマンドを実行できませんでした");
        }
        proc.game.var_data.set_result(system_result);
        set_state(proc, SystemStateCode::TrainCallEventComEnd);
        // everything the command needs to do happens inside @USERCOM
        call_forced(proc, "USERCOM", false)?;
        Ok(StepResult::Continue)
    }
}

fn do_train(proc: &mut Process) -> Step {
    proc.game.var_data.update_after_show_usercom();
    let com = proc.state.train_com_index as i64;
    proc.game.var_data.set_selectcom(com);
    call_event_com(proc)
}

fn call_event_com(proc: &mut Process) -> Step {
    proc.game.var_data.update_after_input_com();
    set_state(proc, SystemStateCode::TrainCallEventCom);
    if !call(proc, "EVENTCOM", true)? {
        return end_event_com(proc);
    }
    Ok(StepResult::Continue)
}

fn end_event_com(proc: &mut Process) -> Step {
    let select = proc.game.var_data.selectcom();
    set_state(proc, SystemStateCode::TrainCallComXX);
    call_forced(proc, &format!("COM{select}"), false)?;
    Ok(StepResult::Continue)
}

fn end_call_com_xx(proc: &mut Process) -> Step {
    if proc.game.var_data.result() == 0 {
        // the command failed
        return end_call_event_com_end(proc);
    }
    set_state(proc, SystemStateCode::TrainCallSourceCheck);
    call_forced(proc, "SOURCE_CHECK", false)?;
    Ok(StepResult::Continue)
}

fn end_call_source_check(proc: &mut Process) -> Step {
    proc.game.var_data.update_after_source_check();
    set_state(proc, SystemStateCode::TrainCallEventComEnd);
    // A WAIT is appended after @EVENTCOMEND unless the script waits by itself.
    proc.state.need_wait_after_eventcomend = true;
    if !call(proc, "EVENTCOMEND", true)? {
        return end_call_event_com_end(proc);
    }
    Ok(StepResult::Continue)
}

fn end_call_event_com_end(proc: &mut Process) -> Step {
    if last_line_is_temporary(proc) && !proc.state.calltrain_active {
        return end_call_show_usercom(proc);
    }
    if proc.state.calltrain_active
        && proc.state.calltrain_index as i64 >= proc.state.calltrain_count
    {
        proc.state.calltrain_active = false;
        proc.state.skip_disp = false;
        proc.state.calltrain_count = 0;
        proc.state.calltrain_index = 0;
        proc.state.calltrain_commands.clear();
        sync_skip(proc);
        if call(proc, "CALLTRAINEND", false)? {
            return Ok(StepResult::Continue);
        }
    }
    let need_wait = proc.state.need_wait_after_eventcomend;
    proc.state.need_wait_after_eventcomend = false;
    // restart from SHOW_STATUS (same as after @EVENTTRAIN)
    let r = end_call_event_train(proc)?;
    if need_wait && r == StepResult::Continue {
        return Ok(wait_any_key(proc));
    }
    Ok(r)
}

// ---------------------------------------------------------------------------------------------
// after train / ablup / turn end
// ---------------------------------------------------------------------------------------------

fn begin_after_train(proc: &mut Process) -> Step {
    if leave_calltrain(proc)? {
        return Ok(StepResult::Continue);
    }
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    set_state(proc, SystemStateCode::Normal);
    call_forced(proc, "EVENTEND", true)?;
    Ok(StepResult::Continue)
}

fn begin_ablup(proc: &mut Process) -> Step {
    if leave_calltrain(proc)? {
        return Ok(StepResult::Continue);
    }
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    set_state(proc, SystemStateCode::AblupCallShowJuel);
    call_forced(proc, "SHOW_JUEL", false)?;
    Ok(StepResult::Continue)
}

fn end_call_show_juel(proc: &mut Process) -> Step {
    set_state(proc, SystemStateCode::AblupCallShowAblupSelect);
    call_forced(proc, "SHOW_ABLUP_SELECT", false)?;
    Ok(StepResult::Continue)
}

fn end_call_show_ablup_select(proc: &mut Process) -> Step {
    set_state(proc, SystemStateCode::AblupWaitInput);
    Ok(wait_int(proc))
}

fn ablup_wait_input(proc: &mut Process, result: i64) -> Step {
    // Below 100 @ABLUPxx is used (never @USERABLUP) even when it is not defined, so that
    // abilities such as [99] can be implemented.
    if (0..100).contains(&result) {
        set_state(proc, SystemStateCode::AblupCallAblupXX);
        if !call(proc, &format!("ABLUP{result}"), false)? {
            replace_last_line_with_temp(proc, INVALID_VALUE);
            return end_call_show_ablup_select(proc);
        }
    } else {
        proc.game.var_data.set_result(result);
        set_state(proc, SystemStateCode::AblupCallAblupXX);
        call_forced(proc, "USERABLUP", false)?;
    }
    Ok(StepResult::Continue)
}

fn end_call_ablup_xx(proc: &mut Process) -> Step {
    if last_line_is_temporary(proc) {
        return end_call_show_ablup_select(proc);
    }
    begin_ablup(proc)
}

fn begin_turnend(proc: &mut Process) -> Step {
    if leave_calltrain(proc)? {
        return Ok(StepResult::Continue);
    }
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    call_forced(proc, "EVENTTURNEND", true)?;
    set_state(proc, SystemStateCode::Normal);
    Ok(StepResult::Continue)
}

// ---------------------------------------------------------------------------------------------
// shop and auto save
// ---------------------------------------------------------------------------------------------

fn begin_shop(proc: &mut Process) -> Step {
    if leave_calltrain(proc)? {
        return Ok(StepResult::Continue);
    }
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    sync_skip(proc);
    set_state(proc, SystemStateCode::ShopCallEventShop);
    if !call(proc, "EVENTSHOP", true)? {
        return end_call_event_shop(proc);
    }
    Ok(StepResult::Continue)
}

fn end_call_event_shop(proc: &mut Process) -> Step {
    proc.state.save_target_slot = -1;
    if proc.game.config.auto_save && proc.state.called_when_normal {
        begin_auto_save(proc)
    } else {
        set_state(proc, SystemStateCode::AutoSaveSkipped);
        end_auto_save_call_save_info(proc)
    }
}

fn begin_auto_save(proc: &mut Process) -> Step {
    if call(proc, "SYSTEM_AUTOSAVE", false)? {
        // @SYSTEM_AUTOSAVE replaces the built-in auto save
        set_state(proc, SystemStateCode::AutoSaveCallUniqueAutosave);
        return Ok(StepResult::Continue);
    }
    proc.state.save_target_slot = AUTO_SAVE_INDEX;
    proc.game.var_data.set_savedata_text(now_text());
    set_state(proc, SystemStateCode::AutoSaveCallSaveInfo);
    if !call(proc, "SAVEINFO", false)? {
        return end_auto_save_call_save_info(proc);
    }
    Ok(StepResult::Continue)
}

/// `SaveTo(slot, SAVEDATA_TEXT)` with the process's save directory.
fn save_current_to(proc: &mut Process, slot: i64) -> Result<(), EmueraError> {
    let base = proc.save_base_dir().to_path_buf();
    let text = proc.game.var_data.savedata_text().to_string();
    let g = &proc.game;
    save_load::save_to(&base, slot, &text, &g.config, &g.constant, &g.var_data)?;
    if g.idents.llm_enabled() {
        let path = save_load::save_file_path(&base, &g.config, slot)?;
        proc.llm_state.save_memory(&path);
    }
    Ok(())
}

fn end_auto_save_call_save_info(proc: &mut Process) -> Step {
    if proc.state.save_target_slot == AUTO_SAVE_INDEX {
        let slot = proc.state.save_target_slot;
        if save_current_to(proc, slot).is_err() {
            print_error(proc, "オートセーブ中に予期しないエラーが発生しました");
            print_error(proc, "オートセーブをスキップします");
            let next = end_auto_save(proc)?;
            return Ok(if next == StepResult::Continue {
                wait_any_key(proc)
            } else {
                next
            });
        }
    }
    end_auto_save(proc)
}

fn end_auto_save(proc: &mut Process) -> Step {
    if proc.state.is_begun() {
        proc.state.begin();
        sync_skip(proc);
        return Ok(StepResult::Continue);
    }
    set_state(proc, SystemStateCode::ShopCallShowShop);
    call_forced(proc, "SHOW_SHOP", false)?;
    Ok(StepResult::Continue)
}

fn end_call_show_shop(proc: &mut Process) -> Step {
    set_state(proc, SystemStateCode::ShopWaitInput);
    Ok(wait_int(proc))
}

fn shop_wait_input(proc: &mut Process, result: i64) -> Step {
    if result >= 0 && result < i64::from(proc.game.replace.max_shop_item) {
        let g = &mut proc.game;
        if g.var_data.item_sales(result, &g.constant) {
            if g.var_data.buy_item(result, &g.constant) {
                set_state(proc, SystemStateCode::ShopCallEventBuy);
                if !call(proc, "EVENTBUY", true)? {
                    return end_call_event_buy(proc);
                }
                return Ok(StepResult::Continue);
            }
            replace_last_line_with_temp(proc, "お金が足りません。");
        } else {
            replace_last_line_with_temp(proc, "売っていません。");
        }
        // a failed purchase asks again
        return end_call_show_shop(proc);
    }
    proc.game.var_data.set_result(result);
    set_state(proc, SystemStateCode::ShopCallEventBuy);
    call_forced(proc, "USERSHOP", false)?;
    Ok(StepResult::Continue)
}

fn end_call_event_buy(proc: &mut Process) -> Step {
    if last_line_is_temporary(proc) {
        return end_call_show_shop(proc);
    }
    // back to the beginning
    end_auto_save(proc)
}

// ---------------------------------------------------------------------------------------------
// data loaded
// ---------------------------------------------------------------------------------------------

fn begin_data_loaded(proc: &mut Process) -> Step {
    proc.state.skip_disp = false;
    proc.state.noskip_depth = 0;
    proc.state.calltrain_active = false;
    proc.state.calltrain_count = 0;
    proc.state.calltrain_index = 0;
    proc.state.calltrain_commands.clear();
    sync_skip(proc);
    set_state(proc, SystemStateCode::LoadDataCallSystemLoad);
    if !call(proc, "SYSTEM_LOADEND", false)? {
        return end_system_load(proc);
    }
    Ok(StepResult::Continue)
}

fn end_system_load(proc: &mut Process) -> Step {
    set_state(proc, SystemStateCode::LoadDataCallEventLoad);
    if !call(proc, "EVENTLOAD", true)? {
        // @EVENTLOAD missing: treated as BEGIN SHOP without an auto save
        return end_auto_save(proc);
    }
    Ok(StepResult::Continue)
}

// ---------------------------------------------------------------------------------------------
// save / load screens
// ---------------------------------------------------------------------------------------------

fn begin_save_game(proc: &mut Process) -> Step {
    proc.console.print_single_line("何番にセーブしますか？");
    set_state(proc, SystemStateCode::SaveGameBegin);
    print_save_data_text(proc)
}

fn begin_load_game(proc: &mut Process) -> Step {
    proc.console.print_single_line("何番をロードしますか？");
    set_state(proc, SystemStateCode::LoadGameBegin);
    print_save_data_text(proc)
}

fn begin_load_game_opening(proc: &mut Process) -> Step {
    proc.console.print_single_line("何番をロードしますか？");
    set_state(proc, SystemStateCode::LoadGameOpenningBegin);
    print_save_data_text(proc)
}

fn save_slots(proc: &Process) -> i64 {
    i64::from(proc.game.config.save_data_nos)
}

/// Probes slot `slot` (`dataIsAvailable[slot]`).
fn slot_available(proc: &Process, slot: i64) -> bool {
    let r = save_load::check_data(
        proc.save_base_dir(),
        slot,
        &proc.game.config,
        &proc.game.var_data,
    );
    r.state == EraDataState::Ok
}

/// `writeSavedataTextFrom`: prints the slot description; `true` when the slot is loadable.
fn write_savedata_text_from(proc: &mut Process, slot: i64) -> bool {
    let r = save_load::check_data(
        proc.save_base_dir(),
        slot,
        &proc.game.config,
        &proc.game.var_data,
    );
    proc.console.print(&r.data_message);
    proc.console.new_line();
    r.state == EraDataState::Ok
}

fn print_save_data_text(proc: &mut Process) -> Step {
    let nos = save_slots(proc);
    let page = proc.state.save_load_page;
    for i in 0..page {
        let line = format!(
            "[{:>2}] セーブデータ{:>2}～{:>2}を表示",
            i * SLOTS_PER_PAGE,
            i * SLOTS_PER_PAGE,
            i * SLOTS_PER_PAGE + SLOTS_PER_PAGE - 1
        );
        proc.console.print_single_line(&line);
    }
    for i in 0..SLOTS_PER_PAGE {
        let data_no = page * SLOTS_PER_PAGE + i;
        if data_no >= nos {
            break;
        }
        proc.console.print(&format!("[{data_no:>2}] "));
        write_savedata_text_from(proc, data_no);
    }
    let mut i = page;
    while i < (nos - 1) / SLOTS_PER_PAGE {
        let first = (i + 1) * SLOTS_PER_PAGE;
        let line = format!(
            "[{first:>2}] セーブデータ{first:>2}～{:>2}を表示",
            first + SLOTS_PER_PAGE - 1
        );
        proc.console.print_single_line(&line);
        i += 1;
    }
    // the auto save is listed separately and never offered for saving
    if proc.state.system_state() != SystemStateCode::SaveGameBegin {
        proc.console.print(&format!("[{AUTO_SAVE_INDEX:>2}] "));
        write_savedata_text_from(proc, AUTO_SAVE_INDEX);
    }
    proc.console.print_single_line("[100] 戻る");
    let next = match proc.state.system_state() {
        SystemStateCode::SaveGameBegin => SystemStateCode::SaveGameWaitInput,
        SystemStateCode::LoadGameBegin => SystemStateCode::LoadGameWaitInput,
        _ => SystemStateCode::LoadGameOpenningWaitInput,
    };
    set_state(proc, next);
    Ok(wait_int(proc))
}

fn save_game_wait_input(proc: &mut Process, result: i64) -> Step {
    let nos = save_slots(proc);
    if result == 100 {
        // cancel: back to the state before SAVEGAME
        load_prev_state(proc);
        return Ok(StepResult::Continue);
    }
    if result / SLOTS_PER_PAGE != proc.state.save_load_page
        && result != AUTO_SAVE_INDEX
        && (0..nos).contains(&result)
    {
        proc.state.save_load_page = result / SLOTS_PER_PAGE;
        set_state(proc, SystemStateCode::SaveGameBegin);
        return print_save_data_text(proc);
    }
    if !(0..nos).contains(&result) {
        replace_last_line_with_temp(proc, INVALID_VALUE);
        return Ok(wait_int(proc));
    }
    let available = slot_available(proc, result);
    proc.state.save_target_slot = result;
    if available {
        proc.console
            .print_single_line("既にデータが存在します。上書きしますか？");
        proc.console.print_c("[0] はい", false, &proc.game.config);
        proc.console.print_c("[1] いいえ", false, &proc.game.config);
        set_state(proc, SystemStateCode::SaveGameWaitInputOverwrite);
        return Ok(wait_int(proc));
    }
    // no existing data: behave as if "yes" was chosen
    save_game_wait_input_overwrite(proc, 0)
}

fn save_game_wait_input_overwrite(proc: &mut Process, result: i64) -> Step {
    if result == 1 {
        return begin_save_game(proc);
    }
    if result != 0 {
        replace_last_line_with_temp(proc, INVALID_VALUE);
        return Ok(wait_int(proc));
    }
    proc.game.var_data.set_savedata_text(now_text());
    set_state(proc, SystemStateCode::SaveGameCallSaveInfo);
    if !call(proc, "SAVEINFO", false)? {
        return end_call_save_info(proc);
    }
    Ok(StepResult::Continue)
}

fn end_call_save_info(proc: &mut Process) -> Step {
    let slot = proc.state.save_target_slot;
    let failed = save_current_to(proc, slot).is_err();
    if failed {
        print_error(proc, "セーブ中に予期しないエラーが発生しました");
    }
    load_prev_state(proc);
    Ok(if failed {
        wait_any_key(proc)
    } else {
        StepResult::Continue
    })
}

fn load_game_wait_input(proc: &mut Process, result: i64, opening: bool) -> Step {
    let nos = save_slots(proc);
    if result == 100 {
        if opening {
            // cancel from the opening goes back to the title
            return begin_title(proc);
        }
        load_prev_state(proc);
        return Ok(StepResult::Continue);
    }
    if result / SLOTS_PER_PAGE != proc.state.save_load_page
        && result != AUTO_SAVE_INDEX
        && (0..nos).contains(&result)
    {
        proc.state.save_load_page = result / SLOTS_PER_PAGE;
        set_state(
            proc,
            if opening {
                SystemStateCode::LoadGameOpenningBegin
            } else {
                SystemStateCode::LoadGameBegin
            },
        );
        return print_save_data_text(proc);
    }
    if !((0..nos).contains(&result) || result == AUTO_SAVE_INDEX) {
        replace_last_line_with_temp(proc, INVALID_VALUE);
        return Ok(wait_int(proc));
    }
    if !slot_available(proc, result) {
        proc.console.print_single_line(&result.to_string());
        print_error(proc, "データがありません");
        return if opening {
            begin_load_game_opening(proc)
        } else {
            begin_load_game(proc)
        };
    }

    proc.state.temp_load_slot = result;
    let base = proc.save_base_dir().to_path_buf();
    let g = &mut proc.game;
    let loaded = save_load::load_from(
        &base,
        result,
        &g.config,
        &g.replace,
        &g.constant,
        &g.idents,
        &mut g.var_data,
    );
    proc.state.temp_load_slot = -1;
    loaded?;
    let path = save_load::save_file_path(&base, &g.config, result)?;
    proc.llm_state.load_memory(&path, g.idents.llm_enabled());
    proc.state.reset_static_privates();
    delete_prev_state(proc);
    begin_data_loaded(proc)
}

// ---------------------------------------------------------------------------------------------
// tests (pure helpers only; the flow itself needs a fully loaded `Process`)
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn train_com_string_is_right_aligned_to_three() {
        assert_eq!(train_com_string("愛撫", 5), "愛撫[  5]");
        assert_eq!(train_com_string("X", 123), "X[123]");
    }

    #[test]
    fn now_text_has_trailing_space_and_fixed_width() {
        let t = now_text();
        assert!(t.ends_with(' '));
        assert_eq!(t.len(), "2024/01/02 03:04:05 ".len());
    }
}
