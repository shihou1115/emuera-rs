//! `Process`: owns the game data, console and interpreter position. No global state.
//!
//! Script execution follows `Process.ScriptProc.cs` / `Instraction.Child.cs` / `Process.State.cs`.
//! Convention: [`ProcessState::current_line`] is the line that will execute *next*. The original
//! keeps the line that executed last and calls `ShiftNextLine` before running it; therefore an
//! original `state.JumpTo(x)` followed by the implicit shift is expressed here as
//! "continue after `x`" ([`continue_after`]).

use emuera_content::{CbgState, ContentStore};
use emuera_console::CbgViewSnapshot;
use crate::console::{ExecConsole, InputRequest, InputResponse, InputType, RuntimeConsole};
use crate::llm::{AsyncLlmKind, AsyncLlmRequest, AsyncLlmResponse, AsyncLlmStatus, LlmMemoryStore, LlmRuntimeState};
use crate::console::{LlmConsoleQuery, LlmQueries};
use crate::hot_reload::SourceFingerprint;
use crate::save_load::{self, EraDataState};
use crate::state::{
    BeginType, CallFrame, LoopRuntimeState, PendingScriptInput, PrivateSlot, ProcessState,
    ResolvedRefTarget, SystemStateCode,
};
use crate::{exec_ops, system_proc};
use emuera_core::{
    Config, DiagnosticSink, EmueraError, PositionRef, RenameMap, ReplaceConfig, Sfmt19937,
};
use emuera_data::{
    ConstantData, GameBase, UserDefCharaArray, UserDefScope, UserDefinedVarDef, UserDefinedVarStorage,
    VariableCode, VariableData,
};
use emuera_script::VarLengths;
use emuera_script::var_eval::{get_var_int, get_var_value, plus_var_int, set_var_int, set_var_str};
use emuera_script::{
    CallArgValue, ConvertedCallArgs, EvalContext, EvalEnv, EvalEnvRef, Expr, ErbLoader,
    ErbLoadOptions, FunctionCode, FunctionLabel, GraphicsCall, HeaderFileLoader,
    IdentifierDictionary, InstructionArg, InstructionNode, LabelId, LineId, LineKind, ParseContext,
    Program, RefSource, ResolvedVariable, UserCallArg, UserCallExpr, UserMethodInvoker, Value,
    ValueType, VarTarget, VariableRef, VarsRef, build_instruction_arg, convert_call_args,
    eval_case_match, eval_expr, eval_int, eval_str, eval_str_form, parse_expression_str,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};


mod driver;
mod eval_env;
mod invoker;
mod graphics;
mod helpers;
mod exec;
mod control;
mod calls;
mod data_ref;
mod input;
mod refs;

use self::graphics::*;
use self::helpers::*;
use self::exec::*;
use self::control::*;
use self::calls::*;
use self::data_ref::*;
use self::input::*;
pub(crate) use self::input::store_mouse_input;
use self::refs::*;

/// All loaded, mutable game data (`GlobalStatic` replacement).
pub struct RuntimeGame {
    pub contents: ContentStore,
    pub config: Config,
    pub setting: emuera_core::SettingJson,
    pub replace: ReplaceConfig,
    pub constant: ConstantData,
    pub var_data: VariableData,
    pub idents: IdentifierDictionary,
    pub program: Program,
    pub diag: DiagnosticSink,
    pub rng: Sfmt19937,
    pub game_dir: PathBuf,
    pub save_dir: Option<PathBuf>,
    pub debug_mode: bool,
}

impl RuntimeGame {
    pub fn load_from_dir(
        game_dir: &Path, save_dir: Option<PathBuf>, debug_mode: bool, analysis_mode: bool,
    ) -> Result<Self, EmueraError> {
        Self::load_with_options(game_dir, save_dir, debug_mode, analysis_mode, false, &mut Vec::new())
    }

