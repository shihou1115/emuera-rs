use crate::erb_parser::{BorrowedParsedLine, ParsedLabel, SharpDirective, parse_line_borrowed, parse_sharp_line};
use crate::instruction::FunctionCode;
use crate::program::{ErbLoadError, FunctionLabel, GotoLabelData, InstructionNode, InvalidLineData, LabelId, LineKind, LogicalLine, Program};
use crate::value::{EvalContext, HeadlessConsoleQuery, ValueType, VarsRef};
use emuera_core::{Config, DiagnosticSink, EraStreamReader, LexOptions, PositionRef, RenameMap, ReplaceConfig, ScriptPosition, Sfmt19937, Warning, WarningLevel};
use emuera_data::{ConstantData, VariableData};
use crate::ident::IdentifierDictionary;
use std::borrow::Cow;
use super::ErbLoadOptions;
use super::preprocess::PPState;

/// Records the first load error that sets C# `ErbLoader`'s `noError` to false.
fn note_load_error(program: &mut Program, pos: &ScriptPosition, message: &str) {
    program.load_error.get_or_insert_with(|| ErbLoadError {
        file: pos.filename.to_string(),
        line_no: i64::from(pos.line_no),
        message: message.to_owned(),
    });
}

#[derive(Default)]
struct BodySize {
    lines: usize,
    raw_bytes: usize,
}

