# Emuera-rs v0.2.5

`v0.2.4` からの主な変更は、GPU も ComfyUI も使わずに、CPU だけで挿絵を生成できるようになったことです（実験的機能）。画像生成はこれまでどおり任意で、既定では無効です。

## ダウンロードと更新

| 環境 | 配布ファイル | 起動方法 |
|---|---|---|
| Windows x64 | `emuera-rs-v0.2.5-windows-x64.zip` | 展開して `emuera-rs.exe` を起動。WebView2 が必要です。 |
| Linux x64 | `emuera-rs-v0.2.5-linux-x64.tar.gz` | 展開して `./emuera-rs` を実行。WebKitGTK 4.1 と GTK 3 が必要です。 |

手動でダウンロードした配布物は、添付の `SHA256SUMS.txt` で確認できます。Windows 版はコード署名がないため、初回起動時に SmartScreen の警告が出る場合があります。

## CPU だけで挿絵を生成（実験的機能、PR #50）

- 「LLM 接続設定 → 画像生成設定」の「生成方法」で、CPU と ComfyUI を選べます。
- 挿絵タブ、自動挿絵、ERB の `LLM_IMAGE` のすべてで使えます。英語プロンプトを自分で書く生成は、LLM の接続がなくても使えます。
- 画質は「速い」「標準」（512×512）と「高画質」（832×1216）の 3 種類です。
- 生成は PC の中だけで行い、外部へ送信しません。エンジンは必要なときだけ低い優先度で動き、使わない間とアプリの終了時に止まります。
- エンジンとモデル（約 2.1 GB）は同梱していません。画面でライセンスに同意するとダウンロードし、SHA-256 で検証します。中止しても続きから再開でき、画面から削除できます。

「標準」1 枚の時間の例です（Core Ultra 7 265K、Windows）。

| 条件 | 時間 |
|---|---|
| 全 20 コア | 約 11 秒 |
| 高性能コア 4 個に制限 | 約 33 秒 |
| 省電力コア 4 個に制限 | 約 53 秒 |

## その他の変更

- 挿絵タブのサイズに 512×512 を追加しました。

## 互換性と注意点

- セーブ形式の変更はありません。ComfyUI を使っている設定は、そのまま ComfyUI で動きます。
- 画像モデル Anima は、[非商用利用に限るライセンス](https://huggingface.co/circlestone-labs/Anima/blob/main/LICENSE.md)です。
- CPU での生成では、LoRA、カスタムワークフロー、ネガティブプロンプトは使えません。
- CPU での生成は、Windows x64 と Linux x64（Ubuntu 24.04 相当以降）で使えます。Linux では WSL2 でエンジンの導入と生成を確認しましたが、画面からの操作は確認していません。
- 更新前にゲームフォルダーとセーブデータをバックアップしてください。Windows の自己更新は x64 版が対象です。Linux では手動で更新してください。

使い方は [CPU 画像生成ガイド](https://github.com/shihou1115/emuera-rs/blob/v0.2.5/docs/CPU_IMAGE_GUIDE.md)、[ComfyUI ガイド](https://github.com/shihou1115/emuera-rs/blob/v0.2.5/docs/COMFYUI_GUIDE.md)、[LLM ガイド](https://github.com/shihou1115/emuera-rs/blob/v0.2.5/docs/LLM_GUIDE.md)、本家との主な違いや既知の制限は[互換性と既知の制限](https://github.com/shihou1115/emuera-rs/blob/v0.2.5/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)を参照してください。
