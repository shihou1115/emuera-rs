# emuera-rs v0.2.2 開発ロードマップ

- **ベースコミット**: `master`（`cdbd7db` / `v0.2.1`）
- **対象リポジトリ**: `emuera-rs`

## マイルストーン全体像

| バージョン | 位置づけ | 主な内容 |
|---|---|---|
| **`v0.2.2`** | **品質仕上げ・描画精度・実機安定化** | `v0.2.1` 公開後検証、CI / ドキュメント同期、HTML `<div>` / アイランド精度向上、マルチモニター / 異 DPI / 長時間ソーク、バリアント深掘り・互換サーベイ選別修正 |
| **`v0.2.3`** | **構造負債の解消（純粋リファクタ）** | 旧ロードマップ候補 D の 2,000 行超モジュール分割（挙動不変・テスト完全一致、機能追加なし） |
| **`v0.2.4`** | **AI 機能強化** | `v0.2.3` で整理した `ai/`・`comfyui/`・`commands/` の上に LLM / ComfyUI / AI アシスト関連機能を追加 |

> 本計画は **Phase 1 + Phase 2 + リリース仕上げ** を `v0.2.2` のスコープとし、旧 Phase 3（構造分割）は `v0.2.3`、AI 機能強化は `v0.2.4` へ分離する。

---

## 体制・進行ルール

- 機能修正・描画改善（`v0.2.2`）と大規模モジュール分割（`v0.2.3`）を同一ブランチ／同一 PR に混ぜない。
- タスク粒度は **XS / S / M（変更 1〜5 ファイル目安）** を維持し、チェックポイントごとに自動テストを通す。
- `v0.2.1` 準備時の教訓を踏まえ、**デバッグ構成での `cargo test --locked --workspace` を全チェックポイントで必須**とする（`--release` のみでは符号付きオーバーフローを検知できないため）。

---

## Phase 1: 公開後検証・CI 強化・ドキュメント同期

先行して土台と既知の小さな不整合を片付ける。Task 1.1〜1.4 はファイル境界が競合しないため並行実施できる。

### Task 1.1: 本番自己更新（`v0.2.0 → v0.2.1`）と旧リリース経路の実機検証
`v0.2.1` が公開リリースとなったため、[STABILITY_CHECKLIST_V0_2_0.md](STABILITY_CHECKLIST_V0_2_0.md) 第 6 節の未確認経路に準じて本番アップデート経路を検証し、不具合があれば修正する。

