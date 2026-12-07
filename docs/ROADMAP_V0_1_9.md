# emuera-rs v0.1.9 開発ロードマップ（v0.2.0 Stable 準備リリース）

`v0.1.8`（`c2c6e93`）をベースに、`v0.2.0` 安定版の公開前に実機検証・不具合修正・堅牢化・ドキュメント同期を行う仕上げリリース計画。
`v0.1.9` を RC 相当として実機ソークテストを実施したうえで、最小差分で `v0.2.0` Stable へ移行する。

---

## 体制・担当

- **オーケストレーター**: `neon`
- **メインワーカー**: Claude Code（T3 worktree 並行開発: Wave 1A / 1B / 1C）
- **軽作業サブワーカー**: Strata（`strata-delegate`、mao 起動承認済み）
- **レビュワー**: Codex（`gpt-6.2-astra`、`reasoningEffort="low"`、read-only 差分・移植性・安全性監査）

---

## 必須 4 本柱 & 採用オプション

### 1. `v0.1.8` エッジケース & 実機 UI 修正（Track 1A）

1. **ウィンドウ位置・サイズ復元と `emuera.config` 競合の解消（案 1 採用）**
   - `tauri.conf.json` の `"main"` ウィンドウを `"visible": false` とし、`ui_state::restore_main_window` でサイズ・位置・最大化復元を完了してから `window.show()` する（起動時フラッシュの解消）。
   - `ui_state::monitor_rects` を `Monitor::work_area()` ベースへ切り替え、タスクバー／パネル領域への重なりを防止。
   - **優先ルール（案 1）**: ユーザーが手動移動／リサイズして `ui_state.json` に保存されたジオメトリがある場合は起動・通常ロード・リロード時にユーザー設定を優先。`emuera.config` の `WindowX` / `WindowY` / 幅・高さは「初回起動・未保存時」および「コンフィグダイアログでの明示保存・変更後再起動（`force_config`）」のみ適用する。
   - `SetWindowPos=YES` 適用時は DPI スケールを考慮して接続モニターの `work_area` 内へクランプする。
2. **差分リロード通知メッセージの整形（`session-controller.mjs`）**
   - `erbReloadMessage` で `blocking_functions` が空配列のときに末尾へ `": "` が残らないように修正し、全 5 言語（`ja` / `en` / `ko` / `zh-CN` / `zh-TW`）の翻訳・テストを同期。
3. **外部エディタ設定のファイル選択 UX 改善（`dialogs-config.mjs`）**
   - `pick_editor_executable` バックエンドコマンドを追加し、「外部エディタ」タブから `サクラエディタ` など PATH 外の実行ファイルを直接選択してコマンドテンプレートへ反映可能にする。
4. **アップデータ UI / 多言語の点検（`dialogs-updater.mjs`）**
   - `asset_size` 未設定時のファイル名表示、および `total_bytes` 不明時の進捗フォーマットを含む 5 言語パリティを確認・テスト。

### 2. 安定性・堅牢化・サポート性向上（Track 1A / Track 1B / Wave 2）

1. **本番 `.expect()` の除去**
   - `apps/tauri/src-tauri/src/commands.rs`（LLM 構造化 JSON 検証後 5 箇所）および `apps/tauri/src-tauri/src/session.rs`（`submit` 内 `pending input requires a process`）をパニックしない安全な `Err` / フォールバック処理へ置き換える。
2. **レッドクション済みクラッシュログ永続化 & 診断レポートエクスポート（`diag_report.rs`）**
   - セッションスレッドの `catch_unwind` 捕捉時に、API キーやホームディレクトリ・ゲームフルパス等をマスクしたクラッシュログを `<app_data_dir>/logs/crash-*.log` へ保存（最大 20 件ローテーション）。
   - バージョン・OS・警告件数・直近エラー・最新クラッシュログ抜粋を安全にまとめた診断レポートをコピー／取得できる UI とコマンドを追加。
3. **境界・破損入力・長時間ソークテスト**
   - `crates/emuera-runtime/tests/stability_soak_v019.rs`: 1,000 ターン連続実行＋セーブ／ロード＋`CLEARLINE` のソークテスト（メモリ／ログ行数上限検証）、および破損 `.sav`・不正バイト列 ERB・深い式・欠損 CSV の耐性テスト。
   - `apps/tauri/src-tauri/tests/stability_v019_integration.rs`: 正常／構文エラー混在パッチ適用 → Undo → ERB 再読込の連続サイクル耐性テスト、診断ログのマスキング・ローテーション結合テスト。

### 3. 実機 E2E チェックリスト & CI リリースゲート強化（Track 1C）

- **`docs/STABILITY_CHECKLIST_V0_2_0.md` 作成**: Windows / Linux 実機確認項目（`v0.1.8 -> v0.1.9` 更新、`era紅魔館protoNTR`、EM+EE、`examples/llm-demo`、マルチモニター、5 言語切替、外部エディタ、診断レポート）と自動ゲート手順を定義。
- **`.github/workflows/ci.yml` 強化（候補 C）**: `scripts/package-release.py check-version` とダミーバイナリによるパッケージング dry-run（Windows ZIP 64 エントリ制限・Linux tar.gz・バイナリ名・SHA-256 検証）を CI に組み込む。

### 4. `v0.2.0` 安定版向けドキュメント同期（Track 1C）

- `README.md` / `README.ja.md`: Linux 配布アーカイブとアップデート確認の案内を最新化、`v0.1.8`–`v0.1.9` 機能を反映、SmartScreen 注記を明確化。
- `docs/ARCHITECTURE.md`: 現状の 9 クレート構成（`emuera-runtime`、分割済み `process/`・`save_load/`・`erb_loader/` 等）と Tauri IPC / `emuera://` / 診断・アップデータ構成へ刷新。
- `docs/LLM_GUIDE.md` §5: オフラインクイック修正バッジ、パッチ適用／Undo／履歴 UI、外部エディタ、差分リロード、サーキットブレーカー UX を反映。
- `docs/EM_EE_COMPAT_PLAN.md`: `v0.2.0` 安定版向けの互換性マトリクス・既知の制限サマリーを追加。

### 採用オプション（候補 A・B・C / 候補 D 見送り）

- **候補 B（採用）**: Linux での `check_for_updates` 対応（`-linux-x64.tar.gz` と対応する SHA-256 を検出しリリースページ URL を提示、`can_self_update: false` は維持）。
- **候補 C（採用）**: CI パッケージング検証＋`Cargo.lock` 依存関係監査。
- **候補 A（プロファイル主導・低リスク限定）**: `--synthetic-large` を対象に `emuera-console` の描画／文字列計測ホットパスを計測し、出力・セーブ完全一致の明確な低リスク改善がある場合のみ適用。
- **候補 D（`v0.2.1+` へ延期）**: 2,000 行超残存ファイル（`html.rs`・`comfyui.rs`・`ai.rs`・`commands.rs`）の構造分割は `v0.2.0` 直前の回帰リスク回避のため見送る。
