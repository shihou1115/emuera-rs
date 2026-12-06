use super::CapturedConsole;
use emuera_core::{Sfmt19937, Warning};
use emuera_runtime::{
    AsyncLlmResponse, ButtonValue, HeadlessConsole, InputRequest, InputResponse, InputType,
    Process, RunOutcome, RuntimeGame,
};
use serde::Serialize;
use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const DEFAULT_RUNS: usize = 3;
const DEFAULT_STEPS: u64 = 50;
const DEFAULT_MAX_STEPS: u64 = 1_000_000;

pub(super) fn usage() {
    println!(
        "  emuera-cli bench <game_dir> [--runs <n>] [--steps <n>] [--max-steps <n>] [--json]"
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BenchOptions {
    pub game_dir: PathBuf,
    pub runs: usize,
    pub steps: u64,
    pub max_steps: u64,
    pub json: bool,
}

impl BenchOptions {
    pub(crate) fn parse(args: &[String]) -> Result<Option<Self>, String> {
        let mut options = Self {
            game_dir: PathBuf::new(),
            runs: DEFAULT_RUNS,
            steps: DEFAULT_STEPS,
            max_steps: DEFAULT_MAX_STEPS,
            json: false,
        };
        let mut iter = args.iter().map(String::as_str);
        let mut game_dir = None;

        while let Some(arg) = iter.next() {
            match arg {
                "-h" | "--help" => return Ok(None),
                "--json" => options.json = true,
                "--runs" | "--steps" | "--max-steps" => {
                    let value = iter
                        .next()
                        .ok_or_else(|| format!("Missing value for {arg}"))?;
                    match arg {
                        "--runs" => {
                            let parsed: usize = value
                                .parse()
                                .map_err(|_| format!("Invalid value for --runs: {value}"))?;
                            if parsed == 0 {
                                return Err("--runs must be at least 1".to_owned());
                            }
                            options.runs = parsed;
                        }
                        "--steps" => {
                            options.steps = value
                                .parse()
                                .map_err(|_| format!("Invalid value for --steps: {value}"))?;
                        }
                        "--max-steps" => {
                            let parsed: u64 = value
                                .parse()
                                .map_err(|_| format!("Invalid value for --max-steps: {value}"))?;
                            if parsed == 0 {
                                return Err("--max-steps must be at least 1".to_owned());
                            }
                            options.max_steps = parsed;
                        }
                        _ => unreachable!(),
                    }
                }
                flag if flag.starts_with('-') => return Err(format!("Unknown flag: {flag}")),
                path if game_dir.is_none() => {
                    game_dir = Some(emuera_core::resolve_game_dir(Path::new(path)));
                }
                other => return Err(format!("Unexpected argument: {other}")),
            }
        }

        options.game_dir = game_dir.ok_or_else(|| "Missing <game_dir> argument".to_owned())?;
        Ok(Some(options))
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub(crate) struct MemorySnapshot {
    pub current_kib: u64,
    pub peak_kib: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct BenchRunReport {
    pub run_index: usize,
    pub outcome: &'static str,
    pub turns: u64,
    pub vm_steps: u64,
    pub load_ms: f64,
    pub exec_ms: f64,
    pub total_ms: f64,
    pub ms_per_turn: Option<f64>,
    pub steps_per_sec: f64,
    pub memory_before_kib: u64,
    pub memory_after_load_kib: u64,
    pub memory_after_run_kib: u64,
    pub memory_after_drop_kib: u64,
    pub load_memory_delta_kib: u64,
    pub run_memory_delta_kib: u64,
    pub peak_memory_kib: u64,
    pub warnings_count: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub(crate) struct BenchStats {
    pub min: f64,
    pub median: f64,
    pub mean: f64,
    pub max: f64,
}

impl BenchStats {
    pub(crate) fn from_values(values: &[f64]) -> Self {
        if values.is_empty() {
            return Self {
                min: 0.0,
                median: 0.0,
                mean: 0.0,
                max: 0.0,
            };
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let len = sorted.len();
        let median = if len.is_multiple_of(2) {
            (sorted[len / 2 - 1] + sorted[len / 2]) / 2.0
        } else {
            sorted[len / 2]
        };
        let sum: f64 = sorted.iter().sum();
        Self {
            min: sorted[0],
            median,
            mean: sum / (len as f64),
            max: sorted[len - 1],
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct BenchMemorySummary {
    pub current_kib: u64,
    pub peak_kib: u64,
    pub after_load_mean_kib: f64,
    pub after_run_mean_kib: f64,
    pub after_load_max_kib: u64,
    pub after_run_max_kib: u64,
    pub load_delta_mean_kib: f64,
}

#[derive(Debug, Serialize)]
pub(crate) struct BenchSummary {
    pub load_ms: BenchStats,
    pub exec_ms: BenchStats,
    pub total_ms: BenchStats,
    pub vm_steps_per_run: u64,
    pub turns_per_run: u64,
    pub steps_per_sec_mean: f64,
    pub memory: BenchMemorySummary,
}

#[derive(Debug, Serialize)]
pub(crate) struct BenchReport {
    pub game_dir: String,
    pub game_title: String,
    pub platform: &'static str,
    pub runs_requested: usize,
    pub steps_budget: u64,
    pub max_steps_budget: u64,
    pub runs: Vec<BenchRunReport>,
    pub summary: BenchSummary,
}

struct TemporarySave(PathBuf);

impl TemporarySave {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        loop {
            let path = std::env::temp_dir().join(format!(
                "emuera-bench-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for TemporarySave {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn command(args: &[String]) -> ExitCode {
    let options = match BenchOptions::parse(args) {
        Ok(Some(opts)) => opts,
        Ok(None) => {
            usage();
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("Error: {err}");
            usage();
            return ExitCode::from(2);
        }
    };

    let report = match execute_bench(&options) {
        Ok(report) => report,
        Err(err) => {
            eprintln!("Benchmark failed: {err}");
            return ExitCode::FAILURE;
        }
    };

    if options.json {
        match serde_json::to_string_pretty(&report) {
            Ok(json) => println!("{json}"),
            Err(err) => {
                eprintln!("JSON serialization error: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        print_human_report(&report);
    }

    ExitCode::SUCCESS
}

pub(crate) fn execute_bench(
    options: &BenchOptions,
) -> Result<BenchReport, Box<dyn std::error::Error>> {
    let mut runs = Vec::with_capacity(options.runs);
    let mut game_title = String::new();

    for run_idx in 0..options.runs {
        emuera_core::reclaim_memory();
        let temp_save = TemporarySave::new()?;
        let mem_before = sample_memory_kib();

        let load_start = Instant::now();
        let mut warnings: Vec<Warning> = Vec::new();
        let mut game = RuntimeGame::load_with_options(
            &options.game_dir,
            Some(temp_save.0.clone()),
            false,
            false,
            false,
            &mut warnings,
        )?;
        let load_ms = load_start.elapsed().as_secs_f64() * 1000.0;
        if run_idx == 0 {
            game_title = game.var_data.game_base.title.clone();
        }
        game.rng = Sfmt19937::from_seed(1);
        let mem_after_load = sample_memory_kib();

        let output = Rc::new(Cell::new(None));
        let button_generation = Rc::new(Cell::new(0));
        let console = CapturedConsole {
            inner: HeadlessConsole::new(),
            output: Rc::clone(&output),
            button_generation: Some(Rc::clone(&button_generation)),
        };

        let exec_start = Instant::now();
        let mut process = Process::new(game, Box::new(console));
        let (outcome, turns) = drive_bench_process(
            &mut process,
            options.steps,
            options.max_steps,
            &button_generation,
        )?;
        let exec_ms = exec_start.elapsed().as_secs_f64() * 1000.0;

        let vm_steps = process.total_steps();
        let warnings_count = warnings.len() + process.game_mut().diag.drain().len();
        let mem_after_run = sample_memory_kib();

        drop(process);
        drop(output);
        emuera_core::reclaim_memory();
        let mem_after_drop = sample_memory_kib();

        let total_ms = load_ms + exec_ms;
        let ms_per_turn = if turns > 0 {
            Some(exec_ms / (turns as f64))
        } else {
            None
        };
        let steps_per_sec = if exec_ms > 0.0 {
            (vm_steps as f64) / (exec_ms / 1000.0)
        } else {
            0.0
        };
        let peak_memory_kib = mem_after_run
            .peak_kib
            .max(mem_after_load.peak_kib)
            .max(mem_after_run.current_kib);

        runs.push(BenchRunReport {
            run_index: run_idx + 1,
            outcome,
            turns,
            vm_steps,
            load_ms,
            exec_ms,
            total_ms,
            ms_per_turn,
            steps_per_sec,
            memory_before_kib: mem_before.current_kib,
            memory_after_load_kib: mem_after_load.current_kib,
            memory_after_run_kib: mem_after_run.current_kib,
            memory_after_drop_kib: mem_after_drop.current_kib,
            load_memory_delta_kib: mem_after_load.current_kib.saturating_sub(mem_before.current_kib),
            run_memory_delta_kib: mem_after_run
                .current_kib
                .saturating_sub(mem_after_load.current_kib),
            peak_memory_kib,
            warnings_count,
        });
    }

    let summary = build_summary(&runs);
    Ok(BenchReport {
        game_dir: options.game_dir.display().to_string(),
        game_title,
        platform: std::env::consts::OS,
        runs_requested: options.runs,
        steps_budget: options.steps,
        max_steps_budget: options.max_steps,
        runs,
        summary,
    })
}

fn drive_bench_process(
    process: &mut Process,
    turns_budget: u64,
    max_steps: u64,
    button_generation: &Cell<i64>,
) -> Result<(&'static str, u64), Box<dyn std::error::Error>> {
    process.begin_title()?;
    let mut turns = 0u64;
    let mut prev_sig: Option<(InputType, Vec<ButtonValue>)> = None;
    let mut repeat_cursor = 0usize;

    loop {
        let remaining = max_steps.saturating_sub(process.total_steps());
        if remaining == 0 {
            return Ok(("step_limit", turns));
        }
        match process.run(remaining)? {
            RunOutcome::Quit => return Ok(("quit", turns)),
            RunOutcome::StepLimitReached { .. } => return Ok(("step_limit", turns)),
            RunOutcome::Await { .. } => {}
            RunOutcome::AwaitAsync(req) => {
                process.submit_async_llm_result(AsyncLlmResponse::offline(
                    req.request_id,
                    "Benchmark offline mode",
                ));
            }
            RunOutcome::WaitInput(req) => {
                if turns >= turns_budget {
                    return Ok(("turns_reached", turns));
                }
                let buttons = collect_active_buttons(process, button_generation.get());
                let sig = (req.input_type, buttons.clone());
                if prev_sig.as_ref() == Some(&sig) {
                    repeat_cursor += 1;
                } else {
                    repeat_cursor = 0;
                    prev_sig = Some(sig);
                }
                let response = next_bench_response(&req, &buttons, repeat_cursor);
                process.submit_input(response)?;
                turns += 1;
            }
        }
    }
}

fn collect_active_buttons(process: &Process, generation: i64) -> Vec<ButtonValue> {
    process
        .console()
        .display_lines()
        .iter()
        .flat_map(|line| &line.buttons)
        .filter(|button| button.is_button && button.generation == generation)
        .filter_map(|button| {
            if button.is_integer {
                Some(ButtonValue::Int(button.input_int))
            } else {
                button.input_str.clone().map(ButtonValue::Str)
            }
        })
        .collect()
}

fn next_bench_response(
    req: &InputRequest,
    buttons: &[ButtonValue],
    cursor: usize,
) -> InputResponse {
    if req.timelimit >= 0 {
        return InputResponse::Timeout;
    }
    match req.input_type {
        InputType::EnterKey | InputType::Void => InputResponse::Enter,
        InputType::AnyKey => InputResponse::AnyKey,
        InputType::PrimitiveMouseKey => InputResponse::MouseKey {
            result0: 1,
            result1: 1,
            result2: 0,
            result3: 0,
            result4: 0,
            result5: 0,
            results: None,
        },
        InputType::IntButton | InputType::IntValue => {
            let ints: Vec<i64> = buttons
                .iter()
                .filter_map(|b| match b {
                    ButtonValue::Int(v) => Some(*v),
                    ButtonValue::Str(_) => None,
                })
                .collect();
            if !ints.is_empty() {
                InputResponse::Int(ints[cursor % ints.len()])
            } else if req.has_def_value {
                InputResponse::Int(req.def_int_value)
            } else {
                InputResponse::Int(0)
            }
        }
        InputType::StrButton | InputType::StrValue => {
            let strs: Vec<&str> = buttons
                .iter()
                .filter_map(|b| match b {
                    ButtonValue::Str(s) => Some(s.as_str()),
                    ButtonValue::Int(_) => None,
                })
                .collect();
            if !strs.is_empty() {
                InputResponse::Str(strs[cursor % strs.len()].to_owned())
            } else if req.has_def_value {
                InputResponse::Str(req.def_str_value.clone())
            } else {
                InputResponse::Str(String::new())
            }
        }
        InputType::AnyValue => {
            if !buttons.is_empty() {
                match &buttons[cursor % buttons.len()] {
                    ButtonValue::Int(v) => InputResponse::Int(*v),
                    ButtonValue::Str(s) => InputResponse::Str(s.clone()),
                }
            } else if req.has_def_value {
                InputResponse::Str(req.def_str_value.clone())
            } else {
                InputResponse::Int(0)
            }
        }
    }
}

fn build_summary(runs: &[BenchRunReport]) -> BenchSummary {
    let load_vals: Vec<f64> = runs.iter().map(|r| r.load_ms).collect();
    let exec_vals: Vec<f64> = runs.iter().map(|r| r.exec_ms).collect();
    let total_vals: Vec<f64> = runs.iter().map(|r| r.total_ms).collect();
    let count = runs.len().max(1) as f64;
    let steps_per_sec_mean = runs.iter().map(|r| r.steps_per_sec).sum::<f64>() / count;

    let final_mem = sample_memory_kib();
    let peak_kib = runs
        .iter()
        .map(|r| r.peak_memory_kib)
        .max()
        .unwrap_or(0)
        .max(final_mem.peak_kib);

    BenchSummary {
        load_ms: BenchStats::from_values(&load_vals),
        exec_ms: BenchStats::from_values(&exec_vals),
        total_ms: BenchStats::from_values(&total_vals),
        vm_steps_per_run: runs.first().map_or(0, |r| r.vm_steps),
        turns_per_run: runs.first().map_or(0, |r| r.turns),
        steps_per_sec_mean,
        memory: BenchMemorySummary {
            current_kib: final_mem.current_kib,
            peak_kib,
            after_load_mean_kib: runs
                .iter()
                .map(|r| r.memory_after_load_kib as f64)
                .sum::<f64>()
                / count,
            after_run_mean_kib: runs
                .iter()
                .map(|r| r.memory_after_run_kib as f64)
                .sum::<f64>()
                / count,
            after_load_max_kib: runs.iter().map(|r| r.memory_after_load_kib).max().unwrap_or(0),
            after_run_max_kib: runs.iter().map(|r| r.memory_after_run_kib).max().unwrap_or(0),
            load_delta_mean_kib: runs
                .iter()
                .map(|r| r.load_memory_delta_kib as f64)
                .sum::<f64>()
                / count,
        },
    }
}

fn print_human_report(report: &BenchReport) {
    println!("Game       : {} ({})", report.game_title, report.game_dir);
    println!(
        "Config     : platform={}, runs={}, steps_budget={}, max_steps={}",
        report.platform, report.runs_requested, report.steps_budget, report.max_steps_budget
    );
    for run in &report.runs {
        println!(
            "  Run #{}: outcome={}, turns={}, vm_steps={}, load={:.2} ms, exec={:.2} ms, total={:.2} ms, rss_load={} KiB, rss_run={} KiB, peak={} KiB",
            run.run_index,
            run.outcome,
            run.turns,
            run.vm_steps,
            run.load_ms,
            run.exec_ms,
            run.total_ms,
            run.memory_after_load_kib,
            run.memory_after_run_kib,
            run.peak_memory_kib,
        );
    }
    println!(
        "Summary    : load mean={:.2} ms (median={:.2}, min={:.2}, max={:.2})",
        report.summary.load_ms.mean,
        report.summary.load_ms.median,
        report.summary.load_ms.min,
        report.summary.load_ms.max
    );
    println!(
        "             exec mean={:.2} ms (median={:.2}, min={:.2}, max={:.2}), {:.0} steps/s",
        report.summary.exec_ms.mean,
        report.summary.exec_ms.median,
        report.summary.exec_ms.min,
        report.summary.exec_ms.max,
        report.summary.steps_per_sec_mean
    );
    println!(
        "Memory     : peak={} KiB, current={} KiB, after_load_mean={:.1} KiB, after_run_mean={:.1} KiB",
        report.summary.memory.peak_kib,
        report.summary.memory.current_kib,
        report.summary.memory.after_load_mean_kib,
        report.summary.memory.after_run_mean_kib
    );
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_proc_status_kib(status: &str) -> MemorySnapshot {
    let mut current_kib = 0u64;
    let mut peak_kib = 0u64;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:")
            && let Some(val) = rest.split_whitespace().next().and_then(|s| s.parse().ok())
        {
            current_kib = val;
        } else if let Some(rest) = line.strip_prefix("VmHWM:")
            && let Some(val) = rest.split_whitespace().next().and_then(|s| s.parse().ok())
        {
            peak_kib = val;
        }
    }
    MemorySnapshot {
        current_kib,
        peak_kib: peak_kib.max(current_kib),
    }
}

#[cfg(windows)]
pub(crate) fn sample_memory_kib() -> MemorySnapshot {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_nonpaged: usize,
        quota_nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters {
        cb: std::mem::size_of::<Counters>() as u32,
        ..Default::default()
    };
    // SAFETY: plain Win32 query on current process handle with sized out-struct matching PROCESS_MEMORY_COUNTERS.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
        let current_kib = (c.working_set as u64) / 1024;
        let peak_kib = ((c.peak_working_set as u64) / 1024).max(current_kib);
        MemorySnapshot {
            current_kib,
            peak_kib,
        }
    } else {
        MemorySnapshot::default()
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn sample_memory_kib() -> MemorySnapshot {
    fs::read_to_string("/proc/self/status")
        .map(|content| parse_proc_status_kib(&content))
        .unwrap_or_default()
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn sample_memory_kib() -> MemorySnapshot {
    MemorySnapshot::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<BenchOptions>, String> {
        BenchOptions::parse(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
    }

    struct TempGame(PathBuf);

    impl TempGame {
        fn new(name: &str, script: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "emuera-bench-test-{name}-{}-{stamp}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(root.join("csv")).unwrap();
            fs::create_dir_all(root.join("erb")).unwrap();
            fs::write(
                root.join("csv/GAMEBASE.CSV"),
                "\u{feff}コード,99999\nタイトル,Bench Fixture\nバージョン,1000\n",
            )
            .unwrap();
            fs::write(
                root.join("erb/test.erb"),
                format!("\u{feff}@SYSTEM_TITLE\n{script}\n"),
            )
            .unwrap();
            Self(root)
        }
    }

    impl Drop for TempGame {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_defaults_and_options() {
        let default_opts = parse(&["game"]).unwrap().unwrap();
        assert_eq!(default_opts.game_dir, Path::new("game"));
        assert_eq!(default_opts.runs, DEFAULT_RUNS);
        assert_eq!(default_opts.steps, DEFAULT_STEPS);
        assert_eq!(default_opts.max_steps, DEFAULT_MAX_STEPS);
        assert!(!default_opts.json);

        let custom = parse(&[
            "game",
            "--runs",
            "5",
            "--steps",
            "12",
            "--max-steps",
            "25000",
            "--json",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(custom.runs, 5);
        assert_eq!(custom.steps, 12);
        assert_eq!(custom.max_steps, 25_000);
        assert!(custom.json);
    }

    #[test]
    fn validates_bench_arguments() {
        assert!(parse(&["--help"]).unwrap().is_none());
        assert!(parse(&["-h"]).unwrap().is_none());
        for bad in [
            &[][..],
            &["game", "--runs"],
            &["game", "--runs", "0"],
            &["game", "--runs", "abc"],
            &["game", "--steps"],
            &["game", "--steps", "-1"],
            &["game", "--max-steps"],
            &["game", "--max-steps", "0"],
            &["game", "--unknown"],
            &["game", "extra"],
        ] {
            assert!(parse(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn parses_linux_proc_status_rss_and_hwm() {
        let sample = "Name:\temuera-cli\nVmPeak:\t  142000 kB\nVmHWM:\t   64120 kB\nVmRSS:\t   58900 kB\n";
        assert_eq!(
            parse_proc_status_kib(sample),
            MemorySnapshot {
                current_kib: 58_900,
                peak_kib: 64_120,
            }
        );

        let no_hwm = "VmRSS:\t   12345 kB\n";
        assert_eq!(
            parse_proc_status_kib(no_hwm),
            MemorySnapshot {
                current_kib: 12_345,
                peak_kib: 12_345,
            }
        );

        assert_eq!(parse_proc_status_kib(""), MemorySnapshot::default());
    }

    #[test]
    fn computes_summary_stats() {
        let odd = BenchStats::from_values(&[10.0, 2.0, 6.0]);
        assert_eq!(odd.min, 2.0);
        assert_eq!(odd.median, 6.0);
        assert_eq!(odd.max, 10.0);
        assert!((odd.mean - 6.0).abs() < 1e-9);

        let even = BenchStats::from_values(&[8.0, 2.0, 4.0, 6.0]);
        assert_eq!(even.min, 2.0);
        assert_eq!(even.median, 5.0);
        assert_eq!(even.max, 8.0);
        assert!((even.mean - 5.0).abs() < 1e-9);
    }

    #[test]
    fn samples_process_memory_on_supported_platforms() {
        let mem = sample_memory_kib();
        if cfg!(any(windows, target_os = "linux")) {
            assert!(mem.current_kib > 0, "expected positive RSS/working set");
            assert!(mem.peak_kib >= mem.current_kib);
        }
    }

    #[test]
    fn runs_bench_on_fixture_game() {
        let game = TempGame::new(
            "loop",
            "FOR LOCAL, 0, 10\n\tPRINTFORML line {LOCAL}\nNEXT\nPRINTBUTTON \"Next\", 1\nPRINTL\nINPUT\nQUIT",
        );
        let opts = BenchOptions {
            game_dir: game.0.clone(),
            runs: 2,
            steps: 5,
            max_steps: 10_000,
            json: false,
        };
        let report = execute_bench(&opts).unwrap();
        assert_eq!(report.game_title, "Bench Fixture");
        assert_eq!(report.runs.len(), 2);
        for run in &report.runs {
            assert_eq!(run.outcome, "quit");
            assert_eq!(run.turns, 1);
            assert!(run.vm_steps > 0);
            assert!(run.load_ms >= 0.0);
            assert!(run.exec_ms >= 0.0);
            if cfg!(any(windows, target_os = "linux")) {
                assert!(run.peak_memory_kib > 0);
            }
        }
    }

    #[test]
    fn smoke_bench_examples_llm_demo_if_present() {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/llm-demo");
        if !demo.is_dir() {
            return;
        }
        let opts = BenchOptions {
            game_dir: demo,
            runs: 1,
            steps: 10,
            max_steps: 100_000,
            json: false,
        };
        let report = execute_bench(&opts).unwrap();
        assert_eq!(report.runs.len(), 1);
        let run = &report.runs[0];
        assert!(run.turns > 0);
        assert!(run.vm_steps > 0);
        assert_eq!(run.warnings_count, 0);
        if cfg!(any(windows, target_os = "linux")) {
            assert!(report.summary.memory.peak_kib > 0);
        }
    }
}
