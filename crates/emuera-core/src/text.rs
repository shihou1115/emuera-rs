/// `a == b` for the short identifiers scripts use, compared inline: the interpreter checks a
/// linked slot's name on nearly every private or global variable access, and a call into the C
/// runtime's `memcmp` for a dozen bytes cost more than the compare itself.
#[inline]
pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let n = a.len();
    if n != b.len() {
        return false;
    }
    let u32_at = |s: &[u8], i: usize| u32::from_ne_bytes(s[i..i + 4].try_into().expect("four bytes"));
    let u64_at = |s: &[u8], i: usize| u64::from_ne_bytes(s[i..i + 8].try_into().expect("eight bytes"));
    match n {
        0 => true,
        // Positions 0, n/2 and n-1 cover every byte of a one- to three-byte name.
        1..=3 => a[0] == b[0] && a[n / 2] == b[n / 2] && a[n - 1] == b[n - 1],
        4..=7 => u32_at(a, 0) == u32_at(b, 0) && u32_at(a, n - 4) == u32_at(b, n - 4),
        8..=16 => u64_at(a, 0) == u64_at(b, 0) && u64_at(a, n - 8) == u64_at(b, n - 8),
        _ => a == b,
    }
}

/// .NET Framework `double.ToString()` (general format, 15 significant digits) as Native
/// Emuera prints it in messages such as `計算結果(1.28516001143593E+19)が…`.
pub fn dotnet_double_to_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_owned();
    }
    if v.is_infinite() {
        return if v > 0.0 { "∞" } else { "-∞" }.to_owned();
    }
    if v == 0.0 {
        return "0".to_owned();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let sci = format!("{:.14e}", v.abs());
    let (mantissa, exp) = sci.split_once('e').expect("scientific format");
    let exp: i32 = exp.parse().expect("exponent");
    let mut digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let body = if !(-5 < exp && exp < 15) {
        let (head, rest) = digits.split_at(1);
        let mant = if rest.is_empty() { head.to_owned() } else { format!("{head}.{rest}") };
        let esign = if exp < 0 { '-' } else { '+' };
        format!("{mant}E{esign}{:02}", exp.abs())
    } else if exp >= 0 {
        let int_len = exp as usize + 1;
        if digits.len() <= int_len {
            format!("{digits}{}", "0".repeat(int_len - digits.len()))
        } else {
            format!("{}.{}", &digits[..int_len], &digits[int_len..])
        }
    } else {
        format!("0.{}{digits}", "0".repeat((-exp - 1) as usize))
    };
    format!("{sign}{body}")
}

#[cfg(test)]
mod tests {
    use super::same_name;

    #[test]
    fn same_name_agrees_with_string_equality() {
        let alphabet = ["a", "b", "あ", "い", "_", "0"];
        let mut names = vec![String::new()];
        for len in 1..=7 {
            for seed in 0..40usize {
                let name: String = (0..len).map(|i| alphabet[(seed * 7 + i * (seed % 5 + 1)) % alphabet.len()]).collect();
                names.push(name);
            }
        }
        for a in &names {
            for b in &names {
                assert_eq!(same_name(a, b), a == b, "{a:?} {b:?}");
                for i in 0..a.len() {
                    let mut bytes = a.clone().into_bytes();
                    bytes[i] ^= 1;
                    if let Ok(changed) = String::from_utf8(bytes) {
                        assert_eq!(same_name(a, &changed), *a == changed, "{a:?} {changed:?}");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod dotnet_double_tests {
    use super::dotnet_double_to_string as f;

    #[test]
    fn matches_dotnet_framework_general_format() {
        assert_eq!(f(12851600114359308000.0), "1.28516001143593E+19");
        assert_eq!(f(9223372036854775807.0), "9.22337203685478E+18");
        assert_eq!(f(1e15), "1E+15");
        assert_eq!(f(123456789012345.0), "123456789012345");
        assert_eq!(f(0.5), "0.5");
        assert_eq!(f(1.0 / 3.0), "0.333333333333333");
        assert_eq!(f(0.0001), "0.0001");
        assert_eq!(f(0.00001), "1E-05");
        assert_eq!(f(-2.5), "-2.5");
        assert_eq!(f(100.0), "100");
        assert_eq!(f(f64::INFINITY), "∞");
    }
}
