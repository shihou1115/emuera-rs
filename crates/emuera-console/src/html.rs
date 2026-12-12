//! HTML printing (`HtmlManager.cs`).
//!
//! Faithful port of Emuera 1.824's "pseudo HTML": `Escape`, `Unescape`, `HtmlTagSplit`,
//! `Html2PlainText`, `Html2DisplayLine` (with `tagAnalyze`, `cssToButton`,
//! `stringToColorInt32`) and `DisplayLine2Html`.
//!
//! Attribute lists are tokenised with the real [`LexicalAnalyzer`] (macros off,
//! assignment and single-quoted strings allowed) exactly like the C# code, so quoting and
//! `\` escapes inside attribute values behave the same.

use crate::buffer::buttons_to_display_lines;
use crate::measure::StringMeasure;
use crate::parts::{
    DivPart, DisplayButton, DisplayLine, DisplayPart, ImagePart, ShapePart, SpriteLookup, StyledStringPart,
};
use crate::style::{BoxSides, DivDisplayMode, MixedNum, StyledBoxModel, ConsoleConfig, DisplayLineAlignment, FontStyleFlags, StringStyle};
use emuera_core::lexer::NoMacros;
use emuera_core::{
    EmueraError, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer, OperatorCode,
    RgbColor, StringStream, Word, WordCollection, lookup_named_color,
};

// ---------------------------------------------------------------------------
// .NET number parsing helpers
// ---------------------------------------------------------------------------

/// .NET `char.IsWhiteSpace` subset accepted by `NumberStyles.Integer`.
fn is_dotnet_number_space(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{D}' | ' ')
}

/// `Int64.TryParse` / `Int32.TryParse` with `NumberStyles.Integer`: surrounding whitespace,
/// optional leading sign, decimal digits, range-checked against `[min, max]`.
fn dotnet_try_parse(s: &str, min: i128, max: i128) -> Option<i128> {
    let t = s.trim_matches(is_dotnet_number_space);
    let (neg, digits) = match t.as_bytes().first()? {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i128 = 0;
    for b in digits.bytes() {
        v = v.checked_mul(10)?.checked_add(i128::from(b - b'0'))?;
        if v > max - min {
            return None;
        }
    }
    let v = if neg { -v } else { v };
    (min..=max).contains(&v).then_some(v)
}

/// `int.TryParse(s, out int)`.
fn dotnet_i32_try_parse(s: &str) -> Option<i32> {
    dotnet_try_parse(s, i128::from(i32::MIN), i128::from(i32::MAX)).map(|v| v as i32)
}

/// `Int64.TryParse(s, out long)`.
fn dotnet_i64_try_parse(s: &str) -> Option<i64> {
    dotnet_try_parse(s, i128::from(i64::MIN), i128::from(i64::MAX)).map(|v| v as i64)
}

/// `Convert.ToInt32(s, radix)` for radix 10 or 16 (`ParseNumbers.StringToInt`, `IsTight`):
/// no whitespace, optional sign (`-` only in base 10), optional `0x` prefix in base 16,
/// base-16 values are parsed as `u32` and reinterpreted as `i32`. `None` = exception.
fn convert_to_int32(s: &str, radix: u32) -> Option<i32> {
    let mut rest = s;
    let mut neg = false;
    if let Some(r) = rest.strip_prefix('-') {
        if radix != 10 {
            return None;
        }
        neg = true;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('+') {
        rest = r;
    }
    if radix == 16 && rest.len() >= 2 && (rest.starts_with("0x") || rest.starts_with("0X")) {
        rest = &rest[2..];
    }
    if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    if radix == 16 {
        let v = u32::from_str_radix(rest, 16).ok()?;
        Some(v as i32)
    } else {
        let v = rest.parse::<i64>().ok()?;
        let v = if neg { -v } else { v };
        i32::try_from(v).ok()
    }
}

// ---------------------------------------------------------------------------
// Escape / Unescape / split / plain text
// ---------------------------------------------------------------------------

/// `HtmlManager.Escape`: `& > < " '` become `&amp; &gt; &lt; &quot; &apos;`.
pub fn escape(input: &str) -> String {
    let mut b = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => b.push_str("&amp;"),
            '>' => b.push_str("&gt;"),
            '<' => b.push_str("&lt;"),
            '"' => b.push_str("&quot;"),
            '\'' => b.push_str("&apos;"),
            other => b.push(other),
        }
    }
    b
}

/// `HtmlManager.Unescape`: named references (`nbsp amp gt lt quot apos`, case-insensitive),
/// `&#nn;` and `&#xnn;`. Code points above `0xFFFF` (and lone surrogates, which a Rust
/// `char` cannot hold) are rejected like the C# code.
pub fn unescape(input: &str) -> Result<String, EmueraError> {
    if !input.contains('&') {
        return Ok(input.to_string());
    }
    let mut b = String::with_capacity(input.len());
    let mut index = 0usize;
    while index < input.len() {
        let Some(rel) = input[index..].find('&') else {
            b.push_str(&input[index..]);
            break;
        };
        let amp = index + rel;
        b.push_str(&input[index..amp]);
        let semi = match input[amp..].find(';') {
            None => return Err(EmueraError::code("'&'に対応する';'がみつかりません")),
            Some(1) => return Err(EmueraError::code("'&'と';'が連続しています")),
            Some(r) => amp + r,
        };
        let row = &input[amp + 1..semi];
        index = semi + 1;
        let word = row.to_lowercase();
        match word.as_str() {
            "nbsp" => b.push(' '),
            "amp" => b.push('&'),
            "gt" => b.push('>'),
            "lt" => b.push('<'),
            "quot" => b.push('"'),
            "apos" => b.push('\''),
            _ => {
                let bad = || EmueraError::code(format!("\"&{row};\"は適切な文字参照ではありません"));
                let Some(num) = word.strip_prefix('#') else {
                    return Err(bad());
                };
                let (radix, digits) = match num.strip_prefix('x') {
                    Some(hex) => (16, hex),
                    None => (10, num),
                };
                let unicode = convert_to_int32(digits, radix).ok_or_else(bad)?;
                let out_of_range = || {
                    EmueraError::code(format!(
                        "\"&{row};\"はUnicodeの範囲外です(サロゲートペアは使えません)"
                    ))
                };
                if !(0..=0xFFFF).contains(&unicode) {
                    return Err(out_of_range());
                }
                let ch = char::from_u32(unicode as u32).ok_or_else(out_of_range)?;
                b.push(ch);
            }
        }
    }
    Ok(b)
}

/// `HtmlManager.HtmlTagSplit`: splits into raw text runs and `<...>` tags (each tag runs from
/// a `<` to the next `>`). `None` when a `<` has no closing `>`.
pub fn html_tag_split(tag: &str) -> Option<Vec<String>> {
    let mut list = Vec::new();
    let mut rest = tag;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            list.push(rest.to_string());
            break;
        };
        if lt > 0 {
            list.push(rest[..lt].to_string());
            rest = &rest[lt..];
        }
        let gt = rest.find('>')?;
        list.push(rest[..=gt].to_string());
        rest = &rest[gt + 1..];
    }
    Some(list)
}

