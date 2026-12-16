use crate::error::{DiagnosticSink, EmueraError, ScriptPosition, WarningLevel};
use crate::stream::split_era_lines;
use serde::{Deserialize, Serialize};
use std::path::Path;
use super::codes::*;
use super::io::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugConfig {
    pub debug_show_window: bool,
    pub debug_window_top_most: bool,
    pub debug_window_width: i32,
    pub debug_window_height: i32,
    pub debug_set_window_pos: bool,
    pub debug_window_pos_x: i32,
    pub debug_window_pos_y: i32,
}

impl Default for DebugConfig {
    fn default() -> Self {
        Self {
            debug_show_window: true,
            debug_window_top_most: true,
            debug_window_width: 400,
            debug_window_height: 300,
            debug_set_window_pos: false,
            debug_window_pos_x: 0,
            debug_window_pos_y: 0,
        }
    }
}

impl DebugConfig {
    pub fn load_from_file(
        path: &Path,
        lang: UseLanguage,
        diag: &mut DiagnosticSink,
    ) -> Result<Self, EmueraError> {
        let mut cfg = Self::default();
        if !path.exists() {
            return Ok(cfg);
        }
        let bytes = std::fs::read(path)?;
        let text = decode_config_bytes(&bytes, lang, false);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("debug.config")
            .to_string();

        for (idx, line) in split_era_lines(&text).into_iter().enumerate() {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let pos = ScriptPosition::new(filename.clone(), (idx + 1) as i32);
            let tokens: Vec<&str> = line.split(':').collect();
            if tokens.len() < 2 {
                continue;
            }
            let Some(code) = ConfigCode::from_key(tokens[0].trim()) else {
                continue;
            };
            if let Err(err) = cfg.apply_value(code, tokens[1]) {
                diag.warn(err.to_string(), Some(pos), WarningLevel::Warn);
            }
        }
        Ok(cfg)
    }

    fn apply_value(&mut self, code: ConfigCode, raw: &str) -> Result<(), EmueraError> {
        let s = raw.trim();
        if s.is_empty() {
            return Ok(());
        }
        match code {
            ConfigCode::DebugShowWindow => self.debug_show_window = parse_bool(s)?,
            ConfigCode::DebugWindowTopMost => self.debug_window_top_most = parse_bool(s)?,
            ConfigCode::DebugWindowWidth => self.debug_window_width = parse_i32(s)?,
            ConfigCode::DebugWindowHeight => self.debug_window_height = parse_i32(s)?,
            ConfigCode::DebugSetWindowPos => self.debug_set_window_pos = parse_bool(s)?,
            ConfigCode::DebugWindowPosX => self.debug_window_pos_x = parse_i32(s)?,
            ConfigCode::DebugWindowPosY => self.debug_window_pos_y = parse_i32(s)?,
            _ => {}
        }
        Ok(())
    }

