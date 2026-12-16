use crate::error::{DiagnosticSink, EmueraError, ScriptPosition, WarningLevel};
use crate::stream::split_era_lines;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use super::aux_configs::*;
use super::codes::*;
use super::io::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub ignore_case: bool,
    pub use_rename_file: bool,
    pub use_replace_file: bool,
    pub use_mouse: bool,
    pub use_menu: bool,
    pub use_debug_command: bool,
    pub allow_multiple_instances: bool,
    pub auto_save: bool,
    pub use_key_macro: bool,
    pub sizable_window: bool,
    pub text_drawing_mode: TextDrawingMode,
    pub window_x: i32,
    pub window_y: i32,
    pub window_pos_x: i32,
    pub window_pos_y: i32,
    pub set_window_pos: bool,
    pub window_maximized: bool,
    pub max_log: i32,
    pub print_c_per_line: i32,
    pub print_c_length: i32,
    pub font_name: String,
    pub font_size: i32,
    pub line_height: i32,
    pub fore_color: RgbColor,
    pub back_color: RgbColor,
    pub focus_color: RgbColor,
    pub log_color: RgbColor,
    pub fps: i32,
    pub skip_frame: i32,
    pub scroll_height: i32,
    pub infinite_loop_alert_time: i32,
    pub display_warning_level: i32,
    pub display_report: bool,
    pub reduce_argument_on_load: ReduceArgumentOnLoadFlag,
    pub ignore_uncalled_function: bool,
    pub function_not_found_warning: DisplayWarningFlag,
    pub function_not_called_warning: DisplayWarningFlag,
    pub change_master_name_if_debug: bool,
    pub button_wrap: bool,
    pub search_subdirectory: bool,
    pub sort_with_filename: bool,
    pub last_key: i64,
    pub save_data_nos: i32,
    pub warn_back_compatibility: bool,
    pub allow_function_overloading: bool,
    pub warn_function_overloading: bool,
    pub text_editor: String,
    pub editor_type: TextEditorType,
    pub editor_argument: String,
    pub forbid_update_check: bool,
    pub use_erd: bool,
    pub varsize_dim_config: bool,
    pub check_duplicate_identifier: bool,
    pub replace_continuation_br: String,
    pub valid_extension: String,
    pub zip_save_data: bool,
    pub warn_normal_function_overloading: bool,
    pub compati_error_line: bool,
    pub compati_callname: bool,
    pub use_save_folder: bool,
    pub compati_rand: bool,
    pub compati_function_noignore_case: bool,
    pub system_allow_full_space: bool,
    pub system_save_in_utf8: bool,
    pub compati_linefeed_as_1739: bool,
    pub use_language: UseLanguage,
    pub allow_long_input_by_mouse: bool,
    pub compati_call_event: bool,
    pub compati_sp_chara: bool,
    pub system_save_in_binary: bool,
    pub compati_func_arg_optional: bool,
    pub compati_func_arg_auto_convert: bool,
    pub system_ignore_triple_symbol: bool,
    pub times_not_rigorous_calculation: bool,
    pub system_no_target: bool,
    pub system_ignore_string_set: bool,

    // Derived runtime flags (replacing static properties on Config)
    pub ic_function: bool,
    pub ic_variable: bool,
    pub drawing_param_shape_position_shift: i32,
    pub drawable_width: i32,
    /// VVII 版 Emuera.NET 向けのゲーム (setting.json の独自キーまたは Data/ 配置)。
    /// HTML_PRINT をその実装 (AngleSharp ベース) の挙動に合わせる。
    #[serde(default)]
    pub emuera_net_vvii: bool,
    /// setting.json の UseScopedVariableInstruction: Emuera.NET の VARI / VARS 命令を使う (既定 false)。
    /// 無効のときは VARI / VARS は普通の名前 (変数名・代入文) として扱う。
    #[serde(default)]
    pub use_scoped_variable_instruction: bool,

    // Fixed item set from _fixed.config
    pub fixed_items: HashSet<ConfigCode>,
}

