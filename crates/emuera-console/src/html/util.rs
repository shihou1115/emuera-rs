//! Number parsing, escaping and small shared helpers.

use emuera_core::html_text::{convert_to_int32};
use emuera_core::{EmueraError, RgbColor, StringStream, lookup_named_color};

// ---------------------------------------------------------------------------
// .NET number parsing helpers
// ---------------------------------------------------------------------------

/// .NET `char.IsWhiteSpace` subset accepted by `NumberStyles.Integer`.
pub(super) fn is_dotnet_number_space(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{D}' | ' ')
}

/// `Int64.TryParse` / `Int32.TryParse` with `NumberStyles.Integer`: surrounding whitespace,
/// optional leading sign, decimal digits, range-checked against `[min, max]`.
pub(super) fn dotnet_try_parse(s: &str, min: i128, max: i128) -> Option<i128> {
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
pub(super) fn dotnet_i32_try_parse(s: &str) -> Option<i32> {
    dotnet_try_parse(s, i128::from(i32::MIN), i128::from(i32::MAX)).map(|v| v as i32)
}

/// `Int64.TryParse(s, out long)`.
pub(super) fn dotnet_i64_try_parse(s: &str) -> Option<i64> {
    dotnet_try_parse(s, i128::from(i64::MIN), i128::from(i64::MAX)).map(|v| v as i64)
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

pub(super) fn unpack_color(v: i32) -> RgbColor {
    RgbColor::new(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
}

pub(super) fn tag_error(st: &StringStream) -> EmueraError {
    EmueraError::code(format!(
        "html文字列\"{}\"のタグ解析中にエラーが発生しました",
        st.row_string()
    ))
}

pub(super) fn dup_attr(tag: &str, name: &str) -> EmueraError {
    EmueraError::code(format!("<{tag}>タグに{name}属性が2度以上指定されています"))
}

pub(super) fn unknown_attr(tag: &str, name: &str) -> EmueraError {
    EmueraError::code(format!("<{tag}>タグの属性名{name}は解釈できません"))
}

pub(super) fn no_attr(tag: &str) -> EmueraError {
    EmueraError::code(format!("<{tag}>タグに属性が設定されていません"))
}

/// `stringToColorInt32`: `#RRGGBB` or a .NET colour name, packed as `0xRRGGBB`.
pub(super) fn string_to_color_i32(s: &str) -> Result<i32, EmueraError> {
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

