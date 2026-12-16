//! DisplayLine2Html.

use crate::parts::{DivPart, DisplayLine, DisplayPart};
use crate::style::{DivDisplayMode, MixedNum, ConsoleConfig, DisplayLineAlignment, FontStyleFlags, StringStyle};
use emuera_core::{RgbColor};
use super::util::{escape};

// ---------------------------------------------------------------------------
// DisplayLine2Html
// ---------------------------------------------------------------------------

pub(super) fn hex6(c: RgbColor) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

pub(super) fn font_changed(style: &StringStyle, cfg: &ConsoleConfig) -> bool {
    let name_default = style
        .font_name
        .as_deref()
        .is_none_or(|n| n == cfg.font_name);
    !(name_default && !style.color_changed && style.button_color == cfg.focus_color && style.font_size.is_none())
}

/// `getStringStyleStartingTag`.
pub(super) fn style_start_tag(style: &StringStyle, cfg: &ConsoleConfig) -> String {
    let changed = font_changed(style, cfg);
    if !changed && style.font_style == FontStyleFlags::REGULAR {
        return String::new();
    }
    let mut b = String::new();
    if changed {
        b.push_str("<font");
        if let Some(n) = style.font_name.as_deref()
            && n != cfg.font_name
        {
            b.push_str(" face='");
            b.push_str(&escape(n));
            b.push('\'');
        }
        if style.color_changed {
            b.push_str(" color='#");
            b.push_str(&hex6(style.color));
            b.push('\'');
        }
        if style.button_color != cfg.focus_color {
            b.push_str(" bcolor='#");
            b.push_str(&hex6(style.button_color));
            b.push('\'');
        }
        if let Some(px) = style.font_size {
            b.push_str(&format!(" size='{px}px'"));
        }
        b.push('>');
    }
    let fs = style.font_style;
    if FontStyleFlags::is_strikeout(fs) {
        b.push_str("<s>");
    }
    if FontStyleFlags::is_underline(fs) {
        b.push_str("<u>");
    }
    if FontStyleFlags::is_italic(fs) {
        b.push_str("<i>");
    }
    if FontStyleFlags::is_bold(fs) {
        b.push_str("<b>");
    }
    b
}

/// `getClosingStyleStartingTag`.
pub(super) fn style_end_tag(style: &StringStyle, cfg: &ConsoleConfig) -> String {
    let changed = font_changed(style, cfg);
    if !changed && style.font_style == FontStyleFlags::REGULAR {
        return String::new();
    }
    let mut b = String::new();
    let fs = style.font_style;
    if FontStyleFlags::is_bold(fs) {
        b.push_str("</b>");
    }
    if FontStyleFlags::is_italic(fs) {
        b.push_str("</i>");
    }
    if FontStyleFlags::is_underline(fs) {
        b.push_str("</u>");
    }
    if FontStyleFlags::is_strikeout(fs) {
        b.push_str("</s>");
    }
    if changed {
        b.push_str("</font>");
    }
    b
}

