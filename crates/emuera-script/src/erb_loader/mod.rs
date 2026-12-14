mod call_depth;
mod control_flow;
mod pass1;
mod pass2;
mod pass3;
pub(crate) mod preprocess;

use crate::program::Program;
use emuera_core::{Config, DiagnosticSink, EmueraError, EraStreamReader, RenameMap, ReplaceConfig, UseLanguage, decode_era_bytes};
use emuera_core::parallel::for_each_ordered;
use emuera_data::{ConstantData, VariableData};
use std::path::{Path, PathBuf};
use crate::ident::IdentifierDictionary;
use std::fs;
use self::pass1::{PreParsedSource, pre_parse_source, apply_parsed_source};
use self::pass2::{set_labels_arg, resize_function_locals};
use self::pass3::check_script;

#[derive(Debug, Clone, Copy, Default)]
pub struct ErbLoadOptions {
    pub debug_mode: bool,
    pub analysis_mode: bool,
    pub force_reduce_all: bool,
    /// Leave every body decoded (see [`crate::program::PackedBody`]), e.g. to walk all lines.
    pub keep_bodies_unpacked: bool,
}

#[derive(Debug, Clone)]
pub struct ErbSourceFile {
    pub filename: String,
    pub content: String,
}

impl ErbSourceFile {
    /// Decodes one on-disk ERB file the way [`ErbLoader::load_erb_dir`] names and reads it, so a
    /// candidate built with [`ErbLoader::load_erb_sources`] (differential hot reload) matches a
    /// normal load.
    pub fn from_bytes(erb_dir: &Path, path: &Path, bytes: &[u8], language: UseLanguage) -> Self {
        Self {
            filename: erb_display_name(erb_dir, path),
            content: decode_era_bytes(bytes, language),
        }
    }
}

/// `\`-separated path below the ERB folder: the name used in positions and diagnostics.
fn erb_display_name(erb_dir: &Path, path: &Path) -> String {
    path.strip_prefix(erb_dir)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('/', "\\")
}

pub struct ErbLoader;

impl ErbLoader {
    pub fn collect_erb_paths(
        erb_dir: &Path,
        search_subdirectory: bool,
        _sort_with_filename: bool,
    ) -> Result<Vec<PathBuf>, EmueraError> {
        if !erb_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut files = Vec::new();
        collect_dir(erb_dir, search_subdirectory, &mut files)?;
        files.sort_by_cached_key(|p| emuera_core::erb_path_sort_key(p, erb_dir));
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
        let mut program = Program::with_files(
            paths.iter().map(|path| erb_display_name(erb_dir, path).into()),
        );
        let (min_level, analysis_mode) = (diag.min_level, diag.analysis_mode);
        let snapshot = idents.clone();
        let read_and_pre_parse = |p: &PathBuf| -> Result<PreParsedSource, EmueraError> {
            let bytes = fs::read(p).map_err(|e| {
                EmueraError::exe(format!("ERB読み込み失敗 {}: {e}", p.display()))
            })?;
            let content = decode_era_bytes(&bytes, config.use_language);
            drop(bytes);
            let rel = erb_display_name(erb_dir, p);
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
        let mut program = Program::with_files(sources.iter().map(|src| src.filename.as_str().into()));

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
    idents.link_local_slots(program);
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
    // Most bodies of a large variant never run (kojo branches for characters not on screen):
    // keep them deflated until first called.
    if !opts.keep_bodies_unpacked {
        program.pack_bodies();
    }
    emuera_core::reclaim_memory();
}

fn collect_dir(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> Result<(), EmueraError> {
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
