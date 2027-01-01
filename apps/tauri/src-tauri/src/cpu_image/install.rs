//! Downloads the engine and its models. Every file is pinned by SHA-256 and put in place only
//! after it matches; an interrupted download resumes where it stopped.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use emuera_llm::CancelToken;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::models_dir;

pub const INSTALL_CANCELLED: &str = "CPU 画像生成エンジンの導入を中止しました";
const EMIT_BYTES: u64 = 2 * 1024 * 1024;
const ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Serialize)]
pub struct CpuImageInstallProgress {
    /// `downloading`, `verifying`, `extracting` or `done`.
    pub stage: String,
    pub file: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    pub url: String,
}

impl Asset {
    fn new(name: &str, bytes: u64, sha256: &str, url: &str) -> Self {
        Self { name: name.into(), bytes, sha256: sha256.into(), url: url.into() }
    }
}

#[derive(Debug, Clone)]
pub struct EngineFiles {
    pub archive: Asset,
    /// Folder of this engine release, so that an update never mixes two of them.
    pub folder: String,
    pub executable: String,
    pub models: Vec<Asset>,
}

fn models() -> Vec<Asset> {
    // Same four base files, by hash, as anima-cpu v1.5.1 (normal mode).
    vec![
        Asset::new("anima-q4.gguf", 1_384_407_168, "709fceeec6b4f0eb155330c83fd2539406e86c01e431407276a1f31095484782",
            "https://huggingface.co/vanes430/Anima-Turbo-V1.1-GGUF/resolve/main/anima-turbo-v1.1-Q4_K_M.gguf"),
        Asset::new("qwen3-q4.gguf", 383_270_080, "7ba759e9ce54b7d059d19a64aa6f6365ac07cc522fdd33c34ccec4487f37b798",
            "https://huggingface.co/mradermacher/Qwen3-0.6B-Base-GGUF/resolve/main/Qwen3-0.6B-Base.Q4_K_S.gguf"),
        Asset::new("vae.safetensors", 253_806_246, "a70580f0213e67967ee9c95f05bb400e8fb08307e017a924bf3441223e023d1f",
            "https://huggingface.co/Comfy-Org/Qwen-Image/resolve/main/split_files/vae/qwen_image_vae.safetensors"),
        Asset::new("taew.safetensors", 22_642_902, "04766eac0221b5390b985ae3fdcca652cbb4b1e8b82b28ea7ff89dfad1b1a93f",
            "https://raw.githubusercontent.com/madebyollin/taehv/0ad83bb8fdc48e9e94138704e939d500a3b43660/safetensors/taew2_1.safetensors"),
    ]
}

/// The engine for this OS and CPU, if one is published.
pub fn engine_files() -> Option<EngineFiles> {
    let (archive, folder, executable) = if cfg!(all(windows, target_arch = "x86_64")) {
        (Asset::new("engine.zip", 21_088_491, "3e33a8c40f7527dcf2a9e0942f44df200529badc1ba7e747c3bc023dcd7e4be0",
            "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1352-400a530/sd-master-400a530-bin-win-cpu-x64.zip"),
            "engine-master-1352-400a530", "sd-server.exe")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        (Asset::new("engine.zip", 38_850_654, "249635ad680c4ad67fff10f1f07cfd9bd9acf2016a4304ad6549407ea12e60a6",
            "https://github.com/sepiablue-ai/stable-diffusion.cpp/releases/download/anima-lowmem-9/sd-anima-lowmem-9-bin-Linux-Ubuntu-24.04-x86_64.zip"),
            "engine-anima-lowmem-9", "sd-server")
    } else {
        return None;
    };
    Some(EngineFiles { archive, folder: folder.into(), executable: executable.into(), models: models() })
}

fn has_size(path: &Path, bytes: u64) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == bytes)
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

impl EngineFiles {
    pub fn executable_path(&self, root: &Path) -> PathBuf {
        root.join(&self.folder).join(&self.executable)
    }

    pub fn total_bytes(&self) -> u64 {
        self.archive.bytes + self.models.iter().map(|m| m.bytes).sum::<u64>()
    }

