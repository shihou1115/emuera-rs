# v0.2.2 マルチモニター／異 DPI ウィンドウ復元・長時間高負荷メモリ検証記録

- **実施日**: 2026-12-16
- **対象**: `v0.2.2` Phase 2 Task 2.2（[ROADMAP_V0_2_2.md](ROADMAP_V0_2_2.md)）
- **検証環境**: Windows 10/11 x64、3 モニター環境
  - `\\.\DISPLAY2`: `[-3840, 0 .. -1920, 1080]`（作業領域 `height = 1032`、96 DPI / 100%）
  - `\\.\DISPLAY3`: `[-1920, 0 .. 0, 1080]`（作業領域 `height = 1032`、96 DPI / 100%）
  - `\\.\DISPLAY1`（プライマリ）: `[0, 0 .. 1920, 1080]`（作業領域 `height = 1032`、96 DPI / 100%）

---

## 1. マルチモニター／異 DPI ウィンドウ復元

### 1.1 修正内容

- [`apps/tauri/src-tauri/src/ui_state.rs`](../apps/tauri/src-tauri/src/ui_state.rs):
  - `restore_main_window` を `RestoreWindowOps` トレイト経由の 2 パス復元 `apply_restored_window_geometry` に整理し、① `set_size` → ② `set_position` で対象モニターへ移動させた直後、移動先モニターの `scale_factor()` と非クライアント枠サイズ `frame = outer_size - inner_size` を再取得して `clamp_framed_window` を再計算・補正するようにした（`WM_DPICHANGED` による物理サイズ伸縮と枠・タイトルバー厚増加への追従）。同一 DPI の場合は不要な 2 パス目呼び出しを省略する。
  - `restore_main_window` 全体を `store.with_tracking_paused` で囲み、復元直後の `TRACKING_POST_APPLY_GRACE`（250 ms）中および `Resized` で幅または高さが 0 の遷移（および `UiStateStore::record` での `0` サイズ渡し）が起動時既定値や最小化座標（`-32000`）で保存状態を上書きしないようにした。
- [`apps/tauri/src-tauri/src/commands.rs`](../apps/tauri/src-tauri/src/commands.rs):
  - `set_config_window_position` で `SetWindowPos=YES` により別 DPI モニターへ移動して `scale_factor()` が変化した場合、2 回目のクランプ前に `LogicalSize(inner_width, inner_height)` を再適用してから位置を確定するようにした。

### 1.2 単体・統合テスト（模擬異 DPI 含む）

手元の実機 3 モニターはすべて 96 DPI（100%）のため、異なる DPI スケール（100% ↔ 150% ↔ 200%）で `WM_DPICHANGED` が物理サイズと非クライアント枠厚を変化させる挙動は `FakeMixedDpiWindow` を用いた決定論的単体テストで検証した。

- `cargo test --locked -p emuera-tauri --lib ui_state`: 20 件通過
  - `mixed_dpi_restore_corrects_os_rescale_and_frame_thickness`（100% → 150% 右モニター移動時の OS リスケール補正）
  - `mixed_dpi_left_negative_monitor_avoids_straddle_and_clamps_bottom_taskbar`（負座標左 150% モニターでの跨ぎ回避・枠厚増加によるタスクバー下端 +29 px クランプ）
  - `mixed_dpi_downscale_200_to_100_and_maximized_order`（200% → 100% 縮小補正と表示前最大化順序）
  - `same_dpi_restore_skips_redundant_pass_two_calls`
  - `startup_tracking_grace_suppresses_delayed_default_resize`
  - `maximized_move_distinguishes_borders_from_a_normal_move`（150%/200% DPI の最大化枠・上側タスクバー対応含む）
- `cargo test --locked -p emuera-tauri --test ui_state_integration`: 10 件通過
  - `multi_monitor_negative_offsets_taskbar_and_boundary_overlap`（3 画面負座標・100×50 / 99×50 境界・超狭小モニターの飽和・1.5 倍論理配置クランプ）
  - `zero_sized_or_minimized_updates_do_not_clobber_saved_geometry`

### 1.3 実機 3 モニター復元確認（Windows 100% × 3、隔離プロファイル）

