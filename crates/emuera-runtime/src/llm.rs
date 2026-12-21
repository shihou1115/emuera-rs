//! Script-side LLM data and host-independent request handling.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use emuera_core::EmueraError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::RuntimeGame;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmJsonValue {
    Int(i64),
    Str(String),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FieldType {
    Enum(Vec<String>),
    Int(Option<(i64, i64)>),
    Str(Option<usize>),
    Bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactJsonSchema(BTreeMap<String, FieldType>);

impl CompactJsonSchema {
    pub fn parse(dsl: &str) -> Result<Self, String> {
        let mut fields = BTreeMap::new();
        let dsl = dsl.trim().strip_suffix(';').unwrap_or(dsl.trim());
        if dsl.trim().is_empty() {
            return Err("Schema must contain at least one field".into());
        }
        for field in dsl.split(';') {
            let (name, ty) = field.split_once(':').ok_or_else(|| format!("Expected field:type: {field}"))?;
            let name = name.trim();
            let mut chars = name.chars();
            if !chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
                || !chars.all(|c| c == '_' || c.is_alphanumeric())
            {
                return Err(format!("Invalid field name: {name}"));
            }

            let ty = ty.trim();
            let parameter = |prefix: &str| ty.strip_prefix(prefix).and_then(|s| s.strip_suffix(')'));
            let field_type = match ty {
                "int" => FieldType::Int(None),
                "str" => FieldType::Str(None),
                "bool" => FieldType::Bool,
                _ if let Some(options) = parameter("enum(") => {
                    let options: Vec<_> = options.split(',').map(|s| s.trim().to_owned()).collect();
                    if options.iter().any(String::is_empty) {
                        return Err(format!("{name}: empty enum option"));
                    }
                    FieldType::Enum(options)
                }
                _ if let Some(range) = parameter("int(") => {
                    let parse = || {
                        let (min, max) = range.split_once("..")?;
                        Some((min.trim().parse::<i64>().ok()?, max.trim().parse::<i64>().ok()?))
                    };
                    let (min, max) = parse().filter(|(min, max)| min <= max)
                        .ok_or_else(|| format!("{name}: invalid integer range"))?;
                    FieldType::Int(Some((min, max)))
                }
                _ if let Some(length) = parameter("str(") => {
                    let length = length.trim().parse::<usize>().ok().filter(|n| *n > 0)
                        .ok_or_else(|| format!("{name}: maximum string length must be positive"))?;
                    FieldType::Str(Some(length))
                }
                _ => return Err(format!("{name}: invalid field type {ty}")),
            };
            if fields.insert(name.to_owned(), field_type).is_some() {
                return Err(format!("Duplicate field: {name}"));
            }
        }
        Ok(Self(fields))
    }

    pub fn to_json_schema(&self) -> Value {
        let properties: BTreeMap<_, _> = self.0.iter().map(|(name, field)| {
            let schema = match field {
                FieldType::Enum(options) => json!({"type": "string", "enum": options}),
                FieldType::Int(None) => json!({"type": "integer"}),
                FieldType::Int(Some((min, max))) => json!({"type": "integer", "minimum": min, "maximum": max}),
                FieldType::Str(None) => json!({"type": "string"}),
                FieldType::Str(Some(max)) => json!({"type": "string", "maxLength": max}),
                FieldType::Bool => json!({"type": "boolean"}),
            };
            (name, schema)
        }).collect();
        json!({
            "type": "object",
            "properties": properties,
            "required": self.0.keys().collect::<Vec<_>>(),
            "additionalProperties": false,
        })
    }

    pub fn validate_and_clamp(&self, val: &Value) -> Result<BTreeMap<String, LlmJsonValue>, String> {
        let object = val.as_object().ok_or("Expected a JSON object")?;
        if let Some(name) = object.keys().find(|name| !self.0.contains_key(*name)) {
            return Err(format!("Unknown field: {name}"));
        }
        self.0.iter().map(|(name, ty)| {
            let value = object.get(name).ok_or_else(|| format!("Missing field: {name}"))?;
            let validated = match ty {
                FieldType::Enum(options) => value.as_str().filter(|s| options.iter().any(|v| v == s))
                    .map(|s| LlmJsonValue::Str(s.to_owned())),
                FieldType::Int(None) => value.as_i64().map(LlmJsonValue::Int),
                FieldType::Int(Some((min, max))) => value.as_i64().map(|n| n.clamp(*min, *max))
                    .or_else(|| value.as_u64().map(|_| *max)).map(LlmJsonValue::Int),
                FieldType::Str(max) => value.as_str().map(|s| LlmJsonValue::Str(match max {
                    Some(max) => s.chars().take(*max).collect(),
                    None => s.to_owned(),
                })),
                FieldType::Bool => value.as_bool().map(LlmJsonValue::Bool),
            };
            validated.map(|value| (name.clone(), value)).ok_or_else(|| format!("Invalid value for field: {name}"))
        }).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmMemoryEntry {
    pub key: String,
    pub text: String,
    pub importance: i64,
    pub created_turn: u64,
}

/// One message of a conversation thread (`role` is `user` or `assistant`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmChatTurn {
    pub role: String,
    pub text: String,
}

/// The history sent with an `LLM_CHAT` / `LLM_STREAM` / `LLM_JSON` that names a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmHistory {
    pub thread: String,
    pub turns: Vec<LlmChatTurn>,
}

/// Messages kept per thread (oldest dropped first).
pub const LLM_HISTORY_MAX_TURNS: usize = 40;
/// Threads kept per save.
pub const LLM_HISTORY_MAX_THREADS: usize = 32;
/// Characters kept per message.
pub const LLM_HISTORY_MAX_CHARS: usize = 4000;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct LlmMemoryStore {
    entries: Vec<LlmMemoryEntry>,
    #[serde(default)]
    turn: u64,
    /// Conversation threads (`LLM_HISTORY_*`, `thread` argument of the request instructions).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    history: BTreeMap<String, Vec<LlmChatTurn>>,
}

impl LlmMemoryStore {
    pub fn entries(&self) -> &[LlmMemoryEntry] {
        &self.entries
    }

    /// Appends a message to `thread`. Fails for an empty thread name, a role other than
    /// `user` / `assistant`, or a new thread beyond [`LLM_HISTORY_MAX_THREADS`].
    pub fn history_add(&mut self, thread: &str, role: &str, text: &str) -> bool {
        let role = role.trim().to_ascii_lowercase();
        if thread.is_empty() || !matches!(role.as_str(), "user" | "assistant") {
            return false;
        }
        if !self.history.contains_key(thread) && self.history.len() >= LLM_HISTORY_MAX_THREADS {
            return false;
        }
        let turns = self.history.entry(thread.to_owned()).or_default();
        turns.push(LlmChatTurn { role, text: text.chars().take(LLM_HISTORY_MAX_CHARS).collect() });
        if turns.len() > LLM_HISTORY_MAX_TURNS {
            turns.drain(..turns.len() - LLM_HISTORY_MAX_TURNS);
        }
        true
    }

    /// Clears one thread, or every thread for `None` / an empty name.
    pub fn history_clear(&mut self, thread: Option<&str>) {
        match thread.filter(|name| !name.is_empty()) {
            Some(name) => { self.history.remove(name); }
            None => self.history.clear(),
        }
    }

    pub fn history(&self, thread: &str) -> &[LlmChatTurn] {
        self.history.get(thread).map_or(&[], Vec::as_slice)
    }

    pub fn history_counts(&self) -> BTreeMap<String, i64> {
        self.history.iter().map(|(name, turns)| (name.clone(), turns.len() as i64)).collect()
    }

    /// Removes up to `count` trailing turns from `thread`, dropping empty threads.
    pub fn history_pop(&mut self, thread: &str, count: usize) -> usize {
        if thread.is_empty() || count == 0 {
            return 0;
        }
        let Some(turns) = self.history.get_mut(thread) else {
            return 0;
        };
        let remove = count.min(turns.len());
        turns.truncate(turns.len() - remove);
        if turns.is_empty() {
            self.history.remove(thread);
        }
        remove
    }

    pub fn count(&self, scope: &str) -> i64 {
        self.entries.iter().filter(|entry| entry.key.starts_with(scope)).count() as i64
    }

    /// Removes the exact memory entry named `key`; returns whether an entry was removed.
    pub fn delete(&mut self, key: &str) -> bool {
        if key.is_empty() {
            return false;
        }
        let before = self.entries.len();
        self.entries.retain(|entry| entry.key != key);
        self.entries.len() < before
    }

    /// Clears entries whose key starts with `scope`, or every entry when `scope` is `None`/empty.
    /// Returns how many entries were removed.
    pub fn clear(&mut self, scope: Option<&str>) -> usize {
        let before = self.entries.len();
        match scope.filter(|s| !s.is_empty()) {
            Some(prefix) => self.entries.retain(|entry| !entry.key.starts_with(prefix)),
            None => self.entries.clear(),
        }
        before - self.entries.len()
    }

    pub fn memory_keys(&self) -> Vec<String> {
        self.entries.iter().map(|entry| entry.key.clone()).collect()
    }

    pub(crate) fn remember(&mut self, key: String, text: String, importance: i64) -> bool {
        self.add(LlmMemoryEntry { key, text, importance, created_turn: self.turn.saturating_add(1) })
    }

    pub fn add(&mut self, entry: LlmMemoryEntry) -> bool {
        if entry.key.is_empty() {
            return false;
        }
        self.turn = self.turn.max(entry.created_turn);
        if let Some(existing) = self.entries.iter_mut().find(|old| old.key == entry.key) {
            *existing = entry;
        } else {
            self.entries.push(entry);
            if self.entries.len() > 200
                && let Some((index, _)) = self.entries.iter().enumerate()
                    .min_by_key(|(_, item)| (item.importance, item.created_turn))
            {
                self.entries.remove(index);
            }
        }
        true
    }

    pub fn sidecar_path(sav_path: &Path) -> PathBuf {
        let mut path = sav_path.as_os_str().to_owned();
        path.push(".llm_mem.json");
        path.into()
    }

    /// Loads the sidecar of `sav_path`; a missing file reads as empty. Unreadable or malformed
    /// files are reported instead of being treated as empty.
    pub fn try_load_for_sav(sav_path: &Path) -> Result<Self, LlmMemoryLoadError> {
        let path = Self::sidecar_path(sav_path);
        let file = match fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(LlmMemoryLoadError::Read(error.to_string())),
        };
        let loaded = serde_json::from_reader::<_, Self>(io::BufReader::new(file.take(1 << 20)))
            .map_err(|error| if error.is_io() {
                LlmMemoryLoadError::Read(error.to_string())
            } else {
                LlmMemoryLoadError::Parse(error.to_string())
            })?;
        let mut store = Self { turn: loaded.turn, ..Self::default() };
        for entry in loaded.entries {
            store.add(entry);
        }
        for (thread, turns) in loaded.history {
            for turn in turns {
                store.history_add(&thread, &turn.role, &turn.text);
            }
        }
        Ok(store)
    }

    /// Like [`Self::try_load_for_sav`], reading failures as an empty store.
    pub fn load_for_sav(sav_path: &Path) -> Self {
        Self::try_load_for_sav(sav_path).unwrap_or_default()
    }

    pub fn save_for_sav(&self, sav_path: &Path, llm_enabled: bool) -> Result<(), EmueraError> {
        if !llm_enabled {
            return Ok(());
        }
        if self.entries.is_empty() && self.history.is_empty() {
            return Self::remove_for_sav(sav_path);
        }

        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let path = Self::sidecar_path(sav_path);
        let (tmp, mut file) = loop {
            let mut temp_name = path.as_os_str().to_owned();
            let nonce = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            temp_name.push(format!(".{}.{}.tmp", std::process::id(), nonce));
            let tmp = PathBuf::from(temp_name);
            match OpenOptions::new().write(true).create_new(true).open(&tmp) {
                Ok(file) => break (tmp, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        };
        let written = (|| -> io::Result<()> {
            serde_json::to_writer(&mut file, self)?;
            file.flush()?;
            file.sync_all()
        })();
        drop(file);
        let replaced = written.and_then(|()| fs::rename(&tmp, path));
        if replaced.is_err() {
            let _ = fs::remove_file(tmp);
        }
        Ok(replaced?)
    }

    pub fn remove_for_sav(sav_path: &Path) -> Result<(), EmueraError> {
        match fs::remove_file(Self::sidecar_path(sav_path)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

/// Why a `<sav>.llm_mem.json` sidecar could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmMemoryLoadError {
    Read(String),
    Parse(String),
}

/// A non-fatal LLM sidecar problem the host must show (the game keeps running).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmRuntimeWarning {
    /// Stable localization key: `llm.memory.load_failed` / `llm.memory.parse_failed` / `llm.memory.save_failed`.
    pub code: &'static str,
    /// The sidecar file concerned.
    pub path: PathBuf,
    pub detail: String,
    /// Japanese fallback text.
    pub message: String,
}

/// Warnings kept until the host takes them (older ones are dropped beyond this).
const MAX_RUNTIME_WARNINGS: usize = 32;

pub fn build_chara_brief(game: &RuntimeGame, chara_idx: i64) -> String {
    emuera_script::format_chara_brief(&game.constant, &game.var_data, chara_idx)
}

pub fn build_chara_profile(game: &RuntimeGame, chara_idx: i64, max_chars: usize) -> String {
    emuera_script::format_chara_profile(&game.constant, &game.var_data, chara_idx, max_chars)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum AsyncLlmStatus {
    Ok = 0,
    OfflineOrError = 1,
    Timeout = 2,
    Cancelled = 3,
    SchemaError = 4,
    RemoteBlocked = 5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsyncLlmKind {
    Chat { prompt: String, system: String, max_tokens: Option<i64>, profile: String },
    Stream { prompt: String, system: String, max_tokens: Option<i64>, profile: String },
    Json { prompt: String, schema_dsl: String, schema: CompactJsonSchema, system: String, max_tokens: Option<i64>, profile: String },
    MemorySearch { query: String, top_k: usize, scope: String, entries: Vec<LlmMemoryEntry> },
    ImageGen { prompt: String, gid: i32, sprite_name: String, negative: String, width: Option<u32>, height: Option<u32>, seed: Option<i64> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncLlmRequest {
    pub request_id: u64,
    pub kind: AsyncLlmKind,
    /// Conversation thread of a chat/stream/JSON request (None without the `thread` argument).
    pub history: Option<LlmHistory>,
}

impl AsyncLlmKind {
    /// The user prompt of a chat/stream/JSON request.
    pub fn prompt(&self) -> Option<&str> {
        match self {
            Self::Chat { prompt, .. } | Self::Stream { prompt, .. } | Self::Json { prompt, .. } => Some(prompt),
            Self::MemorySearch { .. } | Self::ImageGen { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncLlmResponse {
    pub request_id: u64,
    pub status: AsyncLlmStatus,
    pub text: String,
    pub json_fields: BTreeMap<String, LlmJsonValue>,
    pub search_hits: Vec<String>,
    pub image_bytes: Option<Vec<u8>>,
    pub error: Option<String>,
    pub stream_printed: bool,
}

impl AsyncLlmResponse {
    pub fn ok(request_id: u64, text: impl Into<String>) -> Self {
        Self {
            request_id,
            status: AsyncLlmStatus::Ok,
            text: text.into(),
            json_fields: BTreeMap::new(),
            search_hits: Vec::new(),
            image_bytes: None,
            error: None,
            stream_printed: false,
        }
    }

    pub fn err(request_id: u64, status: AsyncLlmStatus, error: impl Into<String>) -> Self {
        Self { status, error: Some(error.into()), ..Self::ok(request_id, "") }
    }

    pub fn offline(request_id: u64, error: impl Into<String>) -> Self {
        Self::err(request_id, AsyncLlmStatus::OfflineOrError, error)
    }
}

#[derive(Default)]
pub(crate) struct LlmRuntimeState {
    pub ready: bool,
    pub comfyui_ready: bool,
    pub pending: Option<AsyncLlmRequest>,
    pub last_error: String,
    pub last_json: BTreeMap<String, LlmJsonValue>,
    pub memory: LlmMemoryStore,
    pub stream_printed: bool,
    /// Sidecar I/O problems not yet taken by the host (see [`Self::take_warnings`]).
    pub warnings: Vec<LlmRuntimeWarning>,
}

impl LlmRuntimeState {
    pub fn clear_transient(&mut self) {
        self.pending = None;
        self.last_json.clear();
        self.last_error.clear();
        self.stream_printed = false;
    }

    pub(crate) fn save_memory(&mut self, path: &Path) {
        if let Err(error) = self.memory.save_for_sav(path, true) {
            self.last_error = error.to_string();
            let sidecar = LlmMemoryStore::sidecar_path(path);
            let message = format!("LLM メモリ ({}) を保存できませんでした: {error}", sidecar.display());
            self.push_warning(LlmRuntimeWarning { code: "llm.memory.save_failed", path: sidecar, detail: error.to_string(), message });
        }
    }

    pub fn load_memory(&mut self, path: &Path, enabled: bool) {
        self.clear_transient();
        if !enabled {
            self.memory = LlmMemoryStore::default();
            return;
        }
        self.memory = match LlmMemoryStore::try_load_for_sav(path) {
            Ok(store) => store,
            Err(error) => {
                let sidecar = LlmMemoryStore::sidecar_path(path);
                let (code, detail, message) = match error {
                    LlmMemoryLoadError::Read(detail) => ("llm.memory.load_failed", detail.clone(),
                        format!("LLM メモリ ({}) を読み込めませんでした: {detail}", sidecar.display())),
                    LlmMemoryLoadError::Parse(detail) => ("llm.memory.parse_failed", detail.clone(),
                        format!("LLM メモリ ({}) が壊れているため空の状態で開始しました（次回セーブで上書きされます）: {detail}", sidecar.display())),
                };
                self.last_error.clone_from(&message);
                self.push_warning(LlmRuntimeWarning { code, path: sidecar, detail, message });
                LlmMemoryStore::default()
            }
        };
    }

    fn push_warning(&mut self, warning: LlmRuntimeWarning) {
        if self.warnings.len() >= MAX_RUNTIME_WARNINGS {
            self.warnings.remove(0);
        }
        self.warnings.push(warning);
    }

    /// Drains the sidecar warnings raised since the previous call.
    pub fn take_warnings(&mut self) -> Vec<LlmRuntimeWarning> {
        std::mem::take(&mut self.warnings)
    }
}

#[cfg(test)]
mod warning_tests {
    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "emuera-llm-warn-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    #[test]
    fn corrupt_sidecar_is_reported_instead_of_silently_emptied() {
        let dir = temp_dir("parse");
        let sav = dir.0.join("save00.sav");
        fs::write(LlmMemoryStore::sidecar_path(&sav), "{ not json").unwrap();
        assert!(matches!(LlmMemoryStore::try_load_for_sav(&sav), Err(LlmMemoryLoadError::Parse(_))));
        let mut state = LlmRuntimeState::default();
        state.load_memory(&sav, true);
        assert!(state.memory.entries().is_empty());
        let warnings = state.take_warnings();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "llm.memory.parse_failed");
        assert_eq!(warnings[0].path, LlmMemoryStore::sidecar_path(&sav));
        assert!(warnings[0].message.contains("壊れて"));
        assert!(!state.last_error.is_empty());
        assert!(state.take_warnings().is_empty(), "warnings are drained once");
    }

    #[test]
    fn missing_sidecar_is_not_a_warning_and_disabled_llm_skips_loading() {
        let dir = temp_dir("missing");
        let sav = dir.0.join("save01.sav");
        let mut state = LlmRuntimeState::default();
        state.load_memory(&sav, true);
        assert!(state.take_warnings().is_empty());
        fs::write(LlmMemoryStore::sidecar_path(&sav), "garbage").unwrap();
        state.load_memory(&sav, false);
        assert!(state.take_warnings().is_empty());
    }

    #[test]
    fn save_failure_is_reported_and_warnings_are_bounded() {
        let dir = temp_dir("save");
        // The sidecar path is a directory, so the atomic rename fails.
        let sav = dir.0.join("save02.sav");
        fs::create_dir_all(LlmMemoryStore::sidecar_path(&sav).join("blocker")).unwrap();
        let mut state = LlmRuntimeState::default();
        state.memory.remember("k".into(), "v".into(), 1);
        for _ in 0..(MAX_RUNTIME_WARNINGS + 3) {
            state.save_memory(&sav);
        }
        let warnings = state.take_warnings();
        assert_eq!(warnings.len(), MAX_RUNTIME_WARNINGS);
        assert!(warnings.iter().all(|w| w.code == "llm.memory.save_failed"));
    }
}
