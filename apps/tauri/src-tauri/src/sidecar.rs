use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Deserialize, Serialize};

pub const MAX_BOOKMARK_HISTORY: usize = 20;
pub const MAX_BOOKMARK_SUMMARY_CHARS: usize = 8_000;
pub const MAX_GLOSSARY_ENTRIES: usize = 200;
pub const MAX_GLOSSARY_TERM_CHARS: usize = 80;
pub const MAX_GLOSSARY_NOTE_CHARS: usize = 160;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SlotBookmark {
    pub slot_key: String,
    pub summary: String,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BookmarkRevision {
    pub summary: String,
    #[serde(default)]
    pub last_summarized_lines: usize,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoryBookmarks {
    pub game_key: String,
    pub game_title: String,
    pub rolling_summary: String,
    pub last_summarized_lines: usize,
    pub updated_at: u64,
    pub slots: BTreeMap<String, SlotBookmark>,
    #[serde(default)]
    pub last_source: String,
    #[serde(default)]
    pub history: Vec<BookmarkRevision>,
}

impl StoryBookmarks {
    /// Updates `rolling_summary`, archiving the previous non-empty summary when it changes.
    pub fn record_summary(
        &mut self,
        summary: String,
        last_summarized_lines: Option<usize>,
        updated_at: u64,
        source: &str,
    ) {
        if !self.rolling_summary.trim().is_empty() && self.rolling_summary != summary {
            let prev_source = if self.last_source.is_empty() {
                "ai".to_owned()
            } else {
                self.last_source.clone()
            };
            let prev_summary = std::mem::take(&mut self.rolling_summary);
            self.history.insert(0, BookmarkRevision {
                summary: prev_summary,
                last_summarized_lines: self.last_summarized_lines,
                updated_at: self.updated_at,
                source: prev_source,
            });
            self.history.truncate(MAX_BOOKMARK_HISTORY);
        }
        self.rolling_summary = summary;
        if let Some(lines) = last_summarized_lines {
            self.last_summarized_lines = lines;
        }
        self.updated_at = updated_at;
        self.last_source = source.to_owned();
    }

    /// Restores `history[index]`, archiving the current summary first so restore is reversible.
    pub fn restore_revision(&mut self, index: usize, updated_at: u64) -> Result<(), String> {
        let Some(rev) = self.history.get(index).cloned() else {
            return Err("指定された履歴が見つかりません".into());
        };
        self.record_summary(rev.summary, Some(rev.last_summarized_lines), updated_at, "restore");
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GlossaryEntry {
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationGlossary {
    #[serde(default)]
    pub game_key: String,
    #[serde(default)]
    pub entries: Vec<GlossaryEntry>,
    #[serde(default)]
    pub updated_at: u64,
}

pub fn validate_glossary_entries(entries: &[GlossaryEntry]) -> Result<Vec<GlossaryEntry>, String> {
    if entries.len() > MAX_GLOSSARY_ENTRIES {
        return Err("翻訳辞書は最大 200 件までです".into());
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let source = entry.source.trim();
        let target = entry.target.trim();
        let note = entry.note.trim();
        if source.is_empty() || target.is_empty() {
            return Err("用語と訳語はどちらも入力してください".into());
        }
        if source.chars().count() > MAX_GLOSSARY_TERM_CHARS
            || target.chars().count() > MAX_GLOSSARY_TERM_CHARS
        {
            return Err("用語・訳語は 80 文字以内で指定してください".into());
        }
        if note.chars().count() > MAX_GLOSSARY_NOTE_CHARS {
            return Err("補足は 160 文字以内で指定してください".into());
        }
        if !seen.insert(source.to_lowercase()) {
            return Err(format!("同じ用語が重複しています: {source}"));
        }
        out.push(GlossaryEntry {
            source: source.to_owned(),
            target: target.to_owned(),
            note: note.to_owned(),
        });
    }
    Ok(out)
}

pub fn format_glossary_entry(entry: &GlossaryEntry) -> String {
    if entry.note.is_empty() {
        format!("- {} => {}", entry.source, entry.target)
    } else {
        format!("- {} => {} ({})", entry.source, entry.target, entry.note)
    }
}

/// Selects glossary entries within `max_tokens`, prioritizing terms appearing in `source_text`.
pub fn select_glossary_for_text<'a>(
    entries: &'a [GlossaryEntry],
    source_text: &str,
    max_tokens: usize,
) -> Vec<&'a GlossaryEntry> {
    let text_lower = source_text.to_lowercase();
    let mut used = 0usize;
    let mut chosen = Vec::new();
    let mut chosen_idx = HashSet::new();
    for (idx, entry) in entries.iter().enumerate() {
        let key = entry.source.trim().to_lowercase();
        if key.is_empty() || !text_lower.contains(&key) {
            continue;
        }
        let cost = emuera_llm::estimate_tokens(&format_glossary_entry(entry)).max(1);
        if used + cost > max_tokens {
            continue;
        }
        used += cost;
        chosen.push(entry);
        chosen_idx.insert(idx);
    }
    for (idx, entry) in entries.iter().enumerate() {
        if chosen_idx.contains(&idx) {
            continue;
        }
        let cost = emuera_llm::estimate_tokens(&format_glossary_entry(entry)).max(1);
        if used + cost > max_tokens {
            break;
        }
        used += cost;
        chosen.push(entry);
    }
    chosen
}

pub fn game_key(game_dir: &Path) -> String {
    let path = game_dir.canonicalize().unwrap_or_else(|_| game_dir.to_owned());
    let normalized = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let hash = normalized.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    let name: String = path.file_name().unwrap_or_default().to_string_lossy().chars().take(40)
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    format!("{name}-{hash:016x}")
}

fn atomic_write_json<T: Serialize>(dir: &Path, filename: &str, prefix: &str, value: &T) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec_pretty(value)?;
    let (temp, mut file) = loop {
        let temp = dir.join(format!("{prefix}-{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, dir.join(filename)));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn load_bookmarks(app_data_dir: &Path, game_dir: &Path, game_title: &str) -> io::Result<StoryBookmarks> {
    let game_key = game_key(game_dir);
    let path = app_data_dir.join("ai_sidecars").join(&game_key).join("bookmarks.json");
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(StoryBookmarks {
            game_key, game_title: game_title.to_owned(), ..Default::default()
        }),
        Err(error) => Err(error),
    }
}

pub fn save_bookmarks(app_data_dir: &Path, game_dir: &Path, bookmarks: &StoryBookmarks) -> io::Result<()> {
    let dir = app_data_dir.join("ai_sidecars").join(game_key(game_dir));
    atomic_write_json(&dir, "bookmarks.json", "bookmarks", bookmarks)
}

pub fn load_glossary(app_data_dir: &Path, game_dir: &Path) -> io::Result<TranslationGlossary> {
    let key = game_key(game_dir);
    let path = app_data_dir.join("ai_sidecars").join(&key).join("glossary.json");
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(TranslationGlossary {
            game_key: key, ..Default::default()
        }),
        Err(error) => Err(error),
    }
}

pub fn save_glossary(app_data_dir: &Path, game_dir: &Path, glossary: &TranslationGlossary) -> io::Result<()> {
    let dir = app_data_dir.join("ai_sidecars").join(game_key(game_dir));
    atomic_write_json(&dir, "glossary.json", "glossary", glossary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "emuera-sidecar-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn legacy_bookmarks_deserialize_and_history_is_capped_and_restorable() {
        let legacy = r#"{
            "game_key": "demo-0001",
            "game_title": "Demo",
            "rolling_summary": "Initial",
            "last_summarized_lines": 10,
            "updated_at": 100,
            "slots": {}
        }"#;
        let mut bm: StoryBookmarks = serde_json::from_str(legacy).unwrap();
        assert!(bm.last_source.is_empty());
        assert!(bm.history.is_empty());

        for i in 1..=25 {
            bm.record_summary(format!("Rev {i}"), Some(10 + i), 100 + i as u64, "ai");
        }
        assert_eq!(bm.rolling_summary, "Rev 25");
        assert_eq!(bm.history.len(), MAX_BOOKMARK_HISTORY);
        assert_eq!(bm.history[0].summary, "Rev 24");
        assert_eq!(bm.history[0].source, "ai");

        // No-op update with identical text does not push a duplicate entry.
        bm.record_summary("Rev 25".into(), Some(35), 200, "manual");
        assert_eq!(bm.history[0].summary, "Rev 24");

        // Restore archives the current summary and swaps back cleanly.
        assert!(bm.restore_revision(99, 300).is_err());
        bm.restore_revision(0, 300).unwrap();
        assert_eq!(bm.rolling_summary, "Rev 24");
        assert_eq!(bm.last_source, "restore");
        assert_eq!(bm.history[0].summary, "Rev 25");
        assert_eq!(bm.history[0].source, "manual");
    }

    #[test]
    fn glossary_validates_bounds_duplicates_and_persists_outside_game_dir() {
        let empty = vec![GlossaryEntry { source: " ".into(), target: "ok".into(), note: String::new() }];
        assert!(validate_glossary_entries(&empty).unwrap_err().contains("どちらも入力"));

        let too_long = vec![GlossaryEntry { source: "あ".repeat(81), target: "ok".into(), note: String::new() }];
        assert!(validate_glossary_entries(&too_long).unwrap_err().contains("80 文字以内"));

        let note_long = vec![GlossaryEntry { source: "a".into(), target: "b".into(), note: "n".repeat(161) }];
        assert!(validate_glossary_entries(&note_long).unwrap_err().contains("160 文字以内"));

        let dup = vec![
            GlossaryEntry { source: "Alice".into(), target: "アリス".into(), note: String::new() },
            GlossaryEntry { source: " alice ".into(), target: "ありす".into(), note: String::new() },
        ];
        assert!(validate_glossary_entries(&dup).unwrap_err().contains("重複"));

        let too_many: Vec<_> = (0..=MAX_GLOSSARY_ENTRIES)
            .map(|i| GlossaryEntry { source: format!("k{i}"), target: format!("v{i}"), note: String::new() })
            .collect();
        assert!(validate_glossary_entries(&too_many).unwrap_err().contains("最大 200 件"));

        let app_data = temp_dir("app");
        let game_dir = temp_dir("game");
        let clean = validate_glossary_entries(&[
            GlossaryEntry { source: " Cafe ".into(), target: " 喫茶 ".into(), note: " 店名 ".into() },
        ]).unwrap();
        let saved = TranslationGlossary {
            game_key: game_key(&game_dir),
            entries: clean.clone(),
            updated_at: 42,
        };
        save_glossary(&app_data, &game_dir, &saved).unwrap();
        assert_eq!(load_glossary(&app_data, &game_dir).unwrap(), saved);
        assert!(!game_dir.join("ai_sidecars").exists());
        assert!(!game_dir.join("glossary.json").exists());

        let _ = fs::remove_dir_all(app_data);
        let _ = fs::remove_dir_all(game_dir);
    }

    #[test]
    fn glossary_selection_prioritizes_matches_and_respects_token_budget() {
        let entries = vec![
            GlossaryEntry { source: "Unused".into(), target: "未使用".into(), note: String::new() },
            GlossaryEntry { source: "Cafe".into(), target: "喫茶".into(), note: "場所".into() },
            GlossaryEntry { source: "Hero".into(), target: "主人公".into(), note: String::new() },
        ];
        let picked = select_glossary_for_text(&entries, "Welcome to the cafe!", 400);
        assert_eq!(picked[0].source, "Cafe");
        let tight = select_glossary_for_text(&entries, "Welcome to the cafe!", 8);
        assert_eq!(tight.len(), 1);
        assert_eq!(tight[0].source, "Cafe");
    }
}
