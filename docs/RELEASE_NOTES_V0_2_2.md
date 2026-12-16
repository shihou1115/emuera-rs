# Emuera-rs v0.2.2

`v0.2.1` からの主な変更は、HTML `<div>` レイアウト／クリック判定・ズーム座標・`TEXTRENDERER` タブ描画の精度向上、マルチモニター／異 DPI 環境でのウィンドウ復元強化、高負荷時のメモリ回収改善、ならびに実ゲーム深掘り検証（`eraFL` クエスト戦闘など）と C# 本家／EM+EE 互換性の選別修正です。

## ダウンロードと更新

| 環境 | 配布ファイル | 起動方法 |
|---|---|---|
| Windows x64 | `emuera-rs-v0.2.2-windows-x64.zip` | 展開して `emuera-rs.exe` を起動。WebView2 が必要です。 |
| Linux x64 | `emuera-rs-v0.2.2-linux-x64.tar.gz` | 展開して `./emuera-rs` を実行。WebKitGTK 4.1 と GTK 3 が必要です。 |

手動でダウンロードした配布物は、添付の `SHA256SUMS.txt` で確認できます。Windows 版はコード署名がないため、初回起動時に SmartScreen の警告が出る場合があります。

## HTML `<div>`・描画・UI の精度向上

- HTML `<div>` の `depth` 指定における前後関係（z-index）の反転を修正し、重なる透明／右寄せ空白 `<div>` や空 `PRINTL` 行が下層ボタンのクリックを遮らないようにしました。
- 位置指定行上の `display='absolute'` 要素の横方向ずれ、CSS zoom 適用時の `absolute-lefttop` / `absolute-leftbottom` 原点ずれ、起動直後の `CLIENTWIDTH` / `CLIENTHEIGHT` 未同期を修正しました。
- `eraFL` の `[画像サイズ:]` 行などで問題になっていた `\t` の描画・折り返し計測について、`TEXTRENDERER` モード時は Windows 本家と同様に `\t` を 0 セル幅として扱い（`GRAPHICS` / `WINAPI` では 8 セル展開を維持）、UI 上での表示も整合しました。

## マルチモニター／異 DPI 復元と高負荷時のメモリ改善

- **マルチモニター／異 DPI 復元**: ウィンドウ位置・サイズ復元を 2 パス化し、移動先モニターの `scale_factor()` と非クライアント枠厚を再取得してクランプし直すことで `WM_DPICHANGED` に追従するようにしました。合わせて起動直後の追跡猶予（250 ms）や `0` サイズ更新時の上書き抑止、`SetWindowPos=YES` 時の論理サイズ再適用を実装し、3 モニター実機および模擬異 DPI（100% ↔ 150% ↔ 200%）テストで動作を確認しました。
- **高負荷時のメモリ改善**: 512 要素以上のキャラクター配列で後半（`index >= len / 2`）へ `0` を書き込む際に全行を展開しないようにし、タイル化済み `Canvas` への `GGETCOLOR` / `SPRITEGETCOLOR` は該当 16×16 タイル 1 枚から直接読み出すよう最適化しました。さらに `GDISPOSE` でエントリ自体を削除し、入力待機時に孤立タイルを `prune()` ＋ OS へ返却するようにしました。
  - 代表計測値（Windows CLI ベンチ・60 ターン後）: 大量配列後半 0 書込 (`char_upper_zero`) でピーク私有メモリ `190.77 → 24.99 MiB`・`exec_ms` `334.2 → 258.6 ms`、タイル読出 (`gfx_ggetcolor`) で終端私有メモリ `79.21 → 16.38 MiB`・`exec_ms` `1,233.6 → 115.8 ms`。
  - Windows GUI（WebView2 含む）高負荷ソーク試験では、1.5 分間（185 サイクル、4,464 面生成／4,440 面破棄）をエラー 0 件・本体私有メモリ `106.3〜107.4 MiB` 横ばいで完走しました。

## 実ゲーム深掘り検証と C# / EM+EE 互換修正

