mod aux_configs;
mod codes;
mod io;
mod main_config;

pub use aux_configs::{DebugConfig, ReplaceConfig, SettingJson};
pub use codes::{
    ConfigCode, DisplayWarningFlag, ErbConfigValue, ReduceArgumentOnLoadFlag, RgbColor,
    TextDrawingMode, TextEditorType, UseLanguage,
};
pub use io::{ci_join, ci_path, resolve_game_dir};
pub(crate) use io::encode_config_str;

pub use main_config::Config;

#[cfg(test)]
mod tests;