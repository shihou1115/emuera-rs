//! Print buffering and display line layout (C# PrintStringBuffer).

use crate::button_parser;
use crate::measure::StringMeasure;
use crate::parts::{DisplayButton, DisplayLine, DisplayPart, ShapeKind, StyledStringPart};
use crate::style::{ConsoleConfig, StringStyle};
use emuera_core::ScriptPosition;
use std::collections::VecDeque;

const MAX_BUFFER_LENGTH: usize = 2000;
const TRUNCATION_WARNING: &str = "※※※バッファーの文字数が2000字(全角1000字)を超えています。これ以降は表示できません※※※";

/// Accumulates parts/buttons until a flush turns them into display lines.
#[derive(Debug, Clone)]
pub struct PrintStringBuffer {
    cfg: ConsoleConfig,
    builder: String,
    builder_style: StringStyle,
    parts: Vec<DisplayPart>,
    buttons: Vec<Option<DisplayButton>>,
    pending_generation: i64,
}

impl PrintStringBuffer {
    pub fn new(cfg: ConsoleConfig) -> Self {
        let builder_style = StringStyle::from_config(&cfg);
        Self {
            cfg,
            builder: String::new(),
            builder_style,
            parts: Vec::new(),
            buttons: Vec::new(),
            pending_generation: 0,
        }
    }

    pub fn set_config(&mut self, cfg: ConsoleConfig) {
        self.cfg = cfg;
    }

    /// Buffered text length of committed parts (`m_stringList`), excluding the active run.
    pub fn buffer_str_len(&self) -> usize {
        self.parts
            .iter()
            .map(|part| match part {
                DisplayPart::Text(text) => text.text.encode_utf16().count(),
                _ => 1,
            })
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.buttons.is_empty() && self.builder.is_empty() && self.parts.is_empty()
    }

    pub fn append_part(&mut self, part: DisplayPart) {
        self.flush_builder();
        self.parts.push(part);
    }

    pub fn append_text(
        &mut self,
        text: &str,
        style: StringStyle,
        force_button: bool,
        generation: i64,
    ) {
        self.pending_generation = generation;
        if self.buffer_str_len() > MAX_BUFFER_LENGTH {
            return;
        }
        if force_button {
            self.flush_parts_to_buttons(generation);
        }
        if self.builder.is_empty() || self.builder_style == style {
            let builder_len = self.builder.encode_utf16().count();
            if builder_len > MAX_BUFFER_LENGTH {
                return;
            }
            let text_len = text.encode_utf16().count();
            if builder_len + text_len > MAX_BUFFER_LENGTH {
                let prefix = utf16_prefix(text, MAX_BUFFER_LENGTH - builder_len);
                self.builder.push_str(prefix);
                self.builder.push_str(TRUNCATION_WARNING);
            } else {
                self.builder.push_str(text);
            }
            self.builder_style = style;
        } else {
            self.flush_builder();
            self.builder.push_str(text);
            self.builder_style = style;
        }
        if force_button {
            self.flush_parts_to_buttons(generation);
        }
    }

    fn flush_builder(&mut self) {
        if !self.builder.is_empty() {
            let text = std::mem::take(&mut self.builder);
            let style = self.builder_style.clone();
            self.parts
                .push(DisplayPart::Text(StyledStringPart::new(text, style, &self.cfg)));
        }
    }

    /// `HTML_PRINT str, <non-zero>` (EM+EE `Html2ButtonList` → `AppendButton`, VVII
    /// `lineEnd == false`): HTML buttons join the pending line instead of ending it.
    /// `None` entries are `<br>` line breaks, like `AppendButton(null)`.
    pub fn append_buttons(&mut self, buttons: Vec<Option<DisplayButton>>, generation: i64) {
        self.pending_generation = generation;
        self.flush_parts_to_buttons(generation);
        self.buttons.extend(buttons);
    }

