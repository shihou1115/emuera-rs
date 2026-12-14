use crate::dim::parse_dim_line;
use crate::erb_loader::preprocess::PPState;
use crate::ident::IdentifierDictionary;
use crate::value::{EvalContext, HeadlessConsoleQuery, VarsRef};
use emuera_core::{
    Config, DiagnosticSink, EmueraError, EraStreamReader, LexAnalyzeFlag, LexEndWith, LexOptions,
    LexicalAnalyzer, RenameMap, ReplaceConfig, ScriptPosition, Sfmt19937, StringStream,
    StrEndWith, WarningLevel, Word, WordCollection, discover_files_prioritized, DefineMacro,
};
use emuera_data::{ConstantData, VariableData};
use std::collections::VecDeque;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct HeaderLoadResult {
    pub files_loaded: usize,
    pub macros_added: usize,
    pub vars_added: usize,
    pub had_error: bool,
}

struct QueuedDimLine {
    wc: WordCollection,
    dims: bool,
    position: ScriptPosition,
}

pub struct HeaderFileLoader;

impl HeaderFileLoader {
    /// Discovers and loads all `*.ERH` files under `header_dir` (`HeaderFileLoader.cs`).
    #[allow(clippy::too_many_arguments)]
    pub fn load_header_files(
        header_dir: &Path,
        config: &Config,
        replace: &ReplaceConfig,
        rename: &RenameMap,
        constant: &ConstantData,
        vars: &mut VariableData,
        idents: &mut IdentifierDictionary,
        diag: &mut DiagnosticSink,
    ) -> Result<HeaderLoadResult, EmueraError> {
        let mut result = HeaderLoadResult::default();
        if !header_dir.is_dir() {
            return Ok(result);
        }

        let header_files = discover_files_prioritized(
            header_dir,
            ".ERH",
            None,
            config.search_subdirectory,
            config.sort_with_filename,
            true,
        )?;

        let mut no_error = true;
        let mut pass = HeaderPass::default();
        let macros_before = idents.macro_count();
        let vars_before = idents.user_global_var_count() + idents.user_chara_var_count();

        for (filename, path) in header_files {
            result.files_loaded += 1;
            let ok = load_single_header(
                &path,
                &filename,
                config,
                rename,
                idents,
                diag,
                &mut pass,
            );
            if !ok {
                no_error = false;
                break;
            }
        }

        if !pass.dim_queue.is_empty() {
            // Private mod v7: `&=`, so errors during deferred #DIM resolution propagate cleanly.
            no_error &= analyze_sharp_dim_lines(
                &mut pass.dim_queue,
                config,
                replace,
                constant,
                vars,
                idents,
                diag,
            );
        }

        result.macros_added = idents.macro_count().saturating_sub(macros_before);
        result.vars_added =
            (idents.user_global_var_count() + idents.user_chara_var_count()).saturating_sub(vars_before);
        vars.llm_chara_exposure = (no_error && idents.llm_enabled()).then(|| emuera_data::variable::LlmCharaExposure {
            ignore_case: config.ignore_case,
            allowed_vars: idents.llm_exposed_vars().to_vec(),
        });
        result.had_error = !no_error;
        Ok(result)
    }

    pub fn load_erd_files(
        csv_dir: &Path,
        erb_dir: &Path,
        config: &Config,
        vars: &VariableData,
        constant: &mut ConstantData,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        let user_vars: Vec<_> = vars.user_def_defs.iter()
            .map(|def| (def.name.as_str(), def.lengths.as_slice(), false))
            .chain(vars.user_def_chara_defs.iter()
                .map(|def| (def.name.as_str(), def.lengths.as_slice(), true)))
            .collect();
        constant.load_erd_data(csv_dir, erb_dir, &user_vars, config, diag)
    }
}

/// State shared by every header file of one load.
#[derive(Default)]
struct HeaderPass {
    dim_queue: VecDeque<QueuedDimLine>,
    /// C# HeaderFileLoader's `noError` field: a bad #DEFINE name only stops loading at the
    /// next header line read, in this file or the next one.
    stop_at_next_line: bool,
}

