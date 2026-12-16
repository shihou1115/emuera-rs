//! HTML analysis state and tag handling.

use crate::parts::{DisplayPart, ImagePart, ShapePart, SpriteLookup, StyledStringPart};
use crate::style::{MixedNum, ConsoleConfig, DisplayLineAlignment, FontStyleFlags, StringStyle};
use emuera_core::lexer::{NoMacros};
use emuera_core::html_text::{unescape};
use emuera_core::{EmueraError, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer, StringStream, WordCollection};
use super::util::{dotnet_i32_try_parse, dotnet_i64_try_parse, unpack_color, tag_error, dup_attr, unknown_attr, no_attr, string_to_color_i32};
use super::div::{read_attr, read_html_attrs, parse_div, parse_div_vvii};

// ---------------------------------------------------------------------------
// Html2DisplayLine
// ---------------------------------------------------------------------------

/// `HtmlAnalzeStateFontTag`. Colours are packed `0xRRGGBB`, `-1` = unset.
#[derive(Debug, Clone)]
pub(super) struct FontTag {
    pub(super) color: i32,
    pub(super) bcolor: i32,
    pub(super) font_name: Option<String>,
    /// VVII 版 `size` 属性 (px)。
    pub(super) size: Option<i32>,
}

/// `HtmlAnalzeStateButtonTag`.
#[derive(Debug, Clone)]
pub(super) struct ButtonTag {
    pub(super) is_button: bool,
    pub(super) is_button_tag: bool,
    pub(super) value_int: i64,
    pub(super) value_str: Option<String>,
    pub(super) title: Option<String>,
    pub(super) is_integer: bool,
    pub(super) point_x: i32,
    pub(super) point_x_locked: bool,
}

/// `HtmlAnalzeState`.
#[derive(Debug, Clone)]
pub(super) struct State {
    pub(super) line_head: bool,
    pub(super) font_style: i64,
    pub(super) font_tags: Vec<FontTag>,
    pub(super) flag_nobr: bool,
    pub(super) flag_p: bool,
    pub(super) flag_nobr_closed: bool,
    pub(super) flag_p_closed: bool,
    pub(super) alignment: DisplayLineAlignment,
    pub(super) last_button_tag: Option<ButtonTag>,
    pub(super) current_button_tag: Option<ButtonTag>,
    pub(super) flag_br: bool,
    pub(super) flag_button: bool,
    pub(super) in_div: bool,
    pub(super) clear_button_stack: Vec<bool>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            line_head: true,
            font_style: FontStyleFlags::REGULAR,
            font_tags: Vec::new(),
            flag_nobr: false,
            flag_p: false,
            flag_nobr_closed: false,
            flag_p_closed: false,
            alignment: DisplayLineAlignment::Left,
            last_button_tag: None,
            current_button_tag: None,
            flag_br: false,
            flag_button: false,
            in_div: false,
            clear_button_stack: Vec::new(),
        }
    }

    /// `GetSS`.
    pub(super) fn style(&self, cfg: &ConsoleConfig) -> StringStyle {
        let mut c = cfg.fore_color;
        let mut b = cfg.focus_color;
        let mut font_name = None;
        let mut font_size = None;
        let mut color_changed = false;
        if let Some(font) = self.font_tags.last() {
            font_name = font.font_name.as_deref();
            font_size = font.size;
            if font.color >= 0 {
                color_changed = true;
                c = unpack_color(font.color);
            }
            if font.bcolor >= 0 {
                b = unpack_color(font.bcolor);
            }
        }
        let mut style = StringStyle::with_color_state(c, color_changed, b, self.font_style, font_name, cfg);
        style.font_size = font_size;
        style
    }
}

pub(super) fn text_part(text: String, state: &State, cfg: &ConsoleConfig) -> DisplayPart {
    DisplayPart::Text(StyledStringPart::new(text, state.style(cfg), cfg))
}

