use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str, header: &str, script: &str) -> Self {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("emuera-cli-{name}-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        let game = fixture.game();
        fs::create_dir_all(game.join("csv")).unwrap();
        fs::create_dir(game.join("erb")).unwrap();
        fs::write(game.join("csv/GAMEBASE.CSV"), "\u{feff}コード,12345\nバージョン,1000\n").unwrap();
        fs::write(game.join("erb/test.erh"), format!("\u{feff}{header}\n")).unwrap();
        fs::write(game.join("erb/test.erb"), format!("\u{feff}@SYSTEM_TITLE\n{script}\n")).unwrap();
        fixture
    }

    fn game(&self) -> PathBuf {
        self.0.join("game")
    }

    fn command(&self, name: &str) -> Command {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_emuera-cli"));
        cli.arg(name).arg(self.game());
        cli
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_success(output: Output) {
    assert!(output.status.success(), "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
}

#[test]
fn check_and_run_agree_on_scoped_variable_shadowing() {
    let fixture = Fixture::new("scoped", "#DIM TOTAL_X", r#"
TOTAL_X = 3
VARI I = 7
VARS TEXT = "hello"
CALL CHECK_SCOPE(TEXT)
SIF I != 7 || TOTAL_X != 3
    THROW scoped write escaped the function
PRINTL scope-ok
INPUT

@CHECK_SCOPE(ARGS)
VARI I = 9
VARI STR = 4
VARI TOTAL_X = 8
VARS NAME = "local"
SIF I != 9 || STR != 4 || TOTAL_X != 8 || NAME != "local" || ARGS != "hello"
    THROW bad local
RETURN

@OTHER
#DIMS TEXT
"#);
    fs::write(fixture.game().join("csv/VariableSize.csv"), "\u{feff}I,-1\n").unwrap();
    let setting = fixture.game().join("setting.json");
    fs::write(&setting, r#"{"UseScopedVariableInstruction":true}"#).unwrap();
    assert_success(fixture.command("check").arg("--json").output().unwrap());
    let output = fixture.command("run").arg("--json").output().unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["lines"], json!(["Now Loading...", "scope-ok"]), "{report}");
    assert_eq!(report["warnings"], json!([]));
    fs::write(setting, r#"{"UseScopedVariableInstruction":false}"#).unwrap();
    let output = fixture.command("check").arg("--json").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("TEXT"));
}

#[test]
fn scoped_variables_do_not_relax_dim_or_undeclared_access() {
    for script in ["#DIM I\\nINPUT", "I = 1\\nINPUT", "VARI PRIVATE\\nINPUT", "VARI 1BAD\\nINPUT"] {
        let fixture = Fixture::new("scope-invalid", "", script);
        fs::write(fixture.game().join("csv/VariableSize.csv"), "\\u{feff}I,-1\\n").unwrap();
        fs::write(fixture.game().join("setting.json"), r#"{"UseScopedVariableInstruction":true}"#).unwrap();
        let output = fixture.command("run").arg("--json").output().unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            report["outcome"] == "Error" || report["warnings"].as_array().unwrap().iter().any(|w| w["level"] == "Error"),
            "{script}: {report}"
        );
    }
}

fn read_report(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn tree(dir: &Path) -> Vec<PathBuf> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(tree(&path));
        }
        entries.push(path);
    }
    entries.sort();
    entries
}

#[test]
fn offline_playtest_isolates_save_dir_from_game_dir() {
    let fixture = Fixture::new("offline", "", r#"
PRINTBUTTON "選択", 7
PRINTL
INPUT
PRINTFORML 入力={RESULT}
SAVEGLOBAL
QUIT"#);
    let before = tree(&fixture.game());
    let report = fixture.0.join("report.json");
    assert_success(fixture.command("ai-playtest").args(["--offline", "--max-turns", "5", "--report"]).arg(&report).output().unwrap());
    let report = read_report(&report);
    assert_eq!(report["turns"], 1);
    assert_eq!(report["inputs"], json!([7]));
    assert_eq!(report["completed"], true);
    assert_eq!(report["stop_reason"], "quit");
    assert_eq!(report["errors_count"], 0);
    assert_eq!(tree(&fixture.game()), before);
}

#[test]
fn mock_script_exercises_opt_in_llm_and_replay_matches() {
    let fixture = Fixture::new("mock", "#LLM_ENABLE", r#"
LLM_CHAT "hello"
PRINTFORML %RESULTS%
LLM_JSON "json", "score:int(0..10); label:str(4)"
PRINTFORML {LLM_JSON_INT("score")}:%LLM_JSON_STR("label")%
LLM_STREAM "stream"
LLM_MEM_SEARCH "query", 1
PRINTBUTTON "選択", 7
PRINTL
INPUT
PRINTFORML 入力={RESULT}
QUIT"#);
    let before = tree(&fixture.game());
    let script = fixture.0.join("mock.json");
    let trace = fixture.0.join("trace.json");
    let recorded = fixture.0.join("recorded.json");
    let replayed = fixture.0.join("replayed.json");
    fs::write(&script, serde_json::to_vec(&json!({
        "inputs": ["7"],
        "responses": [
            {"status": "ok", "text": "回答"},
            {"status": "ok", "json": {"score": 27, "label": "abcde"}},
            {"text": "配信"},
            {"search_hits": ["記憶"]}
        ]
    })).unwrap()).unwrap();
    assert_success(fixture.command("ai-playtest").arg("--mock-script").arg(&script)
        .arg("--record").arg(&trace).arg("--report").arg(&recorded).output().unwrap());
    assert_success(fixture.command("replay").arg(&trace).arg("--report").arg(&replayed).output().unwrap());
    let recorded = read_report(&recorded);
    assert_eq!(recorded, read_report(&replayed));
    assert_eq!(recorded["stop_reason"], "quit");
    assert_eq!(recorded["async_calls"], 4);
    assert_eq!(recorded["inputs"], json!(["7"]));
    let lines = recorded["lines"].as_array().unwrap();
    assert!(lines.contains(&json!("回答")));
    assert!(lines.contains(&json!("10:abcd")));
    assert!(lines.contains(&json!("配信")));
    assert_eq!(tree(&fixture.game()), before);
}

#[test]
fn refuses_remote_endpoint_without_allow_remote() {
    let fixture = Fixture::new("remote", "", "QUIT");
    let config = fixture.0.join("llm_config.json");
    fs::write(&config, serde_json::to_vec(&json!({
        "base_url": "https://example.com/v1",
        "remote_policy": "confirm_remote",
        "enabled": true
    })).unwrap()).unwrap();
    let output = fixture.command("ai-playtest").arg("--llm-config").arg(&config).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Refusing remote endpoint"));
}

#[test]
fn mock_image_base64_registers_sprite_and_replays() {
    let fixture = Fixture::new("img", "#LLM_ENABLE", r#"
LLM_IMAGE "1boy, black hair", 10, "DEMO_SCENE"
IF RESULT != 0
    THROW LLM_IMAGE failed
ENDIF
PRINTFORML 完了:%RESULTS%
QUIT"#);
    let script = fixture.0.join("mock.json");
    let trace = fixture.0.join("trace.json");
    let recorded = fixture.0.join("recorded.json");
    let replayed = fixture.0.join("replayed.json");
    fs::write(&script, serde_json::to_vec(&json!({
        "inputs": [],
        "responses": [
            {
                "status": "ok",
                "text": "DEMO_SCENE.png",
                "image_base64": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
            }
        ]
    })).unwrap()).unwrap();
    assert_success(fixture.command("ai-playtest").arg("--mock-script").arg(&script)
        .arg("--record").arg(&trace).arg("--report").arg(&recorded).output().unwrap());
    assert_success(fixture.command("replay").arg(&trace).arg("--report").arg(&replayed).output().unwrap());
    let recorded = read_report(&recorded);
    assert_eq!(recorded, read_report(&replayed));
    assert_eq!(recorded["stop_reason"], "quit");
    assert_eq!(recorded["errors_count"], 0);
    assert!(recorded["lines"].as_array().unwrap().contains(&json!("完了:DEMO_SCENE")));
}
#[test]
fn typed_ahead_timed_input_takes_a_queued_input_before_timing_out() {
    // A queued input is typed before the timer runs out, like the native survey replays
    // (Survey TINPUTCASE01); with an empty queue TINPUT still times out to its default.
    let fixture = Fixture::new("tinput", "", "TINPUT 30000, 42\nPRINTFORML A={RESULT}\nTINPUT 30000, 43\nPRINTFORML B={RESULT}\nQUIT");
    let output = fixture.command("run").args(["--json", "--auto-wait", "--typed-ahead", "--inputs", "7"]).output().unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let lines: Vec<String> = report["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
    assert!(lines.iter().any(|l| l == "A=7"), "{report}");
    assert!(lines.iter().any(|l| l == "B=43"), "{report}");
    // Without --typed-ahead the queued input waits for the next untimed input.
    let output = fixture.command("run").args(["--json", "--auto-wait", "--inputs", "7"]).output().unwrap();
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let lines: Vec<String> = report["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
    assert!(lines.iter().any(|l| l == "A=42") && lines.iter().any(|l| l == "B=43"), "{report}");
}

#[test]
fn mock_script_executes_mem_delete_and_clear_and_replays() {
    let fixture = Fixture::new("mem-del-clear", "#LLM_ENABLE", r#"
LLM_MEM_ADD "a:1", "one"
LLM_MEM_ADD "a:2", "two"
LLM_MEM_ADD "b:1", "three"
LLM_MEM_DELETE "a:1"
PRINTFORML del={RESULT}:cnt={LLM_MEM_COUNT()}
LLM_MEM_CLEAR "a:"
PRINTFORML clr_a={RESULT}:cnt={LLM_MEM_COUNT()}
LLM_MEM_CLEAR
PRINTFORML clr_all={RESULT}:cnt={LLM_MEM_COUNT()}
QUIT"#);
    let before = tree(&fixture.game());
    let script = fixture.0.join("mock.json");
    let trace = fixture.0.join("trace.json");
    let recorded = fixture.0.join("recorded.json");
    let replayed = fixture.0.join("replayed.json");
    fs::write(&script, serde_json::to_vec(&json!({
        "inputs": [],
        "responses": []
    })).unwrap()).unwrap();
    assert_success(fixture.command("ai-playtest").arg("--mock-script").arg(&script)
        .arg("--record").arg(&trace).arg("--report").arg(&recorded).output().unwrap());
    assert_success(fixture.command("replay").arg(&trace).arg("--report").arg(&replayed).output().unwrap());
    let recorded = read_report(&recorded);
    assert_eq!(recorded, read_report(&replayed));
    assert_eq!(recorded["stop_reason"], "quit");
    assert_eq!(recorded["errors_count"], 0);
    let lines = recorded["lines"].as_array().unwrap();
    for expected in ["del=1:cnt=2", "clr_a=1:cnt=1", "clr_all=1:cnt=0"] {
        assert!(lines.contains(&json!(expected)), "{expected} missing in {lines:?}");
    }
    assert_eq!(tree(&fixture.game()), before);
}
