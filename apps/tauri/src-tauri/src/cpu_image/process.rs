//! Runs `sd-server` while there is something to draw and stops it after a while without work.

use std::{
    fs,
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use emuera_llm::{CancelToken, CpuImageClient, CpuImageConfig, LlmError};

use super::{CpuImageEngine, EngineFiles, engine_files, models_dir};

const START_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) struct Running {
    child: Child,
    port: u16,
    threads: u32,
    #[cfg(windows)]
    _job: Option<job::Job>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Keeps the engine running while a picture is drawn; the idle countdown starts when it is dropped.
pub struct EngineLease {
    engine: Arc<CpuImageEngine>,
    client: CpuImageClient,
    idle: Duration,
}

impl EngineLease {
    pub fn client(&self) -> &CpuImageClient {
        &self.client
    }
}

struct Active(Arc<CpuImageEngine>);

impl Drop for Active {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Drop for EngineLease {
    fn drop(&mut self) {
        if self.engine.active.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        let generation = self.engine.generation.load(Ordering::SeqCst);
        let (engine, idle) = (Arc::clone(&self.engine), self.idle);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                tokio::time::sleep(idle).await;
                let _starting = engine.starting.lock().await;
                if engine.active.load(Ordering::SeqCst) == 0 && engine.generation.load(Ordering::SeqCst) == generation {
                    engine.shutdown();
                }
            });
        }
    }
}

fn thread_count(configured: u32) -> u32 {
    if configured > 0 {
        return configured;
    }
    std::thread::available_parallelism().map_or(4, |n| u32::try_from(n.get()).unwrap_or(4))
}

/// The engine writes its reasons as `[E] message --- file:line`.
fn last_error(log: &str) -> Option<String> {
    log.lines().rev().find_map(|line| line.trim().strip_prefix("[E]"))
        .map(|line| line.rsplit_once(" --- ").map_or(line, |(message, _)| message).trim().chars().take(300).collect())
}

fn spawn(root: &Path, files: &EngineFiles, port: u16, threads: u32) -> std::io::Result<Child> {
    let executable = files.executable_path(root);
    let models = models_dir(root);
    let log = fs::File::create(root.join("engine.log"))?;
    // Drawing takes every core for seconds: give way to the game and to everything else.
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        let mut command = Command::new(&executable);
        command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("nice");
        command.args(["-n", "5"]).arg(&executable);
        command
    };
    command
        .args(["--listen-ip", "127.0.0.1", "--listen-port", &port.to_string(), "-t", &threads.to_string()])
        .args(["--mmap", "--attn-type", "flash"])
        .arg("--diffusion-model").arg(models.join("anima-q4.gguf"))
        .arg("--llm").arg(models.join("qwen3-q4.gguf"))
        .arg("--vae").arg(models.join("vae.safetensors"))
        .arg("--taesd").arg(models.join("taew.safetensors"))
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
}

impl CpuImageEngine {
    fn alive_port(&self, threads: u32) -> Option<(u16, bool)> {
        let mut slot = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let running = slot.as_mut()?;
        if !matches!(running.child.try_wait(), Ok(None)) {
            *slot = None;
            return None;
        }
        Some((running.port, running.threads == threads))
    }

    pub fn is_running(&self) -> bool {
        let mut slot = self.running.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_mut().is_some_and(|running| matches!(running.child.try_wait(), Ok(None)))
    }

    /// Stops the engine at once and frees its memory.
    pub fn shutdown(&self) {
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(running);
    }

