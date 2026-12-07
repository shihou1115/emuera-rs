# emuera-rs v0.1.9 Performance & Memory Benchmark

## Reproduction

Run sequentially from the repository root on Windows with Strata stopped (`router_status` -> `"strata": "stopped"`, VRAM `1,470 / 16,303 MiB`) and no parallel builds (`rustc 1.99.1 (58cf8f9c3 2026-10-13)`), compared against `v0.1.8` in [BENCHMARK_V0_1_8.md](BENCHMARK_V0_1_8.md).

```powershell
cargo run --release -p emuera-cli -- bench --synthetic-large --runs 3 --json
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

All six runs reached the 50-turn budget with zero warnings (`vm_steps`: `26,878` on `--synthetic-large`, `1,067` on `examples/llm-demo`).

---

## Summary Comparison (`v0.1.8` -> `v0.1.9`)

### Synthetic Large (`256` characters, `512` expression functions, `26,878` VM steps/run)

| Metric | v0.1.8 Median / Value | v0.1.9 Min | v0.1.9 Median / Value | v0.1.9 Mean | v0.1.9 Max | Delta |
|---|---:|---:|---:|---:|---:|---:|
| `csv_load_ms` | 14.0670 | 11.9356 | **13.3840** | 13.4487 | 15.0265 | **-0.6830 ms (-4.9%)** |
| `erb_load_ms` | 1.9895 | 1.8257 | **2.0096** | 2.0484 | 2.3098 | +0.0201 ms (+1.0%) |
| `load_ms` | 16.0587 | 14.2473 | **15.2117** | 15.4993 | 17.0388 | **-0.8470 ms (-5.3%)** |
| `exec_ms` | 35.9814 | 33.8582 | **33.9996** | 34.1769 | 34.6728 | **-1.9818 ms (-5.5%)** |
| `total_ms` | 51.5763 | 48.1055 | **49.8845** | 49.6761 | 51.0384 | **-1.6918 ms (-3.3%)** |
| `steps_per_sec_mean` | 759,088.79 | — | **786,522.89** | — | — | **+27,434.10 (+3.6%)** |
| `after_load_mean_kib` | 11,996.00 | — | 12,578.67 | — | 12,976 | +582.67 KiB (+4.9%) |
| `after_run_mean_kib` | 41,086.67 | — | 41,654.67 | — | 43,536 | +568.00 KiB (+1.4%) |
| `peak_kib` | 43,056 | — | 43,616 | — | — | +560 KiB (+1.3%) |
| `load_delta_mean_kib` | 4,029.33 | — | **4,026.67** | — | — | -2.66 KiB (-0.1%) |

### `examples/llm-demo` (`1,067` VM steps/run)

| Metric | v0.1.8 Median / Value | v0.1.9 Min | v0.1.9 Median / Value | v0.1.9 Mean | v0.1.9 Max | Delta |
|---|---:|---:|---:|---:|---:|---:|
| `csv_load_ms` | 2.5957 | 2.1467 | **2.2176** | 2.3530 | 2.6946 | **-0.3781 ms (-14.6%)** |
| `erb_load_ms` | 1.2281 | 1.2207 | **1.2795** | 1.3537 | 1.5609 | +0.0514 ms (+4.2%) |
| `load_ms` | 3.8679 | 3.3689 | **3.4989** | 3.7084 | 4.2573 | **-0.3690 ms (-9.5%)** |
| `exec_ms` | 2.2233 | 1.9586 | **2.0983** | 2.3252 | 2.9188 | **-0.1250 ms (-5.6%)** |
| `total_ms` | 6.0912 | 5.4575 | **5.4672** | 6.0336 | 7.1761 | **-0.6240 ms (-10.2%)** |
| `steps_per_sec_mean` | 467,356.73 | — | **472,948.32** | — | — | **+5,591.59 (+1.2%)** |
| `after_load_mean_kib` | 11,822.67 | — | **11,789.33** | — | 12,256 | **-33.34 KiB (-0.3%)** |
| `after_run_mean_kib` | 14,042.67 | — | **14,014.67** | — | 14,048 | **-28.00 KiB (-0.2%)** |
| `peak_kib` | 14,088 | — | **14,048** | — | — | **-40 KiB (-0.3%)** |
| `load_delta_mean_kib` | 3,565.33 | — | **3,560.00** | — | — | **-5.33 KiB (-0.1%)** |

---

## Notes

1. **Candidate A (`emuera-console`) profiling conclusion**: Micro-benchmarks of skipping `[` / `]` button scans (`~1.6%` within run variance) and avoiding style clones (no measurable change) fell below the threshold for clear wins, so `crates/emuera-console` was left untouched to preserve 100% output equivalence before `v0.2.0`.
2. **Tauri long-session memory fix (`HeadlessConsole.events`)**: In `v0.1.9`, Tauri sessions call `HeadlessConsole::set_record_output_events(false)` because the GUI consumes `take_frontend_events()` and never drained `HeadlessConsole.events`. CLI `emuera-cli bench` keeps `record_output_events: true` for event reporting compatibility, so CLI benchmark peak memory reflects CLI mode while Tauri long sessions avoid unbounded `OutputEvent` growth.
3. **1,200-turn soak check**: `crates/emuera-runtime/tests/stability_soak_v019.rs` executes 1,200 interactive turns (154 saves, 108 loads) while verifying `console.lines().len() <= max_log`.
