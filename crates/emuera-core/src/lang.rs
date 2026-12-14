use crate::config::UseLanguage;
use crate::encoding::default_encoding;
use encoding_rs::EncoderResult;

/// Returns the encoded byte length of a single character in `lang`.
/// Matches .NET `Encoding.GetEncoding(codePage).GetByteCount(c.ToString())`
/// where unmappable characters fall back to single-byte `'?'` (length 1).
pub fn char_byte_len_lang(c: char, lang: UseLanguage) -> usize {
    if c.is_ascii() {
        return 1;
    }
    let mut utf8_buf = [0u8; 4];
    let s = c.encode_utf8(&mut utf8_buf);
    let mut enc = default_encoding(lang).new_encoder();
    let mut out = [0u8; 8];
    let (res, _, written) = enc.encode_from_utf8_without_replacement(s, &mut out, true);
    match res {
        EncoderResult::InputEmpty => written.max(1),
        // .NET's replacement fallback emits one '?' per UTF-16 unit, so a non-BMP character
        // (a surrogate pair) counts as 2 bytes (Survey FUNCTION276).
        EncoderResult::Unmappable(_) => c.len_utf16(),
        EncoderResult::OutputFull => written.max(1),
    }
}

/// Returns total byte length of `s` under the configured East Asian encoding (`LangManager.GetStrlenLang`).
pub fn strlen_lang(s: &str, lang: UseLanguage) -> usize {
    s.chars().map(|c| char_byte_len_lang(c, lang)).sum()
}

/// Converts a byte offset `lang_index` to a character index (`LangManager.GetUFTIndex`).
pub fn utf_index_from_lang(s: &str, lang_index: i64, lang: UseLanguage) -> usize {
    if lang_index <= 0 {
        return 0;
    }
    let total_byte = strlen_lang(s, lang) as i64;
    let char_count = s.chars().count();
    if lang_index >= total_byte {
        return char_count;
    }
    let mut utf_cnt = 0usize;
    let mut jis_cnt = 0i64;
    for c in s.chars() {
        jis_cnt += char_byte_len_lang(c, lang) as i64;
        utf_cnt += 1;
        if jis_cnt >= lang_index {
            break;
        }
    }
    utf_cnt
}

/// Extracts a substring by East Asian byte offset & byte length (`LangManager.GetSubStringLang`).
pub fn substring_lang(s: &str, start_index: i64, length: i64, lang: UseLanguage) -> String {
    let total_byte = strlen_lang(s, lang) as i64;
    if start_index >= total_byte || length == 0 {
        return String::new();
    }
    let length = if length < 0 || length > total_byte {
        total_byte
    } else {
        length
    };
    if start_index <= 0 && length == total_byte {
        return s.to_string();
    }

    let chars: Vec<char> = s.chars().collect();
    let mut utf_cnt = 0usize;
    if start_index > 0 {
        let mut jis_cnt = 0i64;
        while utf_cnt < chars.len() {
            jis_cnt += char_byte_len_lang(chars[utf_cnt], lang) as i64;
            utf_cnt += 1;
            if jis_cnt >= start_index {
                break;
            }
        }
        if utf_cnt >= chars.len() {
            return String::new();
        }
    }

    let mut ret = String::new();
    let mut jis_cnt = 0i64;
    loop {
        let c = chars[utf_cnt];
        ret.push(c);
        jis_cnt += char_byte_len_lang(c, lang) as i64;
        utf_cnt += 1;
        if jis_cnt >= length || utf_cnt >= chars.len() {
            break;
        }
    }
    ret
}