    pub fn load_with_options(
        exe_dir: &Path, save_dir: Option<PathBuf>, debug_mode: bool, analysis_mode: bool,
        force_reduce_all: bool, warnings: &mut Vec<emuera_core::Warning>,
    ) -> Result<Self, EmueraError> {
        let resolved_dir = emuera_core::resolve_game_dir(exe_dir);
        let data_layout = resolved_dir.as_path() != exe_dir;
        let exe_dir = resolved_dir.as_path();
        let csv_dir = emuera_core::ci_join(exe_dir, "csv");
        let erb_dir = emuera_core::ci_join(exe_dir, "erb");
        if !csv_dir.is_dir() {
            return Err(EmueraError::exe(format!("csv folder not found: {}", csv_dir.display())));
        }
        if !erb_dir.is_dir() {
            return Err(EmueraError::exe(format!("erb folder not found: {}", erb_dir.display())));
        }

        let mut diag = DiagnosticSink::new(1, analysis_mode);
        let config_dir = save_dir
            .as_deref()
            .filter(|sdir| *sdir != exe_dir && sdir.join("emuera.config").is_file())
            .unwrap_or(exe_dir);
        let mut config = Config::load_from_dir(config_dir, &csv_dir, analysis_mode, &mut diag)?;
        diag.min_level = config.display_warning_level;

        let mut replace = ReplaceConfig::default();
        if config.use_replace_file && !analysis_mode {
            replace.load_from_file(&emuera_core::ci_join(&csv_dir, "_Replace.csv"), config.use_language, &mut diag)?;
        }

        let rename = if config.use_rename_file {
            RenameMap::load_from_file(&emuera_core::ci_join(&csv_dir, "_Rename.csv"), config.use_language)?
        } else {
            RenameMap::default()
        };

        if debug_mode {
            diag.min_level = emuera_core::WarningLevel::Info.as_i32();
        }
        let setting = emuera_core::SettingJson::load_from_dir(exe_dir, &mut diag);
        config.emuera_net_vvii = setting.emuera_net_vvii || data_layout;
        config.use_scoped_variable_instruction = setting.use_scoped_variable_instruction;
        let mut contents = ContentStore::default();
        contents.load_contents(exe_dir, &config, &mut diag)?;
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

        if erh_result.had_error {
            // C# Process.Initialize stops right after a failed ERH load: no ERD/ERB is read and
            // the console shows the load label, the warnings and the stop message.
            let header_load_error = diag.warnings().iter()
                .find(|w| w.level == emuera_core::WarningLevel::Error)
                .map(|w| emuera_script::ErbLoadError {
                    file: w.position.as_ref().map(|p| p.filename.to_string()).unwrap_or_default(),
                    line_no: w.position.as_ref().map_or(0, |p| i64::from(p.line_no)),
                    message: w.message.clone(),
                })
                .unwrap_or_else(|| emuera_script::ErbLoadError {
                    file: String::new(), line_no: 0, message: String::new(),
                });
            let program = Program { header_load_error: Some(header_load_error), ..Default::default() };
            return Ok(Self {
                config, setting, replace, constant, var_data, idents, program, diag, contents,
                rng: Sfmt19937::from_seed(1), game_dir: exe_dir.to_owned(), save_dir, debug_mode,
            });
        }
        if let Err(error) = HeaderFileLoader::load_erd_files(
                &csv_dir, &erb_dir, &config, &var_data, &mut constant, &mut diag,
            )
        {
            warnings.extend(diag.drain());
            return Err(error);
        }

        let program = ErbLoader::load_erb_dir(
            &erb_dir, &config, &replace, &rename, &constant, &mut var_data, &mut idents,
            &mut diag, ErbLoadOptions { debug_mode, analysis_mode, force_reduce_all, keep_bodies_unpacked: false },
        );
        // C# Process.Initialize ignores `noError` from LoadErbFiles and still begins TITLE: lines
        // with load errors are marked `is_error` and only fail when executed. Only a failed load or
        // a broken ERH header stops start-up; other diagnostics stay in `diag` for the host to show.
        if program.is_err() {
            warnings.extend(diag.drain());
            program?;
            return Err(EmueraError::exe("script loading reported errors"));
        }
        let (program, _) = program?;
        Ok(Self {
            config, setting, replace, constant, var_data, idents, program, diag, contents,
            rng: Sfmt19937::from_seed(1), game_dir: exe_dir.to_owned(), save_dir, debug_mode,
        })
    }

    /// Hashes every source file this game was loaded from. `load_warnings` are the load's
    /// diagnostics, the baseline a differential reload compares new errors against.
    pub fn source_fingerprint(
        &self, load_warnings: Vec<emuera_core::Warning>,
    ) -> Result<SourceFingerprint, EmueraError> {
        SourceFingerprint::capture(self, load_warnings)
    }

