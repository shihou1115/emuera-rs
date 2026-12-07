use crate::config::UseLanguage;
use crate::encoding::decode_era_bytes;
use crate::error::EmueraError;
use crate::stream::split_era_lines;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// `_Rename.csv` replacement dictionary (`[[KEY]]` -> `VALUE`).
/// Preserves the exact insertion order & escaping semantics of `ParserMediator.LoadEraExRenameFile`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RenameMap {
    entries: Vec<(String, String)>,
    /// key -> index into `entries`.
    lookup: HashMap<String, usize>,
    #[serde(default)]
    has_non_bracket_keys: bool,
}

impl RenameMap {
    pub fn load_from_file(path: &Path, lang: UseLanguage) -> Result<Self, EmueraError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(path)?;
        let text = decode_era_bytes(&bytes, lang);
        Ok(Self::from_str(&text))
    }

    pub fn from_text(text: &str) -> Self {
        Self::from_str(text)
    }

    fn from_str(text: &str) -> Self {
        let mut map = Self::default();
        for line in split_era_lines(text) {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            // Split on `\,` (escaped commas) first, just like `Regex(@"\\,")` in ParserMediator.cs.
            let mut base_tokens: Vec<&str> = line.split("\\,").collect();
            let last_part = match base_tokens.last() {
                Some(s) if s.contains(',') => *s,
                _ => continue,
            };
            let mut last_split = last_part.split(',');
            let before_comma = last_split.next().unwrap_or("");
            let after_comma = last_split.next().unwrap_or("");
            if let Some(slot) = base_tokens.last_mut() {
                *slot = before_comma;
            }
            let value = base_tokens.join(",").trim().to_string();
            let key = format!("[[{}]]", after_comma.trim());
            map.insert(key, value);
        }
        map
    }

    pub fn insert(&mut self, key: String, value: String) {
        if !is_bracket_key(&key) {
            self.has_non_bracket_keys = true;
        }
        if let Some(&idx) = self.lookup.get(&key) {
            self.entries[idx].1 = value;
        } else {
            self.lookup.insert(key.clone(), self.entries.len());
            self.entries.push((key, value));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.lookup.get(key).map(|&i| self.entries[i].1.as_str())
    }

    /// Equivalent to Emuera's `foreach (pair in RenameDic) line = line.Replace(pair.Key, pair.Value)`,
    /// but only visits the entries whose key actually occurs in the line: every key has the shape
    /// `[[...]]`, so the candidates are the `[[` .. `]]` spans of the current text. Entries are still
    /// applied in insertion order, so a replacement that produces a later entry's key chains as before.
    pub fn apply(&self, line: &str) -> String {
        self.apply_cow(line).into_owned()
    }

    pub fn apply_cow<'a>(&self, line: &'a str) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        if self.entries.is_empty() {
            return Cow::Borrowed(line);
        }
        if self.has_non_bracket_keys {
            let mut out: Option<String> = None;
            for (key, value) in &self.entries {
                if key.is_empty() {
                    continue;
                }
                let current = out.as_deref().unwrap_or(line);
                if current.contains(key.as_str()) {
                    out = Some(current.replace(key.as_str(), value.as_str()));
                }
            }
            return match out {
                Some(s) => Cow::Owned(s),
                None => Cow::Borrowed(line),
            };
        }
        if !line.contains("[[") || !line.contains("]]") {
            return Cow::Borrowed(line);
        }
        let Some(mut idx) = self.first_entry_in(line, None) else {
            return Cow::Borrowed(line);
        };
        let (key, value) = &self.entries[idx];
        let mut out = line.replace(key.as_str(), value.as_str());
        while let Some(next) = self.first_entry_in(&out, Some(idx)) {
            idx = next;
            let (key, value) = &self.entries[idx];
            out = out.replace(key.as_str(), value.as_str());
        }
        Cow::Owned(out)
    }

    /// Smallest entry index (greater than `after`) whose key occurs in `s`.
    fn first_entry_in(&self, s: &str, after: Option<usize>) -> Option<usize> {
        let bytes = s.as_bytes();
        let pairs = |a: u8| {
            (0..bytes.len().saturating_sub(1)).filter(move |&i| bytes[i] == a && bytes[i + 1] == a)
        };
        let closes: Vec<usize> = pairs(b']').map(|j| j + 2).collect();
        let mut best: Option<usize> = None;
        for open in pairs(b'[') {
            for &end in closes.iter().filter(|&&end| end >= open + 4) {
                if let Some(&idx) = self.lookup.get(&s[open..end])
                    && after.is_none_or(|a| idx > a)
                    && best.is_none_or(|b| idx < b)
                {
                    best = Some(idx);
                }
            }
        }
        best
    }
}

fn is_bracket_key(key: &str) -> bool {
    key.len() >= 4 && key.starts_with("[[") && key.ends_with("]]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_apply_rename_with_escaped_commas() {
        let text = "; comment\n100,TARGET_ID\nA\\,B,COMPLEX\n";
        let map = RenameMap::from_text(text);
        assert_eq!(map.get("[[TARGET_ID]]"), Some("100"));
        assert_eq!(map.get("[[COMPLEX]]"), Some("A,B"));
        assert_eq!(
            map.apply("PRINTFORML [[TARGET_ID]] [[COMPLEX]]"),
            "PRINTFORML 100 A,B"
        );
    }

    #[test]
    fn apply_keeps_dictionary_order_and_chaining() {
        // [[A]] -> "[[B]]" (B is later: chains), [[B]] -> "x", [[C]] -> "[[A]]" (A is earlier: no chain)
        let map = RenameMap::from_text("[[B]],A\nx,B\n[[A]],C\n");
        assert_eq!(map.apply("[[A]]/[[B]]/[[C]]"), "x/x/[[A]]");
        // overlapping brackets and unknown keys
        let map = RenameMap::from_text("1,X\n");
        assert_eq!(map.apply("[[[X]]]] [[Y]] [[X]]"), "[1]] [[Y]] 1");
        assert_eq!(map.apply("no brackets"), "no brackets");
    }

    #[test]
    fn parse_keeps_parser_mediator_last_segment_rule() {
        // ParserMediator only looks at the segment after the last `\,`: no comma there skips the line.
        let map = RenameMap::from_text("a,b\\,c\n");
        assert!(map.is_empty());
        // Fields after the second comma are dropped.
        let map = RenameMap::from_text("v,K,extra\n");
        assert_eq!(map.get("[[K]]"), Some("v"));
    }

    #[test]
    fn manually_inserted_non_bracket_keys_still_apply_in_order() {
        let mut map = RenameMap::default();
        map.insert("[[A]]".to_string(), "FOO".to_string());
        map.insert("FOO".to_string(), "BAR".to_string());
        assert_eq!(map.apply("[[A]] FOO"), "BAR BAR");
        assert_eq!(map.apply("nothing"), "nothing");
    }
}

#[cfg(test)]
#[test]
fn apply_cow_borrows_on_miss_and_chains_on_match() {
    use std::borrow::Cow;
    let map = RenameMap::from_text("[[B]],A\n結果,B\n");
    assert!(matches!(map.apply_cow("[[UNKNOWN]]"), Cow::Borrowed("[[UNKNOWN]]")));
    assert!(matches!(map.apply_cow("plain"), Cow::Borrowed("plain")));
    assert!(matches!(map.apply_cow("[[A]]"), Cow::Owned(value) if value == "結果"));
}
