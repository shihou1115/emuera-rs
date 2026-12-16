use crate::argument::TextAlignment;
use crate::ast::VariableRef;
use crate::ident::IdentifierDictionary;
pub use crate::methods::id::ValueType;
use emuera_core::{Config, DiagnosticSink, EmueraError, PositionRef, ReplaceConfig, Sfmt19937};
use emuera_data::{ConstantData, VariableData};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

/// Runtime scalar value in Emuera expressions (`Int64` or `string`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Int(i64),
    Str(String),
}

impl Value {
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Int(_) => ValueType::Int,
            Self::Str(_) => ValueType::Str,
        }
    }

    pub fn as_int(&self) -> Result<i64, EmueraError> {
        match self {
            Self::Int(v) => Ok(*v),
            Self::Str(_) => Err(EmueraError::code("文字列式を整数として使用することはできません")),
        }
    }

    pub fn as_str(&self) -> Result<&str, EmueraError> {
        match self {
            Self::Str(s) => Ok(s.as_str()),
            Self::Int(_) => Err(EmueraError::code("数値式を文字列として使用することはできません")),
        }
    }

    pub fn into_str(self) -> Result<String, EmueraError> {
        match self {
            Self::Str(s) => Ok(s),
            Self::Int(_) => Err(EmueraError::code("数値式を文字列として使用することはできません")),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::Str(s) => write!(f, "{s}"),
        }
    }
}

/// Optional sprite base-dimension resolver callback (`(width, height)`).
pub type SpriteSizeLookup<'a> = dyn Fn(&str) -> Option<(i32, i32)> + 'a;

