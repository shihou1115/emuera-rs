use crate::argument::{FunctionParam, InstructionArg};
use crate::ident::{IdentifierDictionary, UserMethodParam, UserMethodSignature};
use crate::instruction::FunctionCode;
use crate::value::ValueType;
use emuera_core::{Config, DiagnosticSink, PositionRef, ScriptPosition, WarningLevel};
use emuera_data::UserDefinedVarDef;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicPtr, Ordering};

mod packed;
pub use packed::PackedBody;

/// Stable handle to a loaded `@FUNCTION` inside `Program::labels`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LabelId(pub usize);

/// Stable handle to a line inside `FunctionLabel::lines`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LineId {
    pub label: LabelId,
    pub index: usize,
}

fn unlinked_slot() -> u32 { u32::MAX }

const NO_INDEX: u32 = u32::MAX;

static VOID_ARG: InstructionArg = InstructionArg::Void;

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<InstructionArg>();
};

fn is_void_sentinel(ptr: *const InstructionArg) -> bool {
    std::ptr::eq(ptr, &raw const VOID_ARG)
}

/// Lazily populated, lock-free cached instruction argument (0 heap allocs for `Void` / uninitialized).
pub struct LazyArg(AtomicPtr<InstructionArg>);

// SAFETY: `InstructionArg: Send + Sync`, `VOID_ARG` is immutable static data, and heap pointers are
// exclusively owned and freed on drop or cleared sequentially.
unsafe impl Send for LazyArg {}
unsafe impl Sync for LazyArg {}

impl LazyArg {
    pub const fn empty() -> Self {
        Self(AtomicPtr::new(std::ptr::null_mut()))
    }

    pub fn void() -> Self {
        Self(AtomicPtr::new(&raw const VOID_ARG as *mut InstructionArg))
    }

    pub fn from_arg(arg: InstructionArg) -> Self {
        if matches!(arg, InstructionArg::Void) {
            Self::void()
        } else {
            Self(AtomicPtr::new(Box::into_raw(Box::new(arg))))
        }
    }

    pub fn get(&self) -> Option<&InstructionArg> {
        let ptr = self.0.load(Ordering::Acquire);
        if ptr.is_null() {
            None
        } else {
            // SAFETY: non-null points either to `&VOID_ARG` or a heap `Box<InstructionArg>` valid for `&self`.
            Some(unsafe { &*ptr })
        }
    }

    pub fn get_mut(&mut self) -> Option<&mut InstructionArg> {
        let ptr = *self.0.get_mut();
        if ptr.is_null() {
            return None;
        }
        if is_void_sentinel(ptr) {
            let boxed = Box::into_raw(Box::new(InstructionArg::Void));
            *self.0.get_mut() = boxed;
            // SAFETY: freshly allocated unique `Box<InstructionArg>`.
            return Some(unsafe { &mut *boxed });
        }
        // SAFETY: `&mut self` ensures exclusive access to the owned heap `Box<InstructionArg>`.
        Some(unsafe { &mut *ptr })
    }

    pub fn set(&mut self, arg: InstructionArg) {
        self.clear();
        *self.0.get_mut() = if matches!(arg, InstructionArg::Void) {
            &raw const VOID_ARG as *mut InstructionArg
        } else {
            Box::into_raw(Box::new(arg))
        };
    }

    pub fn clear(&mut self) {
        let old = *self.0.get_mut();
        if !old.is_null() && !is_void_sentinel(old) {
            // SAFETY: non-null, non-sentinel was created via `Box::into_raw`.
            unsafe { drop(Box::from_raw(old)) };
        }
        *self.0.get_mut() = std::ptr::null_mut();
    }

    /// Moves the argument out through a shared reference, leaving this one empty. For
    /// [`PackedBody`] decoding, which runs once and keeps the result alive as long as `self`:
    /// a reference handed out by [`Self::get`] before stays valid.
    pub(crate) fn take_shared(&self) -> Self {
        Self(AtomicPtr::new(self.0.swap(std::ptr::null_mut(), Ordering::AcqRel)))
    }

    pub fn get_or_try_init<E>(
        &self,
        init: impl FnOnce() -> Result<InstructionArg, E>,
    ) -> Result<&InstructionArg, E> {
        if let Some(existing) = self.get() {
            return Ok(existing);
        }
        let built = init()?;
        let new_ptr = if matches!(built, InstructionArg::Void) {
            &raw const VOID_ARG as *mut InstructionArg
        } else {
            Box::into_raw(Box::new(built))
        };
        match self.0.compare_exchange(
            std::ptr::null_mut(),
            new_ptr,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                // SAFETY: `new_ptr` was just published and remains valid until `&mut self` drop/clear.
                Ok(unsafe { &*new_ptr })
            }
            Err(existing) => {
                if !is_void_sentinel(new_ptr) {
                    // SAFETY: lost CAS race; `new_ptr` was never shared.
                    unsafe { drop(Box::from_raw(new_ptr)) };
                }
                // SAFETY: `existing` was published with `Release` and cannot be modified while `&self` is borrowed.
                Ok(unsafe { &*existing })
            }
        }
    }
}

impl Default for LazyArg {
    fn default() -> Self {
        Self::empty()
    }
}