    pub fn append_button_int(
        &mut self,
        text: &str,
        value: i64,
        style: StringStyle,
        generation: i64,
    ) {
        self.pending_generation = generation;
        self.flush_parts_to_buttons(generation);
        let part = DisplayPart::Text(StyledStringPart::new(text, style, &self.cfg));
        self.buttons
            .push(Some(DisplayButton::new_int(vec![part], value, generation)));
    }

    pub fn append_button_str(
        &mut self,
        text: &str,
        value: &str,
        style: StringStyle,
        generation: i64,
    ) {
        self.pending_generation = generation;
        self.flush_parts_to_buttons(generation);
        let part = DisplayPart::Text(StyledStringPart::new(text, style, &self.cfg));
        self.buttons
            .push(Some(DisplayButton::new_str(vec![part], value, generation)));
    }

    pub fn append_plain_text(&mut self, text: &str, style: StringStyle) {
        self.flush_parts_to_buttons(self.pending_generation);
        let part = DisplayPart::Text(StyledStringPart::new(text, style, &self.cfg));
        self.buttons.push(Some(DisplayButton::new(vec![part])));
    }

    pub fn append_and_flush_err_button(
        &mut self,
        text: &str,
        style: StringStyle,
        pos: ScriptPosition,
        generation: i64,
    ) {
        self.pending_generation = generation;
        self.flush_parts_to_buttons(generation);
        let part = DisplayPart::Text(StyledStringPart::new(text, style, &self.cfg));
        self.buttons.push(Some(DisplayButton::new_err(
            vec![part],
            text,
            generation,
            pos,
        )));
    }

    pub fn to_plain_text(&self) -> String {
        let mut text: String = self
            .buttons
            .iter()
            .flatten()
            .map(DisplayButton::to_plain_text)
            .collect();
        text.extend(self.parts.iter().map(DisplayPart::to_plain_text));
        text.push_str(&self.builder);
        text
    }

    /// Flushes everything onto a single (unwrapped) line.
    pub fn flush_single_line(
        &mut self,
        measure: &dyn StringMeasure,
        temporary: bool,
    ) -> Vec<DisplayLine> {
        self.flush(measure, true, temporary)
    }

    /// Flushes into display lines; empty buffer yields no lines.
    pub fn flush(
        &mut self,
        measure: &dyn StringMeasure,
        nobr: bool,
        temporary: bool,
    ) -> Vec<DisplayLine> {
        self.flush_parts_to_buttons(self.pending_generation);
        let buttons = std::mem::take(&mut self.buttons);
        buttons_to_display_lines(buttons, measure, &self.cfg, nobr, temporary)
    }

    fn flush_parts_to_buttons(&mut self, generation: i64) {
        self.flush_builder();
        if self.parts.is_empty() {
            return;
        }
        let parts = std::mem::take(&mut self.parts);
        let joined: String = parts.iter().map(part_str).collect();
        let primitives = button_parser::split_button(&joined);
        if primitives.len() == 1 {
            let button = if primitives[0].can_select {
                DisplayButton::new_int(parts, primitives[0].input, generation)
            } else {
                DisplayButton::new(parts)
            };
            self.buttons.push(Some(button));
            return;
        }
        let mut queue: VecDeque<DisplayPart> = parts.into();
        let mut css_start_char = 0usize;
        let mut button_end_char = 0usize;
        for primitive in primitives {
            button_end_char += primitive.text.chars().count();
            let mut button_parts = Vec::new();
            while let Some(mut part) = queue.pop_front() {
                let part_len = part.str_len();
                if css_start_char + part_len >= button_end_char {
                    let used = button_end_char - css_start_char;
                    if used > 0
                        && used < part_len
                        && part.can_divide()
                        && let DisplayPart::Text(text) = &mut part
                        && let Some(tail) = text.divide_at(used)
                    {
                        queue.push_front(DisplayPart::Text(tail));
                    }
                    css_start_char += part.str_len();
                    button_parts.push(part);
                    break;
                }
                css_start_char += part_len;
                button_parts.push(part);
            }
            let button = if primitive.can_select {
                DisplayButton::new_int(button_parts, primitive.input, generation)
            } else {
                DisplayButton::new(button_parts)
            };
            self.buttons.push(Some(button));
        }
        if !queue.is_empty() {
            self.buttons
                .push(Some(DisplayButton::new(queue.into_iter().collect())));
        }
    }
}