/// Decouples expression evaluation from the Phase 4-7 console/GUI subsystems.
pub trait ConsoleQuery {
    fn mouse_b(&self) -> String {
        String::new()
    }
    fn get_text_box(&self) -> String {
        String::new()
    }
    fn set_text_box(&mut self, _text: &str) {}
    fn set_flow_input(
        &mut self,
        _def: i64,
        _mouse: Option<bool>,
        _can_skip: Option<bool>,
        _force_skip: Option<bool>,
    ) {
    }
    fn set_flow_inputs(&mut self, _enable: bool, _def_str: Option<&str>) {}
    fn emit_set_messkip(&mut self, _skip: bool) {}
    fn emit_print_html_island(
        &mut self,
        _html: &str,
        _layer: i64,
        _lookup: Option<&SpriteSizeLookup<'_>>,
    ) -> Result<(), EmueraError> {
        Ok(())
    }
    fn emit_clear_html_island(&mut self, _layer: Option<i64>) {}
    fn emit_set_tooltip_font(&mut self, _name: &str) {}
    fn emit_set_tooltip_font_size(&mut self, _size: i32) {}
    fn emit_set_tooltip_custom(&mut self, _enabled: bool) {}
    fn emit_set_tooltip_format(&mut self, _format: i32) {}
    fn emit_set_tooltip_img(&mut self, _enabled: bool) {}
    fn emit_add_bg_image(&mut self, _sprite_name: &str, _depth: i64, _opacity: f32) {}
    fn emit_remove_bg_image(&mut self, _sprite_name: &str) {}
    fn emit_clear_bg_image(&mut self) {}
    fn llm_ready(&self) -> i64 {
        0
    }
    fn comfyui_ready(&self) -> i64 {
        0
    }
    fn llm_history_count(&self, _thread: &str) -> i64 {
        0
    }
    fn llm_mem_count(&self, _scope: &str) -> i64 {
        0
    }
    fn llm_last_error(&self) -> String {
        String::new()
    }
    fn llm_chara_brief(&self, _chara_id: i64) -> String {
        String::new()
    }
    fn llm_json_int(&self, _field: &str, default: i64) -> i64 {
        default
    }
    fn llm_json_str(&self, _field: &str, default: &str) -> String {
        default.to_owned()
    }
    fn llm_json_bool(&self, _field: &str, default: i64) -> i64 {
        i64::from(default != 0)
    }
    fn line_count(&self) -> i64 {
        0
    }
    /// EM+EE PLAYSOUND / PLAYBGM / STOPSOUND / STOPBGM / SET*VOLUME.
    fn emit_sound(&mut self, _cmd: emuera_core::SoundCommand) {}
    /// EM+EE MOVETEXTBOX (x, y from the bottom-left, width) / RESUMETEXTBOX (None).
    fn emit_move_text_box(&mut self, _place: Option<(i64, i64, i64)>) {}
    /// EM+EE `GETDISPLAYLINE`: plain text of display line `line_no` (empty when out of range).
    fn display_line(&self, _line_no: i64) -> String {
        String::new()
    }
    /// EM+EE `HTML_STRINGLEN`: width of the first printed line, in half-width columns or pixels.
    fn html_string_len(&self, html: &str, pixel: bool, config: &Config) -> i64 {
        let cols = emuera_core::strlen_lang(&crate::methods::string::html_plain_text(html), config.use_language) as i64;
        if pixel { cols * i64::from(config.font_size.max(1)) / 2 } else { cols }
    }
    /// EM+EE `HTML_STRINGLINES`: number of lines when wrapped at `width` half-width columns.
    fn html_string_lines(&self, html: &str, width: i64, config: &Config) -> i64 {
        let plain = crate::methods::string::html_plain_text(html);
        let limit = width.max(0) as usize;
        let mut lines = 0i64;
        for segment in plain.split('\n') {
            lines += 1;
            if limit == 0 || segment.is_empty() {
                continue;
            }
            let mut used = 0usize;
            for ch in segment.chars() {
                let w = emuera_core::strlen_lang(ch.encode_utf8(&mut [0; 4]), config.use_language);
                if used > 0 && used + w > limit {
                    lines += 1;
                    used = w;
                } else {
                    used += w;
                }
            }
        }
        lines
    }
    /// EM+EE `HTML_SUBSTRING`: splits the printed text at `width` half-width columns.
    fn html_substring(&self, html: &str, width: i64, config: &Config) -> (String, String) {
        let plain = crate::methods::string::html_plain_text(html);
        let mut used = 0usize;
        let limit = width.max(0) as usize;
        for (i, ch) in plain.char_indices() {
            let w = emuera_core::strlen_lang(ch.encode_utf8(&mut [0; 4]), config.use_language);
            if used + w > limit {
                return (plain[..i].to_owned(), plain[i..].to_owned());
            }
            used += w;
        }
        (plain, String::new())
    }
    fn is_timeout(&self) -> i64 {
        0
    }
    fn window_title(&self) -> Option<&str> {
        None
    }
    fn set_window_title(&mut self, _title: &str) {}
    fn draw_line_str(&self) -> Option<&str> {
        None
    }
    fn get_st_bar(&self, pattern: &str, config: &Config) -> String {
        if pattern.is_empty() {
            return String::new();
        }
        let target_cols = (config.window_x / config.font_size.max(1)).max(1) as usize;
        let pat_cols = emuera_core::strlen_lang(pattern, config.use_language).max(1);
        let repeat = (target_cols / pat_cols).max(1);
        pattern.repeat(repeat)
    }
    fn color(&self, config: &Config) -> i64 {
        config.fore_color.to_packed_i64()
    }
    fn def_color(&self, config: &Config) -> i64 {
        config.fore_color.to_packed_i64()
    }
    fn bg_color(&self, config: &Config) -> i64 {
        config.back_color.to_packed_i64()
    }
    fn def_bg_color(&self, config: &Config) -> i64 {
        config.back_color.to_packed_i64()
    }
    fn focus_color(&self, config: &Config) -> i64 {
        config.focus_color.to_packed_i64()
    }
    fn font(&self, config: &Config) -> String {
        config.font_name.clone()
    }
    fn chk_font(&self, _name: &str) -> i64 {
        0
    }
    fn font_style(&self) -> i64 {
        0
    }
    fn current_align(&self) -> &'static str {
        "LEFT"
    }
    fn current_redraw(&self) -> i64 {
        1
    }
    fn line_is_empty(&self) -> bool {
        true
    }
    fn is_skip(&self) -> bool {
        false
    }
    fn messkip(&self) -> bool {
        false
    }
    fn mouse_skip(&self) -> bool {
        false
    }
    fn client_width(&self, config: &Config) -> i64 {
        config.window_x as i64
    }
    fn client_height(&self, config: &Config) -> i64 {
        config.window_y as i64
    }
    fn mouse_x(&self) -> i64 {
        0
    }
    fn mouse_y(&self) -> i64 {
        0
    }
    fn is_active(&self) -> bool {
        false
    }
    fn set_anime_timer(&mut self, _ms: i32) {}
    fn get_key(&self, _vk: i64) -> i64 {
        0
    }
    fn get_key_triggered(&self, _vk: i64) -> i64 {
        0
    }
    fn html_get_printed_str(&self, _line_no: i64) -> Result<String, EmueraError> {
        Ok(String::new())
    }
    fn html_pop_printing_str(&mut self) -> Result<String, EmueraError> {
        Ok(String::new())
    }
    fn current_file(&self) -> &str {
        ""
    }
    fn current_function(&self) -> &str {
        ""
    }
    fn current_line(&self) -> i64 {
        -1
    }
    fn emit_print(&mut self, _text: &str) {}
    fn emit_print_plain(&mut self, _text: &str) {}
    fn emit_print_single_line(&mut self, _text: &str) {}
    /// Prints a system notice line (`EmueraConsole.PrintSystemLine`). Returns `false` when no
    /// runtime console is attached (e.g. during load-time restructure).
    fn emit_system_line(&mut self, _line: &str) -> bool {
        false
    }
    fn emit_print_html(&mut self, _html: &str, _no_newline: bool) -> Result<(), EmueraError> {
        Ok(())
    }
    fn emit_print_img(&mut self, _name: &str) {}
    fn emit_print_html_with_lookup(
        &mut self,
        html: &str,
        no_newline: bool,
        _lookup: Option<&SpriteSizeLookup<'_>>,
    ) -> Result<(), EmueraError> {
        self.emit_print_html(html, no_newline)
    }
    fn emit_print_img_with_lookup(
        &mut self,
        name: &str,
        _lookup: Option<&SpriteSizeLookup<'_>>,
    ) {
        self.emit_print_img(name);
    }
    fn emit_print_shape(&mut self, _kind: &str, _params: &[i32]) {}
    fn emit_print_temporary_line(&mut self, _text: &str) {}
    fn emit_new_line(&mut self) {}
    fn emit_print_c(&mut self, _text: &str, _right_align: bool, _config: &Config) {}
    fn emit_draw_line(&mut self, _config: &Config) {}
    fn emit_draw_custom_line(&mut self, _pattern: &str, _config: &Config) -> Result<(), EmueraError> {
        Ok(())
    }
    fn emit_set_draw_line_str(&mut self, _s: Option<String>) {}
    fn emit_print_button_c_int(&mut self, _text: &str, _value: i64, _right_align: bool, _config: &Config) {}
    fn emit_print_button_c_str(&mut self, _text: &str, _value: &str, _right_align: bool, _config: &Config) {}
    fn last_line_is_empty(&self) -> bool {
        false
    }
    fn emit_print_button_int(&mut self, _text: &str, _value: i64) {}
    fn emit_print_button_str(&mut self, _text: &str, _value: &str) {}
    fn emit_clear_display(&mut self) {}
    fn emit_clear_lines(&mut self, _count: usize) {}
    fn emit_clear_text_box(&mut self) {}
    fn emit_debug_print(&mut self, _text: &str) {}
    fn emit_debug_new_line(&mut self) {}
    fn emit_debug_clear(&mut self) {}
    fn emit_set_color(&mut self, _color: i64) {}
    fn emit_reset_color(&mut self) {}
    fn emit_set_bg_color(&mut self, _color: i64) {}
    fn emit_reset_bg_color(&mut self) {}
    fn emit_set_focus_color(&mut self, _color: i64) {}
    fn emit_set_font(&mut self, _name: Option<&str>) {}
    fn emit_set_font_style(&mut self, _style: i64) {}
    fn emit_set_alignment(&mut self, _align: TextAlignment) {}
    fn emit_set_redraw(&mut self, _redraw: bool) {}
    fn emit_reset_style(&mut self) {}
    fn emit_set_use_user_style(&mut self, _v: bool) {}
    fn emit_set_use_set_color_style(&mut self, _v: bool) {}
    fn emit_set_is_timeout(&mut self, _timeout: bool) {}
    fn emit_set_is_skip(&mut self, _skip: bool) {}
    fn emit_set_tooltip_color(&mut self, _fg: i64, _bg: i64) {}
    fn emit_set_tooltip_delay(&mut self, _ms: i32) {}
    fn emit_set_tooltip_duration(&mut self, _ms: i32) {}
    fn emit_set_position(&mut self, _position: Option<PositionRef<'_>>, _function: &str) {}
    fn emit_output_log(
        &self,
        _path: &Path,
        _hide_info: bool,
        _config: &Config,
    ) -> Result<bool, EmueraError> {
        Ok(true)
    }
}