impl Drop for LazyArg {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Clone for LazyArg {
    fn clone(&self) -> Self {
        match self.get() {
            None => Self::empty(),
            Some(arg) => Self::from_arg(arg.clone()),
        }
    }
}

impl PartialEq for LazyArg {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl fmt::Debug for LazyArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("LazyArg").field(&self.get()).finish()
    }
}

impl Serialize for LazyArg {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.get().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for LazyArg {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<InstructionArg>::deserialize(deserializer)
            .map(|opt| opt.map_or_else(Self::empty, Self::from_arg))
    }
}

/// Rare / cold-path instruction metadata boxed out of [`InstructionNode`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InstructionExtra {
    pub case_jumps: Box<[u32]>,
    pub jump_to_event: Option<Box<str>>,
    pub err_message: Option<Box<str>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstructionNode {
    pub arg: LazyArg,
    pub extra: Option<Box<InstructionExtra>>,
    raw_start: u32,
    raw_len: u32,
    jump_target: u32,
    jump_to_end: u32,
    pub code: FunctionCode,
    pub is_error: bool,
}

impl InstructionNode {
    pub fn new(code: FunctionCode) -> Self {
        Self::with_raw_span(code, 0, 0)
    }

    pub fn with_raw_span(code: FunctionCode, raw_start: u32, raw_len: u32) -> Self {
        Self {
            arg: LazyArg::empty(),
            extra: None,
            raw_start,
            raw_len,
            jump_target: NO_INDEX,
            jump_to_end: NO_INDEX,
            code,
            is_error: false,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        let msg: Box<str> = message.into().into_boxed_str();
        Self {
            arg: LazyArg::empty(),
            extra: Some(Box::new(InstructionExtra {
                err_message: Some(msg),
                ..InstructionExtra::default()
            })),
            raw_start: 0,
            raw_len: 0,
            jump_target: NO_INDEX,
            jump_to_end: NO_INDEX,
            code: FunctionCode::Null,
            is_error: true,
        }
    }

    pub fn mark_error(&mut self, msg: impl Into<String>) {
        self.is_error = true;
        self.extra.get_or_insert_with(Default::default).err_message =
            Some(msg.into().into_boxed_str());
    }

    pub fn raw_arg<'a>(&self, buf: &'a str) -> &'a str {
        if self.raw_len == 0 {
            return "";
        }
        let start = self.raw_start as usize;
        let end = start + self.raw_len as usize;
        &buf[start..end]
    }

    pub fn raw_span(&self) -> (u32, u32) {
        (self.raw_start, self.raw_len)
    }

    pub fn set_raw_span(&mut self, start: u32, len: u32) {
        self.raw_start = start;
        self.raw_len = len;
    }

    pub fn set_arg(&mut self, arg: InstructionArg) {
        self.arg.set(arg);
        self.raw_start = 0;
        self.raw_len = 0;
    }

    pub fn jump_to_line(&self) -> Option<usize> {
        (!self.code.uses_jump_label() && self.jump_target != NO_INDEX)
            .then_some(self.jump_target as usize)
    }

    pub fn set_jump_to_line(&mut self, v: Option<usize>) {
        debug_assert!(!self.code.uses_jump_label());
        self.jump_target = v.map_or(NO_INDEX, |i| {
            assert!(i < NO_INDEX as usize, "line index overflow");
            i as u32
        });
    }

    pub fn jump_to_end(&self) -> Option<usize> {
        (self.jump_to_end != NO_INDEX).then_some(self.jump_to_end as usize)
    }

    pub fn set_jump_to_end(&mut self, v: Option<usize>) {
        self.jump_to_end = v.map_or(NO_INDEX, |i| {
            assert!(i < NO_INDEX as usize, "line index overflow");
            i as u32
        });
    }

    pub fn jump_to_label(&self) -> Option<LabelId> {
        (self.code.uses_jump_label() && self.jump_target != NO_INDEX)
            .then_some(LabelId(self.jump_target as usize))
    }

    pub fn set_jump_to_label(&mut self, v: Option<LabelId>) {
        debug_assert!(self.code.uses_jump_label());
        self.jump_target = v.map_or(NO_INDEX, |id| {
            assert!(id.0 < NO_INDEX as usize, "label index overflow");
            id.0 as u32
        });
    }

    pub fn case_jumps(&self) -> &[u32] {
        self.extra.as_deref().map_or(&[], |e| &e.case_jumps)
    }

    pub(crate) fn set_case_jumps(&mut self, cases: &[usize], end: Option<usize>) {
        if cases.is_empty() && end.is_none() {
            return;
        }
        let jumps = cases.iter().copied().chain(end)
            .map(|idx| u32::try_from(idx).expect("line index overflow"))
            .collect();
        self.extra.get_or_insert_with(Default::default).case_jumps = jumps;
    }

    pub fn push_case_jump(&mut self, idx: usize) {
        let extra = self.extra.get_or_insert_with(Default::default);
        let mut jumps = std::mem::take(&mut extra.case_jumps).into_vec();
        jumps.push(u32::try_from(idx).expect("line index overflow"));
        extra.case_jumps = jumps.into_boxed_slice();
    }

    pub fn jump_to_event(&self) -> Option<&str> {
        self.extra
            .as_deref()
            .and_then(|e| e.jump_to_event.as_deref())
    }

    pub fn set_jump_to_event(&mut self, v: Option<String>) {
        match v {
            Some(ev) => {
                self.extra.get_or_insert_with(Default::default).jump_to_event =
                    Some(ev.into_boxed_str());
            }
            None => {
                if let Some(extra) = self.extra.as_deref_mut() {
                    extra.jump_to_event = None;
                }
            }
        }
    }

    pub fn err_message(&self) -> Option<&str> {
        self.extra
            .as_deref()
            .and_then(|e| e.err_message.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GotoLabelData {
    pub name: Box<str>,
    pub key: Box<str>,
    pub is_duplicate: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvalidLineData {
    pub raw: Box<str>,
    pub message: Box<str>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LineKind {
    Instruction(InstructionNode),
    GotoLabel(Box<GotoLabelData>),
    Invalid(Box<InvalidLineData>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogicalLine {
    pub line_no: i32,
    pub kind: LineKind,
}

impl LogicalLine {
    pub fn is_error(&self) -> bool {
        match &self.kind {
            LineKind::GotoLabel(g) => g.is_duplicate,
            LineKind::Instruction(node) => node.is_error,
            LineKind::Invalid(_) => true,
        }
    }

    pub fn as_instruction(&self) -> Option<&InstructionNode> {
        match &self.kind {
            LineKind::Instruction(node) => Some(node),
            _ => None,
        }
    }

    pub fn as_instruction_mut(&mut self) -> Option<&mut InstructionNode> {
        match &mut self.kind {
            LineKind::Instruction(node) => Some(node),
            _ => None,
        }
    }
}

/// Private `#DIM` definitions of a function in definition order (see `FunctionLabel::private_vars`).
pub type PrivateVarDefs = indexmap::IndexMap<String, UserDefinedVarDef, rustc_hash::FxBuildHasher>;

static EMPTY_PRIVATE_VARS: LazyLock<PrivateVarDefs> = LazyLock::new(PrivateVarDefs::default);
static EMPTY_GOTO_LABELS: LazyLock<HashMap<String, usize>> = LazyLock::new(HashMap::new);

pub fn empty_private_vars() -> &'static PrivateVarDefs {
    &EMPTY_PRIVATE_VARS
}

fn opt_usize_from_u32(v: u32) -> Option<usize> {
    (v != NO_INDEX).then_some(v as usize)
}

fn opt_usize_to_u32(v: Option<usize>) -> u32 {
    v.map_or(NO_INDEX, |n| {
        assert!(n < NO_INDEX as usize, "label length overflow");
        n as u32
    })
}

/// Rare / cold-path label metadata boxed out of [`FunctionLabel`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LabelCold {
    pub private_vars: PrivateVarDefs,
    pub goto_labels: HashMap<String, usize>,
    pub err_message: Option<Box<str>>,
}

#[derive(Debug, Clone, Copy)]
pub struct FileId(u32);

#[derive(Debug, Default)]
pub struct FileTable(Box<[std::sync::Arc<str>]>);

/// Positions keep the table alive when a label is cloned independently of its program.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "ScriptPosition", into = "ScriptPosition")]
pub struct InternedPosition {
    table: std::sync::Arc<FileTable>,
    file: FileId,
    pub line_no: i32,
}

impl InternedPosition {
    pub fn filename(&self) -> &std::sync::Arc<str> {
        &self.table.0[self.file.0 as usize]
    }

    pub fn as_ref(&self) -> PositionRef<'_> {
        PositionRef::new(self.filename(), self.line_no)
    }

    pub fn to_position(&self) -> ScriptPosition {
        self.as_ref().to_owned()
    }
}

impl From<ScriptPosition> for InternedPosition {
    fn from(position: ScriptPosition) -> Self {
        Self {
            table: std::sync::Arc::new(FileTable(Box::new([position.filename]))),
            file: FileId(0),
            line_no: position.line_no,
        }
    }
}

impl From<InternedPosition> for ScriptPosition {
    fn from(position: InternedPosition) -> Self {
        position.to_position()
    }
}

impl PartialEq for InternedPosition {
    fn eq(&self, other: &Self) -> bool {
        self.line_no == other.line_no && self.filename() == other.filename()
    }
}

impl fmt::Display for InternedPosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_position().fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionLabel {
    pub id: LabelId,
    pub name: Box<str>,
    pub key: Box<str>,
    pub position: InternedPosition,
    /// Argument text of `lines`; read it through [`Self::raw_arg_buf`] (empty while packed).
    pub(crate) raw_arg_buf: Box<str>,
    /// Read through [`Self::lines`]: empty while the body is packed.
    pub(crate) lines: Box<[LogicalLine]>,
    #[serde(default, with = "packed::serde_body")]
    packed: Option<Box<PackedBody>>,
    pub params: Box<[FunctionParam]>,
    pub cold: Option<Box<LabelCold>>,
    pub file_order: u32,
    #[serde(default = "unlinked_slot")]
    pub local_slot: u32,
    local_length: u32,
    locals_length: u32,
    arg_length: u32,
    args_length: u32,
    depth: u32,
    pub method_return_type: Option<ValueType>,
    pub is_event: bool,
    pub is_system: bool,
    pub is_only: bool,
    pub is_pri: bool,
    pub is_later: bool,
    pub is_single: bool,
    pub is_called: bool,
    pub is_overloaded: bool,
    pub is_error: bool,
    #[serde(default)]
    pub is_invalid_label: bool,
}

impl FunctionLabel {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: LabelId,
        name: impl Into<Box<str>>,
        key: impl Into<Box<str>>,
        position: impl Into<InternedPosition>,
        file_order: usize,
        is_event: bool,
        is_system: bool,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            key: key.into(),
            position: position.into(),
            raw_arg_buf: Box::from(""),
            lines: Box::new([]),
            packed: None,
            params: Box::new([]),
            cold: None,
            local_slot: u32::MAX,
            file_order: u32::try_from(file_order).expect("file_order overflow"),
            local_length: NO_INDEX,
            locals_length: NO_INDEX,
            arg_length: NO_INDEX,
            args_length: NO_INDEX,
            depth: NO_INDEX,
            method_return_type: None,
            is_event,
            is_system,
            is_only: false,
            is_pri: false,
            is_later: false,
            is_single: false,
            is_called: false,
            is_overloaded: false,
            is_error: false,
            is_invalid_label: false,
        }
    }

    /// The body, decoded on first use when it was packed after loading.
    #[inline]
    pub fn lines(&self) -> &[LogicalLine] {
        match self.packed.as_deref() {
            None => &self.lines,
            Some(packed) => &packed.unpacked().lines,
        }
    }

    /// Argument text the lines' raw spans point into (decoded with [`Self::lines`]).
    #[inline]
    pub fn raw_arg_buf(&self) -> &str {
        match self.packed.as_deref() {
            None => &self.raw_arg_buf,
            Some(packed) => &packed.unpacked().raw_arg_buf,
        }
    }

    /// `lines().len()` without decoding a packed body.
    pub fn line_count(&self) -> usize {
        self.packed.as_deref().map_or(self.lines.len(), PackedBody::line_count)
    }

    /// Instruction lines, without decoding a packed body.
    pub fn instruction_count(&self) -> usize {
        match self.packed.as_deref() {
            Some(packed) => packed.instruction_count(),
            None => self.lines.iter().filter(|l| matches!(l.kind, LineKind::Instruction(_))).count(),
        }
    }

    /// Whether some line is broken, without decoding a packed body.
    pub fn has_error_lines(&self) -> bool {
        match self.packed.as_deref() {
            Some(packed) => packed.has_errors(),
            None => self.lines.iter().any(LogicalLine::is_error),
        }
    }

    pub fn packed_body(&self) -> Option<&PackedBody> {
        self.packed.as_deref()
    }

    /// Replaces the body (and its argument text).
    pub fn set_body(&mut self, lines: Box<[LogicalLine]>, raw_arg_buf: Box<str>) {
        self.packed = None;
        self.lines = lines;
        self.raw_arg_buf = raw_arg_buf;
    }

    /// Mutable lines: a packed body is decoded and stays unpacked.
    pub fn lines_mut(&mut self) -> &mut [LogicalLine] {
        self.unpack_in_place();
        &mut self.lines
    }

    fn unpack_in_place(&mut self) {
        if let Some(packed) = self.packed.take() {
            let body = packed.into_unpacked();
            self.lines = body.lines;
            self.raw_arg_buf = body.raw_arg_buf;
        }
    }

    /// Whether [`Program::pack_bodies`] packs this body: at least [`packed::MIN_PACK_LINES`] lines.
    pub(crate) fn is_packable(&self) -> bool {
        self.packed.is_none() && self.lines.len() >= packed::MIN_PACK_LINES
    }

    /// Packs a body of at least [`packed::MIN_PACK_LINES`] lines (see [`PackedBody`]).
    pub(crate) fn pack_body(&mut self, packer: &mut packed::Packer) {
        if !self.is_packable() {
            return;
        }
        let mut lines = std::mem::take(&mut self.lines);
        let raw_arg_buf = std::mem::take(&mut self.raw_arg_buf);
        let body = PackedBody::pack(&mut lines, &raw_arg_buf, self.position.line_no, packer);
        self.packed = Some(Box::new(body));
    }

    pub fn local_length(&self) -> Option<usize> {
        opt_usize_from_u32(self.local_length)
    }

    pub fn set_local_length(&mut self, v: Option<usize>) {
        self.local_length = opt_usize_to_u32(v);
    }

    pub fn locals_length(&self) -> Option<usize> {
        opt_usize_from_u32(self.locals_length)
    }

    pub fn set_locals_length(&mut self, v: Option<usize>) {
        self.locals_length = opt_usize_to_u32(v);
    }

    pub fn arg_length(&self) -> Option<usize> {
        opt_usize_from_u32(self.arg_length)
    }

    pub fn set_arg_length(&mut self, v: Option<usize>) {
        self.arg_length = opt_usize_to_u32(v);
    }

    pub fn args_length(&self) -> Option<usize> {
        opt_usize_from_u32(self.args_length)
    }

    pub fn set_args_length(&mut self, v: Option<usize>) {
        self.args_length = opt_usize_to_u32(v);
    }

    pub fn depth(&self) -> Option<u32> {
        (self.depth != NO_INDEX).then_some(self.depth)
    }

    pub fn set_depth(&mut self, v: Option<u32>) {
        self.depth = v.map_or(NO_INDEX, |d| {
            assert!(d < NO_INDEX, "depth overflow");
            d
        });
    }

    pub fn private_vars(&self) -> &PrivateVarDefs {
        self.cold.as_deref().map_or(&EMPTY_PRIVATE_VARS, |c| &c.private_vars)
    }

    pub fn private_vars_mut(&mut self) -> &mut PrivateVarDefs {
        &mut self.cold.get_or_insert_with(Default::default).private_vars
    }

    pub fn goto_labels(&self) -> &HashMap<String, usize> {
        self.cold.as_deref().map_or(&EMPTY_GOTO_LABELS, |c| &c.goto_labels)
    }

    pub fn err_message(&self) -> Option<&str> {
        self.cold.as_deref().and_then(|c| c.err_message.as_deref())
    }

    pub fn mark_error(&mut self, msg: impl Into<String>) {
        self.is_error = true;
        self.cold.get_or_insert_with(Default::default).err_message =
            Some(msg.into().into_boxed_str());
    }

    pub fn add_goto_label(&mut self, name: &str, key: String, line_idx: usize) -> Result<(), String> {
        self.add_goto_label_in_lines(name, key, line_idx, None)
    }

    pub(crate) fn add_goto_label_with_lines(
        &mut self,
        name: &str,
        key: String,
        line_idx: usize,
        lines: &[LogicalLine],
    ) -> Result<(), String> {
        self.add_goto_label_in_lines(name, key, line_idx, Some(lines))
    }

    fn add_goto_label_in_lines(
        &mut self,
        name: &str,
        key: String,
        line_idx: usize,
        lines_override: Option<&[LogicalLine]>,
    ) -> Result<(), String> {
        if let Some(&prev_idx) = self.goto_labels().get(&key) {
            let lines = lines_override.unwrap_or(&self.lines);
            let prev_line = lines.get(prev_idx).map(|l| l.line_no).unwrap_or(0);
            return Err(format!(
                "ラベル\"${name}\"は既に{prev_line}行目で定義されています"
            ));
        }
        self.cold
            .get_or_insert_with(Default::default)
            .goto_labels
            .insert(key, line_idx);
        Ok(())
    }

    /// Shrinks `raw_arg_buf` after Pass 3 so lines whose arguments were already reduced or
    /// folded to `Void` don't keep unused source text pinned in RAM.
    pub fn compact_raw_arg_buf(&mut self) {
        let retained_bytes: usize = self
            .lines
            .iter()
            .filter_map(LogicalLine::as_instruction)
            .filter(|n| n.raw_len > 0)
            .map(|n| n.raw_len as usize)
            .sum();
        if retained_bytes == 0 {
            if !self.raw_arg_buf.is_empty() {
                self.raw_arg_buf = Box::from("");
            }
            return;
        }
        if retained_bytes >= self.raw_arg_buf.len() {
            return;
        }
        let mut compacted = String::with_capacity(retained_bytes);
        for line in &mut self.lines {
            let Some(node) = line.as_instruction_mut() else {
                continue;
            };
            if node.raw_len == 0 {
                continue;
            }
            let start = u32::try_from(compacted.len()).expect("raw_arg_buf overflow");
            compacted.push_str(node.raw_arg(&self.raw_arg_buf));
            node.set_raw_span(start, node.raw_len);
        }
        self.raw_arg_buf = compacted.into_boxed_str();
    }

    pub fn line_position(&self, line_idx: usize) -> ScriptPosition {
        let line_no = self
            .lines()
            .get(line_idx)
            .map_or(self.position.line_no, |l| l.line_no);
        ScriptPosition::new(self.position.filename().clone(), line_no)
    }

    pub fn line_pos_ref(&self, line_idx: usize) -> PositionRef<'_> {
        let line_no = self
            .lines()
            .get(line_idx)
            .map_or(self.position.line_no, |l| l.line_no);
        PositionRef::new(self.position.filename(), line_no)
    }

    pub fn pos_for_line(&self, line_no: i32) -> ScriptPosition {
        ScriptPosition::new(self.position.filename().clone(), line_no)
    }

    pub fn to_user_method_signature(&self) -> Option<UserMethodSignature> {
        let ret_type = self.method_return_type?;
        let params = self
            .params
            .iter()
            .map(|p| UserMethodParam {
                value_type: p.var.value_type,
                is_ref: p.is_ref,
                ref_dims: p.ref_dims,
                ref_is_chara: p.ref_is_chara,
                default_val: p.default_val.clone(),
            })
            .collect();
        Some(UserMethodSignature {
            ret_type,
            params,
            unchecked_args: false,
        })
    }
}

