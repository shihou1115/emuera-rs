//! `<div>` parsing and layout.

use crate::measure::{StringMeasure};
use crate::parts::{DivPart, SpriteLookup};
use crate::style::{BoxSides, DivDisplayMode, MixedNum, StyledBoxModel, ConsoleConfig};
use emuera_core::html_text::{unescape};
use emuera_core::{EmueraError, OperatorCode, RgbColor, StringStream, Word, WordCollection};
use super::util::{dotnet_i32_try_parse, unpack_color, tag_error, dup_attr, unknown_attr, string_to_color_i32};
use super::tags::{State};
use super::parse::{ParseLinesOpts, parse_display_lines};

/// Reads one `name = 'value'` triple. `None` = malformed (the C# `goto error`).
/// Returns `(name, raw value)`.
pub(super) fn read_attr(wc: &mut WordCollection) -> Option<(String, String)> {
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
pub(super) fn read_html_attrs(st: &mut StringStream) -> Result<Vec<(String, String)>, EmueraError> {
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
pub(super) fn take_div_contents(st: &mut StringStream, nested: bool) -> Result<String, EmueraError> {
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

pub(super) fn parse_div(mut wc: WordCollection, st: &StringStream, cfg: &ConsoleConfig) -> Result<DivPart, EmueraError> {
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
pub(super) const VVII_DIV_AUTO: i32 = -1;

/// VVII 版 Emuera.NET の `<div>` (`HtmlManager.Html2DisplayLine` の `case "DIV"`)。
/// 属性は AngleSharp の `GetAttribute` で読むため、未知の属性や重複は無視される (最初の値が有効)。
pub(super) fn parse_div_vvii(attrs: Vec<(String, String)>, cfg: &ConsoleConfig) -> Result<DivPart, EmueraError> {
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
pub(super) fn layout_div_vvii(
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

