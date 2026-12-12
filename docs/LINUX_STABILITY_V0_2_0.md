# v0.2.0 候補の Linux 試験記録

2026-12-12 に Debian GNU/Linux 13 x86_64（WSL2、WSLg の X11）で Linux 版 GUI と CLI を実行しました。対象は `913b3ff` に作業ツリーの修正を加えた候補です。独立した Linux PC、Wayland ネイティブ、物理モニターの着脱は未確認です。

## 配布物と環境

- 表示修正後の候補（revision4）`emuera-rs-v0.2.0-linux-x64.tar.gz` は 26 エントリ。SHA-256 は `217D42474AA5BB7EC32992ADCEF238F3BA65BA14CB99D3CF3F9349E1E72A159E`。チェックサム照合後に展開し、GUI と CLI の実行権限を確認しました。
- 展開した GUI の SHA-256 は `3d4d7862fa133a8bd70825675a0d1d33efabbbe456950a3552164d6fe5a9e0ee`。試験用のゲーム、セーブ、HOME、XDG データを分けました。
- WebKitGTK 4.1 API（2.54.3）、GTK 3.24.49、WebKitWebDriver 2.54.3、tauri-driver 2.2.0、Noto Sans CJK JP、Python 3.13.5、Rust 1.99.1。連続プレイは WSLg、キー入力・クリップボードなどを隔離する追加試験には Xvfb を使用しました。

## 結果

| 試験 | 結果 |
|---|---|
| Rust と Python | ワークスペース 739 件成功、失敗 0、除外 4。全ターゲットの Clippy 警告 0。Python 15 件成功、1 件スキップ |
| CLI | 喫茶ひだまり 50 ターンを 3 回完走。各 1,067 ステップ、警告 0。再梱包前後の CLI は同一 |
| 紅魔館の既存セーブ | 別途実行した読み込み試験で 7 件すべて成功。本家の 2024-03-15 のスロット 0 を GUI で開き、8 日目から 19 日目まで 11 周、61 入力 |
| 喫茶ひだまり | ランチャーから起動し、LLM 無効時の [112] の設定案内、定型応答、セーブとロード、3 日目までを 14 手順・16 入力で確認。診断 0 |
| EM+EE | メニュー 100〜105 を 46 手順・66 入力で完走。OUTPUTLOG のファイル生成を確認。既知の `サンプルコード.ERB:139` のみ。実際の音の聞こえ方は未判定 |
| 初回言語選択 | 日本語・英語・簡体字・繁体字・韓国語を個別に選択。デモ起動ボタン、更新確認ボタン、バージョン表示の翻訳と、ゲームの「最初からはじめる」が日本語のままであることを確認 |
| 手動更新 | ローカルの v0.1.10 タグから作った旧版で英語を選択し、空白と日本語を含むパスのデモを 2 日目にスロット 5 へ保存。終了後、同じ配布先を候補版で更新。英語のまま再開し、3 日目に進行。元のセーブのハッシュは不変 |
| 診断 | WebView から診断レポートを取得し、版・OS・警告件数・直近エラーを確認。CSV のない試験用ゲームは `csv folder not found: <REDACTED>/csv`。保存したダミーキー、ホームとゲームのフルパスは出力されず、設定画面から Xvfb のクリップボードにもコピー成功 |
| LLM 模擬応答 | ループバック上の試験サーバーと `hidamari-llm.json` で 38 入力、45.3 秒、診断 0。生成直後と 8 文字表示後の中断、停止中の定型応答、再接続、セーブ・ロード後の会話を確認。LM Studio の実モデルは未使用 |
| LM Studio 実モデル | 同じシナリオで 38 入力、71.5 秒、診断 0。接続試験は 297 ms。生成直後と 15 文字表示後の中断、サーバー停止時のエラー・定型応答、再接続、ロード後の会話まで確認 |
| 画面・入力 | 全 5 言語で警告一覧、設定、更新ダイアログを確認。紅魔館のウィンドウ配置・ズームの復元、CSV 変更時の再起動通知、CP932 / CRLF の修正・差分再読込・Undo と履歴、外部エディタの参照と起動引数を確認 |

既存セーブ 7 件の走査、CLI 計測、CSV 不足時の診断は表示修正前の結果です。CLI のハッシュは変更ありません。公開ページとの通信、実エディタでの行移動は未確認です。[安定版チェックリスト](STABILITY_CHECKLIST_V0_2_0.md)も参照してください。

### LM Studio の試験条件

Windows の LM Studio に `gemma4-12b-qat-uncensored-hauhaucs-balanced` をコンテキスト長 8,192、識別子 `emuera-linux-qa-1212` で一時ロードしました。WSL2 は NAT 構成のため、Linux 側のループバックと Windows の `127.0.0.1:1234` を WSL の標準入出力で中継しました。外部からの接続は許可していません。Windows の `lms server stop` の後に接続拒否を確認し、中継側からゲームに HTTP 503 を返しました。再起動後は HTTP 200 と会話再開を確認しました。埋め込み API は HTTP 400 で、ベクトル検索の成功は確認できていません。試験後はモデルを解除し、読み込み済み 0 件、サーバー起動中の元の状態を確認しました。