/// Event dispatch buckets matching `LabelDictionary.SortLabels`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventLabelBucket {
    pub only_label: Option<LabelId>,
    pub pri_labels: Vec<LabelId>,
    pub normal_labels: Vec<LabelId>,
    pub later_labels: Vec<LabelId>,
}

impl EventLabelBucket {
    /// Execution order respecting `#ONLY` vs `#PRI` -> normal -> `#LATER`.
    pub fn ordered_labels(&self) -> Vec<LabelId> {
        if let Some(only) = self.only_label {
            return vec![only];
        }
        let mut out = Vec::with_capacity(
            self.pri_labels.len() + self.normal_labels.len() + self.later_labels.len(),
        );
        out.extend_from_slice(&self.pri_labels);
        out.extend_from_slice(&self.normal_labels);
        out.extend_from_slice(&self.later_labels);
        out
    }
}

/// Complete loaded & linked ERB program IR (`LabelDictionary.cs` + `ErbLoader.cs`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(from = "SavedProgram")]
pub struct Program {
    pub labels: Vec<FunctionLabel>,
    #[serde(skip)]
    pub files: std::sync::Arc<FileTable>,
    pub event_labels: BTreeMap<String, EventLabelBucket>,
    pub non_event_labels: HashMap<String, LabelId>,
    pub overloads: HashMap<String, Vec<LabelId>>,
    /// Generation counter bumped on hot-reload candidate swap.
    #[serde(skip)]
    pub generation: u64,
    /// ENUMFUNC* 用のソート・重複除去済み関数名 (初回参照時に作成)。
    #[serde(skip)]
    pub function_name_cache: FunctionNameCache,
    /// EXISTFUNCTION 用: 関数名 → 最初のラベル (完全一致 / 大文字化)。初回参照時に作成。
    #[serde(skip)]
    pub function_lookup_cache: FunctionLookupCache,
    #[serde(skip)]
    pub method_call_cache: MethodCallCache,
    /// The first load error that makes C# `ErbLoader.LoadErbFiles` return `noError = false`
    /// (a failed `#` line, an invalid label, or a line that could not be parsed). Unless
    /// CompatiErrorLine is on, C# refuses to begin TITLE after such a load.
    pub load_error: Option<ErbLoadError>,
    /// Set when the ERH header load failed (C# `LoadHeaderFiles` returned false): the program
    /// is empty and start-up stops with "ERHの読み込み中にエラーが発生したため処理を終了しました".
    #[serde(skip)]
    pub header_load_error: Option<ErbLoadError>,
}

