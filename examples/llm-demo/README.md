# 喫茶ひだまり ～emuera-rs LLM 連携デモ＆実装チュートリアル～

`emuera-rs` 独自の **LLM 連携機能**（ERB スクリプトから LLM を呼び出す機能）を紹介する、**複数キャラクター・CSV 設定駆動・パラメーター連動型** の技術デモ兼実装チュートリアル用バリアントです。

商店街の小さな喫茶店「ひだまり」で、性格もバックグラウンドも異なる 3 名の登場人物と会話できます。
すべてのキャラクター設定・背景・4 種類の口調バリエーション・初期パラメーターは **CSV ファイル** に定義されており、会話や行動・状態プリセットによる **パラメーターの変動に応じて、AI の口調・態度・プレイヤーの呼び方（`MASTERNAME`）・返答内容が劇的に変化** します。

- LLM 接続が無効（`LLM_READY() == 0`）のときも、CSV の定型台詞とパラメーター分岐で全メニューが遊べます。
- LLM 機能全体のエンジン仕様は [docs/LLM_GUIDE.md](../../docs/LLM_GUIDE.md) を参照してください。

---

## 登場キャラクター（複数キャラクター対応）

すべて `CSV/CHARA1〜3.CSV` で定義され、`ERB/SYSTEM.ERB` の `@EVENTFIRST` で登録されます。

| 登録番号 | 名前（呼び名） | CSV 上の設定・バックグラウンド | 初期パラメーターの特徴 |
|---|---|---|---|
| `1` | **日向灯**（灯） | 喫茶『ひだまり』二代目店主・19 歳。病気気味の祖母・静江から店を継いだばかり。看板猫こむぎと珈琲を愛する誠実で少し天然な性格 | 好感度 0 / 信頼度 0 / 緊張度 35 / `[照れ屋][猫好き][努力家][コーヒー通]` |
| `2` | **桐生蓮**（蓮） | 古書店『蒼月堂』の店番・24 歳。文学専攻で原稿執筆と読書が日課。無愛想で皮肉屋だが面倒見が良く、実は甘党を隠している | 好感度 -5 / 信頼度 5 / 緊張度 50 / `[マイペース][読書家][皮肉屋][隠れ甘党]` |
| `3` | **宵待詩織**（詩織） | 隣の花屋『すずらん』の店主・27 歳。元都会デザイナーで帰郷して店を開いた。灯の姉的存在で穏やかだが少し茶目っ気がある | 好感度 10 / 信頼度 10 / 緊張度 15 / `[世話焼き][お姉さん気質][花好き]` |

---

## 遊び方（デモ機能の紹介）

1. `emuera-rs`（GUI）で `examples/llm-demo` をゲームフォルダとして開きます。
2. LLM を使う場合は、メニュー **「設定 → LLM 接続設定」** を開き、接続先・モデルを設定して **「LLM 接続機能を有効にする」** をオンにして保存します（LM Studio などのローカル LLM サーバー推奨）。
3. 「最初からはじめる」を選びます。

