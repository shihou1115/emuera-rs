use crate::arg_builder::build_instruction_arg;
use crate::argument::{CallArgValue, FunctionParam, InstructionArg, convert_call_args};
use crate::ast::{CaseExpr, Expr, StrFormExpr, StrFormPart, VarTarget, VariableRef};
use crate::erb_parser::{
    BorrowedParsedLine, ParsedLabel, SharpDirective, parse_line_borrowed, parse_sharp_line,
};
use crate::eval::restructure;
use crate::ident::IdentifierDictionary;
use crate::instruction::{FunctionCode, match_close_name};
use crate::parser::{ArgsEndWith, ParseContext, TermEndWith, parse_arguments, parse_expression};
use crate::program::{
    FunctionLabel, GotoLabelData, InstructionNode, InvalidLineData, LabelId, LineKind, LogicalLine,
    Program, empty_private_vars,
};
use crate::value::{EvalContext, HeadlessConsoleQuery, Value, ValueType, VarsRef};
use emuera_core::{
    Config, DiagnosticSink, DisplayWarningFlag, EmueraError, EraStreamReader, LexAnalyzeFlag,
    LexEndWith, LexOptions, LexicalAnalyzer, MacroProvider, PositionRef, ReduceArgumentOnLoadFlag,
    RenameMap, ReplaceConfig, ScriptPosition, Sfmt19937, StringStream, Warning, WarningLevel, Word,
    decode_era_bytes,
};
use emuera_core::parallel::{WORKER_STACK_SIZE, for_each_ordered, worker_count};
use emuera_data::{ConstantData, VariableCode, VariableData};
use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default)]
pub struct ErbLoadOptions {
    pub debug_mode: bool,
    pub analysis_mode: bool,
    pub force_reduce_all: bool,
}

#[derive(Debug, Clone)]
pub struct ErbSourceFile {
    pub filename: String,
    pub content: String,
}

#[derive(Debug, Clone, Copy)]
enum PPFrame {
    SkipStart,
    IfBlock {
        /// Any branch (`[IF]` or previous `[ELSEIF]`) already succeeded in this chain.
        any_taken: bool,
        /// Current branch is active (modulo enclosing frames).
        branch_active: bool,
        in_else: bool,
    },
}

#[derive(Debug, Default)]
struct PPState {
    frames: Vec<PPFrame>,
}

impl PPState {
    fn is_skipping(&self) -> bool {
        self.frames.iter().any(|f| match f {
            PPFrame::SkipStart => true,
            PPFrame::IfBlock { branch_active, .. } => !branch_active,
        })
    }

    fn in_skip_start(&self) -> bool {
        matches!(self.frames.last(), Some(PPFrame::SkipStart))
    }

