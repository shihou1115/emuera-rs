use std::{fs, io::ErrorKind, path::Path};

use crate::config::encode_config_str;
use crate::{EmueraError, UseLanguage, decode_era_bytes, split_era_lines};

pub const MAX_GROUP: usize = 10;
pub const MAX_FKEY: usize = 12;
pub const MAX_MACRO: usize = MAX_GROUP * MAX_FKEY;

#[derive(Debug, Clone)]
pub struct KeyMacroStore {
    groups: [String; MAX_GROUP],
    macros: [[String; MAX_FKEY]; MAX_GROUP],
    changed: bool,
}

impl Default for KeyMacroStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyMacroStore {
    pub fn new() -> Self {
        Self {
            groups: std::array::from_fn(|g| format!("マクログループ{g}に設定")),
            macros: Default::default(),
            changed: false,
        }
    }

    pub fn load_from_file(&mut self, path: &Path, lang: UseLanguage) -> Result<(), EmueraError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        let text = decode_era_bytes(&bytes, lang);
        for line in split_era_lines(&text) {
            let line = line.as_str();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            if let Some((group, name)) = line.strip_prefix("グループ").and_then(|s| s.split_once(':')) {
                if let Some(group) = group_index(group)
                    && name.encode_utf16().count() >= 2
                {
                    self.groups[group] = name.to_owned();
                }
                continue;
            }
            let (group, key) = if let Some(rest) = line.strip_prefix('G') {
                let Some((group, key)) = rest.split_once(':') else { continue };
                let Some(group @ 1..) = group_index(group) else { continue };
                (group, key)
            } else {
                (0, line)
            };
            if let Some((key, value)) = key.strip_prefix("マクロキーF").and_then(|s| s.split_once(':'))
                && let Ok(fkey) = key.parse::<usize>()
                && (1..=MAX_FKEY).contains(&fkey)
                && key == fkey.to_string()
            {
                self.macros[group][fkey - 1] = value.to_owned();
            }
        }
        Ok(())
    }

    pub fn save_to_file(&self, path: &Path, lang: UseLanguage) -> Result<(), EmueraError> {
        if !self.is_changed() {
            return Ok(());
        }
        let mut text = String::new();
        for (group, name) in self.groups.iter().enumerate() {
            text.push_str(&format!("グループ{group}:{name}\r\n"));
        }
        for (group, macros) in self.macros.iter().enumerate() {
            for (key, value) in macros.iter().enumerate() {
                if group != 0 {
                    text.push_str(&format!("G{group}:"));
                }
                text.push_str(&format!("マクロキーF{}:{value}\r\n", key + 1));
            }
        }
        fs::write(path, encode_config_str(&text, lang))?;
        Ok(())
    }

    pub fn set_macro(&mut self, fkey: usize, group: usize, text: &str) {
        self.macros[group][fkey] = text.to_owned();
        self.changed = true;
    }

    pub fn get_macro(&self, fkey: usize, group: usize) -> &str {
        &self.macros[group][fkey]
    }

    pub fn group_name(&self, group: usize) -> &str {
        &self.groups[group]
    }

    pub fn set_group_name(&mut self, group: usize, name: &str) {
        self.groups[group] = name.to_owned();
        self.changed = true;
    }

    pub fn groups(&self) -> &[String] {
        &self.groups
    }

    pub fn macros_by_group(&self) -> Vec<Vec<String>> {
        self.macros.iter().map(|group| group.to_vec()).collect()
    }

    pub fn is_changed(&self) -> bool {
        self.changed
    }
}

fn group_index(input: &str) -> Option<usize> {
    let mut chars = input.chars();
    match (chars.next(), chars.next()) {
        (Some(digit @ '0'..='9'), None) => digit.to_digit(10).map(|digit| digit as usize),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode_era_str;

    #[test]
    fn defaults_and_missing_file() {
        let mut store = KeyMacroStore::new();
        assert_eq!(store.groups().len(), MAX_GROUP);
        for group in 0..MAX_GROUP {
            assert_eq!(store.group_name(group), format!("マクログループ{group}に設定"));
            for key in 0..MAX_FKEY {
                assert_eq!(store.get_macro(key, group), "");
            }
        }
        let path = std::env::current_dir().unwrap().join(format!("missing-macro-{}.txt", std::process::id()));
        store.save_to_file(&path, UseLanguage::Japanese).unwrap();
        store.load_from_file(&path, UseLanguage::Japanese).unwrap();
        assert!(!store.is_changed());
        assert!(!path.exists());
    }

    #[test]
    fn non_japanese_macro_file_round_trips_japanese_labels() {
        let path = std::env::current_dir().unwrap().join(format!("macro-korean-{}.txt", std::process::id()));
        let lang = UseLanguage::Korean;
        let mut store = KeyMacroStore::new();
        store.set_group_name(1, "ｸﾞﾙｰﾌﾟ");
        store.set_macro(2, 1, "ﾃｽﾄ入力");
        store.save_to_file(&path, lang).unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut loaded = KeyMacroStore::new();
        loaded.load_from_file(&path, lang).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(loaded.groups(), store.groups());
        assert_eq!(loaded.macros_by_group(), store.macros_by_group());
    }

    #[test]
    fn utf8_and_shift_jis_round_trip() {
        let path = std::env::current_dir().unwrap().join(format!("macro-test-{}.txt", std::process::id()));
        let lang = UseLanguage::Japanese;
        let input = ";マクロキーF1:無視\r\n\r\nグループ猫:無視\r\nマクロキーF猫:無視\r\nG猫:マクロキーF1:無視\r\nグループ9:日本語\r\nG9:マクロキーF12:  台詞:続き  \r\n";
        let mut utf8 = vec![0xef, 0xbb, 0xbf];
        utf8.extend(encode_era_str(input, true, lang));
        fs::write(&path, utf8).unwrap();
        let mut store = KeyMacroStore::new();
        store.load_from_file(&path, lang).unwrap();
        assert!(!store.is_changed());
        assert_eq!(store.group_name(9), "日本語");
        assert_eq!(store.get_macro(0, 0), "");
        assert_eq!(store.get_macro(11, 9), "  台詞:続き  ");
        store.set_group_name(0, "基本");
        store.set_macro(0, 0, "入力");
        assert!(store.is_changed());
        store.save_to_file(&path, lang).unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut loaded = KeyMacroStore::new();
        loaded.load_from_file(&path, lang).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(std::str::from_utf8(&bytes).is_err());
        assert_eq!(decode_era_bytes(&bytes, lang).matches("\r\n").count(), MAX_GROUP + MAX_MACRO);
        assert_eq!(loaded.groups(), store.groups());
        assert_eq!(loaded.macros_by_group(), store.macros_by_group());
    }
}
