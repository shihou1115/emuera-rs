use std::{fs, io::{Read, Write}, net::TcpListener, path::PathBuf, sync::Mutex as StdMutex, sync::atomic::{AtomicU32, Ordering}};

use sha2::{Digest, Sha256};

use super::*;

fn temp_root(tag: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("emuera-cpu-image-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Serves `/name` with Range support; every request line and Range header is recorded.
fn serve(files: Vec<(&'static str, Vec<u8>)>) -> (String, Arc<StdMutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut raw = Vec::new();
            let mut buffer = [0; 1024];
            while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buffer).unwrap_or(0);
                if n == 0 { break; }
                raw.extend_from_slice(&buffer[..n]);
            }
            let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
            let name = text.split_whitespace().nth(1).unwrap_or_default().trim_start_matches('/').to_owned();
            let from = text.lines().find_map(|l| l.strip_prefix("range: bytes=")?.trim_end_matches('-').parse::<usize>().ok());
            log.lock().unwrap().push(format!("{name}@{}", from.unwrap_or(0)));
            let Some((_, body)) = files.iter().find(|(n, _)| *n == name) else {
                let _ = stream.write_all(b"HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            };
            let (status, body) = from.map_or((200, &body[..]), |from| (206, &body[from..]));
            let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(body);
        }
    });
    (base, seen)
}

fn asset(base: &str, name: &str, bytes: &[u8]) -> Asset {
    Asset { name: name.into(), bytes: bytes.len() as u64, sha256: format!("{:x}", Sha256::digest(bytes)), url: format!("{base}/{name}") }
}

fn engine_zip() -> Vec<u8> {
    crate::updater::tests::build_test_zip(&[("sd-server", b"engine", false), ("lib.dll", b"library", false)])
}

fn engine_at(root: &std::path::Path) -> CpuImageEngine {
    let engine = CpuImageEngine::default();
    engine.set_root(Some(root.to_owned()));
    engine
}

#[tokio::test]
async fn installs_verifies_resumes_and_removes_only_its_own_files() {
    let (zip, model) = (engine_zip(), b"0123456789".to_vec());
    let (base, seen) = serve(vec![("engine.zip", zip.clone()), ("model.gguf", model.clone())]);
    let files = EngineFiles {
        archive: asset(&base, "engine.zip", &zip), folder: "engine-1".into(), executable: "sd-server".into(),
        models: vec![asset(&base, "model.gguf", &model)],
    };
    let root = temp_root("install");
    fs::create_dir_all(root.join("models")).unwrap();
    fs::write(root.join("models/model.gguf.part"), b"0123").unwrap();
    fs::write(root.join("models/mine.gguf"), b"user file").unwrap();
    let engine = engine_at(&root);
    assert_eq!(files.missing_bytes(&root), files.total_bytes());

    let events = StdMutex::new(Vec::new());
    engine.install_files(&files, |e| events.lock().unwrap().push((e.stage, e.downloaded_bytes))).await.unwrap();
    assert_eq!(files.missing_bytes(&root), 0);
    assert_eq!(fs::read(root.join("models/model.gguf")).unwrap(), model);
    assert_eq!(fs::read(root.join("engine-1/lib.dll")).unwrap(), b"library");
    assert_eq!(*seen.lock().unwrap(), ["engine.zip@0", "model.gguf@4"], "the partial model is resumed");
    assert_eq!(events.lock().unwrap().last(), Some(&("done".to_owned(), files.total_bytes())));

    engine.install_files(&files, |_| {}).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 2, "nothing is downloaded twice");

    files.remove(&root).unwrap();
    assert!(!root.join("engine-1").exists() && !root.join("models/model.gguf").exists());
    assert_eq!(fs::read(root.join("models/mine.gguf")).unwrap(), b"user file");
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_file_with_the_wrong_hash_is_never_put_in_place() {
    let zip = engine_zip();
    let (base, _) = serve(vec![("engine.zip", zip.clone()), ("model.gguf", b"tampered!!".to_vec())]);
    let mut model = asset(&base, "model.gguf", b"tampered!!");
    model.sha256 = format!("{:x}", Sha256::digest(b"the real one"));
    let files = EngineFiles { archive: asset(&base, "engine.zip", &zip), folder: "e".into(), executable: "sd-server".into(), models: vec![model] };
    let root = temp_root("hash");
    let error = engine_at(&root).install_files(&files, |_| {}).await.unwrap_err();
    assert!(error.contains("SHA-256"), "{error}");
    assert!(!root.join("models/model.gguf").exists() && !root.join("models/model.gguf.part").exists());
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn cancelling_keeps_the_partial_file_and_allows_another_try() {
    let zip = engine_zip();
    let (base, _) = serve(vec![("engine.zip", zip.clone())]);
    let files = EngineFiles { archive: asset(&base, "engine.zip", &zip), folder: "e".into(), executable: "sd-server".into(), models: vec![asset(&base, "gone", b"x")] };
    let root = temp_root("cancel");
    let engine = engine_at(&root);
    let error = engine.install_files(&files, |e| if e.stage == "extracting" { assert!(engine.cancel_install()); }).await.unwrap_err();
    assert_eq!(error, INSTALL_CANCELLED);
    assert!(!engine.status().installing && !engine.cancel_install());
    let error = engine.install_files(&files, |_| {}).await.unwrap_err();
    assert!(error.contains("404"), "{error}");
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn drawing_without_the_engine_asks_to_install_it() {
    let root = temp_root("missing");
    let engine = Arc::new(engine_at(&root));
    let config = ComfyUiConfig { enabled: true, engine: Some(emuera_llm::ImageEngine::Cpu), ..Default::default() };
    assert!(!engine.image_ready(&config));
    assert!(engine.image_ready(&ComfyUiConfig { enabled: true, ..Default::default() }), "ComfyUI does not need it");
    let error = engine.acquire(&config.cpu, &CancelToken::default(), || panic!("must not start")).await.err().unwrap();
    assert!(matches!(error, emuera_llm::LlmError::InvalidConfig(_)), "{error}");
}

/// Draws with the real engine: `EMUERA_CPU_IMAGE_DIR` names a folder it is installed in.
#[tokio::test]
#[ignore = "needs the installed engine and about 20 s of every core"]
async fn draws_with_the_real_engine_and_stops_it() {
    let root = PathBuf::from(std::env::var("EMUERA_CPU_IMAGE_DIR").expect("EMUERA_CPU_IMAGE_DIR"));
    let engine = Arc::new(engine_at(&root));
    let mut config = ComfyUiConfig { enabled: true, engine: Some(emuera_llm::ImageEngine::Cpu), ..Default::default() };
    config.cpu.idle_minutes = 0;
    assert!(engine.image_ready(&config));
    let token = CancelToken::default();
    let lease = engine.acquire(&config.cpu, &token, || {}).await.unwrap();
    let request = emuera_llm::ComfyGenerateRequest { prompt: "1girl, solo, upper body".into(), seed: Some(1), steps: Some(1), ..Default::default() };
    let mut steps = Vec::new();
    let image = lease.client().generate(&config, &request, Some(&token), |p| steps.extend(p.step)).await.unwrap();
    assert!(image.bytes.starts_with(b"\x89PNG") && image.seed == 1);
    let again = engine.acquire(&config.cpu, &token, || panic!("the engine is still running")).await.unwrap();
    drop(lease);
    assert!(engine.is_running(), "another lease keeps it");
    drop(again);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(!engine.is_running(), "stopped when idle");
    assert!(steps.contains(&1) || steps.is_empty(), "{steps:?}");
}