`emuera-tauri.exe`（リリースビルド）を `soak_windows_profile.py` で隔離した一時 `APPDATA` / `LOCALAPPDATA` / `WEBVIEW2_USER_DATA_FOLDER` 上で起動し、Win32 `GetWindowRect` / `GetClientRect` / `IsZoomed` / `MonitorFromWindow` と終了後 `ui_state.json` を確認した。

| ケース | 入力 `ui_state.json` | 観測外寸・クライアント寸法 | 配置モニター | 終了後保存値 |
|---|---|---|---|---|
| 負座標セカンダリ通常 | `(-1600, 120, 900×650, max=false)` | `[-1600, 120, -684, 829]` / client `900×650` | `\\.\DISPLAY3` | 入力通り保持 |
| 左端タスクバー下端はみ出し | `(-3600, 700, 900×650, max=false)` | `[-3600, 323, -2684, 1032]` / client `900×650` | `\\.\DISPLAY2` (`work_bottom=1032`) | 入力通り保持 |
| 非接続・画面外フォールバック | `(5000, 200, 900×650, max=false)` | `[502, 161, 1418, 870]` / client `900×650` | `\\.\DISPLAY1`（プライマリ中央） | 入力通り保持 |
| 負座標セカンダリ最大化 | `(-1600, 120, 900×650, max=true)` | `[-1928, -8, 8, 1040]` / `IsZoomed=true` | `\\.\DISPLAY3` | 通常矩形保持＋`max=true` |

---

## 2. 長時間高負荷メモリ検証（大型配列・`GCREATE` 描き直し）

### 2.1 計測で見つかった問題と修正内容

修正前の計測で、次の 3 点が高メモリ・高負荷要因として確認された。

1. **512 要素以上のキャラクター配列への後半（`index >= len / 2`）の 0 書き込みが全行を確保していた**
   - 修正（[`crates/emuera-data/src/character.rs`](../crates/emuera-data/src/character.rs)）: `set_element_1d` で未確保行または `prefix` 長以後の要素に `0` を書き込む場合、`index >= len / 2` でも実配列を展開せず即時 return する。合わせて `reset_default` も定型長の 1 次元配列を `OnceLock::take()` で解放する。
2. **タイル化済みキャンバスへの `GGETCOLOR` / `SPRITEGETCOLOR` が画像全体を展開していた**
   - 修正（[`crates/emuera-content/src/canvas.rs`](../crates/emuera-content/src/canvas.rs)、[`image_ops.rs`](../crates/emuera-content/src/image_ops.rs)、[`resources.rs`](../crates/emuera-content/src/resources.rs)）: `Canvas::get_color` / `Tiles::get_color` を追加し、展開済みピクセルが無い場合は対象 16×16 タイル 1 枚から 1 画素だけを読み出し、全ピクセル展開を不要にした。
3. **`GDISPOSE` と `TileStore::prune()` の回収・縮小不足**
   - 修正（[`crates/emuera-content/src/canvas.rs`](../crates/emuera-content/src/canvas.rs)、[`resources.rs`](../crates/emuera-content/src/resources.rs)、[`crates/emuera-runtime/src/process/graphics.rs`](../crates/emuera-runtime/src/process/graphics.rs)）:
     - `GDISPOSE` を `ContentStore::dispose_graphics` に移し、同一 `graphics_epoch` の `SpriteG` 復活規約（H1 互換）を維持したまま `self.graphics` からエントリを削除し、空き過多時にマップ容量を縮小する。
     - 描画・破棄時に `tiles_dirty` を立て、待機中ピクセルが `IDLE_DECODED_GRAPHICS_BYTES`（16 MiB）以下でも `compact_idle_graphics` 時に孤立タイルを `prune()` ＋ OS へメモリ返却（`reclaim_memory()`）するようにした。
     - `TileStore::prune` もバースト後にハッシュ表の過剰バケットを縮小する（`capacity() > (len * 4).max(4096)`）。

### 2.2 CLI ベンチマーク比較（修正前 → 修正後）

