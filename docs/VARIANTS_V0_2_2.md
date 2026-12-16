# 実バリアント深掘り検証と互換サーベイ整理レポート（v0.2.2 Task 2.3）

[ROADMAP_V0_2_2.md](ROADMAP_V0_2_2.md) Phase 2 Task 2.3（バリアント深掘り試験および `compat-survey` 残件の選別修正）の検証記録と実装差分のまとめです。既存の 11 バリアント基準は [VARIANTS_V0_2_1.md](VARIANTS_V0_2_1.md) を引き継いでいます。

---

## 1. 実ゲーム・描画・互換修正の概要

### 1.1 `eraFL` `[画像サイズ:]` の `TEXTRENDERER` タブ幅互換
- **現象**: `eraFL` の探索／クエスト画面の `[画像サイズ: ☐ S ☑ M ☐ L ☐ V ☐ NONE ]` 行に `行連結の改行コードの置換文字列:" \t"` 由来の `\t` が多数含まれ、`emuera-rs` 側で `\t` を一律 8 セル展開したため異常に間延びしていた。
- **原因**: Windows 本家 GDI+ `TextRenderer`（`ExpandTabs` なし）は `\t` の描画・計測幅が 0px となるのに対し、`GRAPHICS` 系のみ 8 セル幅を展開する。`eraFL` は `描画インターフェース:TEXTRENDERER` を使用している。
- **対応**:
  - [style.rs](../crates/emuera-console/src/style.rs), [measure.rs](../crates/emuera-console/src/measure.rs), [console.rs](../crates/emuera-console/src/console.rs): `ConsoleConfig::text_drawing_mode` と `MonospaceStringMeasure::with_drawing_mode` を追加し、`TextDrawingMode::TextRenderer` 時のみ `\t` を 0 セル幅として折り返し計算を行うよう変更。
  - [session.rs](../apps/tauri/src-tauri/src/session.rs), [app.mjs](../apps/tauri/frontend/app.mjs), [renderer.mjs](../apps/tauri/frontend/renderer.mjs), [frontend.test.mjs](../apps/tauri/frontend/frontend.test.mjs): `SessionSnapshot::text_drawing_mode` をフロントエンドへ連携し、`TEXTRENDERER` 時は `displayText` で `\t` を非表示化、`GRAPHICS` 等では `\t` を保持する回帰テストを追加。

### 1.2 `eraFL` `CLOSE_COMBAT` の `DT_ROW_ADD` 大文字 `"ID"` 列指定互換
- **現象**: `eraFL` クエスト戦闘（`ゴブリンの洞窟` `EV0` -> `CLOSE_COMBAT`）突入時に `TRAIN\CLOSE_COMBAT\CLOSE_COMBAT_FUNCTION.ERB:808` の `DT_ROW_ADD "CC_SP_TOKEN_NUM", "ID", ACTOR_DID` で `the id column is read-only` 実行時エラーが発生し戦闘が停止した。
- **原因**: 本家 Emuera.NET EM+EE では `DT_CREATE` が生成する `"id"` 列の `ReadOnly` は `false` であり、`DataTableRowSetMethod.CheckName`（`DT_ROW_ADD` / `DT_ROW_SET` 共有）が**大文字小文字区別**で `"id"` のみ拒否するため、`"ID"` 指定が列 0 へ通って `Unique` / `AllowDBNull` 検証後に指定値が返る（`DT_CELL_SET` のみ `ToLower() == "id"` で `0` を返す）。`eraFL` は `CC_ACTOR` と `CC_SP_TOKEN_NUM` の行 ID を一致させるため 5 箇所で `"ID", ACTOR_DID` を使用している。
- **対応**:
  - [datatable.rs](../crates/emuera-data/src/em_ext/datatable.rs): `EmDataTable::row_writable_column` を追加して `DT_ROW_ADD` / `DT_ROW_SET` 経路では `"id"` のみ `DtError::ReadOnlyId` とし、列 0 を含む `validate_row_columns(&row, ..., 0)` と `last_id` の単調増加更新を保証。`DT_CELL_SET` 等は従来の `writable_column`（大小文字無視で列 0 拒否）を維持。ユニットテスト `row_add_and_set_allow_explicit_uppercase_id_with_constraints` を追加。
  - [em_phase3_methods.rs](../crates/emuera-script/tests/em_phase3_methods.rs): ERB レベルでの `DT_ROW_ADD("t","ID",12345,"n",9)`・`DT_CELL_GET`・`DT_CELL_SET(...,"ID",...) == 0` 検証を追加。

