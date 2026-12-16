//! `StringStyle.cs`, `DisplayLineAlignment` and the config snapshot used by layout/HTML.

use emuera_core::{Config, ReplaceConfig, RgbColor, TextDrawingMode, UseLanguage};
use serde::{Deserialize, Serialize};

/// `DisplayLineAlignment` (`ConsoleDisplayLine.cs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DisplayLineAlignment {
    #[default]
    Left,
    Center,
    Right,
}

impl DisplayLineAlignment {
    /// Script-facing name (`CURRENTALIGN`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "LEFT",
            Self::Center => "CENTER",
            Self::Right => "RIGHT",
        }
    }
}

/// `System.Drawing.FontStyle` bit values used by `FONTSTYLE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FontStyleFlags;

impl FontStyleFlags {
    pub const REGULAR: i64 = 0;
    pub const BOLD: i64 = 1;
    pub const ITALIC: i64 = 2;
    pub const UNDERLINE: i64 = 4;
    pub const STRIKEOUT: i64 = 8;

    pub fn is_bold(style: i64) -> bool {
        style & Self::BOLD != 0
    }
    pub fn is_italic(style: i64) -> bool {
        style & Self::ITALIC != 0
    }
    pub fn is_underline(style: i64) -> bool {
        style & Self::UNDERLINE != 0
    }
    pub fn is_strikeout(style: i64) -> bool {
        style & Self::STRIKEOUT != 0
    }
}

/// Snapshot of the `Config` / `ReplaceConfig` values that console layout and HTML need.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleConfig {
    pub fore_color: RgbColor,
    pub back_color: RgbColor,
    pub focus_color: RgbColor,
    pub font_name: String,
    pub font_size: i32,
    pub window_x: i32,
    pub drawable_width: i32,
    pub max_log: i32,
    pub button_wrap: bool,
    pub compati_linefeed_as_1739: bool,
    pub print_c_length: i32,
    pub print_c_per_line: i32,
    pub use_language: UseLanguage,
    pub system_save_in_utf8: bool,
    pub draw_line_string: String,
    pub drawing_param_shape_position_shift: i32,
    #[serde(default = "default_text_drawing_mode")]
    pub text_drawing_mode: TextDrawingMode,
    /// 1 行の高さ (VVII 版 Emuera.NET の `<div>` の高さ自動計算に使う)。
    pub line_height: i32,
    /// HTML_PRINT を VVII 版 Emuera.NET (AngleSharp ベース) の挙動に合わせる。
    pub emuera_net_vvii: bool,
}

impl ConsoleConfig {
    pub fn from_configs(config: &Config, replace: &ReplaceConfig) -> Self {
        Self {
            fore_color: config.fore_color,
            back_color: config.back_color,
            focus_color: config.focus_color,
            font_name: config.font_name.clone(),
            font_size: config.font_size,
            window_x: config.window_x,
            drawable_width: config.drawable_width,
            max_log: config.max_log,
            button_wrap: config.button_wrap,
            compati_linefeed_as_1739: config.compati_linefeed_as_1739,
            print_c_length: config.print_c_length,
            print_c_per_line: config.print_c_per_line,
            use_language: config.use_language,
            system_save_in_utf8: config.system_save_in_utf8,
            draw_line_string: replace.draw_line_string.clone(),
            drawing_param_shape_position_shift: config.drawing_param_shape_position_shift,
            text_drawing_mode: config.text_drawing_mode,
            line_height: config.line_height,
            emuera_net_vvii: config.emuera_net_vvii,
        }
    }
}

impl Default for ConsoleConfig {
    fn default() -> Self {
        Self::from_configs(&Config::default(), &ReplaceConfig::default())
    }
}

fn default_text_drawing_mode() -> TextDrawingMode {
    TextDrawingMode::TextRenderer
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MixedNum {
    pub num: i32,
    pub is_px: bool,
}

impl MixedNum {
    pub fn parse(s: &str) -> Result<Self, emuera_core::EmueraError> {
        let s = s.trim();
        let px_prefix = s.strip_suffix(['x', 'X']).and_then(|s| s.strip_suffix(['p', 'P']));
        let is_px = px_prefix.is_some();
        let number = px_prefix.unwrap_or(s).trim();
        let num = number.parse().map_err(|_| emuera_core::EmueraError::code(
            format!("Invalid mixed number: {s}"),
        ))?;
        Ok(Self { num, is_px })
    }

    pub fn resolve_px(self, font_size: i32) -> i32 {
        if self.is_px {
            self.num
        } else {
            (i64::from(self.num) * i64::from(font_size) / 100)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        }
    }

    pub fn resolve_px_f32(self, font_size: i32) -> f32 {
        if self.is_px {
            self.num as f32
        } else {
            (self.num as f32 * font_size as f32) / 100.0
        }
    }
}

impl std::fmt::Display for MixedNum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.num, if self.is_px { "px" } else { "" })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BoxSides<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Clone> BoxSides<T> {
    /// 4 辺とも同じ値。
    pub fn uniform(value: T) -> Self {
        Self { top: value.clone(), right: value.clone(), bottom: value.clone(), left: value }
    }

