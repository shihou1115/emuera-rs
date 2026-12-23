use serde_json::json;

use crate::session::*;
use super::*;

#[test]
fn screen_translation_numbers_single_lines_with_a_unicode_budget() {
    let first = "朝".repeat(1199);
    assert_eq!(number_screen_lines(&[first.clone(), "🌟".into()]).unwrap(), format!("1|{first}\n2|🌟"));
    assert!(number_screen_lines(&[first, "天気".into()]).is_err());
    assert!(number_screen_lines(&vec!["a".into(); 40]).unwrap().ends_with("\n40|a"));
    assert!(number_screen_lines(&vec!["a".into(); 41]).is_err());
    assert!(number_screen_lines(&[]).is_err());
    for invalid in [" ", "a\nb", "a\rb", "a\u{2028}b", "a\u{2029}b"] {
        assert!(number_screen_lines(&[invalid.into()]).is_err());
    }
}

#[test]
fn screen_translation_puts_the_player_name_of_each_line_back() {
    let lines = ["アリスは笑った".to_owned(), "店".into(), "アリス・リデルだ".into()];
    let names = ["アリス".to_owned(), "アリス・リデル".into()];
    assert_eq!(
        restore_player_names("1|<player> smiled\n2|<player>?\n3|I am <player>", &lines, &names),
        "1|アリス smiled\n2|<player>?\n3|I am アリス・リデル",
    );
}

#[test]
fn live_subtitles_send_the_newest_lines_first() {
    let many: Vec<String> = (0..60).map(|i| format!("行{i}")).collect();
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(newest_lines(&refs), many[20..]);
    let long = "長".repeat(1300);
    assert_eq!(newest_lines(&["前", &long]), [long.as_str()]);
    assert_eq!(newest_lines(&[&long, "後"]), ["後"]);
}

#[test]
fn screen_translation_drops_only_the_incomplete_row_when_truncated() {
    for (raw, expected) in [("1|途", ""), ("1|朝\n2|途", "1|朝\n"), ("1|朝\n", "1|朝\n")] {
        let mut text = raw.to_owned();
        keep_complete_screen_lines(&mut text);
        assert_eq!(text, expected);
    }
}