### 1.3 `compat-survey` 選別修正（3 グループ 12 件）
1. **数字始まり・空の `@` / `$` 関数ラベル拒否・登録抑止**:
   - [program.rs](../crates/emuera-script/src/program.rs), [erb_parser.rs](../crates/emuera-script/src/erb_parser.rs), [pass1.rs](../crates/emuera-script/src/erb_loader/pass1.rs), [hot_reload.rs](../crates/emuera-runtime/src/hot_reload.rs): `FunctionLabel::is_invalid_label` を導入し、空または数字始まりの `@` / `$` ラベルに本家同様 Lv2 `関数名が不正であるか存在しません` を出力して `sort_labels` 登録から除外（Pass 2 の `is_error` 診断は維持）。
2. **`REF` 仮引数の型・次元数不一致メッセージおよび引数番号接頭辞**:
   - [argument.rs](../crates/emuera-script/src/argument.rs): `型が異なる変数は参照できません` / `次元数が異なる変数は参照できません` と `call_arg_bindings` / `convert_user_method_args` の `"@{func_name}"の{n}番目の引数:` 形式を本家に統一。
3. **`UNICODE()` 制御文字の実行時通知・ロード時警告**:
   - [value.rs](../crates/emuera-script/src/value.rs), [string.rs](../crates/emuera-script/src/methods/string.rs), [console.rs](../crates/emuera-runtime/src/console.rs), [main.rs](../crates/emuera-cli/src/main.rs), [content_integration.rs](../crates/emuera-runtime/tests/content_integration.rs): `ConsoleQuery::emit_system_line` を追加し、`UNICODE` に `< 0x001F` または `0x007F..=0x009F` が渡された場合の実行時システム行（`注意:{filename}の{line_no}行目でUNICODE関数に制御文字に対応する値(0x...)が渡されました`）および定数式ロード時 Lv1 警告を本家に整合。
   - 回帰テスト追加: [erb_loader.rs](../crates/emuera-script/tests/erb_loader.rs), [runtime_exec.rs](../crates/emuera-runtime/tests/runtime_exec.rs)。

---

## 2. `compat-survey` 全量リプレイ結果と 77 件トリアージ

実行コマンド: `python -B scripts/compat_survey/run_survey.py 'E:\AI_temp\compat-survey\src' 'target\release\emuera-cli.exe' 'target\tmp\v022-survey-final' --jobs 16`

| outcome | baseline (`replay-r16`) | v0.2.2 最終結果 | 差分 |
|---|---:|---:|---:|
| `matched_scoped` | 2,441 | 2,461 | **+20** |
| `different` | 77 | 65 | **-12** |
| `execution_unavailable` | 4 | 0 | **-4** |
| `unverified` | 376 | 372 | **-4** |
| **合計** | **2,898** | **2,898** | 0 regression |

`replay-r16` で `matched_scoped` だった 2,441 件からの退行は **0 件**。

### baseline `different`（77 件）の内訳とトリアージ

| 分類 | 件数 | 代表・対象ケース ID | 方針・状態 |
|---|---:|---|---|
| **今回修正（`different` -> `matched_scoped`）** | **12** | `FUNCTIONS_NUMERIC_LEADING_GUARD`, `FUNCTION_NUMERIC_LEADING_GUARD` (2)<br>`REF_ref01_int_from_string_20261115`, `REF_ref01_rank_mismatch_20261115` (2)<br>`UCUNIT_REUSE_20261116_UNICODE_{CMD,EXPR}_{0,9}` (4)<br>`UNICODE_{EXPRESSION,METHOD}_CONTROL_{0,9}_RESULT_SLOT_20261113` (4) | **修正済み**（関連する `DIVMIN01*` / `DIVMIN02*` 4 件と `UNICODE_*_20261113_R2` 4 件も同時に `matched_scoped` へ改善） |
| **意図的 EM+EE / EE v55 拡張・仕様維持** | **18** | `CONFIGQUERY_GETCONFIGS_*` / `CONFIG_METHOD_STOP_*` (6)<br>`GRAPHICS233_gsetpen-{expr,method}-arity3` (2)<br>`REFCOMMAND210_03`..`10` + `REFCOMMAND210_UNREACHED_REBIND` (9)<br>`ONEINPUTS_ARGUMENT_BUILDER01` (1) | **仕様維持**（EE v55 `WindowY`・3 引数 `GSETPEN`・`REF` 再バインド・`ONEINPUTS , 1` 互換） |
| **安全側ガード（C# 不具合・未定義挙動回避）** | **3** | `GRAPHICS233_gsetpen-{expr,method}-missing` (2)<br>`TRAINLIFE220_stop-active` (1) | **仕様維持**（C# 2 引数 `GSETPEN` 欠落挙動および `STOPCALLTRAIN` 時 `NullReferenceException` の安全側回避） |
| **Rust UTF-8 スカラー境界（孤立サロゲート非保持）** | **32** | `ENCODETOUNISURROGATE01` (1), `ONEINPUTS_UTF16_SURROGATE01` (1)<br>`SUBSTRING{,U}_{EXPR,METHOD}_UTF16_{HIGH,LOW}` (8)<br>`UCUNIT_20261116_ACTUAL_GATE_*` (6)<br>`UCUNIT_20261116_CHARATU_UNITS_*` (10)<br>`UCUNIT_20261116_UNICODEBYTE_NORMAL_*` (4)<br>`UCUNIT_20261116_UNICODE_D800_*` (2) | **境界仕様維持**（Rust `String` の UTF-8 妥当性境界として孤立サロゲートを生成・保持しない） |
| **サーベイランナー・環境構成起因** | **12** | `PRINTNORMAL240_PRINT*DW` (6: `runner.py --auto-wait` 由来)<br>`CHARQUERY_CORRUPT_METHOD_20261116_{CHK,FIND}` (2: `.pyemuera` 構成差)<br>`TEXTIO_PARENT_MALFORMED_{CMD,EXPR}_E{0,1}_20261116` (4: `native-only` 相対親パス検証) | **対象外**（テストランナー／実行環境境界の差分） |
| **合計** | **77** | — | **12 修正 / 65 据え置き** |

