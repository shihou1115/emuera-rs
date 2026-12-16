//! Virtual console (`EmueraConsole.cs` / `EmueraConsole.Print.cs` without any GUI).

use crate::buffer::PrintStringBuffer;
use crate::html;
use crate::line_log::LineLog;

/// Debug console lines kept at least (or MaxLog, whichever is larger).
const DEBUG_LINES_MIN: usize = 5000;
use crate::measure::{MonospaceStringMeasure, StringMeasure};
use crate::parts::{
    BackgroundImageLayer, DisplayButton, DisplayLine, DisplayPart, FrontendEvent, ImagePart, ShapePart, SpriteLookup,
};
use crate::style::{
    ConsoleConfig, DisplayLineAlignment, FontStyleFlags, StringStyle, TooltipSettings,
};
use emuera_core::{Config, EmueraError, ReplaceConfig, RgbColor, strlen_lang};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone)]
pub struct VirtualConsole {
    config: ConsoleConfig,
    measure: Box<dyn StringMeasure>,
    buffer: PrintStringBuffer,
    lines: LineLog,
    html_island: Vec<DisplayLine>,
    html_island_layers: BTreeMap<i64, Vec<DisplayLine>>,
    bg_images: Vec<BackgroundImageLayer>,
    generation: i64,
    last_button_generation: i64,
    updated_generation: bool,
    last_button_is_input: bool,
    last_input_line: Option<(String, i32)>,
    logical_line_count: i64,
    style: StringStyle,
    align: DisplayLineAlignment,
    redraw: bool,
    bg_color: Option<RgbColor>,
    draw_line_str: Option<String>,
    window_title: Option<String>,
    tooltip: TooltipSettings,
    events: Vec<FrontendEvent>,
    debug_lines: Vec<String>,
    debug_current: String,
    /// Next `line_no` handed to a logical line (C# `lineNo`, counted per logical line here).
    next_line_no: i32,
    use_user_style: bool,
    use_set_color_style: bool,
}

impl std::fmt::Debug for VirtualConsole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VirtualConsole")
            .field("config", &self.config)
            .field("lines_len", &self.lines.len())
            .field("generation", &self.generation)
            .field("style", &self.style)
            .field("align", &self.align)
            .field("redraw", &self.redraw)
            .field("bg_color", &self.bg_color)
            .field("draw_line_str", &self.draw_line_str)
            .field("window_title", &self.window_title)
            .field("tooltip", &self.tooltip)
            .field("events_len", &self.events.len())
            .field("logical_line_count", &self.logical_line_count)
            .field("last_temporary", &self.last_line_is_temporary())
            .field("use_user_style", &self.use_user_style)
            .field("use_set_color_style", &self.use_set_color_style)
            .finish_non_exhaustive()
    }
}

impl Default for VirtualConsole {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualConsole {
    pub fn new() -> Self {
        Self::with_config(ConsoleConfig::default())
    }

    pub fn with_config(config: ConsoleConfig) -> Self {
        let mut console = Self {
            measure: Box::new(MonospaceStringMeasure::with_drawing_mode(
                config.use_language,
                config.text_drawing_mode,
            )),
            buffer: PrintStringBuffer::new(config.clone()),
            style: StringStyle::from_config(&config),
            config,
            lines: LineLog::new(),
            html_island: Vec::new(),
            html_island_layers: BTreeMap::new(),
            bg_images: Vec::new(),
            generation: 0,
            last_button_generation: 0,
            updated_generation: false,
            last_button_is_input: true,
            last_input_line: None,
            logical_line_count: 0,
            align: DisplayLineAlignment::Left,
            redraw: true,
            bg_color: None,
            draw_line_str: None,
            window_title: None,
            tooltip: TooltipSettings::default(),
            events: Vec::new(),
            debug_lines: Vec::new(),
            debug_current: String::new(),
            next_line_no: 0,
            use_user_style: false,
            use_set_color_style: true,
        };
        console.reset_draw_line_str();
        console
    }

    /// Replaces the config snapshot (keeps printed lines; resets the current style).
    pub fn configure(&mut self, config: &Config, replace: &ReplaceConfig) {
        self.config = ConsoleConfig::from_configs(config, replace);
        self.measure = Box::new(MonospaceStringMeasure::with_drawing_mode(
            self.config.use_language,
            self.config.text_drawing_mode,
        ));
        self.buffer.set_config(self.config.clone());
        self.style = StringStyle::from_config(&self.config);
        self.reset_draw_line_str();
    }

    pub fn config(&self) -> &ConsoleConfig {
        &self.config
    }

    fn reset_draw_line_str(&mut self) {
        let pattern = self.config.draw_line_string.clone();
        self.set_st_bar(Some(pattern));
    }

    // ----- state queries -------------------------------------------------

    pub fn display_lines(&self) -> &[DisplayLine] {
        &self.lines
    }

    pub fn logical_line_count(&self) -> usize {
        self.logical_line_count.max(0) as usize
    }

    pub fn current_generation(&self) -> i64 {
        self.generation
    }

    pub fn last_button_generation(&self) -> i64 {
        self.last_button_generation
    }

    pub fn update_generation(&mut self) {
        self.last_button_generation = self.generation;
        self.updated_generation = true;
    }

    /// `EmueraConsole.newGeneration`: invalidates previous prompts' buttons when entering wait.
    pub fn new_generation(
        &mut self,
        need_value: bool,
        is_int: bool,
        is_str: bool,
        current_line: Option<(String, i32)>,
    ) {
        if !need_value {
            return;
        }
        if !self.updated_generation && current_line != self.last_input_line {
            self.last_button_generation = self.generation;
        } else {
            self.updated_generation = false;
        }
        self.last_input_line = current_line;
        if is_int {
            if self.last_button_generation == self.generation {
                self.generation = self.generation.wrapping_add(1);
            } else if !self.last_button_is_input {
                self.last_button_generation = self.generation;
            }
            self.last_button_is_input = true;
        }
        if is_str {
            if self.last_button_generation == self.generation {
                self.generation = self.generation.wrapping_add(1);
            } else if self.last_button_is_input {
                self.last_button_generation = self.generation;
            }
            self.last_button_is_input = false;
        }
    }

    /// `true` when nothing is waiting in the print buffer.
    pub fn line_is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// `LastLineIsTemporary`: the newest displayed line is a `REUSELASTLINE` line.
    pub fn last_line_is_temporary(&self) -> bool {
        self.lines.last().is_some_and(|l| l.is_temporary)
    }

    /// `true` when the last displayed line has no non-whitespace text.
    pub fn last_line_is_empty(&self) -> bool {
        self.lines
            .last()
            .is_some_and(|l| l.to_plain_text().trim().is_empty())
    }

    // ----- printing --------------------------------------------------------