fn part_str(part: &DisplayPart) -> &str {
    match part {
        DisplayPart::Text(text) => &text.text,
        DisplayPart::Image(image) if image.missing => &image.alt_text,
        DisplayPart::Shape(shape) if shape.kind == ShapeKind::Error => &shape.alt_text,
        DisplayPart::Image(_) | DisplayPart::Shape(_) | DisplayPart::Div(_) => "",
    }
}

fn utf16_prefix(text: &str, max_units: usize) -> &str {
    let mut used = 0usize;
    for (index, ch) in text.char_indices() {
        let len = ch.len_utf16();
        if used + len > max_units {
            return &text[..index];
        }
        used += len;
    }
    text
}

/// Measures and wraps buttons, respecting explicit line breaks and locked positions.
pub fn buttons_to_display_lines(
    buttons: Vec<Option<DisplayButton>>,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    nobr: bool,
    temporary: bool,
) -> Vec<DisplayLine> {
    let limit = if cfg.drawable_width > 0 {
        cfg.drawable_width
    } else {
        cfg.window_x
    };
    let mut lines = Vec::new();
    let mut line = Vec::new();
    let mut logical = true;
    let mut x = 0;
    let mut subpixel = 0.5;
    let mut reposition = false;
    for item in buttons {
        let Some(mut button) = item else {
            lines.push(DisplayLine::new(std::mem::take(&mut line), logical, temporary));
            logical = true;
            x = 0;
            reposition = false;
            continue;
        };
        button.calc_width(measure, cfg, subpixel);
        subpixel = button.x_subpixel;
        loop {
            button.calc_point_x(x);
            if nobr || button.point_x + button.width <= limit {
                break;
            }
            let may_split = !cfg.button_wrap
                || line.is_empty()
                || (!button.is_button && !cfg.compati_linefeed_as_1739);
            if may_split {
                let index = divide_index(&button, measure, cfg, limit);
                if index > 0 {
                    if let Some(tail) = button.divide_at(index, measure, cfg) {
                        line.push(button);
                        button = tail;
                    } else {
                        break;
                    }
                } else if line.is_empty() {
                    break;
                }
            }
            lines.push(DisplayLine::new(std::mem::take(&mut line), logical, temporary));
            logical = false;
            x = 0;
            reposition = true;
        }
        x = if reposition { x } else { button.point_x } + button.width;
        line.push(button);
    }
    if !line.is_empty() {
        lines.push(DisplayLine::new(line, logical, temporary));
    }
    lines
}

