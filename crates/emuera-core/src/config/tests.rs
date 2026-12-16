use super::*;
use crate::encoding::encode_era_str;
use crate::error::{DiagnosticSink, WarningLevel};
use std::path::Path;

#[test]
fn ci_path_resolves_existing_and_missing_paths_like_each_component() {
    let dir = make_temp_dir("ci_path");
    std::fs::create_dir_all(dir.join("Sub").join("Deep")).unwrap();
    std::fs::write(dir.join("Sub").join("Deep").join("File.TXT"), "x").unwrap();
    let by_component = |rel: &str| {
        let mut out = dir.clone();
        for c in Path::new(rel).components() {
            match c {
                std::path::Component::Normal(name) => out = ci_join(&out, name.to_str().unwrap()),
                std::path::Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    };
    for rel in ["Sub/Deep/File.TXT", "./Sub/./Deep/File.TXT", "Sub/Deep", "Sub/Missing/File.TXT", "Sub/Deep/none.txt", "sub/deep/file.txt", ""] {
        assert_eq!(ci_path(&dir, Path::new(rel)), by_component(rel), "{rel}");
    }
    assert_eq!(ci_path(&dir, Path::new("./Sub/Deep/File.TXT")), dir.join("Sub").join("Deep").join("File.TXT"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn emee_config_values_round_trip() {
    let dir = make_temp_dir("emee");
    let path = dir.join("emuera.config");
    let mut diag = DiagnosticSink::new(0, false);
    let replace = ReplaceConfig::default();
    let defaults = Config::default();
    let values = [
        ("forbidupdatecheck", 0),
        ("UseERD", 1),
        ("VarsizeDimConfig", 0),
        ("erdの識別子とローカル変数の重複を確認する", 0),
        ("ZipSaveData", 0),
    ];
    for (key, default) in values {
        assert_eq!(defaults.get_config_in_erb(&replace, key), Ok(ErbConfigValue::Int(default)));
    }
    assert_eq!(defaults.replace_continuation_br, " ");
    assert_eq!(defaults.valid_extension, "txt");

    for (raw, expected) in [(" \" \" ", " "), ("\"\"", ""), ("  a:b:  ", "  a:b:  ")] {
        let mut input = format!("ReplaceContinuationBR:{raw}\nvalidextension: TXT, , Csv\n");
        for (key, default) in values {
            input.push_str(&format!("{key}:{}\n", 1 - default));
        }
        input.push_str(concat!(
            "ERAMAKER互換性に関する警告を表示する:YES\n",
            "セーブデータをSAVフォルダ内に作成する:YES\n",
            "VER1739以前の非ボタン折り返しを再現する:YES\n",
            "TIMESの計算をERAMAKERにあわせる:YES\n",
            "RIKAICHAN未対応設定:INVALID\n",
            "EMUERAの表示言語:INVALID\n",
            "CONFIGファイルの内容を英語で保存する:INVALID\n",
        ));
        std::fs::write(&path, input).unwrap();
        let mut config = Config::default();
        config.load_file(&path, true, false, &mut diag).unwrap();
        assert!(config.fixed_items.contains(&ConfigCode::ReplaceContinuationBR));
        config.save_to_file(&path).unwrap();
        let mut reloaded = Config::default();
        reloaded.load_file(&path, false, false, &mut diag).unwrap();
        for cfg in [&config, &reloaded] {
            for (key, default) in values {
                assert_eq!(cfg.get_config_in_erb(&replace, key), Ok(ErbConfigValue::Int(1 - default)));
            }
            assert_eq!(cfg.get_config_in_erb(&replace, "ReplaceContinuationBR"), Ok(ErbConfigValue::Str(expected.to_string())));
            assert_eq!(cfg.get_config_in_erb(&replace, "ValidExtension"), Ok(ErbConfigValue::Str("TXT, , Csv".to_string())));
            assert_eq!(cfg.valid_extensions(), ["txt", "csv"]);
        }
    }
    for key in [
        "ERAMAKER互換性に関する警告を表示する",
        "セーブデータをSAVフォルダ内に作成する",
        "VER1739以前の非ボタン折り返しを再現する",
        "TIMESの計算をERAMAKERにあわせる",
    ] {
        assert!(ConfigCode::from_key(key).is_some(), "{key}");
    }
    assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn emee_reference_configuration_loads_without_warnings() {
    let dir = Path::new(r"E:\AI_temp\Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan");
    let mut diag = DiagnosticSink::new(0, false);
    let path = dir.join("emuera.config");
    if path.exists() {
        Config::default().load_file(&path, false, false, &mut diag).unwrap();
    }
    if dir.join("setting.json").exists() {
        SettingJson::load_from_dir(dir, &mut diag);
    }
    assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
}

#[test]
fn setting_json_handles_missing_bom_and_invalid_files() {
    let dir = make_temp_dir("setting_json");
    let mut diag = DiagnosticSink::new(0, false);
    assert_eq!(SettingJson::load_from_dir(&dir, &mut diag), SettingJson::default());
    let path = dir.join("SETTING.JSON");
    std::fs::write(&path, "\u{FEFF}{\"UseButtonFocusBackgroundColor\":true,\"UseNewRandom\":true}").unwrap();
    assert_eq!(SettingJson::load_from_dir(&dir, &mut diag), SettingJson {
        use_button_focus_background_color: true,
        use_new_random: true,
        use_scoped_variable_instruction: false,
        use_rename_in_chara_csv: false,
        emuera_net_vvii: false,
    });
    assert!(diag.warnings().is_empty());
    std::fs::write(&path, r#"{"UseNewRandom":true,"FontAntialias":1}"#).unwrap();
    assert!(SettingJson::load_from_dir(&dir, &mut diag).emuera_net_vvii);
    std::fs::write(&path, r#"{"UseRenameInCharaCSV":true}"#).unwrap();
    let rename_setting = SettingJson::load_from_dir(&dir, &mut diag);
    assert!(rename_setting.use_rename_in_chara_csv);
    assert!(rename_setting.emuera_net_vvii);
    std::fs::write(&path, "{]").unwrap();
    assert_eq!(SettingJson::load_from_dir(&dir, &mut diag), SettingJson::default());
    assert_eq!(diag.warnings().len(), 1);
    assert_eq!(diag.warnings()[0].level, WarningLevel::Warn);
    std::fs::remove_dir_all(dir).unwrap();
}
use std::time::{SystemTime, UNIX_EPOCH};

fn make_temp_dir(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("emuera_cfg_test_{name}_{nanos}"));
    std::fs::create_dir_all(dir.join("csv")).unwrap();
    dir
}

#[test]
fn non_japanese_config_saves_as_utf8_bom_and_round_trips_japanese_text() {
    let dir = make_temp_dir("korean_save");
    let path = dir.join("emuera.config");
    let mut diag = DiagnosticSink::new(0, false);
    for lang in [UseLanguage::Korean, UseLanguage::ChineseHans, UseLanguage::ChineseHant] {
        let mut config = Config {
            use_language: lang,
            ..Config::default()
        };
        // Half-width katakana is unmappable in EUC-KR / GBK / Big5 and used to become `?`.
        config.text_editor = "ﾒﾓ帳込み.exe".to_string();
        config.save_to_file(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "{lang:?}");
        assert!(!bytes.contains(&b'?'), "{lang:?}");
        let mut reloaded = Config {
            use_language: lang,
            ..Config::default()
        };
        reloaded.load_file(&path, false, false, &mut diag).unwrap();
        assert_eq!(reloaded.text_editor, config.text_editor, "{lang:?}");
        assert_eq!(reloaded.use_language, lang);
    }
    // Japanese keeps writing Shift_JIS without a BOM, as Emuera does.
    Config::default().save_to_file(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(std::str::from_utf8(&bytes).is_err());
    assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn config_precedence_and_fixed_reload() {
    let dir = make_temp_dir("precedence");
    let csv_dir = dir.join("csv");
    std::fs::write(
        csv_dir.join("_default.config"),
        encode_era_str(
            "ウィンドウ幅:900\r\nフォントサイズ:20\r\n一行の高さ:22\r\n",
            false,
            UseLanguage::Japanese,
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("emuera.config"),
        encode_era_str(
            "ウィンドウ幅:1024\r\n表示するセーブデータ数:30\r\n関連づけるテキストエディタ:C:\\tools\\editor.exe\r\nエディタに渡す行指定引数: -n\r\nCompatiDRAWLINE:YES\r\n",
            false,
            UseLanguage::Japanese,
        ),
    )
    .unwrap();
    std::fs::write(
        csv_dir.join("_fixed.config"),
        encode_era_str("ウィンドウ幅:800\r\n", false, UseLanguage::Japanese),
    )
    .unwrap();

    let mut diag = DiagnosticSink::new(1, false);
    let mut cfg = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
    assert!(!diag.has_warnings());
    assert_eq!(cfg.window_x, 800);
    assert_eq!(cfg.font_size, 20);
    assert_eq!(cfg.save_data_nos, 30);
    assert_eq!(cfg.text_editor, "C:\\tools\\editor.exe");
    assert_eq!(cfg.editor_argument, " -n");
    assert!(cfg.compati_linefeed_as_1739);
    assert!(cfg.fixed_items.contains(&ConfigCode::WindowX));

    // Private mod v2.1: update _fixed.config to remove WindowX lock and reload
    std::fs::write(csv_dir.join("_fixed.config"), b"").unwrap();
    cfg.reload_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
    assert_eq!(cfg.window_x, 1024);
    assert!(!cfg.fixed_items.contains(&ConfigCode::WindowX));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn analysis_mode_forces_max_log_10000_and_clamps() {
    let dir = make_temp_dir("analysis");
    let csv_dir = dir.join("csv");
    std::fs::write(
        dir.join("emuera.config"),
        encode_era_str(
            "履歴ログの行数:2000\r\nフォントサイズ:4\r\n一行の高さ:2\r\n表示するセーブデータ数:99\r\n",
            false,
            UseLanguage::Japanese,
        ),
    )
    .unwrap();

    let mut diag = DiagnosticSink::new(1, true);
    let cfg = Config::load_from_dir(&dir, &csv_dir, true, &mut diag).unwrap();
    assert_eq!(cfg.max_log, 10000);
    assert_eq!(cfg.font_size, 8);
    assert_eq!(cfg.line_height, 8);
    assert_eq!(cfg.save_data_nos, 80);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replace_and_get_config_in_erb() {
    let dir = make_temp_dir("replace");
    let rep_path = dir.join("csv").join("_Replace.csv");
    std::fs::write(
        &rep_path,
        encode_era_str(
            "お金の単位,円\r\n単位の位置,後\r\nEXPLVの初期値:0/10/50\r\n",
            false,
            UseLanguage::Japanese,
        ),
    )
    .unwrap();
    let mut diag = DiagnosticSink::new(1, false);
    let mut replace = ReplaceConfig::default();
    replace
        .load_from_file(&rep_path, UseLanguage::Japanese, &mut diag)
        .unwrap();
    assert_eq!(replace.money_label, "円");
    assert!(!replace.money_first);
    assert_eq!(replace.exp_lv_def, vec![0, 10, 50]);

    let cfg = Config::default();
    assert_eq!(
        cfg.get_config_in_erb(&replace, "文字色").unwrap(),
        ErbConfigValue::Int((192 * 256 + 192) * 256 + 192)
    );
    assert_eq!(
        cfg.get_config_in_erb(&replace, "お金の単位").unwrap(),
        ErbConfigValue::Str("円".to_string())
    );
    assert!(cfg.get_config_in_erb(&replace, "大文字小文字の違いを無視する").is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_config_without_emuera_config_applies_window_and_utf8_no_bom() {
    let dir = make_temp_dir("default_only");
    let csv_dir = dir.join("csv");
    let raw_utf8 = concat!(
        "ウィンドウ幅:940\r\n",
        "ウィンドウ高さ:620\r\n",
        "フォントサイズ:17\r\n",
        "一行の高さ:17\r\n",
        "起動時のウィンドウ位置を指定する:YES\r\n",
        "ウィンドウ位置X:100\r\n",
        "ウィンドウ位置Y:50\r\n",
        "ウィンドウの高さを可変にする:NO\r\n",
    );
    std::fs::write(csv_dir.join("_default.config"), raw_utf8.as_bytes()).unwrap();

    let mut diag = DiagnosticSink::new(1, false);
    let cfg = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
    assert!(!diag.has_warnings());
    assert_eq!(cfg.window_x, 940);
    assert_eq!(cfg.window_y, 620);
    for key in ["ウィンドウ高さ", "WindowY"] {
        assert_eq!(cfg.get_config_in_erb(&ReplaceConfig::default(), key), Ok(ErbConfigValue::Int(620)));
    }
    assert_eq!(cfg.font_size, 17);
    assert_eq!(cfg.line_height, 17);
    assert!(cfg.set_window_pos);
    assert_eq!(cfg.window_pos_x, 100);
    assert_eq!(cfg.window_pos_y, 50);
    assert!(!cfg.sizable_window);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_config_root_fallback_when_csv_missing() {
    let dir = make_temp_dir("default_fallback");
    let csv_dir = dir.join("csv");
    std::fs::write(dir.join("_default.config"), b"WindowX:910\r\nWindowY:510\r\n").unwrap();

    let mut diag = DiagnosticSink::new(1, false);
    let cfg = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
    assert_eq!(cfg.window_x, 910);
    assert_eq!(cfg.window_y, 510);

    std::fs::write(csv_dir.join("_default.config"), b"WindowX:960\r\n").unwrap();
    let cfg2 = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
    assert_eq!(cfg2.window_x, 960);
    assert_eq!(cfg2.window_y, 480);

    let _ = std::fs::remove_dir_all(&dir);
}