#[test]
fn session_panics_write_redacted_logs_and_keep_the_worker_alive() {
    let dir = std::env::temp_dir().join(format!("emuera-session-logs-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let args = StartupArgs { save_dir: Some("private-save-location".into()), ..Default::default() };
    let host = SessionHost::new_with_ai_and_data_dir(args, false, false, Some(dir.clone()));
    for index in 0..21 {
        let error = host.call::<()>(move |_| panic!("job-{index} private-save-location")).unwrap_err();
        assert!(error.contains("panic"));
    }
    host.call(|_| Ok(())).unwrap();
    let logs = dir.join("logs");
    assert_eq!(std::fs::read_dir(&logs).unwrap().count(), 20);
    let latest = crate::diag_report::latest_crash_log_excerpt(&dir, 4000).unwrap();
    assert!(latest.contains("context: session_job"));
    assert!(latest.contains("job-20"));
    assert!(!latest.contains("private-save-location"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn url_credentials_become_secrets_but_short_usernames_do_not() {
    let mut secrets = Vec::new();
    push_url_credentials(&mut secrets, "https://user:hunter2pw@api.example.com/v1");
    assert_eq!(secrets, vec!["hunter2pw".to_owned()], "short username skipped, password kept");
    let mut secrets = Vec::new();
    push_url_credentials(&mut secrets, " https://ghp_tokenlikeusername@example.com ");
    assert_eq!(secrets, vec!["ghp_tokenlikeusername".to_owned()]);
    let mut secrets = Vec::new();
    push_url_credentials(&mut secrets, "http://localhost:1234/v1");
    push_url_credentials(&mut secrets, "not a url");
    assert!(secrets.is_empty());
}

#[test]
fn collect_llm_config_secrets_includes_saved_presets_and_nested_profiles() {
    let mut preset = emuera_llm::LlmSavedPreset::from_config("cloud", &emuera_llm::LlmConfig::default());
    preset.base_url = "https://user:preseturlpw@preset.example/v1".into();
    preset.api_key = "sk-saved-preset-root".into();
    preset.profiles.insert("translate".into(), emuera_llm::LlmProfileOverride {
        base_url: Some("https://user:nestedurlpw@nested.example/v1".into()),
        api_key: Some("sk-saved-preset-profile".into()),
        ..Default::default()
    });
    let cfg = emuera_llm::LlmConfig {
        saved_presets: vec![preset],
        ..Default::default()
    };
    let secrets = collect_llm_config_secrets(&cfg);
    for expected in [
        "sk-saved-preset-root",
        "preseturlpw",
        "sk-saved-preset-profile",
        "nestedurlpw",
    ] {
        assert!(secrets.iter().any(|s| s == expected), "missing {expected} in {secrets:?}");
    }
}

#[test]
fn editor_filter_is_windows_only() {
    assert_eq!(editor_executable_filter("windows"), Some(("Executable", &["exe", "cmd", "bat"][..])));
    assert_eq!(editor_executable_filter("linux"), None);
    assert_eq!(editor_executable_filter("macos"), None);
}

#[test]
fn watch_exprs_accept_expected_shapes_and_truncate() {
    let mut data = json!({"suggested_watches": ["A", "B", "C", "D", "E", "F", "G", "H", "I"]});
    assert_eq!(ai_watch_exprs(&mut data, "suggested_watches", false).map(|v| v.len()), Some(8));
    assert_eq!(data["suggested_watches"].as_array().map(Vec::len), Some(8));
    let mut data = json!({"suggestions": [{"expr": "MONEY", "reason": "x"}]});
    assert_eq!(ai_watch_exprs(&mut data, "suggestions", true), Some(vec!["MONEY".to_owned()]));
}

#[test]
fn watch_exprs_reject_malformed_shapes_without_panicking() {
    for mut data in [json!(null), json!([]), json!("x"), json!({"suggestions": {}}),
        json!({"suggestions": [{"expr": 1}]}), json!({"suggestions": ["MONEY"]})] {
        assert_eq!(ai_watch_exprs(&mut data, "suggestions", true), None, "{data}");
    }
    let mut data = json!({"suggested_watches": ["A", 3]});
    assert_eq!(ai_watch_exprs(&mut data, "suggested_watches", false), None);
}

#[test]
fn choice_matches_drop_hallucinations_and_reject_bad_shapes() {
    let visible: std::collections::HashSet<&str> = ["1", "2"].into_iter().collect();
    let mut data = json!({"matches": [{"value": "1"}, {"value": "9"}, {"value": "1"}, {"value": 2}, {"value": "2"}]});
    assert!(retain_visible_choice_matches(&mut data, &visible));
    assert_eq!(data["matches"], json!([{"value": "1"}, {"value": "2"}]));
    assert_eq!(data["dropped_hallucinations"], json!(3));
    for mut bad in [json!(null), json!([1]), json!({"matches": "1"}), json!({})] {
        assert!(!retain_visible_choice_matches(&mut bad, &visible), "{bad}");
    }
}

#[test]
fn key_macro_draft_is_cleaned_and_bad_shapes_rejected() {
    let mut data = json!({"sequence": " 1
2	 ", "cautions": []});
    assert!(sanitize_key_macro_draft(&mut data));
    assert_eq!(data["sequence"], json!("1 2"));
    assert_eq!(data["cautions"].as_array().map(Vec::len), Some(1));
    let mut clean = json!({"sequence": "123", "cautions": "n/a"});
    assert!(sanitize_key_macro_draft(&mut clean), "cautions only needed when something was stripped");
    for mut bad in [json!(null), json!([]), json!({"sequence": 5}), json!({"sequence": " x", "cautions": {}})] {
        assert!(!sanitize_key_macro_draft(&mut bad), "{bad}");
    }
}
