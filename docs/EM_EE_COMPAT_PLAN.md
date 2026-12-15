# Emuera.NET EM+EE 互換実装計画（6フェーズ設計）

- **対象リポジトリ**: `E:\AI_temp\emuera-rs`
- **互換ターゲット**: `Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan`
- **公式リファレンス**: <https://evilmask.gitlab.io/emuera.em.doc/index.html>
- **参照環境（厳格に読み取り専用）**:
  - `E:\AI_temp\Emuera1824+v24`（`era紅魔館protoNTR` を含む 1824+v24 基準）
  - `E:\AI_temp\Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan`

---

## v0.2.1 の全体目標

バリアント互換性の向上を目標とします。[era_test の試験表](VARIANTS_V0_2_1.md)の8作品を修正対象とし、開発終了の eraGVT 社会派ニュース版、eraMegaten 0.309、eratohoK 1.29.3 は他作品の修正に伴う回帰確認のみ行います。[eraFL 0.4900](ERAFL_V0_2_1.md)では日送り、保存、再起動後のロードも確認します。

## v0.2.0 Stable Compatibility Matrix & Known Limitations

互換ターゲットは `Emuera 1824 + 私家改造版 v24` と、その拡張の `EMv18+EEv56` です。この節は要約で、根拠と詳細は第 4〜8 節にあります。実機での最終確認項目は [STABILITY_CHECKLIST_V0_2_0.md](STABILITY_CHECKLIST_V0_2_0.md) を参照してください。

凡例: ✅ 対応 / ⚠️ 対応（近似・一部差あり） / ❌ 非対応

| 領域 | 状態 | 内容 |
|---|:---:|---|
| 1824+v24 の CSV / ERH / ERB 実行 | ✅ | `era紅魔館protoNTR` を回帰確認の基準にしています |
| セーブデータ（テキスト / 1808 形式バイナリ） | ✅ | EM 拡張を使わないゲームでは 1808 形式を維持します |
| 文字コード | ✅ | Shift_JIS / UTF-8（BOM 有無）/ UTF-16（BOM） |
| EM+EE 設定・`setting.json`・`.als`・ERD | ✅ | 第 3 節 |
| リフレクション・動的変数・テキスト I/O 拡張 | ✅ | `VARI` / `VARS` の再実行は値を再初期化しません（第 4 節） |
| `XML_*` / `MAP_*` / `DT_*` / `ZipSaveData` | ✅ | `XML_*` の XPath はサブセット（XPath 1.0 の 12 軸・`comment()`・`concat()` に対応。未対応の軸指定や関数はエラーになります） |
| 入力拡張・`HTML_PRINT_ISLAND`・ツールチップ・背景画像 | ✅ | 第 6 節・第 8.4 節 |
| マウスボタンの `GETKEYTRIGGERED` | ⚠️ | 前回の判定から 100 ms 以内なら、押して離した後でも未検出の変化を 1 回返します。判定間隔内に複数回押すと取りこぼす場合があります。`GETKEY` は現在の押下状態を返します |
| HTML `<div>` レイアウト | ⚠️ | EM+EE 実機との 1px 単位の一致は未検証です |
| `HTML_STRINGLEN` / `HTML_STRINGLINES` / `HTML_SUBSTRING` | ⚠️ | `<img>` / `<shape>` の幅は反映しますが、文字幅は実フォントではなく半角・全角のセル換算です（太字などの幅の差は反映しません） |
| `G*` グラフィックス・カスタムフォント | ⚠️ | `GDRAWTEXT` の縁取りは `GSETPEN` 設定時に円盤膨張で近似し、斜体は簡易シアーです（GDI+ とは描画が異なります） |
| サウンド（MP3 / WAV / OGG） | ✅ | SE 10 チャンネル + ループ BGM |
| MIDI（`.mid`） | ❌ | 再生せず無視します（`EXISTSOUND` はファイルがあれば `1`） |
| `CALLSHARP`（.NET プラグイン） | ❌ | 実行時に未対応エラー |
| `UPDATECHECK` の通信 | ❌ | 通信せずにオフラインの結果を返します（アプリ自体の更新確認は別機能） |
| Rikaichan / クリップボード監視 / 本家の `lang/*.xml` と `Ctrl-Z` | ❌ | 設定キーは警告なしで読み飛ばします（アプリ独自の 5 言語 UI はあります） |
| `BITMAP_CACHE_ENABLE` | ⚠️ | 受け付けるだけで効果はありません |