fn load_single_header(
    filepath: &Path,
    filename: &str,
    config: &Config,
    rename: &RenameMap,
    idents: &mut IdentifierDictionary,
    diag: &mut DiagnosticSink,
    pass: &mut HeaderPass,
) -> bool {
    let use_rename = config.use_rename_file && !rename.is_empty();
    let mut reader = match EraStreamReader::open(
        filepath,
        Some(filename),
        config.use_language,
        use_rename,
    ) {
        Ok(r) => r,
        Err(e) => {
            diag.warn(
                format!("{filename}のオープンに失敗しました: {e}"),
                Some(ScriptPosition::file_only(filename)),
                WarningLevel::Error,
            );
            return false;
        }
    };

    reader.set_replace_continuation_br(config.replace_continuation_br.clone());
    let rename_ref = if use_rename { Some(rename) } else { None };
    let mut no_error = true;
    let mut pp = PPState::default();

    loop {
        let lex_opts = LexOptions {
            system_allow_full_space: config.system_allow_full_space,
            system_ignore_triple_symbol: config.system_ignore_triple_symbol,
            debug_mode: false,
            use_macro: idents.use_macro(),
            has_rename_dic: use_rename,
        };
        let line_opt = match reader.read_enabled_line_numbered(pp.is_skipping(), rename_ref, &lex_opts) {
            Ok(v) => v,
            Err(e) => {
                diag.warn(
                    e.to_string(),
                    Some(
                        e.position()
                            .cloned()
                            .unwrap_or_else(|| ScriptPosition::new(filename, reader.line_no())),
                    ),
                    WarningLevel::Error,
                );
                return false;
            }
        };
        let Some((line_no, line_str)) = line_opt else {
            break;
        };
        if !no_error || pass.stop_at_next_line {
            return false;
        }
        let pos = ScriptPosition::new(filename, line_no);
        let warn_count_before = diag.warnings().len();
        if pp.try_consume(&line_str, idents, false, diag, pos.as_ref()) {
            if diag.warnings()[warn_count_before..]
                .iter()
                .any(|w| w.level == WarningLevel::Error)
            {
                no_error = false;
            }
            continue;
        }
        if pp.is_skipping() {
            continue;
        }
        let mut st = StringStream::new(&line_str);
        LexicalAnalyzer::skip_white_space(&mut st, &lex_opts);
        if st.current() != '#' {
            diag.warn(
                "ヘッダーの中に#で始まらない行があります",
                Some(pos),
                WarningLevel::Error,
            );
            return false;
        }
        st.shift_next();
        let sharp_id = match LexicalAnalyzer::read_single_identifier(&mut st, &lex_opts) {
            Ok(s) if !s.is_empty() => s,
            Ok(_) => {
                diag.warn("解釈できない#行です", Some(pos), WarningLevel::Warn);
                return false;
            }
            Err(e) => {
                diag.warn(e.to_string(), Some(pos), WarningLevel::Error);
                return false;
            }
        };
        let sharp_upper = if idents.ic_function() {
            sharp_id.to_ascii_uppercase()
        } else {
            sharp_id
        };
        if !matches!(sharp_upper.as_str(), "LLM_ENABLE" | "LLM_EXPOSE") {
            LexicalAnalyzer::skip_white_space(&mut st, &lex_opts);
        }

        match sharp_upper.as_str() {
            "LLM_ENABLE" | "LLM_EXPOSE" => {
                if let Err(e) = analyze_llm_directive(&sharp_upper, &st, idents) {
                    diag.warn(e.to_string(), Some(pos), WarningLevel::Error);
                    no_error = false;
                }
            }
            "DEFINE" => {
                if let Err(e) = analyze_sharp_define(&mut st, &pos, config, idents, diag, &mut pass.stop_at_next_line) {
                    diag.warn(
                        e.to_string(),
                        Some(e.position().cloned().unwrap_or(pos)),
                        WarningLevel::Error,
                    );
                    no_error = false;
                }
            }
            "FUNCTION" | "FUNCTIONS" => {
                diag.warn(
                    "ヘッダー内での#FUNCTION/#FUNCTIONS宣言は未実装です",
                    Some(pos),
                    WarningLevel::Error,
                );
                no_error = false;
            }
            "DIM" | "DIMS" => {
                let mut err_pos = Some(pos.clone());
                match LexicalAnalyzer::analyse(
                    &mut st,
                    LexEndWith::EoL,
                    LexAnalyzeFlag::ALLOW_ASSIGNMENT,
                    &lex_opts,
                    idents,
                    Some((diag, err_pos.as_ref())),
                ) {
                    Ok(wc) => {
                        pass.dim_queue.push_back(QueuedDimLine {
                            wc,
                            dims: sharp_upper == "DIMS",
                            position: pos,
                        });
                    }
                    Err(e) => {
                        if let Some(p) = e.position() {
                            err_pos = Some(p.clone());
                        }
                        diag.warn(e.to_string(), err_pos, WarningLevel::Error);
                        no_error = false;
                    }
                }
            }
            other => {
                diag.warn(
                    format!("#{other}は解釈できないプリプロセッサです"),
                    Some(pos),
                    WarningLevel::Error,
                );
                return false;
            }
        }
    }

    if pp.has_open_frames() {
        diag.warn(
            "ファイルの終端までに[ENDIF]または[SKIPEND]が閉じられていません",
            Some(ScriptPosition::new(filename, reader.line_no().max(1))),
            WarningLevel::Error,
        );
        no_error = false;
    }

    no_error
}

