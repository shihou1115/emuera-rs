# v0.2.1 の互換性目標 — eraFL

eraFL 0.4900（GameBase のコード 9224518）を実ゲーム試験に追加する。ゲーム側の CSV・ERB・設定を変更せずに新規開始から通常メニューに入り、日送り、セーブ、再起動後のロードまで進めることを目標とする。v0.2.0 では新規開始に失敗する。修正後は Windows の GUI と CLI で第 3 期まで進行を確認した。

## 本体への実装と確認結果

`UseScopedVariableInstruction` が有効な場合、`VARI` と `VARS` は同名の組み込み変数（禁止設定を含む）や広域変数を関数内で隠せる。型名 `INT` と `STR` もこの宣言では許可する。通常の `#DIM` / `#DIMS`、未宣言の禁止変数、他の予約語・命令名・マクロに対する制限は維持した。CLI の `check` もゲームの `setting.json` から同じ設定を読む。

- Windows x64 のリリースビルドで「最初から」→「ひとりで」→「決定」→「休憩」と進み、第 2 期にスロット 5 へ保存。別プロセスで「続きから」→ 5 を選び、第 2 期を復元後、休憩で第 3 期に進んだ。GUI では主人公編集から仲間選択へ戻る経路も通した。
- ゲームの CSV・ERB・設定は原本と一致。`check` はエラー 3 件、警告 8 件。後述の 3 件が残るため、操作成功と診断ゼロは区別する。診断を除外しない `gui_steps.py` の総合判定は失敗になる。Linux、仲間ありでの長期進行、戦闘やプラグイン依存機能は未確認。
- 紅魔館、eraTW、eratohoK、eraMegaten、eraGVT、Blue Resort、EM+EE サンプル、喫茶ひだまりの試験用コピーで、タイトル入力待ちまでの `run` と `check` の JSON が v0.2.0 と一致した。紅魔館と喫茶ひだまりでは 2 日目までの出力も一致。8 対象とも設定は無効または未指定で、有効なゲームでは同名変数への代入先が変わり得る。
- 自動テストでは呼び出し先のローカル変数が呼び出し元や広域変数を書き換えないこと、設定の有効・無効、禁止変数、通常の宣言、予約語と不正な変数名を確認した。

### CLI で保存と再開を再現する

`$cli` は修正後の実行ファイル、`$game` はゲームのコピー、`$saves` は空の保存先。2 回目も同じ保存先を指定する。各回の JSON の `outcome` が `WaitInput`、ホームメニューの表示が順に第 2 期、第 3 期であることを確認する。

```powershell
& $cli run $game --input 0 --input 2 --input 5 --input 81 --input 92 --input 5 --auto-wait --seed 1 --max-steps 5000000 --save-dir $saves --json
& $cli run $game --input 1 --input 5 --input 81 --auto-wait --seed 1 --max-steps 5000000 --save-dir $saves --json
```

## v0.2.0 での再現（2026-12-12、Windows x64）

公開 ZIP の SHA-256 と展開した GUI・CLI を照合した。ゲームは別フォルダーにコピーし、セーブ先と GUI プロファイルも分離した。ゲーム本体・外部 DLL・セーブはリポジトリに含めない。

配布版の CLI で次を実行する。`$game` は試験用コピーのルート、`$saves` は専用の保存先とする。

```powershell
& $cli run $game --input 0 --seed 1 --max-steps 1000000 --save-dir $saves --json
& $cli check $game --json
```

タイトルは 49 ステップで入力待ちになる。0「最初から」を選ぶと 79,362 ステップで `outcome=Error` となり、`SYSTEM\UPDATE.ERB:687` の `VARI I` で「呼び出された変数"I"は設定により使用が禁止されています」となる。配布 GUI でも入力後にエラーとなり、仲間選択に進まない。タイトルの 1、3、4 はそれぞれロード、カスタムキャラ、ヘルプの入力待ちに到達した。

### 切り分け

`setting.json` は `UseScopedVariableInstruction=true`、`CSV/VariableSize.csv` は A〜Z をすべて -1 にしている。次の変更は原因を調べるためコピーにだけ行い、試験後に元に戻した。

| 組み込み変数の設定 | 新規開始の結果 |
|---|---|
| 配布時のまま | 687 行目の I で停止 |
| I だけサイズ 100 | 688 行目の J で停止 |
| I と J をサイズ 100 | 339,122 ステップで仲間選択に到達。GUI で 0 → 2 → 6 を入力し、主人公編集から仲間選択に戻った |