    /// Effective style (`EmueraConsole.Style`): default style unless the user style is active;
    /// `PRINTD*` keep the user font but ignore `SETCOLOR` and reset button focus colour.
    fn active_style(&self) -> StringStyle {
        if !self.use_user_style {
            return StringStyle::from_config(&self.config);
        }
        if self.use_set_color_style {
            return self.style.clone();
        }
        let mut s = self.style.clone();
        s.color = self.config.fore_color;
        s.button_color = self.config.focus_color;
        s.color_changed = false;
        s
    }

    pub fn print(&mut self, text: &str) {
        let style = self.active_style();
        let mut first = true;
        for seg in text.split('\n') {
            if !first {
                self.new_line();
            }
            first = false;
            if !seg.is_empty() {
                self.buffer
                    .append_text(seg, style.clone(), false, self.generation);
            }
        }
    }

    pub fn print_plain(&mut self, text: &str) {
        let style = self.active_style();
        let mut first = true;
        for seg in text.split('\n') {
            if !first {
                self.new_line();
            }
            first = false;
            if !seg.is_empty() {
                self.buffer.append_plain_text(seg, style.clone());
            }
        }
    }

    /// `PrintSingleLine(str, false)`: one unwrapped line, pending buffer flushed first.
    pub fn print_single_line(&mut self, text: &str) {
        self.print_single_line_inner(text, false);
    }

    /// `PrintTemporaryLine` (`REUSELASTLINE`): replaced by whatever line is printed next.
    pub fn print_temporary_line(&mut self, text: &str) {
        self.print_single_line_inner(text, true);
    }

    fn print_single_line_inner(&mut self, text: &str, temporary: bool) {
        if text.is_empty() {
            return;
        }
        self.print_flush(false);
        let style = self.active_style();
        self.buffer.append_text(text, style, false, self.generation);
        let lines = self
            .buffer
            .flush_single_line(self.measure.as_ref(), temporary);
        self.push_lines(lines);
    }

    /// `PrintHtml`: flushes pending text, then appends the parsed lines as produced
    /// (HTML emits its own logical lines, so `no_newline` adds nothing).
    pub fn print_html(&mut self, html: &str, no_newline: bool) -> Result<(), EmueraError> {
        self.print_html_with_sprites(html, no_newline, None)
    }

    /// [`Self::print_html`] with `<img>` sprite sizes resolved through `sprites`.
    pub fn print_html_with_sprites(
        &mut self,
        html: &str,
        no_newline: bool,
        sprites: Option<&dyn SpriteLookup>,
    ) -> Result<(), EmueraError> {
        if html.is_empty() {
            return Ok(());
        }
        if no_newline {
            // `HTML_PRINT str, <non-zero>` (EM+EE `Html2ButtonList` → `AppendButton`): the
            // buttons join the pending line; `<br>` breaks stay as line-break markers, so a
            // following PRINT/PRINTL continues (and ends) the last line.
            let buttons = html::html_to_button_list_with_sprites(
                html,
                self.measure.as_ref(),
                &self.config,
                self.generation,
                sprites,
            )?;
            self.buffer.append_buttons(buttons, self.generation);
            return Ok(());
        }
        self.print_flush(false);
        let mut lines = html::html_to_display_lines_with_sprites(
            html,
            self.measure.as_ref(),
            &self.config,
            self.generation,
            sprites,
        )?;
        let starts: Vec<_> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| line.is_logical_line.then_some(i))
            .collect();
        if let [start] = starts.as_slice() {
            lines[*start].raw_html = Some(html.to_owned());
        } else {
            for (i, &start) in starts.iter().enumerate() {
                let end = starts.get(i + 1).copied().unwrap_or(lines.len());
                let mut logical = lines[start].clone();
                logical.buttons.extend(
                    lines[start + 1..end]
                        .iter()
                        .flat_map(|line| line.buttons.iter().cloned()),
                );
                let needs_wrapper = logical.align != DisplayLineAlignment::Left
                    || logical.buttons.iter().any(|button| button.point_x_locked);
                lines[start].raw_html = Some(html::display_lines_to_html(
                    std::slice::from_ref(&logical),
                    needs_wrapper,
                    &self.config,
                ));
            }
        }
        self.push_lines(lines);
        Ok(())
    }

    pub fn print_html_island(
        &mut self,
        html: &str,
        layer: i64,
        lookup: Option<&dyn SpriteLookup>,
    ) -> Result<(), EmueraError> {
        let lines = html::html_to_display_lines_with_sprites(
            html, self.measure.as_ref(), &self.config, self.generation, lookup,
        )?;
        if lines.iter().any(|line| line_has_button(line, &|button| button.is_button)) {
            self.update_generation();
        }
        self.html_island_layers.entry(layer).or_default().extend(lines);
        self.rebuild_html_island();
        Ok(())
    }

    pub fn clear_html_island(&mut self, layer: Option<i64>) {
        match layer {
            None => {
                self.html_island_layers.clear();
                self.html_island.clear();
                self.events.push(FrontendEvent::UpdateHtmlIsland(Vec::new()));
            }
            Some(id) => {
                if self.html_island_layers.remove(&id).is_some() {
                    self.rebuild_html_island();
                }
            }
        }
    }

    fn rebuild_html_island(&mut self) {
        self.html_island = self.html_island_layers.values().flatten().cloned().collect();
        self.events.push(FrontendEvent::UpdateHtmlIsland(self.html_island.clone()));
    }

    pub fn html_island(&self) -> &[DisplayLine] {
        &self.html_island
    }

    pub fn add_bg_image(&mut self, sprite_name: String, depth: i64, opacity: f32) {
        self.bg_images.push(BackgroundImageLayer { sprite_name, depth, opacity });
        self.bg_images.sort_by_key(|layer| std::cmp::Reverse(layer.depth));
        self.events.push(FrontendEvent::UpdateBgImages(self.bg_images.clone()));
    }

    pub fn remove_bg_image(&mut self, sprite_name: &str) {
        if let Some(index) = self.bg_images.iter().position(|layer| layer.sprite_name.eq_ignore_ascii_case(sprite_name)) {
            self.bg_images.remove(index);
            self.events.push(FrontendEvent::UpdateBgImages(self.bg_images.clone()));
        }
    }

    pub fn clear_bg_images(&mut self) {
        self.bg_images.clear();
        self.events.push(FrontendEvent::UpdateBgImages(Vec::new()));
    }

    pub fn bg_images(&self) -> &[BackgroundImageLayer] {
        &self.bg_images
    }

    pub fn set_text_box(&mut self, text: String) {
        self.events.push(FrontendEvent::SetTextBox(text));
    }

    pub fn pending_display_line(&self) -> Option<DisplayLine> {
        if self.buffer.is_empty() {
            return None;
        }
        let mut line = self.buffer.clone().flush(self.measure.as_ref(), false, false)
            .into_iter().next()?;
        line.set_alignment(self.align, &self.config);
        Some(line)
    }