fn analyze_llm_directive(
    directive: &str,
    st: &StringStream,
    idents: &mut IdentifierDictionary,
) -> Result<(), EmueraError> {
    let input = st.substring_from_current();
    let input = input.trim_start();
    if directive == "LLM_ENABLE" {
        if !input.is_empty() && !input.starts_with(';') {
            return Err(EmueraError::code("#LLM_ENABLEに引数は指定できません"));
        }
        if let Some(name) = idents.llm_opt_in_name_conflict() {
            return Err(EmueraError::code(format!(
                "#LLM_ENABLEで予約される名前{name}は既に使われています"
            )));
        }
        idents.enable_llm();
        return Ok(());
    }

    if !idents.llm_enabled() {
        return Err(EmueraError::code("#LLM_EXPOSEの前に#LLM_ENABLEが必要です"));
    }
    for (table, name) in parse_llm_exposures(input)? {
        idents.add_llm_exposed_var(table, name);
    }
    Ok(())
}

fn parse_llm_exposures(mut input: &str) -> Result<Vec<(String, String)>, EmueraError> {
    let malformed = || EmueraError::code("#LLM_EXPOSEの引数はTABLE:NAME形式で指定してください");
    let mut entries = Vec::new();
    loop {
        let delim = input.find([':', ',', ';']).unwrap_or(input.len());
        let has_colon = input.as_bytes().get(delim) == Some(&b':');
        let table = input[..delim].trim().to_ascii_uppercase();
        if !has_colon {
            if !matches!(table.as_str(), "NAME" | "CALLNAME" | "NICKNAME" | "MASTERNAME") {
                return Err(malformed());
            }
            input = &input[delim..];
            entries.push((table, "*".to_owned()));
        } else {
            if !matches!(
                table.as_str(),
                "ABL" | "EXP" | "TALENT" | "PALAM" | "TRAIN" | "MARK" | "ITEM" | "BASE"
                    | "MAXBASE" | "SOURCE" | "EX" | "STR" | "EQUIP" | "TEQUIP" | "FLAG"
                    | "TFLAG" | "CFLAG" | "TCVAR" | "CSTR" | "STAIN" | "CDFLAG1" | "CDFLAG2"
                    | "STRNAME" | "TSTR" | "SAVESTR" | "GLOBAL" | "GLOBALS" | "NAME"
                    | "CALLNAME" | "NICKNAME" | "MASTERNAME" | "RELATION"
            ) {
                return Err(EmueraError::code(format!(
                    "#LLM_EXPOSEで指定できないテーブルです: {table}"
                )));
            }

            input = input[delim + 1..].trim_start();
            let name = if let Some(quoted) = input.strip_prefix('"') {
                let mut name_stream = StringStream::new(quoted);
                let name = LexicalAnalyzer::read_string(&mut name_stream, StrEndWith::DoubleQuotation)?;
                if name_stream.current() != '"' {
                    return Err(malformed());
                }
                let end = quoted
                    .char_indices()
                    .nth(name_stream.position())
                    .ok_or_else(malformed)?
                    .0;
                input = quoted[end + 1..].trim_start();
                name
            } else {
                let end = input.find([',', ';']).unwrap_or(input.len());
                let name = input[..end].trim();
                if name.contains([':', '"']) {
                    return Err(malformed());
                }
                input = &input[end..];
                name.to_owned()
            };
            if name.trim().is_empty() {
                return Err(malformed());
            }
            entries.push((table, name));
        }

        if let Some(rest) = input.strip_prefix(',') {
            input = rest;
        } else if input.is_empty() || input.starts_with(';') {
            return Ok(entries);
        } else {
            return Err(malformed());
        }
    }
}

