//! Html2DisplayLine entry points.

use crate::buffer::{buttons_to_display_lines};
use crate::measure::{StringMeasure};
use crate::parts::{DisplayButton, DisplayLine, DisplayPart, SpriteLookup};
use crate::style::{ConsoleConfig, DisplayLineAlignment, FontStyleFlags};
use emuera_core::html_text::{unescape};
use emuera_core::{EmueraError, StringStream};
use super::div::{take_div_contents, layout_div_vvii};
use super::tags::{State, text_part, tag_analyze};
use super::render::{display_lines_to_html};

/// `HtmlManager.Html2DisplayLine`.
///
/// Buttons take `generation` (C#: `Generation = parent.NewButtonGeneration`).
pub fn html_to_display_lines(
    html: &str,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    generation: i64,
) -> Result<Vec<DisplayLine>, EmueraError> {
    html_to_display_lines_with_sprites(html, measure, cfg, generation, None)
}

/// Measures the first rendered line in pixels or half-width character cells.
pub fn html_string_len(
    html: &str,
    return_pixel: bool,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<i64, EmueraError> {
    let lines = html_to_display_lines_with_sprites(html, measure, cfg, 0, sprites)?;
    let px = lines
        .first()
        .into_iter()
        .flat_map(|line| &line.buttons)
        .map(|button| i64::from(button.point_x) + i64::from(button.width))
        .max()
        .unwrap_or(0)
        .max(0);
    if return_pixel {
        Ok(px)
    } else {
        let half_px = i64::from((cfg.font_size / 2).max(1));
        Ok((px + half_px - 1) / half_px)
    }
}

/// Splits rendered HTML at a width expressed in half-width character cells.
pub fn html_split_to_width(
    html: &str,
    width_half_chars: i64,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<Vec<String>, EmueraError> {
    if html.is_empty() {
        return Ok(Vec::new());
    }
    if width_half_chars <= 0 {
        return Err(EmueraError::code("HTML width must be positive"));
    }
    let mut sub_cfg = cfg.clone();
    let width = width_half_chars.min(i64::from(i32::MAX / 64)) as i32;
    sub_cfg.drawable_width = width.saturating_mul((cfg.font_size / 2).max(1));
    let lines = html_to_display_lines_with_sprites(html, measure, &sub_cfg, 0, sprites)?;
    Ok(lines
        .iter()
        .map(|line| display_lines_to_html(std::slice::from_ref(line), false, &sub_cfg))
        .collect())
}

/// Splits rendered HTML at `width_half_chars` into `(first_line, remaining_html)`.
pub fn html_substring_pair(
    html: &str,
    width_half_chars: i64,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<(String, String), EmueraError> {
    if html.is_empty() {
        return Ok((String::new(), String::new()));
    }
    if width_half_chars <= 0 {
        return Ok((String::new(), html.to_owned()));
    }
    let mut sub_cfg = cfg.clone();
    let width = width_half_chars.min(i64::from(i32::MAX / 64)) as i32;
    sub_cfg.drawable_width = width.saturating_mul((cfg.font_size / 2).max(1));
    let lines = html_to_display_lines_with_sprites(html, measure, &sub_cfg, 0, sprites)?;
    let Some((first, rest)) = lines.split_first() else {
        return Ok((String::new(), String::new()));
    };
    let head = display_lines_to_html(std::slice::from_ref(first), false, &sub_cfg);
    let mut tail = String::new();
    for (idx, line) in rest.iter().enumerate() {
        if idx > 0 && line.is_logical_line {
            tail.push_str("<br>");
        }
        tail.push_str(&display_lines_to_html(std::slice::from_ref(line), false, &sub_cfg));
    }
    Ok((head, tail))
}

/// Like [`html_to_display_lines`], resolving `<img src=...>` through `sprites` so that
/// known sprites get their real geometry (`ImagePart::with_sprite_size`).
pub fn html_to_display_lines_with_sprites(
    html: &str,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    generation: i64,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<Vec<DisplayLine>, EmueraError> {
    parse_display_lines(
        html,
        ParseLinesOpts {
            measure,
            cfg,
            generation,
            sprites,
            in_div: false,
            buttons_out: None,
            inherited: None,
        },
    )
}

/// `Html2ButtonList` (EM+EE `HTML_PRINT str, <non-zero>`): the HTML's buttons for the print
/// buffer, with `None` marking each `<br>` line break.
pub fn html_to_button_list_with_sprites(
    html: &str,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    generation: i64,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<Vec<Option<DisplayButton>>, EmueraError> {
    let mut out = Vec::new();
    parse_display_lines(
        html,
        ParseLinesOpts {
            measure,
            cfg,
            generation,
            sprites,
            in_div: false,
            buttons_out: Some(&mut out),
            inherited: None,
        },
    )?;
    Ok(out)
}

/// Rendering context and nesting options for [`parse_display_lines`].
pub(super) struct ParseLinesOpts<'a> {
    pub(super) measure: &'a dyn StringMeasure,
    pub(super) cfg: &'a ConsoleConfig,
    pub(super) generation: i64,
    pub(super) sprites: Option<&'a dyn SpriteLookup>,
    pub(super) in_div: bool,
    pub(super) buttons_out: Option<&'a mut Vec<Option<DisplayButton>>>,
    pub(super) inherited: Option<&'a State>,
}

pub(super) fn parse_display_lines(
    html: &str,
    opts: ParseLinesOpts<'_>,
) -> Result<Vec<DisplayLine>, EmueraError> {
    let ParseLinesOpts {
        measure,
        cfg,
        generation,
        sprites,
        in_div,
        buttons_out,
        inherited,
    } = opts;
    let gen_value = generation;
    let mut css: Vec<DisplayPart> = Vec::new();
    let mut buttons: Vec<Option<DisplayButton>> = Vec::new();
    let mut st = StringStream::new(html);
    let has_comment = html.contains("<!--");
    let has_return = html.contains('\n');
    let mut state = State::new();
    state.in_div = in_div;
    if let Some(outer) = inherited {
        state.font_style = outer.font_style;
        state.font_tags = outer.font_tags.clone();
    }
    while !st.eos() {
        let mut found = st.find_char('<');
        if has_return
            && let Some(r) = st.find_char('\n')
            && found.is_none_or(|f| f > r)
        {
            found = Some(r);
        }
        match found {
            None => {
                let txt = unescape(&st.substring_from_current())?;
                css.push(text_part(txt, &state, cfg));
                if state.flag_p_closed {
                    return Err(EmueraError::code("</p>の後にテキストがあります"));
                }
                if state.flag_nobr_closed {
                    return Err(EmueraError::code("</nobr>の後にテキストがあります"));
                }
                break;
            }
            Some(f) if f > 0 => {
                if state.flag_p_closed {
                    return Err(EmueraError::code("</p>の後にテキストがあります"));
                }
                if state.flag_nobr_closed {
                    return Err(EmueraError::code("</nobr>の後にテキストがあります"));
                }
                let txt = unescape(&st.substring(st.position(), f))?;
                css.push(text_part(txt, &state, cfg));
                state.line_head = false;
                st.jump(f);
            }
            Some(_) => {}
        }
        // Comment tags are special-cased.
        if has_comment && st.current_equal_to("<!--") {
            st.jump(4);
            let Some(end) = st.find_str("-->") else {
                return Err(EmueraError::code("コメンdト終了タグ\"-->\"がみつかりません"));
            };
            st.jump(end + 3);
            continue;
        }
        if has_return && st.current() == '\n' {
            // A newline in the text behaves as <br>.
            state.flag_br = true;
            st.shift_next();
        } else {
            st.shift_next();
            let clear = clear_button_policy(&state);
            let depth = state.clear_button_stack.len();
            let part = tag_analyze(&mut state, &mut st, cfg, sprites)?;
            if depth != state.clear_button_stack.len() && !css.is_empty() {
                buttons.push(Some(css_to_button(&mut css, &state, cfg, gen_value, clear)));
            }
            if st.current() != '>' {
                return Err(EmueraError::code("タグ終端'>'が見つかりません"));
            }
            let starts_div = matches!(&part, Some(DisplayPart::Div(_)));
            if let Some(p) = part {
                css.push(p);
            }
            st.shift_next();
            if starts_div {
                let Some(DisplayPart::Div(div)) = css.last_mut() else { unreachable!() };
                if div.vvii {
                    let inner = take_div_contents(&mut st, true)?;
                    layout_div_vvii(div, &inner, &state, measure, cfg, generation, sprites)?;
                } else {
                    let inner = take_div_contents(&mut st, false)?;
                    let horizontal = [&div.box_model.margin, &div.box_model.border_width, &div.box_model.padding]
                        .into_iter()
                        .flat_map(|sides| [sides.left, sides.right])
                        .map(|side| i64::from(side.resolve_px(cfg.font_size)))
                        .sum::<i64>();
                    let inner_w = (i64::from(div.width) - horizontal).clamp(1, i64::from(i32::MAX)) as i32;
                    let sub_cfg = ConsoleConfig { drawable_width: inner_w, window_x: inner_w, ..cfg.clone() };
                    div.children = parse_display_lines(
                        &inner,
                        ParseLinesOpts {
                            measure,
                            cfg: &sub_cfg,
                            generation,
                            sprites,
                            in_div: true,
                            buttons_out: None,
                            inherited: None,
                        },
                    )?;
                }
            }
        }

        if state.flag_br {
            state.last_button_tag = state.current_button_tag.clone();
            if !css.is_empty() {
                buttons.push(Some(css_to_button(&mut css, &state, cfg, gen_value, clear_button_policy(&state))));
            }
            buttons.push(None);
        }
        if state.flag_button && !css.is_empty() {
            buttons.push(Some(css_to_button(&mut css, &state, cfg, gen_value, clear_button_policy(&state))));
        }
        state.flag_br = false;
        state.flag_button = false;
        state.last_button_tag = state.current_button_tag.clone();
    }
    // </nobr> and </p> may be omitted. VVII (AngleSharp) closes any open element at the end.
    if !cfg.emuera_net_vvii
        && (state.current_button_tag.is_some()
        || state.font_style != FontStyleFlags::REGULAR
        || !state.font_tags.is_empty()
        || !state.clear_button_stack.is_empty())
    {
        return Err(EmueraError::code("閉じられていないタグがあります"));
    }
    if !css.is_empty() {
        buttons.push(Some(css_to_button(&mut css, &state, cfg, gen_value, clear_button_policy(&state))));
    }

    if buttons.iter().flatten().any(|b| b.point_x_locked) {
        // HTML_PRINT ..., 1 appends a fragment to the pending line. Only
        // standalone lines must declare their own no-wrap layout.
        if buttons_out.is_none() && !state.flag_nobr {
            return Err(EmueraError::code(
                "<nobr>が設定されていない行ではpos属性は使用できません",
            ));
        }
        if state.alignment != DisplayLineAlignment::Left {
            return Err(EmueraError::code(
                "alignがleftでない行ではpos属性は使用できません",
            ));
        }
    }
    if let Some(out) = buttons_out {
        *out = buttons;
        return Ok(Vec::new());
    }
    let mut lines = buttons_to_display_lines(buttons, measure, cfg, state.flag_nobr, false);
    for line in &mut lines {
        line.set_alignment(state.alignment, cfg);
    }
    Ok(lines)
}

pub(super) fn clear_button_policy(state: &State) -> Option<bool> {
    (!state.clear_button_stack.is_empty())
        .then(|| state.clear_button_stack.iter().any(|&no_tooltip| no_tooltip))
}

pub(super) fn clear_button(button: &mut DisplayButton, no_tooltip: bool) {
    button.is_button = false;
    button.is_integer = false;
    button.input_int = 0;
    button.input_str = None;
    if no_tooltip {
        button.title = None;
    }
    for part in &mut button.parts {
        if let DisplayPart::Div(div) = part {
            for child in div.children.iter_mut().flat_map(|line| &mut line.buttons) {
                clear_button(child, no_tooltip);
            }
        }
    }
}

/// `cssToButton`: turns the pending parts into one button, using `LastButtonTag`.
pub(super) fn css_to_button(
    css: &mut Vec<DisplayPart>,
    state: &State,
    cfg: &ConsoleConfig,
    generation: i64,
    clear: Option<bool>,
) -> DisplayButton {
    let parts = std::mem::take(css);
    let mut ret = match &state.last_button_tag {
        Some(tag) if tag.is_button => {
            let value = tag.value_str.clone().unwrap_or_default();
            if tag.is_integer {
                DisplayButton::new_int_str(parts, tag.value_int, value, generation)
            } else {
                DisplayButton::new_str(parts, value, generation)
            }
        }
        _ => DisplayButton::new(parts),
    };
    if let Some(tag) = &state.last_button_tag {
        ret.title = tag.title.clone();
        if tag.point_x_locked {
            ret.lock_point_x(tag.point_x, cfg);
        }
    }
    if let Some(no_tooltip) = clear {
        clear_button(&mut ret, no_tooltip);
    }
    if ret.parts.iter().any(|part| matches!(part, DisplayPart::Div(_))) {
        ret.generation = generation;
    }
    ret
}

