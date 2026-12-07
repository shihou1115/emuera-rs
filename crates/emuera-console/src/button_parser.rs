//! Button text parser (C# ButtonStringCreator).

use serde::{Deserialize, Serialize};

/// One piece of text with the numeric input it selects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonPrimitive {
    pub text: String,
    pub input: i64,
    pub can_select: bool,
}

fn whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{3000}')
}

fn lex(input: &str) -> Option<Vec<&str>> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut closing = None;
    let mut in_space = false;
    fn reduce<'a>(tokens: &mut Vec<&'a str>, input: &'a str, start: &mut usize, end: usize) {
        if *start < end {
            tokens.push(&input[*start..end]);
            *start = end;
        }
    }
    for (index, c) in input.char_indices() {
        match c {
            '[' => {
                if closing.is_some() {
                    return None;
                }
                reduce(&mut tokens, input, &mut start, index);
                closing = Some(']');
                in_space = false;
            }
            ']' => {
                if closing != Some(']') {
                    return None;
                }
                reduce(&mut tokens, input, &mut start, index + c.len_utf8());
                closing = None;
            }
            _ if closing.is_none() && whitespace(c) != in_space => {
                reduce(&mut tokens, input, &mut start, index);
                in_space = whitespace(c);
            }
            _ => {}
        }
    }
    reduce(&mut tokens, input, &mut start, input.len());
    Some(tokens)
}

fn read_digits(input: &str, radix: u32) -> Option<(i64, &str)> {
    let sign_len = usize::from(input.starts_with(['+', '-']));
    let end = sign_len
        + input[sign_len..]
            .bytes()
            .take_while(|byte| byte.is_ascii_digit() || (radix == 16 && byte.is_ascii_hexdigit()))
            .count();
    let (digits, rest) = input.split_at(end);
    let value = if radix == 10 {
        digits.parse().ok()?
    } else {
        u64::from_str_radix(digits, radix).ok()? as i64
    };
    Some((value, rest))
}

fn core(token: &str) -> Option<i64> {
    let body = token.strip_prefix('[')?.strip_suffix(']')?;
    let numeric = body.trim_matches(char::is_whitespace);
    let (radix, digits) = match numeric.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &numeric[2..]),
        [b'0', b'b' | b'B', ..] => (2, &numeric[2..]),
        _ => (10, numeric),
    };
    // The regex permits only decimal digits, even with a radix prefix.
    let grammar = digits.strip_prefix(['+', '-']).unwrap_or(digits);
    let decimal_count = grammar.bytes().take_while(u8::is_ascii_digit).count();
    if decimal_count == 0 {
        return None;
    }
    let suffix = &grammar[decimal_count..];
    if !suffix.is_empty()
        && !suffix.strip_prefix(['e', 'E', 'p', 'P']).is_some_and(|exp| {
            !exp.is_empty() && exp.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return None;
    }
    // SkipAllSpace accepts a narrower set of leading whitespace than the regex.
    if body.trim_start_matches(whitespace).starts_with(char::is_whitespace) {
        return None;
    }
    let (value, rest) = read_digits(digits, radix)?;
    let base: f64 = match rest.as_bytes().first() {
        Some(b'e' | b'E') => 10.0,
        Some(b'p' | b'P') => 2.0,
        _ => return Some(value),
    };
    let exponent = i32::try_from(read_digits(&rest[1..], radix)?.0).ok()?;
    if exponent == 0 {
        return Some(value);
    }
    let result = value as f64 * base.powi(exponent);
    let limit = -(i64::MIN as f64);
    if !result.is_finite() || result < -limit || result > limit {
        return None;
    }
    // The floating-point bound in ReadInt64 rounds MaxValue up to 2^63.
    Some(if result == limit { i64::MIN } else { result as i64 })
}

fn primitive(text: String, value: Option<i64>) -> ButtonPrimitive {
    ButtonPrimitive {
        text,
        input: value.unwrap_or(0),
        can_select: value.is_some(),
    }
}

