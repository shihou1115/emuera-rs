//! Display model: `AConsoleDisplayPart` family, `ConsoleButtonString`, `ConsoleDisplayLine`.
//!
//! String indices (`str_len`, `divide_at`) count `char`s (C# counts UTF-16 units; they agree
//! for the BMP).

use crate::measure::StringMeasure;
use crate::style::{DivDisplayMode, MixedNum, StyledBoxModel};
use crate::style::{ConsoleConfig, DisplayLineAlignment, StringStyle, TooltipSettings};
use emuera_core::{RgbColor, ScriptPosition};
use serde::{Deserialize, Serialize};

/// `HtmlManager.GetColorToString`: `#RRGGBB`.
pub fn color_to_html_string(c: RgbColor) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Value delivered when a button is pressed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonValue {
    Int(i64),
    Str(String),
}

// ---------------------------------------------------------------------------
// ConsoleStyledString
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyledStringPart {
    pub text: String,
    pub style: StringStyle,
    /// `colorChanged`: `style.color_changed` or colour differs from the config fore colour.
    pub color_changed: bool,
    pub point_x: i32,
    pub width: i32,
    pub x_subpixel: f32,
    pub error: bool,
}

impl StyledStringPart {
    pub fn new(text: impl Into<String>, style: StringStyle, cfg: &ConsoleConfig) -> Self {
        let color_changed = style.color_changed || style.color != cfg.fore_color;
        Self {
            text: text.into(),
            style,
            color_changed,
            point_x: -1,
            width: -1,
            x_subpixel: 0.0,
            error: false,
        }
    }

    pub fn can_divide(&self) -> bool {
        true
    }

    /// Splits at char `index`; `self` keeps the front, the returned part holds the rest.
    /// `None` when `index` is 0, past the end, or the part is in error.
    pub fn divide_at(&mut self, index: usize) -> Option<Self> {
        let len = char_len(&self.text);
        if index == 0 || index > len || self.error {
            return None;
        }
        let byte = self
            .text
            .char_indices()
            .nth(index)
            .map_or(self.text.len(), |(b, _)| b);
        let tail = self.text.split_off(byte);
        Some(Self {
            text: tail,
            style: self.style.clone(),
            color_changed: self.color_changed,
            point_x: 0,
            width: 0,
            x_subpixel: self.x_subpixel,
            error: false,
        })
    }

    /// `DivideAt(index, sm)`: also re-measures both halves.
    pub fn divide_at_measured(
        &mut self,
        index: usize,
        measure: &dyn StringMeasure,
        cfg: &ConsoleConfig,
    ) -> Option<Self> {
        let sub = self.x_subpixel;
        let mut ret = self.divide_at(index)?;
        self.set_width(measure, cfg, sub);
        ret.set_width(measure, cfg, sub);
        Some(ret)
    }

    pub fn set_width(&mut self, measure: &dyn StringMeasure, cfg: &ConsoleConfig, sub_pixel: f32) {
        if self.error {
            self.width = 0;
            return;
        }
        self.width = measure.measure_text(
            &self.text,
            self.style.effective_font_name(cfg),
            self.style.effective_font_size(cfg),
            self.style.font_style,
        );
        self.x_subpixel = sub_pixel;
    }
}

// ---------------------------------------------------------------------------
// ConsoleImagePart
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImagePart {
    pub resource_name: String,
    pub button_resource_name: Option<String>,
    #[serde(default)]
    pub srcm: Option<String>,
    pub raw_height: i32,
    pub raw_width: i32,
    pub raw_ypos: i32,
    pub alt_text: String,
    pub top: i32,
    pub bottom: i32,
    pub point_x: i32,
    pub width: i32,
    pub x_subpixel: f32,
    /// No sprite available: the alt text is displayed (and measured) instead.
    pub missing: bool,
    pub dest_x: i32,
    pub dest_y: i32,
    #[serde(default)]
    pub dest_w: i32,
    pub dest_h: i32,
}

impl ImagePart {
    fn alt(res: &str, resb: Option<&str>, rh: i32, rw: i32, ry: i32) -> String {
        let mut s = format!("<img src='{}'", crate::html::escape(res));
        if let Some(b) = resb {
            s.push_str(&format!(" srcb='{}'", crate::html::escape(b)));
        }
        if rh != 0 {
            s.push_str(&format!(" height='{rh}'"));
        }
        if rw != 0 {
            s.push_str(&format!(" width='{rw}'"));
        }
        if ry != 0 {
            s.push_str(&format!(" ypos='{ry}'"));
        }
        s.push('>');
        s
    }