fn analyze_sharp_define(
    st: &mut StringStream,
    pos: &ScriptPosition,
    config: &Config,
    idents: &mut IdentifierDictionary,
    diag: &mut DiagnosticSink,
    stop_at_next_line: &mut bool,
) -> Result<(), EmueraError> {
    let lex_opts = LexOptions {
        system_allow_full_space: config.system_allow_full_space,
        system_ignore_triple_symbol: config.system_ignore_triple_symbol,
        debug_mode: false,
        use_macro: idents.use_macro(),
        has_rename_dic: false,
    };
    // C# ReadSingleIdentifier never returns null, so "置換元の識別子がありません" is unreachable and
    // a bare `#DEFINE` declares an empty macro with an empty name.
    let raw_id = LexicalAnalyzer::read_single_identifier(st, &lex_opts)?;
    let src_id = idents.norm_var(&raw_id);
    if let Err(e) = idents.check_user_macro_name(&src_id) {
        // C# CheckUserMacroName (level 2): warn, set `noError = false` and skip this line.
        diag.warn(e.to_string(), Some(pos.clone()), WarningLevel::Error);
        *stop_at_next_line = true;
        return Ok(());
    }

    let has_arg = st.current() == '(';
    let mut wc = LexicalAnalyzer::analyse(
        st,
        LexEndWith::EoL,
        LexAnalyzeFlag::ALLOW_ASSIGNMENT,
        &lex_opts,
        idents,
        Some((diag, Some(pos))),
    )?;
    if wc.eol() {
        idents.add_macro(DefineMacro::new(src_id, WordCollection::new(), 0))?;
        return Ok(());
    }

    if has_arg {
        wc.shift_next();
        if wc.current_word().word_type() == ')' {
            return Err(EmueraError::code_at(
                "関数型マクロの引数を0個にすることはできません",
                pos.clone(),
            ));
        }
        let mut arg_ids: Vec<String> = Vec::new();
        while !wc.eol() {
            let Word::Identifier(id) = wc.current_word().clone() else {
                return Err(EmueraError::code_at(
                    "置換元の引数指定の書式が間違っています",
                    pos.clone(),
                ));
            };
            if arg_ids.contains(&id) {
                return Err(EmueraError::code_at(
                    "置換元の引数に同じ文字が2回以上使われています",
                    pos.clone(),
                ));
            }
            arg_ids.push(id);
            wc.shift_next();
            match wc.current_word().word_type() {
                ',' => wc.shift_next(),
                ')' => break,
                _ => {
                    return Err(EmueraError::code_at(
                        "置換元の引数指定の書式が間違っています",
                        pos.clone(),
                    ));
                }
            }
        }
        if wc.eol() {
            return Err(EmueraError::code_at(
                "')'が閉じられていません",
                pos.clone(),
            ));
        }
        wc.shift_next();
        if wc.eol() {
            return Err(EmueraError::code_at(
                "置換先の式がありません",
                pos.clone(),
            ));
        }
        return Err(EmueraError::code_at(
            "関数型マクロは宣言できません",
            pos.clone(),
        ));
    }

    let mut dest_wc = WordCollection::new();
    while let Some(entry) = wc.current().cloned() {
        if wc.eol() {
            break;
        }
        dest_wc.add_entry(entry);
        wc.shift_next();
    }
    idents.add_macro(DefineMacro::new(src_id, dest_wc, 0))?;
    Ok(())
}

fn analyze_sharp_dim_lines(
    dim_queue: &mut VecDeque<QueuedDimLine>,
    config: &Config,
    replace: &ReplaceConfig,
    constant: &ConstantData,
    vars: &mut VariableData,
    idents: &mut IdentifierDictionary,
    diag: &mut DiagnosticSink,
) -> bool {
    let mut no_error = true;
    let mut try_again = true;
    let mut rng = Sfmt19937::from_seed(0);
    let mut console = HeadlessConsoleQuery::default();

    while !dim_queue.is_empty() {
        let count = dim_queue.len();
        for _ in 0..count {
            let mut item = dim_queue.pop_front().unwrap();
            let parsed = {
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
                    current_function_key: None,
                    private_var_defs: None,
                    game_dir: None,
                    position: Some(item.position.as_ref()),
                };
                parse_dim_line(
                    &mut item.wc,
                    item.dims,
                    false,
                    Some(item.position.clone()),
                    &mut eval_ctx,
                )
            };
            match parsed {
                Ok(def) => {
                    if let Err(e) = idents.add_user_var(def, vars) {
                        diag.warn(e.to_string(), Some(item.position), WarningLevel::Error);
                        no_error = false;
                    }
                }
                Err(EmueraError::IdentifierNotFound { message, .. }) => {
                    if try_again {
                        item.wc.pointer = 0;
                        dim_queue.push_back(item);
                    } else {
                        diag.warn(message, Some(item.position), WarningLevel::Error);
                        no_error = false;
                    }
                }
                Err(e) => {
                    diag.warn(e.to_string(), Some(item.position), WarningLevel::Error);
                    no_error = false;
                }
            }
        }
        if dim_queue.len() == count {
            try_again = false;
        }
    }
    no_error
}
