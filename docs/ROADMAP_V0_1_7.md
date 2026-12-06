# emuera-rs v0.1.7 開発ロードマップ

`v0.1.6`（ベースコミット `8f313c9`）を起点とした `emuera-rs v0.1.7` の開発計画。
品質ゲートの確立と構造分割を先行させたうえで、性能改善・LLM エラー/警告体験の強化・EM+EE 互換仕上げ・5 言語 UI 完成・デモ刷新・リリース自動化を **4 つの Wave** に分けて段階的に実施する。

---

## 全体構成と進行方針

| Wave | テーマ | 主な目的 |
|---|---|---|
| **Wave 1** | 基盤整備・並行開発準備 | Clippy 警告ゼロ化と CI ゲート、CLI ベンチマークと v0.1.6 ベースライン、フロントエンド分割、5 言語 UI/メニュー基盤と構造化エラー型 |
| **Wave 2** | 3 トラック並行開発 | Track A（速度・メモリ最適化）、Track B（LLM エラー・警告・診断強化）、Track C（EM+EE 残存近似の解消） |
| **Wave 3** | 5 言語 UI 完成 & デモ刷新 | Track D（`zh-CN` / `zh-TW` / `ko` 辞書と 5 言語 UI 完成）、Track E（`examples/llm-demo` 刷新とランチャー・配布同梱） |
| **Wave 4** | リリース自動化 & v0.1.7 リリース | `v*` タグ連動のリリースワークフロー構築、全体回帰テスト・実ゲーム検証、`v0.1.7` リリース |

---

## Wave 1: 基盤整備・並行開発準備（Foundation & Parallel Prep）

Wave 2 以降の並行開発で競合や品質劣化を起こさないための土台を整える。

1. **Clippy 警告ゼロ化 + `.github/workflows/ci.yml` ゲート導入**
   - ワークスペース全体で `cargo clippy --workspace --all-targets -- -D warnings` を警告ゼロで通過させる（`apps/tauri/src-tauri/src/commands.rs` の不要ボロー除去、`crates/emuera-console/src/html.rs` の `parse_display_lines` 引数整理など、属性抑止ではなく構造改善で解消）。
   - `.github/workflows/ci.yml` に `cargo clippy --workspace --all-targets -- -D warnings` を追加し、PR および `master` への push で自動検証する。

2. **性能・メモリ CLI ベンチマーク & v0.1.6 ベースライン計測**
   - `crates/emuera-cli` にクロスプラットフォームの `bench` サブコマンド（`crates/emuera-cli/src/bench.rs`）を追加する。
   - ロード時間（ms）、ステップ / ターン実行時間（ms）、メモリ使用量（Windows は `K32GetProcessMemoryInfo` による Working Set / Peak Working Set、Linux は `/proc/self/status` の RSS / HWM）を計測可能にする（`--runs`, `--steps`, `--max-steps`, `--json` 対応）。
   - `v0.1.6` 時点の `examples/llm-demo` 計測結果を `docs/BENCHMARK_V0_1_6.md` に記録し、Wave 2 Track A の改善効果を定量比較できる基準を確立する。

3. **フロントエンドのモジュール分割（`app.mjs` / `dialogs.mjs`）**
   - 肥大化した `apps/tauri/frontend/dialogs.mjs` と `apps/tauri/frontend/app.mjs` を責務単位の小さな ES モジュールへ純粋構造リファクタリングする。
   - 既存の全名前付きエクスポート・日本語 UI 文字列（`i18n-en.mjs` のキー整合）・ビルド不要のブラウザ / Tauri 互換性を 100% 維持し、`node --test` 全件通過を確認する。

