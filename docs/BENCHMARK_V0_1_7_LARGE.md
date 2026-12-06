# emuera-rs v0.1.7 large benchmark baseline

## Reproduction

Run these commands separately from the repository root with the Wave 1 benchmark
harness. The measurements used Windows, an Intel Core Ultra 7 265K and rustc
1.99.1 (58cf8f9c3 2026-10-13). The harness was added on top of `9fafac7`,
which differs from v0.1.7 (`067a39a`) only by the v0.1.8 roadmap. The engine
and llm-demo sources are those of the release.

```powershell
cargo run --release -p emuera-cli -- bench --synthetic-large --runs 3 --json
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

Each command starts one process and loads the game afresh three times. All six
runs reached the default 50-turn budget with zero warnings and a 1,000,000-step
limit. The synthetic game creates 256 characters and calls all 256 integer
methods and 256 string methods on every pass. Each pass updates per-character
state and formats 256 lines. It runs 51 passes, including the one preceding
the first input. Temporary fixture generation occurs before the load timer.

## Results

`csv_load_ms` covers configuration, content, character templates and variable
and identifier initialization. `erb_load_ms` covers ERH, ERD and ERB parsing
and linking. `exec_ms` includes process creation and scripted input. Memory
is the Windows process working set in KiB. Peak is the high-water mark for
the whole process, including earlier runs.

| Timing (ms) | Synthetic min | Median | Mean | Max | llm-demo min | Median | Mean | Max |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| csv_load_ms | 14.0652 | 16.1587 | 15.5211 | 16.3394 | 3.8096 | 3.9656 | 3.9915 | 4.1994 |
| erb_load_ms | 1.9637 | 2.2451 | 2.3942 | 2.9739 | 1.4201 | 1.4756 | 1.6071 | 1.9256 |
| load_ms | 17.0414 | 18.1246 | 17.9177 | 18.5870 | 5.2872 | 5.3878 | 5.6007 | 6.1270 |
| exec_ms | 34.7271 | 35.5065 | 35.9940 | 37.7484 | 1.9562 | 2.3412 | 2.3757 | 2.8297 |
| total_ms | 51.7685 | 54.0935 | 53.9117 | 55.8730 | 7.2434 | 7.7290 | 7.9764 | 8.9567 |

| Work and memory | Synthetic large | llm-demo |
|---|---:|---:|
| turns_per_run | 50 | 50 |
| vm_steps_per_run | 26878 | 1067 |
| steps_per_sec_mean | 747665.34 | 459422.07 |
| after_load_mean_kib | 13380.00 | 12301.33 |
| after_load_max_kib | 13696 | 12768 |
| after_run_mean_kib | 42385.33 | 14021.33 |
| after_run_max_kib | 43860 | 14092 |
| peak_kib | 43956 | 14092 |
| current_kib | 9280 | 9292 |
| load_delta_mean_kib | 4948.00 | 4117.33 |

The [Wave 2 sample](BENCHMARK_V0_1_7_W2.md) used an earlier llm-demo at
`969196f` (662 VM steps). The release demo has updated scripts and character
data and takes 1,067 steps here. Use the release sample above for future
comparisons with that workload.