## 連続プレイとメモリ

revision4 の展開後の配布 GUI で、初回の朝から 30 分以上、3 秒間隔で入力しました。応答時間は 0.5 秒間隔の画面確認で次の入力待ちを検出するまでの時間です。RSS は約 10 秒間隔で採取したアプリと WebKit 子プロセスの合計で、共有ページを重複して数える場合があります。複数の試験を並行実行しました。

| ゲーム | プレイ時間 | 進行 | 入力数 | 合計 RSS 中央値（最初 → 最後の 5 分） | 最大 RSS | 応答確認の 95 パーセンタイル（最初 → 最後の 5 分） |
|---|---:|---|---:|---:|---:|---:|
| 紅魔館 | 30 分 10 秒 | 1 → 88 日目 | 633 | 767.5 → 939.0 MiB | 943.5 MiB | 0.507 → 0.506 秒 |
| 喫茶ひだまり | 30 分 01 秒 | 1 → 299 日目 | 598 | 683.4 → 874.7 MiB | 880.1 MiB | 0.508 → 0.507 秒 |

紅魔館は終了後に別プロセスでスロット 0 のコピーを開き、88 日目から 102 日目まで進めました。

停止、エラー、応答時間の悪化は観測しませんでした。紅魔館では WebKitWebProcess の中央値が 407.9 → 548.1 MiB、アプリ本体が 308.6 → 339.2 MiB でした。喫茶ひだまりではそれぞれ 393.1 → 562.2 MiB、238.9 → 260.9 MiB でした。両方で描画プロセスの増加が大きく、紅魔館の最後の 3 区間（各 2 分）の合計 RSS 中央値は 935.3、938.2、941.5 MiB と微増しました。

比較のため revision2 で紅魔館を 1.5 秒間隔で 40 分 07 秒、1,624 入力、232 日目まで実行しました。後半 20 分の合計 RSS 中央値は 2 分ごとに 950.3〜961.7 MiB の範囲で上下し、最後の 5 分は 950.5 MiB でした。revision3 の通常速度でも 30 分 10 秒、633 入力、88 日目まで完走しました。負荷が異なるため、revision4 の通常速度でメモリが横ばいになるかは引き続き未判定です。

## 表示修正前の初回測定

以下はクラッシュログ修正後、警告一覧の表示修正前（revision2）の結果です。GUI の SHA-256 は `38bd19dbe1d413c691bc95518279254dc19524ac3e63cc2aec3cb9f77257b1e0` です。

通常速度では入力間隔を 3 秒、画面の確認間隔を 0.5 秒としました。起動処理が終わり最初の朝を確認してからプレイ時間を計測しています。RSS は約 10 秒間隔で取得したアプリと WebKit 子プロセスの合計で、共有メモリを重複して数える場合があります。複数の試験を並行実行しており、専有メモリや入力から描画までの厳密な時間は測定していません。

| ゲーム | プレイ時間 | 進行 | 入力数 | 合計 RSS の中央値（最初 → 最後の 5 分） | 最大 RSS | 応答確認の 95 パーセンタイル（最初 → 最後の 5 分） |
|---|---:|---|---:|---:|---:|---:|
| 紅魔館 | 30 分 10 秒 | 1 → 88 日目 | 633 | 806.7 → 972.4 MiB | 975.7 MiB | 0.507 → 0.506 秒 |
| 喫茶ひだまり | 24 分 04 秒 | 1 → 240 日目 | 480 | 705.7 → 882.0 MiB | 887.4 MiB | 0.507 → 0.506 秒 |

両試験とも停止やエラーはなく、観測した応答時間の悪化もありませんでした。紅魔館では初回のセーブとロードの後、毎朝スロット 0 を上書きしました。終了後に別プロセスでそのセーブを読み込み、88 日目から 102 日目まで進めました。

最初と最後の 5 分を比べると、紅魔館の WebKitWebProcess は 425.3 → 560.1 MiB、アプリ本体は 329.8 → 358.4 MiB でした。喫茶ひだまりでも WebKitWebProcess が 406.7 → 561.8 MiB、本体が 245.4 → 268.1 MiB となり、増加の大部分は描画プロセスに集中しています。紅魔館の 26〜28 分と 28〜30 分の合計 RSS 中央値は 972.7、971.8 MiB です。横ばいを確認した期間が短いため、長時間のメモリ安定性は判定保留です。

紅魔館で入力間隔を 0.75 秒まで短縮し、二つの方法で同じシナリオを比較しました。