4. **5 言語 UI / メニュー基盤 & 構造化 LLM / UI エラー基盤**
   - `apps/tauri/frontend/i18n.mjs`: `createDomLocalizer` で言語切替時に `restore(doc.body)` を必ず先行実行して非日本語間の切替漏れを修正する。また BCP-47 言語タグ自動判定（`matchSupportedLanguage`: `ja`, `en`, `zh-CN`, `zh-TW`, `ko`）、動的辞書登録（`registerDictionary`）、メニューアクション補助を追加する。
   - `apps/tauri/src-tauri/src/lib.rs`: ネイティブメニューの `build_menu` を `en: bool` から `UiLang` enum（`Ja`, `En`, `ZhCn`, `ZhTw`, `Ko`）および 5 言語メニューラベルテーブルへ移行する（Wave 3 まで有効言語は `Ja`/`En` に制御）。
   - `crates/emuera-llm/src/client.rs` & `apps/tauri/src-tauri/src/ui_error.rs`: `LlmErrorKind`（17 分類）と `LlmError::is_retryable()`、および `UiMessage` / `RecoveryAction` / `UiErrorDetail` / `classify_llm_error` を実装し、後続の 5 言語メッセージ化と 1 クリック復旧 UI の共通契約を確定する。

---

## Wave 2: 3 トラック並行開発（3 Parallel Tracks）

Wave 1 完了後、ファイル境界を分離した 3 トラックを並行で進める。

### Track A: 実行速度・メモリ最適化（Speed & Memory）

- **フロントエンド描画・IPC・画像解放**（`apps/tauri/frontend/renderer.mjs`）
  - 大量ログ表示時の DOM 構築・差分反映および IPC 転送コストを削減し、不要になった画像リソースを適切に解放する。
- **式・文字列整形の割り当て削減**（`crates/emuera-script`）
  - `StrForm` 評価および式評価における中間文字列・一時ベクタのヒープ割り当てを削減する。
- **キャラクターデータのメモリ削減**（`crates/emuera-data`）
  - `CharacterData` の内部表現・保持サイズを見直し、多数キャラクターを抱える大規模バリアントのメモリフットプリントを抑える。
- **画像キャッシュ上限の最適化と設定対応**（`crates/emuera-content/src/resources.rs`）
  - `image_cache` の容量上限最適化および上限設定の柔軟化を行い、長時間プレイ時のメモリ増加を抑制する。
- **前後比較検証**
  - `emuera-cli bench` を用いて `docs/BENCHMARK_V0_1_6.md` のベースラインと改善後を計測し、出力互換を維持したまま速度・メモリ双方の改善を確認する。

### Track B: LLM エラー処理・警告・診断強化（LLM Error & Warning Enhancement）

- **構造化エラー分類と UI ワンクリック復旧アクション**
  - Wave 1 の `UiErrorDetail` / `RecoveryAction` に基づき、エラー発生時にユーザーが即座に復旧できる操作ボタン（`Retry` / LLM 設定を開く / ComfyUI 設定を開く / モデル一覧を再取得 / オフラインへ切替）を UI 上に提示する。
- **通信耐性とフォールバックの強化**（`crates/emuera-llm`）
  - 一時的な `5xx` / `429` / ネットワークエラーに対するキャンセル安全な指数バックオフリトライを実装する。
  - `response_format` JSON 出力非対応バックエンドへの自動フォールバックを実装する。
  - 推論トークン消費によって本文が空になるケース（`EmptyContent`）を明示的に検知する。
  - 連続失敗時のサーキットブレーカーを導入し、応答不能エンドポイントへの無駄な連続リクエストを抑止する。
- **サイレント警告の可視化と AI 診断トレースビューア**
  - トークン上限による切り詰め、フォールバック発動、`<sav>.llm_mem.json` の I/O エラーなど、従来サイレントになりがちだった警告をフロントエンドへ明示通知する。
  - フィルタリング可能で、API キーや機密値をマスク（Redact）してクリップボードへコピーできる AI 診断トレースビューアを追加する。
- **診断解説と警告サマリー**
  - `explain_diagnostic` の 5 言語対応および、同種警告を整理して見やすく表示するグループ化警告サマリーを実装する。

### Track C: EM+EE 残存近似実装の解消（EM+EE Remaining Approximations）

`docs/EM_EE_COMPAT_PLAN.md` §8.4 に残されている近似実装を解消し、EM+EE 互換の完成度を高める。

- **再起動（Reboot）時の BGM 停止**
  - ゲーム終了時だけでなく `QUIT_AND_RESTART` / `FORCE_QUIT_AND_RESTART` / メニュー再起動時にも再生中の BGM を確実に停止する。
