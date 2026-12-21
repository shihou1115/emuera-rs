use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};

use emuera_runtime::{
    AsyncLlmKind, AsyncLlmRequest, AsyncLlmResponse, AsyncLlmStatus, CompactJsonSchema,
    HeadlessConsole, InputResponse, LlmJsonValue, LlmMemoryEntry, LlmMemoryStore, Process,
    RunOutcome, RuntimeGame, build_chara_brief, build_chara_profile, save_load::save_file_path,
};
use serde_json::json;

struct Fixture(PathBuf);

impl Fixture {
    fn new(script: &str, header: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
        fs::create_dir_all(&parent).unwrap();
        let root = loop {
            let root = parent.join(format!(
                "runtime-llm-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&root) {
                Ok(()) => break root,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        };
        fs::create_dir(root.join("csv")).unwrap();
        fs::create_dir(root.join("erb")).unwrap();
        let script = format!("@SYSTEM_TITLE\n{script}\n");
        for (file, text) in [
            ("csv/GAMEBASE.CSV", "コード,12345\nバージョン,1000\n"),
            ("csv/CFLAG.CSV", "0,好感度\n1,非公開\n"),
            ("csv/CSTR.CSV", "0,紹介\n"),
            ("csv/FLAG.CSV", "0,進行度\n"),
            ("csv/CHARA0.CSV", "番号,0\n名前,名前\n呼び名,愛称\n"),
            ("erb/test.erh", header),
            ("erb/test.erb", &script),
        ] {
            fs::write(root.join(file), format!("\u{feff}{text}")).unwrap();
        }
        Self(root)
    }

    fn process(&self) -> Process {
        let game = RuntimeGame::load_from_dir(&self.0, None, false, false).unwrap();
        let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
        process.begin_title().unwrap();
        process
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn run(process: &mut Process) -> RunOutcome {
    process.run(10_000).unwrap()
}

fn pending(process: &mut Process) -> AsyncLlmRequest {
    let RunOutcome::AwaitAsync(request) = run(process) else {
        panic!("expected an async request");
    };
    assert_eq!(process.pending_async(), Some(&request));
    assert_eq!(run(process), RunOutcome::AwaitAsync(request.clone()));
    request
}

#[test]
fn chat_yields_once_and_resumes_with_each_status() {
    let fixture = Fixture::new(r#"
PRINTFORML ready={LLM_READY()}
LLM_CHAT "質問", "指示", 40, "test"
PRINTFORML {RESULT}:%RESULTS%:%LLM_LAST_ERROR()%
LLM_CHAT "offline"
PRINTFORML {RESULT}:%LLM_LAST_ERROR()%
LLM_CHAT "cancel"
PRINTFORML {RESULT}:%LLM_LAST_ERROR()%
LLM_CHAT "remote"
PRINTFORML {RESULT}:%LLM_LAST_ERROR()%
LLM_CANCEL
PRINTFORML cancel={RESULT}:%LLM_LAST_ERROR()%
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    process.set_llm_ready(true);
    let request = pending(&mut process);
    assert_eq!(request.kind, AsyncLlmKind::Chat {
        prompt: "質問".into(), system: "指示".into(), max_tokens: Some(40), profile: "test".into(),
    });
    assert!(!process.submit_async_llm_result(AsyncLlmResponse::ok(request.request_id + 1, "stale")));
    assert!(process.submit_async_llm_result(AsyncLlmResponse::ok(request.request_id, "回答")));

    for (status, error) in [
        (AsyncLlmStatus::OfflineOrError, "offline"),
        (AsyncLlmStatus::Cancelled, "cancelled"),
        (AsyncLlmStatus::RemoteBlocked, "blocked"),
    ] {
        let request = pending(&mut process);
        assert!(process.submit_async_llm_result(AsyncLlmResponse::err(request.request_id, status, error)));
    }
    assert_eq!(run(&mut process), RunOutcome::Quit);
    let log = process.console().plain_log_text();
    for line in ["ready=1", "0:回答:", "1:offline", "3:cancelled", "5:blocked", "cancel=3:cancelled"] {
        assert!(log.contains(line), "{log:?}");
    }
}

#[test]
fn stream_chunks_and_non_streamed_completion_print_once() {
    let fixture = Fixture::new(r#"
PRINTS "before"
LLM_STREAM "stream"
PRINTFORML status={RESULT}
LLM_STREAM "whole"
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    let request = pending(&mut process);
    assert!(!process.append_async_stream_chunk(request.request_id + 1, "stale"));
    assert!(process.append_async_stream_chunk(request.request_id, "こん"));
    assert!(process.append_async_stream_chunk(request.request_id, "にちは"));
    assert!(process.submit_async_llm_result(AsyncLlmResponse::ok(request.request_id, "こんにちは")));
    let request = pending(&mut process);
    assert!(process.submit_async_llm_result(AsyncLlmResponse::ok(request.request_id, "回答")));
    assert_eq!(run(&mut process), RunOutcome::Quit);
    let log = process.console().plain_log_text();
    assert_eq!(log.lines().collect::<Vec<_>>(), ["Now Loading...", "before", "こんにちは", "status=0", "回答"]);
}

#[test]
fn json_validates_and_clamps_and_bad_dsl_does_not_yield() {
    let fixture = Fixture::new(r#"
LLM_JSON "json", " score:int(0..10); label:str(4); kind:enum(a,b); valid:bool; "
PRINTFORML {RESULT}:{LLM_JSON_INT("score")}:%LLM_JSON_STR("label")%:%LLM_JSON_STR("kind")%:{LLM_JSON_BOOL("valid")}
LLM_JSON "bad", "score:int(10..0)"
PRINTFORML {RESULT}:{LLM_JSON_INT("score", 7)}
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    let request = pending(&mut process);
    let AsyncLlmKind::Json { schema, .. } = request.kind else { panic!("expected JSON"); };
    let json = json!({"score":99,"label":"あいうえお","kind":"b","valid":true});
    let mut response = AsyncLlmResponse::ok(request.request_id, json.to_string());
    response.json_fields = schema.validate_and_clamp(&json).unwrap();
    assert_eq!(response.json_fields["score"], LlmJsonValue::Int(10));
    assert_eq!(schema.to_json_schema()["additionalProperties"], false);
    for invalid in [
        json!({"score":1.5,"label":"abc","kind":"b","valid":true}),
        json!({"score":1,"label":"abc","kind":"c","valid":true}),
        json!({"score":1,"label":"abc","kind":"b","valid":1}),
        json!({"score":1,"label":"abc","kind":"b"}),
        json!({"score":1,"label":"abc","kind":"b","valid":true,"other":0}),
    ] {
        assert!(schema.validate_and_clamp(&invalid).is_err(), "{invalid}");
    }
    assert!(process.submit_async_llm_result(response));
    assert_eq!(run(&mut process), RunOutcome::Quit);
    let log = process.console().plain_log_text();
    assert!(log.contains("0:10:あいうえ:b:1"), "{log}");
    assert!(log.contains("4:7"), "{log}");
    assert_eq!(process.game().var_data.results(), "");

    for dsl in ["", ";", "x:bool;x:int", "bad name:bool", "1bad:int", "x:enum(a,)", "x:str(0)"] {
        assert!(CompactJsonSchema::parse(dsl).is_err(), "{dsl}");
    }
}

#[test]
fn character_brief_exposes_only_allowlisted_values_and_caps_unicode() {
    let script = r#"
ADDCHARA 0
CFLAG:0:0 = 30
CFLAG:0:1 = 123456
FLAG:0 = 51
MYVAR = 29
CSTR:0:0 '= "LONG_TEXT"
PRINTSL LLM_CHARA_BRIEF(UPDATE_BRIEF())
QUIT
@UPDATE_BRIEF
#FUNCTION
CFLAG:0:0 = 73
RETURNF 0"#.replace("LONG_TEXT", &"あ".repeat(1000));
    let fixture = Fixture::new(&script, "#LLM_ENABLE\n#DIM MYVAR\n#LLM_EXPOSE CFLAG:好感度, FLAG:進行度, GLOBAL:MYVAR, CSTR:紹介\n");
    let mut process = fixture.process();
    assert_eq!(run(&mut process), RunOutcome::Quit);
    let brief = build_chara_brief(process.game(), 0);
    assert!(brief.starts_with("愛称 好感度=73 進行度=51 MYVAR=29 紹介="), "{brief}");
    assert_eq!(brief.chars().count(), 800);
    assert!(!brief.contains("123456") && !brief.contains("非公開"));
    assert!(process.console().plain_log_text().contains(&brief));
    assert_eq!(build_chara_brief(process.game(), -1), "");
    assert_eq!(build_chara_brief(process.game(), 1), "");
}

#[test]
fn memory_sidecar_round_trips_and_does_not_change_save_bytes() {
    let fixture = Fixture::new(r#"
SAVEDATA 0, "same"
WAIT
LLM_MEM_ADD "story:tree", "森の記憶", 10
LLM_MEM_ADD "other:key", "他の記憶"
RESULT = 0
SAVEDATA 0, "same"
LLM_MEM_SEARCH "森", 4, "story:"
PRINTFORML hits={RESULT}:%RESULTS:0%
LLM_MEM_ADD "temporary", "unsaved"
LOADDATA 0
@EVENTLOAD
LLM_MEM_SEARCH "森"
DELDATA 0
QUIT"#, "#LLM_ENABLE\n");

    let mut process = fixture.process();
    assert!(matches!(run(&mut process), RunOutcome::WaitInput(_)));
    let save = save_file_path(&fixture.0, &process.game().config, 0).unwrap();
    let sidecar = LlmMemoryStore::sidecar_path(&save);
    let baseline = fs::read(&save).unwrap();
    assert!(!sidecar.exists());
    process.submit_input(InputResponse::Enter).unwrap();

    let request = pending(&mut process);
    let AsyncLlmKind::MemorySearch { entries, top_k, .. } = request.kind else { panic!("expected search"); };
    assert_eq!(top_k, 4);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].text, "森の記憶");
    assert!(fs::read(&save).unwrap() == baseline, "LLM memory changed the save bytes");
    assert!(sidecar.is_file());

    let mut response = AsyncLlmResponse::ok(request.request_id, "");
    response.search_hits = vec!["森の記憶".into()];
    assert!(process.submit_async_llm_result(response));
    let request = pending(&mut process);
    let AsyncLlmKind::MemorySearch { entries, .. } = request.kind else { panic!("expected loaded search"); };
    assert_eq!(entries.iter().map(|entry| entry.key.as_str()).collect::<Vec<_>>(), ["story:tree", "other:key"]);
    assert!(process.console().plain_log_text().contains("hits=1:森の記憶"));
    assert!(process.submit_async_llm_result(AsyncLlmResponse::offline(request.request_id, "offline")));
    assert_eq!(run(&mut process), RunOutcome::Quit);
    assert!(!save.exists() && !sidecar.exists());
}

#[test]
fn conversation_threads_send_history_append_on_success_and_persist() {
    let fixture = Fixture::new(r#"
LLM_HISTORY_ADD "npc", "user", "名前は？"
PRINTFORML add={RESULT}
LLM_HISTORY_ADD "npc", "system", "不正"
PRINTFORML bad={RESULT}
LLM_HISTORY_ADD "npc", "assistant", "ミナです"
LLM_CHAT "好きな花は？", "", , , "npc"
PRINTFORML count={LLM_HISTORY_COUNT("npc")}
LLM_CHAT "失敗する", "", , , "npc"
PRINTFORML after_fail={LLM_HISTORY_COUNT("npc")}
LLM_CHAT "履歴なし"
SAVEDATA 0, "履歴"
LLM_HISTORY_CLEAR "npc"
PRINTFORML cleared={LLM_HISTORY_COUNT("npc")}
LOADDATA 0
@EVENTLOAD
PRINTFORML loaded={LLM_HISTORY_COUNT("npc")}
LLM_HISTORY_CLEAR
PRINTFORML all_cleared={LLM_HISTORY_COUNT("npc")}
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    process.set_llm_ready(true);

    let request = pending(&mut process);
    let history = request.history.clone().expect("thread history");
    assert_eq!(history.thread, "npc");
    assert_eq!(history.turns.iter().map(|t| (t.role.as_str(), t.text.as_str())).collect::<Vec<_>>(),
        [("user", "名前は？"), ("assistant", "ミナです")]);
    assert!(process.submit_async_llm_result(AsyncLlmResponse::ok(request.request_id, "バラです")));

    // A failed request does not change the thread.
    let request = pending(&mut process);
    assert_eq!(request.history.as_ref().unwrap().turns.len(), 4);
    assert!(process.submit_async_llm_result(AsyncLlmResponse::offline(request.request_id, "offline")));

    let request = pending(&mut process);
    assert!(request.history.is_none(), "no thread argument -> no history");
    assert!(process.submit_async_llm_result(AsyncLlmResponse::ok(request.request_id, "ok")));
    assert_eq!(run(&mut process), RunOutcome::Quit);

    let log = process.console().plain_log_text();
    for line in ["add=1", "bad=0", "count=4", "after_fail=4", "cleared=0", "loaded=4", "all_cleared=0"] {
        assert!(log.contains(line), "{line} missing in {log:?}");
    }
}

#[test]
fn history_is_bounded_per_thread_and_in_thread_count() {
    let mut memory = LlmMemoryStore::default();
    for i in 0..50 {
        assert!(memory.history_add("t", if i % 2 == 0 { "user" } else { "assistant" }, &i.to_string()));
    }
    assert_eq!(memory.history("t").len(), 40);
    assert_eq!(memory.history("t")[0].text, "10");
    assert!(!memory.history_add("", "user", "x"));
    for i in 1..32 {
        assert!(memory.history_add(&format!("t{i}"), "user", "x"));
    }
    assert!(!memory.history_add("one-too-many", "user", "x"), "thread count is bounded");
    assert!(memory.history_add("t", "USER", "existing thread still accepts"));
}

#[test]
fn bounded_memory_evicts_oldest_low_importance_and_replaces_sidecars() {
    let fixture = Fixture::new("QUIT", "");
    let save = fixture.0.join("save00.sav");
    let sidecar = LlmMemoryStore::sidecar_path(&save);
    let mut memory = LlmMemoryStore::default();
    for turn in 0..=200 {
        assert!(memory.add(LlmMemoryEntry {
            key: turn.to_string(), text: "記憶".into(), importance: 0, created_turn: turn,
        }));
    }
    assert_eq!(memory.entries().len(), 200);
    assert_eq!(memory.entries()[0].key, "1");
    memory.save_for_sav(&save, true).unwrap();
    memory.add(LlmMemoryEntry {key: "1".into(), text: "更新".into(), importance: 1, created_turn: 201});
    memory.save_for_sav(&save, true).unwrap();
    assert_eq!(LlmMemoryStore::load_for_sav(&save).entries(), memory.entries());
    LlmMemoryStore::default().save_for_sav(&save, false).unwrap();
    assert!(sidecar.exists());
    LlmMemoryStore::default().save_for_sav(&save, true).unwrap();
    assert!(!sidecar.exists());
}

#[test]
fn sidecar_failure_does_not_fail_savedata_and_deldata_respects_opt_in() {
    let fixture = Fixture::new(r#"
LLM_MEM_ADD "key", "記憶"
SAVEDATA 0, "保存"
PRINTSL LLM_LAST_ERROR()
WAIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    let save = save_file_path(&fixture.0, &process.game().config, 0).unwrap();
    let sidecar = LlmMemoryStore::sidecar_path(&save);
    fs::create_dir(&sidecar).unwrap();
    assert!(matches!(run(&mut process), RunOutcome::WaitInput(_)));
    assert!(save.is_file() && sidecar.is_dir());
    let log = process.console().plain_log_text();
    assert!(!log.trim().is_empty());
    assert!(!log.contains("SAVEDATA命令によるセーブ中に予期しないエラー"));

    let legacy = Fixture::new("SAVEDATA 0, \"保存\"\nDELDATA 0\nQUIT", "");
    let mut process = legacy.process();
    let save = save_file_path(&legacy.0, &process.game().config, 0).unwrap();
    let sidecar = LlmMemoryStore::sidecar_path(&save);
    fs::write(&sidecar, "preserve").unwrap();
    assert_eq!(run(&mut process), RunOutcome::Quit);
    assert!(!save.exists());
    assert_eq!(fs::read_to_string(sidecar).unwrap(), "preserve");
}

#[test]
fn sidecar_reader_rejects_json_beyond_one_mib() {
    let fixture = Fixture::new("QUIT", "");
    let save = fixture.0.join("save00.sav");
    let sidecar = LlmMemoryStore::sidecar_path(&save);
    let mut memory = LlmMemoryStore::default();
    memory.add(LlmMemoryEntry { key: "a".into(), text: "記憶".into(), importance: 0, created_turn: 1 });
    memory.save_for_sav(&save, true).unwrap();
    let valid = fs::read(&sidecar).unwrap();
    let mut oversized = vec![b' '; 1 << 20];
    oversized.extend(valid);
    fs::write(sidecar, oversized).unwrap();
    assert!(LlmMemoryStore::load_for_sav(&save).entries().is_empty());
}

#[test]
fn chara_profile_formats_csv_settings_wildcards_relations_and_respects_allowlist() {
    let fixture = Fixture::new("", "");
    fs::write(fixture.0.join("csv/BASE.CSV"), "\u{feff}0,体力\n1,気力\n").unwrap();
    fs::write(fixture.0.join("csv/TALENT.CSV"), "\u{feff}0,照れ屋\n1,未所持素質\n2,努力家\n").unwrap();
    fs::write(fixture.0.join("csv/CFLAG.CSV"), "\u{feff}0,好感度\n1,非公開フラグ\n").unwrap();
    fs::write(fixture.0.join("csv/CSTR.CSV"), "\u{feff}0,背景\n1,非公開設定\n").unwrap();
    fs::write(fixture.0.join("csv/CHARA1.CSV"),
        "\u{feff}番号,1\n名前,日向灯\n呼び名,灯\nあだ名,二代目店主\n主人の呼び方,お客さん\n\
         基礎,体力,100\n基礎,気力,80\n素質,照れ屋\n素質,努力家,2\nフラグ,好感度,12\nフラグ,非公開フラグ,999\n\
         CSTR,背景,喫茶店の二代目\nCSTR,非公開設定,秘密メモ\n相性,2,130\n").unwrap();
    fs::write(fixture.0.join("csv/CHARA2.CSV"),
        "\u{feff}番号,2\n名前,桐生蓮\n呼び名,蓮\n").unwrap();
    fs::write(fixture.0.join("erb/test.erh"), "\u{feff}#LLM_ENABLE\n\
        #LLM_EXPOSE NICKNAME, MASTERNAME, CSTR:背景, BASE:*, CFLAG:好感度, TALENT:*, RELATION:*\n").unwrap();
    fs::write(fixture.0.join("erb/test.erb"), "\u{feff}@SYSTEM_TITLE\nADDCHARA 1, 2\nBASE:0:気力 = 45\n\
        PRINTSL LLM_CHARA_PROFILE(0)\nPRINTSL LLM_CHARA_PROFILE(0, 12)\nQUIT\n").unwrap();

    let mut process = fixture.process();
    assert_eq!(run(&mut process), RunOutcome::Quit);
    let profile = build_chara_profile(process.game(), 0, 2400);
    assert!(profile.contains("名前: 日向灯（呼び名: 灯） / あだ名: 二代目店主 / プレイヤーの呼び方: お客さん"), "{profile}");
    assert!(profile.contains("【設定・背景】\n- 背景: 喫茶店の二代目"), "{profile}");
    assert!(profile.contains("【パラメーター】\n体力=100/100, 気力=45/80, 好感度=12"), "{profile}");
    assert!(profile.contains("【素質】\n照れ屋、努力家(2)"), "{profile}");
    assert!(!profile.contains("未所持素質"), "{profile}");
    assert!(profile.contains("【他キャラとの相性】\n蓮=130%"), "{profile}");
    assert!(!profile.contains("非公開") && !profile.contains("999") && !profile.contains("秘密メモ"), "{profile}");

    let clipped = build_chara_profile(process.game(), 0, 12);
    assert_eq!(clipped.chars().count(), 12);
}

#[test]
fn mem_count_and_history_pop_work_and_persist() {
    let fixture = Fixture::new(r#"
LLM_MEM_ADD "akari:1", "珈琲"
LLM_MEM_ADD "akari:2", "猫", 5
LLM_MEM_ADD "ren:1", "本"
PRINTFORML mem_all={LLM_MEM_COUNT()} mem_a={LLM_MEM_COUNT("akari:")} mem_r={LLM_MEM_COUNT("ren:")}
LLM_HISTORY_ADD "t1", "user", "1"
LLM_HISTORY_ADD "t1", "assistant", "2"
LLM_HISTORY_ADD "t1", "user", "3"
LLM_HISTORY_POP "t1"
PRINTFORML pop1={RESULT}:cnt={LLM_HISTORY_COUNT("t1")}
LLM_HISTORY_POP "t1", 10
PRINTFORML pop2={RESULT}:cnt={LLM_HISTORY_COUNT("t1")}
LLM_HISTORY_ADD "t2", "user", "a"
LLM_HISTORY_ADD "t2", "assistant", "b"
SAVEDATA 0, "pop"
LOADDATA 0
@EVENTLOAD
PRINTFORML loaded_t1={LLM_HISTORY_COUNT("t1")}:loaded_t2={LLM_HISTORY_COUNT("t2")}:mem={LLM_MEM_COUNT("akari:")}
DELDATA 0
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    assert_eq!(run(&mut process), RunOutcome::Quit);
    let log = process.console().plain_log_text();
    for expected in [
        "mem_all=3 mem_a=2 mem_r=1",
        "pop1=1:cnt=2",
        "pop2=2:cnt=0",
        "loaded_t1=0:loaded_t2=2:mem=2",
    ] {
        assert!(log.contains(expected), "{expected} missing in {log:?}");
    }
}

#[test]
fn llm_image_populates_graphics_and_sprite_and_handles_errors() {
    // Build a valid 2x3 PNG in memory with emuera_content to avoid fragile CRC mismatches.
    let mut store = emuera_content::ContentStore::default();
    store.graphics_mut(1).g_create(2, 3).unwrap();
    store.graphics_mut(1).g_clear(0xff224466);
    let valid_png = store.render_graphics_png(1).unwrap();

    let fixture = Fixture::new(r#"
PRINTFORML ready={LLM_IMAGE_READY()}
LLM_IMAGE "bad gid", -5, "BAD_GID"
PRINTFORML neg_gid={RESULT}:%LLM_LAST_ERROR()%
LLM_IMAGE "sunset cafe", 12, "SCENE_SP", "bad", 512, 768, 99
PRINTFORML ok={RESULT}:%RESULTS%:gc={GCREATED(12)}:gw={GWIDTH(12)}:gh={GHEIGHT(12)}:sc={SPRITECREATED("SCENE_SP")}:sw={SPRITEWIDTH("SCENE_SP")}
LLM_IMAGE "corrupt", 13, "CORRUPT_SP"
PRINTFORML corrupt={RESULT}:gc={GCREATED(13)}:sc={SPRITECREATED("CORRUPT_SP")}
LLM_IMAGE "offline", 14, "OFF_SP"
PRINTFORML offline={RESULT}:%LLM_LAST_ERROR()%
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    process.set_comfyui_ready(true);
    let rev_before = process.game().contents.asset_revision();

    let req1 = pending(&mut process);
    assert_eq!(req1.kind, AsyncLlmKind::ImageGen {
        prompt: "sunset cafe".into(),
        gid: 12,
        sprite_name: "SCENE_SP".into(),
        negative: "bad".into(),
        width: Some(512),
        height: Some(768),
        seed: Some(99),
    });
    let mut ok_resp = AsyncLlmResponse::ok(req1.request_id, "ignored.png");
    ok_resp.image_bytes = Some(valid_png);
    assert!(process.submit_async_llm_result(ok_resp));
    assert!(process.game().contents.asset_revision() > rev_before);

    let req2 = pending(&mut process);
    let mut bad_resp = AsyncLlmResponse::ok(req2.request_id, "bad.png");
    bad_resp.image_bytes = Some(b"not valid image bytes".to_vec());
    assert!(process.submit_async_llm_result(bad_resp));

    let req3 = pending(&mut process);
    assert!(process.submit_async_llm_result(AsyncLlmResponse::offline(req3.request_id, "offline")));

    assert_eq!(run(&mut process), RunOutcome::Quit);
    let log = process.console().plain_log_text();
    for expected in [
        "ready=1",
        "neg_gid=1:不正なグラフィックスID",
        "ok=0:SCENE_SP:gc=1:gw=2:gh=3:sc=1:sw=2",
        "corrupt=1:gc=0:sc=0",
        "offline=1:offline",
    ] {
        assert!(log.contains(expected), "{expected} missing in {log:?}");
    }
}

#[test]
fn mem_delete_and_clear_update_result_sidecar_and_reject_function_scope() {
    let fixture = Fixture::new(r#"
LLM_MEM_ADD "a:1", "one"
LLM_MEM_ADD "a:2", "two"
LLM_MEM_ADD "b:1", "three"
LLM_MEM_DELETE "missing"
PRINTFORML miss={RESULT}
LLM_MEM_DELETE ""
PRINTFORML empty={RESULT}
LLM_MEM_DELETE "a:1"
PRINTFORML del={RESULT}:cnt={LLM_MEM_COUNT()}
LLM_MEM_CLEAR "a:"
PRINTFORML clr_a={RESULT}:a={LLM_MEM_COUNT("a:")}:b={LLM_MEM_COUNT("b:")}
SAVEDATA 0, "before_clear"
WAIT
LLM_MEM_CLEAR
PRINTFORML clr_all={RESULT}:cnt={LLM_MEM_COUNT()}
SAVEDATA 0, "after_clear"
LLM_MEM_ADD "c:1", "four"
LLM_MEM_CLEAR ""
PRINTFORML clr_empty={RESULT}:cnt={LLM_MEM_COUNT()}
DELDATA 0
QUIT"#, "#LLM_ENABLE\n");
    let mut process = fixture.process();
    let save = save_file_path(&fixture.0, &process.game().config, 0).unwrap();
    let sidecar = LlmMemoryStore::sidecar_path(&save);
    assert!(matches!(run(&mut process), RunOutcome::WaitInput(_)));
    assert!(sidecar.is_file(), "sidecar should exist while b:1 is present");
    process.submit_input(InputResponse::Enter).unwrap();
    assert_eq!(run(&mut process), RunOutcome::Quit);
    assert!(!sidecar.exists(), "clearing all memories with empty history removes sidecar");
    let log = process.console().plain_log_text();
    for expected in [
        "miss=0",
        "empty=0",
        "del=1:cnt=2",
        "clr_a=1:a=0:b=1",
        "clr_all=1:cnt=0",
        "clr_empty=1:cnt=0",
    ] {
        assert!(log.contains(expected), "{expected} missing in {log:?}");
    }

    for (name, stmt) in [("LLM_MEM_DELETE", r#"LLM_MEM_DELETE "x""#), ("LLM_MEM_CLEAR", r#"LLM_MEM_CLEAR "x:""#)] {
        let bad = Fixture::new(&format!("PRINTV BAD()\nQUIT\n@BAD\n#FUNCTION\n{stmt}\nRETURNF 0\n"), "#LLM_ENABLE\n");
        let mut proc = bad.process();
        let err = proc.run(10_000).expect_err(stmt);
        let msg = err.to_string();
        assert!(msg.contains(name) && msg.contains("#FUNCTION中で使うことはできません"), "{stmt}: {msg}");
    }
}
