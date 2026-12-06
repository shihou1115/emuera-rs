# emuera-rs v0.1.6 性能・メモリベースライン計測 (`examples/llm-demo`)

Wave 2 Track A（速度・メモリ最適化）の前後比較基準として、`v0.1.6`（`8f313c9`）時点で `emuera-cli bench` により実測したベースラインを記録する。

## 計測環境・再現コマンド

- **ベースコミット**: `8f313c9` (`v0.1.6`)
- **対象ゲーム**: `examples/llm-demo`（`喫茶ひだまり　～emuera-rs LLM連携デモ～`）
- **OS / プラットフォーム**: `windows`
- **CPU**: `Intel(R) Core(TM) Ultra 7 265K`
- **Rust コンパイラ**: `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- **メモリ計測方式**: Windows `K32GetProcessMemoryInfo` (`WorkingSetSize` / `PeakWorkingSetSize`, KiB 換算; Linux 環境では `/proc/self/status` の `VmRSS` / `VmHWM`)

### 再現コマンド

```sh
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

既定設定により `runs = 3`, `steps_budget = 50` ターン, `max_steps_budget = 1000000` ステップで計測される。

---

## サマリー（3 回計測）

| 指標 | Min | Median | Mean | Max |
|---|---:|---:|---:|---:|
| ロード時間 `load_ms` (ms) | 3.6631 | 3.6714 | 4.0481 | 4.8099 |
| 実行時間 `exec_ms` (ms) | 2.5710 | 2.6000 | 2.8306 | 3.3208 |
| 合計時間 `total_ms` (ms) | 6.2424 | 6.2631 | 6.8787 | 8.1307 |

- **1 ランあたりターン数 (`turns_per_run`)**: `50`（終了条件: `turns_reached`）
- **1 ランあたり VM ステップ数 (`vm_steps_per_run`)**: `662`
- **平均実行スループット (`steps_per_sec_mean`)**: `237150.77` steps/s
- **メモリサマリー**:
  - プロセス最大 Working Set (`peak_kib`): `13904 KiB`
  - 計測完了後 Working Set (`current_kib`): `9044 KiB`
  - ロード後平均 / 最大 (`after_load_mean_kib` / `after_load_max_kib`): `12124.0 KiB` / `12532 KiB`
  - 実行後平均 / 最大 (`after_run_mean_kib` / `after_run_max_kib`): `13856.0 KiB` / `13904 KiB`
  - ロード増分平均 (`load_delta_mean_kib`): `4025.3 KiB`

---

## ラン別実測値

| Run | Outcome | Turns | VM Steps | Load (ms) | Exec (ms) | Total (ms) | ms/turn | Steps/s | Before (KiB) | After Load (KiB) | After Run (KiB) | After Drop (KiB) | Peak (KiB) | Warnings |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | `turns_reached` | 50 | 662 | 4.8099 | 3.3208 | 8.1307 | 0.0664 | 199349.55 | 6232 | 11316 | 13772 | 9020 | 13772 | 0 |
| 2 | `turns_reached` | 50 | 662 | 3.6631 | 2.6000 | 6.2631 | 0.0520 | 254615.38 | 9028 | 12524 | 13892 | 9032 | 13892 | 0 |
| 3 | `turns_reached` | 50 | 662 | 3.6714 | 2.5710 | 6.2424 | 0.0514 | 257487.36 | 9036 | 12532 | 13904 | 9032 | 13904 | 0 |

---

## 生 JSON 出力（実測値）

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
      "load_ms": 4.8099,
      "exec_ms": 3.3208,
      "total_ms": 8.130700000000001,
      "ms_per_turn": 0.066416,
      "steps_per_sec": 199349.55432425922,
      "memory_before_kib": 6232,
      "memory_after_load_kib": 11316,
      "memory_after_run_kib": 13772,
      "memory_after_drop_kib": 9020,
      "load_memory_delta_kib": 5084,
      "run_memory_delta_kib": 2456,
      "peak_memory_kib": 13772,
      "warnings_count": 0
    },
    {
      "run_index": 2,
      "outcome": "turns_reached",
      "turns": 50,
      "vm_steps": 662,
      "load_ms": 3.6631,
      "exec_ms": 2.6,
      "total_ms": 6.2631,
      "ms_per_turn": 0.052000000000000005,
      "steps_per_sec": 254615.38461538462,
      "memory_before_kib": 9028,
      "memory_after_load_kib": 12524,
      "memory_after_run_kib": 13892,
      "memory_after_drop_kib": 9032,
      "load_memory_delta_kib": 3496,
      "run_memory_delta_kib": 1368,
      "peak_memory_kib": 13892,
      "warnings_count": 0
    },
    {
      "run_index": 3,
      "outcome": "turns_reached",
      "turns": 50,
      "vm_steps": 662,
      "load_ms": 3.6714,
      "exec_ms": 2.5709999999999997,
      "total_ms": 6.2424,
      "ms_per_turn": 0.051419999999999993,
      "steps_per_sec": 257487.3590042785,
      "memory_before_kib": 9036,
      "memory_after_load_kib": 12532,
      "memory_after_run_kib": 13904,
      "memory_after_drop_kib": 9032,
      "load_memory_delta_kib": 3496,
      "run_memory_delta_kib": 1372,
      "peak_memory_kib": 13904,
      "warnings_count": 0
    }
  ],
  "summary": {
    "load_ms": {
      "min": 3.6631,
      "median": 3.6714,
      "mean": 4.048133333333333,
      "max": 4.8099
    },
    "exec_ms": {
      "min": 2.5709999999999997,
      "median": 2.6,
      "mean": 2.8306,
      "max": 3.3208
    },
    "total_ms": {
      "min": 6.2424,
      "median": 6.2631,
      "mean": 6.878733333333334,
      "max": 8.130700000000001
    },
    "vm_steps_per_run": 662,
    "turns_per_run": 50,
    "steps_per_sec_mean": 237150.76598130746,
    "memory": {
      "current_kib": 9044,
      "peak_kib": 13904,
      "after_load_mean_kib": 12124.0,
      "after_run_mean_kib": 13856.0,
      "after_load_max_kib": 12532,
      "after_run_max_kib": 13904,
      "load_delta_mean_kib": 4025.3333333333335
    }
  }
}
```
