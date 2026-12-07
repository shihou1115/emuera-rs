# v0.2.0 Stable 公開前チェックリスト

`v0.1.9`（RC 相当）で実機ソークテストを行い、このリストをすべて満たしてから `v0.2.0` Stable を公開します。計画は [ROADMAP_V0_1_9.md](ROADMAP_V0_1_9.md)、互換性の範囲は [EM_EE_COMPAT_PLAN.md](EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations) を参照してください。

記録欄: 対象コミット `________` / 実施日 `________` / 実施者 `________`

---

## 1. 公開を止める項目（ブロッカー）

- [ ] **`serde_json` を 1.0.157 以上へ更新**（`RUSTSEC-2026-0650`、第 3 節）。`cargo update -p serde_json` の後に第 2 節をやり直す
- [ ] 第 2 節の自動ゲートがすべて成功している
- [ ] 第 4 節の実機確認が Windows / Linux の両方で完了している
- [ ] README と `ARCHITECTURE.md` の「v0.1.9」「planned / 追加予定」の記述が、実際に出荷した内容と一致している（外部エディタの参照ダイアログ、Linux の更新確認、診断レポート）

## 2. 自動リリースゲート

リポジトリ直下で実行します（Windows は PowerShell）。

### 2.1 静的検査とテスト