### 実行環境の既知の制限

- 配布アーカイブは Windows x64 と Linux x64 のみです。
- アプリ内の自己置換アップデートは Windows x64 のみです。
- Windows の実行ファイルはコード署名していないため、SmartScreen の警告が出る場合があります。
- Linux で `GDRAWTEXT` に日本語を描くには日本語フォントが必要です。
- Linux の既定アプリでソースを開くには `xdg-open` が必要です。ない場合は外部エディタを明示的に指定してください。
- セーブはファイルの同期完了を待ってから置き換えます。保存先の応答時間がセーブを伴う処理の所要時間に影響します。
- `emuera-cli run` は非同期の `LLM_*` 命令を実行しません（`ai-playtest` / `replay` を使います）。

---

## 1. 方針・スコープ・制約

### 1.1 基本方針
1. **後方互換性 100% 維持**: EM+EE 拡張機能を使用しない既存の Emuera 1824+v24 バリアント（`era紅魔館protoNTR` 等）および 1808 形式バイナリ `.sav` 互換性を一切損なわない。
2. **実測ベースの仕様準拠**: CLR メタデータ・同梱ドキュメント・公式オンラインドキュメント（`search_index.json`）・サンプルスクリプトの仕様に沿って、命令・式中関数・コンフィグ・ERD・保存形式を順次実装する。

### 1.2 スコープ外機能と互換ポリシー
以下はスコープ外とするが、`emuera.config` 等にキーが含まれていてもパースエラー・警告を出さずに読み飛ばす。
- **Rikaichan**: リアルタイム翻訳辞書・辞書検索命令・`RIKAICHAN*` 設定。
- **Emuera-Anchor クリップボード監視**: 自動コピー系機能・クリップボード関連設定。
- **多言語 UI XML (`lang/*.xml`) / `Ctrl-Z` Undo**: UI 多言語切り替え・取り消し機能。
- **`UPDATECHECK` ネットワーク更新確認**: 通信による更新確認は行わない（`ForbidUpdateCheck` 設定を保持し、`UPDATECHECK` 命令実行時は安全なオフライン応答／スタブで処理）。
- **`CALLSHARP`**: .NET プラグイン実行は構文として解釈可能にしつつ、実行時は未サポートエラーを明示的に返すスタブとして扱う。

### 1.3 サウンド再生ポリシー
- `PLAYSOUND` / `PLAYBGM` / `STOPSOUND` / `STOPBGM` / `SETSOUNDVOLUME` / `SETBGMVOLUME` / `EXISTSOUND`:
  - **対応形式**: MP3 / WAV / OGG（Tauri フロントエンド WebAudio 10 チャンネル同時 SE 再生 + ループ BGM）。
  - **MIDI (`.mid`)**: クラッシュさせずログ出力のみでクリーンに無視する。ただし `EXISTSOUND` はファイル自体が `sound/` 配下に存在すれば `1` を返す。

---

## 2. 全6フェーズ構成