/// 終了タグ `</tag>` の処理。
pub(super) fn end_tag(state: &mut State, tag: &str) -> Result<(), EmueraError> {
    let lower = tag.to_lowercase();
    let end_style = match lower.as_str() {
        "b" => Some(FontStyleFlags::BOLD),
        "i" => Some(FontStyleFlags::ITALIC),
        "u" => Some(FontStyleFlags::UNDERLINE),
        "s" => Some(FontStyleFlags::STRIKEOUT),
        _ => None,
    };
    if let Some(es) = end_style {
        if state.font_style & es == 0 {
            return Err(EmueraError::code(format!("</{tag}>の前に<{tag}>がありません")));
        }
        state.font_style ^= es;
        return Ok(());
    }
    match lower.as_str() {
        "clearbutton" => {
            if state.clear_button_stack.pop().is_none() {
                return Err(EmueraError::code("</clearbutton>の前に<clearbutton>がありません"));
            }
        }
        "p" => {
            if !state.flag_p || state.flag_p_closed {
                return Err(EmueraError::code("</p>の前に<p>がありません"));
            }
            state.flag_p_closed = true;
        }
        "nobr" => {
            if !state.flag_nobr || state.flag_nobr_closed {
                return Err(EmueraError::code("</nobr>の前に<nobr>がありません"));
            }
            state.flag_nobr_closed = true;
        }
        "font" => {
            if state.font_tags.pop().is_none() {
                return Err(EmueraError::code("</font>の前に<font>がありません"));
            }
        }
        "button" => {
            if !state.current_button_tag.as_ref().is_some_and(|t| t.is_button_tag) {
                return Err(EmueraError::code("</button>の前に<button>がありません"));
            }
            state.current_button_tag = None;
            state.flag_button = true;
        }
        "nonbutton" => {
            if !state.current_button_tag.as_ref().is_some_and(|t| !t.is_button_tag) {
                return Err(EmueraError::code(
                    "</nonbutton>の前に<nonbutton>がありません",
                ));
            }
            state.current_button_tag = None;
            state.flag_button = true;
        }
        _ => {
            return Err(EmueraError::code(format!("終了タグ</{tag}>は解釈できません")));
        }
    }
    Ok(())
}

