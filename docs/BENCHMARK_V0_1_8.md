# emuera-rs v0.1.8 Performance & Memory Benchmark

## Reproduction

Run these commands separately from the repository root on Windows with Strata stopped (`router_status` -> `"strata": "stopped"`, VRAM `1391 / 16303 MiB`) and no parallel builds. Measured on commit `63c38d1` with version `0.1.8` (`rustc 1.99.1 (58cf8f9c3 2026-10-13)`), compared against the `v0.1.7` baseline in [BENCHMARK_V0_1_7_LARGE.md](BENCHMARK_V0_1_7_LARGE.md).

```powershell
cargo run --release -p emuera-cli -- bench --synthetic-large --runs 3 --json
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

Each command starts one process and loads the game three times. All six runs reached the 50-turn budget with zero warnings (`vm_steps`: `26,878` on `--synthetic-large`, `1,067` on `examples/llm-demo`).

---

## Summary Comparison (`v0.1.7` -> `v0.1.8`)

### Synthetic Large (`256` characters, `512` expression functions, `26,878` VM steps/run)

| Timing (ms) | v0.1.7 Median | v0.1.8 Min | v0.1.8 Median | v0.1.8 Mean | v0.1.8 Max | Delta (Median) |
|---|---:|---:|---:|---:|---:|---:|
| `csv_load_ms` | 16.1587 | 13.1477 | **14.0670** | 13.9236 | 14.5560 | **-2.0917 ms (-12.9%)** |
| `erb_load_ms` | 2.2451 | 1.9266 | **1.9895** | 2.0183 | 2.1387 | **-0.2556 ms (-11.4%)** |
| `load_ms` | 18.1246 | 15.2885 | **16.0587** | 15.9440 | 16.4849 | **-2.0659 ms (-11.4%)** |
| `exec_ms` | 35.5065 | 34.0409 | **35.9814** | 35.4367 | 36.2878 | +0.4749 ms (+1.3%) |
| `total_ms` | 54.0935 | 50.0996 | **51.5763** | 51.3807 | 52.4663 | **-2.5172 ms (-4.7%)** |

| Work & Memory | v0.1.7 | v0.1.8 | Delta |
|---|---:|---:|---:|
| `turns_per_run` | 50 | 50 | 0 |
| `vm_steps_per_run` | 26,878 | 26,878 | 0 |
| `steps_per_sec_mean` | 747,665.34 | **759,088.79** | **+11,423.45 (+1.5%)** |
| `after_load_mean_kib` | 13,380.00 | **11,996.00** | **-1,384.00 KiB (-10.3%)** |
| `after_load_max_kib` | 13,696 | **12,408** | **-1,288 KiB (-9.4%)** |
| `after_run_mean_kib` | 42,385.33 | **41,086.67** | **-1,298.67 KiB (-3.1%)** |
| `after_run_max_kib` | 43,860 | **42,968** | **-892 KiB (-2.0%)** |
| `peak_kib` | 43,956 | **43,056** | **-900 KiB (-2.0%)** |
| `load_delta_mean_kib` | 4,948.00 | **4,029.33** | **-918.67 KiB (-18.6%)** |

### `examples/llm-demo` (`1,067` VM steps/run)

| Timing (ms) | v0.1.7 Median | v0.1.8 Min | v0.1.8 Median | v0.1.8 Mean | v0.1.8 Max | Delta (Median) |
|---|---:|---:|---:|---:|---:|---:|
| `csv_load_ms` | 3.9656 | 2.2994 | **2.5957** | 2.5195 | 2.6634 | **-1.3699 ms (-34.5%)** |
| `erb_load_ms` | 1.4756 | 1.2029 | **1.2281** | 1.3789 | 1.7058 | **-0.2475 ms (-16.8%)** |
| `load_ms` | 5.3878 | 3.5293 | **3.8679** | 3.9002 | 4.3035 | **-1.5199 ms (-28.2%)** |
| `exec_ms` | 2.3412 | 1.9364 | **2.2233** | 2.3449 | 2.8750 | **-0.1179 ms (-5.0%)** |
| `total_ms` | 7.7290 | 5.4657 | **6.0912** | 6.2451 | 7.1785 | **-1.6378 ms (-21.2%)** |

| Work & Memory | v0.1.7 | v0.1.8 | Delta |
|---|---:|---:|---:|
| `turns_per_run` | 50 | 50 | 0 |
| `vm_steps_per_run` | 1,067 | 1,067 | 0 |
| `steps_per_sec_mean` | 459,422.07 | **467,356.73** | **+7,934.66 (+1.7%)** |
| `after_load_mean_kib` | 12,301.33 | **11,822.67** | **-478.67 KiB (-3.9%)** |
| `after_load_max_kib` | 12,768 | **12,320** | **-448 KiB (-3.5%)** |
| `after_run_mean_kib` | 14,021.33 | 14,042.67 | +21.33 KiB (+0.2%) |
| `after_run_max_kib` | 14,092 | **14,088** | **-4 KiB (-0.0%)** |
| `peak_kib` | 14,092 | **14,088** | **-4 KiB (-0.0%)** |
| `load_delta_mean_kib` | 4,117.33 | **3,565.33** | **-552.00 KiB (-13.4%)** |

---

## Optimization Notes & Component Verification

1. **Load Time & Resident Memory Reductions (M1–M3, A1–A6)**:
   - Shared `Arc<[ArrayShape]>` template table in `CharacterArrays` (M2), lazy allocation for global 1D arrays and `UserDefinedVarStorage::{Int1D, Str1D}` (M1), and interned `FileId` filename table inside `Program` (M3) cut `load_ms` median by **11.4%** (`-2.07 ms`) and `load_delta_mean_kib` by **18.6%** (`-918.7 KiB`) on `--synthetic-large`, and cut `load_ms` median by **28.2%** (`-1.52 ms`) on `examples/llm-demo`.
   - Post-run working set mean on `--synthetic-large` dropped from `42,385.33 KiB` to `41,086.67 KiB` (`-1,298.67 KiB`) and process peak working set dropped from `43,956 KiB` to `43,056 KiB` (`-900 KiB`).
   - Binary save compatibility across all optimizations is covered by [perf_golden_v018.rs](../crates/emuera-runtime/tests/perf_golden_v018.rs) and `emuera-cli` save-byte regression tests.

2. **Why Synthetic `exec_ms` Remained Near Baseline**:
   - In `--synthetic-large`, each turn executes 256 iterations containing `PRINTFORML` formatting, console buffer allocation, and button parsing alongside method calls. While `eval_user_call` `LabelId` caching (A1), `smallvec` inline arguments (A3), integer slot IDs (A4), inline `PrivateSlot` scalars (A5), and borrowed string comparisons (A6) lowered minimum execution time (`34.04 ms` vs `34.73 ms`) and raised mean throughput (`759,089` vs `747,665` steps/sec), console line rendering accounts for the bulk of wall time in this workload, keeping median `exec_ms` within run-to-run jitter (`35.98 ms` vs `35.51 ms`).

3. **Asset Delivery Caching & Frontend DOM Virtualization**:
   - **Sprite Delivery (`emuera-content` + Tauri asset protocol S1–S4)**:
     - Zero-allocation ASCII uppercase sprite lookup (`ContentStore::sprite`), bounded static-sprite PNG LRU cache (`64 MiB` / `1,024` entries), zero-reencode `.png` / `.webp` raw passthrough, and `Cache-Control: private, max-age=31536000, immutable` for current `?v=` static sprite requests (`apps/tauri/src-tauri/src/lib.rs` forwards `path_and_query()` into `handle_emuera_asset_request`).
     - Verified by [sprite_cache_integration.rs](../apps/tauri/src-tauri/tests/sprite_cache_integration.rs) (`only_current_static_assets_are_immutable`).
   - **Console DOM Virtualization (`apps/tauri/frontend/renderer.mjs` V1–V7)**:
     - Offscreen 256-row `.line-chunk` elements swap to measured placeholders while keeping row elements in JS memory, releasing offscreen `<img data-sprite>` sources, and restoring chunks lazily via `IntersectionObserver` or synchronously via `revealRow(...)` for selection/scroll/search. Log search scans `rowCount()` / `rowText()` without re-attaching offscreen chunks until a hit is focused.
     - Verified by [virtualize.test.mjs](../apps/tauri/frontend/virtualize.test.mjs) and [qol_v018.test.mjs](../apps/tauri/frontend/qol_v018.test.mjs).
