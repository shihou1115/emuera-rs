//! Process state machine (`Process.State.cs`, `Process.CalledFunction.cs`).
//!
//! The original keeps `LogicalLine` object references; here lines are addressed by [`LineId`]
//! (label + index) so the whole state is plain serializable data.

use emuera_core::EmueraError;
use emuera_data::VariableCode;
use emuera_script::{EventLabelBucket, LabelId, LineId, Program, Value, VariableRef};
use serde::{Deserialize, Serialize};

const CAN_SAVE: u32 = 0x10000;
const CAN_BEGIN: u32 = 0x20000;

/// `SystemStateCode`. Discriminants embed the `__CAN_SAVE__` / `__CAN_BEGIN__` flag bits exactly
/// like the original enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u32)]
pub enum SystemStateCode {
    TitleBegin = 0,
    Openning = 1,
    TrainBegin = 0x10,
    TrainCallEventTrain = 0x11,
    TrainCallShowStatus = 0x12,
    TrainCallComAbleXX = 0x13,
    TrainCallShowUserCom = 0x14,
    TrainWaitInput = 0x15,
    TrainCallEventCom = 0x16 | CAN_BEGIN,
    TrainCallComXX = 0x17 | CAN_BEGIN,
    TrainCallSourceCheck = 0x18 | CAN_BEGIN,
    TrainCallEventComEnd = 0x19 | CAN_BEGIN,
    TrainDoTrain = 0x1A,
    AfterTrainBegin = 0x20 | CAN_BEGIN,
    AblupBegin = 0x30,
    AblupCallShowJuel = 0x31,
    AblupCallShowAblupSelect = 0x32,
    AblupWaitInput = 0x33,
    AblupCallAblupXX = 0x34 | CAN_BEGIN,
    TurnendBegin = 0x40 | CAN_BEGIN,
    ShopBegin = 0x50 | CAN_SAVE,
    ShopCallEventShop = 0x51 | CAN_BEGIN | CAN_SAVE,
    ShopCallShowShop = 0x52 | CAN_SAVE,
    ShopWaitInput = 0x53 | CAN_SAVE,
    ShopCallEventBuy = 0x54 | CAN_BEGIN | CAN_SAVE,
    SaveGameBegin = 0x100,
    SaveGameWaitInput = 0x101,
    SaveGameWaitInputOverwrite = 0x102,
    SaveGameCallSaveInfo = 0x103,
    LoadGameBegin = 0x110,
    LoadGameWaitInput = 0x111,
    LoadGameOpenningBegin = 0x120,
    LoadGameOpenningWaitInput = 0x121,
    AutoSaveCallSaveInfo = 0x201,
    AutoSaveCallUniqueAutosave = 0x202,
    AutoSaveSkipped = 0x203,
    LoadDataDataLoaded = 0x210,
    LoadDataCallSystemLoad = 0x211 | CAN_BEGIN,
    LoadDataCallEventLoad = 0x212 | CAN_BEGIN,
    OpenningTitleLoadgame = 0x220,
    SystemReloaderb = 0x230,
    FirstBegin = 0x240,
    Normal = 0xFFFF | CAN_BEGIN | CAN_SAVE,
}

impl SystemStateCode {
    /// `(state & __CAN_BEGIN__) != 0`: `BEGIN` may be issued in this state.
    pub fn can_begin(self) -> bool {
        (self as u32) & CAN_BEGIN != 0
    }

    /// `(state & __CAN_SAVE__) != 0`: the save/load screens may be opened in this state.
    pub fn can_save(self) -> bool {
        (self as u32) & CAN_SAVE != 0
    }
}

/// `BeginType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BeginType {
    Null,
    Shop,
    Train,
    AfterTrain,
    Ablup,
    TurnEnd,
    First,
    Title,
}

impl BeginType {
    /// `ProcessState.SetBegin(string)`: keyword must already be trimmed and upper-cased.
    pub fn from_keyword(keyword: &str) -> Result<Self, EmueraError> {
        Ok(match keyword {
            "SHOP" => Self::Shop,
            "TRAIN" => Self::Train,
            "AFTERTRAIN" => Self::AfterTrain,
            "ABLUP" => Self::Ablup,
            "TURNEND" => Self::TurnEnd,
            "FIRST" => Self::First,
            "TITLE" => Self::Title,
            _ => {
                return Err(EmueraError::code(format!(
                    "BEGINのキーワード\"{keyword}\"は未定義です"
                )));
            }
        })
    }
}