pub(super) fn tag_analyze(
    state: &mut State,
    st: &mut StringStream,
    cfg: &ConsoleConfig,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<Option<DisplayPart>, EmueraError> {
    if st.current() == '/' {
        st.shift_next();
        let Some(found) = st.find_char('>') else {
            st.seek_end();
            return Ok(None); // the caller reports the missing '>'
        };
        let tag = st.substring(st.position(), found).trim().to_string();
        st.jump(found);
        // VVII は AngleSharp (HTML5) で読むため、対応する開始タグの無い終了タグや未知の終了タグ
        // (`</fontsize>` など) は無視される。
        if let Err(err) = end_tag(state, &tag)
            && !cfg.emuera_net_vvii
        {
            return Err(err);
        }
        return Ok(None);
    }

    // Start tag. Macros are never expanded here.
    let opts = LexOptions {
        use_macro: false,
        ..LexOptions::default()
    };
    let tag = LexicalAnalyzer::read_single_identifier(st, &opts)?;
    if cfg.emuera_net_vvii && tag.eq_ignore_ascii_case("div") {
        // VVII は AngleSharp で HTML として読むため、属性は字句解析せず HTML の規則で拾う。
        let attrs = read_html_attrs(st)?;
        return Ok(Some(DisplayPart::Div(parse_div_vvii(attrs, cfg)?)));
    }
    LexicalAnalyzer::skip_white_space(st, &opts);
    let mut wc: Option<WordCollection> = None;
    if st.current() != '>' {
        wc = Some(LexicalAnalyzer::analyse(
            st,
            LexEndWith::GreaterThan,
            LexAnalyzeFlag::ALLOW_ASSIGNMENT.union(LexAnalyzeFlag::ALLOW_SINGLE_QUOTATION_STR),
            &opts,
            &NoMacros,
            None,
        )?);
    }
    if tag.is_empty() {
        return Err(tag_error(st));
    }
    let lower = tag.to_lowercase();
    let new_style = match lower.as_str() {
        "b" => Some(FontStyleFlags::BOLD),
        "i" => Some(FontStyleFlags::ITALIC),
        "u" => Some(FontStyleFlags::UNDERLINE),
        "s" => Some(FontStyleFlags::STRIKEOUT),
        _ => None,
    };
    if let Some(ns) = new_style {
        if wc.is_some() {
            return Err(EmueraError::code(format!("<{tag}>タグにに属性が設定されています")));
        }
        if state.font_style & ns != 0 {
            return Err(EmueraError::code(format!("<{tag}>が二重に使われています")));
        }
        state.font_style |= ns;
        return Ok(None);
    }
    match lower.as_str() {
        "br" => {
            if wc.is_some() {
                return Err(EmueraError::code(format!("<{tag}>タグにに属性が設定されています")));
            }
            state.flag_br = true;
            Ok(None)
        }
        "nobr" => {
            if wc.is_some() {
                return Err(EmueraError::code(format!("<{tag}>タグに属性が設定されています")));
            }
            if !state.line_head {
                return Err(EmueraError::code("<nobr>が行頭以外で使われています"));
            }
            if state.flag_nobr {
                return Err(EmueraError::code("<nobr>が2度以上使われています"));
            }
            state.flag_nobr = true;
            Ok(None)
        }
        "p" => {
            let Some(mut wc) = wc else {
                return Err(EmueraError::code(format!("<{tag}>タグに属性が設定されていません")));
            };
            if !state.line_head {
                return Err(EmueraError::code("<p>が行頭以外で使われています"));
            }
            // C# checks FlagNobr here (not FlagP): kept as-is for compatibility.
            if state.flag_nobr {
                return Err(EmueraError::code("<p>が2度以上使われています"));
            }
            let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
            if !wc.eol() {
                return Err(tag_error(st));
            }
            if !name.eq_ignore_ascii_case("align") {
                return Err(EmueraError::code(format!("<p>タグの属性名{name}は解釈できません")));
            }
            let value = unescape(&raw)?;
            state.alignment = match value.to_lowercase().as_str() {
                "left" => DisplayLineAlignment::Left,
                "center" => DisplayLineAlignment::Center,
                "right" => DisplayLineAlignment::Right,
                _ => return Err(EmueraError::code(format!("属性値{raw}は解釈できません"))),
            };
            state.flag_p = true;
            Ok(None)
        }
        "div" => {
            if state.in_div {
                return Err(EmueraError::code("<div>タグが入れ子にされています"));
            }
            Ok(Some(DisplayPart::Div(parse_div(wc.ok_or_else(|| no_attr(&tag))?, st, cfg)?)))
        }
        "clearbutton" => {
            let mut no_tooltip = false;
            if let Some(mut wc) = wc {
                let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
                if !name.eq_ignore_ascii_case("notooltip") {
                    return Err(unknown_attr(&tag, &name));
                }
                if !wc.eol() {
                    return Err(tag_error(st));
                }
                let value = unescape(&raw)?;
                no_tooltip = match value.to_ascii_lowercase().as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return Err(tag_error(st)),
                };
            }
            state.clear_button_stack.push(no_tooltip);
            Ok(None)
        }
        "img" => {
            let Some(mut wc) = wc else {
                return Err(no_attr(&tag));
            };
            let (mut src, mut srcb, mut srcm) = (None, None, None);
            let (mut height, mut width, mut ypos) = (None, None, None);
            let mut seen = std::collections::HashSet::new();
            while !wc.eol() {
                let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
                let key = name.to_ascii_lowercase();
                if !seen.insert(key.clone()) {
                    return Err(dup_attr(&tag, &name));
                }
                let value = unescape(&raw)?;
                let parse_num = || MixedNum::parse(&value).map_err(|_| EmueraError::code(format!(
                    "<{tag}>タグの{name}属性の属性値が数値として解釈できません"
                )));
                match key.as_str() {
                    "src" => src = Some(value),
                    "srcb" => srcb = Some(value),
                    "srcm" => srcm = Some(value),
                    "height" => height = Some(parse_num()?),
                    "width" => width = Some(parse_num()?),
                    "ypos" => ypos = Some(parse_num()?),
                    _ if cfg.emuera_net_vvii => {} // VVII: AngleSharp ignores unknown attributes (e.g. `xpos`).
                    _ => return Err(unknown_attr(&tag, &name)),
                }
            }
            let Some(src) = src else {
                return Err(EmueraError::code(format!("<{tag}>タグにsrc属性が設定されていません")));
            };
            Ok(Some(DisplayPart::Image(ImagePart::with_mixed_dims(
                &src, srcb.as_deref(), srcm, [height, width, ypos].map(Option::unwrap_or_default),
                sprites.and_then(|s| s.sprite_size(&src)), cfg,
            ))))
        }
        "shape" => {
            let Some(mut wc) = wc else {
                return Err(no_attr(&tag));
            };
            let mut param: Option<Vec<MixedNum>> = None;
            let mut shape_type: Option<String> = None;
            let mut color = -1i32;
            let mut bcolor = -1i32;
            while !wc.eol() {
                let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
                let value = unescape(&raw)?;
                match name.to_lowercase().as_str() {
                    "color" => {
                        if color >= 0 {
                            return Err(dup_attr(&tag, &name));
                        }
                        color = string_to_color_i32(&value)?;
                    }
                    "bcolor" => {
                        if bcolor >= 0 {
                            return Err(dup_attr(&tag, &name));
                        }
                        bcolor = string_to_color_i32(&value)?;
                    }
                    "type" => {
                        if shape_type.is_some() {
                            return Err(dup_attr(&tag, &name));
                        }
                        shape_type = Some(value);
                    }
                    "param" => {
                        if param.is_some() {
                            return Err(dup_attr(&tag, &name));
                        }
                        let parsed = value
                            .split(',')
                            .map(MixedNum::parse)
                            .collect::<Result<Vec<_>, _>>()
                            .map_err(|_| {
                                EmueraError::code(format!(
                                    "<{tag}>タグの{name}属性の属性値が数値として解釈できません"
                                ))
                            })?;
                        param = Some(parsed);
                    }
                    _ if cfg.emuera_net_vvii => {}
                    _ => return Err(unknown_attr(&tag, &name)),
                }
            }
            let Some(param) = param else {
                return Err(EmueraError::code(format!(
                    "<{tag}>タグにparam属性が設定されていません"
                )));
            };
            let Some(shape_type) = shape_type else {
                return Err(EmueraError::code(format!(
                    "<{tag}>タグにtype属性が設定されていません"
                )));
            };
            let c = if color >= 0 { unpack_color(color) } else { cfg.fore_color };
            let b = if bcolor >= 0 { unpack_color(bcolor) } else { cfg.focus_color };
            Ok(Some(DisplayPart::Shape(ShapePart::create_mixed(
                &shape_type,
                &param,
                c,
                b,
                color >= 0,
                cfg,
            ))))
        }
        "button" | "nonbutton" => {
            if state.current_button_tag.is_some() {
                return Err(EmueraError::code("<button>又は<nonbutton>が入れ子にされています"));
            }
            let is_button = lower == "button";
            let mut btn = ButtonTag {
                is_button: true,
                is_button_tag: true,
                value_int: 0,
                value_str: None,
                title: None,
                is_integer: false,
                point_x: 0,
                point_x_locked: false,
            };
            let mut value: Option<String> = None;
            if let Some(mut wc) = wc {
                while !wc.eol() {
                    let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
                    let attr_value = unescape(&raw)?;
                    match name.to_lowercase().as_str() {
                        "value" => {
                            if !is_button {
                                return Err(EmueraError::code(format!(
                                    "<{tag}>タグにvalue属性が設定されています"
                                )));
                            }
                            if value.is_some() {
                                return Err(dup_attr(&tag, &name));
                            }
                            value = Some(attr_value);
                        }
                        "title" => {
                            if btn.title.is_some() {
                                return Err(dup_attr(&tag, &name));
                            }
                            btn.title = Some(if is_button {
                                attr_value.replace("<br>", "\n").replace("<bR>", "\n").replace("<Br>", "\n").replace("<BR>", "\n")
                            } else {
                                attr_value
                            });
                        }
                        "pos" => {
                            if btn.point_x_locked {
                                return Err(dup_attr(&tag, &name));
                            }
                            let pos = dotnet_i32_try_parse(&attr_value).ok_or_else(|| {
                                EmueraError::code(format!(
                                    "<{tag}>タグのpos属性の属性値が数値として解釈できません"
                                ))
                            })?;
                            btn.point_x = pos;
                            btn.point_x_locked = true;
                        }
                        _ if cfg.emuera_net_vvii => {}
                        _ => return Err(unknown_attr(&tag, &name)),
                    }
                }
            }
            if is_button {
                let parsed = value.as_deref().and_then(dotnet_i64_try_parse);
                btn.is_integer = parsed.is_some();
                btn.value_int = parsed.unwrap_or(0);
                btn.value_str = value.clone();
            }
            btn.is_button = value.is_some();
            btn.is_button_tag = is_button;
            state.current_button_tag = Some(btn);
            state.flag_button = true;
            Ok(None)
        }
        "font" => {
            let Some(mut wc) = wc else {
                return Err(no_attr(&tag));
            };
            let mut font = FontTag {
                color: -1,
                bcolor: -1,
                font_name: None,
                size: None,
            };
            while !wc.eol() {
                let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
                let value = unescape(&raw)?;
                match name.to_lowercase().as_str() {
                    "color" => {
                        if font.color >= 0 {
                            return Err(dup_attr(&tag, &name));
                        }
                        font.color = string_to_color_i32(&value)?;
                    }
                    "bcolor" => {
                        if font.bcolor >= 0 {
                            return Err(dup_attr(&tag, &name));
                        }
                        font.bcolor = string_to_color_i32(&value)?;
                    }
                    "face" => {
                        if font.font_name.is_some() {
                            return Err(dup_attr(&tag, &name));
                        }
                        font.font_name = Some(value);
                    }
                    // VVII 版 Emuera.NET: `size` は文字サイズ (`px` 付きは px、無しはフォントサイズの %)。
                    // AngleSharp で解析するため、未知の属性は無視される。
                    "size" if cfg.emuera_net_vvii => {
                        font.size = Some(
                            MixedNum::parse(value.trim())
                                .map_err(|_| EmueraError::code(format!("<{tag}>タグのsize属性の値{value}を数値として解釈できません")))?
                                .resolve_px(cfg.font_size),
                        );
                    }
                    _ if cfg.emuera_net_vvii => {}
                    _ => return Err(unknown_attr(&tag, &name)),
                }
            }
            // Inside another <font>, unset attributes inherit from the outer tag.
            if let Some(old) = state.font_tags.last() {
                if font.color < 0 {
                    font.color = old.color;
                }
                if font.bcolor < 0 {
                    font.bcolor = old.bcolor;
                }
                if font.font_name.is_none() {
                    font.font_name = old.font_name.clone();
                }
                // VVII: `FontSize = ParseSizeValue(size, Config.FontSize)` — size is not inherited.
            }
            state.font_tags.push(font);
            Ok(None)
        }
        _ => Err(tag_error(st)),
    }
}

