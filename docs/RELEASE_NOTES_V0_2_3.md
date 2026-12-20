# Emuera-rs v0.2.3

`v0.2.2` からの変更は、挙動変更や機能追加を含まない純粋な構造リファクタリングです。2,000 行を超えていたプロダクション Rust ソースファイル全 10 本を責務ごとのサブモジュールへ分割し、`v0.2.4` 以降の AI 機能強化や保守に備えて見通しを整理しました。

## ダウンロードと更新

| 環境 | 配布ファイル | 起動方法 |
|---|---|---|
| Windows x64 | `emuera-rs-v0.2.3-windows-x64.zip` | 展開して `emuera-rs.exe` を起動。WebView2 が必要です。 |
| Linux x64 | `emuera-rs-v0.2.3-linux-x64.tar.gz` | 展開して `./emuera-rs` を実行。WebKitGTK 4.1 と GTK 3 が必要です。 |

手動でダウンロードした配布物は、添付の `SHA256SUMS.txt` で確認できます。Windows 版はコード署名がないため、初回起動時に SmartScreen の警告が出る場合があります。

## 2,000 行超モジュールの責務分割（全 10 本）

### Wave 1（PR #41）

- `apps/tauri/src-tauri/src/ai.rs`（2,601 行）→ `ai/`（8 ファイル）
- `apps/tauri/src-tauri/src/commands.rs`（2,559 行）→ `commands/`（9 ファイル）
- `crates/emuera-llm/src/comfyui.rs`（2,560 行）→ `comfyui/`（6 ファイル）
- `crates/emuera-console/src/html.rs`（2,415 行）→ `html/`（7 ファイル）

### Wave 2（PR #42）

- `crates/emuera-core/src/config.rs`（2,252 行）→ `config/`（6 ファイル）
- `crates/emuera-data/src/constant.rs`（2,167 行）→ `constant/`（6 ファイル）
- `crates/emuera-script/src/arg_builder.rs`（2,413 行）→ `arg_builder/`（7 ファイル）
- `crates/emuera-script/src/var_eval.rs`（2,257 行）→ `var_eval/`（5 ファイル）
- `crates/emuera-script/src/instruction.rs`（2,024 行）→ `instruction/`（6 ファイル）
- `apps/tauri/src-tauri/src/session.rs`（2,191 行）→ `session/`（6 ファイル）

各ファイルとも外部公開 API 差分 0・実質ロジック差分 0 の純粋分割とし、ワークスペース内の 2,000 行超プロダクション `.rs` ファイルは 0 件になりました。あわせて `docs/ARCHITECTURE.md` のモジュール表（`commands/`・`session/`・`ai/`）を同期しました。

## 互換性と注意点

セーブ形式の変更はありません（1808 形式バイナリ・EM 拡張・`ZipSaveData` とも互換性を維持しています）。更新前にゲームフォルダーとセーブデータをバックアップしてください。Windows の自己更新は x64 版が対象です。Linux では手動で更新してください。

本家との主な違いや既知の制限は[互換性と既知の制限](https://github.com/shihou1115/emuera-rs/blob/v0.2.3/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)を参照してください。

## 検証記録

- 統合後の `master` 相当ソース上で `cargo clippy --locked --workspace --all-targets -- -D warnings`、デバッグ／リリース両構成の `cargo test --locked --workspace`、フロントエンドの `node --test`、Python の `scripts/test_*.py`、および `scripts/package-release.py` のバージョン整合・リリースノート生成・Windows パッケージング予行を確認済みです。