pub(super) fn write_div_html(out: &mut String, div: &DivPart, cfg: &ConsoleConfig) {
    use std::fmt::Write as _;
    let display = match div.display {
        DivDisplayMode::Relative => "relative",
        DivDisplayMode::Absolute => "absolute",
        DivDisplayMode::AbsoluteLeftTop => "absolute-lefttop",
        DivDisplayMode::AbsoluteLeftBottom => "absolute-leftbottom",
    };
    if div.vvii {
        let model = &div.box_model;
        let _ = write!(out, "<div xpos='{}px' ypos='{}px' width='{}px' height='{}px' display='{display}'",
            div.xpos, div.ypos, div.width, div.height);
        if model.padding.top != MixedNum::default() {
            let _ = write!(out, " padding='{}'", model.padding.top);
        }
        if model.border_width.top != MixedNum::default() {
            let _ = write!(out, " border_width='{}'", model.border_width.top);
        }
        if let Some(color) = model.border_color.top {
            let _ = write!(out, " border_color='#{}'", hex6(color));
        }
        if let Some(color) = model.background_color {
            let _ = write!(out, " background_color='#{}'", hex6(color));
        }
        if let Some(color) = model.hover_background_color {
            let _ = write!(out, " hover-background-color='#{}'", hex6(color));
        }
        out.push('>');
        out.push_str(&display_lines_to_html(&div.children, false, cfg));
        out.push_str("</div>");
        return;
    }
    let _ = write!(out, "<div rect='{}px,{}px,{}px,{}px' depth='{}' display='{display}'",
        div.xpos, div.ypos, div.width, div.height, div.depth);
    let model = &div.box_model;
    for (name, sides) in [("margin", model.margin), ("padding", model.padding),
        ("border", model.border_width), ("radius", model.border_radius)] {
        let _ = write!(out, " {name}='{},{},{},{}'", sides.top, sides.right, sides.bottom, sides.left);
    }
    if let Some(color) = model.background_color {
        let _ = write!(out, " color='#{}'", hex6(color));
    }
    let colors = model.border_color;
    if let [Some(t), Some(r), Some(b), Some(l)] = [colors.top, colors.right, colors.bottom, colors.left] {
        let _ = write!(out, " bcolor='#{},#{},#{},#{}'", hex6(t), hex6(r), hex6(b), hex6(l));
    }
    out.push('>');
    let needs_wrapper = div.children.first().is_some_and(|line| line.align != DisplayLineAlignment::Left)
        || div.children.iter().flat_map(|line| &line.buttons).any(|button| button.point_x_locked);
    out.push_str(&display_lines_to_html(&div.children, needs_wrapper, cfg));
    out.push_str("</div>");
}

/// `HtmlManager.DisplayLine2Html`. `need_p_and_nobr` wraps the result in
/// `<p align='..'><nobr>..</nobr></p>` using the first line's alignment.
pub fn display_lines_to_html(
    lines: &[DisplayLine],
    need_p_and_nobr: bool,
    cfg: &ConsoleConfig,
) -> String {
    let Some(first) = lines.first() else {
        return String::new();
    };
    let mut b = String::new();
    if need_p_and_nobr {
        b.push_str(match first.align {
            DisplayLineAlignment::Left => "<p align='left'>",
            DisplayLineAlignment::Center => "<p align='center'>",
            DisplayLineAlignment::Right => "<p align='right'>",
        });
        b.push_str("<nobr>");
    }
    for (i, line) in lines.iter().enumerate() {
        if i != 0 {
            b.push_str("<br>");
        }
        for button in &line.buttons {
            let title = button
                .title
                .as_deref()
                .filter(|t| !t.is_empty())
                .map(escape);
            let has_tag = button.is_button || title.is_some() || button.point_x_locked;
            if has_tag {
                if button.is_button {
                    b.push_str("<button value='");
                    b.push_str(&escape(button.input_str.as_deref().unwrap_or("")));
                    b.push('\'');
                } else {
                    b.push_str("<nonbutton");
                }
                if let Some(t) = &title {
                    b.push_str(" title='");
                    b.push_str(t);
                    b.push('\'');
                }
                if button.point_x_locked {
                    b.push_str(" pos='");
                    b.push_str(&button.relative_point_x.to_string());
                    b.push('\'');
                }
                b.push('>');
            }
            for part in &button.parts {
                match part {
                    DisplayPart::Text(t) => {
                        b.push_str(&style_start_tag(&t.style, cfg));
                        b.push_str(&escape(&t.text));
                        b.push_str(&style_end_tag(&t.style, cfg));
                    }
                    DisplayPart::Image(img) => b.push_str(&img.alt_text),
                    DisplayPart::Shape(s) => b.push_str(&s.alt_text),
                    DisplayPart::Div(div) => write_div_html(&mut b, div, cfg),
                }
            }
            if has_tag {
                b.push_str(if button.is_button {
                    "</button>"
                } else {
                    "</nonbutton>"
                });
            }
        }
    }
    if need_p_and_nobr {
        b.push_str("</nobr></p>");
    }
    b
}