    pub fn save_to_file(&self, path: &Path, lang: UseLanguage) -> Result<(), EmueraError> {
        let mut out = String::new();
        for &code in DEBUG_CONFIG_ORDER {
            let val = match code {
                ConfigCode::DebugShowWindow => bool_to_str(self.debug_show_window).to_string(),
                ConfigCode::DebugWindowTopMost => {
                    bool_to_str(self.debug_window_top_most).to_string()
                }
                ConfigCode::DebugWindowWidth => self.debug_window_width.to_string(),
                ConfigCode::DebugWindowHeight => self.debug_window_height.to_string(),
                ConfigCode::DebugSetWindowPos => bool_to_str(self.debug_set_window_pos).to_string(),
                ConfigCode::DebugWindowPosX => self.debug_window_pos_x.to_string(),
                ConfigCode::DebugWindowPosY => self.debug_window_pos_y.to_string(),
                _ => continue,
            };
            out.push_str(code.japanese_text());
            out.push(':');
            out.push_str(&val);
            out.push_str("\r\n");
        }
        std::fs::write(path, encode_config_str(&out, lang))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceConfig {
    pub money_label: String,
    pub money_first: bool,
    pub load_label: String,
    pub max_shop_item: i32,
    pub draw_line_string: String,
    pub bar_char1: char,
    pub bar_char2: char,
    pub title_menu_string0: String,
    pub title_menu_string1: String,
    pub com_able_default: i32,
    pub stain_default: Vec<i64>,
    pub timeup_label: String,
    pub exp_lv_def: Vec<i64>,
    pub palam_lv_def: Vec<i64>,
    pub pband_def: i64,
    pub relation_def: i64,
}

impl Default for ReplaceConfig {
    fn default() -> Self {
        Self {
            money_label: "$".to_string(),
            money_first: true,
            load_label: "Now Loading...".to_string(),
            max_shop_item: 100,
            draw_line_string: "-".to_string(),
            bar_char1: '*',
            bar_char2: '.',
            title_menu_string0: "最初からはじめる".to_string(),
            title_menu_string1: "ロードしてはじめる".to_string(),
            com_able_default: 1,
            stain_default: vec![0, 0, 2, 1, 8],
            timeup_label: "時間切れ".to_string(),
            exp_lv_def: vec![0, 1, 4, 20, 50, 200],
            palam_lv_def: vec![
                0, 100, 500, 3000, 10000, 30000, 60000, 100000, 150000, 250000,
            ],
            pband_def: 4,
            relation_def: 0,
        }
    }
}

impl ReplaceConfig {
    pub fn load_from_file(
        &mut self,
        path: &Path,
        lang: UseLanguage,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !path.exists() {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let text = decode_config_bytes(&bytes, lang, true);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("_Replace.csv")
            .to_string();

        for (idx, line) in split_era_lines(&text).into_iter().enumerate() {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let pos = ScriptPosition::new(filename.clone(), (idx + 1) as i32);
            let Some(sep_pos) = line.find([',', ':']) else {
                continue;
            };
            let item_name = line[..sep_pos].trim();
            let raw_val = &line[sep_pos + 1..];
            if raw_val.trim().is_empty() {
                continue;
            }
            let Some(code) = ConfigCode::from_key(item_name) else {
                continue;
            };
            if let Err(err) = self.apply_value(code, raw_val) {
                diag.warn(err.to_string(), Some(pos), WarningLevel::Warn);
            }
        }
        if self.draw_line_string.is_empty() {
            self.draw_line_string = "-".to_string();
        }
        Ok(())
    }

    fn apply_value(&mut self, code: ConfigCode, raw: &str) -> Result<(), EmueraError> {
        let s = raw.trim();
        if s.is_empty() {
            return Ok(());
        }
        match code {
            ConfigCode::MoneyLabel => self.money_label = s.to_string(),
            ConfigCode::MoneyFirst => self.money_first = parse_bool(s)?,
            ConfigCode::LoadLabel => self.load_label = s.to_string(),
            ConfigCode::MaxShopItem => self.max_shop_item = parse_i32(s)?,
            ConfigCode::DrawLineString => {
                self.draw_line_string = if s.is_empty() {
                    "-".to_string()
                } else {
                    s.to_string()
                };
            }
            ConfigCode::BarChar1 => self.bar_char1 = parse_single_char(s)?,
            ConfigCode::BarChar2 => self.bar_char2 = parse_single_char(s)?,
            ConfigCode::TitleMenuString0 => self.title_menu_string0 = s.to_string(),
            ConfigCode::TitleMenuString1 => self.title_menu_string1 = s.to_string(),
            ConfigCode::ComAbleDefault => self.com_able_default = parse_i32(s)?,
            ConfigCode::StainDefault => self.stain_default = parse_i64_slash_list(s)?,
            ConfigCode::TimeupLabel => self.timeup_label = s.to_string(),
            ConfigCode::ExpLvDef => self.exp_lv_def = parse_i64_slash_list(s)?,
            ConfigCode::PalamLvDef => self.palam_lv_def = parse_i64_slash_list(s)?,
            ConfigCode::PbandDef => self.pband_def = parse_i64(s)?,
            ConfigCode::RelationDef => self.relation_def = parse_i64(s)?,
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct SettingJson {
    pub use_button_focus_background_color: bool,
    pub use_new_random: bool,
    pub use_scoped_variable_instruction: bool,
    #[serde(rename = "UseRenameInCharaCSV")]
    pub use_rename_in_chara_csv: bool,
    /// VVII 版 Emuera.NET 独自のキー (EE の setting.json には無いもの) が書かれているか。
    #[serde(skip)]
    pub emuera_net_vvii: bool,
}

/// VVII 版 Emuera.NET だけが setting.json に書き出すキー。
pub(super) const VVII_ONLY_SETTING_KEYS: &[&str] = &[
    "ImageSamplingOption",
    "CheckUTF8withBOM",
    "FontAntialias",
    "UseRenameInCharaCSV",
    "起動時に読み込まないERBフォルダ",
];

impl SettingJson {
    pub fn load_from_dir(exe_dir: &Path, diag: &mut DiagnosticSink) -> Self {
        let Some(path) = find_ci_file(exe_dir, "setting.json") else {
            return Self::default();
        };
        let result = std::fs::read_to_string(&path)
            .map_err(EmueraError::from)
            .and_then(|text| {
                let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
                let value: serde_json::Value =
                    serde_json::from_str(text).map_err(|err| EmueraError::code(err.to_string()))?;
                let vvii = value
                    .as_object()
                    .is_some_and(|obj| VVII_ONLY_SETTING_KEYS.iter().any(|key| obj.contains_key(*key)));
                let mut settings: Self =
                    serde_json::from_value(value).map_err(|err| EmueraError::code(err.to_string()))?;
                settings.emuera_net_vvii = vvii;
                Ok(settings)
            });
        match result {
            Ok(settings) => settings,
            Err(err) => {
                diag.warn(format!("{}: {err}", path.display()), None, WarningLevel::Warn);
                Self::default()
            }
        }
    }
}