    pub fn missing_bytes(&self, root: &Path) -> u64 {
        let engine = if self.executable_path(root).is_file() { 0 } else { self.archive.bytes };
        let models = models_dir(root);
        engine + self.models.iter().filter(|m| !has_size(&models.join(&m.name), m.bytes)).map(|m| m.bytes).sum::<u64>()
    }

    pub(super) fn remove(&self, root: &Path) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("CPU 画像生成エンジンを削除できませんでした: {e}");
        let gone = |result: std::io::Result<()>| match result {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(e)),
            _ => Ok(()),
        };
        gone(fs::remove_dir_all(root.join(&self.folder)))?;
        let models = models_dir(root);
        for model in &self.models {
            let path = models.join(&model.name);
            gone(fs::remove_file(part_path(&path)))?;
            gone(fs::remove_file(path))?;
        }
        let archive = root.join(&self.archive.name);
        gone(fs::remove_file(part_path(&archive)))?;
        gone(fs::remove_file(archive))?;
        gone(fs::remove_file(root.join("engine.log")))?;
        // Only when empty: anything else in there is not ours.
        let _ = fs::remove_dir(models);
        let _ = fs::remove_dir(root);
        Ok(())
    }
}

fn is_allowed(url: &reqwest::Url) -> bool {
    url.scheme() == "https" || (cfg!(test) && url.host_str() == Some("127.0.0.1"))
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("emuera-rs")
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 10 {
                attempt.error("too many redirects")
            } else if is_allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("redirect to a URL without HTTPS")
            }
        }))
        .build()
        .map_err(|e| e.to_string())
}

/// An error, and whether trying again can help.
struct Failure(String, bool);

struct Progress<'a> {
    emit: &'a (dyn Fn(CpuImageInstallProgress) + Send + Sync),
    done: u64,
    total: u64,
}

impl Progress<'_> {
    fn report(&self, stage: &str, file: &str, current: u64) {
        (self.emit)(CpuImageInstallProgress {
            stage: stage.into(), file: file.into(), downloaded_bytes: self.done + current, total_bytes: self.total,
        });
    }
}

fn hash_existing(path: &Path) -> std::io::Result<(Sha256, u64)> {
    let mut hasher = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buffer = vec![0; 1024 * 1024];
    let mut length = 0;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 { return Ok((hasher, length)); }
        hasher.update(&buffer[..n]);
        length += n as u64;
    }
}

async fn download_once(
    http: &reqwest::Client, asset: &Asset, target: &Path, cancel: &CancelToken, progress: &Progress<'_>,
) -> Result<(), Failure> {
    let part = part_path(target);
    let write_error = |e: std::io::Error| Failure(format!("{} を保存できませんでした（空き容量を確認してください）: {e}", asset.name), false);
    let cancelled = || Failure(INSTALL_CANCELLED.into(), false);
    let url = reqwest::Url::parse(&asset.url).ok().filter(is_allowed)
        .ok_or_else(|| Failure("ダウンロード URL が不正です".into(), false))?;

    let part_for_hash = part.clone();
    let (mut hasher, mut have) = tokio::task::spawn_blocking(move || hash_existing(&part_for_hash)).await
        .ok().and_then(Result::ok).unwrap_or_default();
    if have > asset.bytes {
        (hasher, have) = Default::default();
    }
    if have < asset.bytes {
        let mut request = http.get(url);
        if have > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let network = |e: reqwest::Error| Failure(format!("{} をダウンロードできませんでした: {}", asset.name, e.without_url()), true);
        let mut response = tokio::select! {
            () = cancel.cancelled() => return Err(cancelled()),
            result = request.send() => result.map_err(network)?,
        };
        let status = response.status();
        if !status.is_success() {
            return Err(Failure(format!("{} をダウンロードできませんでした (HTTP {})", asset.name, status.as_u16()),
                status.is_server_error() || status.as_u16() == 429));
        }
        let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
        if have > 0 && !resumed {
            // The server sent the whole file again.
            (hasher, have) = Default::default();
        }
        let mut out = fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed)
            .open(&part).map_err(write_error)?;
        let mut next_emit = have;
        loop {
            let chunk = tokio::select! {
                () = cancel.cancelled() => return Err(cancelled()),
                result = response.chunk() => result.map_err(network)?,
            };
            let Some(chunk) = chunk else { break };
            have += chunk.len() as u64;
            if have > asset.bytes {
                drop(out);
                let _ = fs::remove_file(&part);
                return Err(Failure(format!("{} の大きさが想定と違います", asset.name), false));
            }
            out.write_all(&chunk).map_err(write_error)?;
            hasher.update(&chunk);
            if have >= next_emit {
                next_emit = have + EMIT_BYTES;
                progress.report("downloading", &asset.name, have);
            }
        }
        out.sync_all().map_err(write_error)?;
        if have < asset.bytes {
            return Err(Failure(format!("{} のダウンロードが途中で切れました", asset.name), true));
        }
    }
    progress.report("verifying", &asset.name, have);
    if format!("{:x}", hasher.finalize()) != asset.sha256 {
        let _ = fs::remove_file(&part);
        return Err(Failure(format!("{} の SHA-256 が一致しないため、導入を中止しました", asset.name), false));
    }
    fs::rename(&part, target).map_err(write_error)
}