最後の条件で CLI に 0 → 2 → 5 と `--auto-wait` を指定すると、353,653 ステップで領内活動・セーブ・ロードのあるメニューに到達した。診断は残っており、組み込み変数を有効にすると関数間で値が共有され得る。この変更をゲーム側の修正としては採用しない。

## 同梱版の静的解析と検証用ビルド

`EmueraFL_v1.45-preview.exe`（SHA-256 `73AD1AB9D73FF2E9481B6BEEC757D0B5B107CEBA3FD210232F2B4028435928ED`）内の Emuera アセンブリを実行せずに読み、変数宣言と名前解決の処理を調べた。

- 同梱版の `LogicalLineParser.ParseLine` は VARI/VARS を動的な関数内変数として `FunctionLabelLine.AddPrivateVariable` に直接渡す。同一関数内で登録済みの名前は再登録しない。通常の宣言に使う名前衝突検査をここでは通さない。
- `IdentifierDictionary.GetVariableToken` は現在の関数内の変数を先に調べ、その後に組み込み変数の禁止判定を行う。I と J の禁止解除は不要。

コミット `6d17d06` の作業用コピーで、VARI/VARS の登録経路を通常の #DIM から分け、CLI の静的解析にも setting.json の設定を反映した。以下は本体へ組み込む前の検証用 CLI での結果。ゲームは元の CSV・ERB・設定を使った。

- `run --input 0 --input 2 --input 5 --auto-wait --seed 1 --max-steps 2000000` で 353,653 ステップ後に通常メニューで入力待ちになった。GUI、日送り、保存・再開はこのビルドでは未検証。
- 呼び出し元で `VARI I = 7`、呼び出し先で `VARI I = 9` として先に呼び出し先を表示すると 9、復帰後は 7。未宣言の I への代入と通常の `#DIM I` は従来どおりエラーになった。
- `check` のエラーは 5,855 件から 3 件になり、警告は 8 件のまま。TEXT の最小例は実行・静的解析とも診断なし。残る 3 件が実際の進行に影響するかは未確認。

| 残ったエラーの位置 | 内容 |
|---|---|
| `SKILLS/FUNCTIONS_SKILL.ERB:22` | `VARSIZE("SKILL_GENRE")` の参照先を解決できない |
| `SYSTEM/SHOW_INFO/SHOW_INFO_ACTION.ERB:54,174` | `FOR CHARA_IDX, , ...` の第 2 引数が省略されている |

## 初期調査時の切り分けと再現方法

1. **関数ローカル変数の登録**。上記設定で `@SYSTEM_TITLE` に `VARI I`、`I = 7`、`PRINTFORML {I}`、`INPUT` を順に置くだけで停止する。J も同様で、名前を `LOOP_INDEX` にすると 7 を表示する。[ERB の読み込み](../crates/emuera-script/src/erb_loader/pass1.rs)では VARI/VARS を動的なローカル宣言に変換するが、[識別子辞書](../crates/emuera-script/src/ident.rs)の `check_user_private_var_name` が組み込み名との重複を拒否する。`resolve_variable` は登録済みのローカル変数を先に探す。無効化した組み込み名と同名の宣言を扱えるようにし、未宣言の I は引き続き禁止する。呼び出し先で同名変数を使っても呼び出し元の値が変わらないことを検証する。通常の #DIM や有効な組み込み名の扱いは別途確認する。
2. **CLI の設定読み込み**。`check` はエラー 5,855 件・警告 8 件で、うち 2,459 件は TEXT の関数内未定義。[CLI の load_game](../crates/emuera-cli/src/main.rs) と [実行時の初期化](../crates/emuera-runtime/src/process/mod.rs) で scoped 変数の設定反映が異なる。別関数に `#DIMS TEXT` を置き、タイトルで `VARS TEXT` に hello を代入して `CALL SHOW(TEXT)` で表示する最小例では、`run` は診断なしで hello を表示し、`check` は呼び出し行で未定義と報告した。設定を揃えてから残る診断を再集計する。
3. **実ゲームで再確認**。未変更のコピーで [GUI シナリオ](../scripts/soak-scenarios/erafl-newgame.json) を実行する。0 → 2 → 6 の各入力の前に画面と入力種別を確認し、診断は除外しない。別途 0 → 2 → 5 で進行し、日送り・保存・再開と固有機能を検証する。付属プラグインの必要範囲は未確認。

```powershell
# tauri-driver 起動後、未使用の出力先を指定する
python -B scripts/gui_steps.py --app $gui --game $game --scenario scripts/soak-scenarios/erafl-newgame.json --out target/erafl-newgame-01
```