    /// Image whose sprite is not available (`cImage == null`): shows the alt text.
    pub fn new(
        resource_name: &str,
        button_resource_name: Option<&str>,
        raw_height: i32,
        raw_width: i32,
        raw_ypos: i32,
        cfg: &ConsoleConfig,
    ) -> Self {
        Self {
            resource_name: resource_name.to_string(),
            button_resource_name: button_resource_name.map(ToString::to_string),
            srcm: None,
            raw_height,
            raw_width,
            raw_ypos,
            alt_text: Self::alt(
                resource_name,
                button_resource_name,
                raw_height,
                raw_width,
                raw_ypos,
            ),
            top: 0,
            bottom: cfg.font_size,
            point_x: 0,
            width: 0,
            x_subpixel: 0.0,
            missing: true,
            dest_x: 0,
            dest_y: 0,
            dest_w: 0,
            dest_h: 0,
        }
    }

    /// Image with a known source size (`DestBaseSize`): computes geometry like the C# ctor.
    #[allow(clippy::too_many_arguments)]
    pub fn with_sprite_size(
        resource_name: &str,
        button_resource_name: Option<&str>,
        raw_height: i32,
        raw_width: i32,
        raw_ypos: i32,
        src_width: i32,
        src_height: i32,
        cfg: &ConsoleConfig,
    ) -> Self {
        Self::with_mixed_dims(
            resource_name, button_resource_name, None,
            [raw_height, raw_width, raw_ypos].map(|num| MixedNum { num, is_px: false }),
            Some((src_width, src_height)), cfg,
        )
    }

    pub(crate) fn with_mixed_dims(
        resource_name: &str,
        button_resource_name: Option<&str>,
        srcm: Option<String>,
        [raw_height, raw_width, raw_ypos]: [MixedNum; 3],
        source_size: Option<(i32, i32)>,
        cfg: &ConsoleConfig,
    ) -> Self {
        let mut p = Self::new(
            resource_name, button_resource_name, raw_height.num, raw_width.num, raw_ypos.num, cfg,
        );
        if srcm.is_some() || [raw_height, raw_width, raw_ypos].iter().any(|n| n.is_px) {
            let mut alt = format!("<img src='{}'", crate::html::escape(resource_name));
            for (key, value) in [("srcb", button_resource_name), ("srcm", srcm.as_deref())] {
                if let Some(value) = value {
                    alt.push_str(&format!(" {key}='{}'", crate::html::escape(value)));
                }
            }
            for (key, value) in [("height", raw_height), ("width", raw_width), ("ypos", raw_ypos)] {
                if value.num != 0 || value.is_px {
                    alt.push_str(&format!(" {key}='{value}'"));
                }
            }
            alt.push('>');
            p.alt_text = alt;
        }
        p.srcm = srcm;
        let Some((src_width, src_height)) = source_size.filter(|(_, h)| *h > 0) else {
            return p;
        };
        let fs = cfg.font_size;
        let mut height = if raw_height == MixedNum::default() { fs } else { raw_height.resolve_px(fs) };
        let (mut width, sub) = if raw_width == MixedNum::default() {
            let w = (i64::from(src_width) * i64::from(height) / i64::from(src_height))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            (w, (src_width as f32 * height as f32) / src_height as f32 - w as f32)
        } else {
            let w = raw_width.resolve_px(fs);
            (w, raw_width.resolve_px_f32(fs) - w as f32)
        };
        let top = raw_ypos.resolve_px(fs);
        p.dest_x = 0;
        p.dest_y = top;
        p.dest_w = width;
        p.dest_h = height;
        if width < 0 {
            width = width.saturating_abs();
            p.dest_x = width;
        }
        if height < 0 {
            p.dest_y = p.dest_y.saturating_sub(height);
            height = height.saturating_abs();
        }
        p.missing = false;
        p.width = width;
        p.x_subpixel = sub;
        p.top = top;
        p.bottom = top.saturating_add(height);
        p
    }