    fn any_active_button(&self, matches: impl Fn(&DisplayButton) -> bool) -> bool {
        let cutoff = self.last_button_generation;
        'lines: for line in self.lines.iter().rev() {
            for button in line.buttons.iter().rev() {
                if button.is_button {
                    if button.generation < cutoff {
                        break 'lines;
                    }
                    if matches(button) {
                        return true;
                    }
                }
            }
        }
        if self.lines.iter().rev().any(|line| {
            line.buttons.iter().any(|button| {
                button.parts.iter().any(|part| match part {
                    DisplayPart::Div(div) => div
                        .children
                        .iter()
                        .any(|child| line_has_button(child, &|b| b.is_button && matches(b))),
                    _ => false,
                })
            })
        }) {
            return true;
        }
        self.html_island
            .iter()
            .any(|line| line_has_button(line, &|b| b.is_button && matches(b)))
    }

    pub fn has_active_button(&self, int_only: bool) -> bool {
        self.any_active_button(|button| !int_only || button.is_integer)
    }

    pub fn matches_active_int_button(&self, val: i64) -> bool {
        self.any_active_button(|button| button.is_integer && button.input_int == val)
    }

    pub fn matches_active_str_button(&self, val: &str) -> bool {
        self.any_active_button(|button| {
            button.input_str.as_deref() == Some(val)
                || (button.is_integer && button.input_int.to_string() == val)
        })
    }

    pub fn print_img(&mut self, name: &str) {
        self.print_img_with_sprites(name, None);
    }

    /// [`Self::print_img`] using the sprite's real size when `sprites` knows it.
    pub fn print_img_with_sprites(&mut self, name: &str, sprites: Option<&dyn SpriteLookup>) {
        let part = match sprites.and_then(|s| s.sprite_size(name)) {
            Some((w, h)) if h > 0 => {
                ImagePart::with_sprite_size(name, None, 0, 0, 0, w, h, &self.config)
            }
            _ => ImagePart::new(name, None, 0, 0, 0, &self.config),
        };
        self.buffer.append_part(DisplayPart::Image(part));
    }

    pub fn print_shape(&mut self, kind: &str, params: &[i32]) {
        let style = self.active_style();
        let part = ShapePart::create(
            kind,
            params,
            style.color,
            style.button_color,
            style.color_changed,
            &self.config,
        );
        self.buffer.append_part(DisplayPart::Shape(part));
    }

    /// `PRINTC` / `PRINTLC` (never implicitly ends a line).
    pub fn print_c(&mut self, text: &str, right_align: bool) {
        if text.is_empty() {
            return;
        }
        let style = self.active_style();
        let padded = self.create_type_c_string(text, right_align, &style);
        self.buffer.append_text(&padded, style, true, self.generation);
    }

    pub fn print_button_int(&mut self, text: &str, value: i64) {
        if text.is_empty() {
            return;
        }
        let style = self.active_style();
        self.buffer
            .append_button_int(text, value, style, self.generation);
    }

    pub fn print_button_str(&mut self, text: &str, value: &str) {
        if text.is_empty() {
            return;
        }
        let style = self.active_style();
        self.buffer
            .append_button_str(text, value, style, self.generation);
    }

    pub fn print_button_c_int(&mut self, text: &str, value: i64, right_align: bool) {
        if text.is_empty() {
            return;
        }
        let style = self.active_style();
        let padded = self.create_type_c_string(text, right_align, &style);
        self.buffer
            .append_button_int(&padded, value, style, self.generation);
    }

    pub fn print_button_c_str(&mut self, text: &str, value: &str, right_align: bool) {
        if text.is_empty() {
            return;
        }
        let style = self.active_style();
        let padded = self.create_type_c_string(text, right_align, &style);
        self.buffer
            .append_button_str(&padded, value, style, self.generation);
    }

    /// `PrintFlush(true)`: always ends the current line (adding `" "` when empty).
    pub fn new_line(&mut self) {
        if self.buffer.is_empty() {
            let style = self.active_style();
            self.buffer.append_text(" ", style, false, self.generation);
        }
        let lines = self.buffer.flush(self.measure.as_ref(), false, false);
        self.push_lines(lines);
    }

    /// Flushes pending text as a line; with `force == false` an empty buffer does nothing.
    pub fn print_flush(&mut self, force: bool) {
        if force || !self.buffer.is_empty() {
            self.new_line();
        }
    }

    /// `DRAWLINE`: prints the stored bar; like C# it does not end the line itself.
    pub fn print_bar(&mut self) {
        let bar = match &self.draw_line_str {
            Some(b) => b.clone(),
            None => self.get_st_bar(&self.config.draw_line_string),
        };
        self.print_bar_text(&bar);
    }

    /// `printCustomBar`: expands `pattern` to the drawable width and prints it (no line end).
    pub fn print_custom_bar(&mut self, pattern: &str) -> Result<(), EmueraError> {
        if pattern.is_empty() {
            return Err(EmueraError::code("空文字列によるDRAWLINEが行われました"));
        }
        let bar = self.get_st_bar(pattern);
        self.print_bar_text(&bar);
        Ok(())
    }

    /// Prints with `font_style` forced to `Regular`, then restores the user style.
    fn print_bar_text(&mut self, bar: &str) {
        let saved = self.style.clone();
        self.style.font_style = FontStyleFlags::REGULAR;
        self.print(bar);
        self.style = saved;
    }

    /// Repeats `pattern` until it fills the drawable width (`getStBar`).
    pub fn get_st_bar(&self, pattern: &str) -> String {
        if pattern.is_empty() {
            return String::new();
        }
        let limit = if self.config.drawable_width > 0 {
            self.config.drawable_width
        } else {
            self.config.window_x
        };
        let measure = |s: &str| {
            self.measure.measure_text(
                s,
                &self.config.font_name,
                self.config.font_size,
                FontStyleFlags::REGULAR,
            )
        };
        if measure(pattern) <= 0 {
            return pattern.to_string();
        }
        let mut bar = String::from(pattern);
        let mut width = 0;
        while width < limit {
            bar.push_str(pattern);
            width = measure(&bar);
        }
        while width > limit {
            if bar.pop().is_none() {
                break;
            }
            width = measure(&bar);
        }
        bar
    }

    /// `setStBar`: stores the expanded bar (`None` falls back to the configured pattern).
    pub fn set_st_bar(&mut self, pattern: Option<String>) {
        self.draw_line_str = pattern.map(|p| if p.is_empty() { p } else { self.get_st_bar(&p) });
    }

    pub fn draw_line_str(&self) -> Option<&str> {
        self.draw_line_str.as_deref()
    }

    // ----- line management -------------------------------------------------

    /// Removes the last `count` logical lines (with their wrapped continuations).
    pub fn delete_line(&mut self, count: usize) {
        self.remove_logical_lines(count);
        self.events.push(FrontendEvent::ClearLines(count));
    }

    pub fn clear_display(&mut self) {
        self.lines.clear();
        self.next_line_no = 0;
        self.logical_line_count = 0;
        self.events.push(FrontendEvent::ClearDisplay);
        self.clear_html_island(None);
    }

    /// Display lines of logical line `line_no` (0 = first printed).
    pub fn get_display_lines(&self, line_no: i32) -> Vec<&DisplayLine> {
        self.lines
            .iter()
            .filter(|l| l.line_no == line_no)
            .collect()
    }

    /// GETDISPLAYLINE uses the original forward logical line number.
    pub fn get_display_line(&self, line_no: i64) -> String {
        if !(0..self.logical_line_count).contains(&line_no) {
            return String::new();
        }
        let mut lines = self
            .lines
            .iter()
            .filter(|line| i64::from(line.line_no) == line_no);
        let Some(first) = lines.next() else {
            return String::new();
        };
        if let Some(raw_html) = &first.raw_html {
            return raw_html.clone();
        }
        std::iter::once(first)
            .chain(lines)
            .map(DisplayLine::to_plain_text)
            .collect()
    }

    /// Measures the first rendered HTML line.
    pub fn html_string_len(
        &self,
        html: &str,
        return_pixel: bool,
        sprites: Option<&dyn SpriteLookup>,
    ) -> Result<i64, EmueraError> {
        html::html_string_len(
            html,
            return_pixel,
            self.measure.as_ref(),
            &self.config,
            sprites,
        )
    }

    /// Counts the HTML lines rendered within the given width.
    pub fn html_string_lines(
        &self,
        html: &str,
        width_half_chars: i64,
        sprites: Option<&dyn SpriteLookup>,
    ) -> Result<i64, EmueraError> {
        Ok(html::html_split_to_width(
            html,
            width_half_chars,
            self.measure.as_ref(),
            &self.config,
            sprites,
        )?
        .len() as i64)
    }

    /// Returns the zero-based rendered HTML fragment at the given width.
    pub fn html_sub_string(
        &self,
        html: &str,
        width_half_chars: i64,
        line_no: i64,
        sprites: Option<&dyn SpriteLookup>,
    ) -> Result<String, EmueraError> {
        let lines = html::html_split_to_width(
            html,
            width_half_chars,
            self.measure.as_ref(),
            &self.config,
            sprites,
        )?;
        Ok(usize::try_from(line_no)
            .ok()
            .and_then(|index| lines.into_iter().nth(index))
            .unwrap_or_default())
    }

    /// Splits rendered HTML at `width_half_chars` into `(first_line, remaining_html)`.
    pub fn html_substring_pair(
        &self,
        html: &str,
        width_half_chars: i64,
        sprites: Option<&dyn SpriteLookup>,
    ) -> Result<(String, String), EmueraError> {
        html::html_substring_pair(
            html,
            width_half_chars,
            self.measure.as_ref(),
            &self.config,
            sprites,
        )
    }

    /// Pops and returns the last logical line (with its wrapped continuations).
    pub fn pop_displaying_lines(&mut self) -> Vec<DisplayLine> {
        let mut out = Vec::new();
        while let Some(line) = self.lines.pop() {
            let logical = line.is_logical_line;
            out.push(line);
            if logical {
                self.next_line_no = (self.next_line_no - 1).max(0);
                self.logical_line_count = (self.logical_line_count - 1).max(0);
                break;
            }
        }
        out.reverse();
        out
    }

    /// `HTML_GETPRINTEDSTR`: logical line `line_no` counted from the newest (0 = newest).
    pub fn html_get_printed_str(&self, line_no: i64) -> Result<String, EmueraError> {
        if line_no < 0 {
            return Err(EmueraError::code("引数を0未満にできません"));
        }
        let mut seen: i64 = 0;
        let mut end = self.lines.len();
        for i in (0..self.lines.len()).rev() {
            if !self.lines[i].is_logical_line {
                continue;
            }
            if seen == line_no {
                return Ok(html::display_lines_to_html(
                    &self.lines[i..end],
                    true,
                    &self.config,
                ));
            }
            seen += 1;
            end = i;
        }
        Ok(String::new())
    }

    /// `HTML_POPPRINTINGSTR`: takes the pending buffer (not displayed) as HTML.
    pub fn html_pop_printing_str(&mut self) -> Result<String, EmueraError> {
        if self.buffer.is_empty() {
            return Ok(String::new());
        }
        let lines = self.buffer.flush(self.measure.as_ref(), false, false);
        if lines.is_empty() {
            return Ok(String::new());
        }
        Ok(html::display_lines_to_html(&lines, false, &self.config))
    }

    // ----- style -----------------------------------------------------------

    pub fn color(&self) -> RgbColor {
        self.style.color
    }

    pub fn set_color(&mut self, color: RgbColor) {
        self.style.color = color;
        self.style.color_changed = color != self.config.fore_color;
    }

    pub fn reset_color(&mut self) {
        self.style.color = self.config.fore_color;
        self.style.color_changed = false;
    }

    pub fn bg_color(&self) -> RgbColor {
        self.bg_color.unwrap_or(self.config.back_color)
    }

    pub fn set_bg_color(&mut self, color: RgbColor) {
        self.bg_color = Some(color);
        self.events.push(FrontendEvent::SetBgColor(color));
    }

    pub fn reset_bg_color(&mut self) {
        self.bg_color = None;
        self.events
            .push(FrontendEvent::SetBgColor(self.config.back_color));
    }

    pub fn focus_color(&self) -> RgbColor {
        self.style.button_color
    }

    pub fn set_focus_color(&mut self, color: RgbColor) {
        self.style.button_color = color;
    }

    pub fn font_name(&self) -> &str {
        self.style.effective_font_name(&self.config)
    }

    pub fn set_font_name(&mut self, name: Option<&str>) {
        self.style.font_name = Some(
            name.filter(|n| !n.is_empty())
                .unwrap_or(&self.config.font_name)
                .to_string(),
        );
    }

    pub fn font_style(&self) -> i64 {
        self.style.font_style
    }

    pub fn set_font_style(&mut self, style: i64) {
        self.style.font_style = style;
    }

    pub fn style(&self) -> &StringStyle {
        &self.style
    }

    pub fn alignment(&self) -> DisplayLineAlignment {
        self.align
    }

    pub fn set_alignment(&mut self, align: DisplayLineAlignment) {
        self.align = align;
    }

    pub fn redraw(&self) -> bool {
        self.redraw
    }

    pub fn set_redraw(&mut self, redraw: bool) {
        self.redraw = redraw;
    }

    pub fn use_user_style(&self) -> bool {
        self.use_user_style
    }

    pub fn set_use_user_style(&mut self, v: bool) {
        self.use_user_style = v;
    }

    pub fn use_set_color_style(&self) -> bool {
        self.use_set_color_style
    }

    pub fn set_use_set_color_style(&mut self, v: bool) {
        self.use_set_color_style = v;
    }

    pub fn reset_style(&mut self) {
        self.style = StringStyle::from_config(&self.config);
        self.align = DisplayLineAlignment::Left;
        self.use_user_style = false;
        self.use_set_color_style = true;
    }

    pub fn tooltip(&self) -> &TooltipSettings {
        &self.tooltip
    }

    pub fn set_tooltip_font(&mut self, name: Option<String>) {
        self.tooltip.font_name = name;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_font_size(&mut self, size: i32) {
        self.tooltip.font_size = Some(size);
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_custom(&mut self, enabled: bool) {
        self.tooltip.custom = enabled;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_format(&mut self, format: i32) {
        self.tooltip.format = format;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_img(&mut self, enabled: bool) {
        self.tooltip.img_mode = enabled;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_color(&mut self, fore: RgbColor, back: RgbColor) {
        self.tooltip.fore_color = fore;
        self.tooltip.back_color = back;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_delay(&mut self, ms: i32) {
        self.tooltip.delay_ms = ms;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn set_tooltip_duration(&mut self, ms: i32) {
        self.tooltip.duration_ms = ms;
        self.events.push(FrontendEvent::SetTooltipStyle(self.tooltip.clone()));
    }

    pub fn window_title(&self) -> Option<&str> {
        self.window_title.as_deref()
    }

    pub fn set_title(&mut self, title: &str) {
        self.window_title = Some(title.to_string());
        self.events.push(FrontendEvent::SetTitle(title.to_string()));
    }

    pub fn clear_text_box(&mut self) {}

    pub fn debug_lines(&self) -> &[String] {
        &self.debug_lines
    }

    // ----- events / debug / log ---------------------------------------------

    pub fn frontend_events(&self) -> &[FrontendEvent] {
        &self.events
    }

    pub fn take_frontend_events(&mut self) -> Vec<FrontendEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn debug_print(&mut self, text: &str) {
        self.debug_current.push_str(text);
        self.events.push(FrontendEvent::DebugPrint(text.to_string()));
    }

    pub fn debug_new_line(&mut self) {
        let line = std::mem::take(&mut self.debug_current);
        self.debug_lines.push(line);
        // Debug-mode DEBUGPRINTL output would otherwise grow for the whole session.
        let max = (self.config.max_log.max(0) as usize).max(DEBUG_LINES_MIN);
        if self.debug_lines.len() > max + max / 8 {
            let cut = self.debug_lines.len() - max;
            self.debug_lines.drain(..cut);
        }
        self.events.push(FrontendEvent::DebugPrint("\n".to_string()));
    }

    pub fn debug_clear(&mut self) {
        self.debug_lines.clear();
        self.debug_current.clear();
        self.events.push(FrontendEvent::DebugClear);
    }

    /// Writes each displayed physical line in UTF-16LE with BOM (`Encoding.Unicode`),
    /// returning `Ok(false)` if writing fails (matching `EmueraConsole.outputLog`).
    pub fn output_log(
        &self,
        path: &Path,
        _hide_info: bool,
        _config: &Config,
    ) -> Result<bool, EmueraError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && std::fs::create_dir_all(parent).is_err()
        {
            return Ok(false);
        }
        let mut text = String::new();
        for line in &self.lines {
            text.push_str(&line.to_plain_text());
            text.push_str("\r\n");
        }
        let mut bytes = Vec::with_capacity(2 + text.len() * 2);
        bytes.extend_from_slice(&[0xFF, 0xFE]);
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        Ok(std::fs::write(path, bytes).is_ok())
    }

    /// Writes the EM+EE log as UTF-8 with BOM and an optional variant header.
    pub fn output_log_emee(
        &self,
        path: &Path,
        hide_info: bool,
        variant_info: Option<&str>,
    ) -> Result<bool, EmueraError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && std::fs::create_dir_all(parent).is_err()
        {
            return Ok(false);
        }
        let mut text = String::from('\u{feff}');
        if !hide_info
            && let Some(info) = variant_info.filter(|info| !info.trim().is_empty())
        {
            text.push_str(info);
            text.push_str("\r\n");
        }
        for line in &self.lines {
            text.push_str(&line.to_plain_text());
            text.push_str("\r\n");
        }
        Ok(std::fs::write(path, text).is_ok())
    }

    /// Plain text of every displayed logical line (continuations joined).
    fn displayed_lines(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for l in &self.lines {
            if l.is_logical_line || out.is_empty() {
                out.push(l.to_plain_text());
            } else if let Some(last) = out.last_mut() {
                last.push_str(&l.to_plain_text());
            }
        }
        out
    }

    /// Plain text of every displayed logical line (without the pending buffer).
    pub fn displayed_plain_lines(&self) -> Vec<String> {
        self.displayed_lines()
    }

    /// Plain text of the newest displayed logical line (the last entry of
    /// [`Self::displayed_plain_lines`]) without converting the whole log.
    pub fn last_displayed_plain_line(&self) -> Option<String> {
        let start = self.lines.iter().rposition(|l| l.is_logical_line).unwrap_or(0);
        let tail = self.lines.get(start..)?;
        if tail.is_empty() {
            return None;
        }
        Some(tail.iter().map(DisplayLine::to_plain_text).collect())
    }

    /// Plain text of the pending (not yet flushed) line.
    pub fn pending_plain_text(&self) -> String {
        self.buffer.to_plain_text()
    }

    /// Plain text of every logical line; pending buffer text is the last entry.
    pub fn plain_lines(&self) -> Vec<String> {
        let mut out = self.displayed_lines();
        if !self.buffer.is_empty() {
            out.push(self.buffer.to_plain_text());
        }
        out
    }

    /// Like [`Self::plain_lines`] but clears the display and the pending buffer.
    pub fn take_all_text(&mut self) -> Vec<String> {
        let out = self.plain_lines();
        self.lines.clear();
        self.next_line_no = 0;
        self.logical_line_count = 0;
        self.buffer = PrintStringBuffer::new(self.config.clone());
        self.events.clear();
        out
    }

    // ----- internals -------------------------------------------------------

    /// Pops lines from the end until `count` logical lines (with continuations) are gone.
    fn remove_logical_lines(&mut self, count: usize) {
        let mut removed = 0;
        while removed < count {
            let Some(line) = self.lines.pop() else { break };
            if line.is_logical_line {
                removed += 1;
                self.next_line_no = (self.next_line_no - 1).max(0);
                self.logical_line_count = (self.logical_line_count - 1).max(0);
            }
        }
    }

    /// `addRangeDisplayLine`: a trailing temporary line is dropped before anything is added.
    fn push_lines(&mut self, mut lines: Vec<DisplayLine>) {
        if lines.is_empty() {
            return;
        }
        let reuse = self.last_line_is_temporary();
        if reuse {
            self.remove_logical_lines(1);
        }
        let has_selectable_button = lines
            .iter()
            .any(|line| line_has_button(line, &|button| button.is_button));
        let mut current = self.lines.last().map_or(0, |l| l.line_no.max(0));
        for l in &mut lines {
            if l.is_logical_line {
                current = self.next_line_no;
                self.next_line_no = self.next_line_no.checked_add(1).unwrap_or(0);
                self.logical_line_count += 1;
            }
            l.line_no = current;
            l.set_alignment(self.align, &self.config);
        }
        if has_selectable_button {
            self.update_generation();
        }
        if reuse {
            if lines.len() == 1 && lines[0].is_temporary {
                self.events
                    .push(FrontendEvent::ReuseLastLine(lines[0].clone()));
            } else {
                self.events.push(FrontendEvent::ClearLines(1));
                self.events.push(FrontendEvent::PrintLines(lines.clone()));
            }
        } else {
            self.events.push(FrontendEvent::PrintLines(lines.clone()));
        }
        self.lines.extend(lines);
        self.enforce_max_log();
    }

    /// Drops the oldest display lines beyond `max_log`, never leaving an orphan continuation
    /// and always preserving at least the most recent logical line.
    fn enforce_max_log(&mut self) {
        let max = self.config.max_log.max(0) as usize;
        if max == 0 || self.lines.len() <= max {
            return;
        }
        let mut cut = self.lines.len() - max;
        while cut < self.lines.len() && !self.lines[cut].is_logical_line {
            cut += 1;
        }
        if cut == self.lines.len() {
            cut = self
                .lines
                .iter()
                .rposition(|line| line.is_logical_line)
                .unwrap_or(0);
        }
        if cut > 0 {
            self.lines.drop_front(cut);
        }
    }

    /// `CreateTypeCString`: pads to `PRINTCLENGTH` bytes, then trims padding that overflows
    /// the pixel width of that many spaces in the config font.
    fn create_type_c_string(&self, text: &str, right_align: bool, style: &StringStyle) -> String {
        let length = strlen_lang(text, self.config.use_language);
        let print_c_length = self.config.print_c_length.max(0) as usize;
        let size = self.config.font_size;
        let width_of = |s: &str| {
            self.measure.measure_text(
                s,
                style.effective_font_name(&self.config),
                size,
                style.font_style,
            )
        };
        let base_width = |extra: usize| {
            self.measure.measure_text(
                &" ".repeat(print_c_length + extra),
                &self.config.font_name,
                size,
                FontStyleFlags::REGULAR,
            )
        };
        if right_align && length < print_c_length {
            let limit = base_width(0);
            let mut s = format!("{}{text}", " ".repeat(print_c_length - length));
            while width_of(&s) > limit && s.starts_with(' ') {
                s.remove(0);
            }
            s
        } else if !right_align && length < print_c_length + 1 {
            let limit = base_width(1);
            let mut s = format!("{text}{}", " ".repeat(print_c_length + 1 - length));
            while width_of(&s) > limit && s.ends_with(' ') {
                s.pop();
            }
            s
        } else {
            text.to_string()
        }
    }
}

fn line_has_button(line: &DisplayLine, matches: &impl Fn(&DisplayButton) -> bool) -> bool {
    line.buttons.iter().any(|button| {
        matches(button) || button.parts.iter().any(|part| match part {
            DisplayPart::Div(div) => div.children.iter().any(|child| line_has_button(child, matches)),
            _ => false,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_print_with_non_zero_second_arg_continues_the_line() {
        // SinEraTenseiP dungeon map: `HTML_PRINT row, -1` then side text and `PRINTL`.
        let mut c = VirtualConsole::new();
        c.print("x");
        c.print_html("<font color='#FF0000'>■</font>　■", true).unwrap();
        c.print("side");
        c.new_line();
        c.print_html("a<br>b", true).unwrap();
        c.new_line();
        // erablue command list: a trailing `<br>` ends the line, so the next PRINT starts a new one.
        c.print_html("cmd<br>", true).unwrap();
        c.print("-----");
        c.new_line();
        c.print_html("plain", false).unwrap();
        assert_eq!(c.plain_lines(), vec!["x■　■side", "a", "b", "cmd", "-----", "plain"]);
    }

    fn console_with(f: impl FnOnce(&mut ConsoleConfig)) -> VirtualConsole {
        let mut cfg = ConsoleConfig::default();
        f(&mut cfg);
        VirtualConsole::with_config(cfg)
    }

    #[test]
    fn prints_and_flushes_lines() {
        let mut c = VirtualConsole::new();
        c.print("hello");
        assert!(!c.line_is_empty());
        c.new_line();
        c.print("a\nb");
        c.print_flush(false);
        assert_eq!(c.plain_lines(), vec!["hello", "a", "b"]);
        assert_eq!(c.logical_line_count(), 3);
        assert!(c.line_is_empty());
        assert_eq!(c.html_get_printed_str(0).unwrap(), "<p align='left'><nobr>b</nobr></p>");
        assert_eq!(c.take_all_text().len(), 3);
        assert!(c.display_lines().is_empty());
    }

    #[test]
    fn print_and_print_plain_split_on_newline() {
        let mut c = VirtualConsole::new();
        c.print("x\ny");
        c.print_plain("1\n2");
        c.print_flush(false);
        assert_eq!(c.plain_lines(), vec!["x", "y1", "2"]);
    }

    #[test]
    fn bar_and_temporary_line() {
        let mut c = VirtualConsole::new();
        assert!(!c.get_st_bar("-").is_empty());
        c.print_temporary_line("tmp1");
        c.print_temporary_line("tmp2");
        assert!(c.last_line_is_temporary());
        assert_eq!(c.plain_lines(), vec!["tmp2"]);
        assert!(matches!(
            c.frontend_events().last(),
            Some(FrontendEvent::ReuseLastLine(_))
        ));
        c.set_st_bar(Some("=".into()));
        c.print_bar();
        c.new_line();
        // The pending temporary line is replaced by the bar line.
        assert!(!c.last_line_is_temporary());
        assert_eq!(c.logical_line_count(), 1);
        let bar = c.plain_lines().remove(0);
        assert!(bar.starts_with('=') && bar.chars().all(|ch| ch == '='));
    }

    #[test]
    fn normal_line_replaces_temporary_line() {
        let mut c = VirtualConsole::new();
        c.print("keep");
        c.new_line();
        c.print_temporary_line("tmp");
        c.print_single_line("next");
        assert_eq!(c.plain_lines(), vec!["keep", "next"]);
        assert_eq!(c.logical_line_count(), 2);
        assert!(!c.last_line_is_temporary());
    }

    #[test]
    fn custom_bar_rejects_empty_and_keeps_style() {
        let mut c = VirtualConsole::new();
        let err = c.print_custom_bar("").unwrap_err();
        assert!(err.to_string().contains("空文字列によるDRAWLINEが行われました"));
        c.set_use_user_style(true);
        c.set_font_style(FontStyleFlags::BOLD);
        c.print_custom_bar("-").unwrap();
        // No implicit line end.
        assert_eq!(c.logical_line_count(), 0);
        assert!(!c.line_is_empty());
        assert_eq!(c.font_style(), FontStyleFlags::BOLD);
    }

    #[test]
    fn st_bar_fits_drawable_width() {
        let c = console_with(|cfg| {
            cfg.drawable_width = 100;
            cfg.window_x = 100;
            cfg.font_size = 20;
        });
        // 10px per half-width cell, 100px drawable.
        assert_eq!(c.get_st_bar("-"), "-".repeat(10));
        assert_eq!(c.get_st_bar("ab"), "ab".repeat(5));
        assert_eq!(c.get_st_bar(""), "");
        let c = console_with(|cfg| cfg.font_size = 1);
        assert_eq!(c.get_st_bar("-"), "-");
    }

    #[test]
    fn draw_line_initialised_from_config() {
        let c = VirtualConsole::new();
        let expected = c.get_st_bar(&c.config().draw_line_string);
        assert_eq!(c.draw_line_str(), Some(expected.as_str()));
    }

    #[test]
    fn print_c_does_not_auto_wrap() {
        let mut c = console_with(|cfg| {
            cfg.print_c_length = 6;
            cfg.print_c_per_line = 2;
        });
        c.print_c("ab", false);
        c.print_c("cd", true);
        c.print_c("ef", false);
        assert!(c.logical_line_count() == 0);
        c.new_line();
        assert_eq!(c.plain_lines(), vec!["ab         cdef     "]);
        assert!(c.line_is_empty());
        c.print_c("", true);
        assert!(c.line_is_empty());
        c.print_button_c_int("x", 1, true);
        assert_eq!(c.plain_lines().last().unwrap(), "     x");
    }

    #[test]
    fn delete_line_and_max_log_track_logical_count() {
        let mut c = console_with(|cfg| cfg.max_log = 2);
        for t in ["a", "b", "c"] {
            c.print(t);
            c.new_line();
        }
        // logical_line_count is cumulative past max_log, dropping only on delete_line/clear.
        assert_eq!(c.plain_lines(), vec!["b", "c"]);
        assert_eq!(c.logical_line_count(), 3);
        c.delete_line(1);
        assert_eq!(c.plain_lines(), vec!["b"]);
        assert_eq!(c.logical_line_count(), 2);
        c.print("z");
        c.new_line();
        assert_eq!(c.logical_line_count(), 3);
        assert_eq!(c.html_get_printed_str(0).unwrap(), "<p align='left'><nobr>z</nobr></p>");
        assert_eq!(c.html_get_printed_str(1).unwrap(), "<p align='left'><nobr>b</nobr></p>");
    }

    #[test]
    fn empty_newline_and_same_fore_color_parity() {
        let mut c = VirtualConsole::new();
        c.new_line();
        assert_eq!(
            c.html_get_printed_str(0).unwrap(),
            "<p align='left'><nobr> </nobr></p>"
        );
        c.set_use_user_style(true);
        c.set_color(c.config().fore_color);
        c.print("plain");
        c.new_line();
        assert_eq!(
            c.html_get_printed_str(0).unwrap(),
            "<p align='left'><nobr>plain</nobr></p>"
        );
    }

    #[test]
    fn button_generation_advances_only_on_wait() {
        let mut c = VirtualConsole::new();
        c.print("[1] a [2] b");
        c.new_line();
        assert_eq!(c.last_button_generation(), 0);
        assert_eq!(c.current_generation(), 0);
        assert_eq!(c.display_lines()[0].buttons[0].generation, 0);
        assert_eq!(c.display_lines()[0].buttons[1].generation, 0);

        c.new_generation(true, true, false, Some(("A.ERB".into(), 10)));
        assert_eq!(c.current_generation(), 1);
        c.print("[3] c");
        c.new_line();
        assert_eq!(c.display_lines()[1].buttons[0].generation, 1);

        // Waiting again on a different line without new buttons invalidates prior buttons.
        c.new_generation(true, true, false, Some(("A.ERB".into(), 11)));
        c.new_generation(true, true, false, Some(("A.ERB".into(), 12)));
        assert_eq!(c.last_button_generation(), 2);
    }

    #[test]
    fn html_printed_str_bounds() {
        let mut c = VirtualConsole::new();
        assert!(c.html_get_printed_str(-1).is_err());
        assert_eq!(c.html_get_printed_str(0).unwrap(), "");
        c.print("a");
        c.new_line();
        assert_eq!(c.html_get_printed_str(1).unwrap(), "");
        assert_eq!(c.html_get_printed_str(0).unwrap(), "<p align='left'><nobr>a</nobr></p>");
    }

    #[test]
    fn html_pop_printing_str_flushes_buffer() {
        let mut c = VirtualConsole::new();
        assert_eq!(c.html_pop_printing_str().unwrap(), "");
        c.print("pending");
        assert_eq!(c.html_pop_printing_str().unwrap(), "pending");
        assert!(c.line_is_empty());
        assert!(c.display_lines().is_empty());
    }

    #[test]
    fn positioned_html_fragment_joins_pending_line_without_nobr() {
        let mut c = VirtualConsole::new();
        let html = "<button pos='300' value='5'>map</button>";
        assert!(c.print_html(html, false).is_err());
        c.print("menu");
        c.print_html(html, true).unwrap();
        c.new_line();
        assert_eq!(c.plain_lines(), ["menumap"]);
        let button = &c.display_lines()[0].buttons[1];
        assert!(button.point_x_locked && button.is_button);
        assert_eq!(button.relative_point_x, 300);
    }

    #[test]
    fn print_html_flushes_pending_without_blank_line() {
        let mut c = VirtualConsole::new();
        c.print("a");
        c.print_html("<b>x</b>", false).unwrap();
        assert_eq!(c.plain_lines()[0], "a");
        assert!(c.line_is_empty());
        let before = c.logical_line_count();
        c.print_html("", false).unwrap();
        assert_eq!(c.logical_line_count(), before);
    }

    #[test]
    fn active_style_modes() {
        let mut c = VirtualConsole::new();
        let red = RgbColor::new(255, 0, 0);
        c.set_color(red);
        c.set_font_style(FontStyleFlags::BOLD);
        // Default style ignores the user style.
        assert_eq!(c.active_style().color, c.config().fore_color);
        assert_eq!(c.active_style().font_style, FontStyleFlags::REGULAR);
        c.set_use_user_style(true);
        assert_eq!(c.active_style().color, red);
        c.set_use_set_color_style(false);
        let s = c.active_style();
        assert_eq!(s.color, c.config().fore_color);
        assert!(!s.color_changed);
        assert_eq!(s.button_color, c.config().focus_color);
        assert_eq!(s.font_style, FontStyleFlags::BOLD);
    }

    #[test]
    fn output_log_emee_writes_utf8_bom_and_optional_header() {
        let mut c = console_with(|cfg| {
            cfg.drawable_width = 40;
            cfg.font_size = 20;
        });
        c.print("abcde");
        c.new_line();
        c.print("pending");

        let dir = std::env::temp_dir().join(format!("emuera_emee_log_{}", std::process::id()));
        let path = dir.join("output.txt");
        for (hide_info, info, expected) in [
            (false, Some("EM+EE \u{2605}"), "EM+EE \u{2605}\r\nabcd\r\ne\r\n"),
            (true, Some("EM+EE"), "abcd\r\ne\r\n"),
            (false, Some(" \t"), "abcd\r\ne\r\n"),
            (false, None, "abcd\r\ne\r\n"),
        ] {
            assert!(c.output_log_emee(&path, hide_info, info).unwrap());
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
            assert_eq!(&bytes[3..], expected.as_bytes());
        }
        assert!(!c.output_log_emee(&path.join("blocked.txt"), false, None).unwrap());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn output_log_writes_utf16le_bom_physical_lines() {
        let mut c = console_with(|cfg| cfg.drawable_width = 40);
        c.config.font_size = 20;
        c.print("abcde");
        c.new_line();
        c.print("pending");
        let path = std::env::temp_dir().join(format!("emuera_console_log_{}.txt", std::process::id()));
        let config = Config::default();
        assert!(c.output_log(&path, false, &config).unwrap());
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(text, "abcd\r\ne\r\n");
    }
    #[test]
    fn island_background_and_frontend_events() {
        let mut c = VirtualConsole::default();
        c.print_html_island("<button value='island'>a</button>", 0, None).unwrap();
        c.print_html_island("<div size='100,100'><button value='002'>b</button></div>", 1, None).unwrap();
        assert_eq!(c.html_island().len(), 2);
        assert!(c.display_lines().is_empty());
        assert!(c.has_active_button(true));
        assert!(c.matches_active_str_button("island"));
        assert!(c.matches_active_str_button("002"));
        assert!(c.matches_active_str_button("2"));
        assert!(c.matches_active_int_button(2));
        assert!(matches!(c.frontend_events().last(), Some(FrontendEvent::UpdateHtmlIsland(lines)) if lines.len() == 2));
        c.clear_html_island(None);
        assert!(!c.has_active_button(false));

        for (name, depth) in [("front", 0), ("Back", 9), ("back", 9)] {
            c.add_bg_image(name.to_owned(), depth, 0.5);
        }
        assert_eq!(c.bg_images().iter().map(|layer| layer.sprite_name.as_str()).collect::<Vec<_>>(), ["Back", "back", "front"]);
        assert_eq!(c.bg_images()[0].opacity, 0.5);
        c.remove_bg_image("BACK");
        assert_eq!(c.bg_images()[0].sprite_name, "back");
        let count = c.frontend_events().len();
        c.remove_bg_image("absent");
        assert_eq!(c.frontend_events().len(), count);
        c.print_html_island("text", 0, None).unwrap();
        c.clear_display();
        assert!(c.html_island().is_empty());
        assert_eq!(c.bg_images().len(), 2);
        c.clear_bg_images();
        assert!(matches!(c.frontend_events().last(), Some(FrontendEvent::UpdateBgImages(layers)) if layers.is_empty()));
    }

    #[test]
    fn html_island_orders_and_clears_by_layer() {
        let mut c = VirtualConsole::default();
        c.print_html_island("<button value='top'>top</button>", 99, None).unwrap();
        c.print_html_island("<button value='back'>back</button>", 98, None).unwrap();
        let texts = |console: &VirtualConsole| -> Vec<String> {
            console.html_island().iter().map(|line| line.to_plain_text()).collect()
        };
        assert_eq!(texts(&c), ["back", "top"]);

        let events_before = c.frontend_events().len();
        c.clear_html_island(Some(123));
        assert_eq!(c.frontend_events().len(), events_before);
        assert_eq!(texts(&c), ["back", "top"]);

        c.clear_html_island(Some(99));
        assert_eq!(texts(&c), ["back"]);
        assert!(c.matches_active_str_button("back"));
        assert!(!c.matches_active_str_button("top"));

        c.clear_html_island(None);
        assert!(c.html_island().is_empty());
    }

    #[test]
    fn nested_active_buttons_respect_generation_boundary() {
        let mut c = VirtualConsole::default();
        c.print_button_int("old", 3);
        c.new_line();
        c.generation += 1;
        c.print_button_int("cur", 4);
        c.new_line();
        assert_eq!(c.last_button_generation(), 1);
        assert!(c.matches_active_int_button(4));
        assert!(c.matches_active_str_button("4"));
        assert!(!c.matches_active_int_button(3));

        // Plain non-button text (generation == 0) must not terminate active-button scan.
        c.print("plain");
        c.new_line();
        assert!(c.has_active_button(false));
        assert!(c.matches_active_int_button(4));
        assert!(!c.matches_active_int_button(3));

        // Nested <div> buttons and html_island buttons remain active across generation advances.
        c.print_html("<div size='100,100'><button value='05'>divbtn</button></div>", false).unwrap();
        c.print_html_island("<button value='6'>island</button>", 0, None).unwrap();
        c.new_generation(true, true, false, Some(("A.ERB".into(), 10)));
        c.new_generation(true, true, false, Some(("A.ERB".into(), 11)));
        assert_eq!(c.last_button_generation(), 2);
        assert!(!c.matches_active_int_button(4));
        assert!(c.matches_active_int_button(5));
        assert!(c.matches_active_str_button("05"));
        assert!(c.matches_active_int_button(6));

        c.clear_html_island(None);
        assert!(!c.matches_active_int_button(6));
        assert!(c.matches_active_int_button(5));
    }

    #[test]
    fn tooltip_textbox_and_pending_line() {
        let mut c = VirtualConsole::default();
        assert!(c.pending_display_line().is_none());
        c.print("pending");
        assert_eq!(c.pending_display_line().unwrap().to_plain_text(), "pending");
        assert!(c.display_lines().is_empty());
        c.new_line();
        assert_eq!(c.display_lines()[0].to_plain_text(), "pending");
        assert!(c.pending_display_line().is_none());

        c.set_tooltip_font(Some("Example".to_owned()));
        c.set_tooltip_font_size(25);
        c.set_tooltip_custom(true);
        c.set_tooltip_format(2);
        c.set_tooltip_img(true);
        let t = c.tooltip();
        assert_eq!((t.font_name.as_deref(), t.font_size, t.custom, t.format, t.img_mode),
            (Some("Example"), Some(25), true, 2, true));
        assert!(matches!(c.frontend_events().last(), Some(FrontendEvent::SetTooltipStyle(style)) if style == t));
        c.set_text_box("value".to_owned());
        assert!(matches!(c.frontend_events().last(), Some(FrontendEvent::SetTextBox(text)) if text == "value"));
    }

}
