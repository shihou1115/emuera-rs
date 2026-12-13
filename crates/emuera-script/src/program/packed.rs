//! Compressed function bodies.
//!
//! Most of a large variant's script never runs in a session: kojo files repeat the template's
//! branches for every character (mostly left as shipped), and only the characters on screen are
//! called. After loading, every body of at least [`MIN_PACK_LINES`] lines is encoded without
//! absolute positions and deflated; the first [`super::FunctionLabel::lines`] call decodes it once.
//!
//! Line numbers live in a stream of their own, so hot reload can tell two packed bodies that
//! differ only in where their lines sit apart from changed ones without decoding them
//! ([`PackedBody::same_instructions`]).
//! Arguments the loader already parsed (call targets with converted arguments, or every
//! argument when the game reduces them on load) can't be rebuilt from text: they are kept as they
//! are and moved into the decoded lines.

use std::sync::OnceLock;

use zlib_rs::{Deflate, DeflateFlush, Inflate, InflateFlush, Status, compress_bound};

use super::{
    GotoLabelData, InstructionExtra, InstructionNode, InvalidLineData, LazyArg, LineKind, LogicalLine,
    NO_INDEX,
};
use crate::argument::InstructionArg;
use crate::instruction::FunctionCode;

/// Smaller bodies are left as they are: they hold little and many are called early.
pub(crate) const MIN_PACK_LINES: usize = 16;

const KIND_INSTRUCTION: u8 = 0;
const KIND_GOTO: u8 = 1;
const KIND_INVALID: u8 = 2;
const KIND_MASK: u8 = 3;
const F_ERROR: u8 = 1 << 2;
const F_EXTRA: u8 = 1 << 3;
const F_RAW: u8 = 1 << 4;
const ARG_SHIFT: u8 = 5;
const ARG_NONE: u8 = 0;
const ARG_VOID: u8 = 1;
const ARG_KEPT: u8 = 2;

/// A deflated function body; see the module docs.
#[derive(Clone)]
pub struct PackedBody {
    instructions: Box<[u8]>,
    line_nos: Box<[u8]>,
    /// Parsed arguments in line order; emptied (moved into `unpacked`) by decoding.
    args: Box<[LazyArg]>,
    instructions_len: u32,
    line_nos_len: u32,
    /// Line number of the label: `line_nos` counts from it.
    base_line_no: i32,
    line_count: u32,
    instruction_count: u32,
    raw_len: u32,
    has_errors: bool,
    unpacked: OnceLock<UnpackedBody>,
}

#[derive(Clone)]
pub(crate) struct UnpackedBody {
    pub(crate) lines: Box<[LogicalLine]>,
    pub(crate) raw_arg_buf: Box<str>,
}

/// Compares the decoded bodies (decoding both).
impl PartialEq for PackedBody {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.unpacked(), other.unpacked());
        a.lines == b.lines && a.raw_arg_buf == b.raw_arg_buf
    }
}

impl std::fmt::Debug for PackedBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackedBody")
            .field("line_count", &self.line_count)
            .field("packed_bytes", &(self.instructions.len() + self.line_nos.len()))
            .field("kept_args", &self.args.len())
            .field("unpacked", &self.unpacked.get().is_some())
            .finish()
    }
}

