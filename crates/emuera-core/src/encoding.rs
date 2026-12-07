use crate::config::UseLanguage;
use crate::error::EmueraError;
use encoding_rs::{BIG5, EUC_KR, Encoding, GBK, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};
use std::path::Path;

/// Map `UseLanguage` to its codepage (`LangManager.setEncode`, used for script/string byte lengths;
/// C# save files and `SAVETEXT`/`LOADTEXT` use `UseLanguage::Japanese` / Shift_JIS unless UTF-8 is enabled).
pub fn default_encoding(lang: UseLanguage) -> &'static Encoding {
    match lang {
        UseLanguage::Japanese => SHIFT_JIS,
        UseLanguage::Korean => EUC_KR,
        UseLanguage::ChineseHans => GBK,
        UseLanguage::ChineseHant => BIG5,
    }
}

/// Decode text by checking for a Unicode BOM, then unmarked UTF-8, then the configured codepage.
pub fn decode_era_bytes(bytes: &[u8], default_lang: UseLanguage) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (cow, _) = UTF_8.decode_without_bom_handling(rest);
        return cow.into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE, 0x00, 0x00]) {
        let (chunks, remainder) = rest.as_chunks::<4>();
        let mut out: String = chunks
            .iter()
            .map(|&chunk| char::from_u32(u32::from_le_bytes(chunk)).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        if !remainder.is_empty() {
            out.push(char::REPLACEMENT_CHARACTER);
        }
        return out;
    }
    if let Some(rest) = bytes.strip_prefix(&[0x00, 0x00, 0xFE, 0xFF]) {
        let (chunks, remainder) = rest.as_chunks::<4>();
        let mut out: String = chunks
            .iter()
            .map(|&chunk| char::from_u32(u32::from_be_bytes(chunk)).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        if !remainder.is_empty() {
            out.push(char::REPLACEMENT_CHARACTER);
        }
        return out;
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _) = UTF_16LE.decode_without_bom_handling(rest);
        return cow.into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _) = UTF_16BE.decode_without_bom_handling(rest);
        return cow.into_owned();
    }
    if bytes.iter().any(|&byte| byte >= 0x80)
        && let Ok(utf8) = std::str::from_utf8(bytes)
        && !utf8.chars().any(|ch| ('\u{0080}'..='\u{009F}').contains(&ch))
    {
        return utf8.to_owned();
    }
    let enc = default_encoding(default_lang);
    let (cow, _) = enc.decode_without_bom_handling(bytes);
    cow.into_owned()
}

/// Encode text into UTF-8 (without BOM) or the configured East Asian codepage,
/// replacing unmappable characters with `?` (matching .NET `Encoding` fallback, not HTML entities).
pub fn encode_era_str(text: &str, use_utf8: bool, lang: UseLanguage) -> Vec<u8> {
    if use_utf8 {
        return text.as_bytes().to_vec();
    }
    let mut encoder = default_encoding(lang).new_encoder();
    let mut out = Vec::with_capacity(text.len());
    let mut buf = [0u8; 256];
    let mut src = text;
    while !src.is_empty() {
        let (result, read, written) =
            encoder.encode_from_utf8_without_replacement(src, &mut buf, true);
        out.extend_from_slice(&buf[..written]);
        src = &src[read..];
        match result {
            encoding_rs::EncoderResult::InputEmpty => break,
            encoding_rs::EncoderResult::OutputFull => {}
            encoding_rs::EncoderResult::Unmappable(_) => out.push(b'?'),
        }
    }
    out
}

/// Read an Era text file from disk and decode it.
pub fn read_era_file(path: &Path, default_lang: UseLanguage) -> Result<String, EmueraError> {
    let bytes = std::fs::read(path)?;
    Ok(decode_era_bytes(&bytes, default_lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_without_bom_detects_utf8_and_keeps_shift_jis_fallback() {
        for text in ["日本語のテキスト", "ASCII"] {
            assert_eq!(decode_era_bytes(text.as_bytes(), UseLanguage::Japanese), text);
        }
        let sjis_text = "日本語ｶﾀｶﾅ";
        let (encoded, _, _) = SHIFT_JIS.encode(sjis_text);
        assert_eq!(decode_era_bytes(&encoded, UseLanguage::Japanese), sjis_text);
        assert_eq!(
            decode_era_bytes(&[0xC2, 0x80], UseLanguage::Japanese),
            "ﾂ\u{80}"
        );
    }

    #[test]
    fn decode_shift_jis_without_bom() {
        let (encoded, _, _) = SHIFT_JIS.encode("テスト文字列");
        assert_eq!(
            decode_era_bytes(&encoded, UseLanguage::Japanese),
            "テスト文字列"
        );
    }

    #[test]
    fn decode_utf8_with_bom() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("UTF8テスト♥".as_bytes());
        assert_eq!(decode_era_bytes(&bytes, UseLanguage::Japanese), "UTF8テスト♥");
    }

    #[test]
    fn decode_utf32_with_truncated_tail_marks_replacement() {
        let mut le = vec![0xFF, 0xFE, 0x00, 0x00];
        le.extend_from_slice(&u32::from('あ').to_le_bytes());
        le.extend_from_slice(&[0x41, 0x00]);
        assert_eq!(decode_era_bytes(&le, UseLanguage::Japanese), "あ\u{FFFD}");
        let mut be = vec![0x00, 0x00, 0xFE, 0xFF];
        be.extend_from_slice(&u32::from('A').to_be_bytes());
        assert_eq!(decode_era_bytes(&be, UseLanguage::Japanese), "A");
        be.push(0x00);
        assert_eq!(decode_era_bytes(&be, UseLanguage::Japanese), "A\u{FFFD}");
    }

    #[test]
    fn decode_utf16le_with_bom() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "UTF16テスト".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_era_bytes(&bytes, UseLanguage::Japanese), "UTF16テスト");
    }

    #[test]
    fn encode_roundtrip_sjis_and_utf8() {
        let text = "日本語テキスト123";
        let sjis = encode_era_str(text, false, UseLanguage::Japanese);
        assert_eq!(decode_era_bytes(&sjis, UseLanguage::Japanese), text);

        let utf8 = encode_era_str(text, true, UseLanguage::Japanese);
        assert_eq!(std::str::from_utf8(&utf8).unwrap(), text);

        assert_eq!(
            encode_era_str("A♥B", false, UseLanguage::Japanese),
            b"A?B"
        );
        assert_eq!(
            encode_era_str("A♥B", true, UseLanguage::Japanese),
            "A♥B".as_bytes()
        );
    }

    #[test]
    fn decode_utf32_boms() {
        let mut le = vec![0xFF, 0xFE, 0x00, 0x00];
        let mut be = vec![0x00, 0x00, 0xFE, 0xFF];
        for ch in "あ♥".chars() {
            let code = u32::from(ch);
            le.extend_from_slice(&code.to_le_bytes());
            be.extend_from_slice(&code.to_be_bytes());
        }
        assert_eq!(decode_era_bytes(&le, UseLanguage::Japanese), "あ♥");
        assert_eq!(decode_era_bytes(&be, UseLanguage::Japanese), "あ♥");
    }
}