fn divide_index(
    button: &DisplayButton,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    limit: i32,
) -> usize {
    let mut index = 0;
    let mut point_x = button.point_x;
    let mut seen_fitting_part = false;
    for part in &button.parts {
        if point_x.saturating_add(part.width()) <= limit {
            index += part.str_len();
            point_x = point_x.saturating_add(part.width());
            seen_fitting_part = true;
            continue;
        }
        if let DisplayPart::Text(text) = part
            && !text.error
        {
            for (byte, _) in text.text.char_indices().skip(1) {
                if measure.measure_text(
                    &text.text[..byte],
                    text.style.effective_font_name(cfg),
                    text.style.effective_font_size(cfg),
                    text.style.font_style,
                ) > limit.saturating_sub(part.point_x()) {
                    break;
                }
                index += 1;
            }
            break;
        }
        if seen_fitting_part {
            break;
        }
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::MonospaceStringMeasure;
    use emuera_core::RgbColor;

    fn config() -> ConsoleConfig {
        ConsoleConfig {
            font_size: 20,
            drawable_width: 40,
            ..ConsoleConfig::default()
        }
    }

    fn button(text: &str, cfg: &ConsoleConfig, selectable: bool) -> DisplayButton {
        let parts = vec![DisplayPart::Text(StyledStringPart::new(
            text, StringStyle::from_config(cfg), cfg,
        ))];
        if selectable {
            DisplayButton::new_int(parts, 7, 2)
        } else {
            DisplayButton::new(parts)
        }
    }

    fn texts(lines: &[DisplayLine]) -> Vec<String> {
        lines.iter().map(DisplayLine::to_plain_text).collect()
    }

    #[test]
    fn caps_same_style_run_and_resets_on_style_change() {
        let cfg = config();
        let style = StringStyle::from_config(&cfg);
        let mut buffer = PrintStringBuffer::new(cfg.clone());
        buffer.append_text(&"a".repeat(1998), style.clone(), false, 0);
        buffer.append_text("😀z", style.clone(), false, 0);
        buffer.append_text("ignored", style, false, 0);
        assert_eq!(
            buffer.to_plain_text(),
            format!("{}😀{TRUNCATION_WARNING}", "a".repeat(1998))
        );

        let mut mixed = PrintStringBuffer::new(cfg.clone());
        let first_style = StringStyle::from_config(&cfg);
        let second_style = StringStyle::new(RgbColor::new(255, 0, 0), 0, None, &cfg);
        mixed.append_text(&"x".repeat(1990), first_style, false, 0);
        mixed.append_text(&"y".repeat(50), second_style, false, 0);
        assert_eq!(mixed.to_plain_text().encode_utf16().count(), 2040);
    }

    #[test]
    fn splits_buttons_across_styled_segments_and_isolates_plain_text() {
        let cfg = config();
        let s1 = StringStyle::from_config(&cfg);
        let s2 = StringStyle::new(RgbColor::new(10, 20, 30), 0, None, &cfg);
        let mut buffer = PrintStringBuffer::new(cfg);
        buffer.append_text("[0] ", s1.clone(), false, 10);
        buffer.append_text("Name", s2, false, 10);
        let lines = buffer.flush_single_line(&MonospaceStringMeasure::default(), false);
        assert_eq!(lines[0].buttons.len(), 1);
        let btn = &lines[0].buttons[0];
        assert!(btn.is_button && btn.is_integer);
        assert_eq!((btn.input_int, btn.generation), (0, 10));
        assert_eq!(btn.parts.len(), 2);
        assert_eq!(btn.to_plain_text(), "[0] Name");

        let mut split_across = PrintStringBuffer::new(config());
        split_across.append_text("[1] ", s1.clone(), false, 4);
        split_across.append_text("Sword", s1.clone(), false, 4);
        split_across.append_plain_text("  note", s1.clone());
        split_across.append_text("[2] Shield", s1, false, 4);
        let lines = split_across.flush_single_line(&MonospaceStringMeasure::default(), false);
        let b = &lines[0].buttons;
        assert_eq!(b.len(), 3);
        assert!((b[0].is_button, b[0].input_int, b[0].generation) == (true, 1, 4));
        assert_eq!(b[0].to_plain_text(), "[1] Sword");
        assert!(!b[1].is_button && b[1].to_plain_text() == "  note");
        assert!((b[2].is_button, b[2].input_int, b[2].generation) == (true, 2, 4));
        assert_eq!(b[2].to_plain_text(), "[2] Shield");
    }

    #[test]
    fn parses_buttons_tracks_generation_and_preserves_order() {
        let cfg = config();
        let style = StringStyle::from_config(&cfg);
        let mut buffer = PrintStringBuffer::new(cfg);
        buffer.append_plain_text("before", style.clone());
        buffer.append_text(" [1] a [2] b", style.clone(), false, 10);
        buffer.append_text(" after", style, true, 10);
        assert_eq!(buffer.to_plain_text(), "before [1] a [2] b after");
        let lines = buffer.flush_single_line(&MonospaceStringMeasure::default(), true);
        let buttons = &lines[0].buttons;
        assert!(!buttons[0].is_button);
        assert_eq!((buttons[2].input_int, buttons[2].generation), (1, 10));
        assert_eq!((buttons[3].input_int, buttons[3].generation), (2, 10));
        assert!(!buttons[4].is_button);
        assert!(buffer.is_empty());
    }

    #[test]
    fn wraps_buttons_and_honors_legacy_plain_wrapping() {
        let mut cfg = config();
        let measure = MonospaceStringMeasure::default();
        for (wrap, legacy, selectable, expected) in [
            (false, false, true, ["abcd", "ef"]),
            (true, false, true, ["abc", "def"]),
            (true, false, false, ["abcd", "ef"]),
            (true, true, false, ["abc", "def"]),
        ] {
            cfg.button_wrap = wrap;
            cfg.compati_linefeed_as_1739 = legacy;
            let lines = buttons_to_display_lines(
                vec![Some(button("abc", &cfg, false)), Some(button("def", &cfg, selectable))],
                &measure, &cfg, false, false,
            );
            assert_eq!(texts(&lines), expected);
            assert!(lines[0].is_logical_line);
            assert!(!lines[1].is_logical_line);
            if selectable {
                assert_eq!(lines[1].buttons[0].generation, 2);
            }
        }
    }

    #[test]
    fn explicit_breaks_restart_logical_lines_and_preserve_empty_lines() {
        let cfg = config();
        let measure = MonospaceStringMeasure::default();
        for nobr in [false, true] {
            let lines = buttons_to_display_lines(
                vec![Some(button("abcde", &cfg, true)), None, None, Some(button("x", &cfg, false))],
                &measure, &cfg, nobr, true,
            );
            let expected = if nobr { vec!["abcde", "", "x"] } else { vec!["abcd", "e", "", "x"] };
            assert_eq!(texts(&lines), expected);
            assert!(lines.iter().all(|line| line.is_temporary));
            assert!(lines[0].is_logical_line);
            assert_eq!(lines[1].is_logical_line, nobr);
            assert!(lines[lines.len() - 2..].iter().all(|line| line.is_logical_line));
            assert_eq!(lines.last().unwrap().buttons[0].point_x, 0);
        }
    }

    #[test]
    fn preserves_locked_position_when_wrapping_with_window_fallback() {
        let mut cfg = config();
        cfg.drawable_width = 0;
        cfg.window_x = 40;
        cfg.button_wrap = true;
        let mut locked = button("ab", &cfg, true);
        locked.lock_point_x(150, &cfg);
        let lines = buttons_to_display_lines(
            vec![Some(button("x", &cfg, false)), Some(locked)],
            &MonospaceStringMeasure::default(), &cfg, false, false,
        );
        assert_eq!(texts(&lines), ["x", "a", "b"]);
        assert!(lines[1].buttons[0].point_x_locked);
        assert_eq!(lines[1].buttons[0].point_x, 30);
        assert_eq!(lines[2].buttons[0].point_x, 0);
    }

    #[test]
    fn wave_dash_u301c_separates_adjacent_buttons_without_overlap() {
        let cfg = ConsoleConfig {
            font_size: 18,
            drawable_width: 1080,
            window_x: 1080,
            ..ConsoleConfig::default()
        };
        let style = StringStyle::from_config(&cfg);
        let measure = MonospaceStringMeasure::default();
        let mut buffer = PrintStringBuffer::new(cfg.clone());
        buffer.append_text("[121]\u{301C}[123] 顔ぶれカード", style, true, 1);
        let raw = buffer.flush_single_line(&measure, true);
        let wrapped = buttons_to_display_lines(
            raw[0].buttons.clone().into_iter().map(Some).collect(),
            &measure,
            &cfg,
            false,
            false,
        );
        let btns = &wrapped[0].buttons;
        // `〜` joins the first button; measured as 2 cells, the next button starts where it ends
        // (as 1 cell it was 54 px wide and the next button overlapped it).
        assert_eq!(btns.len(), 2);
        assert_eq!((btns[0].to_plain_text(), btns[0].point_x, btns[0].width), ("[121]\u{301C}".into(), 0, 63));
        assert_eq!((btns[1].to_plain_text(), btns[1].point_x), ("[123] 顔ぶれカード".into(), 63));
    }
}