    /// Replaces the program and identifier dictionary wholesale (differential hot reload) and
    /// returns the old program. The caller has checked that every `LabelId` stays valid.
    pub(crate) fn swap_program(&mut self, mut program: Program, idents: IdentifierDictionary) -> Program {
        program.generation = self.program.generation();
        program.bump_generation();
        self.idents = idents;
        std::mem::replace(&mut self.program, program)
    }
}

/// Why [`Process::run`] returned control to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    /// The script needs input; answer with [`Process::submit_input`].
    WaitInput(InputRequest),
    /// `WAIT`-style delay in milliseconds (`REDRAW`/`AWAIT`).
    Await { ms: i64 },
    AwaitAsync(AsyncLlmRequest),
    Quit,
    StepLimitReached { steps: u64 },
}

/// Result of a single [`Process::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepResult {
    Continue,
    WaitInput(InputRequest),
    Await { ms: i64 },
    AwaitAsync(AsyncLlmRequest),
    Quit,
}

/// `Process.GetValue`: maximum nesting of `#FUNCTION` calls.
const MAX_METHOD_STACK: usize = 100;

pub struct Process {
    pub cbg: CbgState,
    anime_start: std::time::Instant,
    cbg_events: Vec<CbgViewSnapshot>,
    pub(crate) game: RuntimeGame,
    pub(crate) console: Box<dyn RuntimeConsole>,
    pub(crate) state: ProcessState,
    pub(crate) pending: Option<InputRequest>,
    pub(crate) last_response: Option<InputResponse>,
    pub(crate) next_request_id: u64,
    pub(crate) total_steps: u64,
    pub(crate) quit: bool,
    pub(crate) llm_state: LlmRuntimeState,
}

/// Shared execution environment borrowed either from [`Process`] or re-entrantly from
/// [`RuntimeMethodInvoker`] during `#FUNCTION` / `#FUNCTIONS` evaluation.
pub(crate) struct ExecEnv<'a> {
    pub config: &'a Config,
    pub replace: &'a ReplaceConfig,
    pub constant: &'a ConstantData,
    pub vars: &'a mut VariableData,
    pub rng: &'a mut Sfmt19937,
    pub idents: &'a IdentifierDictionary,
    pub program: &'a Program,
    pub diag: &'a mut DiagnosticSink,
    pub console: ExecConsole<'a>,
    pub contents: &'a mut ContentStore,
    pub cbg: &'a mut CbgState,
    pub cbg_events: &'a mut Vec<CbgViewSnapshot>,
    /// アニメーション時刻の起点 (`now_ms()` で経過ミリ秒)。
    pub anime_start: std::time::Instant,
    pub state: &'a mut ProcessState,
    pub game_dir: &'a Path,
    pub save_dir: Option<&'a Path>,
    pub debug_mode: bool,
    pub next_request_id: &'a mut u64,
    pub llm: &'a mut LlmRuntimeState,
    pub in_method: bool,
}


/// Re-entrant [`UserMethodInvoker`] backing `#FUNCTION`/`#FUNCTIONS`, `#DIM`, `CHKDATA`, etc.
pub(crate) struct RuntimeMethodInvoker<'a> {
    contents: &'a mut ContentStore,
    cbg: &'a mut CbgState,
    cbg_events: &'a mut Vec<CbgViewSnapshot>,
    anime_start: std::time::Instant,
    game_dir: &'a Path,
    pub program: &'a Program,
    pub state: &'a mut ProcessState,
    pub save_dir: Option<&'a Path>,
    pub debug_mode: bool,
    pub next_request_id: &'a mut u64,
    pub llm: &'a mut LlmRuntimeState,
    llm_queries: Option<&'a RefCell<LlmQueries>>,
}


#[cfg(test)]
mod phase7_tests {
    use super::*;
    use crate::{DisplayPart, FrontendEvent, HeadlessConsole};

