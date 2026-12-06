# emuera-rs v0.1.7 Wave 2 Track A

## Reproduction

Run from the repository root on Windows with Intel Core Ultra 7 265K and
rustc 1.99.1 (58cf8f9c3 2026-10-13).

```sh
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

Baseline values are from [v0.1.6 (8f313c9)](BENCHMARK_V0_1_6.md).
The quiet Wave 2 sample was measured on post-Wave-2 `master` (`969196f`) with
zero competing builds. The workload uses
50 turns and a maximum of 1,000,000 VM steps. Memory is Windows process working
set in KiB. The sample does not exercise the Tauri DOM or isolate allocations
for a large cast or an image-heavy scene.

## Changes

- The frontend makes at most one copy of the log array per event batch. The
  reducer trims the final buffer in place when it owns that buffer. The
  renderer retains row boxes for scrolling, selection and log search. It
  releases image sources outside the viewport margin and unregisters sprites
  when their rows drop out of the log.
- StrForm reserves space from its literals and writes integer formatting and
  padding directly into the result. Unpadded single expressions return their
  evaluated string directly. Array joins reuse indices and stream values into
  the result. Generic array permutations reuse one index buffer.
- Built-in character 1D arrays and user-defined arrays allocate per slot on
  demand. Built-in scalar reads from untouched 1D slots use their default
  values without allocating. Existing 2D storage already allocates lazily.
  Save readers and writers still see arrays with the original lengths,
  dimensions and defaults.
- Decoded image caching defaults to 128 MiB. Lowered limits evict least
  recently used entries immediately. A zero limit disables caching, and an
  oversized image can be used without entering the cache.

## Comparison

All three quiet runs reached 50 turns with 662 VM steps and zero warnings.
Compared with v0.1.6, median elapsed time rose by 0.0452 ms and peak working
set fell by 132 KiB. Three short runs provide limited evidence about overall
performance or the effect of any individual optimization.

| Timing (ms) | v0.1.6 | Quiet Wave 2 | Change |
|---|---:|---:|---:|
| load_ms min | 3.6631 | 3.6106 | -0.0525 |
| load_ms median | 3.6714 | 3.6735 | 0.0021 |
| load_ms mean | 4.0481 | 4.0854 | 0.0373 |
| load_ms max | 4.8099 | 4.9721 | 0.1622 |
| exec_ms min | 2.5710 | 2.5362 | -0.0348 |
| exec_ms median | 2.6000 | 2.6348 | 0.0348 |
| exec_ms mean | 2.8306 | 2.8955 | 0.0649 |
| exec_ms max | 3.3208 | 3.5155 | 0.1947 |
| total_ms min | 6.2424 | 6.1468 | -0.0956 |
| total_ms median | 6.2631 | 6.3083 | 0.0452 |
| total_ms mean | 6.8787 | 6.9809 | 0.1022 |
| total_ms max | 8.1307 | 8.4876 | 0.3569 |

| Work and memory | v0.1.6 | Quiet Wave 2 | Change |
|---|---:|---:|---:|
| Turns per run | 50 | 50 | 0 |
| VM steps per run | 662 | 662 | 0 |
| Mean steps/s | 237150.77 | 233527.27 | -3623.50 |
| peak_kib | 13904 | 13772 | -132 |
| current_kib | 9044 | 9024 | -20 |
| after_load_mean_kib | 12124.0000 | 12162.6667 | 38.6667 |
| after_load_max_kib | 12532 | 12592 | 60 |
| after_run_mean_kib | 13856.0000 | 13720.0000 | -136.0000 |
| after_run_max_kib | 13904 | 13772 | -132 |
| load_delta_mean_kib | 4025.3333 | 4084.0000 | 58.6667 |

## Earlier Track A sample

The earlier `perf/v0.1.7-memory-and-speed` sample was measured during
concurrent builds. Its median elapsed time was 9.4643 ms and its peak working
set was 13,832 KiB.