/// Resolved target of a `REF` argument, fixed at call time (`ReferenceToken.SetRef`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolvedRefTarget {
    Builtin {
        code: VariableCode,
        chara: Option<usize>,
    },
    Local {
        code: VariableCode,
        key: String,
    },
    UserGlobal {
        name: String,
    },
    UserChara {
        name: String,
        slot: usize,
        chara: usize,
    },
    StaticPrivate {
        label: LabelId,
        name: String,
    },
    /// Private `#DIM` of the frame at `frame_depth` (index in `ProcessState::frames`).
    UserPrivate {
        frame_depth: usize,
        name: String,
    },
}

/// Per-call storage of one private `#DIM` variable (dynamic privates are reset per call).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateSlot {
    pub is_str: bool,
    pub lengths: Vec<usize>,
    pub ints: smallvec::SmallVec<[i64; 1]>,
    pub strs: smallvec::SmallVec<[Option<String>; 1]>,
}

impl PrivateSlot {
    pub fn new(is_str: bool, lengths: Vec<usize>) -> Self {
        let total = lengths.iter().product::<usize>().max(1);
        Self {
            is_str,
            ints: smallvec::SmallVec::from_elem(0, if is_str { 0 } else { total }),
            strs: smallvec::SmallVec::from_elem(None, if is_str { total } else { 0 }),
            lengths,
        }
    }

    /// Row-major flat offset, bounds-checked per dimension.
    pub fn offset(&self, indices: &[i64]) -> Result<usize, EmueraError> {
        Self::offset_for(&self.lengths, indices)
    }

    /// [`Self::offset`] for a slot shape that has not been allocated yet.
    pub fn offset_for(lengths: &[usize], indices: &[i64]) -> Result<usize, EmueraError> {
        if indices.len() != lengths.len().max(1) && !(lengths.is_empty() && indices.is_empty())
        {
            return Err(EmueraError::code("配列変数の次元数が一致しません"));
        }
        let mut off = 0usize;
        for (i, &idx) in indices.iter().enumerate() {
            let len = lengths.get(i).copied().unwrap_or(1);
            if idx < 0 || (idx as usize) >= len {
                return Err(EmueraError::code(format!(
                    "配列変数の第{}引数({idx})は配列の範囲外です",
                    i + 1
                )));
            }
            off = off * len + idx as usize;
        }
        Ok(off)
    }

    pub fn get(&self, indices: &[i64]) -> Result<Value, EmueraError> {
        let off = self.offset(indices)?;
        Ok(if self.is_str {
            Value::Str(self.strs[off].clone().unwrap_or_default())
        } else {
            Value::Int(self.ints[off])
        })
    }

    /// Reads slot `[0]` of a scalar/1D integer private without slice bounds overhead.
    #[inline]
    pub fn scalar_int(&self) -> Option<i64> {
        if !self.is_str
            && self.lengths.len() <= 1
            && self.lengths.first().copied().unwrap_or(1) > 0
        {
            self.ints.first().copied()
        } else {
            None
        }
    }

    /// Mutably borrows slot `[0]` of a scalar/1D integer private without slice bounds overhead.
    #[inline]
    pub fn scalar_int_mut(&mut self) -> Option<&mut i64> {
        if !self.is_str
            && self.lengths.len() <= 1
            && self.lengths.first().copied().unwrap_or(1) > 0
        {
            self.ints.first_mut()
        } else {
            None
        }
    }

    pub fn set(&mut self, indices: &[i64], value: Value) -> Result<(), EmueraError> {
        let off = self.offset(indices)?;
        match (self.is_str, value) {
            (false, Value::Int(v)) => self.ints[off] = v,
            (true, Value::Str(s)) => self.strs[off] = Some(s),
            _ => return Err(EmueraError::code("変数の型が一致しません")),
        }
        Ok(())
    }
}

