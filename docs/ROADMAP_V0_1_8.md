# emuera-rs v0.1.8 開発ロードマップ

`v0.1.7`（ベースコミット `067a39a`）を起点とした `emuera-rs v0.1.8` の開発計画。
必須 3 本柱（**診断パッチの直接ファイル適用・バックアップ/Undo・ERB 再読込**、**静的解析クイック修正バッジ & `file:line` オープナー**、**メモリ使用量の削減・高速化**）と、採用候補 A〜E（**差分 ERB ホットリロード**、**静的解析ルール拡充**、**自動アップデータ仕上げ**、**プレイヤー向け QoL**、**巨大ファイル分割・旧ブランチ棚卸し**）を **4 つの Wave** に分けて段階的に実施する。

---

## 全体構成と進行方針

| Wave | テーマ | 主な目的 |
|---|---|---|
| **Wave 1** | 計測基盤・構造整理・共通契約確定 | 大規模ベンチ拡張と v0.1.7 ベースライン計測、巨大ファイル分割 & 旧ブランチ棚卸し、パッチ適用 / Undo / エディタ起動 / 差分リロードの IPC 契約策定 |
| **Wave 2** | 3 トラック並行開発 | Track A（メモリ削減・高速化）、Track B（パッチ直接適用/Undo + バッジ・`file:line` オープナー + 静的解析ルール拡充）、Track C（差分 ERB ホットリロード） |
| **Wave 3** | アップデータ仕上げ・QoL・5 言語 UI 同期 | Track D（`emuera-rs.exe` 自動アップデータの進捗/リトライ改善 & 実パッケージ結合テスト）、Track E（ログ検索強化・ウィンドウ/ズーム/エディタ設定永続化・パッチ適用履歴 UI・5 言語辞書パリティ同期） |
| **Wave 4** | 計測比較・実機回帰・`v0.1.8` リリース | `docs/BENCHMARK_V0_1_8.md` 前後比較、大規模実ゲーム回帰確認、全テスト・Clippy 通過、`docs/RELEASE_NOTES_V0_1_8.md` 作成、`v0.1.8` リリース |

---

## Wave 1: 計測基盤・構造整理・共通契約確定（Baseline, Refactor & Contracts）

Wave 2 の並行開発で競合や手戻りを防ぎ、最適化の定量比較ができる基準を最初に固める。

1. **大規模ベンチマーク基盤の拡充（`crates/emuera-cli/src/bench.rs`）**
   - [BENCHMARK_V0_1_7_W2.md](BENCHMARK_V0_1_7_W2.md) の通り、`examples/llm-demo`（50 ターン / 662 VM ステップ / ピーク 13,772 KiB）の短時間計測だけでは大規模バリアント向けの最適化差が表れにくい。
   - 合成大規模ワークロード（多数関数・数百キャラクター・高頻度 `#FUNCTION` 呼び出し・大量 `PRINTFORM` 出力）と、フェーズ別経過時間（CSV ロード・ERB パース/リンク・VM 実行）およびメモリ内訳出力を `emuera-cli bench` に追加する。
   - `v0.1.7`（`067a39a`）時点の大規模ベースライン計測結果を `docs/BENCHMARK_V0_1_7_LARGE.md` に記録する。

2. **巨大ファイルの段階的分割 & 旧ブランチ棚卸し（候補 E）**
   - Wave 2 以降の並行編集の競合と保守負荷を下げるため、肥大化した以下のファイルを挙動不変の純粋構造リファクタリングで責務単位のサブモジュールへ分割する（既存テスト・Clippy 警告ゼロ維持）。
     - `crates/emuera-runtime/src/process.rs`（5,144 行）
     - `crates/emuera-script/src/erb_loader.rs`（3,201 行）
     - `crates/emuera-runtime/src/save_load.rs`（3,131 行）
   - マージ済み・開発完了済みのローカル／リモートブランチを一覧化して棚卸し方針を整理する（ブランチ削除等の破壊的操作は必ず mao 承認後に実施する）。

