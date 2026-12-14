pub mod sound;
pub mod color;
pub mod config;
pub mod encoding;
pub mod error;
pub mod html_text;
pub mod key_macro;
pub mod lang;
pub mod lexer;
pub mod parallel;
pub mod rename;
pub mod rng;
pub mod stream;
mod text;

pub use color::lookup_named_color;
pub use config::{
    Config, ConfigCode, DebugConfig, DisplayWarningFlag, ErbConfigValue, ReduceArgumentOnLoadFlag,
    ReplaceConfig, RgbColor, SettingJson, TextDrawingMode, TextEditorType, UseLanguage,
    ci_join, ci_path, resolve_game_dir,
};
pub use encoding::{decode_era_bytes, encode_era_str, read_era_file};
pub use error::{DiagnosticSink, EmueraError, PositionRef, ScriptPosition, Warning, WarningLevel};
pub use key_macro::KeyMacroStore;
pub use lang::{
    char_byte_len_lang, strlen_lang, substring_lang, to_full_width, to_half_width,
    utf_index_from_lang,
};
pub use lexer::{
    DefineMacro, FormStrEndWith, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer,
    MacroProvider, OperatorCode, StrEndWith, StrFormWord, SubWord, Word, WordCollection,
    WordEntry,
};
pub use parallel::{reclaim_memory, set_memory_reclaim_hook};
pub use rename::RenameMap;
pub use rng::Sfmt19937;
pub use stream::{
    EraStreamReader, StringStream, compare_erb_paths_hash_priority, discover_files,
    discover_files_prioritized, erb_path_sort_key, split_era_lines,
};

pub use sound::SoundCommand;
pub use text::{dotnet_double_to_string, same_name};
