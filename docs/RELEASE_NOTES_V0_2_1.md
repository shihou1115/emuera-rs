# Emuera-rs v0.2.1

v0.2.0 からの主な変更は、実ゲーム 11 バリアントおよび C# 本家挙動との互換性向上と、メモリ使用量の削減・読み込み／実行の高速化です。対象は Emuera 1824 + 私家改造版 v24 と EMv18+EEv56 です。

## ダウンロードと更新

| 環境 | 配布ファイル | 起動方法 |
|---|---|---|
| Windows x64 | `emuera-rs-v0.2.1-windows-x64.zip` | 展開して `emuera-rs.exe` を起動。WebView2 が必要です。 |
| Linux x64 | `emuera-rs-v0.2.1-linux-x64.tar.gz` | 展開して `./emuera-rs` を実行。WebKitGTK 4.1 と GTK 3 が必要です。 |

手動でダウンロードした配布物は、添付の `SHA256SUMS.txt` で確認できます。Windows 版はコード署名がないため、初回起動時に SmartScreen の警告が出る場合があります。

## バリアント・C# 互換性の向上

- `setting.json` の `UseScopedVariableInstruction` 有効時に `VARI` / `VARS` が同名の組み込み変数（禁止設定を含む）や広域変数を関数内で隠せるようにし、型名 `INT` / `STR` と CLI `check` への設定反映にも対応しました（eraFL 0.4900）。
- `setting.json` の `UseRenameInCharaCSV` に対応し、`_Rename.csv` 使用時の `Chara*.csv` 内 `[[...]]` 展開を実装しました。
- XML / XPath: XML 要素が空要素（`<tag/>`）か開始・終了タグ（`<div></div>`）かを編集後も保持し、XPath 1.0 の 12 軸、`comment()`、`concat()`、逆方向軸の `position()`、接頭辞付き要素名に対応しました。
- HTML / UI / 入力: `HTML_PRINT_ISLAND` のレイヤー描画と `HTML_PRINT_ISLAND_CLEAR` のレイヤー指定、アイランド上のマウス押下・ホイール処理、`INPUTMOUSEKEY` からのボタン値伝達（`RESULTS:5`）、`HTML_GETPRINTEDSTR` の引数省略、`GETCONFIG("ウィンドウ高さ")`（EE v55 互換）、`HTML_PRINT HTML, 1` 追記形式に対応しました。
- ERD・構文・実行互換性: `CHARADATA` 文字列添字および `CVARSET` の `@2.ERD` フォールバック、括弧付き引数、`STRFORM` 内の関数ローカル変数参照、`REF` 仮引数の添字表記、エラー行を含むラベルの保持を実装しました。さらに C# 実装との互換性比較に基づき、制御構文（`TRYC`/`CATCH`/`ENDCATCH`、`TRYCGOTO`、`NOSKIP`、`SKIPDISP`、`SIF`、`DO-LOOP`）、配列・文字列・キャラ・描画・テキスト I/O 命令の評価順・境界判定・エラー文言を整合しました。

## メモリ削減と高速化

- **メモリ削減**: 16 行以上の関数本体を位置非依存形式で圧縮保持（初回実行時に展開）、`GCREATE` 画像の 16×16 タイル重複排除と入力待ち時の回収、512 要素以上のキャラクター配列の末尾ゼロ省略保持、未確保 1 次元ユーザー配列の維持、ロード時解析済み引数木の遅延再構築を実装しました。
  - 代表値（Windows GUI タイトル待機時・WebView2 含む私有メモリ中央値）: `eraThe World` 975.1 → 451.3 MiB、`eraMegaten 0.309` 1,319.9 → 624.4 MiB、`eraOCGⅡ` 882.0 → 712.0 MiB。
- **高速化**: 関数本体圧縮の `zlib-rs` 化・並列化、キャラ CSV 並列読み込み、ERB 探索・識別子辞書・Windows パス解決の最適化、VM ディスパッチ・ローカル変数／ループ更新・文字列配列検索・拡大縮小描画・`ARRAYCOPY`・XML 解析・`GETMILLISECOND`/`GETSECOND` オフセットキャッシュを最適化しました。
  - 代表値（Windows CLI、NVMe セーブ先、第 2 ラウンド）: `eraFL` 再開・休憩 5 回・保存が 1.212 → 1.033 秒（`-14.8%`）、`Blue Resort` が 3.236 → 1.769 秒（`-45.3%`）。ループ改善単体でも `eraFL` は 3.131 → 2.171 秒へ短縮しました。

## 互換性と注意点

セーブ形式の変更はありません（1808 形式バイナリ・EM 拡張・`ZipSaveData` とも変更前後で相互読込を確認しています）。更新前にゲームフォルダーとセーブデータをバックアップしてください。Windows の自己更新は x64 版が対象です。Linux では手動で更新してください。

本家との主な違いや既知の制限は[互換性と既知の制限](https://github.com/shihou1115/emuera-rs/blob/v0.2.1/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)を参照してください。

## 検証記録

Windows CLI で 11 バリアント（修正対象 8 作品＋回帰確認専用 3 作品）の新規開始・既存セーブ再開を確認し、Windows GUI で 8 作品の再開および `eraFL 0.4900` の 30 分連続進行（2,641 入力、2 期目→686 期目）を確認しました。

[バリアント互換性試験](https://github.com/shihou1115/emuera-rs/blob/v0.2.1/docs/VARIANTS_V0_2_1.md)・[eraFL 0.4900 検証記録](https://github.com/shihou1115/emuera-rs/blob/v0.2.1/docs/ERAFL_V0_2_1.md)・[性能測定記録](https://github.com/shihou1115/emuera-rs/blob/v0.2.1/docs/BENCHMARK_V0_2_1.md)