/// See [`Program::load_error`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErbLoadError {
    pub file: String,
    pub line_no: i64,
    pub message: String,
}

#[derive(Deserialize)]
struct SavedProgram {
    labels: Vec<FunctionLabel>,
    event_labels: BTreeMap<String, EventLabelBucket>,
    non_event_labels: HashMap<String, LabelId>,
    overloads: HashMap<String, Vec<LabelId>>,
    #[serde(default)]
    load_error: Option<ErbLoadError>,
}

impl From<SavedProgram> for Program {
    fn from(saved: SavedProgram) -> Self {
        let mut labels = saved.labels;
        let mut files = indexmap::IndexSet::<std::sync::Arc<str>>::new();
        for label in &mut labels {
            let (index, _) = files.insert_full(label.position.filename().clone());
            label.position.file = FileId(u32::try_from(index).expect("file index overflow"));
        }
        let files = std::sync::Arc::new(FileTable(files.into_iter().collect()));
        for label in &mut labels {
            label.position.table = files.clone();
        }
        Self {
            labels, files, event_labels: saved.event_labels,
            non_event_labels: saved.non_event_labels, overloads: saved.overloads,
            load_error: saved.load_error,
            ..Default::default()
        }
    }
}

/// Calls on the same instruction share a cache only for identical method names and case rules.
type MethodNames = rustc_hash::FxHashMap<Box<str>, LabelId>;
type CallSites = rustc_hash::FxHashMap<(LineId, bool), MethodNames>;