```powershell
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- [ ] clippy が警告ゼロ
- [ ] 全テスト成功（明示的に `ignore` されたライブ接続テストを除く）

### 2.2 実ゲームの読み取り専用スモーク

```powershell
cargo test -p emuera-tauri --test ipc_integration real_game_read_only_title_smoke -- --nocapture
```

- [ ] 成功し、かつ出力に `skipping real variant` が **無い**（ゲームフォルダ `E:\AI_temp\Emuera1824+v24\era紅魔館protoNTR` が無い環境では、何も検証せずに成功扱いになる）

### 2.3 フロントエンド

```powershell
cd apps/tauri/frontend
node --test
cd ../../..
```

- [ ] 全テスト成功

### 2.4 バージョン整合とパッケージング

```powershell
python scripts/package-release.py check-version --tag v0.2.0
```

`--tag` は公開するタグに合わせます（`v0.1.9` の確認では `v0.1.9`）。

Windows（出力先はリポジトリ外にします）:

```powershell
cargo build --release -p emuera-tauri -p emuera-cli
python scripts/package-release.py package --platform windows --tag v0.2.0 --bin-dir target/release --out-dir "$env:TEMP\emuera-dist"
```

Linux:

```sh
cargo build --release -p emuera-tauri -p emuera-cli
python3 scripts/package-release.py package --platform linux --tag v0.2.0 --bin-dir target/release --out-dir /tmp/emuera-dist
```

- [ ] `check-version` が `Cargo.toml` と `tauri.conf.json` の一致を確認できる
- [ ] Windows の `.zip` と `.sha256` が生成され、ZIP のエントリ数が 64 以下（超えると既存のアップデータが拒否する。スクリプトが検査する）
- [ ] Linux の `.tar.gz` と `.sha256` が生成され、展開後の `emuera-rs` / `emuera-cli` に実行権限がある
- [ ] CI（`ci.yml` の Ubuntu / Windows）が成功している。CI のパッケージング確認はダミーバイナリを使うため、実バイナリの確認は上のコマンドで行う
- [ ] `docs/RELEASE_NOTES_<TAG>.md`（例: `RELEASE_NOTES_V0_2_0.md`）がある

### 2.5 ベンチマーク比較

並列ビルドやローカル LLM を止めた状態で、1 つずつ実行します。

```powershell
cargo run --release -p emuera-cli -- bench --synthetic-large --runs 3 --json
cargo run --release -p emuera-cli -- bench examples/llm-demo --runs 3 --json
```

基準は [BENCHMARK_V0_1_8.md](BENCHMARK_V0_1_8.md) です。

| 指標 | `--synthetic-large` | `examples/llm-demo` |
|---|---:|---:|
| `vm_steps_per_run` | 26,878 | 1,067 |
| `load_ms` 中央値 | 16.06 | 3.87 |
| `total_ms` 中央値 | 51.58 | 6.09 |
| `peak_kib` | 43,056 | 14,088 |

- [ ] 警告ゼロで 50 ターンに到達する
- [ ] `vm_steps_per_run` が一致する（デモや合成ワークロードを意図して変えた場合は理由を記録する）
- [ ] 時間・メモリが基準から 10% を超えて悪化していない（超えた場合は再計測し、原因を記録する）

## 3. 依存関係のセキュリティ監査

### 3.1 実施記録（2026-12-07）

- 環境: `rustc 1.99.1 (2026-10-13)` / `cargo 1.99.1`。`Cargo.lock` の最終更新は `92df2cc`（2026-12-07）、491 パッケージ（うちレジストリ 482）
- 方法: `cargo audit` は未インストールのため、[RustSec advisory-db](https://github.com/rustsec/advisory-db)（コミット `c3bc49d6`、2026-12-07）を取得し、`Cargo.lock` の全レジストリパッケージの版と `patched` / `unaffected` をローカルで照合
- 主な通信・展開系の版: `reqwest 0.13.5`、`hyper 1.13.0`、`native-tls 0.2.18`、`openssl 0.10.80`、`schannel 0.1.29`、`tokio 1.54.1`、`url 2.5.9`、`tauri 2.12.7`、`wry 0.57.4`、`flate2 1.1.11`、`quick-xml 0.42.0`、`image 0.25.10`（これらに該当アドバイザリなし）

| アドバイザリ | クレート | 種別 | 影響と対応 |
|---|---|---|---|
| `RUSTSEC-2026-0650` | `serde_json 1.0.154` | 脆弱性（DoS） | **対応必須**。細工した JSON を `Value` に読むとスタックがあふれる。Tauri が `raw_value` 機能を有効にするため条件を満たす。LLM / ComfyUI の応答やサイドカー JSON など外部由来の入力を読むので、1.0.157 以上へ更新する |
| `RUSTSEC-2026-0649` | `serde_json 1.0.154` | 脆弱性 | `Map` から `RawValue` を読むコードが対象。本リポジトリのコードは `RawValue` を使わない。上と同じ更新で解消する |
| `RUSTSEC-2024-0429` | `glib 0.18.5` | unsound | Linux の Tauri（GTK3）経由の間接依存。本リポジトリは該当の `VariantStrIter` を使わない。Tauri 側の更新待ち |
| `RUSTSEC-2024-0370` | `proc-macro-error 1.0.4` | メンテナンス終了 | `glib-macros` 経由のビルド時依存。Tauri 側の更新待ち |
| `RUSTSEC-2026-0192` | `ttf-parser 0.25.1` | メンテナンス終了 | `emuera-content` のフォント読み込みで直接使用。ゲーム同梱フォントを読むため、`v0.2.x` で代替（`skrifa` など）を検討 |
| `RUSTSEC-2026-0543` | `chrono 0.4.45` | メンテナンス終了 | 直接依存。`v0.2.x` で代替（`jiff` / `time`）を検討 |

### 3.2 公開直前の再確認

アドバイザリは随時追加されるため、タグを打つ直前にもう一度実行します。

```sh
cargo install cargo-audit --locked   # 初回のみ
cargo audit
```

- [ ] 脆弱性（vulnerability）が 0 件。残る unsound / unmaintained は第 3.1 節と同じか、理由を追記した

## 4. 実機 E2E 確認（Windows / Linux）

配布アーカイブを展開した状態で確認します（ソースからの起動ではありません）。ゲームフォルダとサンプルは **読み取り専用の原本をコピーして** 使うと、パッチ適用などの書き込み確認も安全に行えます。

### 4.1 アップデート `v0.1.8 → v0.1.9`

GitHub の「latest release」は下書きを含まないため、`v0.1.9` を公開してから実施します。

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| `v0.1.8` から「アップデートを確認」で `v0.1.9` が表示される | [ ] | [ ] |
| ダウンロード → SHA-256 検証 → 置換 → 再起動で `v0.1.9` になり、設定・セーブが残る | [ ] | 対象外 |
| `v0.1.8`（Linux）は自動置換できない旨を表示し、リリースページを開ける | 対象外 | [ ] |
| `v0.1.9`（Linux）の確認結果に `-linux-x64.tar.gz` と SHA-256 が表示され、リリースページを開ける（自動置換ボタンは無効） | 対象外 | [ ] |
| 手動展開した `v0.1.9` が起動する | [ ] | [ ] |

### 4.2 ゲーム動作

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 大規模バリアント `era紅魔館protoNTR`: 起動 → ニューゲーム → 数日分の進行 → セーブ → ロードでエラーが出ない | [ ] | [ ] |
| 同: 30 分以上の連続プレイで、操作の遅延やメモリの増え続けがない | [ ] | [ ] |
| 同: 本家で作ったセーブを読み込める | [ ] | [ ] |
| EM+EE サンプル（`Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan`）の各メニュー 100〜105 が動く。`サンプルコード.ERB:139` の既知の診断以外にエラーがない | [ ] | [ ] |
| `examples/llm-demo`: ランチャーの「デモを遊ぶ」から開ける。LLM 無効で進行できる。`[112]` が設定案内を表示する | [ ] | [ ] |
| `examples/llm-demo`: LLM を有効にすると会話でき、停止させるとエラー表示から復帰できる | [ ] | [ ] |

### 4.3 ウィンドウ復元（マルチモニター・タスクバー）

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 移動・リサイズ・最大化・ズームが再起動後に復元され、起動時のちらつきがない | [ ] | [ ] |
| 2 台目のモニターで終了 → そのモニターを外して起動すると、残ったモニター内に表示される | [ ] | [ ] |
| 拡大率の異なるモニター間で位置・サイズが崩れない | [ ] | [ ] |
| タスクバー／パネルに重ならない | [ ] | [ ] |
| 手動で調整した配置が通常のロードや再読込で `emuera.config` の値に戻らず、コンフィグで明示的に保存した場合は反映される | [ ] | [ ] |

### 4.4 5 言語切り替え

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 初回起動で言語を選べる | [ ] | [ ] |
| 日本語 / English / 简体中文 / 繁體中文 / 한국어 で、メニュー・ダイアログ・警告一覧・アップデート画面に未翻訳や文字化けがない | [ ] | [ ] |
| 言語を変えてもゲーム本文は変わらない | [ ] | [ ] |
| 差分再読込できず再起動した通知の末尾に、余分な `: ` が残らない | [ ] | [ ] |

### 4.5 外部エディタ・パッチ・再読込

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 未設定で `file:line` をクリックすると OS 既定のアプリで開き、案内が表示される | [ ] | [ ] |
| VS Code（または Cursor）で該当行が開く | [ ] | [ ] |
| `PATH` に無いエディタを参照ダイアログから選んで保存し、起動できる（パスに空白と日本語を含む場合も） | [ ] | [ ] |
| クイック修正の適用 → `Ctrl+R` で差分再読込 → 「元に戻す」→ パッチ履歴の表示 | [ ] | [ ] |
| Shift_JIS / CRLF のファイルが、適用と Undo の後も同じ文字コード・改行コードになる | [ ] | [ ] |

### 4.6 診断レポートのエクスポート（v0.1.9 で追加予定）

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 診断レポートをコピー／取得できる | [ ] | [ ] |
| バージョン・OS・警告件数・直近エラーが含まれる | [ ] | [ ] |
| API キー、ホームディレクトリのユーザー名、ゲームフォルダのフルパスが **含まれない**（出力を目視で検索する） | [ ] | [ ] |
| クラッシュログが `<app_data_dir>/logs/crash-*.log` に保存され、20 件を超えて増えない | [ ] | [ ] |

## 5. 判定

- [ ] 第 1〜4 節がすべて完了している
- [ ] 見つかった不具合は修正したか、既知の制限として `EM_EE_COMPAT_PLAN.md` とリリースノートに記載した
- [ ] `v0.1.9` からの差分が、修正とドキュメントの最小限にとどまっている