/// Runtime state of an active `FOR` / `REPEAT` / `WHILE`-style loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopRuntimeState {
    /// Line of the loop head (`FOR` / `REPEAT` / `WHILE` / `DO`).
    pub head: LineId,
    /// Shared so `NEXT` can evaluate the counter without moving the state out of the frame.
    pub var: std::sync::Arc<VariableRef>,
    pub counter: i64,
    pub end: i64,
    pub step: i64,
}

/// Active loops of a frame keyed by the head line index. Only a few loops are open at once, so
/// a small vector searched linearly beats hashing on every `NEXT` / `REND`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopStates(Vec<(usize, LoopRuntimeState)>);

impl LoopStates {
    pub fn get(&self, head: &usize) -> Option<&LoopRuntimeState> {
        self.0.iter().rev().find(|(h, _)| h == head).map(|(_, s)| s)
    }

    pub fn get_mut(&mut self, head: &usize) -> Option<&mut LoopRuntimeState> {
        self.0.iter_mut().rev().find(|(h, _)| h == head).map(|(_, s)| s)
    }

    pub fn insert(&mut self, head: usize, state: LoopRuntimeState) {
        match self.get_mut(&head) {
            Some(slot) => *slot = state,
            None => self.0.push((head, state)),
        }
    }

    pub fn remove(&mut self, head: &usize) -> Option<LoopRuntimeState> {
        let index = self.0.iter().rposition(|(h, _)| h == head)?;
        Some(self.0.swap_remove(index).1)
    }

    #[inline]
    pub fn position_rev(&self, head: usize) -> Option<usize> {
        self.0.iter().rposition(|(h, _)| *h == head)
    }

    #[inline]
    pub fn get_at(&self, index: usize) -> Option<&LoopRuntimeState> {
        self.0.get(index).map(|(_, s)| s)
    }

    #[inline]
    pub fn get_at_mut(&mut self, index: usize) -> Option<&mut LoopRuntimeState> {
        self.0.get_mut(index).map(|(_, s)| s)
    }

    #[inline]
    pub fn remove_at(&mut self, index: usize) -> LoopRuntimeState {
        self.0.swap_remove(index).1
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// What script/system wait handler should process the next submitted `InputResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PendingScriptInput {
    Wait,
    InputInt { mouse: bool },
    InputStr { mouse: bool },
    TInputInt { def: i64, timeout_msg: String, mouse: bool },
    TInputStr { def: String, timeout_msg: String, mouse: bool },
    BInputInt { mouse: bool },
    BInputStr { mouse: bool },
    InputAny,
    MouseKey,
    System,
}

/// Iterator over the four event groups (`#ONLY`, `#PRI`, normal, `#LATER`), `CalledFunction.ShiftNext`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventCursor {
    groups: [Vec<LabelId>; 4],
    group: usize,
    counter: isize,
    current: Option<LabelId>,
}

impl EventCursor {
    /// Builds a cursor positioned on the first label (like `CallEventFunction`).
    pub fn from_bucket(bucket: &EventLabelBucket) -> Self {
        let mut groups: [Vec<LabelId>; 4] = Default::default();
        if let Some(only) = bucket.only_label {
            groups[0].push(only);
        } else {
            groups[1] = bucket.pri_labels.clone();
            groups[2] = bucket.normal_labels.clone();
            groups[3] = bucket.later_labels.clone();
        }
        let mut c = Self {
            groups,
            group: 0,
            counter: -1,
            current: None,
        };
        c.shift_next();
        c
    }

    pub fn current(&self) -> Option<LabelId> {
        self.current
    }

    /// Advances to the next label, crossing group boundaries.
    pub fn shift_next(&mut self) {
        loop {
            self.counter += 1;
            if let Some(&id) = self.groups[self.group].get(self.counter as usize) {
                self.current = Some(id);
                return;
            }
            self.group += 1;
            self.counter = -1;
            if self.group >= 4 {
                self.group = 4;
                self.current = None;
                return;
            }
        }
    }

    /// Skips the rest of the current group (`#ONLY` / `#PRI` short-circuit).
    pub fn shift_next_group(&mut self) {
        self.counter = -1;
        self.group += 1;
        if self.group >= 4 {
            self.group = 4;
            self.current = None;
            return;
        }
        self.shift_next();
    }

    pub fn finish(&mut self) {
        self.group = 4;
        self.counter = -1;
        self.current = None;
    }
}