- **受け入れ条件**:
  - [x] Windows x64 で `v0.2.0` 配布 GUI から `v0.2.1` を検出し、SHA-256 検証・自己置換・再起動後に設定と既存セーブを保持して再開できる
  - [x] Linux x64 で `v0.2.0` から `v0.2.1` の `.tar.gz` 検出・案内表示・手動更新後の再開を確認する
  - [x] 不具合が見つかった場合は原因を修正し、回帰テストを追加する（2026-12-16 検証で不具合なし）
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri --test updater_v018_integration`
  - `node --test apps/tauri/frontend/updater_v018.test.mjs`
  - 手動確認: 隔離プロファイル上の `v0.2.0` → `v0.2.1` 本番更新経路
- **依存**: なし
- **変更見込みファイル（不具合時）**:
  - `apps/tauri/src-tauri/src/updater.rs`
  - `apps/tauri/frontend/dialogs-updater.mjs`
  - `docs/STABILITY_CHECKLIST_V0_2_0.md`（記録追記する場合）
- **規模**: S（主に実機確認、修正時も 1〜2 ファイル）

### Task 1.2: Linux（WSLg）での `v0.2.1` 配布版実機確認
`v0.2.1` で入った 60 コミット（`zlib-rs`、16×16 タイル化、`HTML_PRINT_ISLAND` レイヤー、非 Windows パス解決・フォント探索）を Linux 配布アーカイブ（`emuera-rs-v0.2.1-linux-x64.tar.gz`）で実機検証する。

- **受け入れ条件**:
  - [x] 同梱デモ「喫茶ひだまり」および実ゲームで起動・セーブ／ロード・終了に異常がない（同梱デモ GUI/CLI・合成機能テストで確認、[LINUX_STABILITY_V0_2_1.md](LINUX_STABILITY_V0_2_1.md)）
  - [x] `GDRAWTEXT` の日本語描画と WebAudio 音声再生、メモリ推移に問題がない（合成テストで `Noto Sans CJK JP` 描画、CLI ベンチとデモ GUI 完走を確認; 音声の実聞こえ方と長時間プレイは既存範囲外）
  - [x] 不具合や差異があれば原因を修正し、Linux 側テストまたは記録を更新する（記録追加・不具合なし）
- **確認コマンド**:
  - WSL / Linux 実機上で `SHA256SUMS.txt` 照合後に `./emuera-rs` を起動・操作
  - `cargo test --locked --workspace`
- **依存**: なし
- **変更見込みファイル**: 検証記録（新規または既存ドキュメント）。不具合発見時は該当クレート
- **規模**: S

### Task 1.3: CI への Python スクリプトテスト組み込み
現在ローカル実行のみとなっている `scripts/test_*.py`（24 件）を CI に追加し、スモーク・ソーク補助スクリプトの破壊を自動検知する。

- **受け入れ条件**:
  - [x] [.github/workflows/ci.yml](../.github/workflows/ci.yml) の `ubuntu-latest` / `windows-latest` 両方で `python -m unittest discover -s scripts -p "test_*.py"` が実行される
  - [x] 両 OS で外部バリアントデータに依存せずグリーンで通過する（Windows / WSL ローカル通過済み、PR #37 の GitHub Actions CI `ubuntu-latest` / `windows-latest` 両方で通過・マージ済み）
- **確認コマンド**:
  - `python -m unittest discover -s scripts -p "test_*.py"`
  - GitHub Actions `CI` ワークフロー（PR 上で `ubuntu-latest` / `windows-latest` 成功）
- **依存**: なし
- **変更見込みファイル**:
  - `.github/workflows/ci.yml`
- **規模**: XS（1 ファイル）

### Task 1.4: ドキュメントの最新化・記述不整合の解消
`v0.2.0`〜`v0.2.1` の実装・監査結果と仕様書のズレを解消する。

- **受け入れ条件**:
  - [x] [EM_EE_COMPAT_PLAN.md](EM_EE_COMPAT_PLAN.md) の §4.4（`HTML_STRING*`）・§6.3（`TOOLTIP_IMG`/`TOOLTIP_FORMAT`）・§7.3（`GDRAWTEXT` 縁取り・再起動時 BGM 停止）について、§8.4 で解消済みの旨を同期し矛盾をなくす
  - [x] [COMFYUI_GUIDE.md](COMFYUI_GUIDE.md) に、`{{prompt}}` テンプレートでもリクエストの `width` / `height` / `seed` が適用される仕様（テンプレート固定 `seed` 保持ルール含む）を明記する（[AUDIT_164_SUMMARY.md](AUDIT_164_SUMMARY.md) 記載事項の反映）
  - [x] [ARCHITECTURE.md](ARCHITECTURE.md) に、`v0.2.1` で追加した `crates/emuera-content/src/canvas.rs`、`crates/emuera-script/src/program/packed.rs`、`crates/emuera-core/src/{html_text.rs,text.rs}` の責務を追記する
- **確認コマンド**:
  - リンク切れやセクション参照整合の目視確認
- **依存**: なし
- **変更見込みファイル**:
  - `docs/EM_EE_COMPAT_PLAN.md`
  - `docs/COMFYUI_GUIDE.md`
  - `docs/ARCHITECTURE.md`
- **規模**: S（3 ファイル）

### Checkpoint 1（Phase 1 完了基準）
- [x] `cargo clippy --locked --workspace --all-targets -- -D warnings` 警告ゼロ
- [x] `cargo test --locked --workspace`（デバッグ）失敗ゼロ
- [x] `node --test`（`apps/tauri/frontend`）全件通過
- [x] `python -m unittest discover -s scripts -p "test_*.py"` がローカルおよび CI（両 OS）で通過
- [x] `v0.2.0 → v0.2.1` 更新経路と Linux 配布版の動作確認が完了

---

## Phase 2: 互換性・描画精度・実機安定化

`v0.2.1` 時点で「未検証・近似・未確認」として残っているユーザー体感影響の大きい箇所を詰める。各タスクは機能単位の小さな PR に分割する。

### Task 2.1: HTML `<div>` レイアウトと `HTML_PRINT_ISLAND` の描画精度向上
[EM_EE_COMPAT_PLAN.md](EM_EE_COMPAT_PLAN.md) に残る HTML `<div>` レイアウトとリサイズ連動を実機検証し、視覚差・崩れを解消する。

- **受け入れ条件**:
  - [x] EM+EE サンプル（`ERB/カラム機能(div).ERB` 等）および `eraFL` のスキル／クエスト／領内活動画面・`HTML_PRINT_ISLAND` 重畳表示について、幅・折り返し・入れ子・リサイズ／ズーム後の再描画（`CLIENTHEIGHT()` 連動含む）を `tauri-driver` WebView2 実機で確認済み
  - [x] 見つかったレイアウト崩れ・クリック座標ずれ・レイヤー順不整合（`depth` z-index 反転、重なる透明／右寄せ空白 `<div>` や空 `PRINTL` 行によるクリック阻害、位置指定行上の `display='absolute'` 横ずれ、CSS zoom 下での VVII `absolute-lefttop`/`absolute-leftbottom` 原点ずれ、起動直後の `CLIENTWIDTH`/`CLIENTHEIGHT` 未同期）を修正済み
  - [x] `emuera-console` / `apps/tauri/frontend` に回帰テストを追加済み
- **確認コマンド**:
  - `cargo test --locked -p emuera-console`
  - `cargo test --locked -p emuera-runtime`
  - `Push-Location apps/tauri/frontend; node --test; Pop-Location`
  - 手動 / GUI 確認: EM+EE サンプルと `eraFL` スキル・クエスト画面のスクリーンショット目視確認
- **依存**: Task 1.4（互換ドキュメントの現状把握後が望ましい）
- **変更ファイル**:
  - `crates/emuera-console/src/html.rs`
  - `apps/tauri/frontend/app.mjs`
  - `apps/tauri/frontend/renderer.mjs`
  - `apps/tauri/frontend/styles.css`
  - `apps/tauri/frontend/em_phase4.test.mjs` / `frontend.test.mjs`
- **規模**: M（3〜5 ファイル）

### Task 2.2: マルチモニター／異 DPI ウィンドウ復元と長時間高負荷メモリ検証
[STABILITY_CHECKLIST_V0_2_0.md](STABILITY_CHECKLIST_V0_2_0.md) と [BENCHMARK_V0_2_1.md](BENCHMARK_V0_2_1.md) で「未確認」とされた OS・長時間条件を検証し、境界不具合を潰す。

- **受け入れ条件**:
  - [x] 異なる DPI スケールのモニター間移動・保存後の再起動・接続モニター切断時の復元（[`ui_state.rs`](../apps/tauri/src-tauri/src/ui_state.rs) のクランプと座標系）に異常がないこと、また発見した境界ケースの単体テストを追加する（2 パス異 DPI 復元・起動時追跡猶予・`SetWindowPos` 異 DPI 論理サイズ再適用・実機 3 モニター復元を確認。[MEMORY_STRESS_V0_2_2.md](MEMORY_STRESS_V0_2_2.md)）
  - [x] 大量キャラクター配列（512 要素以上の後半書き込み）と多数の `GCREATE` 描き直しが続く長時間プレイ条件を `gui_soak.py` またはベンチシナリオで計測し、RSS / プライベートメモリの高止まりがあればタイル回収・展開ポリシーを調整する（後半 0 書き込みの非展開化、`GGETCOLOR`/`SPRITEGETCOLOR` のタイル直接読み出し、`dispose_graphics` のエントリ削除と待機時タイル回収・容量縮小を実装し CLI＋GUI ソークで確認。[MEMORY_STRESS_V0_2_2.md](MEMORY_STRESS_V0_2_2.md)）
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri --test ui_state_integration`
  - `cargo test --locked -p emuera-content`
  - GUI / CLI 計測（`scripts/gui_soak.py` 等、測定手順を `docs/` に記録 → [MEMORY_STRESS_V0_2_2.md](MEMORY_STRESS_V0_2_2.md)）