3. **パッチ適用・Undo・エディタ起動・差分リロードの共通契約策定**
   - `apps/tauri/src-tauri/src/{diag_patch.rs,commands.rs,session.rs}` で使用する新 IPC 型（`ApplyPatchRequest` / `ApplyPatchResult` / `PatchHistoryEntry` / `OpenSourceLocationRequest` / `ReloadErbMode` 等）の型契約を確定する。
   - ファイル書き換えの安全基準を固定する：
     - ゲームフォルダ外へのトラバーサル・`..`・絶対パス・シンボリックリンクの拒否
     - 元ファイルの文字コード（Shift_JIS / UTF-8 / BOM 有無）と改行コード（CRLF / LF）の自動検出・保持
     - 適用直前の行内容再照合（外部編集によるずれがあれば `Mismatch` / `Unreadable` として拒否）

---

## Wave 2: 3 トラック並行開発（3 Parallel Tracks）

ファイル境界を分離した 3 トラックを並行で進める。

### Track A: メモリ使用量の削減・高速化（必須）

1. **スプライト・グラフィックス配信キャッシュ（`crates/emuera-content/src/resources.rs`, `apps/tauri/src-tauri/src/session.rs`）**
   - 現状の `sprite_png` / `render_graphics_png` / `handle_emuera_asset_request` は画像リクエストのたびにセッションスレッド上で `RgbaImage` を確保・描画して PNG 再エンコードし、`Cache-Control: no-store` を返している。
   - 静的 `SpriteF` 向けに容量上限付き PNG LRU キャッシュを導入し、`assetVersion` 付きレスポンスでは HTTP キャッシュを有効化する。
   - 切り抜き・変換が不要な PNG / WebP 素材は再エンコードせず生バイト配信を可能にし、`ContentStore::sprite(&str)` 等での都度 `.to_uppercase()` 文字列確保を削減する。

2. **VM 実行ホットパスの高速化（`crates/emuera-script/src/{eval.rs,ast.rs,var_eval.rs}`, `crates/emuera-data/src/variable.rs`, `crates/emuera-runtime/src/state.rs`）**
   - `eval_user_call`（`#FUNCTION` / `#FUNCTIONS`）について、毎回の文字列検索から `LabelId` の事前解決・キャッシュへ移行し、小引数（4 個以下）の引数配列をスタック化する。
   - `VarTarget::UserGlobal` / `UserPrivate` / `Local`（`LocalStore`）の文字列ハッシュ検索を整数スロット ID 参照へ置き換える。
   - `PrivateSlot` で単一スカラー `#DIM` をインライン保持して関数呼び出しごとのヒープ `Vec` 確保を削減し、可能ならフレーム領域を再利用する。
   - `eval_binary_int` 等の文字列比較パスに借用（`&str` / `Cow<str>`）評価を導入し、不要な一時 `String` 複製を削減する。

3. **大規模バリアント常駐メモリの圧縮（`crates/emuera-data/src/{variable.rs,character.rs}`, `crates/emuera-script/src/program.rs`）**
   - `VariableData` の未利用グローバル 1D 配列および `UserDefinedVarStorage::{Int1D, Str1D}` を遅延確保化し、初期常駐メモリを削減する。
   - `CharacterArrays` の `ArraySlot` からキャラごとに重複保持している `ArrayShape` を配列テーブル側へ寄せ、1 キャラクターあたりの固定メモリオーバーヘッドを圧縮する。
   - `FunctionLabel` のファイル名文字列をインターン化（`u32` ファイル ID 化）し、`Program` / `InstructionNode` / `LazyArg` のメモリ消費量を抑える。