/// Default headless `ConsoleQuery` used during `.ERH` loading, unit tests, and `emuera-cli eval`.
#[derive(Debug, Default)]
pub struct HeadlessConsoleQuery {
    pub window_title_override: Option<String>,
}

impl ConsoleQuery for HeadlessConsoleQuery {
    fn window_title(&self) -> Option<&str> {
        self.window_title_override.as_deref()
    }

    fn set_window_title(&mut self, title: &str) {
        self.window_title_override = Some(title.to_string());
    }
}

/// Argument handed to a user-defined `#FUNCTION`: a value, or an unevaluated variable for `REF` params.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserCallArg {
    Val(Value),
    Ref(VariableRef),
}

/// Mutable evaluation environment passed to `UserMethodInvoker` (disjoint borrows of `EvalContext`).
pub struct EvalEnv<'a> {
    pub config: &'a Config,
    pub replace: &'a ReplaceConfig,
    pub constant: &'a ConstantData,
    pub vars: &'a mut VariableData,
    pub rng: &'a mut Sfmt19937,
    pub idents: &'a IdentifierDictionary,
    pub diag: &'a mut DiagnosticSink,
    pub console: &'a mut dyn ConsoleQuery,
    pub game_dir: Option<&'a Path>,
    pub position: Option<PositionRef<'a>>,
}