/// Converts full-width ASCII and Katakana characters to half-width (`TOHALF` / `VbStrConv.Narrow`).
pub fn to_half_width(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{3000}' => out.push(' '),
            '\u{FF01}'..='\u{FF5E}' => {
                if let Some(ascii) = char::from_u32((c as u32) - 0xFF01 + 0x21) {
                    out.push(ascii);
                }
            }
            '\u{FFE5}' => out.push('\\'),
            '。' => out.push('｡'),
            '「' => out.push('｢'),
            '」' => out.push('｣'),
            '、' => out.push('､'),
            '・' => out.push('･'),
            'ー' => out.push('ｰ'),
            '゛' => out.push('ﾞ'),
            '゜' => out.push('ﾟ'),
            _ => {
                if let Some(hw) = fullwidth_kana_to_half(c) {
                    out.push_str(hw);
                } else {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Converts half-width ASCII and Katakana characters to full-width (`TOFULL` / `VbStrConv.Wide`).
pub fn to_full_width(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() * 2);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' => out.push('\u{3000}'),
            '!'..='~' => {
                if let Some(fw) = char::from_u32((c as u32) - 0x21 + 0xFF01) {
                    out.push(fw);
                }
            }
            '｡' => out.push('。'),
            '｢' => out.push('「'),
            '｣' => out.push('」'),
            '､' => out.push('、'),
            '･' => out.push('・'),
            'ｰ' => out.push('ー'),
            'ﾞ' => out.push('゛'),
            'ﾟ' => out.push('゜'),
            _ => {
                let next = chars.get(i + 1).copied();
                if matches!(next, Some('ﾞ' | 'ﾟ'))
                    && let Some(combined) = halfwidth_kana_with_mark_to_full(c, next.unwrap())
                {
                    out.push(combined);
                    i += 2;
                    continue;
                }
                if let Some(fw) = halfwidth_kana_to_full(c) {
                    out.push(fw);
                } else {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    out
}

fn fullwidth_kana_to_half(c: char) -> Option<&'static str> {
    Some(match c {
        'ヲ' => "ｦ",
        'ァ' => "ｧ",
        'ィ' => "ｨ",
        'ゥ' => "ｩ",
        'ェ' => "ｪ",
        'ォ' => "ｫ",
        'ャ' => "ｬ",
        'ュ' => "ｭ",
        'ョ' => "ｮ",
        'ッ' => "ｯ",
        'ア' => "ｱ",
        'イ' => "ｲ",
        'ウ' => "ｳ",
        'ヴ' => "ｳﾞ",
        'エ' => "ｴ",
        'オ' => "ｵ",
        'カ' => "ｶ",
        'ガ' => "ｶﾞ",
        'キ' => "ｷ",
        'ギ' => "ｷﾞ",
        'ク' => "ｸ",
        'グ' => "ｸﾞ",
        'ケ' => "ｹ",
        'ゲ' => "ｹﾞ",
        'コ' => "ｺ",
        'ゴ' => "ｺﾞ",
        'サ' => "ｻ",
        'ザ' => "ｻﾞ",
        'シ' => "ｼ",
        'ジ' => "ｼﾞ",
        'ス' => "ｽ",
        'ズ' => "ｽﾞ",
        'セ' => "ｾ",
        'ゼ' => "ｾﾞ",
        'ソ' => "ｿ",
        'ゾ' => "ｿﾞ",
        'タ' => "ﾀ",
        'ダ' => "ﾀﾞ",
        'チ' => "ﾁ",
        'ヂ' => "ﾁﾞ",
        'ツ' => "ﾂ",
        'ヅ' => "ﾂﾞ",
        'テ' => "ﾃ",
        'デ' => "ﾃﾞ",
        'ト' => "ﾄ",
        'ド' => "ﾄﾞ",
        'ナ' => "ﾅ",
        'ニ' => "ﾆ",
        'ヌ' => "ﾇ",
        'ネ' => "ﾈ",
        'ノ' => "ﾉ",
        'ハ' => "ﾊ",
        'バ' => "ﾊﾞ",
        'パ' => "ﾊﾟ",
        'ヒ' => "ﾋ",
        'ビ' => "ﾋﾞ",
        'ピ' => "ﾋﾟ",
        'フ' => "ﾌ",
        'ブ' => "ﾌﾞ",
        'プ' => "ﾌﾟ",
        'ヘ' => "ﾍ",
        'ベ' => "ﾍﾞ",
        'ペ' => "ﾍﾟ",
        'ホ' => "ﾎ",
        'ボ' => "ﾎﾞ",
        'ポ' => "ﾎﾟ",
        'マ' => "ﾏ",
        'ミ' => "ﾐ",
        'ム' => "ﾑ",
        'メ' => "ﾒ",
        'モ' => "ﾓ",
        'ヤ' => "ﾔ",
        'ユ' => "ﾕ",
        'ヨ' => "ﾖ",
        'ラ' => "ﾗ",
        'リ' => "ﾘ",
        'ル' => "ﾙ",
        'レ' => "ﾚ",
        'ロ' => "ﾛ",
        'ワ' => "ﾜ",
        'ン' => "ﾝ",
        _ => return None,
    })
}

fn halfwidth_kana_to_full(c: char) -> Option<char> {
    Some(match c {
        'ｦ' => 'ヲ',
        'ｧ' => 'ァ',
        'ｨ' => 'ィ',
        'ｩ' => 'ゥ',
        'ｪ' => 'ェ',
        'ｫ' => 'ォ',
        'ｬ' => 'ャ',
        'ｭ' => 'ュ',
        'ﾖ' => 'ヨ',
        'ｮ' => 'ョ',
        'ｯ' => 'ッ',
        'ｱ' => 'ア',
        'ｲ' => 'イ',
        'ｳ' => 'ウ',
        'ｴ' => 'エ',
        'ｵ' => 'オ',
        'ｶ' => 'カ',
        'ｷ' => 'キ',
        'ｸ' => 'ク',
        'ｹ' => 'ケ',
        'ｺ' => 'コ',
        'ｻ' => 'サ',
        'ｼ' => 'シ',
        'ｽ' => 'ス',
        'ｾ' => 'セ',
        'ｿ' => 'ソ',
        'ﾀ' => 'タ',
        'ﾁ' => 'チ',
        'ﾂ' => 'ツ',
        'ﾃ' => 'テ',
        'ﾄ' => 'ト',
        'ﾅ' => 'ナ',
        'ﾆ' => 'ニ',
        'ﾇ' => 'ヌ',
        'ﾈ' => 'ネ',
        'ﾉ' => 'ノ',
        'ﾊ' => 'ハ',
        'ﾋ' => 'ヒ',
        'ﾌ' => 'フ',
        'ﾍ' => 'ヘ',
        'ﾎ' => 'ホ',
        'ﾏ' => 'マ',
        'ﾐ' => 'ミ',
        'ﾑ' => 'ム',
        'ﾒ' => 'メ',
        'ﾓ' => 'モ',
        'ﾔ' => 'ヤ',
        'ﾕ' => 'ユ',
        'ﾗ' => 'ラ',
        'ﾘ' => 'リ',
        'ﾙ' => 'ル',
        'ﾚ' => 'レ',
        'ﾛ' => 'ロ',
        'ﾜ' => 'ワ',
        'ﾝ' => 'ン',
        _ => return None,
    })
}

fn halfwidth_kana_with_mark_to_full(base: char, mark: char) -> Option<char> {
    match mark {
        'ﾞ' => Some(match base {
            'ｳ' => 'ヴ',
            'ｶ' => 'ガ',
            'ｷ' => 'ギ',
            'ｸ' => 'グ',
            'ｹ' => 'ゲ',
            'ｺ' => 'ゴ',
            'ｻ' => 'ザ',
            'ｼ' => 'ジ',
            'ｽ' => 'ズ',
            'ｾ' => 'ゼ',
            'ｿ' => 'ゾ',
            'ﾀ' => 'ダ',
            'ﾁ' => 'ヂ',
            'ﾂ' => 'ヅ',
            'ﾃ' => 'デ',
            'ﾄ' => 'ド',
            'ﾊ' => 'バ',
            'ﾋ' => 'ビ',
            'ﾌ' => 'ブ',
            'ﾍ' => 'ベ',
            'ﾎ' => 'ボ',
            _ => return None,
        }),
        'ﾟ' => Some(match base {
            'ﾊ' => 'パ',
            'ﾋ' => 'ピ',
            'ﾌ' => 'プ',
            'ﾍ' => 'ペ',
            'ﾎ' => 'ポ',
            _ => return None,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sjis_byte_len_and_unmappable_char() {
        assert_eq!(strlen_lang("abc", UseLanguage::Japanese), 3);
        assert_eq!(strlen_lang("あいう", UseLanguage::Japanese), 6);
        assert_eq!(strlen_lang("ｱｲｳ", UseLanguage::Japanese), 3);
        assert_eq!(strlen_lang("Aあ♥", UseLanguage::Japanese), 1 + 2 + 1);
    }

    #[test]
    fn substring_lang_matches_lang_manager_semantics() {
        // "あいう" has SJIS length 6 (2 bytes each)
        assert_eq!(substring_lang("あいう", 0, 4, UseLanguage::Japanese), "あい");
        // Mid-char start=1 advances past first char 'あ' (jis_cnt=2 >= 1) -> starts at 'い'
        assert_eq!(substring_lang("あいう", 1, 2, UseLanguage::Japanese), "い");
        // Mid-char length=3 includes second char after 'あ' reaches 4 >= 3
        assert_eq!(substring_lang("あいう", 0, 3, UseLanguage::Japanese), "あい");
        assert_eq!(substring_lang("Aあい", 1, -1, UseLanguage::Japanese), "あい");
        assert_eq!(substring_lang("A", 1, 2, UseLanguage::Japanese), "");
        assert_eq!(utf_index_from_lang("Aあい", 2, UseLanguage::Japanese), 2);
    }

    #[test]
    fn width_conversions() {
        assert_eq!(to_half_width("ＡＢＣ　１２３ガパ"), "ABC 123ｶﾞﾊﾟ");
        assert_eq!(to_full_width("ABC 123ｶﾞﾊﾟ"), "ＡＢＣ　１２３ガパ");
    }
}