- **依存**: Checkpoint 1
- **変更ファイル**:
  - `apps/tauri/src-tauri/src/ui_state.rs` / `commands.rs` / `tests/ui_state_integration.rs`
  - `crates/emuera-content/src/{canvas.rs,image_ops.rs,resources.rs,tests.rs}`
  - `crates/emuera-runtime/src/process/graphics.rs`
  - `crates/emuera-data/src/character.rs`
  - `docs/MEMORY_STRESS_V0_2_2.md` / `docs/ROADMAP_V0_2_2.md` / `docs/STABILITY_CHECKLIST_V0_2_0.md`
- **規模**: M（2〜4 ファイル）

### Task 2.3: バリアント深掘り試験（戦闘・長期経路）と互換サーベイ残件の選別修正
[VARIANTS_V0_2_1.md](VARIANTS_V0_2_1.md) で対象外・未通過だった実ゲーム経路（`eraFL` 仲間同行・戦闘、各作品の中盤メニュー等）と `compat_survey` の未検証・差分項目から実害のある不具合を優先順に修正する（詳細は [VARIANTS_V0_2_2.md](VARIANTS_V0_2_2.md)）。

- **受け入れ条件**:
  - [x] 追加確認対象（`eraFL` 仲間同行・戦闘、`era_test` 主要バリアントの未踏分岐）の再現手順・入力列を確定し、`variant_smoke.py` または新規統合テストへ組み込む
  - [x] `compat_survey` の残件から本家仕様との差異（実ゲームに影響するもの）を選別し、1〜数件単位の小 PR で修正＋回帰テストを追加する
  - [x] 既存の 11 バリアントスモーク（`variant_smoke.py --existing-saves`）と `era紅魔館protoNTR` に回帰が発生しない