4. **WebView2 フロントエンド DOM 仮想化（`apps/tauri/frontend/renderer.mjs`）**
   - 既存の 256 行チャンク分割（`LINE_CHUNK_ROWS = 256`）とビューポート外 `<img>` 解放を拡張し、画面外チャンクの DOM ノードを高さ保持プレースホルダへ退避（スクロール・ログ検索・テキスト取得時に透過的に復元）することで、`MaxLog`（最大 50,000 行）時の WebView2 メモリ消費を抑える。

### Track B: 診断パッチ直接適用・静的解析 UI・解析ルール拡充（必須①② + 候補 B）

1. **診断パッチの直接ファイル適用・バックアップ / Undo（`apps/tauri/src-tauri/src/{diag_patch.rs,commands.rs,session.rs}`）**
   - `diag_patch.rs` の `VerifiedEdit`（`Matched` / `Relocated` のみ許可、`Mismatch` / `Unreadable` は拒否）および `diag_analysis.rs` の `QuickFix` を、差分プレビュー確認後に原子的書き換え（一時ファイル + リネーム／退避）でファイルへ直接適用できるようにする。
   - 元のエンコーディング・BOM・改行コードを維持して書き戻し、適用前バックアップを保持してアプリ内から **ワンクリック Undo** および履歴単位の復元を実行できるようにする。
   - UI 上（`apps/tauri/frontend/{diag-explain.mjs,ai-panel.mjs,dialogs-debug.mjs}`）に「ファイルを適用」「元に戻す」操作を追加し、適用後の再読込導線を提供する。

2. **静的解析クイック修正件数バッジ & `file:line` オープナー（必須②）**
   - 警告・エラー一覧の表示時に軽量な静的解析をバッチ実行し、詳細を開く前から各項目に **「クイック修正 N 件」バッジ** と「クイック修正ありのみ」フィルタを表示する。
   - 警告カード・パッチプレビュー・クイック修正の `file:line` 表示をクリック可能にし、設定した外部エディタ（例：`code -g "{file}:{line}"` などのコマンドテンプレート、未設定時は OS 既定のファイル関連付け）で該当ファイル・行を開けるバックエンドコマンドを追加する。

3. **静的解析・クイック修正ルールの拡充（`apps/tauri/src-tauri/src/diag_analysis.rs` — 候補 B）**
   - 実機検証で遭遇した代表エラーを中心にオフライン解析・自動修正候補を拡充する：
     - `PRINTFORM*` / 式文字列の `%`・`{` 閉じ忘れに対する安全な補完・修正案生成
     - `FINDELEMENT` 等の引数過多・配列型不一致に対するヒント・修正候補
     - `IF` / `SELECTCASE` / `REPEAT` / `FOR` の制御構文ネスト・閉じ忘れの対応箇所特定
     - 未定義関数・識別子の編集距離候補（Damerau-Levenshtein）のさらなる精度向上

### Track C: 差分 ERB ホットリロード（候補 A）

- 現在 `reboot_game()` によるフル再起動になっている `AppSession::reload_erb()`（`apps/tauri/src-tauri/src/session.rs`）を拡張し、変更された ERB ファイルのみを再読み込み・再パース・再リンクして関数本体を差し替える **状態維持ホットリロード** を実装する。
- 安全境界を明確化し、ERH・CSV・`#DIM` / `CHARADATA` 定義変更や関数シグネチャ変更など実行中ステートと整合しない変更が検出された場合は自動でフル再起動へフォールバックし、フォールバック理由をユーザーへ通知する。
- Track B のパッチ直接適用および Undo 完了後にそのまま差分リロード → 警告消滅の再確認まで一気通貫で行えるようにする。

---

## Wave 3: アップデータ仕上げ・プレイヤー向け QoL・5 言語 UI 同期

### Track D: `emuera-rs.exe` 自動アップデータの仕上げ & 検証（候補 C）

