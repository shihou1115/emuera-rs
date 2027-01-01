use std::{fs, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

use emuera_console::{FrontendEvent, SoundCommand};
use emuera_core::Warning;

use super::*;

#[cfg(test)]
mod reboot_sound_tests {
    use super::*;

    #[test]
    fn reboot_stops_bgm_and_se_first() {
        let events = reboot_stop_sound_events();
        assert!(matches!(events.as_slice(), [FrontendEvent::Sound(SoundCommand::StopSound), FrontendEvent::Sound(SoundCommand::StopBgm)]));
    }
}

#[cfg(test)]
mod scene_text_tests {
    use super::*;
    use emuera_console::{ConsoleConfig, DisplayButton, DisplayLine, DisplayPart, StringStyle, StyledStringPart};
    use emuera_runtime::InputResponse;

    fn parts(text: &str) -> Vec<DisplayPart> {
        let cfg = ConsoleConfig::default();
        vec![DisplayPart::Text(StyledStringPart::new(text, StringStyle::from_config(&cfg), &cfg))]
    }

    #[test]
    fn light_turn_uses_selected_command_and_only_the_story_after_it() {
        let mut lines = vec![
            DisplayLine::new(vec![DisplayButton::new(parts("店の扉を開けた。"))], true, false),
            DisplayLine::new(vec![
                DisplayButton::new_int(parts("[300] 会話"), 300, 2),
                DisplayButton::new_int(parts(" お茶を淹れる[301] "), 301, 2),
            ], true, false),
        ];
        let turn = LightTurn::capture(&lines, 2, &InputResponse::Int(301), false).unwrap();
        assert_eq!(turn.action, "お茶を淹れる");
        assert!(turn.tail(&lines).is_empty());
        assert!(LightTurn::capture(&lines, 3, &InputResponse::Int(301), false).unwrap().action.is_empty());
        assert!(LightTurn::capture(&lines, 2, &InputResponse::AnyKey, false).is_none());
        lines.push(DisplayLine::new(vec![
            DisplayButton::new(parts("彼女は微笑んだ。")), DisplayButton::new_int(parts("泳ぐ"), 9, 3),
        ], true, false));
        assert_eq!(turn.tail(&lines), "彼女は微笑んだ。");
        assert!(scene_text_from(&scene_lines(&lines, false)).contains("泳ぐ")); // Existing LLM context is unchanged.
    }

    #[test]
    fn light_turn_does_not_use_free_text_and_bounds_redrawn_scenes() {
        let menu = [DisplayLine::new(vec![DisplayButton::new_str(parts("散歩する"), "walk", 1)], true, false)];
        let turn = LightTurn::capture(&menu, 1, &InputResponse::Str("walk".into()), false).unwrap();
        assert_eq!(turn.action, "散歩する");
        assert!(LightTurn::capture(&menu, 1, &InputResponse::Str("秘密".into()), false).unwrap().action.is_empty());
        let redraw: Vec<_> = (0..10).map(|i|
            DisplayLine::new(vec![DisplayButton::new(parts(&format!("道を歩いた。{i}")))], true, false)
        ).collect();
        let story = turn.tail(&redraw);
        assert_eq!(story.lines().count(), 8);
        assert!(story.starts_with("道を歩いた。2"));
    }

    fn line(text: &str, button: Option<&str>) -> SceneLine {
        SceneLine {
            text: format!("{text}{}", button.unwrap_or("")),
            plain: text.to_owned(),
            has_button: button.is_some(),
        }
    }

    #[test]
    fn keeps_story_and_drops_menus_rules_gauges() {
        let lines = [
            line(" [冠] [単] [袴] [肌小袖] [足袋]", None),
            line("体力 ▅▅▅▅▅▅▅▅▅▅ (24950/25000)", None),
            line("------------------------------", None),
            line("", Some("                搾乳[  6]            乳首責め[  7]")),
            line("            調教終了[999]", None),
            line("歌唱トレーニング", None),
            line("あなたはタマモに歌の練習をさせた", None),
            line("<img src='A807_101_1'>", None),
            line("「それでも聞きたいって、知りませんからね！」", None),
            line("　", None),
        ];
        let scene = scene_text_from(&lines);
        assert_eq!(scene, "歌唱トレーニング\nあなたはタマモに歌の練習をさせた\n「それでも聞きたいって、知りませんからね！」");
    }

    #[test]
    fn numbered_brackets_mark_menus_but_not_dialogue() {
        assert_eq!(strip_numbered_brackets("歌の練習[ -1] 調教終了[999]"), ("歌の練習 調教終了".to_owned(), 2));
        assert!(!is_story_line("調教終了[999]", &line("調教終了[999]", None)));
        assert!(is_story_line("「はい、旦那様」[0]", &line("「はい、旦那様」[0]", None)));
        assert!(is_story_line("[冠] は外さないでください。", &line("[冠] は外さないでください。", None)));
    }

    #[test]
    fn outfit_lines_need_two_non_numeric_items() {
        assert!(bracketed_items("[冠] [単]").is_some());
        assert!(bracketed_items("［制服］ ［靴下］").is_some());
        assert!(!bracketed_items("[冠]").is_some());
        assert!(!bracketed_items("[0] [1]").is_some());
        assert!(!bracketed_items("[冠] 単").is_some());
    }

    #[test]
    fn stat_reports_do_not_push_the_story_out() {
        let mut lines = vec![
            line("お茶を淹れる", None),
            line("あなたはお茶を淹れて藍に差し出した…", None),
            line("「言うまでも無かろうが、茶葉によってそれぞれ適した温度というものがある」", None),
            line("歓楽(7424)征服(400)受動(600)　", None),
            line("体力-50 気力-100 (あなた)", None),
            line("会話経験 +1(あなた)", None),
            line("+30分", None),
        ];
        for _ in 0..4 {
            lines.push(line("あなた", None));
            lines.extend((0..8).map(|_| line("恭順     0          + 690        =   690", None)));
        }
        lines.push(line("好感度＋６０", None));
        lines.push(line("秋の月 14日目(土)9時49分 (巳の二つ-小昼-)― 大雪 ― 気温-1.3℃", None));
        lines.push(line("藍私室 清潔度:高", None));
        lines.push(line("====== Act_COM ==【★】", Some("[Ｖ]")));
        let scene = scene_text_from(&lines);
        assert_eq!(scene, concat!(
            "お茶を淹れる\nあなたはお茶を淹れて藍に差し出した…\n",
            "「言うまでも無かろうが、茶葉によってそれぞれ適した温度というものがある」\n",
            "秋の月 14日目(土)9時49分 (巳の二つ-小昼-)― 大雪 ― 気温-1.3℃\n藍私室 清潔度:高"));
    }

    #[test]
    fn stat_lines_are_told_apart_from_prose() {
        for stat in [
            "気力-20 (藍)", "好感度＋60", "信頼度 + 3", "HP -12 MP -3", "欲情 0 + 71 = 71",
            "（灯の変動：好感+3 信頼+2 緊張-5 気力-2 → 好感3/信頼2/緊張30）",
            "数値：好感度 0 ｜ 信頼度 0 ｜ 緊張度 35 ｜ 体力 100/100 ｜ 反発 0",
        ] {
            assert!(!is_story_line(stat, &line(stat, None)), "{stat}");
        }
        for story in [
            "あなたは藍に酒を飲ませた -5", "「体力+5、気力+3、好感+2だよ」", "2026-12-31", "藍(28)", "10-20-30", "気温-3度の寒い朝",
            "1日目　喫茶ひだまり　　会話相手：日向灯", "A-1", "第3章", "やったー=3", "桜(3)", "藍と紫が3回踊った",
        ] {
            assert!(is_story_line(story, &line(story, None)), "{story}");
        }
        // A bare name stays when dialogue follows it; only table headings go.
        let scene = scene_text_from(&[line("藍", None), line("「おはよう」", None)]);
        assert_eq!(scene, "藍\n「おはよう」");
    }

    #[test]
    fn command_rows_and_headings_are_not_story() {
        for row in [
            "頭を撫でる 321[単発]     [----]", "胸の音を聴く    [----]     [----]", "あなた  男 [  ] [情報]Ｃ  Ｖ  Ａ",
            "[-]  [MAP]  [STATUS]  [ITEM]  [TRADE]", "1[ 亜種異聞録Ｉ　英霊大戦 ]   　デフォルトシナリオ", "412",
            "□ Talk -トーク- □------------------", "——————————【メインメニュー】——————————", "◇現在の状態◇     [絞り込み:無効]  [表示:詳細]",
        ] {
            assert!(!is_story_line(row, &line(row, None)), "{row}");
        }
        for story in ["素質：[照れ屋]、[猫好き]、[努力家]、[コーヒー通]", "――そして、朝が来た", "季節:春　TIME:7:00　現在地:私室", "[藍]と[紫]が来た"] {
            assert!(is_story_line(story, &line(story, None)), "{story}");
        }
        let scene = scene_text_from(&[
            line("——▼[－]【春の月  1日目(月) 8時 0分 天気(晴れ)[食事可]】寝室　——————————", None),
            line("場所 <宮殿内><img src='x'>", None),
            line("┃          ┃あなたは勉強をした　　┃", None),
        ]);
        assert_eq!(scene, "——▼[－]【春の月  1日目(月) 8時 0分 天気(晴れ)[食事可]】寝室\n場所 <宮殿内>\nあなたは勉強をした");
    }

    #[test]
    fn outfit_hint_belongs_to_the_target_even_when_master_panel_is_newer() {
        let target: CharaBriefSnapshot = serde_json::from_value(serde_json::json!({
            "name":"フェリシエル", "callname":"フェリ", "attributes":[], "role":"target"
        })).unwrap();
        let outfit = |lines: &[&str]| target_outfit(&lines.iter().map(|text| line(text, None)).collect::<Vec<_>>(), &target);
        let dress = "[青いメイド服][桃色のガーターベルト(下)][白いヘッドドレス]";
        let master = "┃       ┃【赤キャップ】【靴】【靴下】【赤ジャケット】…";
        assert_eq!(outfit(&["[0]あなた", "[1]フェリシエル<img src='オンナ'>[好感度]", dress,
            "┃【あなた】", "【 体力 】▅▅▅", "□ 服装 □", master]), dress);
        assert_eq!(outfit(&["【フェリ】", "[冠] [単] [袴]"]), "[冠] [単] [袴]");
        assert_eq!(outfit(&["【あなた】", master]), "");
        assert_eq!(outfit(&[master]), "");
        assert_eq!(outfit(&["フェリ", "[人外] [妖怪] [妖獣]"]), "");
    }

    #[test]
    fn narration_names_the_partner_when_target_does_not() {
        let names = [(1, vec!["博麗霊夢", "霊夢"]), (21, vec!["藍", "藍"]), (22, vec!["紫", "紫"])];
        let scene = "あなたは藍とじゃれ合いながら話をした\n「霊夢も紫も元気だよ」\n紫色の空の下、藍は会話を楽しんでいる";
        let narrated = narrated_characters(scene, &names);
        assert_eq!(narrated, [21]);
        let mut roles = vec![(1, "target"), (0, "player")];
        apply_narrated_target(&mut roles, &narrated);
        assert_eq!(roles, [(21, "target"), (1, "other"), (0, "player")]);
        let names = [(1, vec!["メイ"]), (2, vec!["ゆき"]), (3, vec!["にとり"]), (4, vec!["八雲 藍", "藍"])];
        assert_eq!(narrated_characters("メインメニュー\n今日はゆきが降る\n藍色の布", &names), Vec::<usize>::new());
        assert_eq!(narrated_characters("メイはにとりと話した\nにとりが笑った\n八雲 藍(好感度: S)", &names), [3, 4, 1]);
        // Nothing changes when the narration names someone already in the scene, or nobody.
        for narrated in [vec![21, 1], vec![], vec![0]] {
            let mut roles = vec![(1, "target"), (0, "player")];
            apply_narrated_target(&mut roles, &narrated);
            assert_eq!(roles, [(1, "target"), (0, "player")]);
        }
    }

    #[test]
    fn caps_line_count() {
        let lines: Vec<_> = (0..40).map(|i| line(&format!("行{i}"), None)).collect();
        let scene = scene_text_from(&lines);
        assert_eq!(scene.lines().count(), SCENE_MAX_LINES);
        assert!(scene.ends_with("行39"));
    }
}
#[cfg(test)]
mod macro_parse_tests {
    use super::*;

    #[test]
    fn repeat_and_nesting_still_expand() {
        assert_eq!(parse_input_str("(ab)*3"), "ababab");
        assert_eq!(parse_input_str("((a)*2b)*2"), "aabaab");
    }

    #[test]
    fn exponential_repeat_is_capped() {
        // 1000^4 copies without the output cap.
        let out = parse_input_str("((((a)*1000)*1000)*1000)*1000");
        assert!(out.len() <= MAX_MACRO_OUTPUT_BYTES, "{}", out.len());
        assert!(out.chars().all(|c| c == 'a'));
    }

    #[test]
    fn deep_nesting_does_not_recurse_unbounded() {
        let input = format!("{}x{}", "(".repeat(100_000), ")".repeat(100_000));
        let out = parse_input_str(&input);
        assert!(out.contains('x'));
        assert!(out.len() <= MAX_MACRO_OUTPUT_BYTES);
    }

    #[test]
    fn nested_content_is_not_charged_once_per_level() {
        // 40 KiB nested 30 levels deep must survive (the cap applies to output, not per copy).
        let body = "a".repeat(40 * 1024);
        let input = format!("{}{body}{}", "(".repeat(30), ")".repeat(30));
        assert_eq!(parse_input_str(&input), body);
        assert_eq!(parse_input_str("(a)*0b"), "b");
    }
}

#[cfg(test)]
mod diagnostic_summary_tests {
    use super::*;

    #[test]
    fn empty_session_summary() {
        let summary = AppSession::new().diagnostic_summary();
        assert!(!summary.loaded);
        assert_eq!(summary.title, "Emuera");
        assert_eq!(summary.warning_count, 0);
        assert!(summary.recent_warnings.is_empty() && summary.last_error.is_none() && summary.game_dir_secret.is_none());
    }

    #[test]
    fn summary_keeps_five_newest_and_hides_game_dir() {
        let mut session = AppSession::new();
        for i in 0..8 {
            session.warnings.push(Warning { message: format!("w{i}\nnext"), position: None, level: emuera_core::WarningLevel::Warn });
        }
        session.set_error("x".repeat(1000));
        session.game_dir = Some(PathBuf::from("secret-game-dir"));
        let summary = session.diagnostic_summary();
        assert_eq!(summary.warning_count, 8);
        assert_eq!(summary.recent_warnings.len(), DIAG_SUMMARY_RECENT_WARNINGS);
        assert!(summary.recent_warnings[0].contains("w3 next"), "{:?}", summary.recent_warnings);
        assert!(summary.recent_warnings[4].contains("w7"));
        assert_eq!(summary.last_error.as_ref().unwrap().len(), 1000);
        let json = serde_json::to_string(&summary).unwrap();
        assert!(!json.contains("secret-game-dir") && !json.contains("game_dir"), "{json}");
    }

    #[test]
    fn submit_without_process_is_rejected_not_panicking() {
        let mut session = AppSession::new();
        let batch = session.submit_text_input("0".into(), false, false);
        assert!(batch.rejected);
    }
}

#[cfg(test)]
mod sound_asset_tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let root = std::env::temp_dir().join(format!("emuera-sound-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn session_for(game: &Path) -> AppSession {
        let mut session = AppSession::new();
        session.game_dir = Some(game.to_path_buf());
        session
    }

    #[cfg(unix)]
    fn symlink_file(src: &Path, dst: &Path) -> bool { std::os::unix::fs::symlink(src, dst).is_ok() }
    #[cfg(windows)]
    fn symlink_file(src: &Path, dst: &Path) -> bool { std::os::windows::fs::symlink_file(src, dst).is_ok() }
    #[cfg(unix)]
    fn symlink_dir(src: &Path, dst: &Path) -> bool { std::os::unix::fs::symlink(src, dst).is_ok() }
    /// A real directory symlink, or (Windows without the symlink privilege) an NTFS junction.
    #[cfg(windows)]
    fn symlink_dir(src: &Path, dst: &Path) -> bool {
        std::os::windows::fs::symlink_dir(src, dst).is_ok()
            || std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(dst).arg(src)
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .status().is_ok_and(|s| s.success())
    }

    #[test]
    fn serves_audio_and_rejects_non_audio_extensions() {
        let root = temp_root("ext");
        let game = root.join("game");
        fs::create_dir_all(game.join("sound")).unwrap();
        fs::write(game.join("sound").join("bgm.ogg"), b"OggS").unwrap();
        fs::write(game.join("sound").join("se.MP3"), b"ID3").unwrap();
        fs::write(game.join("sound").join("notes.txt"), b"secret").unwrap();
        fs::write(game.join("sound").join("save.sav"), b"secret").unwrap();
        fs::write(game.join("sound").join("cfg.json"), b"{}").unwrap();
        fs::write(game.join("sound").join("noext"), b"secret").unwrap();
        let mut session = session_for(&game);
        let ok = handle_emuera_asset_request(&mut session, "/sound/bgm.ogg", 0);
        assert_eq!((ok.status, ok.content_type, ok.body.as_slice()), (200, "audio/ogg", &b"OggS"[..]));
        let ok = handle_emuera_asset_request(&mut session, "/sound/se.MP3", 0);
        assert_eq!((ok.status, ok.content_type), (200, "audio/mpeg"));
        for bad in ["notes.txt", "save.sav", "cfg.json", "noext", "missing.ogg", "..", "a%2Fb.ogg"] {
            let res = handle_emuera_asset_request(&mut session, &format!("/sound/{bad}"), 0);
            assert_eq!(res.status, 404, "{bad}");
            assert_eq!(res.body, b"Not Found".to_vec(), "{bad}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_symlinked_audio_file_inside_sound_dir() {
        let root = temp_root("file-link");
        let game = root.join("game");
        fs::create_dir_all(game.join("sound")).unwrap();
        let outside = root.join("outside.ogg");
        fs::write(&outside, b"outside").unwrap();
        fs::write(game.join("sound").join("inner.ogg"), b"inner").unwrap();
        let mut session = session_for(&game);
        let link_ok = symlink_file(&outside, &game.join("sound").join("link.ogg"))
            && symlink_file(&game.join("sound").join("inner.ogg"), &game.join("sound").join("inner_link.ogg"));
        if !link_ok {
            eprintln!("skipping symlink assertions: OS denied symlink creation");
            let _ = fs::remove_dir_all(&root);
            return;
        }
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/link.ogg", 0).status, 404);
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/inner_link.ogg", 0).status, 404);
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/inner.ogg", 0).status, 200);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_symlinked_sound_dir_pointing_outside_game_dir() {
        let root = temp_root("dir-link");
        let game = root.join("game");
        fs::create_dir_all(&game).unwrap();
        let outside = root.join("outside_sound");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("bgm.ogg"), b"outside").unwrap();
        if !symlink_dir(&outside, &game.join("sound")) {
            eprintln!("skipping symlink assertions: OS denied symlink creation");
            let _ = fs::remove_dir_all(&root);
            return;
        }
        let mut session = session_for(&game);
        assert_eq!(handle_emuera_asset_request(&mut session, "/sound/bgm.ogg", 0).status, 404);
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod diagnostic_context_definition_tests {
    use super::*;
    use emuera_core::ScriptPosition;
    use emuera_data::{UserDefScope, UserDefinedVarDef};

    fn temp_game_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let root = std::env::temp_dir().join(format!("emuera-diag-def-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(root.join("erb")).unwrap();
        fs::create_dir_all(root.join("csv")).unwrap();
        root
    }

    #[test]
    fn extract_candidate_identifiers_filters_noise_and_dedups() {
        let idents = extract_candidate_identifiers(
            r#"関数"@MyHelper"が見つかりません"#,
            "12: IF local_var == 1 ; skip_comment\n13: PRINTFORML \"%skip_str%\" 状態値 + MYHELPER",
        );
        assert!(idents.iter().any(|s| s == "MyHelper"), "{idents:?}");
        assert_eq!(idents.iter().filter(|s| s.eq_ignore_ascii_case("MyHelper")).count(), 1, "{idents:?}");
        assert!(idents.iter().any(|s| s == "local_var"), "{idents:?}");
        assert!(idents.iter().any(|s| s == "状態値"), "{idents:?}");
        for skipped in ["skip_comment", "skip_str", "IF", "PRINTFORML"] {
            assert!(!idents.iter().any(|s| s.eq_ignore_ascii_case(skipped)), "{skipped} in {idents:?}");
        }
        assert!(idents.iter().position(|s| s == "MyHelper") < idents.iter().position(|s| s == "local_var"));
    }

    #[test]
    fn format_user_var_def_includes_modifiers_and_dimensions() {
        let scalar = UserDefinedVarDef {
            name: "SCORE".into(),
            is_str: false,
            is_savedata: true,
            is_global: true,
            is_const: false,
            is_ref: false,
            chara_data: false,
            scope: UserDefScope::Global,
            lengths: vec![1],
            default_int: vec![],
            default_str: vec![],
        };
        assert_eq!(format_user_var_def(&scalar), "#DIM GLOBAL SAVEDATA SCORE");
        let array = UserDefinedVarDef {
            name: "TAGS".into(),
            is_str: true,
            is_savedata: false,
            is_global: false,
            is_const: true,
            is_ref: true,
            chara_data: true,
            scope: UserDefScope::PrivateDynamic,
            lengths: vec![2, 3],
            default_int: vec![],
            default_str: vec![],
        };
        assert_eq!(format_user_var_def(&array), "#DIMS CHARADATA CONST REF TAGS, 2, 3");
    }

    #[test]
    fn collect_related_definitions_finds_vars_and_functions_and_caps_count() {
        assert!(AppSession::new().collect_related_definitions("FOO", None, "", 12).is_empty());

        let game = temp_game_dir("collect");
        let mut erh = String::from("#DIM GLOBAL_COUNT\n#DIMS GLOBAL_LABEL, 4\n");
        for i in 0..15 {
            erh.push_str(&format!("#DIM CAP_VAR_{i}\n"));
        }
        fs::write(game.join("erb/vars.erh"), format!("\u{feff}{erh}")).unwrap();
        let erb = "\u{feff}@SYSTEM_TITLE\n#DIM LOCAL_FLAG\nLOCAL_FLAG = GLOBAL_COUNT\nCALL HELPER_FN(1)\nPRINTSL GET_TAG()\nINPUT\n@HELPER_FN(ARG)\nRETURN ARG\n@GET_TAG\n#FUNCTIONS\nRETURNF GLOBAL_LABEL:0\n";
        fs::write(game.join("erb/main.erb"), erb).unwrap();

        let mut session = AppSession::new();
        let snap = session.load_game(game.clone(), None, false);
        assert!(snap.loaded, "{:?}", snap.error);

        let defs = session.collect_related_definitions(
            "GLOBAL_COUNT",
            Some(&ScriptPosition::new("erb/main.erb", 4)),
            "3: LOCAL_FLAG = GLOBAL_COUNT\n4: CALL HELPER_FN(1)\n5: PRINTSL GET_TAG()",
            12,
        );
        assert!(defs.iter().any(|d| d == "var #DIM GLOBAL_COUNT"), "{defs:?}");
        assert!(defs.iter().any(|d| d == "local #DIM LOCAL_FLAG"), "{defs:?}");
        assert!(defs.iter().any(|d| d.starts_with("func ") && d.contains("@HELPER_FN(ARG)")), "{defs:?}");
        assert!(defs.iter().any(|d| d.starts_with("func ") && d.contains("@GET_TAG") && d.contains("[#FUNCTIONS]")), "{defs:?}");

        let many_excerpt = (0..15).map(|i| format!("{}: PRINTSV CAP_VAR_{i}", i + 1)).collect::<Vec<_>>().join("\n");
        let capped = session.collect_related_definitions("", None, &many_excerpt, 12);
        assert_eq!(capped.len(), 12, "{capped:?}");

        let escaped = session.collect_related_definitions("GLOBAL_COUNT", Some(&ScriptPosition::new("../outside.erb", 1)), "", 12);
        assert!(escaped.iter().any(|d| d == "var #DIM GLOBAL_COUNT"), "{escaped:?}");
        assert!(!escaped.iter().any(|d| d.contains("outside.erb")), "{escaped:?}");

        let _ = fs::remove_dir_all(&game);
    }
}