    pub fn parse_with<F>(raw: &str, mut parse_elem: F) -> Result<Self, emuera_core::EmueraError>
    where
        F: FnMut(&str) -> Result<T, emuera_core::EmueraError>,
    {
        let mut tokens = raw.split(',').map(str::trim);
        let mut values = Vec::new();
        for token in tokens.by_ref().take(4) {
            if token.is_empty() {
                return Err(emuera_core::EmueraError::code("Empty box side"));
            }
            values.push(parse_elem(token)?);
        }
        if tokens.next().is_some() {
            return Err(emuera_core::EmueraError::code("Too many box sides"));
        }
        let (top, right, bottom, left) = match values.as_slice() {
            [a] => (a, a, a, a),
            [v, h] => (v, h, v, h),
            [t, h, b] => (t, h, b, h),
            [t, r, b, l] => (t, r, b, l),
            _ => return Err(emuera_core::EmueraError::code("Missing box sides")),
        };
        Ok(Self {
            top: top.clone(), right: right.clone(), bottom: bottom.clone(), left: left.clone(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DivDisplayMode {
    #[default]
    Relative,
    Absolute,
    /// VVII 版 Emuera.NET: ウィンドウ左上からの位置。
    AbsoluteLeftTop,
    /// VVII 版 Emuera.NET: ウィンドウ左下からの位置 (ypos は通常負の値)。
    AbsoluteLeftBottom,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StyledBoxModel {
    pub margin: BoxSides<MixedNum>,
    pub padding: BoxSides<MixedNum>,
    pub border_width: BoxSides<MixedNum>,
    pub border_radius: BoxSides<MixedNum>,
    pub border_color: BoxSides<Option<RgbColor>>,
    pub background_color: Option<RgbColor>,
    /// VVII 版 Emuera.NET: ボタンにカーソルが乗っている間の背景色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover_background_color: Option<RgbColor>,
}

/// Tooltip appearance (`duration_ms == 0` uses the platform default per `EmueraConsole.cs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooltipSettings {
    pub fore_color: RgbColor,
    pub back_color: RgbColor,
    pub delay_ms: i32,
    pub duration_ms: i32,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub font_name: Option<String>,
    #[serde(default)]
    pub font_size: Option<i32>,
    #[serde(default)]
    pub format: i32,
    #[serde(default)]
    pub img_mode: bool,
}

impl Default for TooltipSettings {
    fn default() -> Self {
        Self {
            fore_color: RgbColor::new(0, 0, 0),
            back_color: RgbColor::new(255, 255, 225),
            delay_ms: 500,
            duration_ms: 0,
            custom: false,
            font_name: None,
            font_size: None,
            format: 0,
            img_mode: false,
        }
    }
}

/// Decoration of a styled string (`StringStyle` struct).
///
/// `font_name == None` means "the config font"; equality compares the effective
/// names case-insensitively like `Fontname.Equals(.., Config.SCIgnoreCase)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StringStyle {
    pub color: RgbColor,
    pub button_color: RgbColor,
    pub color_changed: bool,
    pub font_style: i64,
    pub font_name: Option<String>,
    /// VVII 版 Emuera.NET `<font size>`: 文字サイズ (px)。`None` はコンフィグのフォントサイズ。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<i32>,
}

impl StringStyle {
    /// `StringStyle(color, fontStyle, fontname)`: button colour is the focus colour,
    /// colour-change is detected later.
    pub fn new(
        color: RgbColor,
        font_style: i64,
        font_name: Option<&str>,
        cfg: &ConsoleConfig,
    ) -> Self {
        Self::with_color_state(color, false, cfg.focus_color, font_style, font_name, cfg)
    }

    /// HTML constructor: `color_changed` and `button_color` are fixed by the caller.
    pub fn with_color_state(
        color: RgbColor,
        color_changed: bool,
        button_color: RgbColor,
        font_style: i64,
        font_name: Option<&str>,
        cfg: &ConsoleConfig,
    ) -> Self {
        let name = match font_name {
            Some(n) if !n.is_empty() => n,
            _ => cfg.font_name.as_str(),
        };
        Self {
            color,
            button_color,
            color_changed,
            font_style,
            font_name: Some(name.to_string()),
            font_size: None,
        }
    }

    /// Default style for a config (fore colour, regular, config font).
    pub fn from_config(cfg: &ConsoleConfig) -> Self {
        Self::new(cfg.fore_color, FontStyleFlags::REGULAR, None, cfg)
    }

    /// Font name with `None` resolved against the config font.
    pub fn effective_font_name<'a>(&'a self, cfg: &'a ConsoleConfig) -> &'a str {
        self.font_name.as_deref().unwrap_or(&cfg.font_name)
    }

    /// Font size in px with `None` resolved against the config font size.
    pub fn effective_font_size(&self, cfg: &ConsoleConfig) -> i32 {
        self.font_size.unwrap_or(cfg.font_size)
    }
}

impl Default for StringStyle {
    fn default() -> Self {
        Self::from_config(&ConsoleConfig::default())
    }
}

impl PartialEq for StringStyle {
    fn eq(&self, other: &Self) -> bool {
        let a = self.font_name.as_deref().unwrap_or("");
        let b = other.font_name.as_deref().unwrap_or("");
        self.color == other.color
            && self.button_color == other.button_color
            && self.color_changed == other.color_changed
            && self.font_style == other.font_style
            && self.font_size == other.font_size
            && a.to_lowercase() == b.to_lowercase()
    }
}

impl Eq for StringStyle {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alignment_names() {
        assert_eq!(DisplayLineAlignment::Left.as_str(), "LEFT");
        assert_eq!(DisplayLineAlignment::Center.as_str(), "CENTER");
        assert_eq!(DisplayLineAlignment::Right.as_str(), "RIGHT");
        assert_eq!(DisplayLineAlignment::default(), DisplayLineAlignment::Left);
    }

    #[test]
    fn font_style_bits() {
        let s = FontStyleFlags::BOLD | FontStyleFlags::UNDERLINE;
        assert!(FontStyleFlags::is_bold(s));
        assert!(FontStyleFlags::is_underline(s));
        assert!(!FontStyleFlags::is_italic(s));
        assert!(!FontStyleFlags::is_strikeout(s));
        assert_eq!(FontStyleFlags::REGULAR, 0);
    }

    #[test]
    fn style_equality_ignores_font_case() {
        let cfg = ConsoleConfig::default();
        let c = RgbColor::new(1, 2, 3);
        let a = StringStyle::new(c, 0, Some("MS Gothic"), &cfg);
        let b = StringStyle::new(c, 0, Some("ms gothic"), &cfg);
        let d = StringStyle::new(c, 1, Some("ms gothic"), &cfg);
        assert_eq!(a, b);
        assert_ne!(a, d);
    }

    #[test]
    fn empty_font_falls_back_to_config() {
        let cfg = ConsoleConfig::default();
        let s = StringStyle::new(cfg.fore_color, 0, Some(""), &cfg);
        assert_eq!(s.font_name.as_deref(), Some(cfg.font_name.as_str()));
        assert_eq!(s.button_color, cfg.focus_color);
        assert!(!s.color_changed);
        let h = StringStyle::with_color_state(c(), true, c(), 0, None, &cfg);
        assert!(h.color_changed);
        fn c() -> RgbColor {
            RgbColor::new(9, 9, 9)
        }
    }

    #[test]
    fn tooltip_defaults_and_serde() {
        let t = TooltipSettings::default();
        assert_eq!((t.delay_ms, t.duration_ms), (500, 0));
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<TooltipSettings>(&json).unwrap(), t);
        let cfg = ConsoleConfig::default();
        let json = serde_json::to_string(&cfg).unwrap();
        assert_eq!(serde_json::from_str::<ConsoleConfig>(&json).unwrap(), cfg);
    }
    #[test]
    fn mixed_number_units_and_limits() {
        let px = MixedNum::parse(" -50PX ").unwrap();
        assert_eq!(px, MixedNum { num: -50, is_px: true });
        assert_eq!(px.resolve_px(20), -50);
        let fractional = MixedNum::parse("-7").unwrap();
        assert_eq!(fractional.resolve_px(20), -1);
        assert_eq!(fractional.resolve_px_f32(20), -1.4);
        for raw in ["", "px", "12.5px", "2147483648", "aPX", "\u{ff11}\u{ff12}"] {
            assert!(MixedNum::parse(raw).is_err(), "{raw:?}");
        }
        for num in [i32::MIN, i32::MAX] {
            assert_eq!(MixedNum { num, is_px: false }.resolve_px(i32::MAX), num);
        }
    }

    #[test]
    fn box_sides_expansion_and_validation() {
        for (raw, expected) in [
            ("1", [1, 1, 1, 1]), ("1, 2", [1, 2, 1, 2]),
            ("1,2,3", [1, 2, 3, 2]), ("1,2,3,4", [1, 2, 3, 4]),
        ] {
            let b = BoxSides::parse_with(raw, MixedNum::parse).unwrap();
            assert_eq!([b.top, b.right, b.bottom, b.left].map(|n| n.num), expected);
        }
        for raw in ["", "1,", "1,2,3,4,5", "1,w"] {
            assert!(BoxSides::parse_with(raw, MixedNum::parse).is_err(), "{raw:?}");
        }
        let strings = BoxSides::parse_with("a, b", |s| Ok(s.to_owned())).unwrap();
        assert_eq!(strings.left, "b");
    }

    #[test]
    fn tooltip_extensions_default_for_legacy_json() {
        let mut old = serde_json::to_value(TooltipSettings::default()).unwrap();
        for key in ["custom", "font_name", "font_size", "format", "img_mode"] {
            old.as_object_mut().unwrap().remove(key);
        }
        assert_eq!(serde_json::from_value::<TooltipSettings>(old).unwrap(), TooltipSettings::default());
    }

}