impl PackedBody {
    /// Encodes `lines` (taking their already parsed heap arguments) and deflates the result.
    pub(crate) fn pack(
        lines: &mut [LogicalLine],
        raw_arg_buf: &str,
        base_line_no: i32,
        packer: &mut Packer,
    ) -> Self {
        let Packer { compress, ir, nos, out } = packer;
        ir.clear();
        nos.clear();
        let mut args = Vec::new();
        let (mut prev, mut raw_len, mut instruction_count, mut has_errors) = (base_line_no, 0usize, 0u32, false);
        for (i, line) in lines.iter_mut().enumerate() {
            put_varint(nos, zigzag(i64::from(line.line_no) - i64::from(prev)));
            prev = line.line_no;
            has_errors |= line.is_error();
            match &mut line.kind {
                LineKind::Instruction(node) => {
                    instruction_count += 1;
                    let raw = node.raw_arg(raw_arg_buf);
                    raw_len += raw.len();
                    let arg = match node.arg.get() {
                        None => ARG_NONE,
                        Some(InstructionArg::Void) => ARG_VOID,
                        Some(_) => {
                            args.push(std::mem::take(&mut node.arg));
                            ARG_KEPT
                        }
                    };
                    let mut tag = KIND_INSTRUCTION | (arg << ARG_SHIFT);
                    if node.is_error {
                        tag |= F_ERROR;
                    }
                    if node.extra.is_some() {
                        tag |= F_EXTRA;
                    }
                    if !raw.is_empty() {
                        tag |= F_RAW;
                    }
                    ir.push(tag);
                    put_varint(ir, u64::from(node.code.index()));
                    if node.code.uses_jump_label() {
                        put_varint(ir, u64::from(node.jump_target.wrapping_add(1)));
                    } else {
                        put_varint(ir, relative(node.jump_target, i));
                    }
                    put_varint(ir, relative(node.jump_to_end, i));
                    if !raw.is_empty() {
                        put_str(ir, raw);
                    }
                    if let Some(extra) = &node.extra {
                        put_varint(ir, extra.case_jumps.len() as u64);
                        for &target in extra.case_jumps.iter() {
                            put_varint(ir, relative(target, i));
                        }
                        put_opt_str(ir, extra.jump_to_event.as_deref());
                        put_opt_str(ir, extra.err_message.as_deref());
                    }
                }
                LineKind::GotoLabel(goto) => {
                    ir.push(KIND_GOTO);
                    put_str(ir, &goto.name);
                    put_str(ir, &goto.key);
                    ir.push(u8::from(goto.is_duplicate));
                }
                LineKind::Invalid(invalid) => {
                    ir.push(KIND_INVALID);
                    put_str(ir, &invalid.raw);
                    put_str(ir, &invalid.message);
                }
            }
        }
        Self {
            instructions: deflate(compress, ir, out),
            line_nos: deflate(compress, nos, out),
            args: args.into_boxed_slice(),
            instructions_len: len_u32(ir.len()),
            line_nos_len: len_u32(nos.len()),
            base_line_no,
            line_count: len_u32(lines.len()),
            instruction_count,
            raw_len: len_u32(raw_len),
            has_errors,
            unpacked: OnceLock::new(),
        }
    }

    /// Allocates the packed bytes and kept arguments again on the calling thread (box the
    /// result there too).
    pub(crate) fn rehome(mut self) -> Self {
        let body = &mut self;
        body.instructions = Box::from(&*body.instructions);
        body.line_nos = Box::from(&*body.line_nos);
        if !body.args.is_empty() {
            let args = std::mem::take(&mut body.args).into_vec();
            let mut moved = Vec::with_capacity(args.len());
            moved.extend(args);
            body.args = moved.into_boxed_slice();
        }
        self
    }

    pub(crate) fn unpacked(&self) -> &UnpackedBody {
        self.unpacked.get_or_init(|| self.unpack())
    }

    pub(crate) fn into_unpacked(mut self) -> UnpackedBody {
        self.unpacked.take().unwrap_or_else(|| self.unpack())
    }

    pub fn line_count(&self) -> usize {
        self.line_count as usize
    }

    pub fn instruction_count(&self) -> usize {
        self.instruction_count as usize
    }

    /// Whether any line is broken (an `is_error` instruction, an invalid line, a duplicate label).
    pub fn has_errors(&self) -> bool {
        self.has_errors
    }

    pub fn is_unpacked(&self) -> bool {
        self.unpacked.get().is_some()
    }

    /// Bytes held by the packed form (not counting a decoded copy).
    pub fn packed_bytes(&self) -> usize {
        self.instructions.len() + self.line_nos.len() + self.args.len() * size_of::<LazyArg>()
    }

    /// Same instructions, jumps, argument text and load-time arguments; line numbers may differ.
    /// `None` once either body was decoded (its arguments then live in the decoded lines).
    pub fn same_instructions(&self, other: &Self) -> Option<bool> {
        (!self.is_unpacked() && !other.is_unpacked())
            .then(|| self.instructions == other.instructions && self.args == other.args)
    }

