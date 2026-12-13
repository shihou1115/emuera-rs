//! Opt-in measurement: heap held by a loaded program, and what its packed bodies cost to decode.
//!
//! ```powershell
//! $env:EMUERA_STATS_GAME = "E:\games\eraTW"
//! cargo test --release -p emuera-runtime --test program_stats -- --ignored --nocapture
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};

use emuera_runtime::RuntimeGame;
use emuera_script::program::{FunctionLabel, LineKind};

/// Counts live heap bytes, so the numbers don't depend on how the allocator returns pages.
struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);

// SAFETY: forwards to `System` unchanged; only counts sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed) + layout.size() as isize;
        PEAK.fetch_max(live, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let grown = new_size as isize - layout.size() as isize;
        PEAK.fetch_max(LIVE.fetch_add(grown, Ordering::Relaxed) + grown, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

fn live_mib() -> f64 {
    LIVE.load(Ordering::Relaxed) as f64 / 1_048_576.0
}

#[test]
#[ignore = "needs EMUERA_STATS_GAME with a real game folder"]
fn program_stats() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn is_kojo(label: &FunctionLabel) -> bool {
    let file = label.position.filename();
    file.contains("口上") || file.to_ascii_lowercase().contains("kojo")
}

fn run() {
    let dir = PathBuf::from(std::env::var("EMUERA_STATS_GAME").expect("set EMUERA_STATS_GAME"));
    let started = std::time::Instant::now();
    let game = RuntimeGame::load_from_dir(&dir, None, false, false).expect("load");
    let labels = &game.program.labels;
    println!(
        "loaded in {:.1} s; live heap {:.1} MiB",
        started.elapsed().as_secs_f64(),
        live_mib()
    );
    let packed: Vec<_> = labels.iter().filter_map(|l| l.packed_body().map(|p| (l, p))).collect();
    let packed_bytes: usize = packed.iter().map(|(_, p)| p.packed_bytes()).sum();
    let packed_lines: usize = packed.iter().map(|(_, p)| p.line_count()).sum();
    let kojo = packed.iter().filter(|(l, _)| is_kojo(l)).count();
    println!(
        "labels {}, lines {}; packed {} labels ({kojo} kojo), {packed_lines} lines in {:.1} MiB",
        labels.len(),
        game.program.total_lines(),
        packed.len(),
        packed_bytes as f64 / 1_048_576.0
    );
    let before = live_mib();
    let started = std::time::Instant::now();
    let mut instructions = 0usize;
    for label in labels {
        instructions += label
            .lines()
            .iter()
            .filter(|l| matches!(l.kind, LineKind::Instruction(_)))
            .count();
        let _ = label.raw_arg_buf();
    }
    println!(
        "decoding every packed body: {:.2} s, +{:.1} MiB ({instructions} instructions)",
        started.elapsed().as_secs_f64(),
        live_mib() - before
    );
}

/// Runs a game like `emuera-cli run --auto-wait` and attributes the live heap afterwards.
///
/// `EMUERA_STATS_INPUTS` is a comma-separated input queue (`1,5,100`), `EMUERA_STATS_SAVE` an
/// optional save folder (an absolute path: tests run in the crate folder).
#[test]
#[ignore = "needs EMUERA_STATS_GAME with a real game folder"]
fn run_stats() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(run_and_attribute)
        .unwrap()
        .join()
        .unwrap();
}

/// Heap allocated by `make`, kept only while it is measured.
fn cost<T>(make: impl FnOnce() -> T) -> f64 {
    let before = live_mib();
    let value = make();
    let after = live_mib();
    drop(value);
    after - before
}

fn freed(drop_it: impl FnOnce()) -> f64 {
    let before = live_mib();
    drop_it();
    before - live_mib()
}

fn run_and_attribute() {
    use emuera_runtime::{HeadlessConsole, InputResponse, InputType, Process, RunOutcome};
    let dir = PathBuf::from(std::env::var("EMUERA_STATS_GAME").expect("set EMUERA_STATS_GAME"));
    let save = std::env::var_os("EMUERA_STATS_SAVE").map(PathBuf::from);
    let mut inputs: std::collections::VecDeque<String> = std::env::var("EMUERA_STATS_INPUTS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let game = RuntimeGame::load_from_dir(&dir, save, false, false).expect("load");
    println!("after load: {:.1} MiB", live_mib());
    let mut process = Process::new(game, Box::new(HeadlessConsole::new()));
    process.begin_title().expect("title");
    let started = std::time::Instant::now();
    let mut waits = 0;
    loop {
        let outcome = process.run(50_000_000).expect("run");
        match outcome {
            RunOutcome::Await { .. } => continue,
            RunOutcome::AwaitAsync(req) => {
                process.submit_async_llm_result(emuera_runtime::AsyncLlmResponse::offline(req.request_id, "stats"));
                continue;
            }
            RunOutcome::WaitInput(req) => {
                waits += 1;
                if waits > 400 {
                    break;
                }
                let (decoded, tiles, _) = process.game_mut().contents.graphics_memory();
                println!(
                    "  wait {:?} at step {} after {:.2} s: {:.1} MiB (graphics {:.1} MiB decoded, {tiles} tiles)",
                    req.input_type,
                    process.total_steps(),
                    started.elapsed().as_secs_f64(),
                    live_mib(),
                    decoded as f64 / 1_048_576.0
                );
                let response = if req.timelimit >= 0 {
                    InputResponse::Timeout
                } else {
                    match req.input_type {
                        InputType::EnterKey | InputType::Void => InputResponse::Enter,
                        InputType::AnyKey => InputResponse::AnyKey,
                        InputType::IntValue | InputType::IntButton => match inputs.pop_front() {
                            Some(v) => InputResponse::Int(v.parse().expect("integer input")),
                            None => break,
                        },
                        InputType::StrValue | InputType::StrButton | InputType::AnyValue => match inputs.pop_front() {
                            Some(v) => InputResponse::Str(v),
                            None => break,
                        },
                        _ => break,
                    }
                };
                process.submit_input(response).expect("input");
            }
            other => {
                println!("  stopped: {other:?}");
                break;
            }
        }
    }
    emuera_core::reclaim_memory();
    let peak = PEAK.load(Ordering::Relaxed) as f64 / 1_048_576.0;
    println!("after run: {:.1} MiB (peak {peak:.1}), {} steps", live_mib(), process.total_steps());

    println!("console lines: {:.1} MiB", cost(|| process.console().display_lines().to_vec()));
    let game = process.game_mut();
    let v = &game.var_data;
    println!("var_data total (clone): {:.1} MiB", cost(|| v.clone()));
    println!("  globals 1D int/str: {:.1} / {:.1}", cost(|| v.data_integer_array.clone()), cost(|| v.data_string_array.clone()));
    println!("  globals 2D int/str: {:.1} / {:.1}", cost(|| v.data_integer_array_2d.clone()), cost(|| v.data_string_array_2d.clone()));
    println!("  globals 3D int/str: {:.1} / {:.1}", cost(|| v.data_integer_array_3d.clone()), cost(|| v.data_string_array_3d.clone()));
    println!("  locals int/str: {:.1} / {:.1}", cost(|| v.local_ints.clone()), cost(|| v.local_strs.clone()));
    println!("  user storage: {:.1}", cost(|| v.user_def_storage.clone()));
    println!("  em_ext: {:.1}", cost(|| v.em_ext.clone()));
    let chars = v.characters.iter().collect::<Vec<_>>();
    let sum = |f: &dyn Fn(&emuera_data::character::CharacterData) -> f64| chars.iter().map(|c| f(c)).sum::<f64>();
    println!(
        "  {} characters: total {:.1}; 1D int {:.1}, 1D str {:.1}, 2D int {:.1}, 2D str {:.1}, user {:.1}, strs {:.1}",
        chars.len(),
        cost(|| v.characters.clone()),
        sum(&|c| cost(|| c.data_integer_array.clone())),
        sum(&|c| cost(|| c.data_string_array.clone())),
        sum(&|c| cost(|| c.data_integer_array_2d.clone())),
        sum(&|c| cost(|| c.data_string_array_2d.clone())),
        sum(&|c| cost(|| c.user_def_vars.clone())),
        sum(&|c| cost(|| c.data_string.clone())),
    );
    {
        // Per slot: (materialized rows, their elements, non-zero elements, values outside i32,
        // prefix rows, prefix elements, rows whose non-zero tail ends before half the row)
        let mut slots = std::collections::BTreeMap::<usize, [usize; 7]>::new();
        for c in &chars {
            let a = &c.data_integer_array;
            for i in 0..a.len() {
                let e = slots.entry(i).or_default();
                if a.unallocated_len_1d(i).is_some() {
                    continue;
                }
                if let Some((prefix, _)) = a.compact_prefix(i) {
                    e[4] += 1;
                    e[5] += prefix.len();
                    continue;
                }
                let row = &a[i];
                e[0] += 1;
                e[1] += row.len();
                e[2] += row.iter().filter(|&&x| x != 0).count();
                e[3] += row.iter().filter(|&&x| i32::try_from(x).is_err()).count();
                let used = row.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
                e[6] += usize::from(used <= row.len() / 2);
            }
        }
        let mut rows: Vec<_> = slots.into_iter().filter(|(_, e)| e[1] + e[5] > 0).collect();
        rows.sort_by_key(|(_, e)| std::cmp::Reverse(e[1] + e[5]));
        for (i, e) in rows.iter().take(12) {
            println!(
                "    slot {i}: {} rows {:.1} MiB, non-zero {}, wide {}, short-tail {}; prefixes {} ({:.1} MiB)",
                e[0], e[1] as f64 * 8.0 / 1048576.0, e[2], e[3], e[6], e[4], e[5] as f64 * 8.0 / 1048576.0
            );
        }
    }
    println!("idents: {:.1} MiB", cost(|| game.idents.clone()));
    println!("constant: {:.1} MiB", cost(|| game.constant.clone()));
    let (decoded, tiles, pixels) = game.contents.graphics_memory();
    println!(
        "graphics: {:.1} MiB of pixels, {:.1} MiB decoded, {tiles} tiles",
        pixels as f64 / 1_048_576.0,
        decoded as f64 / 1_048_576.0
    );
    println!("fonts: {:.1} MiB", freed(|| game.contents.fonts = Default::default()));
    println!("rest of contents: {:.1} MiB", freed(|| game.contents = Default::default()));
    println!("cbg: {:.1} MiB", freed(|| process.cbg = Default::default()));

    let mut program = process.take_program();
    let decoded = program.labels.iter().filter_map(|l| l.packed_body()).filter(|p| p.is_unpacked()).count();
    println!("caches: {:.1} MiB", freed(|| {
        program.function_name_cache = Default::default();
        program.function_lookup_cache = Default::default();
        program.method_call_cache = Default::default();
    }));
    let (mut packed, mut opened, mut plain) = (0.0, 0.0, 0.0);
    let (mut plain_n, mut plain_lines) = (0usize, 0usize);
    for label in std::mem::take(&mut program.labels) {
        match label.packed_body().map(|p| p.is_unpacked()) {
            Some(false) => packed += freed(|| drop(label)),
            Some(true) => opened += freed(|| drop(label)),
            None => {
                plain_n += 1;
                plain_lines += label.line_count();
                plain += freed(|| drop(label));
            }
        }
    }
    println!(
        "labels: packed {packed:.1} MiB, packed+decoded ({decoded}) {opened:.1} MiB, plain ({plain_n} labels, {plain_lines} lines) {plain:.1} MiB"
    );
    println!("rest of program: {:.1} MiB", freed(|| drop(program)));
    println!("rest of process: {:.1} MiB; left {:.1} MiB", freed(|| drop(process)), live_mib());
}