- **DataTable `DT_ROW_ADD` / `DT_ROW_SET` の `"ID"` 列互換**: 本家 EM+EE に合わせて `DT_ROW_ADD` / `DT_ROW_SET` では厳密な小文字 `"id"` のみ読み取り専用として拒否し、`"ID"` 等での明示 ID 指定（一意性・非 null 検証および単調増加カウンタ更新付き）を許可しました（`DT_CELL_SET` は従来通り大小文字区別なしで `0` を返します）。これにより `eraFL` のクエスト戦闘（`CLOSE_COMBAT` 内の `CC_SP_TOKEN_NUM` テーブル構築）が正常に進行するようになりました。
- **`compat-survey` 選別修正（3 グループ 12 件）**:
  - 空／数字始まりの `@` / `$` ラベルに本家同様 Lv2 `関数名が不正であるか存在しません` を出し、ラベル辞書への登録を抑止しました。
  - `REF` 仮引数の型・次元数不一致メッセージ（`型が異なる変数は参照できません` / `次元数が異なる変数は参照できません`）および引数番号接頭辞を本家に統一しました。
  - `UNICODE()` に制御文字（`< 0x001F` または `0x007F..=0x009F`）が渡された際の実行時システム行通知と定数式ロード時 Lv1 警告を整合しました。
  - `compat-survey`（`main` スイート全 2,898 件）は `matched_scoped` **2,441 → 2,461（+20）**、`different` **77 → 65（-12）**、`execution_unavailable` **4 → 0（-4）**、`unverified` **376 → 372（-4）**、既存一致項目からの退行 **0 件** を確認しました。

## CI・配布確認・ドキュメント同期

- Windows x64 で `v0.2.0 → v0.2.1` の本番自己置換アップデート経路（SHA-256 検証・設定／セーブ維持）を、WSLg（Ubuntu 24.04）で Linux x64 配布版（`v0.2.1`）の起動・セーブ／ロード・ベンチ完了を確認しました。
- Python スクリプト単体テスト（`scripts/test_*.py`）を CI の `ubuntu-latest` / `windows-latest` 両方へ組み込み、`EM_EE_COMPAT_PLAN.md`・`COMFYUI_GUIDE.md`・`ARCHITECTURE.md` の記載を実装に合わせて更新しました。

## 互換性と注意点

セーブ形式の変更はありません（1808 形式バイナリ・EM 拡張・`ZipSaveData` とも互換性を維持しています）。更新前にゲームフォルダーとセーブデータをバックアップしてください。Windows の自己更新は x64 版が対象です。Linux では手動で更新してください。

本家との主な違いや既知の制限は[互換性と既知の制限](https://github.com/shihou1115/emuera-rs/blob/v0.2.2/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)を参照してください。

## 検証記録

- Windows CLI スモーク（`variant_smoke.py --existing-saves`）で 11 バリアント全件通過を確認しました（`eraFL` 仲間同行・`ゴブリンの洞窟` `CLOSE_COMBAT`・帰還・セーブ／リロード、`ShinEraTenseiP` 手動戦闘ターン・`ANALYZE`、`erablue_resort`、`eraThe World` 掃除＋移動、`eraOCGⅡ` 勉強＋デッキ編集、`era_inSchool`、`era悪魔でメイド` 調教実行を含む）。
- `era紅魔館protoNTR` のタイトル読込スモーク（`real_game_read_only_title_smoke`）およびデバッグ・リリース両構成の全ワークスペース自動テスト通過を確認しました。

[バリアント深掘り検証](https://github.com/shihou1115/emuera-rs/blob/v0.2.2/docs/VARIANTS_V0_2_2.md)・[異 DPI／メモリ高負荷検証](https://github.com/shihou1115/emuera-rs/blob/v0.2.2/docs/MEMORY_STRESS_V0_2_2.md)・[Linux 配布版確認記録](https://github.com/shihou1115/emuera-rs/blob/v0.2.2/docs/LINUX_STABILITY_V0_2_1.md)