#[derive(Debug, Default)]
pub struct MethodCallCache(std::sync::RwLock<CallSites>);

impl Clone for MethodCallCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for Program {
    fn eq(&self, other: &Self) -> bool {
        self.labels == other.labels
            && self.event_labels == other.event_labels
            && self.non_event_labels == other.non_event_labels
            && self.overloads == other.overloads
    }
}

/// 関数名 → ラベルの索引キャッシュ ([`FunctionNameCache`] と同じく比較・複製では無視)。
#[derive(Debug, Default)]
pub struct FunctionLookupCache(std::sync::OnceLock<(HashMap<String, LabelId>, HashMap<String, LabelId>)>);

impl Clone for FunctionLookupCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for FunctionLookupCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// 関数名一覧のキャッシュ。ラベル名はロード後に変わらないので一度だけ作る。
/// 比較・複製ではキャッシュ内容を無視する (Program の同値性に影響させない)。
#[derive(Debug, Default)]
pub struct FunctionNameCache(std::sync::OnceLock<Vec<String>>);

impl Clone for FunctionNameCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for FunctionNameCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Program {
    pub(crate) fn with_files(files: impl Iterator<Item = std::sync::Arc<str>>) -> Self {
        Self {
            files: std::sync::Arc::new(FileTable(files.collect())),
            ..Default::default()
        }
    }

