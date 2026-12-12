# Emuera-rs v0.2.0 Stable

v0.1.10 からの主な変更は、EM+EE のマウス入力と Windows のウィンドウ復元の修正です。対象は Emuera 1824 + 私家改造版 v24 と EMv18+EEv56 です。

## ダウンロードと更新

| 環境 | 配布ファイル | 起動方法 |
|---|---|---|
| Windows x64 | `emuera-rs-v0.2.0-windows-x64.zip` | 展開して `emuera-rs.exe` を起動。WebView2 が必要です。 |
| Linux x64 | `emuera-rs-v0.2.0-linux-x64.tar.gz` | 展開して `./emuera-rs` を実行。WebKitGTK 4.1 と GTK 3 が必要です。 |

手動でダウンロードした配布物は、添付の `SHA256SUMS.txt` で確認できます。Windows 版はコード署名がないため、初回起動時に SmartScreen の警告が出る場合があります。

## 主な機能

画面はいずれも v0.2.0 の Windows 版です。ローカルの LM Studio と ComfyUI に接続して撮影しました。

### LLM 連携

LM Studio などの OpenAI 互換のローカル LLM と、ERB スクリプトから会話できます。同梱デモ「喫茶ひだまり」では、キャラクターが CSV の設定と好感度などの数値に合わせて返答し、会話の内容を記憶して、セーブと一緒に保存します。返答の逐次表示、生成の中断、サーバー停止時の定型返答への切り替えにも対応しています。LLM がなくても、定型の返答で最後まで遊べます。

![同梱デモで灯に話しかけ、LLM の返答とパラメーターの変化が表示された画面](https://raw.githubusercontent.com/shihou1115/emuera-rs/master/docs/images/v0.2.0/llm-talk.png)

### エラー・警告の指摘と修正

警告・エラー一覧に、原因の候補と修正案を表示します。静的解析によるクイック修正は LLM なしで動きます。LLM を設定すると、「AI 解説」で原因の説明も読めます。修正案は差分を確認してからファイルに書き込みます。文字コードと改行コードはそのまま保たれ、あとから元に戻せます。

<p>
<img src="https://raw.githubusercontent.com/shihou1115/emuera-rs/master/docs/images/v0.2.0/diag-ai-quickfix.png" width="400" alt="警告一覧。関数名の綴り違いの候補と AI 解説、ENDIF の閉じ忘れに対するクイック修正が表示されている">
<img src="https://raw.githubusercontent.com/shihou1115/emuera-rs/master/docs/images/v0.2.0/diag-apply-preview.png" width="400" alt="クイック修正をファイルに適用する前の差分の確認画面">
</p>

### 画像生成（実験的）

ComfyUI とつなぐと、ERB の `LLM_IMAGE` で画像を生成し、ゲーム画面に表示できます。デモの `[112]` では、LLM が現在の相手と会話の流れから英語のプロンプトを作り、ComfyUI で挿絵を描きます。

![デモの [112] で、LLM が作ったプロンプトから ComfyUI が挿絵を生成して表示した画面](https://raw.githubusercontent.com/shihou1115/emuera-rs/master/docs/images/v0.2.0/comfyui-scene.png)

## 操作と表示

- ゲーム画面でマウスボタンを押したときと離したときの状態を、`GETKEY` と `GETKEYTRIGGERED` で取得できるようにしました。EM+EE サンプルで色を選んでカウントを増やす操作、線の始点と終点の指定、メニューに戻る操作を確認しました。
- マウスボタンの `GETKEYTRIGGERED` は、前回の判定から 100 ms 以内であれば、その間に押して離した短いクリックも一度検出します。複数回のクリックをすべて記録する機能ではありません。キーボードの判定方法は従来どおりです。
- Windows で最大化して終了した後、次回起動時は表示前に最大化し、通常表示に戻したときは最大化前の位置とサイズを使うようにしました。旧版ですでに位置が上書きされた場合は、通常表示に戻して希望の位置に移動してください。
- 画面の下端や右端でウィンドウを復元するとき、タイトルバー、メニュー、枠を含めて作業領域に収めるようにしました。
- 韓国語の設定画面で、更新の確認を始める前から「確認中」と表示されていたボタンを修正しました。
- 警告一覧で操作ボタンがパネルの外に出たり、ラベルが縦に折り返されたりする問題を修正しました。

## 診断

- 同じ秒にクラッシュログを連続保存し、古いログを削除した後に、診断レポートが最新のログを取り違えることがある問題を修正しました。

## 互換性と注意点

セーブ形式の変更はありません。更新前にゲームフォルダーとセーブデータをバックアップしてください。Windows の自己更新は x64 版が対象です。Linux では手動で更新してください。

Linux で OS の関連付けからソースを開くには `xdg-open` が必要です。利用できない場合は設定画面でエディタを指定してください。セーブ時は書き込みの完了を待つため、保存先によって待ち時間が変わります。

本家との主な違いには HTML の文字幅計算、グラフィックスの縁取り・斜体、MIDI・.NET プラグインの非対応があります。[互換性と既知の制限](https://github.com/shihou1115/emuera-rs/blob/v0.2.0/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)を参照してください。

## 検証記録

Windows と Linux（Debian 13 / WSLg）で、v0.1.10 の「喫茶ひだまり」のセーブを候補版で読み込み、翌日まで進めました。物理モニターの着脱や、表示倍率が異なる画面間の移動は未確認です。

[公開前チェックリスト](https://github.com/shihou1115/emuera-rs/blob/v0.2.0/docs/STABILITY_CHECKLIST_V0_2_0.md)・[Linux の連続プレイ試験](https://github.com/shihou1115/emuera-rs/blob/v0.2.0/docs/LINUX_STABILITY_V0_2_0.md#通常速度の延長試験)・[Windows のメモリ調査（v0.1.10）](https://github.com/shihou1115/emuera-rs/blob/v0.2.0/docs/MEMORY_SOAK_V0_1_10.md)