impl Default for Config {
    fn default() -> Self {
        let mut cfg = Self {
            ignore_case: true,
            use_rename_file: false,
            use_replace_file: true,
            use_mouse: true,
            use_menu: true,
            use_debug_command: false,
            allow_multiple_instances: true,
            auto_save: true,
            use_key_macro: true,
            sizable_window: true,
            text_drawing_mode: TextDrawingMode::TextRenderer,
            window_x: 760,
            window_y: 480,
            window_pos_x: 0,
            window_pos_y: 0,
            set_window_pos: false,
            window_maximized: false,
            max_log: 5000,
            print_c_per_line: 3,
            print_c_length: 25,
            font_name: "ＭＳ ゴシック".to_string(),
            font_size: 18,
            line_height: 19,
            fore_color: RgbColor::new(192, 192, 192),
            back_color: RgbColor::new(0, 0, 0),
            focus_color: RgbColor::new(255, 255, 0),
            log_color: RgbColor::new(192, 192, 192),
            fps: 5,
            skip_frame: 3,
            scroll_height: 1,
            infinite_loop_alert_time: 5000,
            display_warning_level: 1,
            display_report: false,
            reduce_argument_on_load: ReduceArgumentOnLoadFlag::No,
            ignore_uncalled_function: true,
            function_not_found_warning: DisplayWarningFlag::Ignore,
            function_not_called_warning: DisplayWarningFlag::Ignore,
            change_master_name_if_debug: true,
            button_wrap: false,
            search_subdirectory: false,
            sort_with_filename: false,
            last_key: 0,
            save_data_nos: 20,
            warn_back_compatibility: true,
            allow_function_overloading: true,
            warn_function_overloading: true,
            text_editor: "notepad".to_string(),
            editor_type: TextEditorType::UserSetting,
            editor_argument: String::new(),
            forbid_update_check: false,
            use_erd: true,
            varsize_dim_config: false,
            check_duplicate_identifier: false,
            replace_continuation_br: " ".to_string(),
            valid_extension: "txt".to_string(),
            zip_save_data: false,
            warn_normal_function_overloading: false,
            compati_error_line: false,
            compati_callname: false,
            use_save_folder: false,
            compati_rand: false,
            compati_function_noignore_case: false,
            system_allow_full_space: true,
            system_save_in_utf8: false,
            compati_linefeed_as_1739: false,
            use_language: UseLanguage::Japanese,
            allow_long_input_by_mouse: false,
            compati_call_event: false,
            compati_sp_chara: false,
            system_save_in_binary: false,
            compati_func_arg_optional: false,
            compati_func_arg_auto_convert: false,
            system_ignore_triple_symbol: false,
            times_not_rigorous_calculation: false,
            system_no_target: false,
            system_ignore_string_set: false,
            ic_function: true,
            ic_variable: true,
            drawing_param_shape_position_shift: 3,
            drawable_width: 757,
            emuera_net_vvii: false,
            use_scoped_variable_instruction: false,
            fixed_items: HashSet::new(),
        };
        cfg.recompute_derived(false, None);
        cfg
    }
}