/// Read-only evaluation environment passed to `UserMethodInvoker` getters.
pub struct EvalEnvRef<'a> {
    pub config: &'a Config,
    pub replace: &'a ReplaceConfig,
    pub constant: &'a ConstantData,
    pub vars: &'a VariableData,
    pub idents: &'a IdentifierDictionary,
    pub console: &'a dyn ConsoleQuery,
    pub game_dir: Option<&'a Path>,
    pub position: Option<PositionRef<'a>>,
}

/// 5x5 color matrix read from an Int array (`value / 256.0` per element, `Creator.Method.cs:ReadColormatrix`).
pub type ColorMatrix = [[f32; 5]; 5];

/// Fully evaluated `G*` / `SPRITE*` / `CBG*` / `GSAVE` / `GLOAD` call, dispatched to
/// [`UserMethodInvoker::call_graphics`].
#[derive(Debug, Clone, PartialEq)]
pub enum GraphicsCall {
    GCreated { id: i64 },
    GCreate { id: i64, width: i64, height: i64 },
    GCreateFromFile { id: i64, path: String },
    GDispose { id: i64 },
    GWidth { id: i64 },
    GHeight { id: i64 },
    GClear { id: i64, argb: i64 },
    GFillRectangle { id: i64, x: i64, y: i64, w: i64, h: i64 },
    GSetColor { id: i64, argb: i64, x: i64, y: i64 },
    GGetColor { id: i64, x: i64, y: i64 },
    GSetBrush { id: i64, argb: i64 },
    GSetFont { id: i64, name: String, size: i64, style: i64 },
    // EM+EE Phase 5
    GDrawText { id: i64, text: String, x: i64, y: i64 },
    GDrawLine { id: i64, x0: i64, y0: i64, x1: i64, y1: i64 },
    GDashStyle { id: i64, style: i64, cap: i64 },
    GDrawGWithRotate { id: i64, src_id: i64, angle: i64, x: Option<i64>, y: Option<i64> },
    GGetFontSize { id: i64 },
    GGetFontStyle { id: i64 },
    GGetPen { id: i64 },
    GGetPenWidth { id: i64 },
    GGetBrush { id: i64 },
    /// Width (or height when `height`) of `text` drawn with the given font (GGETTEXTSIZE).
    GTextSize { text: String, font: String, size: i64, style: i64, height: bool },
    SpriteDisposeAll { include_csv: bool },
    GSetPen { id: i64, argb: i64, width: i64 },
    GDrawSprite {
        id: i64,
        name: String,
        x: i64,
        y: i64,
        size: Option<(i64, i64)>,
        color_matrix: Option<ColorMatrix>,
    },
    GDrawG {
        id: i64,
        src_id: i64,
        dest_x: i64,
        dest_y: i64,
        dest_w: i64,
        dest_h: i64,
        src_x: i64,
        src_y: i64,
        src_w: i64,
        src_h: i64,
        color_matrix: Option<ColorMatrix>,
    },
    GDrawGWithMask { id: i64, src_id: i64, mask_id: i64, dest_x: i64, dest_y: i64 },
    GSave { id: i64, file_no: i64 },
    GLoad { id: i64, file_no: i64 },
    SpriteCreate { name: String, gid: i64, rect: Option<(i64, i64, i64, i64)> },
    SpriteCreated { name: String },
    SpriteDispose { name: String },
    SpriteWidth { name: String },
    SpriteHeight { name: String },
    SpritePosX { name: String },
    SpritePosY { name: String },
    SpriteMove { name: String, x: i64, y: i64 },
    SpriteSetPos { name: String, x: i64, y: i64 },
    SpriteGetColor { name: String, x: i64, y: i64 },
    SpriteAnimeCreate { name: String, width: i64, height: i64 },
    SpriteAnimeAddFrame {
        name: String,
        gid: i64,
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        offset_x: i64,
        offset_y: i64,
        delay: i64,
    },
    CbgSetG { gid: i64, x: i64, y: i64, zdepth: i64 },
    CbgSetSprite { name: String, x: i64, y: i64, zdepth: i64 },
    CbgSetBMapG { gid: i64 },
    CbgSetButtonSprite {
        button: i64,
        img_n: String,
        img_b: String,
        x: i64,
        y: i64,
        zdepth: i64,
        tooltip: Option<String>,
    },
    CbgClear,
    CbgClearButton,
    CbgRemoveRange { zmin: i64, zmax: i64 },
    CbgRemoveBMap,
}

