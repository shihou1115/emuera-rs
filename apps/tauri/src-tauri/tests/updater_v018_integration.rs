#![cfg(windows)]

use emuera_tauri::updater::{
    UpdaterClient, UpdaterState, apply_update_with, check_for_updates_with, cleanup_old_update_files_in,
};
use sha2::{Digest, Sha256};
use std::{fs, path::{Path, PathBuf}, process::Command, sync::Mutex, time::{SystemTime, UNIX_EPOCH}};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, net::TcpListener};

const NAME: &str = "emuera-rs-v0.1.8-windows-x64.zip";
const ROOT_FILES: [&str; 8] = ["emuera-rs.exe", "emuera-cli.exe", "README.md", "README.ja.md", "LICENSE", "LLM_GUIDE.md", "COMFYUI_GUIDE.md", "CPU_IMAGE_GUIDE.md"];

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn package(work: &Path, repo: &Path) -> Vec<u8> {
    for name in ["emuera-tauri.exe", "emuera-cli.exe"] {
        fs::write(work.join(name), format!("MZ-v018-{name}")).unwrap();
    }
    let output = Command::new("python").current_dir(repo).env_remove("GITHUB_OUTPUT")
        .args(["scripts/package-release.py", "package", "--platform", "windows", "--tag", "v0.1.8", "--bin-dir"])
        .arg(work).arg("--out-dir").arg(work).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stage = work.join(NAME.trim_end_matches(".zip"));
    assert!(stage.join("examples/llm-demo/ERB/SYSTEM.ERB").is_file());
    assert!(!stage.join("emuera-tauri.exe").exists());
    fs::read(work.join(NAME)).unwrap()
}

#[tokio::test]
async fn package_release_v017_to_v018() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
    let work = Fixture(repo.join("target").join(format!("updater-v018-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir_all(&work.0).unwrap();
    let zip = package(&work.0, &repo);
    let install = work.0.join("install");
    fs::create_dir(&install).unwrap();
    for name in ROOT_FILES { fs::write(install.join(name), b"MZ-v017").unwrap(); }
    let exe = install.join(ROOT_FILES[0]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let client = UpdaterClient::for_test_loopback(format!("{base}/latest")).unwrap();
    let server = tokio::spawn(async move {
        let digest = format!("{:x}", Sha256::digest(&zip));
        for (path, status, body) in [
            ("/latest", 200, release(&base, &"0".repeat(64), zip.len())),
            ("/zip", 200, zip.clone()),
            ("/latest", 200, release(&base, &digest, zip.len())),
            ("/zip", 503, vec![]), ("/zip", 503, vec![]), ("/zip", 503, vec![]),
            ("/zip", 503, vec![]), ("/zip", 200, zip),
        ] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut input = BufReader::new(&mut socket);
            let mut line = String::new();
            input.read_line(&mut line).await.unwrap();
            assert_eq!(line.split_whitespace().nth(1), Some(path));
            loop {
                line.clear();
                assert!(input.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" { break; }
            }
            let header = format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    let state = UpdaterState::default();
    let check = || check_for_updates_with(&client, &state, "0.1.7", &exe);
    let apply = || apply_update_with(&client, &state, "v0.1.8", &exe, |_| {});
    check().await.unwrap();
    assert!(apply().await.unwrap_err().contains("SHA-256"));
    assert_eq!(fs::read(&exe).unwrap(), b"MZ-v017");
    assert!(apply().await.unwrap_err().contains("検証済みの更新情報がありません"));
    let info = check().await.unwrap();
    assert!(info.update_available && info.can_self_update);
    assert_eq!(info.asset_name.as_deref(), Some(NAME));
    assert!(apply().await.unwrap_err().starts_with("[retryable] "));
    let events = Mutex::new(Vec::new());
    let result = apply_update_with(&client, &state, "v0.1.8", &exe, |event| events.lock().unwrap().push(event)).await.unwrap();
    assert_eq!(result.updated_version, "0.1.8");
    let events = events.into_inner().unwrap();
    let mut stages = events.iter().map(|e| e.stage.as_str());
    for stage in ["downloading", "verifying", "verified", "extracting", "applying"] {
        assert!(stages.any(|s| s == stage));
    }
    assert!(events.iter().any(|e| e.stage == "downloading" && e.downloaded_bytes > 0 && Some(e.downloaded_bytes) == e.total_bytes));
    let stage = work.0.join(NAME.trim_end_matches(".zip"));
    for name in ROOT_FILES {
        assert_eq!(fs::read(install.join(name)).unwrap(), fs::read(stage.join(name)).unwrap());
        assert_eq!(fs::read(install.join(format!("{name}.old"))).unwrap(), b"MZ-v017");
    }
    let leftover = install.join(".emuera-update-staging-leftover");
    fs::create_dir(&leftover).unwrap();
    fs::write(leftover.join("partial.zip"), b"partial").unwrap();
    cleanup_old_update_files_in(&exe);
    assert!(!leftover.exists());
    for name in ROOT_FILES { assert!(!install.join(format!("{name}.old")).exists()); }
    assert_eq!(fs::read(&exe).unwrap(), b"MZ-v018-emuera-tauri.exe");
    server.await.unwrap();
}

fn release(base: &str, digest: &str, size: usize) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"tag_name":"v0.1.8", "assets":[{
        "name":NAME, "browser_download_url":format!("{base}/zip"), "size":size, "digest":format!("sha256:{digest}")
    }]})).unwrap()
}
