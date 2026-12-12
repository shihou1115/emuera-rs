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

// SAFETY: forwards to `System` unchanged; only counts sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LIVE.fetch_add(new_size as isize - layout.size() as isize, Ordering::Relaxed);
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
