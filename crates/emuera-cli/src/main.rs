mod ai_playtest;
mod bench;

use emuera_core::{
    Config, DiagnosticSink, EmueraError, PositionRef, RenameMap, ReplaceConfig, Sfmt19937, Warning,
    WarningLevel,
};
use emuera_data::{ConstantData, GameBase, VariableData};
use emuera_runtime::{
    ButtonValue, ConsoleStyleState, HeadlessConsole, InputRequest, InputResponse, InputType,
    OutputEvent, Process, RunOutcome, RuntimeConsole, RuntimeGame,
};
use emuera_script::{
    ConsoleQuery, ErbLoadOptions, ErbLoader, EvalContext, HeaderFileLoader, HeaderLoadResult,
    HeadlessConsoleQuery, IdentifierDictionary, ParseContext, TextAlignment, Value, VarsRef,
    eval_expr, eval_str_form, parse_expression_str, parse_str_form_str, restructure,
};
use serde::Serialize;
use std::cell::Cell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

#[derive(Debug, Serialize)]
struct InspectReport {
    game_dir: String,
    title: String,
    author: String,
    year: String,
    version_text: String,
    unique_code: i64,
    window_title: String,
    ignore_case: bool,
    use_rename_file: bool,
    use_replace_file: bool,
    max_log: i32,
    rename_entries: usize,
    item_count: usize,
    character_template_count: usize,
    erh_files_loaded: usize,
    macros_count: usize,
    user_global_vars_count: usize,
    user_chara_vars_count: usize,
    erh_had_error: bool,
    characters: Vec<CharaSummary>,
    warnings: Vec<Warning>,
}

#[derive(Debug, Serialize)]
struct CheckReport {
    game_title: String,
    erh_files_loaded: usize,
    erh_had_error: bool,
    erb_files_loaded: usize,
    function_count: usize,
    event_bucket_count: usize,
    user_method_count: usize,
    total_lines: usize,
    instruction_count: usize,
    error_count: usize,
    warning_count: usize,
    warnings: Vec<Warning>,
}

#[derive(Debug, Serialize)]
struct CharaSummary {
    no: i64,
    csv_no: i64,
    is_sp_chara: bool,
    name: String,
    callname: String,
}

#[derive(Debug, Serialize)]
struct EvalReport {
    value_type: &'static str,
    int_value: Option<i64>,
    str_value: Option<String>,
    warnings: Vec<Warning>,
}

struct LoadedGame {
    config: Config,
    replace: ReplaceConfig,
    constant: ConstantData,
    var_data: VariableData,
    idents: IdentifierDictionary,
    rename: RenameMap,
    erh_result: HeaderLoadResult,
    diag: DiagnosticSink,
}

fn load_game(
    exe_dir: &Path,
    debug_mode: bool,
    analysis_mode: bool,
) -> Result<LoadedGame, Box<dyn std::error::Error>> {
    let csv_dir = emuera_core::ci_join(exe_dir, "csv");
    let erb_dir = emuera_core::ci_join(exe_dir, "erb");
    if !csv_dir.is_dir() {
        return Err(format!("csv folder not found: {}", csv_dir.display()).into());
    }
    if !erb_dir.is_dir() {
        return Err(format!("erb folder not found: {}", erb_dir.display()).into());
    }

    let mut diag = DiagnosticSink::new(
        if debug_mode { WarningLevel::Info.as_i32() } else { 1 },
        analysis_mode,
    );
    let mut config = Config::load_from_dir(exe_dir, &csv_dir, analysis_mode, &mut diag)?;
    let setting = emuera_core::SettingJson::load_from_dir(exe_dir, &mut diag);
    config.use_scoped_variable_instruction = setting.use_scoped_variable_instruction;
    diag.min_level = if debug_mode {
        WarningLevel::Info.as_i32()
    } else {
        config.display_warning_level
    };

    let mut replace = ReplaceConfig::default();
    if config.use_replace_file && !analysis_mode {
        replace.load_from_file(&emuera_core::ci_join(&csv_dir, "_Replace.csv"), config.use_language, &mut diag)?;
    }

    let rename = if config.use_rename_file {
        RenameMap::load_from_file(&emuera_core::ci_join(&csv_dir, "_Rename.csv"), config.use_language)?
    } else {
        RenameMap::default()
    };

    let game_base = GameBase::load_from_csv(&emuera_core::ci_join(&csv_dir, "GAMEBASE.CSV"), &config, &mut diag)?;
    let chara_rename = (config.use_rename_file && setting.use_rename_in_chara_csv).then_some(&rename);
    let mut constant = ConstantData::load_data_with_rename(&csv_dir, &config, chara_rename, &mut diag)?;
    let mut var_data = VariableData::new(game_base, &constant, &replace);
    let mut idents = IdentifierDictionary::new(&config, &constant);
    let erh_result = HeaderFileLoader::load_header_files(
        &erb_dir,
        &config,
        &replace,
        &rename,
        &constant,
        &mut var_data,
        &mut idents,
        &mut diag,
    )?;

    if !erh_result.had_error && config.use_erd {
        HeaderFileLoader::load_erd_files(&csv_dir, &erb_dir, &config, &var_data, &mut constant, &mut diag)?;
    }

    Ok(LoadedGame {
        config,
        replace,
        constant,
        var_data,
        idents,
        rename,
        erh_result,
        diag,
    })
}