| メニュー | 内容 | デモしている LLM・エンジン機能 |
|---|---|---|
| `[100]` 話す相手を変える | 灯・蓮・詩織を切り替え | キャラ数に応じた汎用ループ処理と CSV 読み込み |
| `[101]` 話しかける（自由入力） | 自由入力で会話・パラメータ変動・記憶 | `LLM_MEM_SEARCH`（個人＋店全体）、`LLM_JSON`（返答＋気分＋好感/信頼/緊張/気力変動＋記憶判定）、`LLM_HISTORY_POP`＋`LLM_HISTORY_ADD`（会話履歴のクリーン化）、`LLM_MEM_ADD` |
| `[102]` 話題をふる | 各キャラの CSV 固有話題 3 種＋共通 2 種 | `LLM_STREAM`（逐次ストリーミング表示）＋キャラ別会話スレッド `thread_<NO>` |
| `[103]` 行動・差し入れをする | 珈琲／甘いケーキ／手伝い／花や本／冷たい態度 | 行動・`TALENT` に応じたパラメーター変動、反発刻印変化後の即座 `LLM_CHAT` リアクション |
| `[104]` みんなの掛け合い | 2 名のキャラ同士で会話させる | キャラ間相性（`RELATION`）取得、キャラ A の応答をキャラ B へ渡す連続 `LLM_CHAT`、店共通記憶 `"cafe:"` への記録 |
| `[105]` 思い出話をする | キャラ別記憶 or 店全体記憶を検索 | `LLM_MEM_COUNT([scope])` による記憶件数把握、`LLM_MEM_SEARCH`＋`LLM_CHAT` |
| `[106]` キャラ設定・プロンプト | LLM へ実際に渡る文面を可視化 | `LLM_CHARA_PROFILE(TARGET, 2400)`、`@状態ガイド(TARGET)`、`LLM_CHARA_BRIEF(TARGET)`、`#LLM_EXPOSE` の秘匿効果確認 |
| `[107]` パラメーター調整（デモ） | 状態プリセット 6 種を一括切替 | 初対面／打ち解け／心許し／恋慕・親密／お疲れ／警戒・反発 をワンクリックで試して `[101]` の口調変化を比較、`LLM_HISTORY_CLEAR`、長期記憶クリア（`[10]` キャラ別 / `[11]` 店全体：`LLM_MEM_CLEAR`） |
| `[108]` 店を出る（一日を終える） | 日記生成・翌日へ進む | `LLM_STREAM` で選択中キャラの日記生成＋記憶保存、翌日体力・気力全回復 |
| `[109]` AI 接続状態・解説 | AI 診断＋接続テスト＋ゲーム内 5 章チュートリアル | `LLM_READY()`、`LLM_IMAGE_READY()`、`LLM_LAST_ERROR()`（`@AI診断表示`）、実行中にそのまま読める実装解説 5 章 |
| `[110] / [111]` セーブ / ロード | セーブと復元 | 長期記憶と会話スレッド履歴を `<sav>.llm_mem.json` に自動保存・復元 |
| `[112]` 場面の挿絵を描く | 現在の相手・関係・直近の会話から挿絵を生成 | 人物別の見た目タグ（`CSTR:画像性別/画像外見/画像服装`、蓮は `1boy`・灯と詩織は `1girl`）＋ `LLM_CHARA_PROFILE` ＋ 直近の会話ログ → `LLM_CHAT` で英語タグ生成 → `LLM_IMAGE`（ComfyUI） |
| `[121]`〜`[123]` 顔ぶれカード | 話す相手を直接選ぶ | 顔ぶれカード（HTML ボタン）のクリック、または番号入力で `TARGET` を切替 |

---

## EM+EE 表示機能のショーケース

オフラインでもそのまま動く、控えめな演出として組み込んでいます（すべて `ERB/SYSTEM.ERB`）。

- **`HTML_PRINT_ISLAND`**：画面上部に固定される「喫茶ひだまり ｜ N日目 ｜ 相手 ｜ AI 状態」のステータス帯（`<div>` カード）。`@店ステータス帯` が毎回 `HTML_PRINT_ISLAND_CLEAR` してから描き直し、日記（`[108]`）や挿絵（`[112]`）の場面では一旦片付けて画面を散らかしません。
- **`<div>` カード ＋ ボタン**：店内の顔ぶれを 1 行のカードにし、クリックで話す相手を切り替えます（`[121]`〜`[123]` と同じ。テキスト入力でも操作可能）。
- **`TOOLTIP_CUSTOM` / `TOOLTIP_FORMAT`**：`@ツールチップ設定` で有効化し、カードにマウスを載せると肩書・関係・気分・好感/信頼/緊張・好きなものをツールチップ表示します（`title` の本文は `LLM_ESCAPE_HTML` を通して安全化）。

## LLM / ComfyUI が使えないとき（エラー回復）

- `LLM_READY() == 0`（オフライン）でも全メニューが遊べます。会話・話題・行動・掛け合いは CSV の定型返答と状態別分岐へ自動フォールバックします。
- LLM 呼び出しが失敗したとき（接続切れ・タイムアウト・JSON 不整合など）は、`@AI失敗表示` がステータスコードに応じた説明を出し、`[101]` ではそのまま CSV の定型返答へフォールバックして会話を止めません。
- `[109]` の **AI 診断**（`@AI診断表示`）で `LLM_READY()` / `LLM_IMAGE_READY()` / `LLM_LAST_ERROR()` をまとめて確認でき、失敗した接続テストの直後にも自動表示されます。
- `[112]` は ComfyUI が無効でもクラッシュせず、設定方法と「送られるはずの基本プロンプト」を表示して戻ります。LLM が無効 / 失敗のときは、人物の固定タグ＋場面タグだけで描画を続行します。

---

## English Quick Guide