| Phase | テーマ | 主な対象機能 |
|---|---|---|
| **Phase 1** | 設定・前処理・文字コード・GameBase・CSV Alias・ERD 基盤 | `emuera.config` 拡張 7 項目、`setting.json`、`;^;`・`ReplaceContinuationBR`・`#` フォルダ優先読込、BOM無し UTF-8/Shift-JIS 混在読込、`バージョン名`/`バージョン情報URL`、`DAY`/`TIME`/`MONEY` CSV、`.als` エイリアス、ERD（1D〜3D/`CHARADATA`）、`GETNUM` 次元引数、`VARSIZE` `VarsizeDimConfig`、`ERDNAME`、`GETCONFIG`/`GETCONFIGS` 同期、`COUNT,-1` 禁止対応、Tauri `ConfigDialog` 同期 |
| **Phase 2** | フロー制御・リフレクション・動的変数・テキスト I/O 拡張 | `QUIT_AND_RESTART`, `FORCE_QUIT`, `FORCE_QUIT_AND_RESTART`, `FORCE_BEGIN`, `TRYCALLF`, `TRYCALLFORMF`, `VARI`, `VARS`, `EXISTFUNCTION`, `GETDOINGFUNCTION`, `GETDISPLAYLINE`, `SAVETEXT`/`LOADTEXT` 相対パス+`ValidExtension` 制限, `OUTPUTLOG` ファイル名指定, 正規表現・ビット/文字列/メモリ系補助命令・関数 |
| **Phase 3** | EM データ構造・拡張永続化 | `XML_*`、`MAP_*`、`DT_*`（DataTable / `DT_SELECT` / シリアライズ）、`VarExt.csv`、EM セーブ拡張・`ZipSaveData` 圧縮セーブ対応（非使用時は 1808 形式完全維持） |
| **Phase 4** | 入力拡張・HTML `<div>`/Island・ツールチップ・背景画像 | `BINPUT`/`BINPUTS`/`ONEBINPUT`/`ONEBINPUTS`/`INPUTANY`/`FLOWINPUT`/`FLOWINPUTS`/`MOUSEB`/`SKIPLOG`/`GETTEXTBOX`/`SETTEXTBOX`、`AWAIT`+`INPUTMOUSEKEY` ボタン対応、`PRINTN` 系、`HTML_PRINT_ISLAND`/`HTML_PRINT_ISLAND_CLEAR`、`<div>` レイアウト、`TOOLTIP_IMG` 等ツールチップ拡張、`SETBGIMAGE`/`REMOVEBGIMAGE`/`CLEARBGIMAGE` |
| **Phase 5** | グラフィックス・カスタムフォント・WebAudio | `GDRAWTEXT`, `GDRAWLINE`, `GDASHSTYLE`, `GDRAWGWITHROTATE`, `GGETFONT`/`GGETFONTSIZE`/`GGETFONTSTYLE`/`GGETTEXTSIZE`, `SPRITEDISPOSEALL`, `GCREATEFROMFILE` 相対パス拡張、`font/*.ttf`/`otf` 読み込み、WebAudio 10ch SE + BGM |
| **Phase 6** | 統合監査・実機互換検証 | `era紅魔館protoNTR` 完全回帰確認、EM+EE サンプルスクリプト群（`ERB/サンプルコード.ERB`、`ERB/カラム機能(div).ERB` 等）の包括検証・品質監査 |

---

## 3. Phase 1 詳細チェックリスト & 完了条件

### 3.1 `emuera-core` (`config.rs`, `setting.json`, `encoding.rs`, `stream.rs`)
- [x] `ConfigCode` / `Config` に EM+EE 拡張 7 項目を追加:
  - `ForbidUpdateCheck` (`UPDATECHECKを許可しない`, `bool`, 既定 `false`)
  - `UseERD` (`ERD機能を利用する`, `bool`, 既定 `true`)
  - `VarsizeDimConfig` (`VARSIZEの次元指定をERD機能に合わせる`, `bool`, 既定 `false`)
  - `CheckDuplicateIdentifier` (`ERDで定義した識別子とローカル変数の重複を確認する`, `bool`, 既定 `false`、ドキュメント表記 `"ERDの識別子とローカル変数の重複を確認する"` も受理)
  - `ReplaceContinuationBR` (`行連結の改行コードの置換文字列`, `String`, 既定 `" "`、設定ファイルでは `"..."` クォートを剥がし保存時はクォート付で書き戻す)
  - `ValidExtension` (`LOADTEXTとSAVETEXTで使える拡張子`, `String`, 既定 `"txt"` + `valid_extensions()` ヘルパー)
  - `ZipSaveData` (`セーブデータを圧縮して保存する`, `bool`, 既定 `false`)
- [x] `ConfigCode::from_key` を ASCII 大文字・小文字非区別化し、EM+EE 大文字混在キー（例: `ERAMAKER互換性に関する警告を表示する`, `セーブデータをSAVフォルダ内に作成する`）を正しく認識する。
- [x] スコープ外 `emuera.config` キー（Rikaichan / クリップボード / 表示言語 / Ctrl-Z / BOM無しUTF-8設定等）で警告やエラーを出さない。
- [x] `GETCONFIG` / `GETCONFIGS` に上記 7 項目を追加。
- [x] `SettingJson`（`UseButtonFocusBackgroundColor`, `UseNewRandom`, `UseScopedVariableInstruction`）を `setting.json` から読み込み可能にする。
- [x] `decode_era_bytes`: BOM 無しファイルで有効な UTF-8（かつ C1 制御文字 `U+0080..=U+009F` を含まない）場合は UTF-8 として復号し、それ以外は `default_encoding(lang)`（Shift-JIS 等）を維持。
- [x] `EraStreamReader`: `;^;` 行を有効行として展開し、`{ ... }` 行連結に `replace_continuation_br` を使用、`#` を含むフォルダを優先する `discover_files_prioritized` を提供。