/// Bridge trait for Phase 3/4 `#FUNCTION`/`#FUNCTIONS` calls and function-scoped private `#DIM` vars.
pub trait UserMethodInvoker {
    fn current_local_slot(&self) -> u32 { u32::MAX }

    /// An already stored integer at literal index zero, or None to use normal evaluation.
    fn private_int_at_zero(&self, _name: &str, _slot: u32) -> Option<i64> { None }

    /// EM+EE GGETFONT: font name set by GSETFONT ("" when none).
    fn graphics_font_name(&self, _id: i64) -> String {
        String::new()
    }
    /// EM+EE `EXISTFUNCTION`: 0 = none / built-in, 1 = normal function, 2 = `#FUNCTION`, 3 = `#FUNCTIONS`.
    fn function_kind(&self, _name: &str, _ignore_case: bool) -> i64 {
        0
    }
    /// EM+EE `ENUMFUNC*`: names of every non-event and event function defined in ERB.
    fn function_names(&self) -> &[String] {
        &[]
    }
    /// Folder holding the game (Emuera.exe's folder): base of EM+EE relative file paths.
    fn exe_dir(&self) -> Option<&std::path::Path> {
        None
    }
    /// EM+EE `GETDOINGFUNCTION`: name of the function currently executing.
    fn doing_function(&self) -> String {
        String::new()
    }