**Café Hidamari** is a bundled demo variant that shows off emuera-rs's LLM integration and the EM+EE display extensions. It is a tech demo and an implementation tutorial in one.

- **Play it**: open `examples/llm-demo` as the game folder (the launcher also offers a **"デモを遊ぶ（喫茶ひだまり）" / Play the demo** button when the demo ships with the app), then choose *Start from the beginning*.
- **Offline-first**: with no LLM configured (`LLM_READY() == 0`) every menu still works through CSV canned replies and parameter-driven branching. To use an LLM, open *Settings → LLM connection settings*, set the endpoint and model, and enable it.
- **Characters**: Akari Hinata (`1girl`, café owner), Ren Kiryu (`1boy`, calm regular), Shiori Yoimachi (`1girl`, florist). Everything — personality, speech styles, relations, initial stats, image tags — lives in `CSV/CHARA1〜3.CSV`.
- **Menus**: `[100]`–`[108]` talk / topics / gifts / group chat / memories / profile / parameter presets / end the day; `[109]` AI diagnostics + 5-chapter tutorial; `[110]`/`[111]` save/load; `[112]` scene illustration (LLM-written prompt → ComfyUI); `[121]`–`[123]` pick a character from the cards.
- **Per-character image tags**: `CSTR:画像性別 / 画像外見 / 画像服装` (`;`-separated tags) are exposed through `#LLM_EXPOSE`, so `[112]` never draws Ren as `1girl`.
- **Error recovery**: `[109]` shows `LLM_READY()`, `LLM_IMAGE_READY()` and `LLM_LAST_ERROR()`; failed LLM calls fall back to canned replies instead of stopping the game.
- **Verify**: `cargo run -p emuera-cli -- check examples/llm-demo`, then `cargo run -p emuera-cli -- ai-playtest examples/llm-demo --mock-script examples/llm-demo/mock_playtest.json` (no LLM server needed).

---

## ファイル構成

| ファイル | 役割 |
|---|---|
| `CSV/GAMEBASE.CSV` | タイトル・バージョン・解説メタ情報 |
| `CSV/BASE.CSV`, `CFLAG.CSV`, `ABL.CSV`, `TALENT.CSV`, `MARK.CSV`, `CSTR.CSV` | パラメーター名・素質名・キャラクター設定項目のテーブル定義 |
| `CSV/CHARA0.CSV`〜`CHARA3.CSV` | 主人公および 3 名の登場人物（肩書・性格・背景・4 種口調・好き/嫌い・相性 `RELATION`・初期能力・挿絵用の性別/外見/服装タグ） |
| `ERB/00_LLM.ERH` | `#LLM_ENABLE`、拡張 `#LLM_EXPOSE`（スカラー省略・`*` ワイルドカード・明示露出）、`SAVEDATA` 変数・定数 |
| `ERB/SYSTEM.ERB` | `ADDCHARA 1..3` 初期化、オープニング描写、ステータス・顔ぶれカード付きショップメニュー、`HTML_PRINT_ISLAND` ステータス帯、ツールチップ設定 |
| `ERB/PARAM.ERB` | パラメーター変動・動的素質（`打ち解け`/`心許し`/`恋慕`）・呼び方変化・4 種口調を自動切替する `@状態ガイド`・テスト用プリセット `[107]` |
| `ERB/TALK.ERB` | 自由会話・話題・行動・掛け合い・思い出・設定確認・日記・5 章チュートリアルの実装 |
| `ERB/UTIL.ERB` | `LLM_CHARA_PROFILE`＋`@状態ガイド` を使った汎用システムプロンプト構築、`LLM_ESCAPE_HTML` 安全出力、CSV 定型フォールバック、`@画像タグ`、`@AI診断表示` |
| `mock_playtest.json` | LLM サーバーなしで全機能を通し検証する自動テスト用台本 |

---

## 実装チュートリアル：設計のポイントと拡張方法

### 1. `#LLM_EXPOSE` と `LLM_CHARA_PROFILE` で安全に CSV を渡す

`ERB/00_LLM.ERH` で公開変数をホワイトリスト指定し、`ERB/UTIL.ERB` の `@キャラシステムプロンプト` から `LLM_CHARA_PROFILE(対象, 1800)` を呼び出しています。

