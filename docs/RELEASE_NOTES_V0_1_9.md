## v0.1.9

### 位置づけ
- **RC 相当**: `v0.1.9` は `v0.2.0` Stable 公開前の安定化・検証用リリース（RC 相当）です

### ウィンドウ復元と UI 改善
- **ゼロフラッシュ起動**: メインウィンドウを非表示（`visible: false`）で生成し、保存された位置・サイズ復元後に表示します
- **作業領域クランプ**: モニターの作業領域（`work_area()`）ベースでクランプし、タスクバー／パネルとの重なりを防ぎます
- **優先ルール（案 1）**: ユーザーの手動リサイズ／移動（`ui_state.json`）を通常ロード・再読込で優先し、`emuera.config` の枠設定は初回・未保存時およびコンフィグダイアログでの明示保存時に反映します（`SetWindowPos=YES` 時もモニター作業領域内へクランプ）
- **外部エディタ設定タブ**: 「参照…」ボタン（`pick_editor_executable`）を追加し、PATH にないエディタ（サクラエディタ等、空白を含むパスも自動クォート）をファイル選択から指定可能にしました
- **通知メッセージ・ダイアログ改善**: 差分リロード不可で再起動した際の通知で `blocking_functions` が空のときに末尾へ不要な `: ` が残らないよう修正し（5 言語辞書同期済み）、アップデータダイアログのアセットサイズ未取得時表示・総バイト数不明時進捗表記を整理しました

### Linux 更新確認対応（手動ダウンロード案内）
- **Linux 版更新確認**: `check_for_updates` で Linux 版（`-linux-x64.tar.gz`）とマルチアセット対応の SHA-256 チェックサム検出に対応し、Releases ページへの案内と完全な SHA-256 表示を実装しました（アプリ内自己置換は引き続き Windows x64 `.zip` 専用、`can_self_update: false`）

### 堅牢化・診断レポート・メモリリーク修正・依存セキュリティ更新
- **`.expect()` 置換**: 本番コードの `.expect()` 残り箇所（`commands.rs` の LLM 構造化出力検証後 5 箇所、`session.rs` の `submit`）を安全なエラー／拒否ハンドリングへ置換しました
- **診断レポートとクラッシュログ**: レッドクション済みクラッシュログの保存（`<app_data>/logs/crash-*.log`、最大 20 件ローテーション）と、コンフィグダイアログからの「診断レポートをコピー」機能（API キー・ホームディレクトリ・ゲームフルパスをマスクした不具合報告用テキスト出力）を追加しました
- **メモリリーク修正**: 長時間プレイ時に Tauri セッションで未使用のまま溜まり続けていた `HeadlessConsole.events` の記録を Tauri セッションでは無効化し、メモリ増加を解消しました
- **依存セキュリティ更新**: RustSec 監査で検出された `serde_json 1.0.154` の `RUSTSEC-2026-0650` / `-0649` 対策として `Cargo.lock` を `serde_json 1.0.157` へ更新しました

### テスト・CI ゲート・`v0.2.0` 安定版ドキュメント同期
- **新規テスト**: 1,200 ターン連続＋セーブ／ロード＋`CLEARLINE` ソークテスト、破損セーブ・不正バイト列・深い式ネストの境界テスト（`stability_soak_v019`）、ERB パッチ適用→Undo→差分リロード連続サイクル結合テスト（`stability_v019_integration`）を追加しました
- **`emuera-console` プロファイル・ベンチマーク検証**: `--synthetic-large` プロファイルを確認し、既存実装がすでに効率的で出力完全互換を最優先すべきと判断したため変更は見送りました。計測比較（`--synthetic-large` 合計中央値 `51.58 ms → 49.88 ms`、`examples/llm-demo` `6.09 ms → 5.47 ms`）は `docs/BENCHMARK_V0_1_9.md` に記録しています
- **CI ゲート追加**: `.github/workflows/ci.yml` に `package-release.py check-version` とダミーバイナリによる Windows/Linux パッケージング dry-run 検証を追加しました
- **ドキュメント同期**: `README.md` / `README.ja.md` / `docs/ARCHITECTURE.md` / `docs/LLM_GUIDE.md` / `docs/EM_EE_COMPAT_PLAN.md`（互換性マトリクス・既知の制限追加）を同期し、`docs/STABILITY_CHECKLIST_V0_2_0.md` を新規作成しました

### 同梱物
- `emuera-rs.exe` — GUI 本体（WebView2 ランタイムが必要）
- `emuera-cli.exe` — コマンドライン版（検査・ヘッドレス実行・ベンチマーク）
- `README.md` / `README.ja.md` / `LICENSE` / `LLM_GUIDE.md` / `COMFYUI_GUIDE.md`
- `examples/llm-demo/` — 同梱デモ『喫茶ひだまり』
- Linux 版（`emuera-rs-v0.1.9-linux-x64.tar.gz`）も同じく GUI 本体を `emuera-rs`、CLI 版を `emuera-cli` として同梱しています

> **v0.1.6 以前からアップデートする場合のご注意**
> v0.1.7 以降、配布 GUI バイナリ名を `emuera-tauri.exe` から `emuera-rs.exe` へ変更しているため、v0.1.6 以前の自動アップデータからは更新できません。v0.1.6 以前をお使いの場合は GitHub Releases から一度手動でダウンロードしてください（v0.1.7 以降の自動アップデータからは本バージョンへ直接更新できます）。