- WebDriver で画面を確認しながら 12 分 04 秒で 990 入力、1 日目から 140 日目へ進みました。別プロセスで再開して 144 日目まで進みました。最後の 5 分の合計 RSS 中央値は 944.8 MiB、うち WebKitWebProcess は 568.4 MiB です。
- 同じ入力処理を WebView のタイマーから呼び出し、プレイ中に WebDriver から画面を取得しない場合は 12 分 04 秒で 997 入力、141 日目まで進みました。最後の 5 分の合計 RSS 中央値は約 960.4 MiB、うち WebKitWebProcess は約 576.6 MiB です。最初の朝は起動後約 27 秒として集計しました。画面のログをまとめる要素は 65 周以降の観測で 20〜21 個でした。

両方とも WebDriver に接続しています。反復的な画面取得を省いても増加したため、取得処理だけを原因とは判断できません。RSS だけでは WebKit 内のキャッシュ、再利用待ちのメモリ、解放漏れを区別できません。

## 試験で見つかった問題

- 英語の警告一覧で閉じるボタンがパネル外に出て、日本語などではボタンの文字が縦に並びました。ヘッダーとボタン群を項目単位で折り返し、英語の件数表示を単複共通にしました。修正後は 5 言語すべてで幅 360 px でも全ボタンがパネル内に収まりました。
- LLM 試験ツールが保存先の確認に Windows 用パスを使用していました。Linux では専用の起動スクリプトで子プロセスの HOME と XDG の保存先を分け、専用プロファイルへの保存を確認するよう変更しました。
- 日本語の描画試験で赤い画素が 385 個あっても、不透明な画素だけでは 4 個となり失敗しました。線や回転画像を除いた文字領域で、赤い画素のアルファ値を合算して判定するよう変更しました。描画処理の変更はありません。
- クラッシュログの保存上限 20 件を超えると、削除済みの連番を再利用し、同一秒・同一更新時刻の場合に古いログを最新と判定しました。プロセスと秒ごとに残存する最大連番の次を使い、欠番の回帰試験を追加しました。修正後、Linux のローテーション試験は 50 回連続で成功しました。

## 再試験の手順

Debian では [ビルド依存関係](../README.ja.md)に加えて `fonts-noto-cjk webkit2gtk-driver python3 python3-psutil dbus-daemon curl` を用意し、`cargo install tauri-driver --version 2.2.0 --locked` でドライバを導入します。リポジトリ直下で以下を実行します。

```sh
pkg-config --modversion webkit2gtk-4.1 gtk+-3.0
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python3 -B -m unittest discover -s scripts
cargo build --release --locked -p emuera-tauri -p emuera-cli
qa=$(mktemp -d)
python3 scripts/package-release.py package --platform linux --tag v0.2.0 --bin-dir target/release --out-dir "$qa/dist"
(cd "$qa/dist" && sha256sum -c *.sha256 && tar xzf *.tar.gz -C "$qa")
app="$qa/emuera-rs-v0.2.0-linux-x64/emuera-rs"
test -x "$app" && test -x "$(dirname "$app")/emuera-cli"
```

次の関数は Bash 用です。試験ごとに新しい出力先を指定し、ドライバの起動前にプロファイルを分離します。下記は順次実行用で、ポート 14444 と 14445 を使います。

```bash
run_gui() (
  set -eu
  name=$1
  shift
  profile=$(mktemp -d "$qa/profile.XXXXXX")
  driver=$(command -v tauri-driver)
  # ランチャー経由のデモは配布先に直接保存する。スロット 5 が空の状態から始める。
  tar xzf "$qa/dist/emuera-rs-v0.2.0-linux-x64.tar.gz" -C "$profile"
  app="$profile/emuera-rs-v0.2.0-linux-x64/emuera-rs"
  export HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
  export XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile" GDK_BACKEND=x11
  setsid dbus-run-session -- "$driver" --port 14444 --native-port 14445 --native-host 127.0.0.1 > "$qa/$name.log" 2>&1 &
  pid=$!
  trap 'kill -TERM -- -"$pid" 2>/dev/null || true' EXIT
  for i in {1..50}; do
    kill -0 "$pid"
    if curl -fs http://127.0.0.1:14444/status | grep -q ready; then break; fi
    sleep 0.2
  done
  python3 -B "$@" --app "$app" --endpoint http://127.0.0.1:14444 --out "$qa/$name"
)
run_gui demo scripts/gui_steps.py --launcher-demo --scenario scripts/soak-scenarios/hidamari-offline.json
# GAME は試験用の紅魔館フォルダーを指定する
run_gui kouma scripts/gui_soak.py --game "${GAME:?}" --scenario scripts/soak-scenarios/koumakan-saveload.json --minutes 30 --pace 3 --poll 0.5 --stall 90
run_gui resume scripts/gui_soak.py --game "$GAME" --saves-from "$qa/kouma/saves" --scenario scripts/soak-scenarios/koumakan-resume.json --minutes 1 --pace 1 --poll 0.3
```