impl Config {
    /// Load configuration from `<exe_dir>` and `<csv_dir>`.
    /// Order: `_default.config` (or `default.config`) -> `emuera.config` -> `_fixed.config` (or `fixed.config`).
    pub fn load_from_dir(
        exe_dir: &Path,
        csv_dir: &Path,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<Self, EmueraError> {
        let mut cfg = Self::default();
        cfg.load_into(exe_dir, csv_dir, analysis_mode, diag)?;
        Ok(cfg)
    }

    /// Reload configuration cleanly (clears `fixed_items` first — private mod v2.1 fix).
    pub fn reload_from_dir(
        &mut self,
        exe_dir: &Path,
        csv_dir: &Path,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        *self = Self::default();
        self.load_into(exe_dir, csv_dir, analysis_mode, diag)
    }

    fn load_into(
        &mut self,
        exe_dir: &Path,
        csv_dir: &Path,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        let default_path = find_ci_file(csv_dir, "_default.config")
            .or_else(|| find_ci_file(csv_dir, "default.config"))
            .or_else(|| find_ci_file(exe_dir, "_default.config"))
            .or_else(|| find_ci_file(exe_dir, "default.config"));
        let fixed_path = find_ci_file(csv_dir, "_fixed.config")
            .or_else(|| find_ci_file(csv_dir, "fixed.config"));
        let user_config_path = find_ci_file(exe_dir, "emuera.config");

        if let Some(path) = default_path {
            self.load_file(&path, false, analysis_mode, diag)?;
        }
        if let Some(path) = user_config_path {
            self.load_file(&path, false, analysis_mode, diag)?;
        }
        if let Some(path) = fixed_path {
            self.load_file(&path, true, analysis_mode, diag)?;
        }

        // Private mod v4 fix: force MaxLog = 10000 in analysis mode regardless of config file.
        if analysis_mode {
            self.max_log = 10000;
        }
        self.recompute_derived(analysis_mode, Some(diag));
        Ok(())
    }

    pub(super) fn load_file(
        &mut self,
        path: &Path,
        fix: bool,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !path.exists() {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let text = decode_config_bytes(&bytes, self.use_language, false);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config")
            .to_string();

        for (idx, line) in split_era_lines(&text).into_iter().enumerate() {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let pos = ScriptPosition::new(filename.clone(), (idx + 1) as i32);
            let tokens: Vec<&str> = line.split(':').collect();
            if tokens.len() < 2 {
                continue;
            }
            let Some(mut code) = ConfigCode::from_key(tokens[0].trim()) else {
                continue;
            };
            if code == ConfigCode::CompatiDRAWLINE {
                code = ConfigCode::CompatiLinefeedAs1739;
            }
            if self.fixed_items.contains(&code) {
                continue;
            }

            if code == ConfigCode::EditorArgument {
                self.editor_argument = tokens[1].to_string();
                if fix {
                    self.fixed_items.insert(code);
                }
                continue;
            }

            if code == ConfigCode::ReplaceContinuationBR {
                let raw_part = tokens[1..].join(":");
                let trimmed = raw_part.trim();
                self.replace_continuation_br =
                    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
                        trimmed[1..trimmed.len() - 1].to_string()
                    } else {
                        raw_part
                    };
                if fix {
                    self.fixed_items.insert(code);
                }
                continue;
            }

            let mut val_owned = tokens[1].to_string();
            if code == ConfigCode::TextEditor && tokens.len() > 2 {
                if tokens[2].starts_with('\\') {
                    val_owned.push(':');
                    val_owned.push_str(tokens[2]);
                }
                for extra in &tokens[3..] {
                    val_owned.push(':');
                    val_owned.push_str(extra);
                }
            }
            if code == ConfigCode::MaxLog && analysis_mode {
                val_owned = "10000".to_string();
            }

            match self.try_apply_main_value(code, &val_owned) {
                Ok(true) => {
                    if fix {
                        self.fixed_items.insert(code);
                    }
                }
                Ok(false) => {}
                Err(err) => {
                    diag.warn(err.to_string(), Some(pos), WarningLevel::Warn);
                }
            }
        }
        Ok(())
    }

    pub fn recompute_derived(
        &mut self,
        analysis_mode: bool,
        mut diag: Option<&mut DiagnosticSink>,
    ) {
        self.ic_function = self.ignore_case && !self.compati_function_noignore_case;
        self.ic_variable = self.ignore_case;

        if !self.allow_function_overloading {
            self.warn_function_overloading = true;
        }

        if self.font_size < 8 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "フォントサイズが小さすぎます(8が下限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.font_size = 8;
        }
        if self.line_height < self.font_size {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "行の高さがフォントサイズより小さいため、フォントサイズと同じ高さと解釈されます",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.line_height = self.font_size;
        }
        if self.save_data_nos < 20 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "表示するセーブデータ数が少なすぎます(20が下限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.save_data_nos = 20;
        }
        if self.save_data_nos > 80 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "表示するセーブデータ数が多すぎます(80が上限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.save_data_nos = 80;
        }
        if self.max_log < 500 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "ログ表示行数が少なすぎます(500が下限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.max_log = 500;
        }
        if analysis_mode {
            self.max_log = 10000;
        }

        self.drawing_param_shape_position_shift = if self.text_drawing_mode != TextDrawingMode::WinApi
        {
            2.max(self.font_size / 6)
        } else {
            0
        };
        self.drawable_width = self.window_x.saturating_sub(self.drawing_param_shape_position_shift);
    }

    fn try_apply_main_value(
        &mut self,
        code: ConfigCode,
        raw: &str,
    ) -> Result<bool, EmueraError> {
        let s = raw.trim();
        if s.is_empty() {
            return Ok(false);
        }
        match code {
            ConfigCode::IgnoreCase => self.ignore_case = parse_bool(s)?,
            ConfigCode::UseRenameFile => self.use_rename_file = parse_bool(s)?,
            ConfigCode::UseReplaceFile => self.use_replace_file = parse_bool(s)?,
            ConfigCode::UseMouse => self.use_mouse = parse_bool(s)?,
            ConfigCode::UseMenu => self.use_menu = parse_bool(s)?,
            ConfigCode::UseDebugCommand => self.use_debug_command = parse_bool(s)?,
            ConfigCode::AllowMultipleInstances => self.allow_multiple_instances = parse_bool(s)?,
            ConfigCode::AutoSave => self.auto_save = parse_bool(s)?,
            ConfigCode::UseKeyMacro => self.use_key_macro = parse_bool(s)?,
            ConfigCode::SizableWindow => self.sizable_window = parse_bool(s)?,
            ConfigCode::TextDrawingMode => {
                self.text_drawing_mode = match s.to_ascii_uppercase().as_str() {
                    "GRAPHICS" => TextDrawingMode::Graphics,
                    "TEXTRENDERER" => TextDrawingMode::TextRenderer,
                    "WINAPI" => TextDrawingMode::WinApi,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::WindowX => self.window_x = parse_i32(s)?,
            ConfigCode::WindowY => self.window_y = parse_i32(s)?,
            ConfigCode::WindowPosX => self.window_pos_x = parse_i32(s)?,
            ConfigCode::WindowPosY => self.window_pos_y = parse_i32(s)?,
            ConfigCode::SetWindowPos => self.set_window_pos = parse_bool(s)?,
            ConfigCode::WindowMaximixed => self.window_maximized = parse_bool(s)?,
            ConfigCode::MaxLog => self.max_log = parse_i32(s)?,
            ConfigCode::PrintCPerLine => self.print_c_per_line = parse_i32(s)?,
            ConfigCode::PrintCLength => self.print_c_length = parse_i32(s)?,
            ConfigCode::FontName => self.font_name = s.to_string(),
            ConfigCode::FontSize => self.font_size = parse_i32(s)?,
            ConfigCode::LineHeight => self.line_height = parse_i32(s)?,
            ConfigCode::ForeColor => self.fore_color = parse_color(s)?,
            ConfigCode::BackColor => self.back_color = parse_color(s)?,
            ConfigCode::FocusColor => self.focus_color = parse_color(s)?,
            ConfigCode::LogColor => self.log_color = parse_color(s)?,
            ConfigCode::FPS => self.fps = parse_i32(s)?,
            ConfigCode::SkipFrame => self.skip_frame = parse_i32(s)?,
            ConfigCode::ScrollHeight => self.scroll_height = parse_i32(s)?,
            ConfigCode::InfiniteLoopAlertTime => self.infinite_loop_alert_time = parse_i32(s)?,
            ConfigCode::DisplayWarningLevel => self.display_warning_level = parse_i32(s)?,
            ConfigCode::DisplayReport => self.display_report = parse_bool(s)?,
            ConfigCode::ReduceArgumentOnLoad => {
                self.reduce_argument_on_load = match s.to_ascii_uppercase().as_str() {
                    "YES" => ReduceArgumentOnLoadFlag::Yes,
                    "ONCE" => ReduceArgumentOnLoadFlag::Once,
                    "NO" => ReduceArgumentOnLoadFlag::No,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::IgnoreUncalledFunction => self.ignore_uncalled_function = parse_bool(s)?,
            ConfigCode::FunctionNotFoundWarning => {
                self.function_not_found_warning = parse_warning_flag(s)?
            }
            ConfigCode::FunctionNotCalledWarning => {
                self.function_not_called_warning = parse_warning_flag(s)?
            }
            ConfigCode::ChangeMasterNameIfDebug => {
                self.change_master_name_if_debug = parse_bool(s)?
            }
            ConfigCode::ButtonWrap => self.button_wrap = parse_bool(s)?,
            ConfigCode::SearchSubdirectory => self.search_subdirectory = parse_bool(s)?,
            ConfigCode::SortWithFilename => self.sort_with_filename = parse_bool(s)?,
            ConfigCode::LastKey => self.last_key = parse_i64(s)?,
            ConfigCode::SaveDataNos => self.save_data_nos = parse_i32(s)?,
            ConfigCode::WarnBackCompatibility => self.warn_back_compatibility = parse_bool(s)?,
            ConfigCode::AllowFunctionOverloading => {
                self.allow_function_overloading = parse_bool(s)?
            }
            ConfigCode::WarnFunctionOverloading => self.warn_function_overloading = parse_bool(s)?,
            ConfigCode::TextEditor => self.text_editor = s.to_string(),
            ConfigCode::EditorType => {
                self.editor_type = match s.to_ascii_uppercase().as_str() {
                    "SAKURA" => TextEditorType::Sakura,
                    "TERAPAD" => TextEditorType::TeraPad,
                    "EMEDITOR" => TextEditorType::EmEditor,
                    "USER_SETTING" => TextEditorType::UserSetting,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::EditorArgument => self.editor_argument = raw.to_string(),
            ConfigCode::ForbidUpdateCheck => self.forbid_update_check = parse_bool(s)?,
            ConfigCode::UseERD => self.use_erd = parse_bool(s)?,
            ConfigCode::VarsizeDimConfig => self.varsize_dim_config = parse_bool(s)?,
            ConfigCode::CheckDuplicateIdentifier => self.check_duplicate_identifier = parse_bool(s)?,
            ConfigCode::ValidExtension => self.valid_extension = s.to_string(),
            ConfigCode::ZipSaveData => self.zip_save_data = parse_bool(s)?,
            ConfigCode::WarnNormalFunctionOverloading => {
                self.warn_normal_function_overloading = parse_bool(s)?
            }
            ConfigCode::CompatiErrorLine => self.compati_error_line = parse_bool(s)?,
            ConfigCode::CompatiCALLNAME => self.compati_callname = parse_bool(s)?,
            ConfigCode::UseSaveFolder => self.use_save_folder = parse_bool(s)?,
            ConfigCode::CompatiRAND => self.compati_rand = parse_bool(s)?,
            ConfigCode::CompatiFunctionNoignoreCase => {
                self.compati_function_noignore_case = parse_bool(s)?
            }
            ConfigCode::SystemAllowFullSpace => self.system_allow_full_space = parse_bool(s)?,
            ConfigCode::SystemSaveInUTF8 => self.system_save_in_utf8 = parse_bool(s)?,
            ConfigCode::CompatiLinefeedAs1739 => self.compati_linefeed_as_1739 = parse_bool(s)?,
            ConfigCode::UseLanguage => {
                self.use_language = match s.to_ascii_uppercase().as_str() {
                    "JAPANESE" => UseLanguage::Japanese,
                    "KOREAN" => UseLanguage::Korean,
                    "CHINESE_HANS" => UseLanguage::ChineseHans,
                    "CHINESE_HANT" => UseLanguage::ChineseHant,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::AllowLongInputByMouse => self.allow_long_input_by_mouse = parse_bool(s)?,
            ConfigCode::CompatiCallEvent => self.compati_call_event = parse_bool(s)?,
            ConfigCode::CompatiSPChara => self.compati_sp_chara = parse_bool(s)?,
            ConfigCode::SystemSaveInBinary => self.system_save_in_binary = parse_bool(s)?,
            ConfigCode::CompatiFuncArgOptional => self.compati_func_arg_optional = parse_bool(s)?,
            ConfigCode::CompatiFuncArgAutoConvert => {
                self.compati_func_arg_auto_convert = parse_bool(s)?
            }
            ConfigCode::SystemIgnoreTripleSymbol => {
                self.system_ignore_triple_symbol = parse_bool(s)?
            }
            ConfigCode::TimesNotRigorousCalculation => {
                self.times_not_rigorous_calculation = parse_bool(s)?
            }
            ConfigCode::SystemNoTarget => self.system_no_target = parse_bool(s)?,
            ConfigCode::SystemIgnoreStringSet => self.system_ignore_string_set = parse_bool(s)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), EmueraError> {
        let mut out = String::new();
        for &code in MAIN_CONFIG_ORDER {
            if code == ConfigCode::CompatiDRAWLINE {
                continue;
            }
            if code == ConfigCode::ChangeMasterNameIfDebug && self.change_master_name_if_debug {
                continue;
            }
            if code == ConfigCode::LastKey && self.last_key == 0 {
                continue;
            }
            let val = match code {
                ConfigCode::IgnoreCase => bool_to_str(self.ignore_case).to_string(),
                ConfigCode::UseRenameFile => bool_to_str(self.use_rename_file).to_string(),
                ConfigCode::UseReplaceFile => bool_to_str(self.use_replace_file).to_string(),
                ConfigCode::UseMouse => bool_to_str(self.use_mouse).to_string(),
                ConfigCode::UseMenu => bool_to_str(self.use_menu).to_string(),
                ConfigCode::UseDebugCommand => bool_to_str(self.use_debug_command).to_string(),
                ConfigCode::AllowMultipleInstances => {
                    bool_to_str(self.allow_multiple_instances).to_string()
                }
                ConfigCode::AutoSave => bool_to_str(self.auto_save).to_string(),
                ConfigCode::UseKeyMacro => bool_to_str(self.use_key_macro).to_string(),
                ConfigCode::SizableWindow => bool_to_str(self.sizable_window).to_string(),
                ConfigCode::TextDrawingMode => self.text_drawing_mode.to_string(),
                ConfigCode::WindowX => self.window_x.to_string(),
                ConfigCode::WindowY => self.window_y.to_string(),
                ConfigCode::WindowPosX => self.window_pos_x.to_string(),
                ConfigCode::WindowPosY => self.window_pos_y.to_string(),
                ConfigCode::SetWindowPos => bool_to_str(self.set_window_pos).to_string(),
                ConfigCode::WindowMaximixed => bool_to_str(self.window_maximized).to_string(),
                ConfigCode::MaxLog => self.max_log.to_string(),
                ConfigCode::PrintCPerLine => self.print_c_per_line.to_string(),
                ConfigCode::PrintCLength => self.print_c_length.to_string(),
                ConfigCode::FontName => self.font_name.clone(),
                ConfigCode::FontSize => self.font_size.to_string(),
                ConfigCode::LineHeight => self.line_height.to_string(),
                ConfigCode::ForeColor => self.fore_color.to_string(),
                ConfigCode::BackColor => self.back_color.to_string(),
                ConfigCode::FocusColor => self.focus_color.to_string(),
                ConfigCode::LogColor => self.log_color.to_string(),
                ConfigCode::FPS => self.fps.to_string(),
                ConfigCode::SkipFrame => self.skip_frame.to_string(),
                ConfigCode::ScrollHeight => self.scroll_height.to_string(),
                ConfigCode::InfiniteLoopAlertTime => self.infinite_loop_alert_time.to_string(),
                ConfigCode::DisplayWarningLevel => self.display_warning_level.to_string(),
                ConfigCode::DisplayReport => bool_to_str(self.display_report).to_string(),
                ConfigCode::ReduceArgumentOnLoad => self.reduce_argument_on_load.to_string(),
                ConfigCode::IgnoreUncalledFunction => {
                    bool_to_str(self.ignore_uncalled_function).to_string()
                }
                ConfigCode::FunctionNotFoundWarning => self.function_not_found_warning.to_string(),
                ConfigCode::FunctionNotCalledWarning => {
                    self.function_not_called_warning.to_string()
                }
                ConfigCode::ChangeMasterNameIfDebug => {
                    bool_to_str(self.change_master_name_if_debug).to_string()
                }
                ConfigCode::ButtonWrap => bool_to_str(self.button_wrap).to_string(),
                ConfigCode::SearchSubdirectory => bool_to_str(self.search_subdirectory).to_string(),
                ConfigCode::SortWithFilename => bool_to_str(self.sort_with_filename).to_string(),
                ConfigCode::LastKey => self.last_key.to_string(),
                ConfigCode::SaveDataNos => self.save_data_nos.to_string(),
                ConfigCode::WarnBackCompatibility => {
                    bool_to_str(self.warn_back_compatibility).to_string()
                }
                ConfigCode::AllowFunctionOverloading => {
                    bool_to_str(self.allow_function_overloading).to_string()
                }
                ConfigCode::WarnFunctionOverloading => {
                    bool_to_str(self.warn_function_overloading).to_string()
                }
                ConfigCode::TextEditor => self.text_editor.clone(),
                ConfigCode::EditorType => self.editor_type.to_string(),
                ConfigCode::EditorArgument => self.editor_argument.clone(),
                ConfigCode::ForbidUpdateCheck => bool_to_str(self.forbid_update_check).to_string(),
                ConfigCode::UseERD => bool_to_str(self.use_erd).to_string(),
                ConfigCode::VarsizeDimConfig => bool_to_str(self.varsize_dim_config).to_string(),
                ConfigCode::CheckDuplicateIdentifier => bool_to_str(self.check_duplicate_identifier).to_string(),
                ConfigCode::ReplaceContinuationBR => format!("\"{}\"", self.replace_continuation_br),
                ConfigCode::ValidExtension => self.valid_extension.clone(),
                ConfigCode::ZipSaveData => bool_to_str(self.zip_save_data).to_string(),
                ConfigCode::WarnNormalFunctionOverloading => {
                    bool_to_str(self.warn_normal_function_overloading).to_string()
                }
                ConfigCode::CompatiErrorLine => bool_to_str(self.compati_error_line).to_string(),
                ConfigCode::CompatiCALLNAME => bool_to_str(self.compati_callname).to_string(),
                ConfigCode::UseSaveFolder => bool_to_str(self.use_save_folder).to_string(),
                ConfigCode::CompatiRAND => bool_to_str(self.compati_rand).to_string(),
                ConfigCode::CompatiFunctionNoignoreCase => {
                    bool_to_str(self.compati_function_noignore_case).to_string()
                }
                ConfigCode::SystemAllowFullSpace => {
                    bool_to_str(self.system_allow_full_space).to_string()
                }
                ConfigCode::SystemSaveInUTF8 => bool_to_str(self.system_save_in_utf8).to_string(),
                ConfigCode::CompatiLinefeedAs1739 => {
                    bool_to_str(self.compati_linefeed_as_1739).to_string()
                }
                ConfigCode::UseLanguage => self.use_language.to_string(),
                ConfigCode::AllowLongInputByMouse => {
                    bool_to_str(self.allow_long_input_by_mouse).to_string()
                }
                ConfigCode::CompatiCallEvent => bool_to_str(self.compati_call_event).to_string(),
                ConfigCode::CompatiSPChara => bool_to_str(self.compati_sp_chara).to_string(),
                ConfigCode::SystemSaveInBinary => {
                    bool_to_str(self.system_save_in_binary).to_string()
                }
                ConfigCode::CompatiFuncArgOptional => {
                    bool_to_str(self.compati_func_arg_optional).to_string()
                }
                ConfigCode::CompatiFuncArgAutoConvert => {
                    bool_to_str(self.compati_func_arg_auto_convert).to_string()
                }
                ConfigCode::SystemIgnoreTripleSymbol => {
                    bool_to_str(self.system_ignore_triple_symbol).to_string()
                }
                ConfigCode::TimesNotRigorousCalculation => {
                    bool_to_str(self.times_not_rigorous_calculation).to_string()
                }
                ConfigCode::SystemNoTarget => bool_to_str(self.system_no_target).to_string(),
                ConfigCode::SystemIgnoreStringSet => {
                    bool_to_str(self.system_ignore_string_set).to_string()
                }
                _ => continue,
            };
            out.push_str(code.japanese_text());
            out.push(':');
            out.push_str(&val);
            out.push_str("\r\n");
        }
        std::fs::write(path, encode_config_str(&out, self.use_language))?;
        Ok(())
    }

    /// Returns normalized lowercase allowed extensions from `ValidExtension`.
    pub fn valid_extensions(&self) -> Vec<String> {
        self.valid_extension
            .split(',')
            .map(str::trim)
            .filter(|extension| !extension.is_empty())
            .map(str::to_ascii_lowercase)
            .collect()
    }

    /// Mirrors `ConfigData.GetConfigValueInERB` (`GETCONFIG` / `GETCONFIGS`).
    pub fn get_config_in_erb(
        &self,
        replace: &ReplaceConfig,
        key: &str,
    ) -> Result<ErbConfigValue, String> {
        let Some(code) = ConfigCode::from_key(key) else {
            return Err(format!("文字列\"{key}\"は適切なコンフィグ名ではありません"));
        };
        let val = match code {
            ConfigCode::AutoSave => ErbConfigValue::Int(i64::from(self.auto_save)),
            ConfigCode::ForbidUpdateCheck => ErbConfigValue::Int(i64::from(self.forbid_update_check)),
            ConfigCode::UseERD => ErbConfigValue::Int(i64::from(self.use_erd)),
            ConfigCode::VarsizeDimConfig => ErbConfigValue::Int(i64::from(self.varsize_dim_config)),
            ConfigCode::CheckDuplicateIdentifier => ErbConfigValue::Int(i64::from(self.check_duplicate_identifier)),
            ConfigCode::ReplaceContinuationBR => ErbConfigValue::Str(self.replace_continuation_br.clone()),
            ConfigCode::ValidExtension => ErbConfigValue::Str(self.valid_extension.clone()),
            ConfigCode::ZipSaveData => ErbConfigValue::Int(i64::from(self.zip_save_data)),
            ConfigCode::MoneyFirst => ErbConfigValue::Int(i64::from(replace.money_first)),
            ConfigCode::WindowX => ErbConfigValue::Int(self.window_x as i64),
            // EE v55 exposes the configured height, independent of CLIENTHEIGHT().
            ConfigCode::WindowY => ErbConfigValue::Int(self.window_y as i64),
            ConfigCode::PrintCPerLine => ErbConfigValue::Int(self.print_c_per_line as i64),
            ConfigCode::PrintCLength => ErbConfigValue::Int(self.print_c_length as i64),
            ConfigCode::FontSize => ErbConfigValue::Int(self.font_size as i64),
            ConfigCode::LineHeight => ErbConfigValue::Int(self.line_height as i64),
            ConfigCode::SaveDataNos => ErbConfigValue::Int(self.save_data_nos as i64),
            ConfigCode::MaxShopItem => ErbConfigValue::Int(replace.max_shop_item as i64),
            ConfigCode::ComAbleDefault => ErbConfigValue::Int(replace.com_able_default as i64),
            ConfigCode::ForeColor => ErbConfigValue::Int(self.fore_color.to_packed_i64()),
            ConfigCode::BackColor => ErbConfigValue::Int(self.back_color.to_packed_i64()),
            ConfigCode::FocusColor => ErbConfigValue::Int(self.focus_color.to_packed_i64()),
            ConfigCode::LogColor => ErbConfigValue::Int(self.log_color.to_packed_i64()),
            ConfigCode::PbandDef => ErbConfigValue::Int(replace.pband_def),
            ConfigCode::RelationDef => ErbConfigValue::Int(replace.relation_def),
            ConfigCode::FontName => ErbConfigValue::Str(self.font_name.clone()),
            ConfigCode::MoneyLabel => ErbConfigValue::Str(replace.money_label.clone()),
            ConfigCode::LoadLabel => ErbConfigValue::Str(replace.load_label.clone()),
            ConfigCode::DrawLineString => ErbConfigValue::Str(replace.draw_line_string.clone()),
            ConfigCode::TitleMenuString0 => ErbConfigValue::Str(replace.title_menu_string0.clone()),
            ConfigCode::TitleMenuString1 => ErbConfigValue::Str(replace.title_menu_string1.clone()),
            ConfigCode::TimeupLabel => ErbConfigValue::Str(replace.timeup_label.clone()),
            ConfigCode::BarChar1 => ErbConfigValue::Str(replace.bar_char1.to_string()),
            ConfigCode::BarChar2 => ErbConfigValue::Str(replace.bar_char2.to_string()),
            ConfigCode::TextDrawingMode => ErbConfigValue::Str(self.text_drawing_mode.to_string()),
            _ => {
                return Err(format!(
                    "コンフィグ文字列\"{key}\"の値の取得は許可されていません"
                ));
            }
        };
        Ok(val)
    }
}