- **`TOOLTIP_IMG` / `TOOLTIP_FORMAT` の描画対応**
  - 設定値の保持だけでなく、フロントエンドのツールチップ表示で画像（`TOOLTIP_IMG`）および書式指定（`TOOLTIP_FORMAT`）を反映する。
- **`GDRAWTEXT` の縁取り描画対応**
  - `GSETPEN` で設定されたペン色・太さを用いた `GDRAWTEXT` のアウトライン（輪郭線）描画を実装する。
- **`HTML_STRING*` の幅計算精度改善**
  - `HTML_STRINGLEN` / `HTML_STRINGLINES` / `HTML_SUBSTRING` について、太字等のスタイルや書式差異を踏まえた表示幅算出へ改善する。

---

## Wave 3: 5 言語 UI 完成 & デモ刷新（5-Lang UI & Demo Overhaul）

Wave 2 のエラー・UI・EM+EE 機能を統合し、国際化とサンプル体験を仕上げる。

### Track D: 5 言語 UI 対応の完成

- **3 言語辞書の追加とメニュー有効化**
  - 簡体字中国語（`zh-CN`）、繁体字中国語（`zh-TW`）、韓国語（`ko`）の UI 翻訳辞書を追加し、`lib.rs` のメニュー言語選択（`ENABLED_MENU_LANGS`）を全 5 言語へ開放する。
- **バックエンドエラー・進捗メッセージの 5 言語マッピング**
  - Wave 1 の `UiMessage` コードおよび Track B で拡充したエラー・進捗通知を 5 言語へ対応させる。
- **初回起動モーダルの 5 言語対応**
  - `askLanguage` 等の初回言語選択モーダルを 5 言語で選択・案内できるようにする。
- **辞書パリティテストの自動検証**
  - `apps/tauri/frontend/i18n.test.mjs` にて、全 5 言語間の翻訳キー網羅率とプレースホルダ（`{0}`, `{1}` 等）の一致を自動テストで検証する。

### Track E: `examples/llm-demo`（『喫茶ひだまり』）刷新 & 同梱ランチャー導線

- **キャラクター別・文脈連動 ComfyUI プロンプト**
  - `ERB/TALK.ERB` の `@場面挿絵生成` などに残っていたハードコードの `1girl` 固定を撤廃し、各キャラクター CSV に定義した外見・性別・気分設定に基づくプロンプト生成へ刷新する。
  - 会話の流れから自然に挿絵生成へつながる統合導線を整備する。
- **EM+EE 拡張機能のデモ組み込み**
  - `SETBGIMAGE`、`<div>` レイアウト、`HTML_PRINT_ISLAND`、SE / BGM 再生を活用し、テキストだけでなく視覚・音響を含めた体験デモへ強化する。
- **LLM エラー・オフライン復旧ショーケース**
  - Wave 2 Track B のエラー分類・オフラインフォールバック・復旧フローをデモ内からも確認・体験できるようにする。
- **ドキュメント・自動テスト台本の更新**
  - `examples/llm-demo/README.md` に `[112]`（場面挿絵生成）など最新仕様を反映し、海外ユーザー向けの簡潔な英語ガイドを追記する。
  - `examples/llm-demo/mock_playtest.json` を新メニュー・新フローに合わせて更新し、CI/CLI での通し検証を通す。
- **ランチャー導線 & リリース ZIP 同梱**
  - GUI ランチャーに同梱デモ（`examples/llm-demo`）をすぐ開けるエントリを追加し、リリース配布 ZIP にもデモを同梱する。

---

## Wave 4: リリース自動化 & v0.1.7 リリース（Release Automation & v0.1.7 Release）

1. **リリースワークフロー構築（`.github/workflows/release.yml`）**
   - `v*` タグの push をトリガーに実行する GitHub Actions ワークフローを追加する。
   - Windows x64 ZIP パッケージ（`examples/llm-demo` 同梱）および Linux ビルド成果物を生成する。
   - SHA-256 チェックサムを生成・添付したドラフトリリースを作成する。

2. **最終検証 & `v0.1.7` リリース**
   - 全ワークスペースの `cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`node --test`、CLI ベンチマーク比較、および実ゲーム・`examples/llm-demo` での回帰確認を完了させる。
   - リリースノートおよびバージョンの整合性を確認し、`v0.1.7` をリリースする。
