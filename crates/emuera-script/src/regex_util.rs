//! .NET 互換の正規表現ヘルパー。
//!
//! 本家 Emuera は `System.Text.RegularExpressions.Regex` を使うため、ERB スクリプトは
//! 後方参照 (`\1`) や先読み・後読み (`(?=...)`, `(?<!...)`) を普通に使う。
//! `regex` クレートはそれらを受け付けないので、`fancy-regex` を使う。
//! (`fancy-regex` は高度な構文を含まないパターンを内部で `regex` に委譲するため、通常のパターンの性能は変わらない。)
//!
//! FINDELEMENT などは描画のたびに同じパターンで呼ばれるため、コンパイル結果をスレッドローカルにキャッシュする。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use emuera_core::EmueraError;
pub use fancy_regex::Regex;

/// キャッシュに保持するパターン数の上限。超えたら全消去する (動的パターンの無制限な増加を防ぐ)。
const CACHE_CAPACITY: usize = 256;

thread_local! {
    static CACHE: RefCell<HashMap<String, Rc<Regex>>> = RefCell::new(HashMap::new());
}

/// パターンをコンパイルする (キャッシュ付き)。失敗時は `{prefix}正規表現が不正です: …` のコードエラー。
pub fn compile(pattern: &str, prefix: &str) -> Result<Rc<Regex>, EmueraError> {
    compile_with(pattern, |_, e| format!("{prefix}正規表現が不正です: {e}"))
}

/// .NET `ArgumentException.Message` for a bad pattern, as Native Emuera shows it after
/// `第2引数が正規表現として不正です：`. Only the unterminated-set wording is confirmed by the
/// Compatibility Survey; other errors fall back to the fancy-regex text.
pub fn dotnet_parse_message(pattern: &str, e: &fancy_regex::Error) -> String {
    use fancy_regex::{Error, ParseError};
    match e {
        Error::ParseError(_, ParseError::InvalidClass) => {
            format!("解析中 \"{pattern}\" - 未終了の [] セットです。")
        }
        _ => e.to_string(),
    }
}

/// [`compile`] with a caller-built message: `message(dotnet_detail, error)`.
pub fn compile_with(
    pattern: &str,
    message: impl FnOnce(String, &fancy_regex::Error) -> String,
) -> Result<Rc<Regex>, EmueraError> {
    if let Some(re) = CACHE.with(|c| c.borrow().get(pattern).cloned()) {
        return Ok(re);
    }
    let re = Rc::new(Regex::new(pattern).map_err(|e| {
        EmueraError::code(message(dotnet_parse_message(pattern, &e), &e))
    })?);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= CACHE_CAPACITY {
            c.clear();
        }
        c.insert(pattern.to_owned(), Rc::clone(&re));
    });
    Ok(re)
}

/// マッチ実行時エラー (バックトラック上限超過など) を Emuera のエラーに変換する。
pub fn runtime_err(prefix: &str, e: fancy_regex::Error) -> EmueraError {
    EmueraError::exe(format!("{prefix}正規表現の実行に失敗しました: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backreference_is_supported() {
        let re = compile(r"([^ ])\1{15}", "").unwrap();
        assert!(re.is_match(&"-".repeat(16)).unwrap());
        assert!(!re.is_match(&"-".repeat(15)).unwrap());
        assert!(!re.is_match(&" ".repeat(20)).unwrap());
    }

    #[test]
    fn lookaround_is_supported() {
        let re = compile(r"(?<=a)b(?!c)", "").unwrap();
        assert!(re.is_match("ab").unwrap());
        assert!(!re.is_match("abc").unwrap());
        assert!(!re.is_match("xb").unwrap());
    }

    #[test]
    fn cache_returns_same_instance() {
        let a = compile("x+y", "").unwrap();
        let b = compile("x+y", "").unwrap();
        assert!(Rc::ptr_eq(&a, &b));
    }

    #[test]
    fn invalid_pattern_reports_prefix() {
        let err = compile("(", "REGEXPMATCH: ").unwrap_err();
        assert!(err.to_string().contains("REGEXPMATCH: 正規表現が不正です"));
    }
}