fn new_empty_game() -> LoadedGame {
    let config = Config::default();
    let replace = ReplaceConfig::default();
    let constant = ConstantData::new();
    let var_data = VariableData::new(GameBase::default(), &constant, &replace);
    let idents = IdentifierDictionary::new(&config, &constant);
    LoadedGame {
        config,
        replace,
        constant,
        var_data,
        idents,
        rename: RenameMap::default(),
        erh_result: HeaderLoadResult::default(),
        diag: DiagnosticSink::new(1, false),
    }
}

// Windows 既定ヒープは小さな確保・解放が多いインタプリタで遅い (解放処理だけで実行時間の約半分を占めていた)。
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

unsafe extern "C" {
    fn mi_collect(force: bool);
}

fn reclaim_mimalloc() {
    // SAFETY: `mi_collect` is unconditionally exported by the linked mimalloc global allocator.
    unsafe { mi_collect(true) };
}

fn main() -> ExitCode {
    emuera_core::set_memory_reclaim_hook(reclaim_mimalloc);
    // 数千行を行連結した1つの式は式木が深く、メインスレッドの既定 1MB では溢れるので大きいスタックで動かす。
    std::thread::Builder::new()
        .name("emuera-main".into())
        .stack_size(256 * 1024 * 1024)
        .spawn(real_main)
        .expect("failed to spawn main thread")
        .join()
        .unwrap_or(ExitCode::FAILURE)
}