    fn call_user_method(
        &mut self,
        name: &str,
        args: &[Option<UserCallArg>],
        env: &mut EvalEnv<'_>,
    ) -> Result<Value, EmueraError>;

    fn get_private_var(
        &self,
        name: &str,
        indices: &[i64],
        env: &EvalEnvRef<'_>,
    ) -> Result<Value, EmueraError>;

    fn get_private_var_at(
        &self,
        name: &str,
        _slot: u32,
        indices: &[i64],
        env: &EvalEnvRef<'_>,
    ) -> Result<Value, EmueraError> {
        self.get_private_var(name, indices, env)
    }

    fn set_private_var(
        &mut self,
        name: &str,
        indices: &[i64],
        value: Value,
        env: &mut EvalEnv<'_>,
    ) -> Result<(), EmueraError>;

    fn set_private_var_at(
        &mut self,
        name: &str,
        _slot: u32,
        indices: &[i64],
        value: Value,
        env: &mut EvalEnv<'_>,
    ) -> Result<(), EmueraError> {
        self.set_private_var(name, indices, value, env)
    }

    fn plus_private_var(
        &mut self,
        name: &str,
        indices: &[i64],
        delta: i64,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError>;

    fn plus_private_var_at(
        &mut self,
        name: &str,
        _slot: u32,
        indices: &[i64],
        delta: i64,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        self.plus_private_var(name, indices, delta, env)
    }

    fn private_var_lengths(
        &self,
        name: &str,
        env: &EvalEnvRef<'_>,
    ) -> Result<crate::VarLengths, EmueraError>;

    fn private_var_lengths_at(
        &self,
        name: &str,
        _slot: u32,
        env: &EvalEnvRef<'_>,
    ) -> Result<crate::VarLengths, EmueraError> {
        self.private_var_lengths(name, env)
    }

    /// `CHKDATA(slot)`.
    fn chk_data(&mut self, _slot: i64, env: &mut EvalEnv<'_>) -> Result<i64, EmueraError> {
        Err(EmueraError::NotImpl {
            message: "CHKDATA関数はこのコンテキストでは未実装です".to_string(),
            position: env.position.map(PositionRef::to_owned),
        })
    }

    /// `CHKCHARADATA(name)`.
    fn chk_chara_data(&mut self, _name: &str, env: &mut EvalEnv<'_>) -> Result<i64, EmueraError> {
        Err(EmueraError::NotImpl {
            message: "CHKCHARADATA関数はこのコンテキストでは未実装です".to_string(),
            position: env.position.map(PositionRef::to_owned),
        })
    }

    /// Graphics / sprite / CBG methods (`G*`, `SPRITE*`, `CBG*`, `GSAVE`, `GLOAD`).
    fn call_graphics(
        &mut self,
        call: GraphicsCall,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        let _ = call;
        Err(EmueraError::NotImpl {
            message: "グラフィックス関数はこのコンテキストでは未実装です".to_string(),
            position: env.position.map(PositionRef::to_owned),
        })
    }

    /// `FINDCHARADATA(pattern)`.
    fn find_chara_data(
        &mut self,
        _pattern: &str,
        env: &mut EvalEnv<'_>,
    ) -> Result<i64, EmueraError> {
        Err(EmueraError::NotImpl {
            message: "FINDCHARADATA関数はこのコンテキストでは未実装です".to_string(),
            position: env.position.map(PositionRef::to_owned),
        })
    }
}

/// Borrowed variable store: read-only during parallel Pass-3 script checking, read-write otherwise.
pub enum VarsRef<'a> {
    ReadOnly(&'a VariableData),
    ReadWrite(&'a mut VariableData),
}

impl<'a> VarsRef<'a> {
    /// Returns mutable access to [`VariableData`], or an error in a read-only load context.
    pub fn as_mut(&mut self) -> Result<&mut VariableData, EmueraError> {
        match self {
            Self::ReadOnly(_) => Err(EmueraError::code("読込時の式評価では変数を変更できません")),
            Self::ReadWrite(v) => Ok(v),
        }
    }

    /// Re-borrows this reference with a shorter lifetime.
    pub fn reborrow(&mut self) -> VarsRef<'_> {
        match self {
            Self::ReadOnly(v) => VarsRef::ReadOnly(v),
            Self::ReadWrite(v) => VarsRef::ReadWrite(v),
        }
    }
}

impl std::ops::Deref for VarsRef<'_> {
    type Target = VariableData;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::ReadOnly(v) => v,
            Self::ReadWrite(v) => v,
        }
    }
}