- **`*` ワイルドカード**（例：`BASE:*`, `ABL:*`, `TALENT:*`, `MARK:*`, `RELATION:*`）により、値が入っている要素だけが自動で整理されます。
- **`CSTR:口調_疎遠` / `テーマ色` / `オフライン返答*` などを書かない** ことで、UI 用や切り替え前の口調テキストが誤って LLM へ送られない設計にしています。

### 2. パラメーター変動で口調と態度を切り替える（`PARAM.ERB`）

単なる数値表示だけでなく、以下の 2 段階で LLM の返答が明確に変わるよう設計しています。

1. **数値 → 状態と素質への反映（`@キャラ状態更新`）**: 好感度・信頼度・緊張度・反発刻印の増減から `関係段階`（0=警戒 〜 4=恋慕）を計算し、`TALENT`（`打ち解け`・`心許し`・`恋慕`）・`CSTR:関係`・`MASTERNAME`（プレイヤーへの呼び方）を更新します。
2. **状態 → 口調ルールの動的注入（`@状態ガイド`）**: 体力/気力低下時は `CSTR:口調_疲労`、反発刻印あり／段階 0 時は `CSTR:口調_疎遠`、親密時は `CSTR:口調_親密` を CSV から選んでシステムプロンプトへ挿入します。

### 3. `LLM_JSON` と `LLM_HISTORY_POP` の組み合わせ（`TALK.ERB`）

`LLM_JSON` の末尾引数に `thread` を渡すと会話履歴を参照して返答できますが、デフォルトでは生 JSON が履歴へ積まれます。`[101]` では次の手順で自然な会話履歴を維持しています。

```erb
LLM_JSON 指示, 会話スキーマ, キャラシステムプロンプト(TARGET, 思い出, 1), 450, , スレッド名(TARGET)
; LLM_JSON が末尾に積んだ「JSON指示＋生JSON応答」の 2 発言を取り除き、
; 純粋なプレイヤー発話と reply 台詞だけに差し替える
LLM_HISTORY_POP スレッド名(TARGET), 2
LLM_HISTORY_ADD スレッド名(TARGET), "user", 発話
LLM_HISTORY_ADD スレッド名(TARGET), "assistant", 返答文
```

### 4. 新しいキャラクター（4 人目）を追加する手順

このデモは汎用実装のため、**新しいキャラクターの追加に会話を分岐する `SELECTCASE` 改造はほとんど不要** です。

1. `CSV/CHARA4.CSV` を作成し、`番号,4`・名前・設定・口調 4 種・`固有話題1..3`・`オフライン返答1..3`・既存キャラとの `相性` を記述する（**`CSTR` 値内に半角カンマ `,` は使わず `、` を使うこと**）。
2. `ERB/SYSTEM.ERB` の `@EVENTFIRST` に `ADDCHARA 4` を 1 行追加する。
3. 必要なら `ERB/PARAM.ERB` の `@キャラ状態更新` に `CASE 4` の関係・呼び方変化を追加する（未追加でも `CASEELSE` で動作します）。

### 5. CSV / ERB 編集時の注意

- `.CSV` / `.ERH` / `.ERB` はすべて **UTF-8（BOM 付き）＋ CRLF** で保存してください（BOM がないと Shift_JIS と誤認される場合があります）。
- `#DIM` / `#DIMS` のローカル変数名に `好感度`・`体力`・`気分`・`関係` など CSV と同じ名前を付けないでください。

---

## CLI での動作確認

```powershell
# 1. 構文・CSV ロードチェック（警告・エラー 0 を確認）
cargo run -p emuera-cli -- check examples/llm-demo

# 2. LLM なし（オフライン動作、LLM_READY() == 0）
cargo run -p emuera-cli -- run examples/llm-demo --auto-wait --inputs "0,121,101,こんにちは,102,0,103,1,100,2,103,1,104,1,2,1,0,106,107,3,0,99,112,123,112,109,0,99,108"

# 3. モック台本による全 LLM 命令＋セーブ/ロードの通し検証
cargo run -p emuera-cli -- ai-playtest examples/llm-demo --mock-script examples/llm-demo/mock_playtest.json --save-dir <作業用フォルダ> --json

# 4. 実際の LLM（GUI の llm_config.json）を使った自動プレイテスト
cargo run -p emuera-cli -- ai-playtest examples/llm-demo --llm-config "%APPDATA%\org.emuera.desktop\llm_config.json" --goal "灯や蓮と会話して仲良くなる" --max-turns 16 --save-dir <作業用フォルダ>
```

登場人物・店名・設定はすべてこのデモのための創作です。