- **確認コマンド**:
  - `cargo test --locked --workspace`
  - `cargo test --release --locked --workspace`
  - `cargo build --release --locked -p emuera-cli`
  - `python -B scripts/variant_smoke.py 'E:\AI_temp\era_test' 'target\tmp\variants-v022' --existing-saves`（手元検証環境）
  - `python -B scripts/compat_survey/run_survey.py ...`（該当時）
- **依存**: Checkpoint 1
- **変更見込みファイル**: 発見した個別の命令／式関数／ランタイム箇所と対応テスト（小 PR 単位で 2〜4 ファイルずつ）
- **規模**: M（小 PR に分割して実施）

### Checkpoint 2（Phase 2 完了・リリース準備直前基準）
- [x] `cargo clippy --locked --workspace --all-targets -- -D warnings` 警告ゼロ
- [x] `cargo test --locked --workspace`（デバッグ）全件通過
- [x] `cargo test --release --locked --workspace` 全件通過
- [x] `node --test`（`apps/tauri/frontend`）および `python -m unittest discover -s scripts -p "test_*.py"` 全件通過
- [x] `variant_smoke.py --existing-saves` 11/11 通過

---

## リリース仕上げ（`v0.2.2`）

### Task 2.4: `v0.2.2` バージョン更新・リリースノート作成・ドラフトリリース
- **受け入れ条件**:
  - [x] `Cargo.toml` / `Cargo.lock`（ワークスペース内 9 クレートのみ）/ `apps/tauri/src-tauri/tauri.conf.json` を `0.2.2` に更新
  - [x] `docs/RELEASE_NOTES_V0_2_2.md` を作成し、`python scripts/package-release.py check-version --tag v0.2.2` およびパッケージング／リリースノート予行を通過
  - [ ] `master` への PR で `ubuntu-latest` / `windows-latest` CI 通過後にマージし、`v0.2.2` タグからドラフトリリースを生成・確認する
