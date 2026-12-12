# v0.2.1 バリアント互換性試験

`E:\AI_temp\era_test` の11作品を修正対象8作品と回帰確認専用3作品に分ける。表は Windows x64 のリリースビルドで、CLI が新規開始後に指定の表示を出して入力を待った地点を示す。静的診断は同じビルドの `check` の件数。

## 修正対象の8作品

下表は原版の結果。3作品の静的エラー計9件は、[ERB 修正コピー](#erb-修正コピー)では0件になった。エンジン側の診断は変更していない。

| 作品 | 確認した地点 | エラー | 警告 |
|---|---|---:|---:|
| era悪魔でメイド 2026_07_26 | スロット5を復元して就寝、次の行動選択 | 0 | 0 |
| erablue_resort | 初期登録中の口上選択 | 2 | 0 |
| eraFGO K plus 0.01.03 | 英霊大戦の勢力・主人公設定後、初期ボーナスの確認まで | 0 | 3 |
| [eraFL 0.4900](ERAFL_V0_2_1.md) | 第2期に保存し、別プロセスでロード後に第3期 | 3 | 8 |
| eraOCGⅡ | 初期デッキ選択後に保存し、別プロセスで起床 | 0 | 1 |
| eraThe World 4.920 | 博麗神社の自宅選択 | 0 | 4 |
| era_inSchool 統合調整版 1.2.0 | 学校選択、チュートリアル、保存、復元後に休憩して夜へ | 0 | 0 |
| ShinEraTenseiP 0.6.1 | RPG・進行メニュー | 4 | 8 |

## 既存セーブと再開の追加試験

Windows CLI で実施。7作品は原版、eraFGO K plus は下記の修正コピーで、別プロセスから保存データを読み込み、操作を継続できた。作品付属の実行ファイルは起動していない。既存セーブの作成元は未特定。

| 作品 | 既存スロット → 新規スロット | 別プロセスの確認地点 |
|---|---|---|
| erablue_resort | 99 → 5 | ログイン処理を終えてメニューを再表示 |
| eraFL | 1000 → 5 | 仲間ありで休憩して第2期に保存、復元して第3期へ |
| eraThe World | 19 → 4 | 63日目を復元し、起床して移動メニューへ |
| ShinEraTenseiP | 0 → 5 | ターン終了で2ターン目へ |

残る4作品の試験には新規プレイから作成したスロット5を使用。eraFL では XPath の `contains(concat(',',@eventId,','), ...)` が解析できず、era_inSchool では `STRFORM` 内で関数ローカル変数 `index` を参照できなかった。どちらも本体を修正し、停止していた入力列で再確認した。

### GUI 再開と連続進行（2026-12-13）

Windows x64 の Tauri リリースビルドで、上記の再保存データを作業先に複製して使用した。eraThe World はスロット4、それ以外は5から再開。Blue Resort・eraFL・ShinEraTenseiP は通常検査のエラーを修正した ERB コピー、eraFGO K plus は下記の2箇所を直したコピー、他4作品は原版のコピーを使用した。

| 作品 | GUI で確認した操作と到達点 |
|---|---|
| era悪魔でメイド | 就寝後に「暇を潰す」を選べる画面へ |
| erablue_resort | ログイン後の「ゲームヘルプ」を含むメニュー |
| eraFGO K plus | 81を入力し「次期へ」を含む戦略画面を再表示 |
| eraFL | 3分間で通算2期目から70期目へ。別途30分間で2期目から686期目まで欠番なく進行（684回） |
| eraOCGⅡ | 起床後に「決闘者辞典」を含むメニュー |
| eraThe World | 起床して掃除後に「前回コマンド:掃除」を確認 |
| era_inSchool | 休憩して4月7日（水）夜へ |
| ShinEraTenseiP | コロシアムのランダムマッチで自動戦闘、敗北後に再ロードして行動メニューへ |

CLI では eraFL 原版のスロット5から `1 5`、`81` を300回、`92 6` で通算302期目に保存した（上限11億ステップ）。別プロセスで同じ保存先から `1 6 81` で303期目を確認。下記の `--existing-saves` には eraThe World の掃除と ShinEraTenseiP の戦闘選択画面までを追加した。戦闘結果や長時間の進行は自動判定に含めない。

eraFL の GUI 試験は通常検査でエラーのないコピーと「名もなき領地」のスロット5を使う。原版では既知の静的エラーを検出して監視が停止する。下記の CLI 試験で作成した eraFL の `resume` ディレクトリを指定する（`sav` の親）。tauri-driver 起動後の実行例。シナリオファイルと保存先コピーの動作は短縮試験でも2期目から9期目まで確認した。

```powershell
python -B scripts/gui_soak.py --app target/release/emuera-tauri.exe --game 'E:\AI_temp\era_fixed_021\erafl-release' --saves-from target/tmp/variants-run-01/3/resume --scenario scripts/soak-scenarios/erafl-resume.json --out target/tmp/erafl-gui-01 --minutes 3 --pace 0.5 --stall 35
```

#### eraFL の30分連続試験

上記の実行例で `--minutes 30` と新しい出力先を指定した。実プレイ時間は1,800.328秒。開始・ロード2回、休憩684回、待機解除1,955回の計2,641入力すべてに応答を確認した。観測した最長応答は2.375秒。タイムアウトや異常終了はなかった。

本体と子プロセスを約10秒間隔で179回測定した。合計の最大値は常駐メモリ（RSS）が957.3 MiB、プライベートメモリが694.6 MiB。休憩244回から248回の間に本体のRSSが約163 MiB増えたが、その前後で本体のプライベートメモリは約363 MiBだった。後半15分の合計RSSの中央値は5分ずつ順に952.3、950.8、944.0 MiB。今回の経路では増加が続く傾向は見られなかった。RSSは共有ページを含み、増加の原因は未特定。

### EE v55 との比較と本体修正後の結果

Blue Resort 同梱の `Emuera.NET 1824+v24+EMv18+EEv55.exe` （製品版識別子 `1.824+v24+EMv18+EEv55.cde11d69048f87d4a70d1452da79ae6e56462386`）の .NET メタデータと中間言語を静的に比較した。同梱 EXE は起動していない。

- `ConfigData.setDefault` は「ウィンドウ高さ」を `WindowY`（12）として登録する。`GetConfigValueInERB` は幅と違い高さを整数の個別分岐に含めず、定義済みの ConfigCode を扱う共通分岐で数値に変換する。旧版 1824+v24 にはない処理。Emuera-rs では [GETCONFIG の取得対象](../crates/emuera-core/src/config.rs)に WindowY だけを追加した。Blue Resort の設定を使った CLI 最小例で幅1600、高さ900を取得。EE v55 の CLIENTHEIGHT は描画領域の高さを返すため、リサイズ後も設定値と同じとは限らない。
- EE v55 の `HtmlGetPrintedStrMethod` は引数なしなら行番号0を使う。[Rust 版](../crates/emuera-script/src/methods/runtime_bridge.rs)でも引数を省略可能にした。最小例と実行テストで省略時と0指定が同じ最新行を返すことを確認。負数、文字列、引数2個はエラーを維持。
- `check --reduce-all` の原版のエラー数は Blue Resort で3→2件、ShinEraTenseiP で8→7件。通常検査の9件を直した既存コピーではそれぞれ1→0件、4→3件。残る3件は下記の % 2箇所とカンマ1箇所。今回の2件は両作品の該当関数呼び出しを変更せずに再検査した。
- 両作品と回帰確認専用の3作品で新規開始後の確認地点に到達した。直接のゲーム内演出とリサイズ時の GUI 表示は未確認。

### 修正前の通常の check と追加検査の差

`emuera-cli check <game_dir> --reduce-all --json` を修正対象8作品の原版に実行した。通常の9件に以下の7件が加わる。警告16件の対応見送りとは別に管理する。

- **eraFGO K plus 2件**。原版では初期ボーナスを辞退して確定すると `SCENARIO_EVENT/_FUNCTION_SCENARIO_EVENT.ERB` の48行で停止する。48・49行で文字列配列に数値の -1 を渡している。試験コピーで2箇所を文字列の "-1" にすると追加検査はエラー0件。入力列は `0 1 0 1000 97 0 30000 0 0 100 10002 9999 12 0 92 5`、別プロセスで `1 5 81`。戦略画面の「次期へ」を確認した。両プロセスに `--auto-wait --seed 1 --max-steps 120000000` を指定し、初回に作成した保存先を再開時にも使用した。原版の自動試験は確定前まで。
- **erablue_resort 1件**。`ANIMATION.ERB` 554行で GETCONFIG が「ウィンドウ高さ」の取得を拒否。自動改行なしの描画経路は未確認。
- **ShinEraTenseiP 4件**。`EVENT_K807_タマモ_1_ALL.ERB` 15054・16653行の対応しない %、`PRINT_RAINBOW.ERB` 98行の HTML_GETPRINTEDSTR 引数省略、`403_触手研究.ERB` 113行のカンマ。実行時の該当経路は未確認。

### 修正前の追加検査5件の切り分け

`5b35835` の CLI と通常検査の9件を修正済みのコピーで再現した。さらに CSV、ERB、設定を別の作業先へ複製し、変更前に `check --reduce-all` の診断内容が一致することを確認した。以下の置換はこの検証用データに限り、配布用エンジンと修正コピー生成ツールには適用していない。

| 判定 | 該当箇所 | 根拠と検証結果 |
|---|---|---|
| 本体の互換性問題 | ShinEraTenseiP の PRINT_RAINBOW.ERB 98行 | 本家 1824+v24 の `Creator.Method.cs` の `HtmlGetPrintedStrMethod` は引数なしを許容し、行番号を0とする。[Rust 版](../crates/emuera-script/src/methods/runtime_bridge.rs)は整数1個を必須とし、評価時も先頭引数を直接参照する。検査と評価の両方を変更する必要がある。直前に2行を出力した最小例では、引数なしで停止、0で最新行、1でその前の行を取得した。試験コピーでは明示的に0を指定した。 |
| バリアント側の書式ミス2件 | ShinEraTenseiP の EVENT_K807_タマモ_1_ALL.ERB 15054・16653行 | 同じ PRINTFORML 文に閉じる側のない % が各1個ある。単独の % を除いて両方解消。 |
| バリアント側の構文ミス | ShinEraTenseiP の 403_触手研究.ERB 113行 | 複合代入の直前に余分なカンマがある。隣の分岐と同様に `-=` の前を空白に変更。最小例では残量500、レベル1で費用240を引き、260になった。 |
| 派生版の仕様を要確認 | erablue_resort の ANIMATION.ERB 554行 | 本家 1824+v24 の `ConfigData.cs` と [Rust 版](../crates/emuera-core/src/config.rs) はともに GETCONFIG の取得対象に幅を含め、高さを含めていない。同梱 EE v55 での可否は未確認。別の画像表示処理と同じ `CLIENTHEIGHT()` で診断が消え、CLI 最小例は480を返した。実際の描画領域と設定値は異なる場合がある。 |

Blue Resort の該当分岐は自動改行を無効にした場合だけ通る。確認した直接呼び出し2箇所は第2引数を省略し、既定の有効を使う。検証用データの詳細検査は Blue Resort がエラー1→0件、ShinEraTenseiP が4→0件。警告はそれぞれ0件と13件で変化なし。該当イベントの実プレイと GUI での表示位置は未確認。

## ERB 修正コピー

次のコマンドは通常検査でエラーのある3作品と eraFGO K plus の計4作品について、ゲームデータと設定を新しい作業先に複製する。出力先には存在しないフォルダーを指定する。対象の ERB が調査時と同じ SHA-256 の場合だけ修正する。別版では途中までコピーが残る場合がある。原版のセーブ、実行ファイル、プラグイン、音声はコピーしない。

```powershell
python -B scripts/variant_fixes.py 'E:\AI_temp\era_test' 'target\tmp\fixed-021'
# eraFGO K plus のみの場合
python -B scripts/variant_fixes.py 'E:\AI_temp\era_test' 'target\tmp\fgo-021' --only erafgokplus-0.01.03
```

| 作品 | 原版の場所 | 修正内容 |
|---|---|---|
| erablue_resort | INFO.ERB 1752、呼び出し2箇所 | 参照引数で配列全体を渡し、同じ配列の要素1を別途渡す指定を削除。 |
| erablue_resort | おさわりモード.ERB 1073 | ループ外の CONTINUE を条件分岐に変更。滞在期間が負なら抽出された SOURCE_CHECK 部分だけを飛ばし、ターン終了処理は維持。 |
| eraFL | FUNCTIONS_SKILL.ERB 22 | 未定義の SKILL_GENRE の代わりに、参照配列 SKILL_GENRE_ENG の長さを表す SKILL_GENRE_NUM を使用。 |
| eraFL | SHOW_INFO_ACTION.ERB 54、174 | リストの集計と表示の両方で FOR の開始値を0に指定。 |
| ShinEraTenseiP | SKILL2311_変身悪魔変更.ERB 124 | レンタル中はほかの除外条件と同じく RETURN 0。 |
| ShinEraTenseiP | REQUEST_36_白き刃の後継者_ENEMY_AI.ERB 466、469 | NEXT の後の BREAK を2箇所削除。行動決定後の共通チェックへ進む。 |
| ShinEraTenseiP | LINKAGE.ERB 288 | スキル名が空なら既存の INPUT_LOOP に戻る。 |

修正コピーの `check` は表の作品順にエラー0、0、0件、警告0、8、8件。3作品で原版と同じ到達地点を確認し、eraFL では別プロセスでの再開も確認した。参照引数は最小例で呼び出し元の2要素への書き戻しを確認した。条件分岐の意図は周囲のコードから推定しており、該当するゲーム内イベントや戦闘をすべて通したわけではない。

### 修正コピーに残る警告16件

`ef1d3c6` 時点の Windows CLI で、eraFL と ShinEraTenseiP の修正コピーに各8件を再確認した。以下はこの2作品のみの集計。原版、修正コピー、エンジンのいずれにも警告対策は適用していない。

#### セット衣装の参照先が欠ける1件（eraFL）

`EQUIP/INNER_BOTTOM/CLOTH_INNER_BOTTOM_33_踊り子のビキニボトム.ERB` の18行目だけが ID 26 の関数名を使う。ID 26 のファイルにある同名関数が先に登録され、後の定義は無視される。ID 33 の名前・説明・タグはすべて 33。上側 ID 14 の衣装名も ID 33 と対応する。

`HOUSING/CHARA_ACT/HOUSING_CHARA_EVENT.ERB` の276–277行で抽出する水着のタグに ID 33 が該当する。344行のセット適用から `EQUIP/_FUNCTION_CLOTH.ERB` の `GET_CLOTH_ENSEMBLE` に入り、部位と ID から関数名を組み立てる。該当関数がない場合、`TRYCALLFORMF` は停止せず、空のセット情報を返す。

実際の取得関数、部位定数、両衣装の関数を抜き出した最小例で確認した。ID 33 のファイルだけで関数名の末尾を `_26` から `_33` に直すのが修正候補。ゲーム内での抽選と着用表示は未確認。

| 最小例 | ID 26 の取得値 | ID 33 の取得値 | 警告 |
|---|---|---|---:|
| 変更前 | `[6:23]` | 空文字列 | 1 |
| 関数名を修正 | `[6:23]` | `[6:14]` | 0 |

#### 同じ実装の重複4件（eraFL）

空行、コメントだけの行、行頭・行末の空白を除くと、各関数の引数・宣言・処理は先に登録された定義と一致した。現時点で動作差は確認されず、削除の優先度は低い。

| 関数 | 採用された定義 | 無視された定義 |
|---|---|---|
| S_EQUIP_IC | _EQUIP.ERB 236行 | 同311行 |
| S_EQUIP_IC_M | _EQUIP.ERB 243行 | 同318行 |
| CHECK_DISTANCE_FROM_CHARA | KOJO_FUNCTION_K14.ERB 79行 | KOJO_FUNCTION_K17.ERB 37行、KOJO_FUNCTION_K38.ERB 189行 |

#### 関数と広域変数が同名の11件

[識別子検査](../crates/emuera-script/src/ident.rs)は同名を警告する。上記の[関数同士の重複](../crates/emuera-script/src/program.rs)とは異なり、関数が無視されるという診断ではない。11組それぞれの実際の変数宣言と関数ヘッダーを使い、関数本体を固定値を返す処理に置き換えた最小例で、変数の読み出しと関数呼び出しを区別できた。実際の関数内部の全分岐や動的呼び出しまでは未確認。特に SAVEDATA 変数は既存セーブとの対応に影響し得るため、警告解消だけを目的とした改名は見送る。

| 作品 | 変数の種類 | 同名の関数 |
|---|---|---|
| eraFL | 通常 | COLUMN_LEFT_CATEGORY_NAME、COM_OPTION |
| eraFL | 定数 | ORGASM_SURPRESS_STANCE_STR |
| ShinEraTenseiP | 定数 | SKILLNUM |
| ShinEraTenseiP | SAVEDATA | COUNT_ACTIVE_LEADER_SKILL、HAVE_SKILL_EMULATOR、HAVE_INSTALLSOFT、LINELENS、パラメータ強化、属性耐性強化、バステ耐性強化 |

## 回帰確認専用の3作品

開発終了のため、既存の静的エラー52件は修正対象外。他作品の修正時に同じ地点まで進めるか確認し、エラー数または警告数が下表の基準（`e90b10e`）を超えた場合は試験を失敗とする。件数が同じまま診断内容が変わる場合は検出できない。

| 作品 | 確認した地点 | エラー | 警告 |
|---|---|---:|---:|
| eraGVT 社会派ニュース版 | プロローグ後のスケジュール設定メニュー | 43 | 1 |
| eraMegaten 0.309 | 初期設定後の主人公の体型選択 | 9 | 9 |
| eratohoK 1.29.3 | 幻想郷大戦の勢力選択マップ | 0 | 2 |

## 再現方法

リポジトリ直下から実行する。第2引数は新規の作業先を指定する。試験後もコピーとセーブはここに残る。

```powershell
cargo build --release --locked -p emuera-cli
python -B scripts/variant_smoke.py 'E:\AI_temp\era_test' 'target\tmp\variants-run-01' --existing-saves
```

- CSV と ERB が同居するフォルダーを探す。二重フォルダーと Data 配下も対象。リンクやジャンクションは拒否する。同梱の実行ファイルと外部プラグインは使用しない。信頼できる作品を対象とする。
- `--existing-saves` は上表の4作品で指定スロットと共有データを作業先にコピーして使う。必要なセーブがない場合は失敗する。省略すると新規開始からの試験のみ実行する。
- GameBase のタイトルに対応する入力列を使う。新しい作品を追加した場合は `scripts/variant_smoke.py` の `PROBES` に入力列と到達画面固有の文字列を追加する。未知のタイトル、対象の欠落、実行エラー、到達画面の不一致で試験は失敗する。
- 修正対象の静的診断は別集計。未通過の経路で停止する可能性がある。GUI 操作、長時間進行、戦闘全般はこの試験の対象外。

## 今回の互換性修正

- eraFL のスコープ付き変数宣言と CLI の設定読み込みは[個別記録](ERAFL_V0_2_1.md)を参照。
- eraFGO K plus の CHARADATA ではキャラクター番号も数えて最初のデータ軸に `@2.ERD` を使う。文字列添え字と CVARSET では `@1` の表がない場合に限り `@2` を参照する。明示的に次元を指定する GETNUM と ERDNAME は従来どおり。
- 同作の地図は `HTML_PRINT HTML, 1` で行に位置指定付きボタンを追加する。この追記形式では独立した `<nobr>` を要求しない。通常の行の検査は維持する。
- eraMegaten の `GETBIT (式), (式)` を2引数の命令として解析する。括弧内のカンマは引数の外側の区切りと区別する。eraMegaten の GETBIT 3件と eraGVT の CSVBASE 1件の静的エラーが解消した。