fn real_main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_usage();
        print_run_usage();
        bench::usage();
        ai_playtest::usage();
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "inspect" => run_inspect_cmd(&args[1..]),
        "eval" => run_eval_cmd(&args[1..]),
        "check" => run_check_cmd(&args[1..]),
        "run" => run_cmd(&args[1..]),
        "bench" => bench::command(&args[1..]),
        "ai-playtest" | "replay" => ai_playtest::command(&args[1..], args[0] == "replay"),
        other => {
            eprintln!("Unknown subcommand: {other}");
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn run_inspect_cmd(args: &[String]) -> ExitCode {
    let mut game_dir: Option<PathBuf> = None;
    let mut json_output = false;
    let mut debug_mode = false;
    let mut analysis_mode = false;

    for arg in args {
        match arg.as_str() {
            "--json" => json_output = true,
            "--debug" => debug_mode = true,
            "--analysis" => analysis_mode = true,
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            s if s.starts_with('-') => {
                eprintln!("Unknown flag: {s}");
                return ExitCode::from(2);
            }
            path => {
                if game_dir.is_some() {
                    eprintln!("Multiple <game_dir> arguments provided");
                    return ExitCode::from(2);
                }
                game_dir = Some(emuera_core::resolve_game_dir(Path::new(path)));
            }
        }
    }

    let Some(dir) = game_dir else {
        eprintln!("Missing <game_dir> argument");
        print_usage();
        return ExitCode::from(2);
    };

    match run_inspect(&dir, json_output, debug_mode, analysis_mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_eval_cmd(args: &[String]) -> ExitCode {
    let mut expr: Option<String> = None;
    let mut game_dir: Option<PathBuf> = None;
    let mut strform_mode = false;
    let mut json_output = false;
    let mut add_charas: Vec<i64> = Vec::new();

    let mut after_double_dash = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if after_double_dash {
            if expr.is_some() {
                eprintln!("Multiple <expr> arguments provided");
                return ExitCode::from(2);
            }
            expr = Some(arg.to_string());
            i += 1;
            continue;
        }
        match arg {
            "--" => after_double_dash = true,
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            "--strform" => strform_mode = true,
            "--json" => json_output = true,
            "--game" => {
                i += 1;
                let Some(dir) = args.get(i) else {
                    eprintln!("Missing directory argument for --game");
                    return ExitCode::from(2);
                };
                game_dir = Some(emuera_core::resolve_game_dir(Path::new(dir)));
            }
            "--add-chara" => {
                i += 1;
                let Some(raw) = args.get(i) else {
                    eprintln!("Missing character number for --add-chara");
                    return ExitCode::from(2);
                };
                match raw.parse::<i64>() {
                    Ok(no) => add_charas.push(no),
                    Err(_) => {
                        eprintln!("Invalid character number for --add-chara: {raw}");
                        return ExitCode::from(2);
                    }
                }
            }
            s if s.starts_with("--")
                || (s.starts_with('-')
                    && s.as_bytes().get(1).is_some_and(|b| b.is_ascii_alphabetic())) =>
            {
                eprintln!("Unknown flag: {s}");
                return ExitCode::from(2);
            }
            s => {
                if expr.is_some() {
                    eprintln!("Multiple <expr> arguments provided");
                    return ExitCode::from(2);
                }
                expr = Some(s.to_string());
            }
        }
        i += 1;
    }

    let Some(expr_str) = expr else {
        eprintln!("Missing <expr> argument");
        print_usage();
        return ExitCode::from(2);
    };

    match run_eval(
        &expr_str,
        game_dir.as_deref(),
        strform_mode,
        &add_charas,
        json_output,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_inspect(
    exe_dir: &Path,
    json_output: bool,
    debug_mode: bool,
    analysis_mode: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut loaded = load_game(exe_dir, debug_mode, analysis_mode)?;

    let defined_items = loaded.constant.names[emuera_data::CsvNameTable::Item as usize]
        .iter()
        .filter(|n| n.as_deref().is_some_and(|s| !s.is_empty()))
        .count();

    let characters: Vec<CharaSummary> = loaded
        .constant
        .character_templates
        .iter()
        .map(|c| CharaSummary {
            no: c.no,
            csv_no: c.csv_no,
            is_sp_chara: c.is_sp_chara,
            name: c.name.as_deref().unwrap_or("").to_owned(),
            callname: c.callname.as_deref().unwrap_or("").to_owned(),
        })
        .collect();

    let report = InspectReport {
        game_dir: exe_dir.display().to_string(),
        title: loaded.var_data.game_base.title.clone(),
        author: loaded.var_data.game_base.author.clone(),
        year: loaded.var_data.game_base.year.clone(),
        version_text: loaded.var_data.game_base.version_text(),
        unique_code: loaded.var_data.game_base.unique_code,
        window_title: loaded.var_data.game_base.window_title.clone(),
        ignore_case: loaded.config.ignore_case,
        use_rename_file: loaded.config.use_rename_file,
        use_replace_file: loaded.config.use_replace_file,
        max_log: loaded.config.max_log,
        rename_entries: loaded.rename.len(),
        item_count: defined_items,
        character_template_count: characters.len(),
        erh_files_loaded: loaded.erh_result.files_loaded,
        macros_count: loaded.idents.macro_count(),
        user_global_vars_count: loaded.idents.user_global_var_count(),
        user_chara_vars_count: loaded.idents.user_chara_var_count(),
        erh_had_error: loaded.erh_result.had_error,
        characters,
        warnings: loaded.diag.drain(),
    };

    if json_output {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("Game Dir   : {}", report.game_dir);
        println!("Title      : {} ({})", report.title, report.version_text);
        println!("Author     : {} ({})", report.author, report.year);
        println!("Window     : {}", report.window_title);
        println!("UniqueCode : {}", report.unique_code);
        println!(
            "Config     : ignore_case={}, rename={} ({} entries), replace={}, max_log={}",
            report.ignore_case,
            report.use_rename_file,
            report.rename_entries,
            report.use_replace_file,
            report.max_log
        );
        println!(
            "CSV Data   : {} defined items, {} character templates",
            report.item_count, report.character_template_count
        );
        println!(
            "ERH Data   : {} files, {} macros, {} global vars, {} chara vars, had_error={}",
            report.erh_files_loaded,
            report.macros_count,
            report.user_global_vars_count,
            report.user_chara_vars_count,
            report.erh_had_error
        );
        for c in &report.characters {
            println!(
                "  - Chara #{:<4} (csv={}, sp={}): {} / {}",
                c.no, c.csv_no, c.is_sp_chara, c.name, c.callname
            );
        }
        println!("Warnings   : {}", report.warnings.len());
        for w in &report.warnings {
            println!("  {w}");
        }
    }
    Ok(())
}

fn run_eval(
    expr_str: &str,
    game_dir: Option<&Path>,
    strform_mode: bool,
    add_charas: &[i64],
    json_output: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut loaded = match game_dir {
        Some(dir) => load_game(dir, false, false)?,
        None => new_empty_game(),
    };
    if loaded.erh_result.had_error {
        return Err("header (.ERH) loading reported errors".into());
    }

    for &no in add_charas {
        loaded
            .var_data
            .add_character_from_template(no, &loaded.constant, &loaded.replace)?;
    }

    let mut rng = Sfmt19937::from_seed(1);
    let mut console = HeadlessConsoleQuery::default();

    let value = if strform_mode {
        let sf = {
            let mut pctx = ParseContext {
                config: &loaded.config,
                constant: &loaded.constant,
                idents: &loaded.idents,
                diag: &mut loaded.diag,
                allow_private_vars: None,
                position: None,
            };
            parse_str_form_str(expr_str, &mut pctx)?
        };
        let mut ectx = EvalContext {
            config: &loaded.config,
            replace: &loaded.replace,
            constant: &loaded.constant,
            vars: VarsRef::ReadWrite(&mut loaded.var_data),
            rng: &mut rng,
            idents: &loaded.idents,
            diag: &mut loaded.diag,
            console: &mut console,
            user_methods: None,
            current_function_key: None,
            private_var_defs: None,
            game_dir,
            position: None,
        };
        Value::Str(eval_str_form(&sf, &mut ectx)?)
    } else {
        let ast = {
            let mut pctx = ParseContext {
                config: &loaded.config,
                constant: &loaded.constant,
                idents: &loaded.idents,
                diag: &mut loaded.diag,
                allow_private_vars: None,
                position: None,
            };
            parse_expression_str(expr_str, &mut pctx)?
        };
        let mut ectx = EvalContext {
            config: &loaded.config,
            replace: &loaded.replace,
            constant: &loaded.constant,
            vars: VarsRef::ReadWrite(&mut loaded.var_data),
            rng: &mut rng,
            idents: &loaded.idents,
            diag: &mut loaded.diag,
            console: &mut console,
            user_methods: None,
            current_function_key: None,
            private_var_defs: None,
            game_dir,
            position: None,
        };
        let folded = restructure(ast, &mut ectx)?;
        eval_expr(&folded, &mut ectx)?
    };

    let warnings = loaded.diag.drain();
    if json_output {
        let report = match value {
            Value::Int(v) => EvalReport {
                value_type: "int",
                int_value: Some(v),
                str_value: None,
                warnings,
            },
            Value::Str(s) => EvalReport {
                value_type: "str",
                int_value: None,
                str_value: Some(s),
                warnings,
            },
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{value}");
        for w in &warnings {
            eprintln!("Warning: {w}");
        }
    }
    Ok(())
}

fn print_usage() {
    println!("Usage:");
    println!("  emuera-cli inspect <game_dir> [--json] [--debug] [--analysis]");
    println!("  emuera-cli eval <expr> [--game <dir>] [--strform] [--add-chara <no>] [--json]");
    println!("  emuera-cli check <game_dir> [--json] [--debug] [--analysis] [--reduce-all]");
}

fn run_check_cmd(args: &[String]) -> ExitCode {
    let mut game_dir: Option<PathBuf> = None;
    let mut json_output = false;
    let mut debug_mode = false;
    let mut analysis_mode = false;
    let mut force_reduce_all = false;

    for arg in args {
        match arg.as_str() {
            "--json" => json_output = true,
            "--debug" => debug_mode = true,
            "--analysis" => analysis_mode = true,
            "--reduce-all" => force_reduce_all = true,
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            s if s.starts_with('-') => {
                eprintln!("Unknown flag: {s}");
                return ExitCode::from(2);
            }
            other => {
                if game_dir.is_none() {
                    game_dir = Some(emuera_core::resolve_game_dir(Path::new(other)));
                } else {
                    eprintln!("Unexpected argument: {other}");
                    return ExitCode::from(2);
                }
            }
        }
    }

    let Some(dir) = game_dir else {
        eprintln!("Error: <game_dir> is required.");
        print_usage();
        return ExitCode::from(2);
    };

    let mut loaded = match load_game(&dir, debug_mode, analysis_mode) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("Check failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    if debug_mode {
        loaded.diag.min_level = WarningLevel::Info.as_i32();
    }

    let erb_dir = emuera_core::ci_join(&dir, "erb");
    let (program, erb_files_loaded) = match ErbLoader::load_erb_dir(
        &erb_dir,
        &loaded.config,
        &loaded.replace,
        &loaded.rename,
        &loaded.constant,
        &mut loaded.var_data,
        &mut loaded.idents,
        &mut loaded.diag,
        ErbLoadOptions {
            debug_mode,
            analysis_mode,
            force_reduce_all,
            // Only counted here: packing would be wasted work.
            keep_bodies_unpacked: true,
        },
    ) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("Check failed loading ERB: {e}");
            return ExitCode::FAILURE;
        }
    };

    let warnings = loaded.diag.drain();
    let error_count = warnings
        .iter()
        .filter(|w| w.level >= WarningLevel::Error)
        .count();
    let warning_count = warnings
        .iter()
        .filter(|w| w.level < WarningLevel::Error)
        .count();
    let user_method_count = program
        .labels
        .iter()
        .filter(|l| l.method_return_type.is_some() && !l.is_overloaded && !l.is_error)
        .count();

    let report = CheckReport {
        game_title: loaded.var_data.game_base.title.clone(),
        erh_files_loaded: loaded.erh_result.files_loaded,
        erh_had_error: loaded.erh_result.had_error,
        erb_files_loaded,
        function_count: program.function_count(),
        event_bucket_count: program.event_labels.len(),
        user_method_count,
        total_lines: program.total_lines(),
        instruction_count: program.instruction_count(),
        error_count,
        warning_count,
        warnings,
    };

    if json_output {
        match serde_json::to_string_pretty(&report) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("JSON serialization error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        println!("Game       : {}", report.game_title);
        println!(
            "ERH Data   : {} files, had_error={}",
            report.erh_files_loaded, report.erh_had_error
        );
        println!(
            "ERB Data   : {} files, {} functions ({} #FUNCTION/#FUNCTIONS, {} event groups), {} lines ({} instructions)",
            report.erb_files_loaded,
            report.function_count,
            report.user_method_count,
            report.event_bucket_count,
            report.total_lines,
            report.instruction_count
        );
        println!(
            "Diagnostics: {} errors, {} warnings",
            report.error_count, report.warning_count
        );
        for (shown, w) in report.warnings.iter().enumerate() {
            if shown >= 50 && w.level < WarningLevel::Error {
                continue;
            }
            let tag = match w.level {
                WarningLevel::Info => "INFO",
                WarningLevel::Warn => "WARN",
                WarningLevel::Error => "ERROR",
                WarningLevel::Fatal => "FATAL",
            };
            match &w.position {
                Some(pos) => println!("  [{tag}] {pos}: {}", w.message),
                None => println!("  [{tag}] {}", w.message),
            }
        }
        if report.warning_count > 50 {
            println!("  ... (additional warnings truncated)");
        }
    }

    // The process exits right after this; freeing millions of parsed lines one by one only
    // delays the exit (about 0.4 s on a large variant), so leave it to the OS.
    std::mem::forget(program);
    std::mem::forget(loaded);
    if report.error_count > 0 || report.erh_had_error {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[derive(Debug)]
struct RunOptions {
    game_dir: PathBuf,
    inputs: VecDeque<String>,
    auto_wait: bool,
    /// `--typed-ahead`: a queued input answers a timed input (typed before the timer ran out).
    typed_ahead: bool,
    save_dir: Option<PathBuf>,
    max_steps: u64,
    seed: u64,
    debug: bool,
    reduce_all: bool,
    json: bool,
}

impl RunOptions {
    fn parse(args: &[String]) -> Result<Option<Self>, String> {
        let mut options = Self {
            game_dir: PathBuf::new(),
            inputs: VecDeque::new(),
            auto_wait: false,
            typed_ahead: false,
            save_dir: None,
            max_steps: 1_000_000,
            seed: 1,
            debug: false,
            reduce_all: false,
            json: false,
        };
        let mut args = args.iter().map(String::as_str);
        let mut game_dir = None;
        while let Some(arg) = args.next() {
            match arg {
                "-h" | "--help" => return Ok(None),
                "--auto-wait" => options.auto_wait = true,
                "--typed-ahead" => options.typed_ahead = true,
                "--debug" => options.debug = true,
                "--all" | "--reduce-all" => options.reduce_all = true,
                "--json" => options.json = true,
                "--input" | "--inputs" | "--save-dir" | "--max-steps" | "--seed" => {
                    let value = args.next().ok_or_else(|| format!("Missing value for {arg}"))?;
                    match arg {
                        "--input" => options.inputs.push_back(value.to_owned()),
                        "--inputs" => {
                            if let Some(path) = value.strip_prefix('@') {
                                let content = std::fs::read_to_string(path)
                                    .map_err(|err| format!("Could not read inputs file {path}: {err}"))?;
                                for line in content.lines() {
                                    append_inputs(&mut options.inputs, line);
                                }
                            } else {
                                append_inputs(&mut options.inputs, value);
                            }
                        }
                        "--save-dir" => options.save_dir = Some(PathBuf::from(value)),
                        "--max-steps" => {
                            options.max_steps = value.parse().map_err(|_| format!("Invalid step budget: {value}"))?;
                        }
                        "--seed" => {
                            options.seed = value.parse().map_err(|_| format!("Invalid seed: {value}"))?;
                        }
                        _ => unreachable!(),
                    }
                }
                flag if flag.starts_with('-') => return Err(format!("Unknown flag: {flag}")),
                path if game_dir.is_none() => game_dir = Some(emuera_core::resolve_game_dir(Path::new(path))),
                other => return Err(format!("Unexpected argument: {other}")),
            }
        }
        options.game_dir = game_dir.ok_or("Missing <game_dir> argument")?;
        Ok(Some(options))
    }
}

fn append_inputs(queue: &mut VecDeque<String>, list: &str) {
    queue.extend(
        list.split([',', '\n'])
            .map(|value| value.strip_suffix('\r').unwrap_or(value).to_owned()),
    );
}

#[derive(Debug, Default, Serialize)]
struct RunReport {
    outcome: &'static str,
    steps: u64,
    lines: Vec<String>,
    events: Vec<OutputEvent>,
    pending_input: Option<InputRequest>,
    warnings: Vec<Warning>,
    error: Option<String>,
    /// Set when start-up stopped because the ERB load had errors (C# `noError == false`).
    #[serde(skip_serializing_if = "Option::is_none")]
    erb_load_error: Option<emuera_script::ErbLoadError>,
    /// Set when start-up stopped because the ERH header load failed (C# `LoadHeaderFiles`).
    #[serde(skip_serializing_if = "Option::is_none")]
    erh_load_error: Option<emuera_script::ErbLoadError>,
    await_ms: Option<i64>,
}

fn print_run_usage() {
    println!("  emuera-cli run <game_dir> [--input <str>] [--inputs <list|@file>] [--auto-wait] [--typed-ahead] [--save-dir <path>] [--max-steps <n>] [--seed <u64>] [--debug] [--all|--reduce-all] [--json]");
}

fn run_cmd(args: &[String]) -> ExitCode {
    let mut options = match RunOptions::parse(args) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print_run_usage();
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("Error: {err}");
            return ExitCode::from(2);
        }
    };

    let mut report = RunReport::default();
    if let Err(err) = run_game(&mut options, &mut report) {
        report.outcome = "Error";
        // 実行時エラーはスクリプトの位置も添える。
        let position = err
            .downcast_ref::<emuera_core::EmueraError>()
            .and_then(|e| e.position())
            .map(|p| format!(" ({}:{})", p.filename, p.line_no))
            .unwrap_or_default();
        report.error = Some(format!("{err}{position}"));
    }
    if options.json {
        match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(err) => {
                eprintln!("JSON serialization error: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        for line in &report.lines {
            println!("{line}");
        }
        for warning in &report.warnings {
            eprintln!("{warning}");
        }
        if let Some(error) = &report.error {
            eprintln!("Error: {error}");
        } else if let Some(request) = &report.pending_input {
            eprintln!("Waiting for input: {:?}", request.input_type);
        } else if let Some(ms) = report.await_ms {
            eprintln!("Await: {ms} ms");
        } else if report.outcome == "StepLimitReached" {
            eprintln!("Step limit reached after {} steps", report.steps);
        }
    }
    if report.error.is_some() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_game(options: &mut RunOptions, report: &mut RunReport) -> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeGame::load_with_options(
        &options.game_dir, options.save_dir.clone(), options.debug, false,
        options.reduce_all, &mut report.warnings,
    )?;
    game.rng = Sfmt19937::from_seed(options.seed as i64);
    let output = Rc::new(Cell::new(None));
    let console = CapturedConsole {
        inner: HeadlessConsole::new(),
        output: Rc::clone(&output),
        button_generation: None,
    };
    let mut process = Process::new(game, Box::new(console));
    let result = drive_process(&mut process, options, report);
    if result.is_err() && process.total_steps() == 0 {
        report.erb_load_error = process.game().program.load_error.clone();
        report.erh_load_error = process.game().program.header_load_error.clone();
    }
    report.steps = process.total_steps();
    report.pending_input = process.pending_input().cloned();
    report.warnings = process.game_mut().diag.drain();
    // `run` makes one process and exits right after; freeing millions of parsed lines one by
    // one only delays the exit, so leave the program to the OS (the console is still dropped
    // so it hands over the captured output).
    std::mem::forget(process.take_program());
    drop(process);
    let mut output = output.take().expect("process released its console");
    report.lines = output.take_all_lines();
    report.events = std::mem::take(&mut output.events);
    result
}

fn drive_process(
    process: &mut Process,
    options: &mut RunOptions,
    report: &mut RunReport,
) -> Result<(), Box<dyn std::error::Error>> {
    process.begin_title()?;
    loop {
        let remaining_steps = options.max_steps.saturating_sub(process.total_steps());
        match process.run(remaining_steps)? {
            RunOutcome::Quit => report.outcome = "Quit",
            RunOutcome::StepLimitReached { .. } => report.outcome = "StepLimitReached",
            RunOutcome::AwaitAsync(req) => {
                process.submit_async_llm_result(emuera_runtime::AsyncLlmResponse::offline(
                    req.request_id, "CLI legacy run mode does not support async LLM",
                ));
                continue;
            }
            RunOutcome::Await { .. } if options.auto_wait => continue,
            RunOutcome::Await { ms } => {
                report.outcome = "Await";
                report.await_ms = Some(ms);
            }
            RunOutcome::WaitInput(request) => {
                // --auto-wait: timed inputs (TINPUT / timed INPUTMOUSEKEY ...) expire immediately
                // like the GUI timer, without consuming a queued input. With --typed-ahead a
                // queued input answers them instead (typed before the timer ran out).
                if options.auto_wait
                    && request.timelimit >= 0
                    && !(options.typed_ahead && !options.inputs.is_empty())
                {
                    process.submit_input(InputResponse::Timeout)?;
                    continue;
                }
                if let Some(response) = next_response(request.input_type, &mut options.inputs, options.auto_wait)? {
                    process.submit_input(response)?;
                    continue;
                }
                report.outcome = "WaitInput";
            }
        }
        return Ok(());
    }
}

fn next_response(
    input_type: InputType,
    inputs: &mut VecDeque<String>,
    auto_wait: bool,
) -> Result<Option<InputResponse>, String> {
    let key = match input_type {
        InputType::EnterKey | InputType::Void => Some(InputResponse::Enter),
        InputType::AnyKey => Some(InputResponse::AnyKey),
        _ => None,
    };
    if let Some(key) = key {
        return Ok((auto_wait || inputs.pop_front().is_some()).then_some(key));
    }
    if input_type == InputType::PrimitiveMouseKey {
        // INPUTMOUSEKEY: `key:<キーコード>` でキー入力 (RESULT:0=3)、`click` で左クリック (RESULT:0=1)。
        let Some(value) = inputs.front() else { return Ok(None) };
        let value = value.trim();
        let (result0, result1) = if let Some(code) = value.strip_prefix("key:") {
            (3, code.trim().parse::<i64>().map_err(|_| format!("Expected key:<code> for INPUTMOUSEKEY, got {value:?}"))?)
        } else if value == "click" {
            (1, 1)
        } else {
            return Ok(None);
        };
        inputs.pop_front();
        let result2 = if result0 == 3 { result1 } else { 0 };
        return Ok(Some(InputResponse::MouseKey {
            result0, result1, result2, result3: 0, result4: 0, result5: 0, results: None,
        }));
    }
    let Some(value) = inputs.pop_front() else {
        return Ok(None);
    };
    let response = match input_type {
        // An empty line lets the runtime apply the request's default value (C# behavior).
        InputType::IntValue | InputType::IntButton if value.trim().is_empty() => InputResponse::Str(String::new()),
        InputType::IntValue | InputType::IntButton => InputResponse::Int(
            value.trim().parse().map_err(|_| format!("Expected an integer for {input_type:?}, got {value:?}"))?,
        ),
        InputType::StrValue | InputType::StrButton => InputResponse::Str(value),
        InputType::AnyValue => match value.trim().parse() {
            Ok(number) => InputResponse::Int(number),
            Err(_) => InputResponse::Str(value),
        },
        _ => unreachable!(),
    };
    Ok(Some(response))
}

// Process owns a trait object, so return the headless output when it releases the console.
struct CapturedConsole {
    inner: HeadlessConsole,
    output: Rc<Cell<Option<HeadlessConsole>>>,
    button_generation: Option<Rc<Cell<i64>>>,
}

impl Drop for CapturedConsole {
    fn drop(&mut self) {
        self.output.set(Some(std::mem::take(&mut self.inner)));
    }
}

macro_rules! forward_console {
    ($($name:ident($receiver:ident: $receiver_ty:ty $(, $arg:ident: $ty:ty)*) $(-> $ret:ty)?;)*) => {
        $(fn $name($receiver: $receiver_ty $(, $arg: $ty)*) $(-> $ret)? {
            $receiver.inner.$name($($arg),*)
        })*
    };
}

impl ConsoleQuery for CapturedConsole {
    forward_console! {
        set_anime_timer(self: &mut Self, ms: i32);
        get_key(self: &Self, vk: i64) -> i64;
        get_key_triggered(self: &Self, vk: i64) -> i64;
        line_count(self: &Self) -> i64;
        is_timeout(self: &Self) -> i64;
        is_skip(self: &Self) -> bool;
        window_title(self: &Self) -> Option<&str>;
        set_window_title(self: &mut Self, title: &str);
        draw_line_str(self: &Self) -> Option<&str>;
        get_st_bar(self: &Self, pattern: &str, config: &Config) -> String;
        color(self: &Self, config: &Config) -> i64;
        bg_color(self: &Self, config: &Config) -> i64;
        focus_color(self: &Self, config: &Config) -> i64;
        font(self: &Self, config: &Config) -> String;
        font_style(self: &Self) -> i64;
        current_align(self: &Self) -> &'static str;
        current_redraw(self: &Self) -> i64;
        line_is_empty(self: &Self) -> bool;
        html_get_printed_str(self: &Self, line_no: i64) -> Result<String, EmueraError>;
        html_pop_printing_str(self: &mut Self) -> Result<String, EmueraError>;
        current_file(self: &Self) -> &str;
        current_function(self: &Self) -> &str;
        current_line(self: &Self) -> i64;
        emit_print(self: &mut Self, text: &str);
        emit_print_plain(self: &mut Self, text: &str);
        emit_print_single_line(self: &mut Self, text: &str);
        emit_system_line(self: &mut Self, line: &str) -> bool;
        emit_print_html(self: &mut Self, html: &str, no_newline: bool) -> Result<(), EmueraError>;
        emit_print_img(self: &mut Self, name: &str);
        emit_print_shape(self: &mut Self, kind: &str, params: &[i32]);
        emit_print_temporary_line(self: &mut Self, text: &str);
        emit_new_line(self: &mut Self);
        emit_print_c(self: &mut Self, text: &str, right_align: bool, config: &Config);
        emit_draw_line(self: &mut Self, config: &Config);
        emit_draw_custom_line(self: &mut Self, pattern: &str, config: &Config) -> Result<(), EmueraError>;
        emit_print_button_c_int(self: &mut Self, text: &str, value: i64, right_align: bool, config: &Config);
        emit_print_button_c_str(self: &mut Self, text: &str, value: &str, right_align: bool, config: &Config);
        last_line_is_empty(self: &Self) -> bool;
        emit_set_draw_line_str(self: &mut Self, s: Option<String>);
        emit_print_button_int(self: &mut Self, text: &str, value: i64);
        emit_print_button_str(self: &mut Self, text: &str, value: &str);
        emit_clear_display(self: &mut Self);
        emit_clear_lines(self: &mut Self, count: usize);
        emit_clear_text_box(self: &mut Self);
        emit_debug_print(self: &mut Self, text: &str);
        emit_debug_new_line(self: &mut Self);
        emit_debug_clear(self: &mut Self);
        emit_set_color(self: &mut Self, color: i64);
        emit_reset_color(self: &mut Self);
        emit_set_bg_color(self: &mut Self, color: i64);
        emit_reset_bg_color(self: &mut Self);
        emit_set_focus_color(self: &mut Self, color: i64);
        emit_set_font(self: &mut Self, name: Option<&str>);
        emit_set_font_style(self: &mut Self, style: i64);
        emit_set_alignment(self: &mut Self, align: TextAlignment);
        emit_set_redraw(self: &mut Self, redraw: bool);
        emit_reset_style(self: &mut Self);
        emit_set_use_user_style(self: &mut Self, v: bool);
        emit_set_use_set_color_style(self: &mut Self, v: bool);
        emit_set_is_timeout(self: &mut Self, timeout: bool);
        emit_set_is_skip(self: &mut Self, skip: bool);
        emit_set_tooltip_color(self: &mut Self, fg: i64, bg: i64);
        emit_set_tooltip_delay(self: &mut Self, ms: i32);
        emit_set_tooltip_duration(self: &mut Self, ms: i32);
        emit_set_position(self: &mut Self, position: Option<PositionRef<'_>>, function: &str);
        emit_output_log(self: &Self, path: &Path, hide_info: bool, config: &Config) -> Result<bool, EmueraError>;
    }
}

impl RuntimeConsole for CapturedConsole {
    fn on_wait_input(&mut self, request: &InputRequest) {
        self.inner.on_wait_input(request);
        if let Some(generation) = &self.button_generation {
            generation.set(self.inner.virtual_console().last_button_generation());
        }
    }

    fn display_lines(&self) -> &[emuera_runtime::DisplayLine] { self.inner.display_lines() }
    fn plain_log_text(&self) -> String { self.inner.plain_log_text() }

    // トレイトのデフォルト実装 (常に false / 空) に落ちないよう、ボタン判定・入力状態系を内側へ委譲する。
    // 未委譲だと BINPUT が常に「選択可能なボタンが存在しません」になる。
    fn flush_pending_line(&mut self) { self.inner.flush_pending_line() }
    fn has_active_button(&self, int_only: bool) -> bool { self.inner.has_active_button(int_only) }
    fn matches_active_int_button(&self, val: i64) -> bool { self.inner.matches_active_int_button(val) }
    fn matches_active_str_button(&self, val: &str) -> bool { self.inner.matches_active_str_button(val) }
    fn last_button_generation(&self) -> i64 { self.inner.last_button_generation() }
    fn html_island(&self) -> &[emuera_runtime::DisplayLine] { self.inner.html_island() }
    fn bg_images(&self) -> &[emuera_runtime::BackgroundImageLayer] { self.inner.bg_images() }
    fn pending_display_line(&self) -> Option<emuera_runtime::DisplayLine> { self.inner.pending_display_line() }
    fn print_html_island_with_sprites(
        &mut self,
        html: &str,
        layer: i64,
        sprites: Option<&dyn emuera_runtime::SpriteLookup>,
    ) -> Result<(), EmueraError> {
        self.inner.print_html_island_with_sprites(html, layer, sprites)
    }
    fn set_hovered_button(&mut self, text: String) { self.inner.set_hovered_button(text) }
    fn set_text_box_from_host(&mut self, text: String) { self.inner.set_text_box_from_host(text) }
    fn current_text_box(&self) -> &str { self.inner.current_text_box() }
    fn flow_input_state(&self) -> emuera_runtime::FlowInputState { self.inner.flow_input_state() }
    fn set_mouse_pos(&mut self, x: i32, y: i32) { self.inner.set_mouse_pos(x, y) }
    fn set_client_size(&mut self, width: i32, height: i32) { self.inner.set_client_size(width, height) }
    fn set_active(&mut self, active: bool) { self.inner.set_active(active) }
    fn set_messkip(&mut self, skip: bool) { self.inner.set_messkip(skip) }
    fn set_key_state(&mut self, vk: i32, down: bool) { self.inner.set_key_state(vk, down) }
    fn debug_console_log(&self) -> String { self.inner.debug_console_log() }

    forward_console! {
        print_html_with_sprites(self: &mut Self, html: &str, no_newline: bool, sprites: Option<&dyn emuera_runtime::SpriteLookup>) -> Result<(), EmueraError>;
        print_img_with_sprites(self: &mut Self, name: &str, sprites: Option<&dyn emuera_runtime::SpriteLookup>);
        emit_cbg_changed(self: &mut Self, snapshot: emuera_runtime::CbgViewSnapshot);
        emit_set_anime_timer(self: &mut Self, ms: i32);
        as_query_mut(self: &mut Self) -> &mut dyn ConsoleQuery;
        print(self: &mut Self, text: &str);
        print_plain(self: &mut Self, text: &str);
        print_single_line(self: &mut Self, text: &str);
        print_html(self: &mut Self, html: &str, no_newline: bool) -> Result<(), EmueraError>;
        print_img(self: &mut Self, name: &str);
        print_shape(self: &mut Self, kind: &str, params: &[i32]);
        print_temporary_line(self: &mut Self, text: &str);
        new_line(self: &mut Self);
        print_c(self: &mut Self, text: &str, right_align: bool, config: &Config);
        draw_line(self: &mut Self, config: &Config);
        draw_custom_line(self: &mut Self, pattern: &str, config: &Config) -> Result<(), EmueraError>;
        set_draw_line_str(self: &mut Self, s: Option<String>);
        print_button(self: &mut Self, text: &str, value: ButtonValue);
        clear_display(self: &mut Self);
        clear_lines(self: &mut Self, count: usize);
        clear_text_box(self: &mut Self);
        debug_print(self: &mut Self, text: &str);
        debug_new_line(self: &mut Self);
        debug_clear(self: &mut Self);
        style(self: &Self) -> &ConsoleStyleState;
        style_mut(self: &mut Self) -> &mut ConsoleStyleState;
        reset_style(self: &mut Self);
        set_use_user_style(self: &mut Self, v: bool);
        set_use_set_color_style(self: &mut Self, v: bool);
        set_is_timeout(self: &mut Self, timeout: bool);
        set_is_skip(self: &mut Self, skip: bool);
        set_tooltip_color(self: &mut Self, fg: i64, bg: i64);
        set_tooltip_delay(self: &mut Self, ms: i32);
        set_tooltip_duration(self: &mut Self, ms: i32);
        set_position(self: &mut Self, position: Option<PositionRef<'_>>, function: &str);
        output_log(self: &Self, path: &Path, hide_info: bool, config: &Config) -> Result<bool, EmueraError>;
        last_line_is_temporary(self: &Self) -> bool;
        configure(self: &mut Self, config: &Config, replace: &ReplaceConfig);
        print_button_c(self: &mut Self, text: &str, value: ButtonValue, right_align: bool, config: &Config);
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<RunOptions>, String> {
        RunOptions::parse(&args.iter().map(|arg| (*arg).into()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_options_in_order() {
        let options = parse(&[
            "game", "--input", "-7", "--inputs", "a,b\r\nc", "--input", "",
            "--auto-wait", "--save-dir", "saves", "--max-steps", "42",
            "--seed", "18446744073709551615", "--debug", "--all", "--json",
        ]).unwrap().unwrap();
        assert_eq!(options.game_dir, Path::new("game"));
        assert_eq!(options.inputs, ["-7", "a", "b", "c", ""]);
        assert_eq!(options.save_dir.as_deref(), Some(Path::new("saves")));
        assert_eq!(options.max_steps, 42);
        assert_eq!(options.seed, u64::MAX);
        assert!(options.auto_wait && options.debug && options.reduce_all && options.json);
    }

    #[test]
    fn validates_arguments() {
        assert!(parse(&["--help"]).unwrap().is_none());
        for args in [
            &[][..], &["game", "--input"], &["game", "--seed", "-1"],
            &["game", "--max-steps", "no"], &["game", "--unknown"], &["game", "extra"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        assert_eq!(parse(&["game"]).unwrap().unwrap().max_steps, 1_000_000);
    }

    #[test]
    fn converts_queued_inputs_and_preserves_values_across_auto_waits() {
        let mut inputs = VecDeque::new();
        append_inputs(&mut inputs, " 12 ,hello,,");
        assert_eq!(next_response(InputType::AnyKey, &mut inputs, true), Ok(Some(InputResponse::AnyKey)));
        assert_eq!(next_response(InputType::IntButton, &mut inputs, true), Ok(Some(InputResponse::Int(12))));
        assert_eq!(next_response(InputType::AnyValue, &mut inputs, true), Ok(Some(InputResponse::Str("hello".into()))));
        assert_eq!(next_response(InputType::EnterKey, &mut inputs, false), Ok(Some(InputResponse::Enter)));
        assert_eq!(next_response(InputType::StrValue, &mut inputs, true), Ok(Some(InputResponse::Str(String::new()))));
        assert_eq!(next_response(InputType::Void, &mut inputs, false), Ok(None));
        let mut inputs = VecDeque::from(["word".to_string()]);
        assert_eq!(next_response(InputType::StrButton, &mut inputs, false), Ok(Some(InputResponse::Str("word".into()))));
        inputs.push_back("bad".into());
        assert!(next_response(InputType::IntValue, &mut inputs, false).is_err());
    }
}