### 3.2 `apps/tauri/frontend` (`dialogs.mjs`, `frontend.test.mjs`)
- [x] 既存の 4 タブ構成を維持し、`CONFIG_TABS` / `CONFIG_DESCRIPTIONS` / `RUST_CONFIG_EDITABLE_KEYS` に 7 項目を 1 対 1 同期。
- [x] `node --test apps/tauri/frontend/frontend.test.mjs` が全件成功する。

### 3.3 `emuera-data` (`var_code.rs`, `game_base.rs`, `constant.rs`)
- [x] `GameBase`: `バージョン名` (`version_name`), `バージョン情報URL` (`url`) を読み込み。
- [x] `VariableCode`: `DAYNAME`, `TIMENAME`, `MONEYNAME`, `GAMEBASE_VERSIONNAME`, `GAMEBASE_URL` を追加し、`COUNT` に `CAN_FORBID` フラグを設定。
- [x] `CsvNameTable`: `DAY.CSV`, `TIME.CSV`, `MONEY.CSV` を追加。
- [x] `.als` エイリアスファイルを各 CSV テーブルに対応づけ、`names` の正規名称を上書きせずに `name_to_int_dics` に追加登録。
- [x] `ErdStore`: `CSV/<Var>.csv`, `ERB/<Var>.ERD`, `<Var>@1..3.ERD` を読み込むデータモデルを構築し、同一インデックスの複数エイリアス許可・同一識別子の重複定義エラー検出・範囲外警告を実装。

### 3.4 `emuera-script` / `emuera-runtime`
- [x] `;^;`・`ReplaceContinuationBR`・`#` フォルダ優先順を `HeaderFileLoader` / `ErbLoader` へ配線。
- [x] `var_eval.rs`: `GAMEBASE_VERSIONNAME`, `GAMEBASE_URL`, `DAYNAME`, `TIMENAME`, `MONEYNAME` の評価に対応。
- [x] `Expr::ErdStrArg`: `USERGLOBAL` / `USERCHARA`（1D〜3D / `CHARADATA`）の文字列添字および `CVARSET` の解決に対応。
- [x] `GETNUM` / `GETNUMB` 第 3 引数（1 始まり次元指定）と ERD 対応、`ERDNAME`（式・命令両対応）追加、`VARSIZE` の `VarsizeDimConfig` 対応。
- [x] `CheckDuplicateIdentifier` 有効時のローカル変数・仮引数重複警告、および `COUNT,-1` 時の `REPEAT` ロード時警告＋実行時エラー。
- [x] `RuntimeGame` で `SettingJson` と ERD データをロードし、`debug_cmd.rs::preserve_fixed_fields` に 7 コンフィグを追加。

### 3.5 Phase 1 完了基準
- `cargo test --workspace` 全テスト合格（`lm_studio_live_connection_test` 等の明示 ignore 除く）
- `cargo clippy --workspace --all-targets -- -D warnings` 警告ゼロ
- `node --test apps/tauri/frontend/frontend.test.mjs` 全合格
- `cargo build -p emuera-tauri` 成功
- `E:\AI_temp\Emuera1824+v24\era紅魔館protoNTR` および `E:\AI_temp\Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan` への書き込みゼロ・回帰ゼロ

---

## 4. Phase 2 実施結果

