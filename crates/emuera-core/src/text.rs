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