    pub(crate) fn interned_position(&self, file_order: usize, line_no: i32) -> InternedPosition {
        InternedPosition {
            table: self.files.clone(),
            file: FileId(u32::try_from(file_order).expect("file index overflow")),
            line_no,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.method_call_cache = MethodCallCache::default();
    }

    /// ソート・重複除去済みの関数名 (EM+EE `ENUMFUNCBEGINSWITH` など)。毎回 14k 件を複製・ソートしていたのを一度だけにする。
    /// ラベル順で最初に名前が一致するラベル (`ignore_case` なら大文字化して比較)。
    /// 以前は呼び出しのたびに全ラベルを線形走査していた (EXISTFUNCTION で 1 回 20µs 超)。
    pub fn find_label_by_name(&self, name: &str, ignore_case: bool) -> Option<LabelId> {
        let (exact, upper) = self.function_lookup_cache.0.get_or_init(|| {
            let (mut exact, mut upper) = (HashMap::new(), HashMap::new());
            for (i, l) in self.labels.iter().enumerate() {
                exact.entry(l.name.to_string()).or_insert(LabelId(i));
                upper.entry(l.name.to_uppercase()).or_insert(LabelId(i));
            }
            (exact, upper)
        });
        let hit = exact.get(name).copied();
        if !ignore_case {
            return hit;
        }
        // 元の実装は「完全一致 または 大文字化一致」の最初のラベルを返していた。
        match (hit, upper.get(&name.to_uppercase()).copied()) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (a, b) => a.or(b),
        }
    }

