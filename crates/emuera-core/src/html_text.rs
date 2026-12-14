//! Text helpers shared by the console and the script engine (`HtmlManager`).

use crate::error::EmueraError;

/// `Convert.ToInt32(s, radix)` for radix 10 or 16 (`ParseNumbers.StringToInt`, `IsTight`):
/// no whitespace, optional sign (`-` only in base 10), optional `0x` prefix in base 16,
/// base-16 values are parsed as `u32` and reinterpreted as `i32`. `None` = exception.
pub fn convert_to_int32(s: &str, radix: u32) -> Option<i32> {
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