- `v0.1.7` で配布 GUI バイナリを `emuera-tauri.exe` から `emuera-rs.exe`（Linux は `emuera-rs`）へ変更したのに伴い、`v0.1.7 → v0.1.8` が新バイナリ名による初の実戦アップデートとなる。
- `apps/tauri/src-tauri/src/updater.rs` およびフロントエンド更新ダイアログに、ダウンロード進捗の細分化表示・一時的なネットワークエラー時の再試行導線・明確な検証ステータス表示を追加する。
- `scripts/package-release.py` が生成する実際の `v0.1.7` / `v0.1.8` ZIP 形式（`emuera-rs.exe` 同梱）を用いたダウンロード・SHA-256 検証・置換・`.old` バックアップ削除の結合テストを `apps/tauri/src-tauri/tests/ipc_integration.rs` に追加・強化する。

### Track E: プレイヤー向け QoL & 5 言語 UI 同期（候補 D）

- **ログ検索機能の強化**: 正規表現検索トグル、一致件数（`m / n 件`）表示、前後（Enter / Shift+Enter 等）ジャンプ・ハイライト表示、および Track A の DOM 仮想化チャンクとの連携（ヒットした画面外チャンクの自動復元・スクロール）。
- **アプリ設定・画面状態の永続化**: ウィンドウ位置・サイズ、ズーム倍率、外部エディタコマンド設定を永続化・復元する（マルチモニタ構成変更で画面外座標になった場合は安全に表示領域内へクランプ）。
- **パッチ適用履歴ビュー**: パッチ直接適用・バックアップの適用履歴（ファイル・時刻・状態）を確認でき、個別／直近の Undo を行える UI を整備する。
- **5 言語 UI 完全同期**: Wave 2〜3 で追加したすべての UI 文字列・警告・エラー・進捗表示を `ja` / `en` / `zh-CN` / `zh-TW` / `ko` に反映し、`apps/tauri/frontend/i18n.test.mjs` で全言語の翻訳キーおよびプレースホルダ一致を確認する。

---

## Wave 4: 計測比較・実機回帰・`v0.1.8` リリース（Benchmark, QA & Release）

1. **性能・メモリ前後比較（`docs/BENCHMARK_V0_1_8.md`）**
   - `emuera-cli bench` を `examples/llm-demo` および Wave 1 で追加した大規模ベンチマークの両方で計測し、`v0.1.7`（`docs/BENCHMARK_V0_1_7_W2.md` / `docs/BENCHMARK_V0_1_7_LARGE.md`）との比較結果を `docs/BENCHMARK_V0_1_8.md` に記録する。
   - WebView2 側の DOM 仮想化や画像キャッシュの効きも Tauri 実機上で確認する。

2. **実機回帰テスト & リリース準備**
   - 大規模実ゲームにて、起動時間・長時間プレイ・立ち絵/画像表示・パッチ直接適用 / Undo・差分 ERB ホットリロード・ログ検索・自動アップデータ動作を検証する。
   - `docs/RELEASE_NOTES_V0_1_8.md` を作成し、`Cargo.toml` / `tauri.conf.json` のバージョン整合（`package-release.py check-version --tag v0.1.8`）を確認して `v0.1.8` タグからリリースする（`.github/workflows/release.yml` によるドラフト生成後、mao が確認して公開）。

---

## 完了条件（Release Gate）

- [ ] `cargo clippy --workspace --all-targets -- -D warnings` が警告ゼロで通過すること
- [ ] `cargo test --workspace` が全件通過すること（実パッケージ ZIP を用いた `updater` 結合テスト・パッチ適用/Undo テスト・差分リロードテスト・VM/メモリ回帰テストを含む）
- [ ] `node --test`（`apps/tauri/frontend/*.test.mjs`）が全件通過し、5 言語 UI 辞書のキー・プレースホルダパリティが 100% 一致していること
- [ ] `docs/BENCHMARK_V0_1_8.md` に `v0.1.7` とのベンチマーク比較結果（ロード・VM 実行速度・常駐メモリ・画像配信キャッシュ効果）が記録されていること
- [ ] 大規模実ゲームでの回帰確認（パッチ適用 → Undo → 差分 ERB リロードの一連のフローを含む）が完了していること