    fn unpack(&self) -> UnpackedBody {
        let ir = inflate(&self.instructions, self.instructions_len as usize);
        let nos = inflate(&self.line_nos, self.line_nos_len as usize);
        let (mut ir, mut nos) = (Reader(&ir), Reader(&nos));
        let mut raw_arg_buf = String::with_capacity(self.raw_len as usize);
        let mut kept = self.args.iter();
        let mut lines = Vec::with_capacity(self.line_count as usize);
        let mut line_no = self.base_line_no;
        for i in 0..self.line_count as usize {
            line_no = i32::try_from(i64::from(line_no) + unzigzag(nos.varint())).expect("packed line number");
            let tag = ir.byte();
            let kind = match tag & KIND_MASK {
                KIND_INSTRUCTION => {
                    let code = u16::try_from(ir.varint())
                        .ok()
                        .and_then(FunctionCode::from_index)
                        .expect("packed instruction code");
                    let mut node = InstructionNode::new(code);
                    node.is_error = tag & F_ERROR != 0;
                    node.jump_target = if code.uses_jump_label() {
                        u32::try_from(ir.varint()).expect("packed label id").wrapping_sub(1)
                    } else {
                        absolute(ir.varint(), i)
                    };
                    node.jump_to_end = absolute(ir.varint(), i);
                    if tag & F_RAW != 0 {
                        let text = ir.str();
                        node.raw_start = len_u32(raw_arg_buf.len());
                        node.raw_len = len_u32(text.len());
                        raw_arg_buf.push_str(text);
                    }
                    if tag & F_EXTRA != 0 {
                        let cases = ir.varint() as usize;
                        let case_jumps = (0..cases).map(|_| absolute(ir.varint(), i)).collect();
                        node.extra = Some(Box::new(InstructionExtra {
                            case_jumps,
                            jump_to_event: ir.opt_str().map(Box::from),
                            err_message: ir.opt_str().map(Box::from),
                        }));
                    }
                    node.arg = match (tag >> ARG_SHIFT) & 3 {
                        ARG_NONE => LazyArg::empty(),
                        ARG_VOID => LazyArg::void(),
                        // Moved, not cloned: a game that reduces every argument on load keeps
                        // most of its memory here. `unpacked` runs this once.
                        _ => kept.next().expect("packed argument").take_shared(),
                    };
                    LineKind::Instruction(node)
                }
                KIND_GOTO => LineKind::GotoLabel(Box::new(GotoLabelData {
                    name: ir.str().into(),
                    key: ir.str().into(),
                    is_duplicate: ir.byte() != 0,
                })),
                _ => LineKind::Invalid(Box::new(InvalidLineData {
                    raw: ir.str().into(),
                    message: ir.str().into(),
                })),
            };
            lines.push(LogicalLine { line_no, kind });
        }
        debug_assert!(ir.0.is_empty() && nos.0.is_empty() && kept.next().is_none());
        UnpackedBody {
            lines: lines.into_boxed_slice(),
            raw_arg_buf: raw_arg_buf.into_boxed_str(),
        }
    }
}

/// Serde for `FunctionLabel::packed`: written decoded (so a packed label serializes its body),
/// packed again when read.
pub(crate) mod serde_body {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{LogicalLine, PackedBody, Packer};

    pub(crate) fn serialize<S: Serializer>(packed: &Option<Box<PackedBody>>, s: S) -> Result<S::Ok, S::Error> {
        packed
            .as_deref()
            .map(|p| {
                let body = p.unpacked();
                (&*body.lines, &*body.raw_arg_buf, p.base_line_no)
            })
            .serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<PackedBody>>, D::Error> {
        let body: Option<(Vec<LogicalLine>, String, i32)> = Option::deserialize(d)?;
        Ok(body.map(|(mut lines, raw_arg_buf, base_line_no)| {
            Box::new(PackedBody::pack(&mut lines, &raw_arg_buf, base_line_no, &mut Packer::new()))
        }))
    }
}

/// Compressor and scratch buffers reused across [`PackedBody::pack`] calls on one thread,
/// so the packed bytes are the only allocations a packing thread leaves behind.
pub(crate) struct Packer {
    compress: Deflate,
    ir: Vec<u8>,
    nos: Vec<u8>,
    out: Vec<u8>,
}

impl Packer {
    pub(crate) fn new() -> Self {
        // Level 3 packs a large variant noticeably faster than the default 6 for a few
        // percent more bytes.
        Self { compress: Deflate::new(3, false, 15), ir: Vec::new(), nos: Vec::new(), out: Vec::new() }
    }
}

fn len_u32(n: usize) -> u32 {
    u32::try_from(n).expect("packed body too large")
}

fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// A line index as an offset from line `at` (`0` for none).
fn relative(target: u32, at: usize) -> u64 {
    if target == NO_INDEX {
        0
    } else {
        zigzag(i64::from(target) - at as i64) + 1
    }
}

fn absolute(v: u64, at: usize) -> u32 {
    if v == 0 {
        NO_INDEX
    } else {
        u32::try_from(at as i64 + unzigzag(v - 1)).expect("packed jump target")
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn put_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        None => out.push(0),
        Some(s) => {
            put_varint(out, s.len() as u64 + 1);
            out.extend_from_slice(s.as_bytes());
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> u8 {
        let (&b, rest) = self.0.split_first().expect("packed body truncated");
        self.0 = rest;
        b
    }

    fn varint(&mut self) -> u64 {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte();
            v |= u64::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        v
    }

    fn bytes(&mut self, n: usize) -> &'a str {
        let (s, rest) = self.0.split_at(n);
        self.0 = rest;
        std::str::from_utf8(s).expect("packed text")
    }

    fn str(&mut self) -> &'a str {
        let n = self.varint() as usize;
        self.bytes(n)
    }

    fn opt_str(&mut self) -> Option<&'a str> {
        match self.varint() as usize {
            0 => None,
            n => Some(self.bytes(n - 1)),
        }
    }
}