// Keep label strings and diagnostics out of the per-instruction record.
enum PreParsedLine {
    Label(Box<ParsedLabel>),
    Sharp(u32, u32),
    Instruction {
        code: FunctionCode,
        raw_start: u32,
        raw_len: u32,
    },
    Invalid(Box<InvalidLineData>),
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
pub(super) struct PreParsedSource {
    file_name: std::sync::Arc<str>,
    raw_buf: String,
    /// `(number of warnings raised before this line, line number, parsed line)`.
    lines: Vec<(usize, i32, PreParsedLine)>,
    warnings: Vec<Warning>,
    bodies: Vec<BodySize>,
}

/// Thread-safe half of Pass 1 for one file: line reading (`_Rename`, `{...}` continuation),
/// the `[IF]`/`[SKIPSTART]` preprocessor and line classification. Only reads `idents`.
pub(super) fn pre_parse_source(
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
    let mut bodies = Vec::new();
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
            BorrowedParsedLine::Label(lbl) => PreParsedLine::Label(Box::new(lbl)),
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
                PreParsedLine::Invalid(Box::new(InvalidLineData {
                    raw: raw.into(),
                    message: message.into_boxed_str(),
                }))
            }
        };

        // Count each @function's reservation during parallel parsing. A $label
        // occupies a line in its current function, while #directives do not.
        match &item {
            PreParsedLine::Label(lbl) if !lbl.is_dollar => bodies.push(BodySize::default()),
            PreParsedLine::Sharp(..) => {}
            _ => {
                if let Some(body) = bodies.last_mut() {
                    body.lines += 1;
                    if let PreParsedLine::Instruction { raw_len, .. } = &item {
                        body.raw_bytes += *raw_len as usize;
                    }
                }
            }
        }
        lines.push((diag.warnings().len(), line_no, item));
    }

    if pp.has_open_frames() {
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
        bodies,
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
pub(super) fn apply_parsed_source(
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
    // Every file starts from a freshly seeded generator; copying one is much cheaper than seeding.
    static SEEDED_RNG: std::sync::LazyLock<Sfmt19937> = std::sync::LazyLock::new(|| Sfmt19937::from_seed(0));
    let mut rng = SEEDED_RNG.clone();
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

    let mut bodies = pre.bodies.into_iter();
    for (warn_mark, line_no, parsed) in pre.lines {
        replay(diag, warn_mark);
        let pos = PositionRef::new(&pre.file_name, line_no);
        match parsed {
            PreParsedLine::Label(lbl) => {
                if lbl.is_error {
                    // C# ErbLoader: an InvalidLabelLine (or an invalid `$` line) sets noError.
                    let message = lbl.warn_msg.as_deref().unwrap_or_default();
                    note_load_error(program, &pos.to_owned(), message);
                }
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
                        program.interned_position(file_order, line_no),
                        file_order,
                        is_event,
                        is_system,
                    );
                    if lbl.is_error {
                        fl.is_error = true;
                        fl.is_invalid_label = true;
                    }
                    let body = bodies.next().expect("one body size per function");
                    cur_lines.reserve_exact(body.lines);
                    cur_raw_buf.reserve_exact(body.raw_bytes);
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
                // C# LogicalLineParser.ParseSharpLine returning false sets ErbLoader's noError.
                match parsed_sharp {
                    Ok(dir) => {
                        if let Err(message) = apply_sharp_directive(
                            program.get_label_mut(label_id),
                            dir,
                            diag,
                            &pos.to_owned(),
                            idents,
                            config.check_duplicate_identifier.then_some(constant),
                        ) {
                            note_load_error(program, &pos.to_owned(), &message);
                        }
                    }
                    Err(e) => {
                        let message = e.to_string();
                        note_load_error(program, &pos.to_owned(), &message);
                        diag.warn(message, Some(pos.to_owned()), WarningLevel::Error);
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
                            // Reuse DIM's type/size parsing, but keep scoped shadowing local to
                            // VARI/VARS. Never turn a rejected declaration into a global write.
                            let scoped = parsed.and_then(|dir| {
                                let def = match dir {
                                    SharpDirective::Dim(def) | SharpDirective::DimS(def)
                                        if idents.norm_var(&def.name) == key => def,
                                    _ => return Err(emuera_core::EmueraError::code("不正なローカル変数宣言です")),
                                };
                                idents.register_scoped_name(&def.name)?;
                                Ok(def)
                            });
                            let def = match scoped {
                                Ok(def) => def,
                                Err(e) => {
                                    let message = e.to_string();
                                    diag.warn(&message, Some(pos.to_owned()), WarningLevel::Error);
                                    cur_lines.push(LogicalLine {
                                        line_no: pos.line_no,
                                        kind: LineKind::Invalid(Box::new(InvalidLineData {
                                            raw: raw_slice.into(),
                                            message: message.into(),
                                        })),
                                    });
                                    continue;
                                }
                            };
                            if config.check_duplicate_identifier {
                                warn_erd_identifier_duplicate(&def.name, constant, diag, &pos.to_owned());
                            }
                            program.get_label_mut(label_id).private_vars_mut().insert(key, def);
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
            PreParsedLine::Invalid(invalid) => {
                note_load_error(program, &pos.to_owned(), &invalid.message);
                diag.warn(&*invalid.message, Some(pos.to_owned()), WarningLevel::Error);
                if cur_label.is_some() {
                    cur_lines.push(LogicalLine {
                        line_no: pos.line_no,
                        kind: LineKind::Invalid(invalid),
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
) -> Result<(), String> {
    // C# LogicalLineParser.ParseSharpLine (1824+v24 L33-187): attributes that do not apply
    // are level-1 warnings and are ignored; they never mark the function as an error.
    let warn1 = |diag: &mut DiagnosticSink, msg: String| diag.warn(msg, Some(pos.clone()), WarningLevel::Warn);
    match dir {
        SharpDirective::Pri | SharpDirective::Later | SharpDirective::Single => {
            let tag = match dir {
                SharpDirective::Pri => "PRI",
                SharpDirective::Later => "LATER",
                _ => "SINGLE",
            };
            let already = match dir {
                SharpDirective::Pri => fl.is_pri,
                SharpDirective::Later => fl.is_later,
                _ => fl.is_single,
            };
            if fl.method_return_type.is_some() {
                warn1(diag, format!("式中関数では#{tag}は機能しません"));
                return Ok(());
            }
            if !fl.is_event {
                warn1(diag, format!("イベント関数以外では#{tag}は機能しません"));
                return Ok(());
            }
            if already {
                warn1(diag, format!("#{tag}が重複して使われています"));
                return Ok(());
            }
            if fl.is_only {
                warn1(diag, format!("#ONLYが指定されたイベント関数では#{tag}は機能しません"));
                return Ok(());
            }
            match dir {
                SharpDirective::Pri => {
                    if fl.is_later {
                        warn1(diag, "#PRIと#LATERが重複して使われています(この関数は2度呼ばれます)".into());
                    }
                    fl.is_pri = true;
                }
                SharpDirective::Later => {
                    if fl.is_pri {
                        warn1(diag, "#PRIと#LATERが重複して使われています(この関数は2度呼ばれます)".into());
                    }
                    fl.is_later = true;
                }
                _ => fl.is_single = true,
            }
        }
        SharpDirective::Only => {
            if fl.method_return_type.is_some() {
                warn1(diag, "式中関数では#ONLYは機能しません".into());
                return Ok(());
            }
            if !fl.is_event {
                warn1(diag, "イベント関数以外では#ONLYは機能しません".into());
                return Ok(());
            }
            if fl.is_only {
                warn1(diag, "#ONLYが重複して使われています".into());
                return Ok(());
            }
            fl.is_only = true;
            for (set, tag) in [(&mut fl.is_pri, "PRI"), (&mut fl.is_later, "LATER"), (&mut fl.is_single, "SINGLE")] {
                if std::mem::take(set) {
                    warn1(diag, format!("このイベント関数には#{tag}が宣言されていますが無視されます"));
                }
            }
        }
        SharpDirective::Function | SharpDirective::Functions => {
            let (tag, ty) = if matches!(dir, SharpDirective::Function) {
                ("FUNCTION", ValueType::Int)
            } else {
                ("FUNCTIONS", ValueType::Str)
            };
            if let Some(existing) = fl.method_return_type {
                let message = if existing == ty {
                    let message = format!("関数{}にはすでに#{tag}が宣言されています(この行は無視されます)", fl.name);
                    warn1(diag, message.clone());
                    message
                } else {
                    let other = if existing == ValueType::Int { "FUNCTION" } else { "FUNCTIONS" };
                    let message = format!("関数{}にはすでに#{other}が宣言されています", fl.name);
                    diag.warn(&message, Some(pos.clone()), WarningLevel::Error);
                    message
                };
                return Err(message);
            }
            if fl.is_event || fl.is_system {
                let message = format!("システム関数に#{tag}が指定されています");
                diag.warn(&message, Some(pos.clone()), WarningLevel::Error);
                return Err(message);
            }
            fl.method_return_type = Some(ty);
            for (set, tag) in [
                (&mut fl.is_pri, "PRI"), (&mut fl.is_later, "LATER"),
                (&mut fl.is_single, "SINGLE"), (&mut fl.is_only, "ONLY"),
            ] {
                if std::mem::take(set) {
                    warn1(diag, format!("式中関数では#{tag}は機能しません"));
                }
            }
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
                let message = e.to_string();
                diag.warn(&message, Some(pos.clone()), WarningLevel::Error);
                return Err(message);
            }
            let key = idents.norm_var(&def.name);
            if fl.private_vars().contains_key(&key) {
                let message = format!("プライベート変数{}は既に定義されています", def.name);
                diag.warn(&message, Some(pos.clone()), WarningLevel::Error);
                return Err(message);
            }
            if let Some(constant) = check_erd_duplicates {
                warn_erd_identifier_duplicate(&def.name, constant, diag, pos);
            }
            fl.private_vars_mut().insert(key, def);
        }
    }
    Ok(())
}

/// `VARI` / `VARS` の宣言 (Emuera.NET `LogicalLineParser` の VARI/VARS 分岐に合わせた解釈)。
struct VariDecl {
    name: String,
    /// 変数登録用の `DIM(S) DYNAMIC ...`。
    dim: String,
    /// スカラー変数の初期値代入 (`SET` 行の引数)。配列は実行時に何もしない。
    assign: Option<String>,
}

/// Cuts a trailing `;` comment that is outside a `"..."` literal.
fn strip_vari_comment(s: &str) -> &str {
    let mut in_double = false;
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' if in_double => {
                chars.next();
            }
            '"' => in_double = !in_double,
            ';' if !in_double => return &s[..i],
            _ => {}
        }
    }
    s
}

fn split_vari_assignment(s: &str) -> (&str, &str) {
    let mut in_double = false;
    let mut depth: usize = 0;
    let mut prev: Option<char> = None;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if in_double {
            if c == '\\' {
                chars.next();
            } else if c == '"' {
                in_double = false;
            }
            prev = Some(c);
            continue;
        }
        match c {
            '"' => in_double = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => {
                let next_is_eq = matches!(chars.peek(), Some((_, '=')));
                let prev_is_op = matches!(
                    prev,
                    Some('=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
                );
                if !next_is_eq && !prev_is_op {
                    return (&s[..i], &s[i + 1..]);
                }
            }
            _ => {}
        }
        prev = Some(c);
    }
    (s, "")
}

fn split_vari_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut in_double = false;
    let mut depth: usize = 0;
    let mut start = 0;
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        if in_double {
            if c == '\\' {
                chars.next();
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// `VARI X = 式` / `VARI X, 3` / `VARI X, 3, 5` / `VARS X = "文字列"` を解釈する。
/// - 配列サイズは指定した値そのまま (`VARI GID, 3` は GID:0〜2)。
/// - `VARI` の初期値は実行のたびに評価される整数式。省略時は 0。
/// - `VARS` の初期値は最初と最後の `"` に挟まれた文字列をそのまま使う。省略時は空文字列。
fn parse_vari(is_str: bool, raw_arg: &str) -> VariDecl {
    let stmt = strip_vari_comment(raw_arg);
    let (left, right) = split_vari_assignment(stmt);
    let raw_parts = split_vari_commas(left);
    let mut parts = raw_parts.into_iter();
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

pub(super) fn warn_erd_identifier_duplicate(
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

#[cfg(test)]
mod vari_tests {
    use super::parse_vari;

    #[test]
    fn vars_initializer_keeps_semicolon_and_comma_inside_quotes() {
        let d = parse_vari(true, r#"AUDIT_S = "a;b,c" ; trailing comment"#);
        assert_eq!(d.name, "AUDIT_S");
        assert_eq!(d.dim, "DIMS DYNAMIC AUDIT_S");
        assert_eq!(d.assign.as_deref(), Some(r#"AUDIT_S '= "a;b,c""#));
    }

    #[test]
    fn vari_array_lengths_ignore_commas_in_parentheses() {
        let d = parse_vari(false, "AUDIT_I, MAX(2, 3)");
        assert_eq!(d.dim, "DIM DYNAMIC AUDIT_I, MAX(2, 3)");
        assert!(d.assign.is_none());
    }

    #[test]
    fn vari_initializer_splits_on_first_plain_assignment_only() {
        let d = parse_vari(false, "AUDIT_I = A == 1 ; note");
        assert_eq!(d.assign.as_deref(), Some("AUDIT_I = A == 1"));
        let d = parse_vari(false, "AUDIT_I");
        assert_eq!(d.assign.as_deref(), Some("AUDIT_I = 0"));
    }
}