    /// Has the engine running with these settings. `starting` is called when it must be started.
    pub async fn acquire(
        self: &Arc<Self>, config: &CpuImageConfig, cancel: &CancelToken, starting: impl FnOnce(),
    ) -> Result<EngineLease, LlmError> {
        let files = engine_files();
        let (Some(files), Some(root)) = (files, self.root()) else {
            return Err(LlmError::InvalidConfig("この環境では CPU 画像生成を使えません".into()));
        };
        if files.missing_bytes(&root) > 0 {
            return Err(LlmError::InvalidConfig(
                "CPU 画像生成エンジンが未導入です。画像生成設定の「エンジンを導入」から導入してください".into(),
            ));
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.active.fetch_add(1, Ordering::SeqCst);
        let active = Active(Arc::clone(self));
        let _starting = tokio::select! {
            () = cancel.cancelled() => return Err(LlmError::Cancelled),
            guard = self.starting.lock() => guard,
        };
        let threads = thread_count(config.threads);
        let port = match self.alive_port(threads) {
            // Another picture is being drawn: do not stop it over a changed setting.
            Some((port, same)) if same || self.active.load(Ordering::SeqCst) > 1 => port,
            _ => {
                self.shutdown();
                starting();
                self.start(&root, &files, threads, cancel).await?
            }
        };
        let client = CpuImageClient::new(port)?;
        std::mem::forget(active); // The lease counts from here on.
        Ok(EngineLease {
            engine: Arc::clone(self), client, idle: Duration::from_secs(u64::from(config.idle_minutes) * 60),
        })
    }

    async fn start(&self, root: &Path, files: &EngineFiles, threads: u32, cancel: &CancelToken) -> Result<u16, LlmError> {
        let failed = |detail: String| LlmError::Api { status: 500, message: format!("CPU 画像生成エンジンを起動できませんでした: {detail}") };
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| failed(e.to_string()))?.port();
        let child = spawn(root, files, port, threads).map_err(|e| failed(e.to_string()))?;
        #[cfg(windows)]
        let job = job::Job::kill_with_us(&child);
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running {
            child, port, threads,
            #[cfg(windows)]
            _job: job,
        });
        let client = CpuImageClient::new(port)?;
        let started = Instant::now();
        loop {
            if self.alive_port(threads).is_none() {
                let log = fs::read(root.join("engine.log")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                return Err(failed(last_error(&log).unwrap_or_else(|| "すぐに終了しました".into())));
            }
            let ready = tokio::select! {
                () = cancel.cancelled() => { self.shutdown(); return Err(LlmError::Cancelled); }
                ready = client.is_ready() => ready,
            };
            if ready {
                return Ok(port);
            }
            if started.elapsed() > START_TIMEOUT {
                self.shutdown();
                return Err(failed("応答がありません".into()));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Ties the engine to this process, so that it cannot outlive a crash of the application.
#[cfg(windows)]
mod job {
    use std::{ffi::c_void, os::windows::io::AsRawHandle, process::Child};

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimits {
        process_time: i64,
        job_time: i64,
        flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_processes: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io_counters: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, length: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    pub struct Job(*mut c_void);

    // SAFETY: a job handle may be used and closed from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn kill_with_us(child: &Child) -> Option<Self> {
            // SAFETY: the structures match the Win32 definitions and outlive the calls; the handle is
            // checked for null and closed once, by `Drop`.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let job = Self(handle);
                let limits = ExtendedLimits {
                    basic: BasicLimits { flags: KILL_ON_JOB_CLOSE, ..Default::default() },
                    ..Default::default()
                };
                let size = size_of::<ExtendedLimits>() as u32;
                let ok = SetInformationJobObject(handle, EXTENDED_LIMIT_INFORMATION, (&raw const limits).cast(), size) != 0
                    && AssignProcessToJobObject(handle, child.as_raw_handle().cast()) != 0;
                ok.then_some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateJobObjectW and is closed only here.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_errors_are_cut_down_to_the_message() {
        let log = "[I] ok --- a.cpp:1\n[E] cannot open 'x.gguf' --- loader.cpp:20\n[I] bye --- a.cpp:2";
        assert_eq!(last_error(log).as_deref(), Some("cannot open 'x.gguf'"));
        assert_eq!(last_error("[I] fine"), None);
    }

    #[test]
    fn automatic_thread_count_uses_every_processor() {
        assert_eq!(thread_count(6), 6);
        assert_eq!(thread_count(0) as usize, std::thread::available_parallelism().unwrap().get());
    }
}