async fn download(
    http: &reqwest::Client, asset: &Asset, target: &Path, cancel: &CancelToken, progress: &Progress<'_>,
) -> Result<(), String> {
    let mut attempt = 1;
    loop {
        match download_once(http, asset, target, cancel, progress).await {
            Ok(()) => return Ok(()),
            Err(Failure(_, true)) if attempt < ATTEMPTS => {
                tokio::select! {
                    () = cancel.cancelled() => return Err(INSTALL_CANCELLED.into()),
                    () = tokio::time::sleep(Duration::from_secs(u64::from(attempt))) => {}
                }
                attempt += 1;
            }
            Err(Failure(message, _)) => return Err(message),
        }
    }
}

fn extract_engine(archive: &Path, root: &Path, files: &EngineFiles) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("CPU 画像生成エンジンを展開できませんでした: {e}");
    let entries = crate::updater::extract_release_zip(&fs::read(archive).map_err(failed)?)?;
    let staging = root.join(format!("{}.new", files.folder));
    let _ = fs::remove_dir_all(&staging);
    for (name, bytes) in entries {
        let path = staging.join(&name);
        fs::create_dir_all(path.parent().unwrap_or(&staging)).map_err(failed)?;
        fs::write(&path, bytes).map_err(failed)?;
        #[cfg(unix)]
        if name == files.executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(failed)?;
        }
    }
    if !staging.join(&files.executable).is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err("CPU 画像生成エンジンの中に実行ファイルがありません".into());
    }
    let target = root.join(&files.folder);
    let _ = fs::remove_dir_all(&target);
    fs::rename(&staging, &target).map_err(failed)
}

pub(super) async fn install(
    root: &Path, files: &EngineFiles, cancel: &CancelToken, emit: &(dyn Fn(CpuImageInstallProgress) + Send + Sync),
) -> Result<(), String> {
    let models = models_dir(root);
    fs::create_dir_all(&models).map_err(|e| format!("保存先フォルダを作成できませんでした: {e}"))?;
    let http = http_client()?;
    let mut progress = Progress { emit, done: files.total_bytes() - files.missing_bytes(root), total: files.total_bytes() };
    if !files.executable_path(root).is_file() {
        let archive = root.join(&files.archive.name);
        download(&http, &files.archive, &archive, cancel, &progress).await?;
        progress.report("extracting", &files.archive.name, files.archive.bytes);
        let (path, dir, spec) = (archive.clone(), root.to_owned(), files.clone());
        tokio::task::spawn_blocking(move || extract_engine(&path, &dir, &spec)).await.map_err(|e| e.to_string())??;
        let _ = fs::remove_file(archive);
        progress.done += files.archive.bytes;
    }
    for model in &files.models {
        let target = models.join(&model.name);
        if !has_size(&target, model.bytes) {
            download(&http, model, &target, cancel, &progress).await?;
            progress.done += model.bytes;
        }
    }
    progress.report("done", "", 0);
    Ok(())
}