合成ワークロード 5 本を `emuera-cli bench <dir> --runs 1 --steps <N> --max-steps 100000000 --json` で実行し、`emuera-cli` の終了時作業セットと並行サンプリング（5 ms 間隔、`psutil`）の RSS・Windows Private Commit を記録した（`warnings = 0`）。

| シナリオ | 内容 | 時点 | 修正前 `after_run` / `peak_priv` | 修正後 `after_run` / `peak_priv` | 実行時間 (`exec_ms`) |
|---|---|---|---:|---:|---:|
| `char_upper_zero` | 1,000 人 × `CFLAG`/`TCVAR`（10,000 要素）後半 `5000..9999` への 0 書込 × 60 ターン | `@60` | `109.98` / `190.77` MiB | **`15.00`** / **`24.99`** MiB | `334.2` → **`258.6` ms** |
| `char_stress` | 500 人・前半→後半 0 書込 (`@40`)→後半非 0 書込 (`@80..@120`)→前半 (`@140`) | `@40` | `36.75` / `91.64` MiB | `32.77` / `54.52` MiB | `47.5` → `45.2 ms` |
| `char_stress` | 同上・500 人の後半非 0 (`CFLAG:5000..9999`) 定常書き込み帯 | `@120` | `41.12` / `106.22` MiB | `37.26` / `64.69` MiB | `255.0` → `247.2 ms` |
| `gfx_ggetcolor` | 60 面 512×512（タイル化済）へ 50 回/面×60 ターン `GGETCOLOR` | `@60` | 終了前作業 RSS `68.89` / 終端 priv `79.21` MiB | **`11.78`** / **`16.38`** MiB | `1233.6` → **`115.8` ms** |
| `gfx_dispose_below` | 24 面初期タイル化後、毎ターン 1 面 `GDISPOSE`＋1 面 512×512 生成 × 240 ターン | `@240` | `27.15` / peak `46.09`（priv `54.63`）MiB | `24.45` / peak **`37.14`**（priv `42.70`）MiB | `339.5` → `349.6 ms` |
| `gfx_heavy_churn` | 毎ターン連番 ID で 24 面 512×512 生成・`GDRAWG`・次ターン全 `GDISPOSE` × 100 ターン | `@100` | `12.77` / priv `47.96` MiB | **`11.80`** / priv **`43.33`** MiB | `1137.8` → `1142.1 ms` |

### 2.3 実 GUI（WebView2 + `gui_soak.py`）高負荷ソーク

修正後リリース版 `emuera-tauri.exe` に対し、500 キャラの `TCVAR` 後半 0 書込・`CFLAG` 後半非 0 書込と、毎ターン 24 面 512×512 の `GDISPOSE`/`GCREATE`/`GCLEAR`/`GFILLRECTANGLE`/`GDRAWG`/`GGETCOLOR`・動的 `SPRITECREATE`・HTML `<img src='STRESS_SPRITE'>` 表示を行う合成ゲームを `scripts/gui_soak.py --minutes 1.5 --pace 0.3 --heap-minutes 0.5` で連続実行した。

- **実行結果**: `status: passed`、90.2 秒で 185 サイクル（累計 4,464 面の生成と 4,440 面の破棄）、エラー／診断 0 件
- **本体 (`emuera-tauri.exe`) メモリ推移**:
  - Private Commit: 起動初期 `119.07 MiB`（5.3s）→ `106.29 MiB`（15.3s）→ `107.10 MiB`（45.7s）→ `107.44 MiB`（86.1s、後半 70 秒は 106.3〜107.4 MiB で横ばい）
  - RSS: `46.01 MiB`（5.3s）→ `67.59 MiB`（55.7s）→ `67.91 MiB`（86.1s、後半横ばい）
- **WebView2 合計 RSS**: `365.10 MiB`（5.3s）→ `435.98 MiB`（55.7s）→ `437.21 MiB`（86.1s）、GC 後 JS ヒープ使用量 `1.73 MB → 2.43 MB`（ヒープ上限 `2.88 MB`）
- **応答時間（185 入力）**: 中央値 `0.250 s`、95 パーセンタイル `0.265 s`、最大 `0.281 s`（WebDriver ポーリング間隔 0.2 s 込み）