    pub fn sorted_function_names(&self) -> &[String] {
        self.function_name_cache.0.get_or_init(|| {
            let mut names: Vec<String> = self.labels.iter().map(|l| l.name.to_string()).collect();
            names.sort();
            names.dedup();
            names
        })
    }

    pub fn get_label(&self, id: LabelId) -> &FunctionLabel {
        &self.labels[id.0]
    }

    pub fn get_label_mut(&mut self, id: LabelId) -> &mut FunctionLabel {
        &mut self.labels[id.0]
    }

    pub fn resolve_non_event(&self, key: &str) -> Option<LabelId> {
        self.non_event_labels.get(key).copied()
    }

    pub fn resolve_method_call(
        &self,
        site: Option<LineId>,
        name: &str,
        ignore_case: bool,
        normalize: impl FnOnce(&str) -> String,
    ) -> Option<LabelId> {
        let Some(site) = site else {
            return self.resolve_non_event(&normalize(name));
        };
        let site_key = (site, ignore_case);
        if let Some(id) = self.method_call_cache.0.read().unwrap()
            .get(&site_key).and_then(|names| names.get(name))
        {
            return Some(*id);
        }
        let key = normalize(name);
        let id = self.resolve_non_event(&key)?;
        let label = self.get_label(id);
        if !label.is_overloaded && !label.is_event && !self.overloads.contains_key(&key)
            && !self.event_labels.contains_key(&key)
        {
            self.method_call_cache.0.write().unwrap().entry(site_key).or_default().insert(name.into(), id);
        }
        Some(id)
    }

    pub fn event_bucket(&self, key: &str) -> Option<&EventLabelBucket> {
        self.event_labels.get(key)
    }

    pub fn function_count(&self) -> usize {
        self.labels.len()
    }

    pub fn total_lines(&self) -> usize {
        self.labels.iter().map(FunctionLabel::line_count).sum()
    }

    pub fn instruction_count(&self) -> usize {
        self.labels.iter().map(FunctionLabel::instruction_count).sum()
    }