/// One active function call (`CalledFunction`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallFrame {
    pub name: String,
    pub top_label: LabelId,
    pub current_label: LabelId,
    pub return_address: Option<LineId>,
    pub is_event: bool,
    pub is_jump: bool,
    pub is_method: bool,
    pub finished: bool,
    pub event: Option<EventCursor>,
    /// Key used for `LOCAL` / `ARG` storage (`VariableData::local_ints`).
    pub local_key: String,
    /// Dynamic privates of `current_label`, indexed like its `private_vars`.
    pub privates: PrivateSlots,
    /// One slot per parameter; `Some` for `REF` parameters.
    pub ref_args: smallvec::SmallVec<[Option<ResolvedRefTarget>; 4]>,
    /// Bound `REF` variables inside this frame keyed by normalized variable name.
    pub ref_binds: rustc_hash::FxHashMap<String, Option<ResolvedRefTarget>>,
    pub loops: Vec<LoopRuntimeState>,
    /// Active `FOR`/`REPEAT` loop state keyed by opening line index within the label.
    pub loop_states: LoopStates,
}

impl CallFrame {
    /// Plain `CALL` / `JUMP` frame.
    pub fn new_call(
        name: impl Into<String>,
        label: LabelId,
        local_key: impl Into<String>,
        return_address: Option<LineId>,
    ) -> Self {
        Self {
            name: name.into(),
            top_label: label,
            current_label: label,
            return_address,
            is_event: false,
            is_jump: false,
            is_method: false,
            finished: false,
            event: None,
            local_key: local_key.into(),
            privates: Default::default(),
            ref_args: smallvec::SmallVec::new(),
            ref_binds: Default::default(),
            loops: Vec::new(),
            loop_states: Default::default(),
        }
    }

    /// `CALLEVENT` frame; `None` when the bucket yields no label.
    pub fn new_event(
        name: impl Into<String>,
        bucket: &EventLabelBucket,
        local_key: impl Into<String>,
        return_address: Option<LineId>,
    ) -> Option<Self> {
        let cursor = EventCursor::from_bucket(bucket);
        let first = cursor.current()?;
        let mut f = Self::new_call(name, first, local_key, return_address);
        f.is_event = true;
        f.event = Some(cursor);
        Some(f)
    }

    /// Advances an event frame to its next label; returns the new current label.
    pub fn shift_event_next(&mut self) -> Option<LabelId> {
        let cur = self.event.as_mut()?;
        cur.shift_next();
        self.sync_event_label()
    }

    pub fn shift_event_next_group(&mut self) -> Option<LabelId> {
        let cur = self.event.as_mut()?;
        cur.shift_next_group();
        self.sync_event_label()
    }

    fn sync_event_label(&mut self) -> Option<LabelId> {
        let cur = self.event.as_ref()?.current();
        match cur {
            Some(id) => {
                self.current_label = id;
                Some(id)
            }
            None => {
                self.finished = true;
                None
            }
        }
    }
}

/// Snapshot taken by [`ProcessState::save_backup`] (`ProcessState.Clone`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedProcessState {
    pub frames: Vec<CallFrame>,
    pub current_line: Option<LineId>,
    pub sys_state: SystemStateCode,
    pub begin_type: BeginType,
    pub current_min: usize,
}

/// Private `#DIM` slots of one function label, indexed by the variable's position in the
/// label's `private_vars` (definition order). Every private access used to hash the variable
/// name again to find its slot; the definition lookup already yields the index.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PrivateSlots(Vec<Option<PrivateSlot>>);