### 4.1 式中関数（`crates/emuera-script/src/methods/reflect.rs`、命令としても使用可）
| 区分 | 関数 |
|---|---|
| 関数リフレクション | `EXISTFUNCTION`（0=なし/組込, 1=通常, 2=`#FUNCTION`, 3=`#FUNCTIONS`、第2引数非0で大文字小文字無視）, `EXISTMETH`, `GETMETH`, `GETMETHS`, `ENUMFUNCBEGINSWITH/ENDSWITH/WITH`, `GETDOINGFUNCTION` |
| 変数・マクロ | `EXISTVAR`（整数1/文字列2/定数4/2次元8/3次元16 の OR）, `ENUMVAR*`, `ENUMMACRO*`, `ISDEFINED`, `GETVAR`, `GETVARS`, `SETVAR`, `VARSETEX` |
| 文字列・ファイル | `REGEXPMATCH`（2/3/4 引数形式）, `ENUMFILES`, `EXISTFILE`（Emuera.exe 基準・`..` 拒否・`\` 区切り正規化・シンボリックリンク非追跡） |
| 画面・メモリ | `GETDISPLAYLINE`, `HTML_STRINGLEN`, `HTML_STRINGLINES`, `HTML_SUBSTRING`（RESULTS:0/1）, `GETMEMORYUSAGE`（Windows はワーキングセット）, `CLEARMEMORY`（GC が無いため常に 0） |

### 4.2 命令
- `QUIT_AND_RESTART` / `FORCE_QUIT_AND_RESTART`: `Process::restart_requested()` を立てて終了し、Tauri セッションがゲームを再起動する。`FORCE_QUIT`: `QUIT` と同じ。
- `FORCE_BEGIN`: `BEGIN` の実行可否チェックを省略。
- `TRYCALLF` / `TRYCALLFORMF`: 呼び出し先が無ければ何もしない。
- `VARI` / `VARS`: 読み込み時に関数ローカルの `#DIM(S) DYNAMIC` として登録（`VARI X, n` は公式サンプルに合わせ要素数 n+1）。実行時は何もしない。
- `UPDATECHECK`: 通信しない。`ForbidUpdateCheck` なら 4、それ以外は 3。`CALLSHARP`: 実行時に未対応エラー。

### 4.3 テキスト I/O 拡張
- `SAVETEXT` / `LOADTEXT`: ファイル番号の位置に文字列を渡すと Emuera.exe 基準の相対パス。`..`・絶対パス・`ValidExtension` 外の拡張子は失敗（0 / 空文字列）。
- `OUTPUTLOG [file][, hideInfo]`: サブフォルダ付きファイル名を許可（`..` は拒否）、第2引数非0でバージョン情報を省略。

### 4.4 未対応・近似
- `HTML_STRING*` は `StringMeasure` / `SpriteLookup` を介して `<b>` 等のスタイル・`<img>`・`<shape>`・ボタンを含むレイアウト幅を算出します（§8.4 で解消）。標準の `MonospaceStringMeasure` 自体は実フォントや太字の幅差を持たない半角・全角セル換算です。
- `VARI`/`VARS` を同じ関数内で再実行しても値はリセットされない（関数呼び出し時のみ初期化）。
- `ARRAYMSORTEX`: Phase 3 にて実装完了。

---

## 5. Phase 3 実施結果

Phase 3（拡張データ構造・`VarExt*.csv`・EM バイナリ拡張/`ZipSaveData`・Phase 2 繰越の `ARRAYMSORTEX`・CLI ERD 配線）を実装（コミット保留中）。