    /// Processes `[SKIPSTART]`, `[SKIPEND]`, `[IF ...]`, `[IF_DEBUG]`, `[IF_NDEBUG]`,
    /// `[ELSEIF ...]`, `[ELSE]`, `[ENDIF]`. Returns `true` if the line was a preprocessor directive.
    fn try_consume(
        &mut self,
        raw_line: &str,
        idents: &IdentifierDictionary,
        debug_mode: bool,
        diag: &mut DiagnosticSink,
        pos: PositionRef<'_>,
    ) -> bool {
        let trimmed = raw_line.trim();
        if !trimmed.starts_with('[') && !trimmed.starts_with(';') {
            return false;
        }
        let stripped = strip_line_comment_respecting_quotes(trimmed, debug_mode);
        let s = stripped.trim();
        if !s.starts_with('[') || !s.ends_with(']') {
            return false;
        }
        let inner_trimmed = s[1..s.len() - 1].trim();
        if inner_trimmed.is_empty() {
            return false;
        }
        let mut parts = inner_trimmed.splitn(2, char::is_whitespace);
        let kw = parts.next().unwrap_or("").to_ascii_uppercase();
        let rest = parts.next().unwrap_or("").trim();

        if self.in_skip_start() {
            if kw == "SKIPEND" {
                self.frames.pop();
            }
            return true;
        }

        match kw.as_str() {
            "SKIPSTART" => {
                self.frames.push(PPFrame::SkipStart);
                true
            }
            "SKIPEND" => {
                diag.warn(
                    "対応する[SKIPSTART]のない[SKIPEND]です",
                    Some(pos.to_owned()),
                    WarningLevel::Error,
                );
                true
            }
            "IF_DEBUG" => {
                self.frames.push(PPFrame::IfBlock {
                    any_taken: debug_mode,
                    branch_active: debug_mode,
                    in_else: false,
                });
                true
            }
            "IF_NDEBUG" => {
                let cond = !debug_mode;
                self.frames.push(PPFrame::IfBlock {
                    any_taken: cond,
                    branch_active: cond,
                    in_else: false,
                });
                true
            }
            "IF" => {
                let cond = eval_pp_macro_cond(rest, idents, diag, pos);
                self.frames.push(PPFrame::IfBlock {
                    any_taken: cond,
                    branch_active: cond,
                    in_else: false,
                });
                true
            }
            "ELSEIF" => {
                match self.frames.last_mut() {
                    Some(PPFrame::IfBlock {
                        any_taken,
                        branch_active,
                        in_else,
                    }) => {
                        if *in_else {
                            diag.warn(
                                "[ELSE]の後に[ELSEIF]があります",
                                Some(pos.to_owned()),
                                WarningLevel::Error,
                            );
                            *branch_active = false;
                        } else if *any_taken {
                            *branch_active = false;
                        } else {
                            let cond = eval_pp_macro_cond(rest, idents, diag, pos);
                            *any_taken = cond;
                            *branch_active = cond;
                        }
                    }
                    _ => {
                        diag.warn(
                            "対応する[IF]のない[ELSEIF]です",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                    }
                }
                true
            }
            "ELSE" => {
                match self.frames.last_mut() {
                    Some(PPFrame::IfBlock {
                        any_taken,
                        branch_active,
                        in_else,
                    }) => {
                        if *in_else {
                            diag.warn(
                                "[ELSE]が重複しています",
                                Some(pos.to_owned()),
                                WarningLevel::Error,
                            );
                            *branch_active = false;
                        } else {
                            *in_else = true;
                            *branch_active = !*any_taken;
                            *any_taken = true;
                        }
                    }
                    _ => {
                        diag.warn(
                            "対応する[IF]のない[ELSE]です",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                    }
                }
                true
            }
            "ENDIF" => {
                match self.frames.pop() {
                    Some(PPFrame::IfBlock { .. }) => {}
                    _ => {
                        diag.warn(
                            "対応する[IF]のない[ENDIF]です",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                    }
                }
                true
            }
            _ => false,
        }
    }
}

fn eval_pp_macro_cond(
    cond: &str,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    pos: PositionRef<'_>,
) -> bool {
    let token = cond.trim();
    if token.is_empty() {
        diag.warn(
            "[IF]に条件式がありません",
            Some(pos.to_owned()),
            WarningLevel::Error,
        );
        return false;
    }
    let Some(m) = idents.get_macro(token) else {
        return false;
    };
    if m.has_arguments() {
        diag.warn(
            format!("引数付きマクロ\"{token}\"は[IF]に使用できません"),
            Some(pos.to_owned()),
            WarningLevel::Error,
        );
        return false;
    }
    if m.is_null() {
        return true;
    }
    if m.statement.collection.len() == 1
        && matches!(m.statement.collection[0].word, Word::LiteralInt(0))
    {
        return false;
    }
    true
}

fn strip_line_comment_respecting_quotes(line: &str, debug_mode: bool) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let mut chars = line.char_indices();
    let mut out = None;
    let mut start = 0;
    let mut end = line.len();
    let mut in_double = false;
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' if in_double => { chars.next(); }
            '"' => in_double = !in_double,
            ';' if !in_double => {
                let rest = &line[i..];
                if rest.starts_with(";!;") || rest.starts_with(";^;")
                    || (debug_mode && rest.starts_with(";#;"))
                {
                    out.get_or_insert_with(String::new).push_str(&line[start..i]);
                    chars.next();
                    chars.next();
                    start = i + 3;
                } else {
                    end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    if let Some(mut out) = out {
        out.push_str(&line[start..end]);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(&line[..end])
    }
}

pub struct ErbLoader;

impl ErbLoader {
    pub fn collect_erb_paths(
        erb_dir: &Path,
        search_subdirectory: bool,
        _sort_with_filename: bool,
    ) -> Result<Vec<PathBuf>, EmueraError> {
        let mut files = Vec::new();
        collect_dir(erb_dir, search_subdirectory, &mut files)?;
        files.sort_by(|a, b| emuera_core::compare_erb_paths_hash_priority(a, b, erb_dir));
        Ok(files)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load_erb_dir(
        erb_dir: &Path,
        config: &Config,
        replace: &ReplaceConfig,
        rename: &RenameMap,
        constant: &ConstantData,
        vars: &mut VariableData,
        idents: &mut IdentifierDictionary,
        diag: &mut DiagnosticSink,
        opts: ErbLoadOptions,
    ) -> Result<(Program, usize), EmueraError> {
        let paths = Self::collect_erb_paths(
            erb_dir,
            config.search_subdirectory,
            config.sort_with_filename,
        )?;
        let file_count = paths.len();
        let mut program = Program::default();
        let (min_level, analysis_mode) = (diag.min_level, diag.analysis_mode);
        let snapshot = idents.clone();
        let read_and_pre_parse = |p: &PathBuf| -> Result<PreParsedSource, EmueraError> {
            let bytes = fs::read(p).map_err(|e| {
                EmueraError::exe(format!("ERB読み込み失敗 {}: {e}", p.display()))
            })?;
            let content = decode_era_bytes(&bytes, config.use_language);
            drop(bytes);
            let rel = p
                .strip_prefix(erb_dir)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('/', "\\");
            let reader = EraStreamReader::from_owned(
                content, rel, config.use_rename_file && !rename.is_empty(),
            );
            Ok(pre_parse_source(
                reader,
                config,
                rename,
                &snapshot,
                opts,
                min_level,
                analysis_mode,
            ))
        };
        let mut first_err: Option<EmueraError> = None;
        let mut raw_arg_texts: Vec<Option<String>> = Vec::new();
        for_each_ordered(&paths, read_and_pre_parse, |file_order, res| {
            if first_err.is_some() {
                return;
            }
            match res {
                Ok(pre) => apply_parsed_source(
                    pre,
                    file_order,
                    config,
                    replace,
                    constant,
                    vars,
                    idents,
                    diag,
                    opts,
                    &mut program,
                    &mut raw_arg_texts,
                ),
                Err(e) => first_err = Some(e),
            }
        });
        drop(snapshot);
        if let Some(e) = first_err {
            return Err(e);
        }
        finalize_erb_program(
            &mut program,
            raw_arg_texts,
            config,
            replace,
            constant,
            vars,
            idents,
            diag,
            opts,
        );
        Ok((program, file_count))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn load_erb_sources(
        sources: &[ErbSourceFile],
        config: &Config,
        replace: &ReplaceConfig,
        rename: &RenameMap,
        constant: &ConstantData,
        vars: &mut VariableData,
        idents: &mut IdentifierDictionary,
        diag: &mut DiagnosticSink,
        opts: ErbLoadOptions,
    ) -> Result<Program, EmueraError> {
        let mut program = Program::default();

        // Pass 1: Read each ERB file line-by-line (preprocessor + _Rename + `{...}` continuation + private #DIM/#LOCALSIZE).
        // The file-local half (line reading, preprocessor, line classification) runs on worker threads;
        // the results are applied to the program strictly in file order, so labels, diagnostics and
        // private #DIMs come out exactly as with a sequential load.
        let (min_level, analysis_mode) = (diag.min_level, diag.analysis_mode);
        let snapshot = idents.clone();
        let pre_parse = |src: &ErbSourceFile| {
            let reader = EraStreamReader::from_str(
                &src.content, &src.filename, config.use_rename_file && !rename.is_empty(),
            );
            pre_parse_source(reader, config, rename, &snapshot, opts, min_level, analysis_mode)
        };
        let mut raw_arg_texts: Vec<Option<String>> = Vec::new();
        for_each_ordered(sources, pre_parse, |file_order, pre| {
            apply_parsed_source(
                pre,
                file_order,
                config,
                replace,
                constant,
                vars,
                idents,
                diag,
                opts,
                &mut program,
                &mut raw_arg_texts,
            );
        });
        drop(snapshot);

        finalize_erb_program(
            &mut program,
            raw_arg_texts,
            config,
            replace,
            constant,
            vars,
            idents,
            diag,
            opts,
        );

        Ok(program)
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_erb_program(
    program: &mut Program,
    raw_arg_texts: Vec<Option<String>>,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &mut VariableData,
    idents: &mut IdentifierDictionary,
    diag: &mut DiagnosticSink,
    opts: ErbLoadOptions,
) {
    // Pass 2: Parse formal parameters `@FUNC(arg = default)` (using private #DIMs parsed in Pass 1),
    // sort labels into event/non-event buckets, resize per-function LOCAL/LOCALS/ARG/ARGS in VariableData,
    // and register user-defined #FUNCTION/#FUNCTIONS signatures on IdentifierDictionary.
    set_labels_arg(
        program,
        raw_arg_texts,
        config,
        replace,
        constant,
        vars,
        idents,
        diag,
        opts,
    );
    program.sort_labels(idents, config, diag);
    resize_function_locals(program, vars);
    emuera_core::reclaim_memory();

    // Pass 3: Nest check, argument AST reduction/type-check, intra/inter-function jump linking,
    // BFS reachability depth, and uncalled/not-found warnings.
    check_script(
        program,
        config,
        replace,
        constant,
        vars,
        idents,
        diag,
        opts,
    );
    emuera_core::reclaim_memory();
}

fn collect_dir(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> Result<(), EmueraError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| EmueraError::exe(format!("ディレクトリ走査失敗 {}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| EmueraError::exe(format!("エントリ取得失敗: {e}")))?;
        let path = entry.path();
        let (is_dir, _) = emuera_core::stream::entry_kind(&entry, &path)
            .map_err(|e| EmueraError::exe(format!("エントリ取得失敗: {e}")))?;
        if is_dir {
            if recursive {
                collect_dir(&path, recursive, out)?;
            }
        } else if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("erb"))
        {
            out.push(path);
        }
    }
    Ok(())
}

enum PreParsedLine {
    Label(ParsedLabel),
    Sharp(u32, u32),
    Instruction {
        code: FunctionCode,
        raw_start: u32,
        raw_len: u32,
    },
    Invalid {
        raw_start: u32,
        raw_len: u32,
        message: Box<str>,
    },
}

fn push_packed_str(buf: &mut String, s: &str) -> (u32, u32) {
    if s.is_empty() {
        return (0, 0);
    }
    let start = u32::try_from(buf.len()).expect("raw_arg_buf overflow");
    let len = u32::try_from(s.len()).expect("raw_arg_buf overflow");
    buf.push_str(s);
    (start, len)
}

/// File-local result of Pass 1: classified lines plus the diagnostics raised while reading them.
struct PreParsedSource {
    file_name: std::sync::Arc<str>,
    raw_buf: String,
    /// `(number of warnings raised before this line, line number, parsed line)`.
    lines: Vec<(usize, i32, PreParsedLine)>,
    warnings: Vec<Warning>,
}

/// Thread-safe half of Pass 1 for one file: line reading (`_Rename`, `{...}` continuation),
/// the `[IF]`/`[SKIPSTART]` preprocessor and line classification. Only reads `idents`.
fn pre_parse_source(
    mut reader: EraStreamReader,
    config: &Config,
    rename: &RenameMap,
    idents: &IdentifierDictionary,
    opts: ErbLoadOptions,
    min_level: i32,
    analysis_mode: bool,
) -> PreParsedSource {
    let mut diag = DiagnosticSink::new(min_level, analysis_mode);
    let diag = &mut diag;
    let mut raw_buf = String::new();
    let mut lines = Vec::new();
    let use_rename = config.use_rename_file && !rename.is_empty();
    let rename_ref = if use_rename { Some(rename) } else { None };
    let file_name: std::sync::Arc<str> = reader.filename().into();
    reader.set_replace_continuation_br(config.replace_continuation_br.clone());
    let mut pp = PPState::default();

    let lex_opts = LexOptions {
        system_allow_full_space: config.system_allow_full_space,
        system_ignore_triple_symbol: config.system_ignore_triple_symbol,
        debug_mode: opts.debug_mode,
        use_macro: idents.use_macro(),
        has_rename_dic: use_rename,
    };
    loop {
        let (line_no, line_str) =
            match reader.read_enabled_line_numbered(pp.is_skipping(), rename_ref, &lex_opts) {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(e) => {
                    let err_pos = e
                        .position()
                        .cloned()
                        .unwrap_or_else(|| ScriptPosition::new(file_name.clone(), reader.line_no()));
                    diag.warn(e.to_string(), Some(err_pos), WarningLevel::Error);
                    continue;
                }
            };

        let pos = PositionRef::new(&file_name, line_no);

        if pp.try_consume(&line_str, idents, opts.debug_mode, diag, pos) {
            continue;
        }
        if pp.is_skipping() {
            continue;
        }

        let item = match parse_line_borrowed(
            &line_str,
            config,
            idents,
            diag,
            Some(pos),
            opts.debug_mode,
        ) {
            BorrowedParsedLine::Null => continue,
            BorrowedParsedLine::Label(lbl) => PreParsedLine::Label(lbl),
            BorrowedParsedLine::Sharp(after_sharp) => {
                let (s, l) = push_packed_str(&mut raw_buf, after_sharp);
                PreParsedLine::Sharp(s, l)
            }
            BorrowedParsedLine::Instruction { code, raw_arg } => {
                let (raw_start, raw_len) = push_packed_str(&mut raw_buf, raw_arg);
                PreParsedLine::Instruction {
                    code,
                    raw_start,
                    raw_len,
                }
            }
            BorrowedParsedLine::Invalid { raw, message } => {
                let (raw_start, raw_len) = push_packed_str(&mut raw_buf, raw);
                PreParsedLine::Invalid {
                    raw_start,
                    raw_len,
                    message: message.into_boxed_str(),
                }
            }
        };

        lines.push((diag.warnings().len(), line_no, item));
    }

    if !pp.frames.is_empty() {
        diag.warn(
            "ファイルの終端までに[ENDIF]または[SKIPEND]が閉じられていません",
            Some(ScriptPosition::new(file_name.clone(), reader.line_no().max(1))),
            WarningLevel::Error,
        );
    }
    PreParsedSource {
        file_name,
        raw_buf,
        lines,
        warnings: diag.drain(),
    }
}

fn flush_label(
    program: &mut Program,
    cur_label: &mut Option<LabelId>,
    cur_lines: &mut Vec<LogicalLine>,
    cur_raw_buf: &mut String,
) {
    if let Some(id) = cur_label.take() {
        let fl = program.get_label_mut(id);
        fl.lines = std::mem::take(cur_lines).into_boxed_slice();
        fl.raw_arg_buf = std::mem::take(cur_raw_buf).into_boxed_str();
    } else {
        cur_lines.clear();
        cur_raw_buf.clear();
    }
}

/// Order-dependent half of Pass 1 for one file: builds labels and lines, applies `#` directives.
#[allow(clippy::too_many_arguments)]
fn apply_parsed_source(
    pre: PreParsedSource,
    file_order: usize,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &mut VariableData,
    idents: &mut IdentifierDictionary,
    diag: &mut DiagnosticSink,
    opts: ErbLoadOptions,
    program: &mut Program,
    raw_arg_texts: &mut Vec<Option<String>>,
) {
    let mut cur_label: Option<LabelId> = None;
    let mut cur_lines: Vec<LogicalLine> = Vec::new();
    let mut cur_raw_buf = String::new();
    let mut rng = Sfmt19937::from_seed(0);
    let mut console = HeadlessConsoleQuery::default();
    let mut warnings = pre.warnings.into_iter();
    let mut emitted = 0;
    let mut replay = |diag: &mut DiagnosticSink, upto: usize| {
        while emitted < upto {
            let Some(w) = warnings.next() else { break };
            diag.warn(w.message, w.position, w.level);
            emitted += 1;
        }
    };

    // Lines & raw bytes following each `@` label, so its slices are allocated once instead of
    // growing (and copying) step by step; a large variant has millions of lines.
    let mut label_body = vec![0usize; pre.lines.len()];
    let mut label_raw_bytes = vec![0usize; pre.lines.len()];
    let mut open_label = None;
    for (i, (_, _, parsed)) in pre.lines.iter().enumerate() {
        match parsed {
            PreParsedLine::Label(lbl) if !lbl.is_dollar => open_label = Some(i),
            PreParsedLine::Sharp(..) => {}
            PreParsedLine::Instruction { raw_len, .. } => {
                if let Some(open) = open_label {
                    label_body[open] += 1;
                    label_raw_bytes[open] += *raw_len as usize;
                }
            }
            PreParsedLine::Label(_) | PreParsedLine::Invalid { .. } => {
                if let Some(open) = open_label {
                    label_body[open] += 1;
                }
            }
        }
    }

    for (line_idx, (warn_mark, line_no, parsed)) in pre.lines.into_iter().enumerate() {
        replay(diag, warn_mark);
        let pos = PositionRef::new(&pre.file_name, line_no);
        match parsed {
            PreParsedLine::Label(lbl) => {
                if let Some(warn) = lbl.warn_msg {
                    diag.warn(
                        warn,
                        Some(pos.to_owned()),
                        if lbl.is_error {
                            WarningLevel::Error
                        } else {
                            WarningLevel::Warn
                        },
                    );
                }
                if !lbl.is_dollar {
                    flush_label(program, &mut cur_label, &mut cur_lines, &mut cur_raw_buf);
                    let key = idents.norm_func(&lbl.name);
                    let is_event = idents.is_event_label_name(&lbl.name);
                    let is_system = idents.is_system_label_name(&lbl.name);
                    let id = LabelId(program.labels.len());
                    let mut fl = FunctionLabel::new(
                        id,
                        lbl.name,
                        key,
                        pos.to_owned(),
                        file_order,
                        is_event,
                        is_system,
                    );
                    if lbl.is_error {
                        fl.is_error = true;
                    }
                    cur_lines.reserve_exact(label_body[line_idx]);
                    cur_raw_buf.reserve_exact(label_raw_bytes[line_idx]);
                    program.labels.push(fl);
                    raw_arg_texts.push((!lbl.arg_text.is_empty()).then_some(lbl.arg_text));
                    cur_label = Some(id);
                } else {
                    let Some(label_id) = cur_label else {
                        diag.warn(
                            "@の前に$ラベルが存在します",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                        continue;
                    };
                    let key = idents.norm_func(&lbl.name);
                    let fl = program.get_label_mut(label_id);
                    let target_line_idx = cur_lines.len();
                    let is_duplicate = match fl.add_goto_label_with_lines(
                        &lbl.name,
                        key.clone(),
                        target_line_idx,
                        &cur_lines,
                    ) {
                        Ok(()) => false,
                        Err(msg) => {
                            diag.warn(msg, Some(pos.to_owned()), WarningLevel::Error);
                            true
                        }
                    };
                    cur_lines.push(LogicalLine {
                        line_no: pos.line_no,
                        kind: LineKind::GotoLabel(Box::new(GotoLabelData {
                            name: lbl.name.into_boxed_str(),
                            key: key.into_boxed_str(),
                            is_duplicate,
                        })),
                    });
                }
            }
            PreParsedLine::Sharp(raw_start, raw_len) => {
                let Some(label_id) = cur_label else {
                    diag.warn(
                        "@の前に#行が存在します",
                        Some(pos.to_owned()),
                        WarningLevel::Error,
                    );
                    continue;
                };
                let after_sharp =
                    &pre.raw_buf[raw_start as usize..raw_start as usize + raw_len as usize];
                let parsed_sharp = {
                    let fl = program.get_label(label_id);
                    let mut eval_ctx = EvalContext {
                        config,
                        replace,
                        constant,
                        vars: VarsRef::ReadWrite(vars),
                        rng: &mut rng,
                        idents,
                        diag,
                        console: &mut console,
                        user_methods: None,
                        current_function_key: Some(fl.key.as_ref()),
                        private_var_defs: Some(fl.private_vars()),
                        game_dir: None,
                        position: Some(pos),
                    };
                    parse_sharp_line(after_sharp, &mut eval_ctx, opts.debug_mode)
                };
                match parsed_sharp {
                    Ok(dir) => apply_sharp_directive(
                        program.get_label_mut(label_id),
                        dir,
                        diag,
                        &pos.to_owned(),
                        idents,
                        config.check_duplicate_identifier.then_some(constant),
                    ),
                    Err(e) => {
                        diag.warn(e.to_string(), Some(pos.to_owned()), WarningLevel::Error);
                    }
                }
            }
            PreParsedLine::Instruction {
                code,
                raw_start,
                raw_len,
            } => {
                let Some(label_id) = cur_label else {
                    diag.warn(
                        "@の前に文が存在します",
                        Some(pos.to_owned()),
                        WarningLevel::Error,
                    );
                    continue;
                };
                let raw_slice =
                    &pre.raw_buf[raw_start as usize..raw_start as usize + raw_len as usize];
                let (code, final_raw): (FunctionCode, Cow<'_, str>) =
                    if matches!(code, FunctionCode::VARI | FunctionCode::VARS) {
                        // Emuera.NET (VVII) の関数ローカル変数: `#DIM(S) DYNAMIC` として登録し、
                        // スカラーなら初期値の代入行に置き換える (初期値は実行のたびに評価される)。
                        let decl = parse_vari(code == FunctionCode::VARS, raw_slice);
                        let key = idents.norm_var(&decl.name);
                        // 同じ関数内の再宣言はエラーにせず、最初に登録した変数を使い回す (Emuera.NET と同じ)。
                        if !program.get_label(label_id).private_vars().contains_key(&key) {
                            let parsed = {
                                let fl = program.get_label(label_id);
                                let mut eval_ctx = EvalContext {
                                    config,
                                    replace,
                                    constant,
                                    vars: VarsRef::ReadWrite(vars),
                                    rng: &mut rng,
                                    idents,
                                    diag,
                                    console: &mut console,
                                    user_methods: None,
                                    current_function_key: Some(fl.key.as_ref()),
                                    private_var_defs: Some(fl.private_vars()),
                                    game_dir: None,
                                    position: Some(pos),
                                };
                                parse_sharp_line(&decl.dim, &mut eval_ctx, opts.debug_mode)
                            };
                            match parsed {
                                Ok(dir) => apply_sharp_directive(
                                    program.get_label_mut(label_id),
                                    dir,
                                    diag,
                                    &pos.to_owned(),
                                    idents,
                                    config.check_duplicate_identifier.then_some(constant),
                                ),
                                Err(e) => diag.warn(
                                    e.to_string(),
                                    Some(pos.to_owned()),
                                    WarningLevel::Error,
                                ),
                            }
                        }
                        match decl.assign {
                            Some(assign) => (FunctionCode::Set, Cow::Owned(assign)),
                            None => (code, Cow::Borrowed(raw_slice)),
                        }
                    } else {
                        (code, Cow::Borrowed(raw_slice))
                    };
                let (start, len) = push_packed_str(&mut cur_raw_buf, &final_raw);
                cur_lines.push(LogicalLine {
                    line_no: pos.line_no,
                    kind: LineKind::Instruction(InstructionNode::with_raw_span(code, start, len)),
                });
            }
            PreParsedLine::Invalid {
                raw_start,
                raw_len,
                message,
            } => {
                diag.warn(&*message, Some(pos.to_owned()), WarningLevel::Error);
                if cur_label.is_some() {
                    let raw =
                        &pre.raw_buf[raw_start as usize..raw_start as usize + raw_len as usize];
                    cur_lines.push(LogicalLine {
                        line_no: pos.line_no,
                        kind: LineKind::Invalid(Box::new(InvalidLineData {
                            raw: raw.into(),
                            message,
                        })),
                    });
                }
            }
        }
    }

    flush_label(program, &mut cur_label, &mut cur_lines, &mut cur_raw_buf);
    replay(diag, usize::MAX);
}

fn apply_sharp_directive(
    fl: &mut FunctionLabel,
    dir: SharpDirective,
    diag: &mut DiagnosticSink,
    pos: &ScriptPosition,
    idents: &mut IdentifierDictionary,
    check_erd_duplicates: Option<&ConstantData>,
) {
    match dir {
        SharpDirective::Pri => {
            if !fl.is_event {
                diag.warn(
                    format!("イベント関数以外の関数@{}に#PRIは指定できません", fl.name),
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            if fl.method_return_type.is_some() {
                diag.warn(
                    "#FUNCTIONと#PRIは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if fl.is_only {
                diag.warn(
                    "#ONLYと#PRIは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            fl.is_pri = true;
        }
        SharpDirective::Later => {
            if !fl.is_event {
                diag.warn(
                    format!("イベント関数以外の関数@{}に#LATERは指定できません", fl.name),
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            if fl.method_return_type.is_some() {
                diag.warn(
                    "#FUNCTIONと#LATERは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if fl.is_only {
                diag.warn(
                    "#ONLYと#LATERは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            fl.is_later = true;
        }
        SharpDirective::Only => {
            if !fl.is_event {
                diag.warn(
                    format!("イベント関数以外の関数@{}に#ONLYは指定できません", fl.name),
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            if fl.method_return_type.is_some() {
                diag.warn(
                    "#FUNCTIONと#ONLYは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if fl.is_pri || fl.is_later || fl.is_single {
                diag.warn(
                    "#ONLYと#PRI/#LATER/#SINGLEは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            fl.is_only = true;
        }
        SharpDirective::Single => {
            if !fl.is_event {
                diag.warn(
                    format!("イベント関数以外の関数@{}に#SINGLEは指定できません", fl.name),
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            if fl.method_return_type.is_some() {
                diag.warn(
                    "#FUNCTIONと#SINGLEは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if fl.is_only {
                diag.warn(
                    "#ONLYと#SINGLEは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            fl.is_single = true;
        }
        SharpDirective::Function | SharpDirective::Functions => {
            if fl.is_event {
                diag.warn(
                    format!("イベント関数@{}に#FUNCTIONは指定できません", fl.name),
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                fl.mark_error("イベント関数に#FUNCTIONが指定されました");
                return;
            }
            if fl.is_pri || fl.is_later || fl.is_only || fl.is_single {
                diag.warn(
                    "#PRI/#LATER/#ONLY/#SINGLEと#FUNCTION/#FUNCTIONSは同時に指定できません",
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if fl.method_return_type.is_some() {
                diag.warn(
                    "#FUNCTION/#FUNCTIONSが重複しています",
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
                return;
            }
            fl.method_return_type = Some(if matches!(dir, SharpDirective::Function) {
                ValueType::Int
            } else {
                ValueType::Str
            });
        }
        SharpDirective::LocalSize(n) => {
            if fl.local_length().is_some() {
                diag.warn(
                    "#LOCALSIZEが二重に定義されています",
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            fl.set_local_length(Some(n));
        }
        SharpDirective::LocalsSize(n) => {
            if fl.locals_length().is_some() {
                diag.warn(
                    "#LOCALSSIZEが二重に定義されています",
                    Some(pos.clone()),
                    WarningLevel::Warn,
                );
            }
            fl.set_locals_length(Some(n));
        }
        SharpDirective::Dim(def) | SharpDirective::DimS(def) => {
            if let Err(e) = idents.check_user_private_var_name(&def.name) {
                diag.warn(e.to_string(), Some(pos.clone()), WarningLevel::Error);
                return;
            }
            let key = idents.norm_var(&def.name);
            if fl.private_vars().contains_key(&key) {
                diag.warn(
                    format!("プライベート変数{}は既に定義されています", def.name),
                    Some(pos.clone()),
                    WarningLevel::Error,
                );
                return;
            }
            if let Some(constant) = check_erd_duplicates {
                warn_erd_identifier_duplicate(&def.name, constant, diag, pos);
            }
            fl.private_vars_mut().insert(key, def);
        }
    }
}

/// `VARI` / `VARS` の宣言 (Emuera.NET `LogicalLineParser` の VARI/VARS 分岐に合わせた解釈)。
struct VariDecl {
    name: String,
    /// 変数登録用の `DIM(S) DYNAMIC ...`。
    dim: String,
    /// スカラー変数の初期値代入 (`SET` 行の引数)。配列は実行時に何もしない。
    assign: Option<String>,
}

/// `VARI X = 式` / `VARI X, 3` / `VARI X, 3, 5` / `VARS X = "文字列"` を解釈する。
/// - 配列サイズは指定した値そのまま (`VARI GID, 3` は GID:0〜2)。
/// - `VARI` の初期値は実行のたびに評価される整数式。省略時は 0。
/// - `VARS` の初期値は最初と最後の `"` に挟まれた文字列をそのまま使う。省略時は空文字列。
fn parse_vari(is_str: bool, raw_arg: &str) -> VariDecl {
    let stmt = raw_arg.split(';').next().unwrap_or_default();
    let (left, right) = match stmt.split_once('=') {
        Some((l, r)) => (l, r),
        None => (stmt, ""),
    };
    let mut parts = left.split(',');
    let name = parts.next().unwrap_or_default().trim().to_string();
    let lengths: Vec<&str> = parts.map(str::trim).collect();
    let kw = if is_str { "DIMS" } else { "DIM" };
    if !lengths.is_empty() {
        return VariDecl { dim: format!("{kw} DYNAMIC {name}, {}", lengths.join(", ")), name, assign: None };
    }
    let right = right.trim();
    let assign = if is_str {
        let value = match (right.find('"'), right.rfind('"')) {
            (Some(start), Some(end)) if end > start => &right[start + 1..end],
            _ => "",
        };
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!("{name} '= \"{escaped}\"")
    } else if right.is_empty() {
        format!("{name} = 0")
    } else {
        format!("{name} = {right}")
    };
    VariDecl { dim: format!("{kw} DYNAMIC {name}"), name, assign: Some(assign) }
}

fn warn_erd_identifier_duplicate(
    name: &str,
    constant: &ConstantData,
    diag: &mut DiagnosticSink,
    pos: &ScriptPosition,
) {
    if constant.is_any_erd_identifier(name) {
        diag.warn(
            format!("ローカル変数\"{name}\"がERDで定義された識別子と重複しています"),
            Some(pos.clone()),
            WarningLevel::Warn,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn set_labels_arg(
    program: &mut Program,
    raw_arg_texts: Vec<Option<String>>,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &mut VariableData,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    opts: ErbLoadOptions,
) {
    let mut rng = Sfmt19937::from_seed(0);
    let mut console = HeadlessConsoleQuery::default();
    let lex_opts = LexOptions {
        system_allow_full_space: config.system_allow_full_space,
        system_ignore_triple_symbol: config.system_ignore_triple_symbol,
        debug_mode: opts.debug_mode,
        use_macro: idents.use_macro(),
        has_rename_dic: false,
    };

    for (fl, raw_arg_opt) in program.labels.iter_mut().zip(raw_arg_texts) {
        let Some(raw_arg_text) = raw_arg_opt.filter(|s| !s.is_empty()) else {
            continue;
        };
        if fl.is_error {
            continue;
        }
        let mut st = StringStream::new(&raw_arg_text);
        LexicalAnalyzer::skip_white_space(&mut st, &lex_opts);
        if st.eos() || st.current() == ';' {
            continue;
        }

        if fl.is_event {
            let msg = format!("イベント関数@{} に引数は設定できません", fl.name);
            diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
            fl.mark_error(msg);
            continue;
        }
        if fl.is_system {
            diag.warn(
                format!("システム関数@{} に引数が設定されています", fl.name),
                Some(fl.position.clone()),
                WarningLevel::Warn,
            );
        }

        let lex_res = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::ALLOW_ASSIGNMENT,
            &lex_opts,
            idents,
            Some((diag, Some(&fl.position))),
        );
        let mut wc = match lex_res {
            Ok(w) => w,
            Err(e) => {
                diag.warn(e.to_string(), Some(fl.position.clone()), WarningLevel::Error);
                fl.mark_error(e.to_string());
                continue;
            }
        };

        // Optional `[subNames]` before `(` or `,`
        if wc.current_word().word_type() == '[' {
            wc.shift_next();
            let sub_res = {
                let mut pctx = ParseContext {
                    config,
                    constant,
                    idents,
                    diag,
                    allow_private_vars: Some(fl.private_vars()),
                    position: Some(fl.position.clone()),
                };
                parse_arguments(&mut wc, ArgsEndWith::RightBracket, false, &mut pctx)
            };
            match sub_res {
                Ok(subs) => {
                    if subs.is_empty() {
                        let msg = format!("関数@{}の[]内の引数は空にできません", fl.name);
                        diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                        fl.mark_error(msg);
                        continue;
                    }
                    let mut sub_err: Option<String> = None;
                    {
                        let mut eval_ctx = EvalContext {
                            config,
                            replace,
                            constant,
                            vars: VarsRef::ReadWrite(vars),
                            rng: &mut rng,
                            idents,
                            diag,
                            console: &mut console,
                            user_methods: None,
                            current_function_key: Some(fl.key.as_ref()),
                            private_var_defs: Some(fl.private_vars()),
                            game_dir: None,
                            position: Some(fl.position.as_ref()),
                        };
                        for item in subs {
                            let Some(e) = item else {
                                sub_err = Some(format!(
                                    "関数@{}の[]内の引数は省略できません",
                                    fl.name
                                ));
                                break;
                            };
                            match restructure(e, &mut eval_ctx) {
                                Ok(Expr::Int(_)) | Ok(Expr::Str(_)) => {}
                                Ok(_) => {
                                    sub_err = Some(format!(
                                        "関数@{}の[]内の引数は定数のみ指定できます",
                                        fl.name
                                    ));
                                    break;
                                }
                                Err(err) => {
                                    sub_err = Some(err.to_string());
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(msg) = sub_err {
                        diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                        fl.mark_error(msg);
                        continue;
                    }
                }
                Err(e) => {
                    diag.warn(e.to_string(), Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(e.to_string());
                    continue;
                }
            }
            if wc.eol() {
                continue;
            }
        }

        let opener = wc.current_word().word_type();
        let close_char = match opener {
            '(' => ')',
            ',' => '\0',
            _ => {
                let msg = format!("関数@{}の引数の書式が間違っています", fl.name);
                diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                fl.mark_error(msg);
                continue;
            }
        };
        wc.shift_next();

        let mut params = Vec::new();
        let mut seen_vars: HashSet<String> = HashSet::new();
        let mut max_arg_len: usize = 0;
        let mut max_args_len: usize = 0;
        let mut failed = false;

        loop {
            if close_char != '\0' && wc.current_word().word_type() == close_char {
                wc.shift_next();
                if !wc.eol() {
                    let msg = format!("関数@{}の引数閉じカッコの後に余分な文字があります", fl.name);
                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                }
                break;
            }
            if wc.eol() {
                if close_char != '\0' {
                    let msg = format!("関数@{}の引数に対応する'{close_char}'がありません", fl.name);
                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                }
                break;
            }

            let term_end = if opener == '(' {
                TermEndWith::RIGHT_PAREN_COMMA_ASSIGNMENT
            } else {
                TermEndWith::COMMA_ASSIGNMENT
            };
            let var_expr = {
                let mut pctx = ParseContext {
                    config,
                    constant,
                    idents,
                    diag,
                    allow_private_vars: Some(fl.private_vars()),
                    position: Some(fl.position.clone()),
                };
                parse_expression(&mut wc, term_end, &mut pctx)
            };
            let var = match var_expr {
                Ok(Some(Expr::Var(mut v))) => {
                    let fold_res: Result<(), EmueraError> = {
                        let mut eval_ctx = EvalContext {
                            config,
                            replace,
                            constant,
                            vars: VarsRef::ReadWrite(vars),
                            rng: &mut rng,
                            idents,
                            diag,
                            console: &mut console,
                            user_methods: None,
                            current_function_key: Some(fl.key.as_ref()),
                            private_var_defs: Some(fl.private_vars()),
                            game_dir: None,
                            position: Some(fl.position.as_ref()),
                        };
                        let mut res = Ok(());
                        for a in v.args.iter_mut() {
                            let taken = std::mem::replace(a, Expr::Null);
                            match restructure(taken, &mut eval_ctx) {
                                Ok(folded) => *a = folded,
                                Err(e) => {
                                    res = Err(e);
                                    break;
                                }
                            }
                        }
                        res
                    };
                    if let Err(e) = fold_res {
                        diag.warn(e.to_string(), Some(fl.position.clone()), WarningLevel::Error);
                        fl.mark_error(e.to_string());
                        failed = true;
                        break;
                    }
                    v
                }
                Ok(_) => {
                    let msg = format!("関数@{}の引数には代入可能な変数を指定してください", fl.name);
                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                    break;
                }
                Err(e) => {
                    diag.warn(e.to_string(), Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(e.to_string());
                    failed = true;
                    break;
                }
            };

            if var.is_calc || var.is_const {
                let msg = format!("関数@{}の引数には代入可能な変数を指定してください({})", fl.name, var.name());
                diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }
            if !var.is_ref && var.is_no_arg && (var.dimensions > 1 || var.is_chara) {
                let msg = format!("関数@{}の配列引数{}の要素が指定されていません", fl.name, var.name());
                diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }

            // Formal variable indices must be constant
            if !var.is_ref
                && var
                    .args
                    .iter()
                    .any(|a| !matches!(a, Expr::Int(_)))
            {
                let msg = format!("関数@{}の引数の添え字には定数を指定してください", fl.name);
                diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                fl.mark_error(msg);
                failed = true;
                break;
            }

            if config.check_duplicate_identifier {
                warn_erd_identifier_duplicate(var.name(), constant, diag, &fl.position);
            }

            // Track ARG/ARGS required minimum length (`LabelDictionary.SortLabels`)
            match var.target {
                VarTarget::Local {
                    code: VariableCode::ARG,
                    ..
                } => {
                    if let [Expr::Int(i)] = var.args.as_ref()
                        && *i >= 0
                    {
                        max_arg_len = max_arg_len.max(*i as usize + 1);
                    }
                }
                VarTarget::Local {
                    code: VariableCode::ARGS,
                    ..
                } => {
                    if let [Expr::Int(i)] = var.args.as_ref()
                        && *i >= 0
                    {
                        max_args_len = max_args_len.max(*i as usize + 1);
                    }
                }
                _ => {}
            }

            // Duplicate check (`checkSameTerm` Lv1 warning)
            let sig_key = format!("{}::{:?}", var.name(), var.args);
            if !seen_vars.insert(sig_key) {
                diag.warn(
                    format!("関数@{}の引数{}が重複して指定されています", fl.name, var.name()),
                    Some(fl.position.clone()),
                    WarningLevel::Warn,
                );
            }

            let can_def = matches!(
                var.target,
                VarTarget::Local {
                    code: VariableCode::ARG | VariableCode::ARGS,
                    ..
                } | VarTarget::UserPrivate(_)
            );

            let mut default_val = None;
            if wc.current_word().word_type() == '=' {
                if !can_def {
                    let msg = format!(
                        "関数@{}の引数の初期値を定義できるのは\"ARG\"、\"ARGS\"またはプライベート変数のみです",
                        fl.name
                    );
                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                    break;
                }
                if var.is_ref {
                    let msg = format!(
                        "関数@{}の参照型引数{}に初期値は定義できません",
                        fl.name, var.name()
                    );
                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                    fl.mark_error(msg);
                    failed = true;
                    break;
                }
                wc.shift_next();
                let def_end = if opener == '(' {
                    TermEndWith::RIGHT_PAREN_COMMA
                } else {
                    TermEndWith::COMMA
                };
                let def_expr = {
                    let mut pctx = ParseContext {
                        config,
                        constant,
                        idents,
                        diag,
                        allow_private_vars: Some(fl.private_vars()),
                        position: Some(fl.position.clone()),
                    };
                    parse_expression(&mut wc, def_end, &mut pctx)
                };
                match def_expr {
                    Ok(Some(e)) => {
                        let folded = {
                            let mut eval_ctx = EvalContext {
                                config,
                                replace,
                                constant,
                                vars: VarsRef::ReadWrite(vars),
                                rng: &mut rng,
                                idents,
                                diag,
                                console: &mut console,
                                user_methods: None,
                                current_function_key: Some(fl.key.as_ref()),
                                private_var_defs: Some(fl.private_vars()),
                                game_dir: None,
                                position: Some(fl.position.as_ref()),
                            };
                            restructure(e, &mut eval_ctx)
                        };
                        match folded {
                            Ok(Expr::Int(i)) => {
                                if var.value_type != ValueType::Int {
                                    let msg = format!(
                                        "関数@{}の引数{}の型と初期値の型が一致していません",
                                        fl.name, var.name()
                                    );
                                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                                    fl.mark_error(msg);
                                    failed = true;
                                    break;
                                }
                                default_val = Some(Value::Int(i));
                            }
                            Ok(Expr::Str(s)) => {
                                if var.value_type != ValueType::Str {
                                    let msg = format!(
                                        "関数@{}の引数{}の型と初期値の型が一致していません",
                                        fl.name, var.name()
                                    );
                                    diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                                    fl.mark_error(msg);
                                    failed = true;
                                    break;
                                }
                                default_val = Some(Value::Str(s.into_string()));
                            }
                            Ok(_) => {
                                let msg = format!(
                                    "関数@{}の引数の初期値には定数のみを指定できます",
                                    fl.name
                                );
                                diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                                fl.mark_error(msg);
                                failed = true;
                                break;
                            }
                            Err(err) => {
                                diag.warn(err.to_string(), Some(fl.position.clone()), WarningLevel::Error);
                                fl.mark_error(err.to_string());
                                failed = true;
                                break;
                            }
                        }
                    }
                    Ok(None) => {
                        let msg = format!(
                            "関数@{}の引数{}の'='の後に初期値がありません",
                            fl.name, var.name()
                        );
                        diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
                        fl.mark_error(msg);
                        failed = true;
                        break;
                    }
                    Err(err) => {
                        diag.warn(err.to_string(), Some(fl.position.clone()), WarningLevel::Error);
                        fl.mark_error(err.to_string());
                        failed = true;
                        break;
                    }
                }
            } else if can_def && !var.is_ref {
                // Emuera 1.824 (`ErbLoader.cs:578-587`): ARG / ARGS / private #DIM formal params
                // receive implicit default `0` or `""` even without explicit `= ...`.
                default_val = Some(match var.value_type {
                    ValueType::Int => Value::Int(0),
                    ValueType::Str => Value::Str(String::new()),
                });
            }

            let is_ref = var.is_ref;
            let ref_dims = var.dimensions;
            let ref_is_chara = var.is_chara;
            params.push(FunctionParam {
                var: *var,
                default_val,
                is_ref,
                ref_dims,
                ref_is_chara,
            });

            if wc.current_word().word_type() == ',' {
                wc.shift_next();
                continue;
            }
            if close_char != '\0' && wc.current_word().word_type() == close_char {
                continue;
            }
            if close_char == '\0' && wc.eol() {
                break;
            }
            let msg = format!("関数@{}の引数リストの区切りが不正です", fl.name);
            diag.warn(&msg, Some(fl.position.clone()), WarningLevel::Error);
            fl.mark_error(msg);
            failed = true;
            break;
        }

        if !failed {
            fl.params = params.into_boxed_slice();
            if max_arg_len > 0 {
                let def_arg = constant.variable_int_array_length[VariableCode::ARG.slot_index()];
                if max_arg_len > def_arg {
                    fl.set_arg_length(Some(max_arg_len));
                }
            }
            if max_args_len > 0 {
                let def_args = constant.variable_str_array_length[VariableCode::ARGS.slot_index()];
                if max_args_len > def_args {
                    fl.set_args_length(Some(max_args_len));
                }
            }
        }
    }
}

fn resize_function_locals(program: &Program, vars: &mut VariableData) {
    for fl in &program.labels {
        if fl.is_error {
            continue;
        }
        if let Some(len) = fl.local_length() {
            vars.local_ints
                .insert((VariableCode::LOCAL, fl.key.as_ref()), vec![0; len]);
        }
        if let Some(len) = fl.locals_length() {
            vars.local_strs
                .insert((VariableCode::LOCALS, fl.key.as_ref()), vec![None; len]);
        }
        if let Some(len) = fl.arg_length() {
            vars.local_ints
                .insert((VariableCode::ARG, fl.key.as_ref()), vec![0; len]);
        }
        if let Some(len) = fl.args_length() {
            vars.local_strs
                .insert((VariableCode::ARGS, fl.key.as_ref()), vec![None; len]);
        }
    }
}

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

#[allow(clippy::too_many_arguments)]
fn check_script(
    program: &mut Program,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &VariableData,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    opts: ErbLoadOptions,
) {
    let need_reduce = opts.force_reduce_all
        || opts.analysis_mode
        || matches!(config.reduce_argument_on_load, ReduceArgumentOnLoadFlag::Yes);
    // Every label starts from a freshly seeded generator; copying one is much cheaper than seeding.
    let seeded_rng = Sfmt19937::from_seed(0);
    let env = ArgCheckEnv {
        config,
        replace,
        constant,
        idents,
        opts,
        need_reduce,
        seeded_rng: &seeded_rng,
    };
    let label_count = program.labels.len();
    let mut use_call_form = false;
    let mut extra_user_calls = vec![Vec::new(); label_count];

    // Steps A/B only read `vars` (enforced via `VarsRef::ReadOnly`), so workers share `&VariableData`
    // without cloning it. Diagnostics are replayed in label order afterwards.
    const CHUNK: usize = 256;
    const MAX_WORKERS: usize = 8;
    let workers = worker_count(label_count / CHUNK, MAX_WORKERS);
    if workers <= 1 {
        for (idx, fl) in program.labels.iter_mut().enumerate() {
            use_call_form |= check_label_args(fl, &env, vars, diag, &mut extra_user_calls[idx]);
        }
    } else {
        let (min_level, analysis_mode) = (diag.min_level, diag.analysis_mode);
        let queue = std::sync::Mutex::new(program.labels.chunks_mut(CHUNK).enumerate());
        let results = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let work = || {
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                        let Some((chunk_idx, chunk)) = next else {
                            break;
                        };
                        let base = chunk_idx * CHUNK;
                        let mut local = DiagnosticSink::new(min_level, analysis_mode);
                        let mut chunk_call_form = false;
                        let mut chunk_user_calls = Vec::new();
                        for (offset, fl) in chunk.iter_mut().enumerate() {
                            let mut calls = Vec::new();
                            chunk_call_form |=
                                check_label_args(fl, &env, vars, &mut local, &mut calls);
                            if !calls.is_empty() {
                                chunk_user_calls.push((base + offset, calls));
                            }
                        }
                        results.lock().unwrap_or_else(|e| e.into_inner()).push((
                            chunk_idx,
                            local.drain(),
                            chunk_call_form,
                            chunk_user_calls,
                        ));
                    }
                };
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK_SIZE)
                    .spawn_scoped(scope, work)
                    .expect("failed to spawn loader thread");
            }
        });
        let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
        results.sort_by_key(|(chunk_idx, ..)| *chunk_idx);
        for (_, warnings, chunk_call_form, chunk_user_calls) in results {
            use_call_form |= chunk_call_form;
            for w in warnings {
                diag.warn(w.message, w.position, w.level);
            }
            for (idx, calls) in chunk_user_calls {
                extra_user_calls[idx] = calls;
            }
        }
    }

    // Step C: setJumpTo
    for label_idx in 0..label_count {
        if program.labels[label_idx].is_error {
            continue;
        }
        set_jump_to_label(
            program,
            LabelId(label_idx),
            config,
            idents,
            diag,
            !need_reduce,
        );
    }

    // Step D: BFS call graph depth & uncalled warnings
    compute_call_depth_and_warn(
        program,
        config,
        idents,
        diag,
        use_call_form,
        &extra_user_calls,
    );
}

fn is_link_checked_code(code: FunctionCode) -> bool {
    matches!(
        code,
        FunctionCode::GOTO
            | FunctionCode::TRYGOTO
            | FunctionCode::TRYCGOTO
            | FunctionCode::RETURNF
            | FunctionCode::CALLEVENT
            | FunctionCode::CALL
            | FunctionCode::JUMP
            | FunctionCode::TRYCALL
            | FunctionCode::TRYJUMP
            | FunctionCode::TRYCCALL
            | FunctionCode::TRYCJUMP
            | FunctionCode::CALLF
            | FunctionCode::FUNC
    )
}

/// Read-only inputs of Pass 3 steps A/B.
struct ArgCheckEnv<'a> {
    config: &'a Config,
    replace: &'a ReplaceConfig,
    constant: &'a ConstantData,
    idents: &'a IdentifierDictionary,
    opts: ErbLoadOptions,
    need_reduce: bool,
    seeded_rng: &'a Sfmt19937,
}

/// Pass 3 steps A (nest check & control-flow linking) and B (argument building) for one label.
/// Returns whether the label uses a `CALLFORM`-like instruction.
fn check_label_args(
    fl: &mut FunctionLabel,
    env: &ArgCheckEnv<'_>,
    vars: &VariableData,
    diag: &mut DiagnosticSink,
    extra_user_calls: &mut Vec<String>,
) -> bool {
    if fl.is_error {
        return false;
    }
    let opts = env.opts;
    let mut use_call_form = false;

    // Step A: nestCheck & control-flow linking within the function
    nest_check_label(fl, diag);

    // Step B: setArgument
    let mut rng = env.seeded_rng.clone();
    let mut console = HeadlessConsoleQuery::default();
    let FunctionLabel {
        lines,
        raw_arg_buf,
        cold,
        key,
        position,
        ..
    } = fl;
    let private_var_defs = match cold.as_deref() {
        Some(c) => &c.private_vars,
        None => empty_private_vars(),
    };
    for line in lines.iter_mut() {
        let LogicalLine { line_no, kind } = line;
        let line_no = *line_no;
        let LineKind::Instruction(node) = kind else {
            continue;
        };
        if node.is_error {
            continue;
        }
        if matches!(
            node.code,
            FunctionCode::CALLFORM
                | FunctionCode::JUMPFORM
                | FunctionCode::TRYCALLFORM
                | FunctionCode::TRYJUMPFORM
                | FunctionCode::TRYCCALLFORM
                | FunctionCode::TRYCJUMPFORM
                | FunctionCode::CALLFORMF
                | FunctionCode::TRYCALLLIST
                | FunctionCode::TRYJUMPLIST
        ) {
            use_call_form = true;
        }
        let pos_ref = PositionRef::new(&position.filename, line_no);
        if node.code == FunctionCode::REPEAT && env.idents.is_forbidden_var(VariableCode::COUNT) {
            diag.warn(
                "COUNTの使用が禁止されているためREPEAT命令は実行時にエラーになります",
                Some(pos_ref.to_owned()),
                WarningLevel::Warn,
            );
        }
        let wanted = !(node.code.is_debug() && !opts.debug_mode)
            && (env.need_reduce || node.code.is_flow_control() || node.code.is_force_set_arg());
        if !wanted {
            continue;
        }
        let built = {
            let mut eval_ctx = EvalContext {
                config: env.config,
                replace: env.replace,
                constant: env.constant,
                vars: VarsRef::ReadOnly(vars),
                rng: &mut rng,
                idents: env.idents,
                diag: &mut *diag,
                console: &mut console,
                user_methods: None,
                current_function_key: Some(key.as_ref()),
                private_var_defs: Some(private_var_defs),
                game_dir: None,
                position: Some(pos_ref),
            };
            build_instruction_arg(
                node.code,
                node.raw_arg(raw_arg_buf),
                &mut eval_ctx,
                opts.debug_mode,
            )
        };
        match built {
            Ok(arg) => {
                if env.need_reduce
                    || matches!(arg, InstructionArg::Void)
                    || is_link_checked_code(node.code)
                {
                    node.set_arg(arg);
                } else {
                    collect_arg_user_calls(&arg, extra_user_calls);
                }
            }
            Err(e) => {
                let msg = e.to_string();
                diag.warn(&msg, Some(pos_ref.to_owned()), WarningLevel::Error);
                node.mark_error(msg);
            }
        }
    }
    fl.compact_raw_arg_buf();
    use_call_form
}

fn nest_check_label(fl: &mut FunctionLabel, diag: &mut DiagnosticSink) {
    let mut stack: Vec<NestFrame> = Vec::new();
    let mut pending_sif: Option<usize> = None;
    let is_method = fl.method_return_type.is_some();
    let file = fl.position.filename.clone();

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

                if code == FunctionCode::SIF {
                    pending_sif = Some(idx);
                    continue;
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
                                if let Some(sel_node) = fl.lines[top.open_idx].as_instruction_mut()
                                {
                                    sel_node.push_case_jump(idx);
                                }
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
                                sel_node.push_case_jump(idx);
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
            n.mark_error(msg);
        }
    }
}

fn set_jump_to_label(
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
            | FunctionCode::CALLF => {
                if let InstructionArg::Call(call_arg) = &arg
                    && !call_arg.is_form
                    && let Expr::Str(target_name) = &call_arg.name
                {
                    let args = &call_arg.args;
                    let key = idents.norm_func(target_name);
                    if let Some(target_id) = program.non_event_labels.get(&key).copied() {
                        let target_fn = &program.labels[target_id.0];
                        let is_target_method = target_fn.method_return_type.is_some();
                        if code == FunctionCode::CALLF && !is_target_method {
                            let msg = format!(
                                "CALLFの対象@{target_name}が#FUNCTION/#FUNCTIONS関数ではありません"
                            );
                            diag.warn(&msg, Some(pos), WarningLevel::Error);
                            if let Some(node) =
                                program.labels[label_id.0].lines[line_idx].as_instruction_mut()
                            {
                                node.mark_error(msg);
                            }
                            continue;
                        }
                        if code != FunctionCode::CALLF && is_target_method {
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
                                            if code != FunctionCode::CALLF {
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
                    } else if code != FunctionCode::CALLF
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

fn warn_with_flag(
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

fn compute_call_depth_and_warn(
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
                    label.position.clone(),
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

fn collect_arg_user_calls(arg: &InstructionArg, out: &mut Vec<String>) {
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
        InstructionArg::OptInt(None)
        | InstructionArg::OptionalVar(_)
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

#[cfg(test)]
#[test]
fn preprocessor_active_skip_end_and_quoted_comments() {
    let config = Config::default();
    let idents = IdentifierDictionary::new(&config, &ConstantData::new());
    let mut diag = DiagnosticSink::new(0, false);
    let pos = ScriptPosition::new("sample.erb", 1);
    let mut state = PPState::default();
    assert!(state.try_consume("[SKIPSTART]", &idents, false, &mut diag, pos.as_ref()));
    assert!(state.is_skipping());
    assert!(state.try_consume(" ;!;[SKIPEND]; ignored", &idents, false, &mut diag, pos.as_ref()));
    assert!(!state.is_skipping());

    let quoted = r#"[IF "日\語\";!;"]"#;
    assert!(matches!(strip_line_comment_respecting_quotes(quoted, false), std::borrow::Cow::Borrowed(_)));
    let line = format!("{quoted};^;;#;; comment");
    assert_eq!(strip_line_comment_respecting_quotes(&line, true), quoted);
    assert_eq!(strip_line_comment_respecting_quotes(";#;[ENDIF]", false), "");
}