    fn game() -> RuntimeGame {
        let config = Config::default();
        let constant = ConstantData::default();
        let replace = ReplaceConfig::default();
        RuntimeGame {
            setting: emuera_core::SettingJson::default(),
            contents: ContentStore::default(),
            var_data: VariableData::new(GameBase::default(), &constant, &replace),
            idents: IdentifierDictionary::new(&config, &constant),
            config, replace, constant,
            program: Program::default(),
            diag: DiagnosticSink::new(0, false),
            rng: Sfmt19937::from_seed(1),
            game_dir: PathBuf::from("."),
            save_dir: None,
            debug_mode: false,
        }
    }

    fn eval(process: &mut Process, src: &str) -> Result<i64, EmueraError> {
        process.with_eval_ctx(|ctx| {
            let mut parse = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: None,
                position: None,
            };
            let expr = parse_expression_str(src, &mut parse)?;
            eval_int(&expr, ctx)
        })
    }

    #[test]
    fn phase3_table_commands_preserve_auxiliary_results() {
        let mut process = Process::new(game(), Box::new(HeadlessConsole::new()));
        let execute = |process: &mut Process, code, text| {
            let arg = process.with_eval_ctx(|ctx| emuera_script::build_instruction_arg(code, text, ctx, false))?;
            exec_ops::exec_non_flow_instruction(&mut process.exec_env(), code, &arg)?;
            Ok::<_, EmueraError>(())
        };
        let options = FunctionCode::DT_COLUMN_OPTIONS;
        let method = FunctionCode::Method;
        execute(&mut process, options, r#""missing","n",DEFAULT,4"#).unwrap();
        assert_eq!(eval(&mut process, "RESULT:0").unwrap(), 0);
        execute(&mut process, method, r#"DT_CREATE "t""#).unwrap();
        execute(&mut process, method, r#"DT_COLUMN_ADD "t","n","int16",0"#).unwrap();
        assert!(execute(&mut process, options, r#""t","id",DEFAULT,5"#).unwrap_err()
            .to_string().contains("DTCanNotEditIdColumn"));
        assert!(execute(&mut process, options, r#""t","n",DEFAULT,"bad""#).is_err());
        execute(&mut process, options, r#""t","n",DEFAULT,42"#).unwrap();
        execute(&mut process, method, r#"DT_ROW_ADD "t""#).unwrap();
        let row = eval(&mut process, "RESULT:0").unwrap();
        execute(&mut process, method, r#"DT_SELECT "t","n = 42""#).unwrap();
        assert_eq!(eval(&mut process, "RESULT:0").unwrap(), 1);
        assert_eq!(eval(&mut process, "RESULT:1").unwrap(), row);
        execute(&mut process, method, r#"DT_TOXML "t""#).unwrap();
        assert_eq!(eval(&mut process, r#"DT_FROMXML("copy",RESULTS:1,RESULTS:0)"#).unwrap(), 1);
        assert_eq!(eval(&mut process, r#"DT_CELL_GET("copy",0,"n")"#).unwrap(), 42);
    }

    #[test]
    fn debug_commands_preserve_suspended_execution_and_route_output() {
        let mut game = game();
        let id = LabelId(0);
        let mut label = FunctionLabel::new(
            id,
            "TEST",
            "TEST",
            emuera_core::ScriptPosition::new("test.erb", 1),
            0,
            false,
            false,
        );
        label.set_body(
            Box::new([emuera_script::LogicalLine {
                line_no: 2,
                kind: LineKind::Instruction(InstructionNode::new(FunctionCode::WAIT)),
            }]),
            Box::from(""),
        );
        label.private_vars_mut().insert("WATCH_VALUE".into(), UserDefinedVarDef {
            name: "WATCH_VALUE".into(),
            is_str: false,
            is_savedata: false,
            is_global: false,
            is_const: false,
            is_ref: false,
            chara_data: false,
            scope: UserDefScope::PrivateDynamic,
            lengths: vec![1],
            default_int: vec![17],
            default_str: Vec::new(),
        });
        let mut frame = CallFrame::new_call("TEST", id, "TEST", None);
        reset_frame_for_label(&mut frame, &label);
        game.program.labels.push(label);
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        assert!(process.debug_trace_text().contains("ファイル名:なし"));
        process.state.push_frame(frame);
        process.state.set_current_line(Some(LineId { label: id, index: 0 }));
        process.pending = Some(InputRequest::new(12, InputType::EnterKey));
        let state = process.state.clone();
        let pending = process.pending.clone();

        assert_eq!(process.run_debug_command("RESULT = 12", false).unwrap(), None);
        assert_eq!(process.eval_debug_expr("RESULT + 3").unwrap(), "15");
        assert_eq!(process.eval_debug_expr("WATCH_VALUE + 1").unwrap(), "18");
        assert_eq!(process.run_debug_command("RESULT + 3", true).unwrap(), Some("15".into()));
        assert_eq!(process.run_debug_command(r#""文字列""#, false).unwrap(), Some("文字列".into()));
        process.run_debug_command("DEBUGPRINT tail", true).unwrap();
        assert_eq!(process.console.debug_console_log(), "15\ntail");
        assert_eq!(process.console.plain_log_text(), "RESULT = 12\n文字列");

        for command in ["RETURN 0", "WAIT", "PRINTW x", "PUTFORM x", "UPCHECK", "CUPCHECK", "SAVEDATA", "PRINTVL 1 / 0"] {
            assert!(process.run_debug_command(command, true).is_err(), "{command}");
        }
        assert_eq!(process.state, state);
        assert_eq!(process.pending, pending);
        assert_eq!(process.debug_trace_text(), "*実行中の行\nファイル名:test.erb\n行番号:2 関数名:TEST\n\n*スタックトレース\nCALL :@TEST:test.erb:1行目\n");
    }

    #[test]
    fn live_config_preserves_locked_fields_and_configures_console() {
        let mut game = game();
        game.config.window_x = 811;
        game.config.fixed_items.insert(emuera_core::ConfigCode::WindowX);
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        let new_config = Config { window_x: 901, window_y: 701, ..Config::default() };
        process.apply_config_live(new_config);
        assert_eq!(process.game.config.window_x, 811);
        assert_eq!(process.game.config.window_y, 701);
        assert!(process.game.config.fixed_items.contains(&emuera_core::ConfigCode::WindowX));
    }

    #[test]
    fn host_console_queries_report_position_focus_and_key_edges() {
        let mut console = HeadlessConsole::new();
        let host: &mut dyn RuntimeConsole = &mut console;
        let config = Config::default();
        assert_eq!(host.as_query_mut().client_width(&config), i64::from(config.window_x));
        host.set_mouse_pos(34, -25);
        host.set_client_size(640, 0);
        host.set_messkip(true);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key(65), 0);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 0);
        host.set_active(true);
        let query = host.as_query_mut();
        assert!(query.is_active() && query.messkip());
        assert_eq!((query.mouse_x(), query.mouse_y()), (34, -25));
        assert_eq!((query.client_width(&config), query.client_height(&config)), (640, 0));
        assert_eq!(query.get_key_triggered(65), 1);
        assert_eq!(query.get_key_triggered(65), 0);
        assert_eq!(query.get_key(65), 1);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 0);
        host.set_key_state(65, false);
        assert_eq!(host.as_query_mut().get_key(65), 0);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key(65), 1);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 0);
        host.set_key_state(65, false);
        host.set_key_state(65, true);
        assert_eq!(host.as_query_mut().get_key_triggered(65), 1);
        for invalid in [-1, 256, i64::MAX] {
            assert_eq!(host.as_query_mut().get_key(invalid), 0);
            assert_eq!(host.as_query_mut().get_key_triggered(invalid), 0);
        }
    }

    #[test]
    fn mouse_trigger_catches_a_short_click_once_without_holding_the_button() {
        let mut console = HeadlessConsole::new();
        let host: &mut dyn RuntimeConsole = &mut console;
        host.set_active(true);
        for vk in [1, 2, 4, 5, 6, 65] {
            assert_eq!(host.as_query_mut().get_key_triggered(vk), 0);
            host.set_key_state(vk as i32, true);
            host.set_key_state(vk as i32, false);
            assert_eq!(host.as_query_mut().get_key_triggered(vk), i64::from(vk != 65));
            assert_eq!(host.as_query_mut().get_key_triggered(vk), 0);
            assert_eq!(host.as_query_mut().get_key(vk), 0);
        }
        host.set_key_state(1, true);
        host.set_key_state(1, false);
        host.set_active(false);
        host.set_active(true);
        assert_eq!(host.as_query_mut().get_key_triggered(1), 0);
    }

    #[test]
    fn script_methods_read_host_state() {
        let mut process = Process::new(game(), Box::new(HeadlessConsole::new()));
        process.console.set_mouse_pos(31, -17);
        process.console.set_key_state(65, true);
        assert_eq!(eval(&mut process, "GETKEY(65)").unwrap(), 0);
        assert_eq!(eval(&mut process, "ISACTIVE()").unwrap(), 0);
        process.console.set_active(true);
        assert_eq!(eval(&mut process, "GETKEYTRIGGERED(65)").unwrap(), 1);
        assert_eq!(eval(&mut process, "GETKEYTRIGGERED(65)").unwrap(), 0);
        assert_eq!(eval(&mut process, "GETKEY(65)").unwrap(), 1);
        assert_eq!(eval(&mut process, "MOUSEX()").unwrap(), 31);
        assert_eq!(eval(&mut process, "MOUSEY()").unwrap(), -17);
        assert_eq!(eval(&mut process, "ISACTIVE()").unwrap(), 1);
    }

    #[test]
    fn winapi_blocks_graphics_and_allows_sprite_queries_and_cbg_clear() {
        let mut game = game();
        game.config.text_drawing_mode = emuera_core::TextDrawingMode::WinApi;
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        assert_eq!(eval(&mut process, "SPRITECREATED(\"missing\")").unwrap(), 0);
        assert_eq!(eval(&mut process, "CBGCLEAR()").unwrap(), 1);
        assert!(eval(&mut process, "GCREATED(0)").unwrap_err().to_string().contains("WINAPI"));
    }

    #[test]
    fn title_discards_dynamic_graphics_and_detaches_cbg_graphics() {
        let mut process = Process::new(game(), Box::new(HeadlessConsole::new()));
        assert_eq!(eval(&mut process, "GCREATE(1, 4, 2)").unwrap(), 1);
        assert_eq!(eval(&mut process, "SPRITECREATE(\"image\", 1)").unwrap(), 1);
        assert_eq!(eval(&mut process, "CBGSETG(1, 0, 0, 10)").unwrap(), 1);
        assert_eq!(process.cbg().entries().len(), 2);
        process.goto_title();
        // M3 parity: CBG entries stay across GotoTitle while graphics slots become detached/uncreated.
        assert_eq!(process.cbg().entries().len(), 2);
        assert_eq!(eval(&mut process, "GCREATED(1)").unwrap(), 0);
        assert_eq!(eval(&mut process, "SPRITECREATED(\"image\")").unwrap(), 0);
    }

    #[test]
    fn headless_console_resolves_images_and_publishes_events() {
        let mut game = game();
        let graphics = game.contents.graphics_mut(1);
        graphics.g_create(4, 2).unwrap();
        let sprite = emuera_content::SpriteG::new(graphics, emuera_content::Rect::new(0, 0, 4, 2));
        game.contents.insert_sprite("test", emuera_content::Sprite::SpriteG(sprite));
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        let mut console = HeadlessConsole::new();
        {
            let mut env = process.exec_env();
            env.console = ExecConsole::Runtime(&mut console);
            exec_ops::exec_non_flow_instruction(
                &mut env, FunctionCode::PRINT_IMG, &InstructionArg::RawStr("test".into()),
            ).unwrap();
            env.console.emit_new_line();
            exec_ops::exec_non_flow_instruction(
                &mut env, FunctionCode::HTML_PRINT, &InstructionArg::HtmlPrint(Box::new(emuera_script::HtmlPrintArg {
                    html: Expr::Str("<img src='test'>".into()),
                    no_newline: None,
                })),
            ).unwrap();
        }
        console.emit_cbg_changed(CbgViewSnapshot::default());
        console.emit_set_anime_timer(40);
        assert_eq!(console.display_lines().len(), 2);
        for line in console.display_lines() {
            let DisplayPart::Image(image) = &line.buttons[0].parts[0] else { panic!("expected image") };
            assert!(!image.missing);
            assert_eq!(image.width, image.dest_h * 2);
        }
        assert!(console.frontend_events().ends_with(&[
            FrontendEvent::UpdateCbg(CbgViewSnapshot::default()),
            FrontendEvent::SetAnimeTimer(40),
        ]));
    }
}