### 5.1 拡張データ構造と式関数
- **`VarExt*.csv` とグローバルリセット** (`crates/emuera-data`): `ConstantData` に `VarExtConfig` / `load_var_ext` を追加し、`XML_VAR_GLOBAL` / `MAP_VAR_GLOBAL` / `DT_VAR_GLOBAL` / `XML_VAR_SAVE` / `MAP_VAR_SAVE` / `DT_VAR_SAVE` をパース（最大文字数の自動拡張・既定値フォールバック・重複エントリの先勝ちルール対応）。`VariableData::reset_global_with_ext` で `RESETGLOBAL` 時の永続保持/クリアを制御。
- **XML 操作 (`XML_*` 18 種)** (`crates/emuera-data/src/em_ext/{xml.rs, xpath.rs}`, `crates/emuera-script/src/methods/em_xml.rs`): `XML_DOCUMENT`, `XML_RELEASE`, `XML_EXIST`, `XML_GET`, `XML_GET_BYID`, `XML_SET`, `XML_SET_BYID`, `XML_TOSTR`, `XML_ADDNODE`, `XML_ADDNODE_BYID`, `XML_ADDATTRIBUTE`, `XML_ADDATTRIBUTE_BYID`, `XML_REMOVENODE`, `XML_REMOVENODE_BYID`, `XML_REMOVEATTRIBUTE`, `XML_REMOVEATTRIBUTE_BYID`, `XML_REPLACE`, `XML_REPLACE_BYID`。`quick-xml` ベースの DOM と XPath サブセット（絶対/相対パス、`//`、`@attr`、`[pred]`、軸・属性・述語）および自動登録 ID (`MAP` 連携)・`_id` 属性インデックスを実装。
- **連想配列 (`MAP_*` 12 種)** (`crates/emuera-data/src/em_ext/map.rs`, `crates/emuera-script/src/methods/em_map.rs`): `MAP_CREATE`, `MAP_RELEASE`, `MAP_EXIST`, `MAP_GET`, `MAP_HAS`, `MAP_SET`, `MAP_REMOVE`, `MAP_CLEAR`, `MAP_SIZE`, `MAP_GETKEYS`, `MAP_FROMXML`, `MAP_TOXML`。`IndexMap` により挿入順・全順序・XML シリアライズ互換を実装。
- **DataTable (`DT_*` 21 種 + 命令 `DT_COLUMN_OPTIONS`)** (`crates/emuera-data/src/em_ext/datatable.rs`, `datatable/{filter.rs, xml_pair.rs}`, `crates/emuera-script/src/methods/em_dt.rs`, `crates/emuera-runtime/src/exec_ops.rs`): `DT_CREATE`, `DT_RELEASE`, `DT_EXIST`, `DT_CLEAR`, `DT_COLUMN_ADD`, `DT_COLUMN_REMOVE`, `DT_COLUMN_EXIST`, `DT_COLUMN_LENGTH`, `DT_COLUMN_NAMES`, `DT_ROW_ADD`, `DT_ROW_SET`, `DT_ROW_REMOVE`, `DT_ROW_LENGTH`, `DT_CELL_GET`, `DT_CELL_GETS`, `DT_CELL_SET`, `DT_CELL_ISNULL`, `DT_SELECT`, `DT_FROMXML`, `DT_TOXML`, `DT_NOCASE` および命令 `DT_COLUMN_OPTIONS`（`DEFAULT` / `UNIQUE` / `NOTNULL`）。フィルタ式・ソート・XSD/XML ペア入出力を実装。
- **`ARRAYMSORTEX`（Phase 2 繰越）** (`crates/emuera-script/src/methods/reflect.rs`): 基準配列と連動配列群（最大 32 本の変数名リスト、昇順/降順、範囲指定）の安定同時ソートを実装。

### 5.2 セーブ・CLI 配線
- **EM バイナリ拡張と `ZipSaveData`** (`crates/emuera-runtime/src/{save_load.rs, process.rs}`): `BD_HEADER_ZIP = 0x0A50_495A_4152_4589`（`flate2` GZip 圧縮および読込時自動判別・256 MiB 展開上限）、EM セクションタグ `0x20` (`XML`) / `0x21` (`MAP`) / `0x22` (`DataTable`) の読書き、`VarExt` (`*_VAR_SAVE` / `*_VAR_GLOBAL`) による保存フィルタリング、`SAVEGLOBAL` / `LOADGLOBAL`・セーブデータのトランザクション的復元（`EOC` 検証後に反映）を実装。
- **CLI ERD ロード配線** (`crates/emuera-cli/src/main.rs`): `HeaderFileLoader::load_erd_files` をゲーム起動パイプラインへ接続。

### 5.3 Wave 4 監査修正と検証結果
- **Wave 4 監査修正**:
  - **H1** (`xml.rs`): `XML_REMOVENODE` でのドキュメント/ルート要素削除抑止、および `XML_SET "/"` 等によるルート喪失の拒否（セーブ破損防止）。
  - **M1** (`xpath.rs`): `child::` 等の未実装 XPath 軸指定をサイレント無視せず明示エラー化（`xs:` 等の XML 名前空間接頭辞は維持）。
  - **M3** (`reflect.rs`): `ARRAYMSORTEX` の `indexArray`/`indexName` 判別で 1 次元整数配列 (`ValueType::Int`) のみをインデックス配列扱いとし、`COLS:0` 等の文字列式を配列名として評価、また配列名リストの `:` 付き添字指定を拒否。
  - **M4 + `\r`** (`datatable.rs`, `xml.rs`): `DT_CELL_SET` で XML 1.0 非許容文字を拒否（`-2` 返却）、および XML テキストエスケープでの `\r` -> `&#xD;` ラウンドトリップ対応。
  - **Low** (`save_load.rs`): EM バイナリ読込 (`read_em_section`) で未登録キーもペイロードを先に消費してから `VarExt` 判定により読み捨て。
- **自動テスト**: `cargo test --offline --workspace`、`cargo clippy --offline --workspace --all-targets -- -D warnings`、`node --test apps/tauri/frontend/frontend.test.mjs`、`cargo build --offline -p emuera-tauri`、および `protoNTR` 3ターン起動スモークテストを実施（詳細はセッション報告参照）。


---