/// Splits text into selectable numeric buttons and plain text.
pub fn split_button(input: &str) -> Vec<ButtonPrimitive> {
    if !(input.contains('[') && input.contains(']')) {
        return vec![primitive(input.to_owned(), None)];
    }
    let Some(tokens) = lex(input) else {
        return vec![primitive(input.to_owned(), None)];
    };
    let tokens: Vec<_> = tokens.into_iter().map(|text| (text, core(text))).collect();
    let mut visible = tokens.iter().filter(|(text, _)| !text.starts_with(whitespace));
    let mut values = visible.clone().filter_map(|(_, value)| *value);
    let first = values.next();
    if values.next().is_none() {
        return vec![primitive(input.to_owned(), first)];
    }
    let before = visible.next().is_some_and(|(_, value)| value.is_none());
    let after = visible.next_back().is_some_and(|(_, value)| value.is_none());
    let right = !before && after;
    let left = before && !after;
    let mut result = Vec::new();
    let mut text = String::new();
    let mut value = None;
    let mut description = false;
    let mut reduce = |text: &mut String, value: &mut Option<i64>| {
        if !text.is_empty() {
            result.push(primitive(std::mem::take(text), value.take()));
        }
    };
    for (token, parsed) in tokens {
        if token.starts_with(whitespace) {
            if value.is_some() && description && !right && !left && token.chars().count() >= 2 {
                reduce(&mut text, &mut value);
                description = false;
            }
            text.push_str(token);
        } else if let Some(parsed) = parsed {
            if value.is_some() || right {
                reduce(&mut text, &mut value);
            }
            text.push_str(token);
            value = Some(parsed);
            if left {
                reduce(&mut text, &mut value);
            }
            description = false;
        } else {
            text.push_str(token);
            description = true;
        }
    }
    reduce(&mut text, &mut value);
    result
}

/// Returns the text of each button or plain segment.
pub fn split(input: &str) -> Vec<String> {
    split_button(input).into_iter().map(|part| part.text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numeric_grammar_and_i64_limits() {
        for (text, value) in [
            ("[9223372036854775807]", i64::MAX),
            ("[-9223372036854775808]", i64::MIN),
            ("[ 0X19 ]", 25),
            ("[0b+11]", 3),
            ("[0x1e2]", 482),
            ("[0x1p10]", 65536),
            ("[+5e2]", 500),
            ("[3P2]", 12),
        ] {
            assert_eq!(split_button(text), [primitive(text.into(), Some(value))]);
        }
        for text in [
            "[9223372036854775808]",
            "[0b2]",
            "[0xFF]",
            "[-0x1]",
            "[1e-2]",
            "[0x-1]",
            "［1］ 剣  ［2］ 盾",
        ] {
            assert_eq!(split_button(text), [primitive(text.into(), None)]);
        }
    }

    #[test]
    fn nested_and_stray_closing_brackets_disable_parsing() {
        for text in ["[[1]] [2]", "] [1]", "[1］", ""] {
            assert_eq!(split_button(text), [primitive(text.into(), None)]);
        }
        assert_eq!(
            split_button("［[1]］ x [2] y"),
            [
                primitive("［[1]］ x ".into(), Some(1)),
                primitive("[2] y".into(), Some(2)),
            ]
        );
        assert_eq!(split_button("[1] tail [").first().unwrap().input, 1);
    }

    #[test]
    fn aligns_descriptions_and_respects_spacing() {
        assert_eq!(split("[1] a  [2] b"), ["[1] a  ", "[2] b"]);
        assert_eq!(split("a [1]  b [2]"), ["a [1]", "  b [2]"]);
        assert_eq!(split("a [1] x [2] b"), ["a [1] x ", "[2] b"]);
        assert_eq!(split("a [1] x　 [2] b"), ["a [1] x", "　 [2] b"]);
        assert_eq!(split(" [1][2] "), [" [1]", "[2] "]);
    }
}