    /// Packs the bodies of all labels on worker threads (see [`PackedBody`]).
    pub fn pack_bodies(&mut self) {
        const CHUNK: usize = 64;
        const MAX_WORKERS: usize = 8;
        let workers = emuera_core::parallel::worker_count(self.labels.len().div_ceil(CHUNK), MAX_WORKERS);
        if workers <= 1 {
            let mut packer = packed::Packer::new();
            for label in &mut self.labels {
                label.pack_body(&mut packer);
            }
            return;
        }
        let chunks = std::sync::Mutex::new(self.labels.chunks_mut(CHUNK));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    let mut packer = packed::Packer::new();
                    loop {
                        let next = chunks.lock().unwrap_or_else(|e| e.into_inner()).next();
                        let Some(chunk) = next else { break };
                        for label in chunk {
                            label.pack_body(&mut packer);
                        }
                    }
                });
            }
        });
        // Each worker's allocator pages would keep the packed bytes it made, every page partly
        // used once the worker is gone (Sin: 27 MiB more after loading than with four
        // workers): allocate them again here so those pages empty out.
        for label in &mut self.labels {
            if let Some(packed) = label.packed.take() {
                label.packed = Some(Box::new(packed.rehome()));
            }
        }
    }

    /// Groups loaded labels into event buckets and non-event map, handling overloads, `#ONLY`/`#PRI`/`#LATER`,
    /// and registering `#FUNCTION`/`#FUNCTIONS` signatures on `idents` (`LabelDictionary.SortLabels`).
    pub fn sort_labels(
        &mut self,
        idents: &mut IdentifierDictionary,
        config: &Config,
        diag: &mut DiagnosticSink,
    ) {
        self.method_call_cache = MethodCallCache::default();
        self.event_labels.clear();
        self.non_event_labels.clear();
        self.overloads.clear();

        // Sort deterministic order before bucketing: file_order, then line_no.
        // We keep label ids stable in self.labels and record sorted LabelId indices.
        let mut sorted_ids: Vec<LabelId> = (0..self.labels.len()).map(LabelId).collect();
        sorted_ids.sort_by_key(|&id| {
            let l = &self.labels[id.0];
            (l.file_order, l.position.line_no)
        });

        let mut max_event_local: HashMap<String, usize> = HashMap::new();
        let mut max_event_locals: HashMap<String, usize> = HashMap::new();

        for id in sorted_ids {
            let (
                key,
                name,
                pos,
                is_event,
                is_err,
                is_invalid_label,
                is_only,
                is_pri,
                is_later,
                local_len,
                locals_len,
            ) = {
                let l = &self.labels[id.0];
                (
                    l.key.to_string(),
                    l.name.to_string(),
                    l.position.to_position(),
                    l.is_event,
                    l.is_error,
                    l.is_invalid_label,
                    l.is_only,
                    l.is_pri,
                    l.is_later,
                    l.local_length(),
                    l.locals_length(),
                )
            };
            if is_invalid_label {
                continue;
            }
            if is_event {
                if is_err {
                    continue;
                }
                if let Some(n) = local_len {
                    max_event_local
                        .entry(key.clone())
                        .and_modify(|v| *v = (*v).max(n))
                        .or_insert(n);
                }
                if let Some(n) = locals_len {
                    max_event_locals
                        .entry(key.clone())
                        .and_modify(|v| *v = (*v).max(n))
                        .or_insert(n);
                }
                let bucket = self.event_labels.entry(key.clone()).or_default();
                if is_only {
                    if bucket.only_label.is_some() {
                        diag.warn(
                            format!("イベント関数@{name}に#ONLYが複数指定されています"),
                            Some(pos),
                            WarningLevel::Warn,
                        );
                    } else {
                        bucket.only_label = Some(id);
                    }
                    continue;
                }
                if is_pri {
                    bucket.pri_labels.push(id);
                }
                if is_later {
                    bucket.later_labels.push(id);
                }
                if !is_pri && !is_later {
                    bucket.normal_labels.push(id);
                }
            } else if let Some(&existing_id) = self.non_event_labels.get(&key) {
                self.labels[id.0].is_overloaded = true;
                let existing_pos = self.labels[existing_id.0].position.to_position();
                self.overloads.entry(key.clone()).or_default().push(id);
                // C# `ErbLoader.cs:371-379`: `AllowFunctionOverloading` / `WarnFunctionOverloading`
                // apply to overriding built-in system functions; duplicate user non-event functions
                // keep the first definition and emit a Level-1 warning only when
                // `WarnNormalFunctionOverloading` or analysis mode is enabled.
                if config.warn_normal_function_overloading || diag.analysis_mode {
                    diag.warn(
                        format!(
                            "関数@{name}は既に{}({}行目)で定義されているため無視されます",
                            existing_pos.filename, existing_pos.line_no
                        ),
                        Some(pos),
                        WarningLevel::Warn,
                    );
                }
            } else {
                self.non_event_labels.insert(key.clone(), id);
                if let Some(mut sig) = self.labels[id.0].to_user_method_signature() {
                    if is_err {
                        sig.unchecked_args = true;
                    }
                    idents.register_user_method_sig(&name, sig);
                }
            }
        }

        // Unify LOCAL / LOCALS lengths across shared event functions (`LabelDictionary.SortLabels`).
        for label in &mut self.labels {
            if label.is_event && !label.is_error {
                if let Some(&max_n) = max_event_local.get(&*label.key) {
                    label.set_local_length(Some(max_n));
                }
                if let Some(&max_s) = max_event_locals.get(&*label.key) {
                    label.set_locals_length(Some(max_s));
                }
            }
        }
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;
    use crate::ast::{Expr, VariableRef};
    use std::mem::size_of;

    #[test]
    fn ir_and_ast_type_sizes_stay_within_budget() {
        assert!(
            size_of::<InstructionNode>() <= 40,
            "InstructionNode size = {}",
            size_of::<InstructionNode>()
        );
        assert!(
            size_of::<LogicalLine>() <= 48,
            "LogicalLine size = {}",
            size_of::<LogicalLine>()
        );
        assert!(
            size_of::<FunctionLabel>() <= 160,
            "FunctionLabel size = {}",
            size_of::<FunctionLabel>()
        );
        assert!(
            size_of::<Expr>() <= 32,
            "Expr size = {}",
            size_of::<Expr>()
        );
        assert!(
            size_of::<VariableRef>() <= 56,
            "VariableRef size = {}",
            size_of::<VariableRef>()
        );
        assert!(
            size_of::<InstructionArg>() <= 40,
            "InstructionArg size = {}",
            size_of::<InstructionArg>()
        );
    }
}

#[cfg(test)]
mod file_table_tests {
    use super::*;

    #[test]
    fn positions_compare_by_filename_across_file_tables() {
        let a = Program::with_files(["a.erb", "b.erb"].into_iter().map(Into::into));
        let b = Program::with_files(["b.erb", "a.erb"].into_iter().map(Into::into));
        assert_eq!(a.interned_position(0, 7), b.interned_position(1, 7));
        assert_ne!(a.interned_position(0, 7), b.interned_position(0, 7));
        let json = serde_json::to_value(a.interned_position(0, 7)).unwrap();
        assert_eq!(json, serde_json::json!({"filename":"a.erb","line_no":7}));
    }
}