## 6. Phase 4 実施結果

### 6.1 スクリプト・実行層（`emuera-console` / `emuera-script` / `emuera-runtime`）
- 入力: `BINPUT` / `BINPUTS` / `ONEBINPUT` / `ONEBINPUTS`（表示中ボタンとの照合）, `INPUTANY`, `FLOWINPUT` / `FLOWINPUTS`, `INPUT*` / `TINPUT*` の Mouse・CanSkip 拡張引数, `INPUTMOUSEKEY` のボタンクリック（`RESULT:5` + `RESULTS`）, `MOUSEB`, `GETTEXTBOX` / `SETTEXTBOX`, `SKIPLOG`。
- 表示: `PRINTN` / `PRINTVN` / `PRINTSN` / `PRINTFORMN` / `PRINTFORMSN`, `HTML_PRINT_ISLAND` / `HTML_PRINT_ISLAND_CLEAR`, HTML `<div>`（`StyledBoxModel`・`MixedNum`）, `TOOLTIP_SETFONT` / `SETFONTSIZE` / `CUSTOM` / `FORMAT` / `IMG`, `SETBGIMAGE` / `REMOVEBGIMAGE` / `CLEARBGIMAGE`。
- 新しい `FrontendEvent`: `SetTextBox` / `UpdateBgImages` / `UpdateHtmlIsland`。

### 6.2 Tauri アプリ層
- `HostInput` に `text_box`（GETTEXTBOX 用の入力欄内容）と `hovered_button`（MOUSEB 用のホバー中ボタン）を追加。`SessionSnapshot` に `bg_images` / `html_island`。
- `renderer.mjs`: 上記イベントの状態管理、`<div>` パーツ描画、`renderBgImages`（depth 降順・不透明度 0..1）、`renderHtmlIsland`。`app.mjs`: `#bg-images`（最背面）・`#html-island`（ログ上の固定表示）の描画、SETTEXTBOX の入力欄反映、入力欄内容・ホバー中ボタンの送信、カスタムツールチップのフォント。
- テスト: `apps/tauri/frontend/em_phase4.test.mjs`（9件）。

### 6.3 未対応・近似
- `<div>` の幅・位置はバックエンドが算出した px をそのまま使用（EM+EE 実機との 1px 単位の一致は未検証）。
- `TOOLTIP_IMG` / `TOOLTIP_FORMAT` は §8.4 にて `tooltip.mjs` の DOM ノード描画（`<img src>` / `<br>` / `TextFormatFlags` 左右中央揃え・単一行）で対応済み。

---

## 7. Phase 5 実施結果

### 7.1 グラフィックス（`crates/emuera-content/src/text_draw.rs` ほか）
- `GDRAWTEXT`（GSETBRUSH 色・GSETFONT のフォント/サイズ/スタイル、改行対応）, `GGETTEXTSIZE`（幅を RESULT、高さを RESULT:1）, `GDRAWLINE`（GSETPEN 色・太さ）, `GDASHSTYLE`（実線/ダッシュ/ドット/ダッシュ+ドット×2、端点 直角/丸/三角）, `GDRAWGWITHROTATE`（双線形補間、中心省略時は描画先の中心）。
- `GSETFONT` 第4引数（フォントスタイル）, `GGETFONT` / `GGETFONTSIZE` / `GGETFONTSTYLE` / `GGETPEN` / `GGETPENWIDTH` / `GGETBRUSH`, `SPRITEDISPOSEALL`（引数非0で resources CSV 由来も破棄）。
- フォント: ゲームの `font/`（ttf/otf/ttc）→ システムフォント（`%WINDIR%\Fonts`）の順にファミリー名・フルネームで解決（`ab_glyph` + `ttf-parser`）。
- `BITMAP_CACHE_ENABLE`: WinForms 描画の内部最適化のため受理のみ。

### 7.2 サウンド
- `PLAYSOUND file[, count]` / `STOPSOUND` / `PLAYBGM` / `STOPBGM` / `SETSOUNDVOLUME` / `SETBGMVOLUME`（0〜100 にクランプ）→ `FrontendEvent::Sound(SoundCommand)`。`EXISTSOUND` は `sound/` 配下の存在確認。
- Tauri: `emuera://.../sound/<name>` で `sound/` のファイルを配信（サブフォルダ・`..` は拒否）、CSP に `media-src` を追加。`frontend/sound.mjs`: SE 10 チャンネル（満杯時は最古を停止）・再生回数・ループ BGM・音量、MIDI はログのみでスキップ。