/// `HtmlManager.Html2PlainText`: `Regex.Replace(str, "\<[^<]*\>", "")` then [`unescape`].
///
/// The greedy `[^<]*` means each match runs from a `<` to the *last* `>` before the next `<`.
pub fn html_to_plain_text(html: &str) -> Result<String, EmueraError> {
    let mut out = String::with_capacity(html.len());
    let mut i = 0usize;
    while i < html.len() {
        let rest = &html[i..];
        if let Some(after) = rest.strip_prefix('<') {
            let span = after.find('<').map_or(after, |p| &after[..p]);
            if let Some(gt) = span.rfind('>') {
                i += gt + 2;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or('\0');
        out.push(c);
        i += c.len_utf8();
    }
    unescape(&out)
}

// ---------------------------------------------------------------------------
// Html2DisplayLine
// ---------------------------------------------------------------------------

/// `HtmlAnalzeStateFontTag`. Colours are packed `0xRRGGBB`, `-1` = unset.
#[derive(Debug, Clone)]
struct FontTag {
    color: i32,
    bcolor: i32,
    font_name: Option<String>,
    /// VVII 版 `size` 属性 (px)。
    size: Option<i32>,
}

/// `HtmlAnalzeStateButtonTag`.
#[derive(Debug, Clone)]
struct ButtonTag {
    is_button: bool,
    is_button_tag: bool,
    value_int: i64,
    value_str: Option<String>,
    title: Option<String>,
    is_integer: bool,
    point_x: i32,
    point_x_locked: bool,
}

/// `HtmlAnalzeState`.
#[derive(Debug, Clone)]
struct State {
    line_head: bool,
    font_style: i64,
    font_tags: Vec<FontTag>,
    flag_nobr: bool,
    flag_p: bool,
    flag_nobr_closed: bool,
    flag_p_closed: bool,
    alignment: DisplayLineAlignment,
    last_button_tag: Option<ButtonTag>,
    current_button_tag: Option<ButtonTag>,
    flag_br: bool,
    flag_button: bool,
    in_div: bool,
    clear_button_stack: Vec<bool>,
}

impl State {
    fn new() -> Self {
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
    fn style(&self, cfg: &ConsoleConfig) -> StringStyle {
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

fn unpack_color(v: i32) -> RgbColor {
    RgbColor::new(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
}

fn text_part(text: String, state: &State, cfg: &ConsoleConfig) -> DisplayPart {
    DisplayPart::Text(StyledStringPart::new(text, state.style(cfg), cfg))
}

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
struct ParseLinesOpts<'a> {
    measure: &'a dyn StringMeasure,
    cfg: &'a ConsoleConfig,
    generation: i64,
    sprites: Option<&'a dyn SpriteLookup>,
    in_div: bool,
    buttons_out: Option<&'a mut Vec<Option<DisplayButton>>>,
    inherited: Option<&'a State>,
}

fn parse_display_lines(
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

fn clear_button_policy(state: &State) -> Option<bool> {
    (!state.clear_button_stack.is_empty())
        .then(|| state.clear_button_stack.iter().any(|&no_tooltip| no_tooltip))
}

fn clear_button(button: &mut DisplayButton, no_tooltip: bool) {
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
fn css_to_button(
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

fn tag_error(st: &StringStream) -> EmueraError {
    EmueraError::code(format!(
        "html文字列\"{}\"のタグ解析中にエラーが発生しました",
        st.row_string()
    ))
}

fn dup_attr(tag: &str, name: &str) -> EmueraError {
    EmueraError::code(format!("<{tag}>タグに{name}属性が2度以上指定されています"))
}

fn unknown_attr(tag: &str, name: &str) -> EmueraError {
    EmueraError::code(format!("<{tag}>タグの属性名{name}は解釈できません"))
}

fn no_attr(tag: &str) -> EmueraError {
    EmueraError::code(format!("<{tag}>タグに属性が設定されていません"))
}

/// Reads one `name = 'value'` triple. `None` = malformed (the C# `goto error`).
/// Returns `(name, raw value)`.
fn read_attr(wc: &mut WordCollection) -> Option<(String, String)> {
    let word = match wc.current().map(|e| &e.word) {
        Some(Word::Identifier(s)) => Some(s.clone()),
        _ => None,
    };
    wc.shift_next();
    let op = matches!(
        wc.current().map(|e| &e.word),
        Some(Word::Operator(OperatorCode::Assignment))
    );
    wc.shift_next();
    let attr = match wc.current().map(|e| &e.word) {
        Some(Word::LiteralStr(s)) => Some(s.clone()),
        _ => None,
    };
    wc.shift_next();
    match (word, op, attr) {
        (Some(w), true, Some(a)) => Some((w, a)),
        _ => None,
    }
}

/// HTML の規則で開始タグの属性を読む (VVII / AngleSharp 互換)。`st` は終端の `>` を指して返る。
/// 名前は空白・`=`・`>`・引用符以外の連続、値は引用符付きか空白までで、値の無い属性 (`+` など) も許す。
/// 同じ名前は最初のものだけが有効。名前は小文字にそろえ、値は文字参照を展開して返す。
fn read_html_attrs(st: &mut StringStream) -> Result<Vec<(String, String)>, EmueraError> {
    let mut attrs: Vec<(String, String)> = Vec::new();
    let is_space = |c: char| c.is_whitespace() || c == '/';
    loop {
        while !st.eos() && is_space(st.current()) {
            st.shift_next();
        }
        if st.eos() || st.current() == '>' {
            return Ok(attrs);
        }
        let mut name = String::new();
        while !st.eos() && !is_space(st.current()) && !matches!(st.current(), '=' | '>') {
            name.push(st.current());
            st.shift_next();
        }
        while !st.eos() && st.current().is_whitespace() {
            st.shift_next();
        }
        let mut value = String::new();
        if st.current() == '=' {
            st.shift_next();
            while !st.eos() && st.current().is_whitespace() {
                st.shift_next();
            }
            if matches!(st.current(), '\'' | '"') {
                let quote = st.current();
                st.shift_next();
                while !st.eos() && st.current() != quote {
                    value.push(st.current());
                    st.shift_next();
                }
                st.shift_next();
            } else {
                while !st.eos() && !st.current().is_whitespace() && st.current() != '>' {
                    if st.current_equal_to("/>") {
                        st.shift_next();
                        break;
                    }
                    value.push(st.current());
                    st.shift_next();
                }
            }
        }
        let key = name.to_ascii_lowercase();
        if !key.is_empty() && !attrs.iter().any(|(k, _)| *k == key) {
            attrs.push((key, unescape(&value)?));
        }
    }
}

/// `tagAnalyze`: `st` points just past `<`; on return it must point at `>`.
// Scan tag boundaries without interpreting the child HTML. Attribute values and
// comments can contain text that looks like a closing div tag.
/// `nested` (VVII) では入れ子の `<div>` を数えて対応する `</div>` までを返し、閉じ忘れは末尾までとみなす。
fn take_div_contents(st: &mut StringStream, nested: bool) -> Result<String, EmueraError> {
    let start = st.position();
    let mut depth = 0usize;
    while let Some(offset) = st.find_char('<') {
        st.jump(offset);
        let tag_start = st.position();
        if st.current_equal_to("<!--") {
            st.jump(4);
            let Some(end) = st.find_str("-->") else {
                break;
            };
            st.jump(end + 3);
            continue;
        }
        st.shift_next();
        let name_start = st.position();
        let mut quote = None;
        while !st.eos() {
            let c = st.current();
            if let Some(delimiter) = quote {
                if !nested && c == '\\' {
                    st.shift_next();
                } else if c == delimiter {
                    quote = None;
                }
            } else if matches!(c, '\'' | '"') {
                quote = Some(c);
            } else if c == '>' {
                let tag = st.substring(name_start, st.position() - name_start);
                st.shift_next();
                if tag.trim().eq_ignore_ascii_case("/div") {
                    if depth == 0 {
                        return Ok(st.substring(start, tag_start - start));
                    }
                    depth -= 1;
                    break;
                }
                if tag.split_whitespace().next().is_some_and(|name| name.eq_ignore_ascii_case("div")) {
                    if !nested {
                        return Err(EmueraError::code("<div>タグが入れ子にされています"));
                    }
                    depth += 1;
                }
                break;
            }
            st.shift_next();
        }
    }
    if nested {
        st.seek_end();
        return Ok(st.substring(start, st.position() - start));
    }
    Err(EmueraError::code("</div>が見つかりません"))
}

fn parse_div(mut wc: WordCollection, st: &StringStream, cfg: &ConsoleConfig) -> Result<DivPart, EmueraError> {
    let mut box_model = StyledBoxModel::default();
    let mut dims = [None; 4];
    let mut depth = 0;
    let mut display = DivDisplayMode::default();
    let mut seen = std::collections::HashSet::new();
    while !wc.eol() {
        let (name, raw) = read_attr(&mut wc).ok_or_else(|| tag_error(st))?;
        let key = name.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            return Err(dup_attr("div", &name));
        }
        let value = unescape(&raw)?;
        let dimensions = match key.as_str() {
            "xpos" => Some((0, 1)),
            "ypos" => Some((1, 1)),
            "width" => Some((2, 1)),
            "height" => Some((3, 1)),
            "size" => Some((2, 2)),
            "rect" => Some((0, 4)),
            _ => None,
        };
        if let Some((start, count)) = dimensions {
            let mut values = value.split(',');
            for dim in &mut dims[start..start + count] {
                if dim.is_some() {
                    return Err(dup_attr("div", &name));
                }
                *dim = Some(MixedNum::parse(values.next().unwrap_or_default())?);
            }
            if values.next().is_some() {
                return Err(tag_error(st));
            }
            continue;
        }
        match key.as_str() {
            "depth" => depth = dotnet_i32_try_parse(&value).ok_or_else(|| tag_error(st))?,
            "display" if value.eq_ignore_ascii_case("absolute") => display = DivDisplayMode::Absolute,
            "display" if value.eq_ignore_ascii_case("relative") => display = DivDisplayMode::Relative,
            "display" => return Err(tag_error(st)),
            "color" => box_model.background_color = Some(unpack_color(string_to_color_i32(&value)?)),
            "bcolor" => box_model.border_color = BoxSides::parse_with(&value, |v| {
                string_to_color_i32(v).map(|c| Some(unpack_color(c)))
            })?,
            "border" => box_model.border_width = BoxSides::parse_with(&value, MixedNum::parse)?,
            "radius" => box_model.border_radius = BoxSides::parse_with(&value, MixedNum::parse)?,
            "margin" => box_model.margin = BoxSides::parse_with(&value, MixedNum::parse)?,
            "padding" => box_model.padding = BoxSides::parse_with(&value, MixedNum::parse)?,
            _ => return Err(unknown_attr("div", &name)),
        }
    }
    let [xpos, ypos, width, height] = dims.map(|dim| dim.map(|n| n.resolve_px(cfg.font_size)));
    let (Some(width @ 0..), Some(height @ 0..)) = (width, height) else {
        return Err(EmueraError::code("<div>タグには0以上のwidthとheightが必要です"));
    };
    Ok(DivPart {
        xpos: xpos.unwrap_or_default(), ypos: ypos.unwrap_or_default(), width, height,
        depth, display, box_model, children: Vec::new(), point_x: 0, vvii: false,
    })
}

/// 幅・高さの指定がない VVII の `<div>` (中身から自動計算する)。
const VVII_DIV_AUTO: i32 = -1;

/// VVII 版 Emuera.NET の `<div>` (`HtmlManager.Html2DisplayLine` の `case "DIV"`)。
/// 属性は AngleSharp の `GetAttribute` で読むため、未知の属性や重複は無視される (最初の値が有効)。
fn parse_div_vvii(attrs: Vec<(String, String)>, cfg: &ConsoleConfig) -> Result<DivPart, EmueraError> {
    let get = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty());
    let size = |key: &str, def: i32| -> Result<i32, EmueraError> {
        get(key).map(|v| MixedNum::parse(v).map(|n| n.resolve_px(cfg.font_size))).transpose().map(|v| v.unwrap_or(def))
    };
    let color = |key: &str| -> Result<Option<RgbColor>, EmueraError> {
        get(key).map(|v| string_to_color_i32(v).map(unpack_color)).transpose()
    };
    let display = match get("display") {
        None | Some("relative") => DivDisplayMode::Relative,
        Some("absolute") => DivDisplayMode::Absolute,
        Some("absolute-lefttop") => DivDisplayMode::AbsoluteLeftTop,
        Some("absolute-leftbottom") => DivDisplayMode::AbsoluteLeftBottom,
        Some(_) => return Err(EmueraError::code("displayの値が解釈できません")),
    };
    let mut box_model = StyledBoxModel::default();
    if let Some(v) = get("padding") {
        box_model.padding = BoxSides::uniform(MixedNum::parse(v)?);
    }
    if let Some(v) = get("border_width") {
        box_model.border_width = BoxSides::uniform(MixedNum::parse(v)?);
        // 枠線の色は省略時に白。
        let border = color("border_color")?.unwrap_or(RgbColor { r: 255, g: 255, b: 255 });
        box_model.border_color = BoxSides::uniform(Some(border));
    }
    box_model.background_color = color("background_color")?;
    box_model.hover_background_color = color("hover-background-color")?;
    Ok(DivPart {
        xpos: size("xpos", 0)?,
        ypos: size("ypos", 0)?,
        width: size("width", VVII_DIV_AUTO)?,
        height: size("height", VVII_DIV_AUTO)?,
        depth: 0,
        display,
        box_model,
        children: Vec::new(),
        point_x: 0,
        vvii: true,
    })
}

/// VVII の `<div>` の中身を解析し、幅・高さが省略されていれば中身から決める
/// (`ConsoleDivElement.DrawTo`: 幅 = 最も長い行 + 左右の padding、高さ = 行数 × 行の高さ + 上下の padding)。
fn layout_div_vvii(
    div: &mut DivPart,
    inner: &str,
    outer: &State,
    measure: &dyn StringMeasure,
    cfg: &ConsoleConfig,
    generation: i64,
    sprites: Option<&dyn SpriteLookup>,
) -> Result<(), EmueraError> {
    // 子要素は折り返さない。
    let wide = i32::MAX / 4;
    let sub_cfg = ConsoleConfig { drawable_width: wide, window_x: wide, ..cfg.clone() };
    // AngleSharp の DOM では div は外側の <b> / <font> の子になるため、その書式を引き継ぐ。
    div.children = parse_display_lines(
        inner,
        ParseLinesOpts {
            measure,
            cfg: &sub_cfg,
            generation,
            sprites,
            in_div: true,
            buttons_out: None,
            inherited: Some(outer),
        },
    )?;
    let pad = div.box_model.padding;
    if div.width == VVII_DIV_AUTO {
        let content = div
            .children
            .iter()
            .map(|line| {
                line.buttons
                    .iter()
                    .fold(0i64, |acc, b| acc.saturating_add(i64::from(b.width.max(0))))
            })
            .max()
            .unwrap_or(0);
        let width = content
            .saturating_add(i64::from(pad.left.resolve_px(cfg.font_size)))
            .saturating_add(i64::from(pad.right.resolve_px(cfg.font_size)));
        div.width = width.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    }
    if div.height == VVII_DIV_AUTO {
        let lines = i64::try_from(div.children.len().max(1)).unwrap_or(i64::from(i32::MAX));
        let height = i64::from(cfg.line_height)
            .saturating_mul(lines)
            .saturating_add(i64::from(pad.top.resolve_px(cfg.font_size)))
            .saturating_add(i64::from(pad.bottom.resolve_px(cfg.font_size)));
        div.height = height.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    }
    Ok(())
}

/// 終了タグ `</tag>` の処理。
fn end_tag(state: &mut State, tag: &str) -> Result<(), EmueraError> {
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

fn tag_analyze(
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

/// `stringToColorInt32`: `#RRGGBB` or a .NET colour name, packed as `0xRRGGBB`.
fn string_to_color_i32(s: &str) -> Result<i32, EmueraError> {
    if s.is_empty() {
        return Err(EmueraError::code("色を表す単語又は#RRGGBB値が必要です"));
    }
    if let Some(value) = s.strip_prefix('#') {
        // In C# the range error is thrown inside the try and replaced by the catch.
        return match convert_to_int32(value, 16) {
            Some(i) if (0..=0xFF_FFFF).contains(&i) => Ok(i),
            _ => Err(EmueraError::code(format!("{value}は数値として解釈できません"))),
        };
    }
    if let Some(packed) = lookup_named_color(s) {
        return Ok((packed & 0xFF_FFFF) as i32);
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Err(EmueraError::code("無色透明(Transparent)は色として指定できません"));
    }
    if convert_to_int32(s, 16).is_some() {
        return Err(EmueraError::code(format!(
            "指定された色名\"{s}\"は無効な色名です(16進数で色を指定する場合には数値の前に#が必要です)"
        )));
    }
    Err(EmueraError::code(format!("指定された色名\"{s}\"は無効な色名です")))
}

// ---------------------------------------------------------------------------
// DisplayLine2Html
// ---------------------------------------------------------------------------

fn hex6(c: RgbColor) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn font_changed(style: &StringStyle, cfg: &ConsoleConfig) -> bool {
    let name_default = style
        .font_name
        .as_deref()
        .is_none_or(|n| n == cfg.font_name);
    !(name_default && !style.color_changed && style.button_color == cfg.focus_color && style.font_size.is_none())
}

/// `getStringStyleStartingTag`.
fn style_start_tag(style: &StringStyle, cfg: &ConsoleConfig) -> String {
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
fn style_end_tag(style: &StringStyle, cfg: &ConsoleConfig) -> String {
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

fn write_div_html(out: &mut String, div: &DivPart, cfg: &ConsoleConfig) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::MonospaceStringMeasure;
    use crate::parts::ShapeKind;

    fn cfg() -> ConsoleConfig {
        ConsoleConfig {
            font_size: 20,
            window_x: 400,
            ..ConsoleConfig::default()
        }
    }

    #[test]
    fn html_measurement_and_split_use_rendered_lines() {
        let measure = MonospaceStringMeasure::default();
        let config = cfg();
        let input = "AB<b>CD</b>EFG";
        assert_eq!(html_string_len(input, true, &measure, &config, None).unwrap(), 70);
        assert_eq!(html_string_len(input, false, &measure, &config, None).unwrap(), 7);
        assert_eq!(html_string_len("A<br>BC", true, &measure, &config, None).unwrap(), 10);
        assert_eq!(html_string_len("", false, &measure, &config, None).unwrap(), 0);
        assert_eq!(
            html_split_to_width(input, 3, &measure, &config, None).unwrap(),
            ["AB<b>C</b>", "<b>D</b>EF", "G"]
        );
        assert!(html_split_to_width("", 0, &measure, &config, None).unwrap().is_empty());
        assert!(html_split_to_width(input, 0, &measure, &config, None).is_err());
    }

    fn parse(html: &str) -> Result<Vec<DisplayLine>, EmueraError> {
        html_to_display_lines(html, &MonospaceStringMeasure::default(), &cfg(), 5)
    }

    fn err_msg(r: Result<Vec<DisplayLine>, EmueraError>) -> String {
        match r {
            Err(EmueraError::Code { message, .. }) => message,
            other => panic!("expected code error, got {other:?}"),
        }
    }

    fn unesc_err(s: &str) -> String {
        match unescape(s) {
            Err(EmueraError::Code { message, .. }) => message,
            other => panic!("expected code error, got {other:?}"),
        }
    }

    fn all_buttons(lines: &[DisplayLine]) -> Vec<&DisplayButton> {
        lines.iter().flat_map(|l| l.buttons.iter()).collect()
    }

    fn first_text(lines: &[DisplayLine]) -> &StyledStringPart {
        for b in all_buttons(lines) {
            for p in &b.parts {
                if let DisplayPart::Text(t) = p {
                    return t;
                }
            }
        }
        panic!("no text part");
    }

    // ----- number helpers -----

    #[test]
    fn dotnet_parsers() {
        assert_eq!(dotnet_i32_try_parse(" 12 "), Some(12));
        assert_eq!(dotnet_i32_try_parse("+7"), Some(7));
        assert_eq!(dotnet_i32_try_parse("-7"), Some(-7));
        assert_eq!(dotnet_i32_try_parse("2147483648"), None);
        assert_eq!(dotnet_i32_try_parse("-2147483648"), Some(i32::MIN));
        assert_eq!(dotnet_i32_try_parse(""), None);
        assert_eq!(dotnet_i32_try_parse("1a"), None);
        assert_eq!(dotnet_i64_try_parse("9223372036854775807"), Some(i64::MAX));
        assert_eq!(dotnet_i64_try_parse("9223372036854775808"), None);
        assert_eq!(convert_to_int32("41", 16), Some(0x41));
        assert_eq!(convert_to_int32("0x41", 16), Some(0x41));
        assert_eq!(convert_to_int32("FFFFFFFF", 16), Some(-1));
        assert_eq!(convert_to_int32("100000000", 16), None);
        assert_eq!(convert_to_int32("-1", 16), None);
        assert_eq!(convert_to_int32("-1", 10), Some(-1));
        assert_eq!(convert_to_int32(" 1", 10), None);
        assert_eq!(convert_to_int32("", 10), None);
    }

    // ----- escape / unescape -----

    #[test]
    fn escape_all_specials() {
        assert_eq!(escape("a&b<c>d\"e'f"), "a&amp;b&lt;c&gt;d&quot;e&apos;f");
        assert_eq!(escape("あいう"), "あいう");
        assert_eq!(escape(""), "");
    }

    #[test]
    fn unescape_named_and_numeric() {
        assert_eq!(unescape("plain").unwrap(), "plain");
        assert_eq!(
            unescape("&amp;&gt;&lt;&quot;&apos;&nbsp;").unwrap(),
            "&><\"' "
        );
        assert_eq!(unescape("&AMP;&Lt;").unwrap(), "&<");
        assert_eq!(unescape("x&#65;y&#x42;&#X43;").unwrap(), "xAyBC");
        assert_eq!(unescape("&#x3042;").unwrap(), "あ");
        assert_eq!(unescape("&#xFFFF;").unwrap(), "\u{FFFF}");
        assert_eq!(unescape(&escape("<a href='x'>&")).unwrap(), "<a href='x'>&");
    }

    #[test]
    fn unescape_errors() {
        assert_eq!(unesc_err("a&b"), "'&'に対応する';'がみつかりません");
        assert_eq!(unesc_err("a&;"), "'&'と';'が連続しています");
        assert_eq!(unesc_err("&foo;"), "\"&foo;\"は適切な文字参照ではありません");
        assert_eq!(unesc_err("&#;"), "\"&#;\"は適切な文字参照ではありません");
        assert_eq!(unesc_err("&#xZZ;"), "\"&#xZZ;\"は適切な文字参照ではありません");
        assert_eq!(
            unesc_err("&#x10000;"),
            "\"&#x10000;\"はUnicodeの範囲外です(サロゲートペアは使えません)"
        );
        assert_eq!(
            unesc_err("&#-1;"),
            "\"&#-1;\"はUnicodeの範囲外です(サロゲートペアは使えません)"
        );
        assert!(unesc_err("&#xD800;").contains("範囲外"));
        assert!(unesc_err("&#99999999999;").contains("適切な文字参照ではありません"));
    }

    // ----- split / plain text -----

    #[test]
    fn tag_split() {
        assert_eq!(
            html_tag_split("ab<b>cd</b>ef").unwrap(),
            vec!["ab", "<b>", "cd", "</b>", "ef"]
        );
        assert_eq!(html_tag_split("<br><br>").unwrap(), vec!["<br>", "<br>"]);
        assert_eq!(html_tag_split("").unwrap(), Vec::<String>::new());
        assert_eq!(html_tag_split("a<b<c>d").unwrap(), vec!["a", "<b<c>", "d"]);
        assert_eq!(html_tag_split("x>y").unwrap(), vec!["x>y"]);
        assert!(html_tag_split("ab<cd").is_none());
    }

    #[test]
    fn plain_text() {
        assert_eq!(
            html_to_plain_text("<p align='left'>a<b>b</b>&amp;</p>").unwrap(),
            "ab&"
        );
        // greedy [^<]*: runs to the last '>' before the next '<'
        assert_eq!(html_to_plain_text("<a>b>c<d>").unwrap(), "c");
        assert_eq!(html_to_plain_text("<a>b>c").unwrap(), "c");
        assert_eq!(html_to_plain_text("x<y>z>").unwrap(), "x");
        assert_eq!(html_to_plain_text("a<b").unwrap(), "a<b");
        assert_eq!(html_to_plain_text("あ<i>い</i>").unwrap(), "あい");
        assert!(html_to_plain_text("&bad;").is_err());
    }

    // ----- Html2DisplayLine -----

    #[test]
    fn simple_text_and_br() {
        let lines = parse("ab<br>cd").unwrap();
        let text: Vec<String> = all_buttons(&lines).iter().map(|b| b.to_plain_text()).collect();
        assert_eq!(text, vec!["ab", "cd"]);
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn newline_is_br_and_cr_is_kept() {
        let lines = parse("a\nb").unwrap();
        let text: Vec<String> = all_buttons(&lines).iter().map(|b| b.to_plain_text()).collect();
        assert_eq!(text, vec!["a", "b"]);
        let lines = parse("a\r\nb").unwrap();
        assert_eq!(all_buttons(&lines)[0].to_plain_text(), "a\r");
    }

    #[test]
    fn comments_are_stripped() {
        let lines = parse("a<!-- <b> x -->b").unwrap();
        assert_eq!(lines[0].to_plain_text(), "ab");
        assert_eq!(
            err_msg(parse("a<!-- open")),
            "コメンdト終了タグ\"-->\"がみつかりません"
        );
    }

    #[test]
    fn entities_in_text() {
        assert_eq!(parse("&lt;x&gt;").unwrap()[0].to_plain_text(), "<x>");
        assert!(err_msg(parse("&zz;")).contains("適切な文字参照"));
    }

    #[test]
    fn font_styles() {
        let lines = parse("<b><i><u><s>x</s></u></i></b>").unwrap();
        assert_eq!(first_text(&lines).style.font_style, 15);
        assert_eq!(err_msg(parse("<b><b>x</b></b>")), "<b>が二重に使われています");
        assert_eq!(err_msg(parse("x</i>")), "</i>の前に<i>がありません");
        assert_eq!(err_msg(parse("<u>x")), "閉じられていないタグがあります");
        assert_eq!(err_msg(parse("<b x='1'>")), "<b>タグにに属性が設定されています");
        assert_eq!(err_msg(parse("<br x='1'>")), "<br>タグにに属性が設定されています");
    }

    #[test]
    fn font_tag_colors_and_inheritance() {
        let c = cfg();
        let lines = parse("<font color='#FF0000' face='Foo'><font bcolor='blue'>x</font></font>")
            .unwrap();
        let t = first_text(&lines);
        assert_eq!(t.style.color, RgbColor::new(255, 0, 0));
        assert!(t.style.color_changed);
        assert_eq!(t.style.button_color, RgbColor::new(0, 0, 255));
        assert_eq!(t.style.font_name.as_deref(), Some("Foo"));
        let plain = parse("x").unwrap();
        let p = first_text(&plain);
        assert_eq!(p.style.color, c.fore_color);
        assert!(!p.style.color_changed);
        assert_eq!(p.style.font_name.as_deref(), Some(c.font_name.as_str()));
        let named = parse("<font color='Red'>x</font>").unwrap();
        assert_eq!(first_text(&named).style.color, RgbColor::new(255, 0, 0));
    }

    #[test]
    fn font_tag_errors() {
        assert_eq!(err_msg(parse("<font>x</font>")), "<font>タグに属性が設定されていません");
        assert_eq!(err_msg(parse("x</font>")), "</font>の前に<font>がありません");
        assert_eq!(
            err_msg(parse("<font color='red' color='blue'>x</font>")),
            "<font>タグにcolor属性が2度以上指定されています"
        );
        assert_eq!(
            err_msg(parse("<font size='3'>x</font>")),
            "<font>タグの属性名sizeは解釈できません"
        );
        assert_eq!(
            err_msg(parse("<font color='transparent'>x</font>")),
            "無色透明(Transparent)は色として指定できません"
        );
        assert_eq!(
            err_msg(parse("<font color='FF0000'>x</font>")),
            "指定された色名\"FF0000\"は無効な色名です(16進数で色を指定する場合には数値の前に#が必要です)"
        );
        assert_eq!(
            err_msg(parse("<font color='nocolor'>x</font>")),
            "指定された色名\"nocolor\"は無効な色名です"
        );
        assert_eq!(
            err_msg(parse("<font color='#1000000'>x</font>")),
            "1000000は数値として解釈できません"
        );
        assert_eq!(
            err_msg(parse("<font color='#GG'>x</font>")),
            "GGは数値として解釈できません"
        );
        assert_eq!(
            err_msg(parse("<font color=''>x</font>")),
            "色を表す単語又は#RRGGBB値が必要です"
        );
        assert!(err_msg(parse("<font color=red>x</font>")).contains("タグ解析中にエラー"));
    }

    #[test]
    fn p_alignment() {
        let c = cfg();
        let lines = parse("<p align='right'>abcd</p>").unwrap();
        assert_eq!(lines[0].align, DisplayLineAlignment::Right);
        assert_eq!(lines[0].buttons[0].point_x, c.window_x - 40);
        let lines = parse("<p align='CENTER'>ab").unwrap();
        assert_eq!(lines[0].align, DisplayLineAlignment::Center);
        assert_eq!(err_msg(parse("<p>x")), "<p>タグに属性が設定されていません");
        assert_eq!(err_msg(parse("x<p align='left'>")), "<p>が行頭以外で使われています");
        assert_eq!(err_msg(parse("<nobr><p align='left'>")), "<p>が2度以上使われています");
        assert_eq!(err_msg(parse("<p align='top'>x")), "属性値topは解釈できません");
        assert_eq!(err_msg(parse("<p valign='top'>x")), "<p>タグの属性名valignは解釈できません");
        assert!(err_msg(parse("<p align='left' x='y'>x")).contains("タグ解析中にエラー"));
        assert_eq!(err_msg(parse("x</p>")), "</p>の前に<p>がありません");
        assert_eq!(
            err_msg(parse("<p align='left'>x</p></p>")),
            "</p>の前に<p>がありません"
        );
        assert_eq!(
            err_msg(parse("<p align='left'>x</p>y")),
            "</p>の後にテキストがあります"
        );
    }

    #[test]
    fn nobr_rules() {
        assert!(parse("<nobr>abc</nobr>").is_ok());
        assert_eq!(err_msg(parse("a<nobr>")), "<nobr>が行頭以外で使われています");
        assert_eq!(err_msg(parse("<nobr><nobr>")), "<nobr>が2度以上使われています");
        assert_eq!(err_msg(parse("<nobr x='1'>")), "<nobr>タグに属性が設定されています");
        assert_eq!(err_msg(parse("x</nobr>")), "</nobr>の前に<nobr>がありません");
        assert_eq!(
            err_msg(parse("<nobr>x</nobr>y")),
            "</nobr>の後にテキストがあります"
        );
    }

    #[test]
    fn buttons_int_str_and_64bit() {
        let lines = parse("a<button value='12'>b</button><button value='go'>c</button>").unwrap();
        let bs = all_buttons(&lines);
        assert_eq!(bs.len(), 3);
        assert!(!bs[0].is_button);
        assert!(bs[1].is_button && bs[1].is_integer);
        assert_eq!(bs[1].input_int, 12);
        assert_eq!(bs[1].input_str.as_deref(), Some("12"));
        assert_eq!(bs[1].generation, 5);
        assert!(bs[2].is_button && !bs[2].is_integer);
        assert_eq!(bs[2].input_str.as_deref(), Some("go"));

        let big = parse("<button value='9223372036854775807'>x</button>").unwrap();
        let b = all_buttons(&big)[0];
        assert!(b.is_integer);
        assert_eq!(b.input_int, i64::MAX);
        let neg = parse("<button value=' -5000000000 '>x</button>").unwrap();
        let b = all_buttons(&neg)[0];
        assert!(b.is_integer);
        assert_eq!(b.input_int, -5_000_000_000);
        assert_eq!(b.input_str.as_deref(), Some(" -5000000000 "));
        let over = parse("<button value='9223372036854775808'>x</button>").unwrap();
        assert!(!all_buttons(&over)[0].is_integer);

        let esc = parse("<button value='&lt;&amp;' title='t&quot;'>x</button>").unwrap();
        let b = all_buttons(&esc)[0];
        assert_eq!(b.input_str.as_deref(), Some("<&"));
        assert_eq!(b.title.as_deref(), Some("t\""));

        let novalue = parse("<button title='tt'>x</button>").unwrap();
        let b = all_buttons(&novalue)[0];
        assert!(!b.is_button);
        assert_eq!(b.title.as_deref(), Some("tt"));
    }

    #[test]
    fn generation_is_not_advanced() {
        let lines = html_to_display_lines(
            "<button value='1'>x</button>",
            &MonospaceStringMeasure::default(),
            &cfg(),
            42,
        )
        .unwrap();
        assert_eq!(all_buttons(&lines)[0].generation, 42);
    }

    #[test]
    fn nonbutton_and_button_errors() {
        let lines = parse("<nonbutton title='hint'>x</nonbutton>").unwrap();
        let b = all_buttons(&lines)[0];
        assert!(!b.is_button);
        assert_eq!(b.title.as_deref(), Some("hint"));
        assert!(parse("<nonbutton>x</nonbutton>").is_ok());
        assert_eq!(
            err_msg(parse("<nonbutton value='1'>x</nonbutton>")),
            "<nonbutton>タグにvalue属性が設定されています"
        );
        assert_eq!(
            err_msg(parse("<button value='1'><button value='2'>")),
            "<button>又は<nonbutton>が入れ子にされています"
        );
        assert_eq!(
            err_msg(parse("<button value='1' value='2'>x</button>")),
            "<button>タグにvalue属性が2度以上指定されています"
        );
        assert_eq!(
            err_msg(parse("<button title='1' title='2'>x</button>")),
            "<button>タグにtitle属性が2度以上指定されています"
        );
        assert_eq!(
            err_msg(parse("<button foo='1'>x</button>")),
            "<button>タグの属性名fooは解釈できません"
        );
        assert_eq!(err_msg(parse("x</button>")), "</button>の前に<button>がありません");
        assert_eq!(
            err_msg(parse("<nonbutton>x</button>")),
            "</button>の前に<button>がありません"
        );
        assert_eq!(
            err_msg(parse("<button value='1'>x</nonbutton>")),
            "</nonbutton>の前に<nonbutton>がありません"
        );
        assert_eq!(err_msg(parse("<button value='1'>x")), "閉じられていないタグがあります");
    }

    #[test]
    fn pos_attribute_constraints() {
        let c = cfg();
        let lines = parse("<nobr>a<nonbutton pos='200'>b</nonbutton>").unwrap();
        let b = all_buttons(&lines)[1];
        assert!(b.point_x_locked);
        assert_eq!(b.relative_point_x, 200);
        assert_eq!(b.point_x, 200 * c.font_size / 100);
        assert_eq!(
            err_msg(parse("<button value='1' pos='10'>b</button>")),
            "<nobr>が設定されていない行ではpos属性は使用できません"
        );
        assert_eq!(
            err_msg(parse("<button value='1' pos='x'>b</button>")),
            "<button>タグのpos属性の属性値が数値として解釈できません"
        );
        assert_eq!(
            err_msg(parse("<button pos='1' pos='2'>b</button>")),
            "<button>タグにpos属性が2度以上指定されています"
        );
    }

    #[test]
    fn pos_requires_left_alignment() {
        // <p> before <nobr> is accepted by the C# checks (it tests FlagNobr only).
        assert_eq!(
            err_msg(parse("<p align='right'><nobr><button value='1' pos='10'>b</button>")),
            "alignがleftでない行ではpos属性は使用できません"
        );
        assert!(parse("<p align='left'><nobr><button value='1' pos='10'>b</button>").is_ok());
    }

    #[test]
    fn img_tag() {
        let lines = parse("<img src='pic' srcb='picb' height='150' width='-20' ypos='5'>").unwrap();
        let p = &all_buttons(&lines)[0].parts[0];
        let DisplayPart::Image(img) = p else {
            panic!("not image")
        };
        assert_eq!(img.resource_name, "pic");
        assert_eq!(img.button_resource_name.as_deref(), Some("picb"));
        assert_eq!((img.raw_height, img.raw_width, img.raw_ypos), (150, -20, 5));
        assert_eq!(err_msg(parse("<img>")), "<img>タグに属性が設定されていません");
        assert_eq!(
            err_msg(parse("<img srcb='a'>")),
            "<img>タグにsrc属性が設定されていません"
        );
        assert_eq!(
            err_msg(parse("<img src='a' src='b'>")),
            "<img>タグにsrc属性が2度以上指定されています"
        );
        assert_eq!(
            err_msg(parse("<img src='a' height='x'>")),
            "<img>タグのheight属性の属性値が数値として解釈できません"
        );
        assert_eq!(
            err_msg(parse("<img src='a' width='1' width='2'>")),
            "<img>タグにwidth属性が2度以上指定されています"
        );
        assert_eq!(
            err_msg(parse("<img src='a' alt='b'>")),
            "<img>タグの属性名altは解釈できません"
        );
    }

    #[test]
    fn shape_tag() {
        let lines = parse("<shape type='rect' param='0, 0, 100, 50' color='#00FF00'>").unwrap();
        let DisplayPart::Shape(s) = &all_buttons(&lines)[0].parts[0] else {
            panic!("not shape")
        };
        assert_eq!(s.kind, ShapeKind::Rect);
        assert_eq!(s.params, vec![0, 0, 100, 50]);
        assert_eq!(s.color, RgbColor::new(0, 255, 0));
        assert!(s.color_changed);
        let lines = parse("<shape type='space' param='100'>").unwrap();
        let DisplayPart::Shape(s) = &all_buttons(&lines)[0].parts[0] else {
            panic!("not shape")
        };
        assert_eq!(s.kind, ShapeKind::Space);
        assert!(!s.color_changed);
        assert_eq!(err_msg(parse("<shape>")), "<shape>タグに属性が設定されていません");
        assert_eq!(
            err_msg(parse("<shape type='rect'>")),
            "<shape>タグにparam属性が設定されていません"
        );
        assert_eq!(
            err_msg(parse("<shape param='1'>")),
            "<shape>タグにtype属性が設定されていません"
        );
        assert_eq!(
            err_msg(parse("<shape type='rect' param='1,a'>")),
            "<shape>タグのparam属性の属性値が数値として解釈できません"
        );
        assert_eq!(
            err_msg(parse("<shape type='a' type='b' param='1'>")),
            "<shape>タグにtype属性が2度以上指定されています"
        );
        assert_eq!(
            err_msg(parse("<shape type='rect' param='1' x='1'>")),
            "<shape>タグの属性名xは解釈できません"
        );
    }

    #[test]
    fn malformed_tags() {
        assert!(err_msg(parse("<unknown>")).contains("タグ解析中にエラー"));
        assert!(err_msg(parse("<>")).contains("タグ解析中にエラー"));
        // C#: Analyse runs on the empty rest and yields an (empty, non-null) collection.
        assert_eq!(err_msg(parse("ab<b")), "<b>タグにに属性が設定されています");
        assert_eq!(err_msg(parse("<font color='red'")), "タグ終端'>'が見つかりません");
        assert_eq!(err_msg(parse("ab</b")), "タグ終端'>'が見つかりません");
        assert_eq!(err_msg(parse("x</div>")), "終了タグ</div>は解釈できません");
        assert!(err_msg(parse("<font color='red' bcolor>x</font>")).contains("タグ解析中"));
    }

    #[test]
    fn double_quoted_attributes() {
        let lines = parse("<button value=\"7\">x</button>").unwrap();
        assert_eq!(all_buttons(&lines)[0].input_int, 7);
    }

    #[test]
    fn wrapping_without_nobr() {
        // 400 px window, 10 px per half-width char: buffer layout decides the lines.
        let long = "a".repeat(10);
        let lines = parse(&long).unwrap();
        assert_eq!(lines.iter().map(DisplayLine::to_plain_text).collect::<String>(), long);
    }

    // ----- DisplayLine2Html -----

    #[test]
    fn to_html_empty() {
        assert_eq!(display_lines_to_html(&[], true, &cfg()), "");
    }

    /// Builds display lines by hand (one line per `<br>`-separated chunk) so these tests do
    /// not depend on the buffer's line-breaking.
    fn lines_from_chunks(chunks: &[&str], align: DisplayLineAlignment) -> Vec<DisplayLine> {
        let c = cfg();
        chunks
            .iter()
            .map(|chunk| {
                let buttons: Vec<DisplayButton> = all_buttons(&parse(chunk).unwrap())
                    .into_iter()
                    .cloned()
                    .collect();
                let mut line = DisplayLine::new(buttons, true, false);
                line.set_alignment(align, &c);
                line
            })
            .collect()
    }

    #[test]
    fn to_html_plain_and_multiline() {
        let c = cfg();
        let lines = lines_from_chunks(&["a&lt;b", "c"], DisplayLineAlignment::Left);
        assert_eq!(display_lines_to_html(&lines, false, &c), "a&lt;b<br>c");
        assert_eq!(
            display_lines_to_html(&lines, true, &c),
            "<p align='left'><nobr>a&lt;b<br>c</nobr></p>"
        );
        let right = lines_from_chunks(&["x"], DisplayLineAlignment::Right);
        assert_eq!(
            display_lines_to_html(&right, true, &c),
            "<p align='right'><nobr>x</nobr></p>"
        );
    }

    #[test]
    fn to_html_multiline_roundtrip() {
        let c = cfg();
        let lines = lines_from_chunks(
            &["a<button value='1'>b</button>", "<u>c</u>"],
            DisplayLineAlignment::Center,
        );
        let html = display_lines_to_html(&lines, true, &c);
        assert_eq!(
            html,
            "<p align='center'><nobr>a<button value='1'>b</button><br><u>c</u></nobr></p>"
        );
        let again = parse(&html).unwrap();
        let texts: Vec<String> = all_buttons(&again).iter().map(|b| b.to_plain_text()).collect();
        assert_eq!(texts, vec!["a", "b", "c"]);
        assert!(again.iter().all(|l| l.align == DisplayLineAlignment::Center));
    }

    #[test]
    fn to_html_styles_and_buttons() {
        let c = cfg();
        let src = "<p align='center'><nobr><button value='5' title='t&apos;'>\
                   <font color='#FF0000' bcolor='#000001' face='Foo'><b><s>x</s></b></font>\
                   </button>";
        let lines = parse(src).unwrap();
        let html = display_lines_to_html(&lines, true, &c);
        assert_eq!(
            html,
            "<p align='center'><nobr><button value='5' title='t&apos;'>\
             <font face='Foo' color='#FF0000' bcolor='#000001'><s><b>x</b></s></font>\
             </button></nobr></p>"
        );
    }

    #[test]
    fn to_html_nonbutton_pos_img_shape() {
        let c = cfg();
        let lines = parse(
            "<nobr><nonbutton pos='300'>z</nonbutton><img src='p'><shape type='space' param='10'>",
        )
        .unwrap();
        let html = display_lines_to_html(&lines, false, &c);
        assert_eq!(
            html,
            "<nonbutton pos='300'>z</nonbutton><img src='p'><shape type='space' param='10'>"
        );
    }

    #[test]
    fn html_roundtrip() {
        let c = cfg();
        let src = "<p align='right'><nobr>a<button value='go' title='hi'>\
                   <font color='#123456'><i>b</i></font></button>c</nobr></p>";
        let lines = parse(src).unwrap();
        let html = display_lines_to_html(&lines, true, &c);
        assert_eq!(html, src);
        let again = parse(&html).unwrap();
        assert_eq!(display_lines_to_html(&again, true, &c), html);
        assert_eq!(html_to_plain_text(&html).unwrap(), "abc");
    }
    #[test]
    fn div_geometry_children_and_round_trip() {
        let source = "a<div rect='-2px,50,32px,100' depth='-7' display='ABSOLUTE' \
            margin='1px,2px' border='3px' padding='4px' radius='5px' color='Blue' bcolor='Red,Blue'>\
            <!-- </div> <div> --><button value='09' title='a</div><bR>b'>x</button></DIV>b";
        let lines = parse(source).unwrap();
        let [DisplayPart::Text(before), DisplayPart::Div(div), DisplayPart::Text(after)] =
            lines[0].buttons[0].parts.as_slice() else { panic!("{lines:?}") };
        assert_eq!((div.xpos, div.ypos, div.width, div.height, div.depth), (-2, 10, 32, 20, -7));
        assert_eq!(div.display, DivDisplayMode::Absolute);
        assert_eq!(div.box_model.margin.left.resolve_px(20), 2);
        assert_eq!(div.box_model.border_radius.top.resolve_px(20), 5);
        assert_eq!(div.box_model.background_color, Some(RgbColor::new(0, 0, 255)));
        assert_eq!(div.box_model.border_color.left, Some(RgbColor::new(0, 0, 255)));
        assert_eq!(div.point_x, before.point_x + before.width);
        assert_eq!(div.point_x, after.point_x);
        assert_eq!(lines[0].to_plain_text(), "axb");
        let child = &div.children[0].buttons[0];
        assert_eq!((child.is_button, child.input_int, child.generation), (true, 9, 5));
        assert_eq!(child.title.as_deref(), Some("a</div>\nb"));
        let round_trip = parse(&display_lines_to_html(&lines, false, &cfg())).unwrap();
        assert_eq!(round_trip, lines);
    }

    #[test]
    fn div_width_controls_wrapping_and_rejects_invalid_tags() {
        let lines = parse("<div size='40px,100' margin='0,4px' padding='0,7px' border='0,3px'>abc</div>").unwrap();
        let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!() };
        assert_eq!(div.children.len(), 3);
        let lines = parse("<div size='1px,100' padding='500px'><p align='right'>abc</p></div>").unwrap();
        let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!() };
        assert_eq!(div.children[0].buttons[0].point_x, 1 - div.children[0].buttons[0].width);
        assert_eq!(
            err_msg(parse("<div size='100,100'><div size='100,100'></div></div>")),
            "<div>\u{30bf}\u{30b0}\u{304c}\u{5165}\u{308c}\u{5b50}\u{306b}\u{3055}\u{308c}\u{3066}\u{3044}\u{307e}\u{3059}"
        );
        for invalid in [
            "<div height='10px'></div>", "<div width='10px'></div>", "<div size='1px,-1px'></div>",
            "<div size='10,10'>", "<div size='10,10' width='10'></div>",
            "<div size='10,10' extra='10'></div>", "<div rect='0,0,10'></div>",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn vvii_font_size_attribute() {
        let c = ConsoleConfig { emuera_net_vvii: true, ..cfg() };
        let parse_vvii = |html: &str| html_to_display_lines(html, &MonospaceStringMeasure::default(), &c, 5);
        let lines = parse_vvii("<font size = '75'>a</font><font face = '' size='30px' foo='1'>b</font>c").unwrap();
        let sizes: Vec<_> = lines[0].buttons.iter().flat_map(|b| &b.parts).map(|p| match p {
            DisplayPart::Text(t) => (t.text.clone(), t.style.font_size),
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(sizes, [
            ("a".into(), Some(c.font_size * 75 / 100)),
            ("b".into(), Some(30)),
            ("c".into(), None),
        ]);
        // 他のタグの未知属性 (`<img xpos>` など) も無視する。
        assert!(parse_vvii("<img src='x' xpos='0' ypos='10'><button value='1' foo='2'>b</button>").is_ok());
        // EE では従来どおり解釈できない属性。
        assert_eq!(err_msg(parse("<font size='75'>a</font>")), "<font>タグの属性名sizeは解釈できません");
        assert!(parse("<img src='x' xpos='0'>").is_err());
    }

    #[test]
    fn vvii_div_auto_size_nesting_and_lenient_attributes() {
        let c = ConsoleConfig { emuera_net_vvii: true, line_height: 22, ..cfg() };
        let parse_vvii = |html: &str| html_to_display_lines(html, &MonospaceStringMeasure::default(), &c, 5);
        // 幅・高さ省略は中身から決まる。入れ子・ハイフン付き属性・値の無い属性 (`+`) も受け付ける。
        let lines = parse_vvii(
            "<button value='10'><div padding='4px' background_color='#15272C' border_width='1px' \
             hover-background-color='#4CB7A5' + display='absolute-leftbottom' ypos='-100'>\
             <div xpos='8px'>abc</div>de<br>f</div></button>",
        )
        .unwrap();
        let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!("{lines:?}") };
        assert!(div.vvii);
        assert_eq!(div.display, DivDisplayMode::AbsoluteLeftBottom);
        assert_eq!(div.ypos, -20, "ypos without px is a percentage of the font size");
        assert_eq!(div.height, 22 * 2 + 8);
        assert_eq!(div.width, 2 * 10 + 8, "the nested div takes no width in the line");
        assert_eq!(div.box_model.border_color.top, Some(RgbColor::new(255, 255, 255)));
        assert_eq!(div.box_model.hover_background_color, Some(RgbColor::new(0x4C, 0xB7, 0xA5)));
        let DisplayPart::Div(inner) = &div.children[0].buttons[0].parts[0] else { panic!("{div:?}") };
        assert_eq!((inner.xpos, inner.width, inner.height), (8, 30, 22));
        // 明示した幅・高さはそのまま。閉じ忘れは末尾までが中身。
        let lines = parse_vvii("<div width='300px' height='32px'>x").unwrap();
        let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!() };
        assert_eq!((div.width, div.height, div.children.len()), (300, 32, 1));
        // EE の div では従来どおりエラー。
        assert!(parse("<div xpos='8px'>abc</div>").is_err());
    }

    #[test]
    fn vvii_ignores_stray_end_tags_and_div_inherits_style() {
        let c = ConsoleConfig { emuera_net_vvii: true, ..cfg() };
        let parse_vvii = |html: &str| html_to_display_lines(html, &MonospaceStringMeasure::default(), &c, 5);
        // SinEra の ENCOUNT 表示: 未知の </fontsize> と、div の外で開いた <b> を div 内で閉じる。
        let lines = parse_vvii(
            "<b><font size = '300' color = '#FF0000'><div xpos = '10px' display = 'absolute-lefttop'>A</div>\
             <div xpos = '10px' display = 'absolute-lefttop'>B</fontsize></b></div>",
        )
        .unwrap();
        let divs: Vec<_> = lines[0].buttons.iter().flat_map(|b| &b.parts).filter_map(|p| match p {
            DisplayPart::Div(d) => Some(d),
            _ => None,
        }).collect();
        assert_eq!(divs.len(), 2);
        for div in divs {
            let DisplayPart::Text(t) = &div.children[0].buttons[0].parts[0] else { panic!("{div:?}") };
            assert_eq!(t.style.font_size, Some(c.font_size * 3));
            assert!(t.style.font_style & FontStyleFlags::BOLD != 0);
            assert_eq!(t.style.color, RgbColor::new(255, 0, 0));
        }
        assert!(parse_vvii("a</b></font></xyz>b").is_ok());
        assert!(parse_vvii("<b><font color='#FF0000'>a").is_ok());
        // EE では従来どおりエラー。
        assert_eq!(err_msg(parse("a</fontsize>")), "終了タグ</fontsize>は解釈できません");
        assert_eq!(err_msg(parse("a</b>")), "</b>の前に<b>がありません");
        assert_eq!(err_msg(parse("<b>a")), "閉じられていないタグがあります");
    }

    #[test]
    fn clearbutton_scopes_and_tooltips() {
        let lines = parse("<button value='7' title='a<Br>b'>a<clearbutton>b\
            <clearbutton notooltip='TRUE'>c</clearbutton>d</clearbutton>e</button>").unwrap();
        let buttons = all_buttons(&lines);
        assert_eq!(buttons.iter().map(|b| b.is_button).collect::<Vec<_>>(), [true, false, false, false, true]);
        assert_eq!(buttons[1].title.as_deref(), Some("a\nb"));
        assert_eq!((buttons[2].title.as_deref(), buttons[2].input_int, buttons[2].input_str.as_deref()), (None, 0, None));
        assert_eq!(buttons[3].title.as_deref(), Some("a\nb"));
        for invalid in ["</clearbutton>", "<clearbutton>x", "<clearbutton notooltip='yes'>x</clearbutton>"] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn mixed_image_and_shape_units() {
        struct Sprites;
        impl SpriteLookup for Sprites {
            fn sprite_size(&self, _: &str) -> Option<(i32, i32)> { Some((40, 20)) }
        }
        let lines = html_to_display_lines_with_sprites(
            "<img src='base' srcm='mask' width='125' height='7PX' ypos='-4px'>\
            <shape type='rect' param='10px,5,100px,20px'>",
            &MonospaceStringMeasure::default(), &cfg(), 0, Some(&Sprites),
        ).unwrap();
        let [DisplayPart::Image(image), DisplayPart::Shape(shape)] =
            lines[0].buttons[0].parts.as_slice() else { panic!("{lines:?}") };
        assert_eq!(image.srcm.as_deref(), Some("mask"));
        assert_eq!((image.dest_w, image.dest_h, image.dest_y), (25, 7, -4));
        assert_eq!((shape.rect_w, shape.rect_h, shape.rect_y, shape.orig_x), (100, 20, 1, 10.0));
        assert!(image.alt_text.contains("srcm='mask'"));
        assert!(shape.alt_text.contains("10px, 5, 100px, 20px"));
    }

}
