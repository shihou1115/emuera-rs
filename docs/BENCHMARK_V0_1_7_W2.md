# emuera-rs v0.1.7 Wave 2 Track A

## Reproduction

Run from the repository root on Windows with Intel Core Ultra 7 265K and
rustc 1.99.1 (58cf8f9c3 2026-10-13).

```sh
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

Baseline values are from [v0.1.6 (8f313c9)](BENCHMARK_V0_1_6.md).
Wave 2 was measured on the Track A branch based on 7caa154. The workload uses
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

All three runs reached the requested 50 turns with 662 VM steps and zero warnings. In this sample, median elapsed time rose from 6.2631 to 9.4643 ms, while peak working set fell from 13,904 to 13,832 KiB. The release measurement ran on a machine with other build activity. Three short runs provide limited evidence for the overall timing change or the effect of any individual optimization.

| Timing (ms) | v0.1.6 | Wave 2 | Change |
|---|---:|---:|---:|
| load_ms min | 3.6631 | 3.9795 | 0.3164 |
| load_ms median | 3.6714 | 6.2095 | 2.5381 |
| load_ms mean | 4.0481 | 5.9397 | 1.8916 |
| load_ms max | 4.8099 | 7.6302 | 2.8203 |
| exec_ms min | 2.5710 | 2.5038 | -0.0672 |
| exec_ms median | 2.6000 | 3.2548 | 0.6548 |
| exec_ms mean | 2.8306 | 3.5697 | 0.7391 |
| exec_ms max | 3.3208 | 4.9504 | 1.6296 |
| total_ms min | 6.2424 | 6.4833 | 0.2409 |
| total_ms median | 6.2631 | 9.4643 | 3.2012 |
| total_ms mean | 6.8787 | 9.5094 | 2.6307 |
| total_ms max | 8.1307 | 12.5806 | 4.4499 |

| Work and memory | v0.1.6 | Wave 2 | Change |
|---|---:|---:|---:|
| Turns per run | 50 | 50 | 0 |
| VM steps per run | 662 | 662 | 0 |
| Mean steps/s | 237150.77 | 200505.53 | -36645.23 |
| peak_kib | 13904 | 13832 | -72 |
| current_kib | 9044 | 9092 | 48 |
| after_load_mean_kib | 12124 | 12177.3333 | 53.3333 |
| after_load_max_kib | 12532 | 12628 | 96 |
| after_run_mean_kib | 13856 | 13726.6667 | -129.3333 |
| after_run_max_kib | 13904 | 13832 | -72 |
| load_delta_mean_kib | 4025.3333 | 4064 | 38.6667 |

## Wave 2 raw results

```json
{
  "game_dir": "examples/llm-demo",
  "game_title": "喫茶ひだまり　～emuera-rs LLM連携デモ～",
  "platform": "windows",
  "runs_requested": 3,
  "steps_budget": 50,
  "max_steps_budget": 1000000,
  "runs": [
    {
      "run_index": 1,
      "outcome": "turns_reached",
      "turns": 50,
      "vm_steps": 662,
      "load_ms": 7.6302,
      "exec_ms": 4.9504,
      "total_ms": 12.5806,
      "ms_per_turn": 0.099008,
      "steps_per_sec": 133726.56755009698,
      "memory_before_kib": 6200,
      "memory_after_load_kib": 11300,
      "memory_after_run_kib": 13600,
      "memory_after_drop_kib": 9052,
      "load_memory_delta_kib": 5100,
      "run_memory_delta_kib": 2300,
      "peak_memory_kib": 13600,
      "warnings_count": 0
    },
    {
      "run_index": 2,
      "outcome": "turns_reached",
      "turns": 50,
      "vm_steps": 662,
      "load_ms": 6.209499999999999,
      "exec_ms": 3.2548,
      "total_ms": 9.4643,
      "ms_per_turn": 0.065096,
      "steps_per_sec": 203391.91348162713,
      "memory_before_kib": 9060,
      "memory_after_load_kib": 12604,
      "memory_after_run_kib": 13748,
      "memory_after_drop_kib": 9076,
      "load_memory_delta_kib": 3544,
      "run_memory_delta_kib": 1144,
      "peak_memory_kib": 13748,
      "warnings_count": 0
    },
    {
      "run_index": 3,
      "outcome": "turns_reached",
      "turns": 50,
      "vm_steps": 662,
      "load_ms": 3.9795000000000003,
      "exec_ms": 2.5038,
      "total_ms": 6.4833,
      "ms_per_turn": 0.050076,
      "steps_per_sec": 264398.11486540455,
      "memory_before_kib": 9080,
      "memory_after_load_kib": 12628,
      "memory_after_run_kib": 13832,
      "memory_after_drop_kib": 9084,
      "load_memory_delta_kib": 3548,
      "run_memory_delta_kib": 1204,
      "peak_memory_kib": 13832,
      "warnings_count": 0
    }
  ],
  "summary": {
    "load_ms": {
      "min": 3.9795000000000003,
      "median": 6.209499999999999,
      "mean": 5.939733333333334,
      "max": 7.6302
    },
    "exec_ms": {
      "min": 2.5038,
      "median": 3.2548,
      "mean": 3.5696666666666665,
      "max": 4.9504
    },
    "total_ms": {
      "min": 6.4833,
      "median": 9.4643,
      "mean": 9.5094,
      "max": 12.5806
    },
    "vm_steps_per_run": 662,
    "turns_per_run": 50,
    "steps_per_sec_mean": 200505.53196570955,
    "memory": {
      "current_kib": 9092,
      "peak_kib": 13832,
      "after_load_mean_kib": 12177.333333333334,
      "after_run_mean_kib": 13726.666666666666,
      "after_load_max_kib": 12628,
      "after_run_max_kib": 13832,
      "load_delta_mean_kib": 4064.0
    }
  }
}
```
