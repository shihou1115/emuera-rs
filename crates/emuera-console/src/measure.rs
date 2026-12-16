//! Text width measurement (`StringMeasure.cs`) behind a deterministic, GUI-free trait.

use emuera_core::{TextDrawingMode, UseLanguage, char_byte_len_lang};

/// East Asian wide / fullwidth characters that single-byte codepage fallback (`?`)
/// undercounts even though desktop fonts render them as 2 cells (e.g. U+301C `〜`, CJK/Hangul,
/// fullwidth punctuation/symbols, and wide pictographs such as `☕`).
fn is_wide_visual_char(c: char) -> bool {
    matches!(
        c as u32,
        0x1100..=0x115F
            | 0x2014..=0x2015
            | 0x2026
            | 0x2212
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2E80..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xA960..=0xA97C
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F000..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

fn visual_char_cells(c: char, lang: UseLanguage) -> i32 {
    if c.is_ascii() {
        1
    } else if char_byte_len_lang(c, lang) >= 2 || is_wide_visual_char(c) {
        2
    } else {
        1
    }
}

/// Measures rendered text width in pixels.
pub trait StringMeasure: Send {
    fn measure_text(&self, text: &str, font_name: &str, font_size: i32, font_style: i64) -> i32;
    fn clone_box(&self) -> Box<dyn StringMeasure>;
}

impl Clone for Box<dyn StringMeasure> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

/// Fixed-pitch measurement: every half-width cell is `font_size / 2` px wide,
/// full-width characters take two cells (`strlen_lang`), and `\t` expands to 8 spaces in
/// `Graphics`/`WinApi` modes (0 width in `TextRenderer`, matching `DrawText` without
/// `ExpandTabs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonospaceStringMeasure {
    pub use_language: UseLanguage,
    pub text_drawing_mode: TextDrawingMode,
}

impl MonospaceStringMeasure {
    pub fn new(use_language: UseLanguage) -> Self {
        Self::with_drawing_mode(use_language, TextDrawingMode::TextRenderer)
    }

    pub fn with_drawing_mode(use_language: UseLanguage, text_drawing_mode: TextDrawingMode) -> Self {
        Self { use_language, text_drawing_mode }
    }
}

impl Default for MonospaceStringMeasure {
    fn default() -> Self {
        Self::new(UseLanguage::Japanese)
    }
}

impl StringMeasure for MonospaceStringMeasure {
    fn measure_text(&self, text: &str, _font_name: &str, font_size: i32, _font_style: i64) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let cells: i32 = match (text.contains('\t'), self.text_drawing_mode) {
            // Windows TextRenderer.MeasureText/DrawText without ExpandTabs gives tabs 0 advance width.
            (true, TextDrawingMode::TextRenderer) => text
                .chars()
                .filter(|&c| c != '\t')
                .map(|c| visual_char_cells(c, self.use_language))
                .sum(),
            (true, _) => text
                .chars()
                .map(|c| if c == '\t' { 8 } else { visual_char_cells(c, self.use_language) })
                .sum(),
            (false, _) => text.chars().map(|c| visual_char_cells(c, self.use_language)).sum(),
        };
        cells * (font_size.max(1) / 2)
    }

    fn clone_box(&self) -> Box<dyn StringMeasure> {
        Box::new(*self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_fullwidth() {
        let m = MonospaceStringMeasure::default();
        assert_eq!(m.measure_text("", "f", 18, 0), 0);
        assert_eq!(m.measure_text("abc", "f", 18, 0), 27);
        assert_eq!(m.measure_text("あ", "f", 18, 0), 18);
        assert_eq!(m.measure_text("aあ", "f", 20, 1), 30);
    }

    #[test]
    fn tab_width_follows_drawing_mode_and_size_clamped() {
        let tr = MonospaceStringMeasure::default();
        assert_eq!(tr.measure_text("\t", "f", 16, 0), 0);
        assert_eq!(tr.measure_text("a\tb", "f", 16, 0), tr.measure_text("ab", "f", 16, 0));
        assert_eq!(tr.measure_text(" \t\t\t\t", "f", 16, 0), tr.measure_text(" ", "f", 16, 0));
        let gfx = MonospaceStringMeasure::with_drawing_mode(
            UseLanguage::Japanese,
            TextDrawingMode::Graphics,
        );
        assert_eq!(gfx.measure_text("\t", "f", 16, 0), 8 * 8);
        let win = MonospaceStringMeasure::with_drawing_mode(
            UseLanguage::Japanese,
            TextDrawingMode::WinApi,
        );
        assert_eq!(win.measure_text("\t", "f", 16, 0), 8 * 8);
        assert_eq!(tr.measure_text("a", "f", 0, 0), 0);
        assert_eq!(tr.measure_text("a", "f", 1, 0), 0);
        assert_eq!(tr.measure_text("a", "f", -5, 0), 0);
    }

    #[test]
    fn boxed_clone_works() {
        let b: Box<dyn StringMeasure> = Box::new(MonospaceStringMeasure::default());
        let c = b.clone();
        assert_eq!(b.measure_text("ab", "f", 16, 0), c.measure_text("ab", "f", 16, 0));
    }

    #[test]
    fn wide_unicode_outside_shift_jis_measures_two_cells() {
        let m = MonospaceStringMeasure::default();
        assert_eq!(m.measure_text("\u{301C}", "f", 18, 0), 18); // 〜 WAVE DASH
        assert_eq!(m.measure_text("\u{FF5E}", "f", 18, 0), 18); // ～ FULLWIDTH TILDE
        assert_eq!(m.measure_text("\u{2615}", "f", 18, 0), 18); // ☕ HOT BEVERAGE
        assert_eq!(m.measure_text("\u{D55C}", "f", 18, 0), 18); // 한 Hangul
        assert_eq!(m.measure_text("\u{FF71}", "f", 18, 0), 9); // ｱ halfwidth katakana
        assert_eq!(m.measure_text("[121]\u{301C}[123]", "f", 18, 0), 12 * 9);
    }
}