---

## 3. 実バリアント深掘りルートとスモーク検証結果

[variant_smoke.py](../scripts/variant_smoke.py) の `PROBES` と `RESUME` を以下の深掘りルートへ拡張し、既存セーブ併用モードで **11/11 全件通過** を確認しました。

| バリアント | 追加・拡張した深掘り経路 | 確認結果（`--existing-saves`） |
|---|---|---|
| `eraFL` (`RESUME` slot 1000 -> 5) | ギルド進入 -> `ゴブリンの洞窟` 受注 (`[あなた]` + `[エル]` 同行) -> マップ移動 (`150017`->`150012`->`150007`->`150002`) -> `EV0` `CLOSE_COMBAT` (`[AUTO:1]` + `""`x28) -> 勝利・報酬受取・帰還 -> セーブ (`92, 5, 0`) -> リロード `[1, 5, 81, 0]` | OK (`金:$13,700` [7,079,226 steps], `第3期` [2,740,890 steps]; 6/6 steps pass) |
| `ShinEraTenseiP` (`RESUME` slot 0 -> 5) | `FIGHT` 後の手動 1 ターン戦闘 (`0, 0` -> `ＳＷＯＲＤ` 実行・次ターン復帰) および戦闘中 `ANALYZE` (`0, 0, 2` -> `[1008]表示情報切り替え`) | OK (`FIGHT` [660,507 steps], `[1008]表示情報切り替え` [662,618 steps]; 6/6 steps pass) |
| `erablue_resort` (`RESUME` slot 99 -> 5) | 起床 (`100`) から日次リゾート行動ループ (`406` `暇を潰す`) | OK (`＜コマンド履歴:[暇を潰す]＞` [15,315,852 steps]; 4/4 steps pass) |
| `eraThe World` (`RESUME` slot 19 -> 4) | 掃除 (`410`) 後に移動 (`400`) -> 中有の道 (`601`) -> 道中邂逅分岐 (`0`) | OK (`前回コマンド:移動` [1,282,359 steps]; 5/5 steps pass) |
| `eraOCGⅡ` (`PROBES`) | 拠点コマンド実行 (`412` 勉強) およびデッキ編集画面遷移 (`490, 1`) | OK (`[前回調教コマンド: 勉強]` [7,322,647 steps], `アナザー・ネオス` [4,455,247 steps]; 4/4 steps pass) |
| `era_inSchool (Emuera Edition)` (`PROBES`) | 情報収集 (`150, 1` `皆木 香`) -> 日次経過・翌朝登校イベント遷移 | OK (`しばらく様子を見よう` [368,200 steps]; 3/3 steps pass) |
| `era悪魔でメイド` (`PROBES`) | お茶を淹れる (`300`) -> ベッドに誘う (`100, 0`) -> 調教コマンド `愛撫` (`0`) | OK (`< 前回コマンド : 愛撫 >` [118,685 steps]; 3/3 steps pass) |
| `eraFGO K plus`, `eraGVT`, `eraMegaten`, `eratohoK` | 既存スモークルート・退行ベースライン監視 (`REGRESSION_ONLY` 含む) | OK (`eraMegaten` `errors=7 warnings=0` <= baseline `(9,9)`、`eratohoK` `errors=0 warnings=0` <= baseline `(0,2)`) |

### `era紅魔館protoNTR` タイトル読込スモーク
- `cargo test --locked -p emuera-tauri --test ipc_integration real_game_read_only_title_smoke -- --nocapture`: **1 passed; 0 failed; 0 ignored**（48 テストは `--nocapture` フィルタ除外）。実バリアントの起動に回帰なし。