    pub fn set_width(&mut self, measure: &dyn StringMeasure, cfg: &ConsoleConfig, sub_pixel: f32) {
        if !self.missing {
            return;
        }
        self.width = measure.measure_text(&self.alt_text, &cfg.font_name, cfg.font_size, 0);
        self.x_subpixel = sub_pixel;
    }
}

// ---------------------------------------------------------------------------
// ConsoleShapePart
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShapeKind {
    Space,
    Rect,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapePart {
    pub kind: ShapeKind,
    pub params: Vec<i32>,
    pub color: RgbColor,
    pub button_color: RgbColor,
    pub color_changed: bool,
    pub alt_text: String,
    pub width_f: f32,
    pub rect_x: i32,
    pub rect_y: i32,
    pub rect_w: i32,
    pub rect_h: i32,
    pub top: i32,
    pub bottom: i32,
    pub point_x: i32,
    pub width: i32,
    pub x_subpixel: f32,
    pub visible: bool,
    /// `originalRectF.X` in pixels (rect shapes only).
    pub orig_x: f32,
}

impl ShapePart {
    /// `ConsoleShapePart.CreateShape`.
    pub fn create(
        shape_type: &str,
        params: &[i32],
        color: RgbColor,
        button_color: RgbColor,
        color_changed: bool,
        cfg: &ConsoleConfig,
    ) -> Self {
        let params: Vec<_> = params.iter().map(|&num| MixedNum { num, is_px: false }).collect();
        Self::create_mixed(shape_type, &params, color, button_color, color_changed, cfg)
    }

    pub(crate) fn create_mixed(
        shape_type: &str,
        params: &[MixedNum],
        color: RgbColor,
        button_color: RgbColor,
        color_changed: bool,
        cfg: &ConsoleConfig,
    ) -> Self {
        let ty = shape_type.to_lowercase();
        let color_changed = color_changed || color != cfg.fore_color;
        let list: Vec<String> = params.iter().map(ToString::to_string).collect();
        let mut alt = format!("<shape type='{}' param='{}'", crate::html::escape(&ty), list.join(", "));
        if color_changed {
            alt.push_str(&format!(" color='{}'", color_to_html_string(color)));
        }
        if button_color != cfg.focus_color {
            alt.push_str(&format!(" bcolor='{}'", color_to_html_string(button_color)));
        }
        alt.push('>');

        let line_height = cfg.font_size;
        let px: Vec<f32> = params
            .iter()
            .map(|p| p.resolve_px_f32(line_height))
            .collect();

        let mut part = Self {
            kind: ShapeKind::Error,
            params: params.iter().map(|p| p.num).collect(),
            color,
            button_color,
            color_changed,
            alt_text: alt,
            width_f: 0.0,
            rect_x: 0,
            rect_y: 0,
            rect_w: 0,
            rect_h: 0,
            top: 0,
            bottom: cfg.font_size,
            point_x: 0,
            width: 0,
            x_subpixel: 0.0,
            visible: false,
            orig_x: 0.0,
        };
        let lh = line_height as f32;
        match ty.as_str() {
            "space" if px.len() == 1 && px[0] >= 0.0 => {
                part.kind = ShapeKind::Space;
                part.width_f = px[0];
            }
            "rect" if px.len() == 1 && px[0] > 0.0 => part.init_rect(0.0, 0.0, px[0], lh, cfg),
            "rect" if px.len() == 4 && px[0] >= 0.0 && px[2] > 0.0 && px[3] > 0.0 => {
                part.init_rect(px[0], px[1], px[2], px[3], cfg);
            }
            _ => {}
        }
        part
    }

    fn init_rect(&mut self, x: f32, y: f32, w: f32, h: f32, cfg: &ConsoleConfig) {
        self.kind = ShapeKind::Rect;
        self.orig_x = x;
        self.width_f = x + w;
        self.rect_y = y as i32;
        self.rect_h = h as i32;
        if self.rect_h == 0 && h >= 0.001 {
            self.rect_h = 1;
        }
        self.top = self.rect_y.min(0);
        self.bottom = cfg.font_size.max(self.rect_y.saturating_add(self.rect_h));
    }

    pub fn set_width(&mut self, measure: &dyn StringMeasure, cfg: &ConsoleConfig, sub_pixel: f32) {
        match self.kind {
            ShapeKind::Space => {
                let w = sub_pixel + self.width_f;
                self.width = w as i32;
                self.x_subpixel = w - self.width as f32;
            }
            ShapeKind::Rect => {
                let w = sub_pixel + self.width_f;
                self.width = w as i32;
                self.x_subpixel = w - self.width as f32;
                self.rect_x = (sub_pixel + self.orig_x) as i32;
                self.rect_w = self.width - self.rect_x;
                self.rect_x = self.rect_x.saturating_add(cfg.drawing_param_shape_position_shift);
                self.visible = self.rect_x >= 0 && self.rect_w > 0;
            }
            ShapeKind::Error => {
                self.width =
                    measure.measure_text(&self.alt_text, &cfg.font_name, cfg.font_size, 0);
                self.x_subpixel = sub_pixel;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// DisplayPart
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DivPart {
    pub xpos: i32,
    pub ypos: i32,
    pub width: i32,
    pub height: i32,
    pub depth: i32,
    pub display: DivDisplayMode,
    pub box_model: StyledBoxModel,
    pub children: Vec<DisplayLine>,
    #[serde(default)]
    pub point_x: i32,
    /// VVII 版 Emuera.NET の `<div>` (中身をはみ出しても切り取らない)。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vvii: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DisplayPart {
    Text(StyledStringPart),
    Image(ImagePart),
    Shape(ShapePart),
    Div(DivPart),
}

impl DisplayPart {
    /// `Str.Length` of the C# part.
    pub fn str_len(&self) -> usize {
        match self {
            Self::Div(_) => 0,
            Self::Text(t) => char_len(&t.text),
            Self::Image(i) => {
                if i.missing {
                    char_len(&i.alt_text)
                } else {
                    0
                }
            }
            Self::Shape(s) => {
                if s.kind == ShapeKind::Error {
                    char_len(&s.alt_text)
                } else {
                    0
                }
            }
        }
    }

    pub fn can_divide(&self) -> bool {
        matches!(self, Self::Text(t) if t.can_divide())
    }

    pub fn point_x(&self) -> i32 {
        match self {
            Self::Text(t) => t.point_x,
            Self::Image(i) => i.point_x,
            Self::Shape(s) => s.point_x,
            Self::Div(d) => d.point_x,
        }
    }

    pub fn set_point_x(&mut self, x: i32) {
        match self {
            Self::Text(t) => t.point_x = x,
            Self::Image(i) => i.point_x = x,
            Self::Shape(s) => s.point_x = x,
            Self::Div(d) => d.point_x = x,
        }
    }

    pub fn width(&self) -> i32 {
        match self {
            Self::Text(t) => t.width,
            Self::Image(i) => i.width,
            Self::Shape(s) => s.width,
            Self::Div(_) => 0,
        }
    }

    pub fn x_subpixel(&self) -> f32 {
        match self {
            Self::Text(t) => t.x_subpixel,
            Self::Image(i) => i.x_subpixel,
            Self::Shape(s) => s.x_subpixel,
            Self::Div(_) => 0.0,
        }
    }

    pub fn set_width(&mut self, measure: &dyn StringMeasure, cfg: &ConsoleConfig, sub_pixel: f32) {
        match self {
            Self::Text(t) => t.set_width(measure, cfg, sub_pixel),
            Self::Image(i) => i.set_width(measure, cfg, sub_pixel),
            Self::Shape(s) => s.set_width(measure, cfg, sub_pixel),
            Self::Div(_) => {},
        }
    }

    pub fn top(&self) -> i32 {
        match self {
            Self::Text(_) => 0,
            Self::Image(i) => i.top,
            Self::Shape(s) => s.top,
            Self::Div(_) => 0,
        }
    }

    pub fn bottom(&self, cfg: &ConsoleConfig) -> i32 {
        match self {
            Self::Text(_) => cfg.font_size,
            Self::Image(i) => i.bottom,
            Self::Shape(s) => s.bottom,
            Self::Div(_) => cfg.font_size,
        }
    }

    pub fn error(&self) -> bool {
        matches!(self, Self::Text(t) if t.error)
    }

    /// `ToString()`: text for strings, alt text (HTML tag) for images/shapes.
    pub fn to_plain_text(&self) -> String {
        match self {
            Self::Text(t) => t.text.clone(),
            Self::Image(i) => i.alt_text.clone(),
            Self::Shape(s) => s.alt_text.clone(),
            Self::Div(d) => d.children.iter().map(DisplayLine::to_plain_text).collect(),
        }
    }

    pub fn alt_text(&self) -> &str {
        match self {
            Self::Text(t) => &t.text,
            Self::Image(i) => &i.alt_text,
            Self::Shape(s) => &s.alt_text,
            Self::Div(_) => "",
        }
    }
}

// ---------------------------------------------------------------------------
// ConsoleButtonString
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayButton {
    pub parts: Vec<DisplayPart>,
    pub is_button: bool,
    pub is_integer: bool,
    pub input_int: i64,
    pub input_str: Option<String>,
    pub point_x: i32,
    pub point_x_locked: bool,
    pub relative_point_x: i32,
    pub width: i32,
    pub x_subpixel: f32,
    pub generation: i64,
    pub title: Option<String>,
    pub err_pos: Option<ScriptPosition>,
}

impl DisplayButton {
    /// Plain (non-selectable) group of parts.
    pub fn new(parts: Vec<DisplayPart>) -> Self {
        Self {
            parts,
            is_button: false,
            is_integer: false,
            input_int: 0,
            input_str: None,
            point_x: -1,
            point_x_locked: false,
            relative_point_x: 0,
            width: -1,
            x_subpixel: 0.0,
            generation: 0,
            title: None,
            err_pos: None,
        }
    }

    pub fn new_int(parts: Vec<DisplayPart>, input: i64, generation: i64) -> Self {
        Self {
            is_button: true,
            is_integer: true,
            input_int: input,
            input_str: Some(input.to_string()),
            generation,
            ..Self::new(parts)
        }
    }

    pub fn new_str(parts: Vec<DisplayPart>, input: impl Into<String>, generation: i64) -> Self {
        Self {
            is_button: true,
            input_str: Some(input.into()),
            generation,
            ..Self::new(parts)
        }
    }

    pub fn new_int_str(
        parts: Vec<DisplayPart>,
        input: i64,
        input_str: impl Into<String>,
        generation: i64,
    ) -> Self {
        Self {
            is_button: true,
            is_integer: true,
            input_int: input,
            input_str: Some(input_str.into()),
            generation,
            ..Self::new(parts)
        }
    }

    pub fn new_err(
        parts: Vec<DisplayPart>,
        input: impl Into<String>,
        generation: i64,
        pos: ScriptPosition,
    ) -> Self {
        Self {
            err_pos: Some(pos),
            ..Self::new_str(parts, input, generation)
        }
    }

    pub fn lock_point_x(&mut self, rel_px: i32, cfg: &ConsoleConfig) {
        let px = (i64::from(rel_px) * i64::from(cfg.font_size) / 100)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        self.point_x = px;
        self.x_subpixel = (f64::from(rel_px) * f64::from(cfg.font_size) / 100.0 - f64::from(px)) as f32;
        self.point_x_locked = true;
        self.relative_point_x = rel_px;
    }

    pub fn calc_width(&mut self, measure: &dyn StringMeasure, cfg: &ConsoleConfig, subpixel: f32) {
        self.width = -1;
        let mut sub = subpixel;
        if !self.parts.is_empty() {
            self.width = 0;
            for p in &mut self.parts {
                if matches!(p, DisplayPart::Div(_)) {
                    continue;
                }
                if p.width() <= 0 {
                    p.set_width(measure, cfg, sub);
                }
                self.width += p.width();
                sub = p.x_subpixel();
            }
            if self.width <= 0 {
                self.width = -1;
            }
        }
        self.x_subpixel = sub;
    }

    /// Call [`Self::calc_width`] first.
    pub fn calc_point_x(&mut self, pointx: i32) {
        let mut px = pointx;
        if self.point_x_locked {
            px = self.point_x;
        } else {
            self.point_x = px;
        }
        for p in &mut self.parts {
            p.set_point_x(px);
            px += p.width();
        }
        if let (Some(first), Some(last)) = (self.parts.first(), self.parts.last()) {
            self.point_x = first.point_x();
            self.width = last.point_x() + last.width() - self.point_x;
        }
    }

    pub fn shift_position_x(&mut self, shift_x: i32) {
        self.point_x += shift_x;
        for p in &mut self.parts {
            let x = p.point_x();
            p.set_point_x(x + shift_x);
        }
    }

    /// Splits at char `div_index` (counted over all parts). `None` when nothing follows the
    /// split, the index is `<= 0`, or it falls inside an indivisible part (C# throws there).
    pub fn divide_at(
        &mut self,
        div_index: usize,
        measure: &dyn StringMeasure,
        cfg: &ConsoleConfig,
    ) -> Option<DisplayButton> {
        if div_index == 0 {
            return None;
        }
        let mut index = 0usize;
        let mut found: Option<(usize, usize, bool)> = None;
        for (i, p) in self.parts.iter().enumerate() {
            let len = p.str_len();
            if div_index < index + len {
                found = Some((i, div_index - index, true));
                break;
            }
            if div_index == index + len {
                found = Some((i, 0, false));
                break;
            }
            index += len;
        }
        let (i, offset, inside) = found?;
        let mut head: Vec<DisplayPart>;
        let mut tail: Vec<DisplayPart>;
        if inside {
            if !self.parts[i].can_divide() {
                return None;
            }
            let rest = self.parts.split_off(i + 1);
            let mut cur = self.parts.pop()?;
            head = std::mem::take(&mut self.parts);
            tail = Vec::new();
            if let DisplayPart::Text(t) = &mut cur
                && let Some(new_part) = t.divide_at_measured(offset, measure, cfg)
            {
                head.push(cur);
                tail.push(DisplayPart::Text(new_part));
            } else {
                head.push(cur);
            }
            tail.extend(rest);
        } else {
            tail = self.parts.split_off(i + 1);
            head = std::mem::take(&mut self.parts);
        }
        if tail.is_empty() {
            self.parts = head;
            return None;
        }
        self.parts = head;
        let mut ret = DisplayButton {
            parts: tail,
            is_button: self.is_button,
            is_integer: self.is_integer,
            input_int: self.input_int,
            input_str: self.input_str.clone(),
            generation: self.generation,
            err_pos: self.err_pos.clone(),
            title: self.title.clone(),
            ..DisplayButton::new(Vec::new())
        };
        let sub = self.x_subpixel;
        self.calc_width(measure, cfg, sub);
        ret.calc_width(measure, cfg, 0.0);
        self.calc_point_x(self.point_x);
        ret.calc_point_x(self.point_x + self.width);
        Some(ret)
    }

    pub fn to_plain_text(&self) -> String {
        self.parts.iter().map(DisplayPart::to_plain_text).collect()
    }
}

// ---------------------------------------------------------------------------
// ConsoleDisplayLine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayLine {
    pub line_no: i32,
    /// Source HTML for the first physical line of an HTML_PRINT logical line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_html: Option<String>,
    /// First display line of a logical line (wrapped continuations are `false`).
    pub is_logical_line: bool,
    pub is_temporary: bool,
    pub align: DisplayLineAlignment,
    pub aligned: bool,
    pub buttons: Vec<DisplayButton>,
}

impl DisplayLine {
    pub fn new(buttons: Vec<DisplayButton>, is_logical_line: bool, is_temporary: bool) -> Self {
        Self {
            line_no: -1,
            raw_html: None,
            is_logical_line,
            is_temporary,
            align: DisplayLineAlignment::Left,
            aligned: false,
            buttons,
        }
    }

    /// One-shot alignment (further calls are ignored), moving buttons horizontally.
    pub fn set_alignment(&mut self, align: DisplayLineAlignment, cfg: &ConsoleConfig) {
        if self.aligned {
            return;
        }
        self.aligned = true;
        self.align = align;
        if self.buttons.is_empty() {
            return;
        }
        let width: i32 = self.buttons.iter().map(|b| b.width).sum();
        let point_x = self.buttons[0].point_x;
        let move_to = match align {
            DisplayLineAlignment::Left => {
                if self.is_logical_line {
                    return;
                }
                0
            }
            DisplayLineAlignment::Center => cfg.window_x / 2 - width / 2,
            DisplayLineAlignment::Right => cfg.window_x - width,
        };
        let shift = move_to - point_x;
        if shift != 0 {
            self.shift_position_x(shift);
        }
    }

    pub fn shift_position_x(&mut self, shift_x: i32) {
        for b in &mut self.buttons {
            b.shift_position_x(shift_x);
        }
    }

    pub fn to_plain_text(&self) -> String {
        self.buttons.iter().map(DisplayButton::to_plain_text).collect()
    }
}

// ---------------------------------------------------------------------------
// Front-end events
// ---------------------------------------------------------------------------

/// Resolves sprite names to their source pixel size (`ConsoleImagePart` ctor `cImage`).
pub trait SpriteLookup {
    fn sprite_size(&self, name: &str) -> Option<(i32, i32)>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CbgLayerKind {
    Sprite {
        name: String,
        button_name: Option<String>,
    },
    Graphics {
        id: i32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CbgLayerView {
    pub kind: CbgLayerKind,
    pub x: i32,
    pub y: i32,
    #[serde(default)]
    pub dest_base_pos: (i32, i32),
    pub zdepth: i32,
    pub is_button: bool,
    pub button_value: i32,
    pub tooltip: Option<String>,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CbgViewSnapshot {
    pub layers: Vec<CbgLayerView>,
    pub has_button_map: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundImageLayer {
    pub sprite_name: String,
    pub depth: i64,
    pub opacity: f32,
}

pub use emuera_core::SoundCommand;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FrontendEvent {
    Sound(SoundCommand),
    /// EM+EE MOVETEXTBOX `[x, y, width]` (bottom-left origin) or RESUMETEXTBOX (`None`).
    MoveTextBox(Option<[i64; 3]>),
    SetTextBox(String),
    UpdateBgImages(Vec<BackgroundImageLayer>),
    UpdateHtmlIsland(Vec<DisplayLine>),
    PendingLine(Option<DisplayLine>),
    PrintLines(Vec<DisplayLine>),
    ClearLines(usize),
    ClearDisplay,
    ReuseLastLine(DisplayLine),
    SetTitle(String),
    SetBgColor(RgbColor),
    SetTooltipStyle(TooltipSettings),
    DebugPrint(String),
    DebugClear,
    UpdateCbg(CbgViewSnapshot),
    SetAnimeTimer(i32),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::MonospaceStringMeasure;

    fn cfg() -> ConsoleConfig {
        ConsoleConfig {
            font_size: 20,
            window_x: 400,
            ..ConsoleConfig::default()
        }
    }

    fn text(s: &str, cfg: &ConsoleConfig) -> DisplayPart {
        DisplayPart::Text(StyledStringPart::new(s, StringStyle::from_config(cfg), cfg))
    }

    #[test]
    fn styled_string_divides_by_char() {
        let cfg = cfg();
        let m = MonospaceStringMeasure::default();
        let mut s = StyledStringPart::new("abあい", StringStyle::from_config(&cfg), &cfg);
        assert!(s.can_divide());
        assert!(s.divide_at(0).is_none());
        assert!(s.divide_at(9).is_none());
        let tail = s.divide_at_measured(3, &m, &cfg).unwrap();
        assert_eq!(s.text, "abあ");
        assert_eq!(tail.text, "い");
        assert_eq!(s.width, 10 + 10 + 20);
        assert_eq!(tail.width, 20);
        assert!(!s.color_changed);
    }

    #[test]
    fn color_change_detected_from_fore_color() {
        let cfg = cfg();
        let style = StringStyle::new(RgbColor::new(1, 2, 3), 0, None, &cfg);
        assert!(StyledStringPart::new("x", style, &cfg).color_changed);
    }

    #[test]
    fn shape_space_and_rect() {
        let cfg = cfg();
        let m = MonospaceStringMeasure::default();
        let c = cfg.fore_color;
        let b = cfg.focus_color;
        let mut sp = ShapePart::create("SPACE", &[250], c, b, false, &cfg);
        assert_eq!(sp.kind, ShapeKind::Space);
        assert_eq!(sp.alt_text, "<shape type='space' param='250'>");
        sp.set_width(&m, &cfg, 0.5);
        assert_eq!(sp.width, 50);
        assert!((sp.x_subpixel - 0.5).abs() < 1e-4);

        let mut r = ShapePart::create("rect", &[0, 0, 100, 50], c, b, false, &cfg);
        assert_eq!(r.kind, ShapeKind::Rect);
        assert_eq!(r.width_f, 20.0);
        assert_eq!((r.rect_y, r.rect_h), (0, 10));
        assert_eq!((r.top, r.bottom), (0, 20));
        r.set_width(&m, &cfg, 0.0);
        assert_eq!((r.width, r.rect_x, r.rect_w), (20, cfg.drawing_param_shape_position_shift, 20));
        assert!(r.visible);

        let red = RgbColor::new(255, 0, 0);
        let e = ShapePart::create("polygon", &[1, 2], red, RgbColor::new(0, 0, 1), false, &cfg);
        assert_eq!(e.kind, ShapeKind::Error);
        assert_eq!(
            e.alt_text,
            "<shape type='polygon' param='1, 2' color='#FF0000' bcolor='#000001'>"
        );
        let bad = ShapePart::create("rect", &[-5], c, b, false, &cfg);
        assert_eq!(bad.kind, ShapeKind::Error);
    }

    #[test]
    fn image_alt_and_geometry() {
        let cfg = cfg();
        let img = ImagePart::new("a", Some("b"), 150, 0, -10, &cfg);
        assert_eq!(img.alt_text, "<img src='a' srcb='b' height='150' ypos='-10'>");
        assert!(img.missing);
        let p = DisplayPart::Image(img);
        assert_eq!(p.str_len(), p.alt_text().chars().count());
        let g = ImagePart::with_sprite_size("a", None, 0, 0, 0, 40, 10, &cfg);
        assert!(!g.missing);
        assert_eq!((g.width, g.top, g.bottom), (80, 0, 20));
        assert_eq!(DisplayPart::Image(g).str_len(), 0);
    }

    #[test]
    fn button_divide_and_positions() {
        let cfg = cfg();
        let m = MonospaceStringMeasure::default();
        let parts = vec![text("ab", &cfg), text("cd", &cfg)];
        let mut b = DisplayButton::new_int(parts, 7, 3);
        b.calc_width(&m, &cfg, 0.0);
        b.calc_point_x(0);
        assert_eq!(b.width, 40);
        assert_eq!(b.input_str.as_deref(), Some("7"));
        let tail = b.divide_at(3, &m, &cfg).unwrap();
        assert_eq!(b.to_plain_text(), "abc");
        assert_eq!(tail.to_plain_text(), "d");
        assert_eq!(b.width, 30);
        assert_eq!(tail.point_x, 30);
        assert_eq!((tail.input_int, tail.generation, tail.is_button), (7, 3, true));
        assert!(b.divide_at(0, &m, &cfg).is_none());
        assert!(b.divide_at(3, &m, &cfg).is_none());
    }

    #[test]
    fn button_divide_on_part_boundary_and_lock() {
        let cfg = cfg();
        let m = MonospaceStringMeasure::default();
        let mut b = DisplayButton::new(vec![text("ab", &cfg), text("cd", &cfg)]);
        b.calc_width(&m, &cfg, 0.0);
        b.calc_point_x(0);
        let tail = b.divide_at(2, &m, &cfg).unwrap();
        assert_eq!(b.to_plain_text(), "ab");
        assert_eq!(tail.to_plain_text(), "cd");
        b.lock_point_x(150, &cfg);
        assert_eq!((b.point_x, b.relative_point_x, b.point_x_locked), (30, 150, true));
        b.calc_point_x(0);
        assert_eq!(b.parts[0].point_x(), 30);
    }

    #[test]
    fn line_alignment_is_one_shot() {
        let cfg = cfg();
        let m = MonospaceStringMeasure::default();
        let mut b = DisplayButton::new(vec![text("abcd", &cfg)]);
        b.calc_width(&m, &cfg, 0.0);
        b.calc_point_x(0);
        let mut line = DisplayLine::new(vec![b], true, false);
        line.set_alignment(DisplayLineAlignment::Right, &cfg);
        assert_eq!(line.buttons[0].point_x, 400 - 40);
        assert_eq!(line.buttons[0].parts[0].point_x(), 360);
        line.set_alignment(DisplayLineAlignment::Left, &cfg);
        assert_eq!(line.align, DisplayLineAlignment::Right);
        assert_eq!(line.to_plain_text(), "abcd");
    }

    #[test]
    fn display_types_serde_roundtrip() {
        let cfg = cfg();
        let m = MonospaceStringMeasure::default();
        let mut b = DisplayButton::new_str(vec![text("x", &cfg)], "go", 1);
        b.calc_width(&m, &cfg, 0.0);
        let line = DisplayLine::new(vec![b], true, false);
        let ev = FrontendEvent::PrintLines(vec![line]);
        let json = serde_json::to_string(&ev).unwrap();
        assert_eq!(serde_json::from_str::<FrontendEvent>(&json).unwrap(), ev);
        let v = ButtonValue::Str("a".into());
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<ButtonValue>(&json).unwrap(), v);
    }
}
