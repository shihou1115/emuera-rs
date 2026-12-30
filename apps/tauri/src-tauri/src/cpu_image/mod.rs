//! The CPU image engine on this computer: installing stable-diffusion.cpp's `sd-server` with the
//! Anima models, and running it only while there is something to draw.

mod install;
mod process;

pub use install::{Asset, CpuImageInstallProgress, EngineFiles, INSTALL_CANCELLED, engine_files};
pub use process::EngineLease;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicUsize},
};

use emuera_llm::{CancelToken, ComfyUiConfig};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct CpuImageStatus {
    /// False where no engine build is published for this OS / CPU.
    pub supported: bool,
    pub installed: bool,
    pub installing: bool,
    pub running: bool,
    pub total_bytes: u64,
    pub missing_bytes: u64,
    /// Something is on disk, if only a part of a download.
    pub has_files: bool,
    pub dir: Option<String>,
}

#[derive(Default)]
pub struct CpuImageEngine {
    root: Mutex<Option<PathBuf>>,
    installing: Mutex<Option<CancelToken>>,
    running: Mutex<Option<process::Running>>,
    /// Serialises starting and replacing the process.
    starting: tokio::sync::Mutex<()>,
    active: AtomicUsize,
    generation: AtomicUsize,
}

impl CpuImageEngine {
    pub fn set_root(&self, root: Option<PathBuf>) {
        *self.root.lock().unwrap_or_else(|e| e.into_inner()) = root;
    }

    fn root(&self) -> Option<PathBuf> {
        self.root.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn status(&self) -> CpuImageStatus {
        let files = engine_files();
        let root = self.root();
        let total_bytes = files.as_ref().map_or(0, EngineFiles::total_bytes);
        let missing_bytes = match (&files, &root) {
            (Some(files), Some(root)) => files.missing_bytes(root),
            _ => total_bytes,
        };
        CpuImageStatus {
            supported: files.is_some(),
            installed: files.is_some() && root.is_some() && missing_bytes == 0,
            installing: self.installing.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
            running: self.is_running(),
            total_bytes,
            missing_bytes,
            has_files: root.as_ref().is_some_and(|dir| dir.is_dir()),
            dir: root.map(|dir| dir.to_string_lossy().into_owned()),
        }
    }

    /// Whether pictures can be drawn with these settings, for `LLM_IMAGE_READY()`.
    pub fn image_ready(&self, config: &ComfyUiConfig) -> bool {
        config.enabled && (!config.uses_cpu() || self.status().installed)
    }

    pub async fn install(&self, emit: impl Fn(CpuImageInstallProgress) + Send + Sync) -> Result<(), String> {
        let files = engine_files().ok_or("この OS / CPU 向けの CPU 画像生成エンジンはありません")?;
        self.install_files(&files, emit).await
    }

    pub async fn install_files(&self, files: &EngineFiles, emit: impl Fn(CpuImageInstallProgress) + Send + Sync) -> Result<(), String> {
        let root = self.root().ok_or("CPU 画像生成エンジンの保存先を特定できません")?;
        let token = CancelToken::default();
        {
            let mut slot = self.installing.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                return Err("CPU 画像生成エンジンはすでに導入中です".into());
            }
            *slot = Some(token.clone());
        }
        let _guard = InstallGuard(self);
        install::install(&root, files, &token, &emit).await
    }

    pub fn cancel_install(&self) -> bool {
        let slot = self.installing.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref().inspect(|token| token.cancel()).is_some()
    }

    /// Stops the engine and deletes what [`Self::install`] put in place, nothing else.
    pub async fn remove(&self) -> Result<(), String> {
        if self.installing.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Err("CPU 画像生成エンジンの導入中は削除できません".into());
        }
        let _starting = self.starting.lock().await;
        self.shutdown();
        match (engine_files(), self.root()) {
            (Some(files), Some(root)) => files.remove(&root),
            _ => Ok(()),
        }
    }
}

struct InstallGuard<'a>(&'a CpuImageEngine);

impl Drop for InstallGuard<'_> {
    fn drop(&mut self) {
        *self.0.installing.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub type SharedCpuImageEngine = Arc<CpuImageEngine>;

fn models_dir(root: &Path) -> PathBuf {
    root.join("models")
}

#[cfg(test)]
mod tests;