impl PrivateSlots {
    pub fn get(&self, index: usize) -> Option<&PrivateSlot> {
        self.0.get(index)?.as_ref()
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut PrivateSlot> {
        self.0.get_mut(index)?.as_mut()
    }

    pub fn insert(&mut self, index: usize, slot: PrivateSlot) {
        if self.0.len() <= index {
            self.0.resize_with(index + 1, || None);
        }
        self.0[index] = Some(slot);
    }

    /// The slot at `index`, created with `make()` when missing.
    pub fn get_or_insert_with(&mut self, index: usize, make: impl FnOnce() -> PrivateSlot) -> &mut PrivateSlot {
        if self.0.len() <= index {
            self.0.resize_with(index + 1, || None);
        }
        self.0[index].get_or_insert_with(make)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// 関数の STATIC プライベート変数 (ラベル → 定義順の添字 → スロット)。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StaticPrivates(rustc_hash::FxHashMap<LabelId, PrivateSlots>);

impl StaticPrivates {
    pub fn get(&self, label: LabelId, index: usize) -> Option<&PrivateSlot> {
        self.0.get(&label)?.get(index)
    }

    pub fn get_mut(&mut self, label: LabelId, index: usize) -> Option<&mut PrivateSlot> {
        self.0.get_mut(&label)?.get_mut(index)
    }

    pub fn contains(&self, label: LabelId, index: usize) -> bool {
        self.get(label, index).is_some()
    }

    /// スロットを返す。無ければ `make()` で作って登録する (既存なら確保しない)。
    pub fn get_or_insert_with(&mut self, label: LabelId, index: usize, make: impl FnOnce() -> PrivateSlot) -> &mut PrivateSlot {
        self.0.entry(label).or_default().get_or_insert_with(index, make)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Whole interpreter position state (`ProcessState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessState {
    /// Set by EM+EE `QUIT_AND_RESTART` / `FORCE_QUIT_AND_RESTART`: the host should reload the game.
    pub restart_requested: bool,
    frames: Vec<CallFrame>,
    current_line: Option<LineId>,
    pub line_count: u64,
    /// Frames below this index are "owned" by an enclosing system call (`currentMin`).
    pub current_min: usize,
    sys_state: SystemStateCode,
    begin_type: BeginType,
    pub called_when_normal: bool,
    pub method_return: Option<Value>,
    pub static_privates: StaticPrivates,
    pub method_stack: usize,
    pub skip_disp: bool,
    /// C# `saveSkip`: the skip flag NOSKIP saw, restored by ENDNOSKIP. One slot, so nested
    /// NOSKIP blocks overwrite it.
    pub save_skip: bool,
    pub force_kana: i64,
    pub calltrain_active: bool,
    pub calltrain_count: i64,
    pub calltrain_index: usize,
    pub calltrain_commands: Vec<i64>,
    pub com_able_list: Vec<i64>,
    pub train_com_index: usize,
    pub save_load_page: i64,
    pub save_target_slot: i64,
    pub temp_load_slot: i64,
    pub need_wait_after_eventcomend: bool,
    pub pending_input_kind: Option<PendingScriptInput>,
    backups: Vec<SavedProcessState>,
}

impl Default for ProcessState {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessState {
    pub fn new() -> Self {
        Self {
            restart_requested: false,
            frames: Vec::new(),
            current_line: None,
            line_count: 0,
            current_min: 0,
            sys_state: SystemStateCode::TitleBegin,
            begin_type: BeginType::Null,
            called_when_normal: true,
            method_return: None,
            static_privates: Default::default(),
            method_stack: 0,
            skip_disp: false,
            save_skip: false,
            force_kana: 0,
            calltrain_active: false,
            calltrain_count: 0,
            calltrain_index: 0,
            calltrain_commands: Vec::new(),
            com_able_list: Vec::new(),
            train_com_index: 0,
            save_load_page: 0,
            save_target_slot: -1,
            temp_load_slot: -1,
            need_wait_after_eventcomend: false,
            pending_input_kind: None,
            backups: Vec::new(),
        }
    }

    pub fn script_end(&self) -> bool {
        self.frames.len() == self.current_min
    }

    pub fn function_count(&self) -> usize {
        self.frames.len()
    }

    pub fn frames(&self) -> &[CallFrame] {
        &self.frames
    }

    pub fn frames_mut(&mut self) -> &mut Vec<CallFrame> {
        &mut self.frames
    }

    pub fn skip_print(&self) -> bool {
        self.skip_disp
    }

    pub fn reset_static_privates(&mut self) {
        self.static_privates.clear();
    }

    pub fn is_event_running(&self) -> bool {
        self.frames.iter().any(|f| f.is_event)
    }

    pub fn system_state(&self) -> SystemStateCode {
        self.sys_state
    }

    pub fn set_system_state(&mut self, s: SystemStateCode) {
        self.sys_state = s;
    }

    pub fn begin_type(&self) -> BeginType {
        self.begin_type
    }

    pub fn is_begun(&self) -> bool {
        self.begin_type != BeginType::Null
    }

    pub fn current_line(&self) -> Option<LineId> {
        self.current_line
    }

    pub fn set_current_line(&mut self, line: Option<LineId>) {
        self.current_line = line;
    }

    pub fn current_frame(&self) -> Option<&CallFrame> {
        self.frames.last()
    }

    pub fn current_frame_mut(&mut self) -> Option<&mut CallFrame> {
        self.frames.last_mut()
    }

    /// `IntoFunction`: enters `frame`; the next line is its first line.
    pub fn push_frame(&mut self, frame: CallFrame) {
        self.current_line = Some(LineId {
            label: frame.current_label,
            index: 0,
        });
        self.frames.push(frame);
        self.line_count += 1;
    }

    /// Leaves the current function and resumes at its return address.
    pub fn pop_frame(&mut self) -> Option<CallFrame> {
        let frame = self.frames.pop()?;
        self.current_line = frame.return_address;
        Some(frame)
    }

    /// `ReturnF`: pops a `#FUNCTION` frame and records its return value.
    pub fn return_f(&mut self, value: Value) -> Option<CallFrame> {
        let f = self.pop_frame();
        self.method_return = Some(value);
        f
    }

    /// Intra-function jump (`GOTO`, `IF`, loops).
    pub fn jump_to(&mut self, line: LineId) {
        self.current_line = Some(line);
        self.line_count += 1;
    }

    /// Moves to the next line of the current function; `None` after the last line.
    pub fn shift_next_line(&mut self, program: &Program) {
        self.current_line = self.current_line.and_then(|l| {
            let next = l.index + 1;
            (next < program.get_label(l.label).lines().len()).then_some(LineId {
                label: l.label,
                index: next,
            })
        });
        self.line_count += 1;
    }

    /// `SetBegin(BeginType)`: validates the current state against `__CAN_BEGIN__`.
    pub fn set_begin(&mut self, kind: BeginType) -> Result<(), EmueraError> {
        match kind {
            BeginType::Null => {}
            BeginType::Title => {}
            _ if !self.sys_state.can_begin() => {
                let func = self.frames.first().map_or("", |f| f.name.as_str());
                return Err(EmueraError::code(format!(
                    "@{func}中でBEGIN命令を実行することはできません"
                )));
            }
            _ => {}
        }
        self.begin_type = kind;
        Ok(())
    }

    /// EM+EE `FORCE_BEGIN`: like `BEGIN` but without the "can BEGIN here" flow check.
    pub fn force_begin_keyword(&mut self, keyword: &str) -> Result<(), EmueraError> {
        self.begin_type = BeginType::from_keyword(keyword)?;
        Ok(())
    }

    pub fn set_begin_keyword(&mut self, keyword: &str) -> Result<(), EmueraError> {
        self.set_begin(BeginType::from_keyword(keyword)?)
    }

    /// `SaveLoadData`.
    pub fn save_load_data(&mut self, save: bool) {
        self.sys_state = if save {
            SystemStateCode::SaveGameBegin
        } else {
            SystemStateCode::LoadGameBegin
        };
    }

    pub fn clear_function_list(&mut self) {
        self.frames.clear();
        self.begin_type = BeginType::Null;
    }

    /// `Begin()`: applies the pending `BEGIN` keyword to the system state and clears the call stack.
    pub fn begin(&mut self) {
        if self.sys_state == SystemStateCode::ShopCallEventShop {
            return;
        }
        match self.begin_type {
            BeginType::Shop => {
                self.called_when_normal = self.sys_state == SystemStateCode::Normal;
                self.sys_state = SystemStateCode::ShopBegin;
            }
            BeginType::Train => self.sys_state = SystemStateCode::TrainBegin,
            BeginType::AfterTrain => self.sys_state = SystemStateCode::AfterTrainBegin,
            BeginType::Ablup => self.sys_state = SystemStateCode::AblupBegin,
            BeginType::TurnEnd => self.sys_state = SystemStateCode::TurnendBegin,
            BeginType::First => self.sys_state = SystemStateCode::FirstBegin,
            BeginType::Title => self.sys_state = SystemStateCode::TitleBegin,
            BeginType::Null => {}
        }
        self.frames.clear();
        self.begin_type = BeginType::Null;
    }

    /// Restores the interpreter state from `saved` after a successful debug command or expression,
    /// keeping only the private variable values it assigned (`frames[*].privates` of frames that
    /// still run the same label, and `static_privates`). Every control field is rolled back.
    pub(crate) fn restore_debug_control(&mut self, mut saved: ProcessState) {
        if self.frames.len() == saved.frames.len() {
            for (dst, src) in saved.frames.iter_mut().zip(self.frames.drain(..)) {
                if dst.current_label == src.current_label {
                    dst.privates = src.privates;
                }
            }
        }
        std::mem::swap(&mut saved.static_privates, &mut self.static_privates);
        *self = saved;
    }

    /// System-forced `BEGIN` (`Begin(BeginType)`).
    pub fn begin_forced(&mut self, kind: BeginType) {
        self.begin_type = kind;
        self.sys_state = SystemStateCode::TitleBegin;
        self.begin();
    }

    pub fn save_backup(&mut self) {
        self.backups.push(SavedProcessState {
            frames: self.frames.clone(),
            current_line: self.current_line,
            sys_state: self.sys_state,
            begin_type: self.begin_type,
            current_min: self.current_min,
        });
    }

    /// Pops the latest backup; returns `false` when none exists.
    pub fn restore_backup(&mut self) -> bool {
        let Some(b) = self.backups.pop() else {
            return false;
        };
        self.frames = b.frames;
        self.current_line = b.current_line;
        self.sys_state = b.sys_state;
        self.begin_type = b.begin_type;
        self.current_min = b.current_min;
        true
    }

    pub fn backup_depth(&self) -> usize {
        self.backups.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_flags() {
        assert!(SystemStateCode::Normal.can_begin());
        assert!(SystemStateCode::Normal.can_save());
        assert!(SystemStateCode::ShopBegin.can_save());
        assert!(!SystemStateCode::ShopBegin.can_begin());
        assert!(!SystemStateCode::TitleBegin.can_begin());
        assert!(SystemStateCode::TrainCallComXX.can_begin());
    }

    #[test]
    fn begin_keyword_and_rules() {
        assert_eq!(BeginType::from_keyword("TRAIN").unwrap(), BeginType::Train);
        assert!(BeginType::from_keyword("NOPE").is_err());
        let mut s = ProcessState::new();
        assert!(s.set_begin(BeginType::Title).is_ok());
        assert!(s.set_begin(BeginType::Train).is_err());
        s.set_system_state(SystemStateCode::Normal);
        s.set_begin_keyword("SHOP").unwrap();
        s.begin();
        assert_eq!(s.system_state(), SystemStateCode::ShopBegin);
        assert!(!s.is_begun());
    }

    #[test]
    fn event_cursor_groups() {
        let b = EventLabelBucket {
            only_label: None,
            pri_labels: vec![LabelId(1)],
            normal_labels: vec![LabelId(2), LabelId(3)],
            later_labels: vec![LabelId(4)],
        };
        let mut c = EventCursor::from_bucket(&b);
        assert_eq!(c.current(), Some(LabelId(1)));
        c.shift_next();
        assert_eq!(c.current(), Some(LabelId(2)));
        c.shift_next_group();
        assert_eq!(c.current(), Some(LabelId(4)));
        c.shift_next();
        assert_eq!(c.current(), None);
    }

    #[test]
    fn frames_and_backup() {
        let mut s = ProcessState::new();
        let ret = LineId {
            label: LabelId(0),
            index: 3,
        };
        s.push_frame(CallFrame::new_call("F", LabelId(1), "F", Some(ret)));
        assert_eq!(s.function_count(), 1);
        s.save_backup();
        let f = s.pop_frame().unwrap();
        assert_eq!(f.name, "F");
        assert_eq!(s.current_line(), Some(ret));
        assert!(s.script_end());
        assert!(s.restore_backup());
        assert_eq!(s.function_count(), 1);
        assert!(!s.restore_backup());
    }

    #[test]
    fn private_slot_indexing() {
        let mut p = PrivateSlot::new(false, vec![2, 3]);
        p.set(&[1, 2], Value::Int(7)).unwrap();
        assert_eq!(p.get(&[1, 2]).unwrap(), Value::Int(7));
        assert!(p.get(&[2, 0]).is_err());
    }
}