impl<'a> From<&'a VariableData> for VarsRef<'a> {
    fn from(v: &'a VariableData) -> Self {
        Self::ReadOnly(v)
    }
}

impl<'a> From<&'a mut VariableData> for VarsRef<'a> {
    fn from(v: &'a mut VariableData) -> Self {
        Self::ReadWrite(v)
    }
}

/// Non-global execution & constant-folding context replacing `ExpressionMediator` + `GlobalStatic`.
pub struct EvalContext<'a> {
    pub config: &'a Config,
    pub replace: &'a ReplaceConfig,
    pub constant: &'a ConstantData,
    pub vars: VarsRef<'a>,
    pub rng: &'a mut Sfmt19937,
    pub idents: &'a IdentifierDictionary,
    pub diag: &'a mut DiagnosticSink,
    pub console: &'a mut dyn ConsoleQuery,
    pub user_methods: Option<&'a mut dyn UserMethodInvoker>,
    pub current_function_key: Option<&'a str>,
    pub private_var_defs: Option<&'a crate::program::PrivateVarDefs>,
    pub game_dir: Option<&'a Path>,
    pub position: Option<PositionRef<'a>>,
}

impl<'a> EvalContext<'a> {
    /// Splits `self` into the user-method invoker and a mutable env over the other fields.
    pub fn split_user<'b>(
        &'b mut self,
    ) -> Option<(&'b mut dyn UserMethodInvoker, EvalEnv<'b>)> {
        let VarsRef::ReadWrite(vars) = &mut self.vars else {
            return None;
        };
        let invoker = self
            .user_methods
            .as_deref_mut()
            .map(|i| i as &'b mut dyn UserMethodInvoker)?;
        let env = EvalEnv {
            config: self.config,
            replace: self.replace,
            constant: self.constant,
            vars,
            rng: &mut *self.rng,
            idents: self.idents,
            diag: &mut *self.diag,
            console: &mut *self.console,
            game_dir: self.game_dir,
            position: self.position,
        };
        Some((invoker, env))
    }

    /// Immutable counterpart of [`Self::split_user`].
    pub fn split_user_ref<'b>(
        &'b self,
    ) -> (Option<&'b dyn UserMethodInvoker>, EvalEnvRef<'b>) {
        let invoker = self
            .user_methods
            .as_deref()
            .map(|i| i as &'b dyn UserMethodInvoker);
        let env = EvalEnvRef {
            config: self.config,
            replace: self.replace,
            constant: self.constant,
            vars: &self.vars,
            idents: self.idents,
            console: &*self.console,
            game_dir: self.game_dir,
            position: self.position,
        };
        (invoker, env)
    }
}