- **依存**: Checkpoint 2
- **規模**: S（バージョン定義・リリースノート等）

---

## 今後のマイルストーン（スコープ外・計画済みの分離先）

### `v0.2.3`: 構造負債の解消（旧 Phase 3 / 候補 D・純粋リファクタ）
機能追加や仕様変更を含めず、**テスト・セーブバイト列・スモーク出力の完全一致**を条件に 2,000 行超のプロダクションファイル（現在 9 本）を責務ごとのサブモジュールへ段階分割する。1 ファイル＝1 PR で並行可能。

- **優先対象（旧候補 D の 4 本、`v0.2.4` の AI 拡張に先行）**:
  1. `apps/tauri/src-tauri/src/ai.rs`（2,423 行）→ `ai/`
  2. `crates/emuera-llm/src/comfyui.rs`（2,408 行）→ `comfyui/`
  3. `apps/tauri/src-tauri/src/commands.rs`（2,389 行）→ `commands/`
  4. `crates/emuera-console/src/html.rs`（2,265 行）→ `html/`
- **残る 2,000 行超プロダクションファイル（余裕があれば `v0.2.3` 後半、または `v0.2.3+`）**:
  - `crates/emuera-script/src/arg_builder.rs`（2,367 行）
  - `crates/emuera-script/src/var_eval.rs`（2,166 行）
  - `crates/emuera-core/src/config.rs`（2,152 行）
  - `crates/emuera-data/src/constant.rs`（2,042 行）
  - `apps/tauri/src-tauri/src/session.rs`（2,024 行）

### `v0.2.4`: AI 関連の機能強化
`v0.2.3` で `ai.rs`・`comfyui.rs`・`commands.rs` のモジュール分割が完了した前提で、LLM / ComfyUI / AI アシスト関連の新機能・UX 改善・プロンプト／設定拡張を実施する（具体仕様は `v0.2.3` 完了時に設計）。

---

## 並行作業とリスク管理

### 並行化の方針
- **並行可能**: Phase 1 の Task 1.1〜1.4（互いに編集ファイルが独立）。Phase 2 の Task 2.1（描画／HTML）と Task 2.2（ウィンドウ復元／メモリ）は変更領域が分かれており並行可能。
- **順次実施推奨**: Task 2.3 の各バグ修正は `crates/emuera-script` / `crates/emuera-runtime` に集中するため、小 PR ごとにテストを通して順次統合する。

### リスクと対策
| リスク | 影響 | 対策 |
|---|---|---|
| `--release` のみのテスト実行によるデバッグパニック見逃し | 高 | 全チェックポイントで `cargo test --locked --workspace`（デバッグ）と `--release` の両方を実行 |
| Phase 2（仕様・描画修正）と `v0.2.3`（構造分割）の混在 | 高 | ブランチ・リリース単位を厳格に分離し、`v0.2.2` では構造分割を行わない |
| 実ゲーム環境（`E:\AI_temp\era_test` 等）の誤変更 | 高 | 原本フォルダは厳格に読み取り専用とし、コピー先でのみスモーク／検証を実行 |
| GPU 競合（LM Studio / ComfyUI / Strata の併用） | 中 | 1 枚 GPU（VRAM 16GB）運用のため、ローカルモデル検証前後で不要プロセスの起動・停止を明示管理する |
