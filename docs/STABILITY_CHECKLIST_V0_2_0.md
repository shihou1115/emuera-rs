# v0.2.0 Stable 公開前チェックリスト

公開済みの `v0.1.10`（`92ada80`）を起点に、Windows x64 と Linux x64 の配布版で既存ゲームを安定して遊べることを確かめます。対象は Emuera 1824+v24 と EMv18+EEv56 の[互換性マトリクス](EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)の範囲です。安定化中の変更は再現した不具合の修正、検証、配布準備に絞り、大規模な構造変更は従来の[ロードマップ](ROADMAP_V0_1_9.md)どおり `v0.2.1` 以降に回します。

### 基準版で確認できていること

| 対象 | `v0.1.10` の記録 |
|---|---|
| 自動検証 | Clippy 警告 0、Rust 737 件成功・3 件 ignore、フロントエンド 207 件成功、実ゲームのタイトル読み込み成功。[監査記録](AUDIT_164_SUMMARY.md)・[両 OS の CI](https://github.com/shihou1115/emuera-rs/actions/runs/47897537275) |
| 配布 | Windows ZIP と Linux tar.gz の実バイナリをビルドし、両アーカイブの SHA-256 を照合済み。2026-12-08 公開。[配布物](https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.10)・[ビルド](https://github.com/shihou1115/emuera-rs/actions/runs/47958675643) |
| Windows 配布版のデモ | 公開 ZIP の SHA-256 を照合し、同梱 CLI で同梱の「喫茶ひだまり」を `bench examples/llm-demo --runs 1 --json` で実行。50 ターン・1,067 VM ステップ・警告 0、終了理由 `turns_reached`。GUI 操作と第 2.5 節の性能比較は別途実施する。 |
| Windows の自動ゲート再実行（2026-12-09、`a6c8aef`：`v0.1.10` に試験ツールと文書のみ追加） | Clippy 警告 0、Rust 737 件成功・3 件 ignore、実ゲームのスモーク成功（`skipping real variant` なし）、フロントエンド 207 件成功、`check-version --tag v0.1.10` 成功 |
| ベンチマーク（2026-12-09、Windows） | 両ワークロードとも警告 0 で 50 ターン到達、`vm_steps_per_run` は 26,878 / 1,067 で一致。`--synthetic-large` は `total_ms` 中央値 51.60、`peak_kib` 43,836 で基準内。`examples/llm-demo` は `exec_ms` が約 1.3 ms 増え、`total_ms` が基準を 10% 超えた。同じ PC で `v0.1.8` と交互に計測すると `exec_ms` 中央値 1.93 → 3.22 ms で再現し、bisect の結果は `6351d16`（監査修正 05–06）。ベンチは一時フォルダへセーブを書くため、セーブの原子的書き込みに加えた `sync_all` を外すと 2.0〜2.2 ms に戻る。セーブの確実な書き込みのための意図的な変更で、インタプリタの速度低下ではない。メモリは基準 +5.5% で基準内 |
### 安定版までの順序

1. **公開版で実機確認する。** `v0.1.10` が最新版の間に第 4.1 節の更新経路を試し、両 OS の配布 GUI で第 4 節を記録します。本家セーブの読み込み、数日分の進行と再開、30 分以上の連続プレイを優先します。
2. **候補コミットを決める。** セーブ破損、起動・更新不能、診断情報への秘密値の混入など、公開を止める不具合は修正し、発見した OS・ゲーム・操作で再確認します。対象範囲と既知の制限を更新し、Cargo・Tauri の版数とリリースノートを `v0.2.0` にそろえます。
3. **候補を検証して公開を判定する。** 第 2・3 節を候補コミットで実行し、両 OS の実バイナリを梱包します。基準版から変更した箇所の実機試験をやり直し、候補の配布アーカイブでも起動・セーブ再開を確認します。第 5 節を満たしたコミットにタグを付け、ドラフトの配布物とチェックサムを照合してから公開します。

現時点の公開判定は保留です。実機記録には OS、配布タグまたは候補コミット、実施日、結果を残します。以下のチェック欄は安定版の判定用です。

記録欄: 対象コミット `________` / 実施日 `________` / 実施者 `________`

---

## 1. 公開を止める項目（ブロッカー）

- [x] **`serde_json` を 1.0.157 以上へ更新**（`RUSTSEC-2026-0650`、第 3 節：`cargo update -p serde_json` により `1.0.157` へ更新済み）
- [ ] 第 2 節の自動ゲートがすべて成功している
- [ ] 第 4 節の実機確認が Windows / Linux の両方で完了している
- [x] README と `ARCHITECTURE.md` の「v0.1.9」「planned / 追加予定」の記述が、実際に出荷した内容と一致している（外部エディタの参照ダイアログ、Linux の更新確認、診断レポート）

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

`--tag` は検証する版に合わせます（基準版では `v0.1.10`、安定版候補では `v0.2.0`）。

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
| `RUSTSEC-2026-0650` | `serde_json 1.0.154` | 脆弱性（DoS） | **対応済み（1.0.157 へ更新）**。細工した JSON を `Value` に読むとスタックがあふれる問題への修正版へ `Cargo.lock` を更新済み |
| `RUSTSEC-2026-0649` | `serde_json 1.0.154` | 脆弱性 | `Map` から `RawValue` を読むコードが対象。本リポジトリのコードは `RawValue` を使わず、`1.0.157` 更新で合わせて解消済み |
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

### 4.1 公開済みの版で更新経路を確認する（`v0.1.9 → v0.1.10`）

本番の更新先は GitHub の最新公開リリースです。`v0.1.10` が最新版の間に、旧版の配布物を展開した書き込み可能な検証用フォルダで実施します。更新前にゲームのコピーでセーブを作成し、設定値とセーブ位置を控えます。

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| `v0.1.9` の「アップデートを確認」で `v0.1.10` が表示される | [ ] | [ ] |
| ZIP のダウンロード → SHA-256 検証 → 置換 → 再起動で `v0.1.10` になり、元の設定でセーブを再開できる | [ ] | 対象外 |
| 確認画面に対象の `-linux-x64.tar.gz` と SHA-256 が表示され、リリースページを開ける（自動置換は無効） | 対象外 | [ ] |
| 配布物を手動展開して起動できる。Linux は手動更新後も設定を保持し、元のセーブを再開できる | [ ] | [ ] |

### 4.2 ゲーム動作

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 大規模バリアント `era紅魔館protoNTR`: 起動 → ニューゲーム → 数日分の進行 → セーブ → ロードでエラーが出ない | [x] | [ ] |
| 同: 30 分以上の連続プレイで、操作の遅延やメモリの増え続けがない | [x] | [ ] |
| 同: 本家で作ったセーブを読み込める | [x] | [ ] |
| EM+EE サンプル（`Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan`）の各メニュー 100〜105 が動く。`サンプルコード.ERB:139` の既知の診断以外にエラーがない | [x] | [ ] |
| `examples/llm-demo`: ランチャーの「デモを遊ぶ」から開ける。LLM 無効で進行できる。`[112]` が設定案内を表示する | [x] | [ ] |
| `examples/llm-demo`: LLM を有効にすると会話でき、停止させるとエラー表示から復帰できる | [x] | [ ] |

`v0.1.10` の監査修正では、旧形式の名前なし DataTable を含むセーブの読み戻し、通常の画像・音声の再生、LLM キャンセル後に応答が二重にならないことを重点的に確認します。Windows の OneDrive オンライン専用画像は、該当環境での初回取得とゲーム内表示の結果を別記します。[監査修正の詳細](AUDIT_164_SUMMARY.md)

#### GUI の30分連続プレイを自動で記録する

[gui_soak.py](../scripts/gui_soak.py) は配布 GUI の入力欄を操作し、朝のメニューに戻って日付が増えた回数を記録します。シナリオは [era紅魔館protoNTR 0.04 の通常モード](../scripts/soak-scenarios/koumakan.json)と[同梱デモ「喫茶ひだまり」](../scripts/soak-scenarios/hidamari.json)の2本です。Windows と Linux の各デスクトップで実行してください。Python 3.9 以上と、Windows では WebView2 に対応する Edge WebDriver、Linux では WebKitWebDriver、両方で `tauri-driver` を使います。[Tauri のドライバ設定](https://v2.tauri.app/develop/tests/webdriver/manual-setup/)

1. `tauri-driver` を起動します。Windows で Edge WebDriver を PATH に追加していない場合は、`tauri-driver.exe --native-driver "展開先\msedgedriver.exe"` のように指定します。自動プレイツールは GUI・ゲームをコピーし、専用のセーブ先を用意します。Windows では設定と WebView2 のデータも試験フォルダ内に分け、配布 GUI を起動してからドライバーを接続します。Linux では最近のゲーム・ウィンドウ配置・LLM 設定が OS ユーザー側に保存されるため、LLM・ComfyUI を無効にした試験用ユーザーで実行します。
2. 別の端末でリポジトリ直下から実行します。下記の `--app` は展開した配布 GUI の実際のパスに置き換えてください。Linux は `python3` と配布物の `emuera-rs` を使います。

```powershell
python scripts/gui_soak.py --app "配布フォルダ/emuera-rs.exe" --game "E:/AI_temp/Emuera1824+v24/era紅魔館protoNTR" --scenario scripts/soak-scenarios/koumakan.json --out target/soak-koumakan-01
```

3. 初期設定と最初の日送りを終え、朝のメニューに到達してから30分を計測します。入力は標準で3秒間隔です。指定時間後、次の日付まで確認して終了します。短い動作確認には `--minutes 1`、同梱デモには `--game examples/llm-demo` を指定して `--scenario` を省きます。`--out` は実行ごとに新しいディレクトリを指定します。

`summary.json` にプレイ秒数・進んだ日数・入力回数・GUI の SHA-256 が残ります。`events.jsonl` には日付、入力から次の想定画面を観測するまでの時間、10秒ごとのメモリサンプルが残ります。メモリは `psutil` が利用できる場合の GUI とその子プロセスの RSS 合計です。取得できないサンプルは `null` になります。応答時間には WebDriver の通信と画面確認の間隔も含まれます。画面確認の間隔は `--poll`（標準0.2秒）で変更でき、確認回数は `summary.json` の `polls` に残ります。Windows では `--heap-minutes 5` のように指定すると、入力待ちの合間にガベージコレクション後の JavaScript ヒープと DOM 数を記録します。

想定外の入力画面が続いた場合、ゲームが終了した場合、エラーが出た場合は失敗として終了します。停止時の画面末尾は原因の確認用にローカルのイベント記録に残ります。ゲームコピーと試験用セーブも `--out` 内に残ります。`passed` は指定時間とゲーム進行の確認結果です。上の実機欄を埋める際は、メモリ・応答時間の推移も確認し、本家セーブの互換性とセーブ後の再開は個別に記録してください。

別のゲーム用にはシナリオ JSON の `startup` に初期入力、`cycle` に繰り返す入力を記載します。各ステップの `wait`（入力種別）と `expect`（表示テキストの正規表現）が一致すると `input` を送ります。`counter` はサイクル先頭で日数などの増加する整数を1つキャプチャする正規表現です。想定画面の待ち時間は標準60秒で、`--stall` で変更できます。

シナリオ作成時の検証では、`era紅魔館protoNTR 0.04` のコピーを Tauri の `AppSession` で動かし、乱数シード1で朝の表示が1日目から200日目まで進むことを確認しました。

2026-12-08～09 に Windows x64 の公開版 `v0.1.10` で、紅魔館は30分12秒（1 → 150日目、608入力）、喫茶ひだまりは30分2秒（1 → 291日目、582入力）を完走しました。画面応答の95パーセンタイルはいずれも0.266秒でした。両方の追試で、5,000行までの表示履歴と、Edge WebDriver が保持した画面読み取り結果がメモリを消費することを確認しました。その後、画面テキストを返さない観測方式で再試験し、110分の紅魔館連続プレイと確認間隔0.2秒・1秒の比較から、DOM・GUI 本体・JavaScript ヒープが表示履歴の上限で頭打ちになり、残る増加は確認回数に比例する観測由来であることを確認しました。Windows のメモリ安定性は通過と判定しました。[2バリアントの実測・原因調査](MEMORY_SOAK_V0_1_10.md)

セーブ・ロードは [koumakan-saveload.json](../scripts/soak-scenarios/koumakan-saveload.json) と [koumakan-resume.json](../scripts/soak-scenarios/koumakan-resume.json) で確認しました。2026-12-09 に Windows x64 の `v0.1.10` で、1日目にスロット0へセーブし、2日目に進んでからロードすると1日目の朝に戻りました。その後、毎朝の上書きセーブを28回繰り返しながら29日目まで10分12秒進行し、エラーは出ませんでした。続けて GUI を再起動し、`--saves-from` でそのセーブを引き継いでタイトルからロードすると、28日目から再開して44日目まで進みました。最初の試験ではビルドと並行したため応答に最大6秒の遅れがありましたが、単独で実行した再開試験の応答は最大1.06秒でした。

本家 Emuera で作ったセーブは、2026-12-10 に2通りで確認しました。GUI では、紅魔館フォルダにある2023～2024年作成の6スロット（`save00/01/14/17/18/19`）を `koumakan-resume.json` で1つずつタイトルからロードしました。ロード後に1日進めてから2～4分間日送りを続け、全スロットが10～20日進みました。途中では、日の終わりの妊娠イベントやレベルアップの表示も通過しています。セーブした時刻が起床時刻より前の場合、ロード直後の1日目は同じ日付のままになります。これはゲームの仕様（`BEFORETRAIN.ERB` の起床処理）なので、シナリオではロード後に1日進めてから日付の増加を確認します。読み込みだけは [existing_saves_scan.rs](../crates/emuera-runtime/tests/existing_saves_scan.rs) でまとめて確認しました。紅魔館・eraTW 4.920・eratohoK 1.29.3・eraMegaten 0.309・eraGVT 0.407 などの98個（うち2026-11-20より前に作成された本家のセーブ93個）について、スロット情報と変数をすべて読み込めました。

```powershell
$env:EMUERA_SAVE_SCAN = "ゲームフォルダ1;ゲームフォルダ2"
cargo test -p emuera-runtime --test existing_saves_scan -- --ignored --nocapture
```

EM+EE サンプルと同梱デモは、決まった入力を一度だけ流す [gui_steps.py](../scripts/gui_steps.py) で確認しました。最後に警告一覧を読み取り、`allowed_diagnostics` に挙げた既知の行以外があれば失敗にします。2026-12-10 に Windows x64 の `v0.1.10` で実施した結果は次のとおりです。

- [emee-sample.json](../scripts/soak-scenarios/emee-sample.json) では、[100]～[105] の各タブを開き、次の機能を実行しました（46手順・66入力、1分46秒）。効果音・BGM・音量、テキスト画像の生成とサイズ取得、線のスタイル、ファイル名指定の OUTPUTLOG、WebP 画像、720フレームの回転、ERH 変数の名前参照、10,000人の追加とメモリ解放、ツールチップの各設定、div カラムの色・枠線・角の丸み、FORCE_BEGIN でシステム関数を巡ってタイトルへ戻る流れ、QUIT_AND_RESTART。警告一覧は `サンプルコード.ERB:139`「ループ外でBREAK」の1件だけで、OUTPUTLOG のファイルも作られました。マウス位置を読む [103]-6 MOUSEB とファイル・画像生成1の [4] GDRAWLINE は、マウス操作が必要なため手動で確認します。
- [hidamari-offline.json](../scripts/soak-scenarios/hidamari-offline.json) では、公開 ZIP を展開した GUI をゲーム指定なしで起動し、ランチャーの「デモを遊ぶ」で開きました（`--launcher-demo`）。LLM 設定のない専用プロファイルで「オフライン（定型応答）」と表示されました。`[112]` で ComfyUI 設定の案内を表示し、`[101]` の定型応答、一日の終了、スロット5へのセーブとロード、3日目までの進行を確認しました。警告は0件です。

```powershell
python scripts/gui_steps.py --app "配布フォルダ/emuera-rs.exe" --game "E:/AI_temp/Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan" --scenario scripts/soak-scenarios/emee-sample.json --out target/emee-01
python scripts/gui_steps.py --launcher-demo --app "展開した配布フォルダ/emuera-rs.exe" --scenario scripts/soak-scenarios/hidamari-offline.json --out target/demo-01
```

LLM を有効にしたデモは、[gui_llm_demo.py](../scripts/gui_llm_demo.py) と [hidamari-llm.json](../scripts/soak-scenarios/hidamari-llm.json) で確認しました。手順の合間に、設定画面の操作、生成の中断、LM Studio サーバーの停止と再開を挟みます。専用プロファイルで起動するので、利用者の LLM 設定は読み書きしません。2026-12-10 に Windows x64 の `v0.1.10` と LM Studio（`gemma4-12b-qat-uncensored-hauhaucs-balanced`）で実施し、38入力・1分17秒で通過しました。警告は0件です。

- ランチャーからデモを開いて最初からはじめ、メニューの「LLM 接続設定」で接続先とモデルを入力しました。設定画面の接続テストが成功したあと有効にして保存し、プロファイルに設定が保存されたことを確認しました。
- `[109]` で `LLM_READY() = 1` になり、ゲーム内の接続テストは `RESULT = 0` で返答しました。`[101]` の自由会話（`LLM_JSON`）は2.5～3秒で返答しました。
- `[102]` の `LLM_STREAM` は、送信直後と、返答が15文字流れた時点の2回、待機表示の中断ボタンで止めました。どちらも「AI の生成を中断しました」が1回だけ表示されてメニューへ戻り、途中まで流れた文字は画面から消えました。直後の `[101]` も普通に返答しました。
- `lms server stop` でサーバーを止めると、`[101]` は約17秒後に「AI の応答に失敗しました」と定型返答を表示してメニューへ戻りました。`[109]` には `LLM_LAST_ERROR()` が表示され、接続テストも失敗を表示しました。`lms server start` で再開したあとは、設定を変えずに接続テストと `[101]` が成功しました。
- `[108]` の日記生成、スロット6へのセーブとロードを行い、ロード後も「AI：接続中」のまま `[101]` で会話できました。セーブと一緒に `save06.sav.llm_mem.json`（記憶4件・会話スレッド1件）が作られました。

```powershell
python scripts/gui_llm_demo.py --app "展開した配布フォルダ/emuera-rs.exe" --scenario scripts/soak-scenarios/hidamari-llm.json --out target/demo-llm-01 --model "LM Studio で読み込んだモデル ID"
```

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

### 4.6 診断レポートのエクスポート（v0.1.9 で実装）

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| 診断レポートをコピー／取得できる | [ ] | [ ] |
| バージョン・OS・警告件数・直近エラーが含まれる | [ ] | [ ] |
| API キー、ホームディレクトリのユーザー名、ゲームフォルダのフルパスが **含まれない**（出力を目視で検索する） | [ ] | [ ] |
| クラッシュログが `<app_data_dir>/logs/crash-*.log` に保存され、20 件を超えて増えない | [ ] | [ ] |

## 5. 判定

- [ ] 第 1〜4 節がすべて完了している
- [ ] 見つかった不具合は修正したか、既知の制限として `EM_EE_COMPAT_PLAN.md` とリリースノートに記載した
- [ ] `v0.1.10` からの差分を確認し、安定化の修正・テスト・配布準備に収まっている

## 6. 公開後の更新確認

`v0.2.0` が GitHub の最新公開リリースになったら、`v0.1.10` の配布 GUI から本番経路を確認します。ドラフトの段階ではこの更新は通知されません。

| 確認内容 | Windows | Linux |
|---|:---:|:---:|
| `v0.1.10` が `v0.2.0` の更新と OS に対応する配布物を検出する | [ ] | [ ] |
| Windows は自己更新・再起動後、Linux は案内先から手動更新後に、設定を保持して旧セーブから再開できる | [ ] | [ ] |