fn deflate(compress: &mut Deflate, input: &[u8], out: &mut Vec<u8>) -> Box<[u8]> {
    compress.reset();
    let needed = compress_bound(input.len()).max(64);
    if out.len() < needed {
        out.resize(needed, 0);
    }
    loop {
        let in_pos = compress.total_in() as usize;
        let out_pos = compress.total_out() as usize;
        if out_pos == out.len() {
            out.resize((out.len() * 2).max(64), 0);
        }
        match compress.compress(&input[in_pos..], &mut out[out_pos..], DeflateFlush::Finish) {
            Ok(Status::StreamEnd) => break,
            Ok(_) => continue,
            Err(e) => panic!("deflate failed: {e:?}"),
        }
    }
    let written = compress.total_out() as usize;
    Box::from(&out[..written])
}

fn inflate(input: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    let mut inf = Inflate::new(false, 15);
    match inf.decompress(input, &mut out, InflateFlush::Finish) {
        Ok(Status::StreamEnd) => {
            assert_eq!(inf.total_out() as usize, len);
            out
        }
        Ok(status) => panic!("inflate packed body incomplete: {status:?}"),
        Err(e) => panic!("inflate packed body failed: {e:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::erb_loader::{ErbLoadOptions, ErbLoader, ErbSourceFile};
    use crate::ident::IdentifierDictionary;
    use crate::program::{FunctionLabel, Program};
    use emuera_core::{Config, DiagnosticSink, RenameMap, ReplaceConfig};
    use emuera_data::{ConstantData, GameBase, VariableData};

    /// Covers every kind of line and jump the encoder writes.
    const MAIN: &str = "\
@SYSTEM_TITLE
#DIM LIST, 3
LOCAL = 1

IF LOCAL == 1
    PRINTL 一つ目
ELSEIF LOCAL == 2
    PRINTFORML %\"二つ目\"%
ELSE
    PRINTW 三つ目
ENDIF
; comment between lines
SELECTCASE LOCAL
    CASE 1
        PRINTL c1
    CASE 2 TO 5, 7
        PRINTL c2
    CASEELSE
        PRINTL ce
ENDSELECT
FOR LOCAL:1, 0, 3
    SIF LOCAL:1 == 2
        CONTINUE
    LIST:(LOCAL:1) += LOCAL:1
NEXT
$LOOP
LOCAL += 1
SIF LOCAL < 3
    GOTO LOOP
$LOOP
CALL SUB, 1, \"x\"
TRYCALL NOSUCH
CALLFORM SU{\"B\"}
REPEAT 2
    PRINTFORM {COUNT}
REND
WHILE 0
WEND
PRINTDATA
    DATA a
    DATAFORM b{1}
ENDDATA
GOTO NOWHERE
NOT_AN_INSTRUCTION ???
RETURN 0

@SUB, ARG, ARGS
PRINTFORML {ARG} %ARGS%
";

    fn load(opts: ErbLoadOptions) -> Program {
        let config = Config { ignore_case: true, ..Config::default() };
        let replace = ReplaceConfig::default();
        let constant = ConstantData::new();
        let mut vars = VariableData::new(GameBase::default(), &constant, &replace);
        let mut idents = IdentifierDictionary::new(&config, &constant);
        let mut diag = DiagnosticSink::new(0, false);
        let sources = [ErbSourceFile { filename: "MAIN.ERB".into(), content: MAIN.into() }];
        ErbLoader::load_erb_sources(
            &sources, &config, &replace, &RenameMap::default(), &constant, &mut vars, &mut idents,
            &mut diag, opts,
        )
        .unwrap()
    }

    /// Everything a line means: its raw span may move inside the rebuilt argument text.
    fn line_view(line: &LogicalLine, buf: &str) -> String {
        match &line.kind {
            LineKind::Instruction(n) => format!(
                "{} {:?} err={} line={:?} end={:?} label={:?} cases={:?} event={:?} msg={:?} raw={:?} arg={:?}",
                line.line_no,
                n.code,
                n.is_error,
                n.jump_to_line(),
                n.jump_to_end(),
                n.jump_to_label(),
                n.case_jumps(),
                n.jump_to_event(),
                n.err_message(),
                n.raw_arg(buf),
                n.arg.get(),
            ),
            other => format!("{} {other:?}", line.line_no),
        }
    }

    fn body_view(label: &FunctionLabel) -> Vec<String> {
        let buf = label.raw_arg_buf();
        label.lines().iter().map(|l| line_view(l, buf)).collect()
    }

    #[test]
    fn packing_round_trips_every_line() {
        for force_reduce_all in [false, true] {
            let opts = ErbLoadOptions { force_reduce_all, keep_bodies_unpacked: true, ..Default::default() };
            let mut program = load(opts);
            let expected: Vec<_> = program.labels.iter().map(body_view).collect();
            let counts: Vec<_> = program
                .labels
                .iter()
                .map(|l| (l.line_count(), l.instruction_count(), l.has_error_lines()))
                .collect();
            program.pack_bodies();
            let main = &program.labels[0];
            assert!(main.line_count() >= MIN_PACK_LINES);
            let packed = main.packed_body().expect("the long function is packed");
            assert!(!packed.is_unpacked() && packed.has_errors());
            assert!(program.labels[1].packed_body().is_none(), "short functions stay as they are");
            for (i, label) in program.labels.iter().enumerate() {
                assert_eq!((label.line_count(), label.instruction_count(), label.has_error_lines()), counts[i]);
                assert_eq!(body_view(label), expected[i], "label {i}, reduce-all {force_reduce_all}");
            }
            assert!(program.labels[0].packed_body().unwrap().is_unpacked());
            program.labels[0].lines_mut();
            assert!(program.labels[0].packed_body().is_none());
            assert_eq!(body_view(&program.labels[0]), expected[0]);
        }
    }

    #[test]
    fn reduced_arguments_of_packed_bodies_are_built_again_from_their_text() {
        let program = load(ErbLoadOptions { force_reduce_all: true, ..Default::default() });
        let instructions = |label: &FunctionLabel| {
            let buf = label.raw_arg_buf().to_owned();
            label
                .lines()
                .iter()
                .filter_map(LogicalLine::as_instruction)
                .map(|n| (n.code, n.arg.get().cloned(), n.raw_arg(&buf).to_owned()))
                .collect::<Vec<_>>()
        };
        let main = instructions(&program.labels[0]);
        let rebuilt = main.iter().filter(|(code, _, raw)| !code.is_link_checked() && !raw.is_empty());
        assert!(rebuilt.clone().count() > 10);
        assert!(rebuilt.clone().all(|(_, arg, _)| arg.is_none()), "parsed only to report errors at load");
        assert!(main.iter().any(|(code, arg, _)| *code == FunctionCode::CALL && arg.is_some()), "linked");
        // A body too short to pack keeps its arguments parsed, as before.
        let sub = instructions(&program.labels[1]);
        assert!(sub.iter().all(|(_, arg, raw)| arg.is_some() && raw.is_empty()), "{sub:?}");
    }

    #[test]
    fn packed_bodies_compare_without_line_numbers() {
        let pack = |shift: i32| {
            let mut program = load(ErbLoadOptions { keep_bodies_unpacked: true, ..Default::default() });
            let label = &mut program.labels[0];
            label.position.line_no += shift;
            for line in label.lines.iter_mut() {
                line.line_no += shift;
            }
            label.pack_body(&mut Packer::new());
            program.labels.swap_remove(0)
        };
        let (a, b) = (pack(0), pack(5));
        let (x, y) = (a.packed_body().unwrap(), b.packed_body().unwrap());
        assert_eq!(x.same_instructions(y), Some(true), "the instructions are the same");
        assert_ne!(x, y, "but the lines sit elsewhere");
        assert_eq!(x.same_instructions(y), None, "decoded by the comparison above");
        assert_eq!(b.lines()[0].line_no, a.lines()[0].line_no + 5);
    }

    #[test]
    fn function_codes_round_trip_through_their_index() {
        let mut n = 0u16;
        while let Some(code) = FunctionCode::from_index(n) {
            assert_eq!(code.index(), n);
            n += 1;
        }
        assert!(n > 300, "only {n} codes");
        assert_eq!(FunctionCode::CLEARBGIMAGE.index() + 1, n, "the table reaches the last code");
    }
}