### 7.3 未対応・近似
- `GDRAWTEXT` の縁取り（`GSETPEN` による輪郭）は §8.4 にて円盤膨張（半径 `ceil(幅/2)` px、上限 16）による近似実装を追加済み（GDI+ のパス描画とは AA が異なります）。斜体は簡易シアー。
- ゲーム再起動時の BGM / SE 停止は §8.4 にて対応済み（`reboot_batch` 先頭とフロントエンド再起動操作での停止）。

---

## 8. Phase 6 実施結果（統合監査・実機互換検証）

### 8.1 EM+EE 同梱サンプル（`E:\AI_temp\Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan`、読み取り専用）
- `emuera-cli check`: ERH 1・ERB 3（50 関数・1064 行）・ERD を読み込み、診断は `サンプルコード.ERB:139` の「ループ外でBREAK」1件のみ。本家 1824 の `ErbLoader.cs` も同じ行を重大度2（エラー行）とするため、サンプル側の誤り。
- `emuera-cli run`（各メニュー 100〜105 × 3 通りの入力列）と GUI 起動で、エンジン起因のエラーなし（範囲外の入力値による配列エラーは本家と同じ挙動）。参照フォルダへの書き込みなし。

### 8.2 検証で見つけて修正した互換性の不具合
| 不具合 | 本家の挙動（C# ソースで確認） | 修正 |
|---|---|---|
| 読み込みエラーが1件でもあると起動しない | `Process.Initialize` は `noError` を無視して TITLE を開始し、エラー行は実行時のみ失敗 | ERB 読み込み失敗・ERH 失敗のときだけ起動を中止 |
| `COLOR_FROMNAME` が未知の色名でエラー | -1 を返す（例外行はコメントアウト） | -1 を返す |
| `STRFIND` / `STRFINDU` の負の開始位置でエラー | 範囲外の開始位置は -1 | -1 を返す |
| `MOVETEXTBOX` / `RESUMETEXTBOX` 未実装 | 次の INPUT/INPUTS で入力欄を左下基準の位置・幅へ移動 | 式中関数・`FrontendEvent::MoveTextBox`・フロントエンドの入力欄移動を追加 |

### 8.3 回帰
- `era紅魔館protoNTR`: CLI で 2 通りの入力列、GUI 起動でエラーなし。
- 全テスト: Rust 390 件・フロントエンド 81 件（`frontend.test.mjs` / `em_phase4.test.mjs` / `em_phase5.test.mjs`）通過、`clippy -D warnings` 警告なし。

### 8.4 残課題
- リファレンス索引との突き合わせで未実装の命令・関数は残っていない（グループ名ページ・文書内の綴り誤りを除く）。
- 解消済み（Wave 2 Track C）:
  - 再起動時の BGM/SE 停止: `reboot_batch` が `StopSound`/`StopBgm` を先頭に発行し、フロントエンドの再起動操作・設定保存+再起動でも `stopAll()` を呼ぶ（`gotoTitle` や通常再生には影響しない）。
  - `TOOLTIP_IMG` / `TOOLTIP_FORMAT`: `tooltip.mjs` が DOM ノード（`textContent` / `createTextNode` / `img.src`）のみで描画し（`innerHTML` 不使用）、`<img src>` / `<br>` と `TextFormatFlags` の左右中央揃え・単一行を反映。
  - `GDRAWTEXT` の縁取り: `GSETPEN` 設定時のみ `draw_text_outlined` がペン色・ペン幅（半径 `ceil(幅/2)` px、上限16）で縁取りしてから通常塗りを重ねる。未設定時は従来描画と同一。
  - `HTML_STRINGLEN` / `HTML_STRINGLINES` / `HTML_SUBSTRING`: `<b>` 等のスタイル差、`<img>`（スプライト実寸・`width`/`height` 指定）、`<shape>`、button/nonbutton を含む幅を `StringMeasure`/`SpriteLookup` から算出することをテストで固定。
- 近似実装として残る項目: `<div>` の 1px 単位一致、`GDRAWTEXT` 縁取りはフォントのグリフ被覆を円盤膨張した近似（GDI+ のパス描画とは AA が異なる）。
- スコープ外（§1.2）: Rikaichan、クリップボード監視、多言語 UI、Undo、`UPDATECHECK` の通信、`CALLSHARP` の実行。
