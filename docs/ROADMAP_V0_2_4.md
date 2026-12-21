# emuera-rs v0.2.4 開発ロードマップ

- **ベースコミット**: `master`（`028af4d` / `v0.2.3`）
- **対象リポジトリ**: `emuera-rs`
- **スコープ方針**: **軸 2（LLM 接続・プロファイル運用）・軸 3（プレイヤー向け AI アシスト深化）・軸 4（制作者・デバッグ支援＆ERB スクリプト連携）** を実施する。**ComfyUI 関連機能（挿絵タブ強化・LoRA・プリセット・ステップ進捗・`temp_images/` 管理・自動挿絵・`image_prompt` プロファイル分離）は実験的機能のため `v0.2.4` スコープ外とし、別途検討枠へ分離する**（`comfyui/`・`comfy-panel.mjs`・`dialogs-comfyui.mjs` は触らない）。

## マイルストーン全体像

| フェーズ | 位置づけ | 主な内容 |
|---|---|---|
| **Phase 1（軸 2）** | **LLM 接続・プロファイル運用・トレース可視化** | クイックプリセット拡充、プロファイル別モデル取得／接続テスト、名前付き接続構成切替、トレースへのトークン数・`tok/s` 記録・表示 |
| **Phase 2（軸 3）** | **プレイヤー向け AI アシスト深化** | 解説タブの場面コンテキスト付き自由質問（Q&A）、翻訳先言語のインライン切替、ライブ字幕オーバーレイバー、バリアント別カスタム翻訳辞書、しおり手動編集・履歴タイムライン、AI 応答言語の UI 言語追従 |
| **Phase 3（軸 4）** | **制作者・デバッグ支援＆ERB スクリプト連携** | 警告 AI 解説の文脈強化（±20 行＋関連 `#DIM` / 関数定義自動添付）、ERB `LLM_MEM_DELETE` / `LLM_MEM_CLEAR` 追加、`examples/llm-demo` とドキュメント同期 |
| **リリース仕上げ** | **`v0.2.4` 公開準備** | バージョン更新・リリースノート作成・パッケージング確認・CI 通過・`v0.2.4` ドラフトリリース生成 |

---

## 体制・進行ルール

- **後方互換の完全維持**: `llm_config.json`・`bookmarks.json`・`.llm_mem.json`・通常セーブ形式（1808 形式バイナリ / EM 拡張 / `ZipSaveData`）との 100% 後方互換を維持する。新規フィールドはすべて `#[serde(default)]` で追加する。
- **セキュリティ・プライバシー原則維持**:
  - `remote_policy` の既定値は `local_only` のまま変更しない。
  - `saved_presets` を含む API キーは `Debug` 出力・エラー文・トレースログで `<redacted>` 保護を徹底し、別オリジン変更時のオリジン隔離を維持する。
  - プロファイル別モデル取得／接続テストでは保存済み設定と下書き設定の厳しい側 `remote_policy` を強制適用する。
  - 外部・ゲーム由来テキストおよび辞書エントリは `<untrusted:context>` 隔離とトークン上限クリップを通し、サイドカーは `<app_data_dir>/ai_sidecars/` のみへ保存してゲームフォルダへ書き込まない。
- **多言語 i18n 同期**: UI 文言追加・変更時は 5 言語（`ja / en / zh-CN / zh-TW / ko`）すべてを同期し、`node --test`（`i18n.test.mjs` 含む）通過を必須とする。
- **必須検証ゲート**: 全チェックポイントで `cargo clippy --locked --workspace --all-targets -- -D warnings`・デバッグ構成 `cargo test --locked --workspace`・`node --test`（`apps/tauri/frontend`）・`python -B -m unittest discover -s scripts -p "test_*.py"` を必須とする（リリース前チェックポイントでは `--release` 全テストも実行）。

---

## Phase 1: LLM 接続・プロファイル運用・トレース可視化（軸 2）

### Task 1.1: LLM クイックプリセット拡充 ＆ プロファイル別モデル取得／接続テスト
よく利用されるローカル／クラウド互換エンドポイントを 1 クリックで設定できるようにし、用途別プロファイルごとに別サーバーを向けた際の疎通確認を完結させる。

- **受け入れ条件**:
  - [x] `LLM_PRESETS` に以下を追加する：
    - `Ollama`（`http://localhost:11434/v1`）
    - `llama.cpp / Strata`（`http://127.0.0.1:8080/v1`）
    - `OpenRouter`（`https://openrouter.ai/api/v1`）
    - `Gemini (OpenAI 互換)`（`https://generativelanguage.googleapis.com/v1beta/openai`）
  - [x] `list_llm_models` / `test_llm_connection` に `profile: Option<String>` を追加し、用途別プロファイル欄から解決済み設定（オリジン隔離・保存済みと下書きの厳格側 `remote_policy` 適用）で個別のモデル取得・接続テストを実行できる
  - [x] 5 言語 i18n と単体・統合テストを更新し、全件通過する
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri --test ipc_integration`
  - `Push-Location apps/tauri/frontend; node --test frontend.test.mjs i18n.test.mjs; Pop-Location`
- **依存**: なし
- **変更見込みファイル**:
  - `apps/tauri/src-tauri/src/commands/llm.rs`
  - `apps/tauri/frontend/dialogs-llm.mjs`
  - `apps/tauri/frontend/i18n-*.mjs`
  - `apps/tauri/src-tauri/tests/ipc_integration.rs`
  - `apps/tauri/frontend/frontend.test.mjs`
- **規模**: S〜M

### Task 1.2: 接続プリセットセット（名前付き構成切替）＆ LLM トレース統計（トークン数・`tok/s`）
「ローカル軽量」「ローカル高品質」「クラウド併用」などの設定セットを切り替え可能にし、VRAM 溢れ等による推論速度低下をトレース画面で即座に検知できるようにする。

- **受け入れ条件**:
  - [x] `LlmConfig` に `#[serde(default)] pub saved_presets: Vec<LlmSavedPreset>` を追加し、名前付き LLM 接続構成＋`profiles` の保存・適用・削除ができる（ComfyUI 設定は独立維持、`api_key` は `Debug`/エラー/ログで `<redacted>`）
  - [x] `LlmTraceEntry` に `prompt_tokens`・`completion_tokens`・`tokens_per_sec`（すべて `Option`＋`#[serde(default)]`）を追加する
  - [x] `chat_once` の `ChatUsage` を記録し、`chat_stream` でも SSE 最終チャンクの `usage` を安全に取り込む（`usage` を返さないサーバーでもエラーにならない）
  - [x] デバッグウィンドウの LLM トレースタブへトークン数・`tok/s`・直近集計サマリーを表示する
  - [x] 旧形式の `llm_config.json` 読み込み互換テスト・SSE `usage` パーステスト・API キー伏せ字テストを通過する
- **確認コマンド**:
  - `cargo test --locked -p emuera-llm`
  - `cargo test --locked -p emuera-tauri`
  - `Push-Location apps/tauri/frontend; node --test; Pop-Location`
- **依存**: Task 1.1（同一ファイル `dialogs-llm.mjs` / `commands/llm.rs` を編集するため順次実施）
- **変更見込みファイル**:
  - `crates/emuera-llm/src/{config.rs,client.rs,stream.rs}`
  - `apps/tauri/src-tauri/src/ai/{types.rs,infer.rs,storage.rs}`
  - `apps/tauri/src-tauri/src/commands/llm.rs`
  - `apps/tauri/frontend/{dialogs-llm.mjs,dialogs-debug.mjs,i18n-*.mjs}`
  - 対応テスト（`emuera-llm` 単体、`ipc_integration.rs`、`frontend.test.mjs` 等）
- **規模**: M

### Checkpoint 1（Phase 1 完了基準）
- [x] `cargo clippy --locked --workspace --all-targets -- -D warnings` 警告ゼロ
- [x] `cargo test --locked --workspace`（デバッグ）失敗ゼロ
- [x] `node --test`（`apps/tauri/frontend`、`i18n.test.mjs` 含む）全件通過
- [x] `python -B -m unittest discover -s scripts -p "test_*.py"` 通過

---

## Phase 2: プレイヤー向け AI アシスト深化（軸 3）

### Task 2.1: 解説タブの場面コンテキスト付き自由質問（Q&A）＆ 翻訳先言語のインライン切替
テキスト選択なしでも現在の場面や選択肢について質問できるようにし、バックエンド実装済みの `translate_text` `target_lang` 引数を GUI へ配線する。

- **受け入れ条件**:
  - [x] 新コマンド `ask_scene_question`（`fast_ui` プロファイル・SSE ストリーミング・直近ログ＋登場キャラ＋表示中選択肢を `<untrusted:context>` 隔離・主人公名マスク・エポック保護付き）を実装し、解説タブの質問入力欄から送信できる
  - [x] 解説タブ・字幕タブに翻訳先言語セレクト（`ja / en / zh-CN / zh-TW / ko`）を追加し、設定の `translate_lang` を初期値としつつその場で `translate_text` の `target_lang` を切り替えられる（切替時は字幕の訳済み行記録をリセット）
  - [x] 5 言語 i18n と単体・統合テストを通過する
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri`
  - `Push-Location apps/tauri/frontend; node --test; Pop-Location`
- **依存**: Checkpoint 1
- **変更見込みファイル**:
  - `apps/tauri/src-tauri/src/{lib.rs,commands/llm.rs,ai/infer.rs}`
  - `apps/tauri/frontend/{index.html,ai-panel.mjs,styles.css,i18n-*.mjs}`
  - 対応テスト
- **規模**: M

### Task 2.2: ライブ字幕オーバーレイバー ＆ バリアント別カスタム翻訳辞書（グロッサリー）
ドロワーを閉じて広い画面のまま字幕を読めるようにし、長編プレイでの固有名詞・口調・用語の訳ブレを防ぐ。

- **受け入れ条件**:
  - [x] `sidecar.rs` に `<app_data_dir>/ai_sidecars/<game_key>/glossary.json` の原子的読み書き（`GlossaryEntry { source, target, note }`、件数・文字数上限付き、ゲームフォルダ非変更）を追加し、`get_translation_glossary` / `save_translation_glossary` を実装する
  - [x] `translate_text` へ辞書エントリ（現在ログ出現語句を優先してトークン予算内へ収容、`<untrusted:context>` 隔離）を自動注入する
  - [x] ドロワー非表示時に画面下部へ半透明表示できるオーバーレイ字幕バー（表示 ON/OFF・クリック透過／最小化配慮）と、字幕タブ内の辞書編集 UI を実装する
  - [x] 5 言語 i18n とサイドカー・プロンプト注入・フロントエンドテストを通過する
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri`
  - `Push-Location apps/tauri/frontend; node --test; Pop-Location`
- **依存**: Task 2.1（`ai-panel.mjs` / `commands/llm.rs` / `index.html` / `styles.css` の競合回避）
- **変更見込みファイル**:
  - `apps/tauri/src-tauri/src/{sidecar.rs,lib.rs,commands/llm.rs}`
  - `apps/tauri/frontend/{index.html,ai-panel.mjs,styles.css,i18n-*.mjs}`
  - 対応テスト
- **規模**: M

### Task 2.3: しおり（あらすじ）手動編集・履歴タイムライン ＆ AI 応答言語の UI 言語追従
AI 要約の誤認識を手動修正・ロールバックできるようにし、非日本語 UI ユーザーの体験を改善する。

- **受け入れ条件**:
  - [x] `StoryBookmarks` に `#[serde(default)] pub history: Vec<BookmarkRevision>`（最大 20 件、`summary` / `last_summarized_lines` / `updated_at` / `source`）を追加し、手動編集保存（`save_story_bookmark`）と履歴復元（`restore_story_bookmark`）を実装する（旧 `bookmarks.json` 互換維持）
  - [x] 既存 `ui_error::explanation_language(ui_lang)` を `explain_term` / `ask_scene_question` / `update_story_bookmark` / `filter_choices` / `analyze_debug_trace` / `suggest_debug_watches` / `draft_key_macro` へ横展開する（フロントエンドの `currentLanguage()` を渡し、未指定時は従来通り日本語）
  - [x] 5 言語 i18n と旧形式互換・履歴上限・言語指定テストを通過する
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri`
  - `Push-Location apps/tauri/frontend; node --test; Pop-Location`
- **依存**: Task 2.2
- **変更見込みファイル**:
  - `apps/tauri/src-tauri/src/{sidecar.rs,lib.rs,commands/llm.rs,commands/ai_assist.rs}`
  - `apps/tauri/frontend/{ai-panel.mjs,dialogs-debug.mjs,i18n-*.mjs}`
  - 対応テスト
- **規模**: M

### Checkpoint 2（Phase 2 完了基準）
- [x] `cargo clippy --locked --workspace --all-targets -- -D warnings` 警告ゼロ
- [x] `cargo test --locked --workspace`（デバッグ）失敗ゼロ
- [x] `node --test`（`apps/tauri/frontend`、`i18n.test.mjs` 含む）全件通過
- [x] `python -B -m unittest discover -s scripts -p "test_*.py"` 通過

---

## Phase 3: 制作者・デバッグ支援 ＆ ERB スクリプト連携（軸 4）

### Task 3.1: 警告 AI 解説の文脈強化（±20 行＋関連 `#DIM`/関数定義の自動添付）
型不一致・引数エラー等に対する AI 解説と修正パッチ候補の正答率を高める。

- **受け入れ条件**:
  - [x] `DiagnosticContextSnapshot` に `related_definitions: Vec<String>` を追加する
  - [x] エラーメッセージおよび周辺抜粋（既定半径 ±8 → ±20 行、トークン予算内クリップ）から識別子を抽出し、ロード済み `IdentifierDictionary` / `Program` の関数シグネチャ・`#DIM`/`#DIMS` 定義（最大 12 件）を自動添付する
  - [x] 未ロード時・該当定義なし時も安全に動作し、既存セキュリティ（`game_dir` 外参照拒否・赤字伏せ字）を損なわない
- **確認コマンド**:
  - `cargo test --locked -p emuera-tauri`
- **依存**: Checkpoint 2
- **変更見込みファイル**:
  - `apps/tauri/src-tauri/src/session/{types.rs,ai_context.rs,tests.rs}`
  - `apps/tauri/src-tauri/src/commands/llm.rs`
  - `apps/tauri/src-tauri/tests/ipc_integration.rs`
- **規模**: S〜M

### Task 3.2: ERB スクリプト命令 `LLM_MEM_DELETE` / `LLM_MEM_CLEAR` ＆ デモ・ドキュメント同期
スクリプト側から長期記憶の個別削除・スコープ一括削除を行えるようにし、`v0.2.4` の仕様をデモとマニュアルへ反映する。

- **受け入れ条件**:
  - [x] `#LLM_ENABLE` 有効時のみ予約される同期命令 2 本を追加する（未宣言ゲームでは従来通り通常識別子、`#FUNCTION` / `#FUNCTIONS` 内部は禁止）：
    - `LLM_MEM_DELETE key`: 指定キー削除（削除成功 `RESULT = 1`、不在 `0`）
    - `LLM_MEM_CLEAR [scope]`: `scope` 省略・空文字で全削除、指定時は前方一致削除し `RESULT` に削除件数を返す
  - [x] `LlmMemoryStore::delete` / `LlmMemoryStore::clear` を実装し、`.llm_mem.json` セーブ連動（記憶・履歴ともに空ならサイドカー自動削除）と `emuera-cli ai-playtest` の完全互換を検証する
  - [x] `examples/llm-demo` に記憶削除・クリアの動作導線と回帰テストを追加し、`docs/LLM_GUIDE.md`・`docs/ARCHITECTURE.md` を `v0.2.4` の全変更へ同期する
- **確認コマンド**:
  - `cargo test --locked -p emuera-script -p emuera-runtime -p emuera-cli`
- **依存**: Checkpoint 2（Task 3.1 とはファイル境界が独立しており並行可能）
- **変更見込みファイル**:
  - `crates/emuera-script/src/{instruction/,argument.rs,arg_builder/,erb_loader/}`
  - `crates/emuera-runtime/src/{llm.rs,process/}`
  - `examples/llm-demo/`
  - `docs/{LLM_GUIDE.md,ARCHITECTURE.md}`
  - 対応テスト
- **規模**: M

### Checkpoint 3（リリース準備直前基準）
- [x] `cargo clippy --locked --workspace --all-targets -- -D warnings` 警告ゼロ
- [x] `cargo test --locked --workspace`（デバッグ）失敗ゼロ
- [x] `cargo test --release --locked --workspace` 失敗ゼロ
- [x] `node --test`（`apps/tauri/frontend`）および `python -B -m unittest discover -s scripts -p "test_*.py"` 全件通過

---

## リリース仕上げ（`v0.2.4`）

### Task 4.1: `v0.2.4` バージョン更新・リリースノート作成・ドラフトリリース
- **受け入れ条件**:
  - [ ] `Cargo.toml` / `Cargo.lock`（ワークスペース 9 クレートのみ）/ `apps/tauri/src-tauri/tauri.conf.json` を `0.2.4` に更新
  - [ ] `docs/RELEASE_NOTES_V0_2_4.md` を作成し、`scripts/package-release.py`（`check-version`・`release-notes`・Windows パッケージング予行）を通過
  - [ ] PR の CI（`ubuntu-latest` / `windows-latest`）通過後にマージし、`v0.2.4` タグからドラフトリリースを生成・確認する
- **依存**: Checkpoint 3
- **規模**: S

---

## ComfyUI 連携強化マイルストーン（完了）

`v0.2.4` 本体（PR #44・PR #45）マージ後に、`work/comfyui-enhancements` で実装した ComfyUI 拡張群。

- [x] **#1**: 挿絵タブの 1 クリック生成（`#ai-image-auto-generate`）、サイズ／シード一時上書き＆ランダム解除、選択中画像の設定復元（`#ai-image-reuse`）、拡大プレビューモーダル（`#ai-image-zoom` / 画像クリック）
- [x] **#2**: 組み込み LoRA サポート（最大 4 件・`LoraLoader` 直列接続・`/object_info/LoraLoader` 取得）、ComfyUI 名前付き構成プリセット（最大 32 件、`enabled` / `base_url` / `api_key` / `remote_policy` / `timeout_secs` / `temp_max_*` 除外）
- [x] **#3**: ゼロ依存 RFC 6455 WebSocket ステップ進捗表示（`step`/`max_steps`、未対応時は `/history` ポーリングへ自動フォールバック）、`temp_images/` のファイル数・MB 上限ローテーション（`temp_max_files` / `temp_max_mb`）、一時保存フォルダを開く（`open_comfyui_temp_dir`）
- [x] **#4 の一部**: `image_prompt` プロファイル分離（`generate_scene_prompt` / `draft_character_appearance`、未設定時は `structured_json` へフォールバック）
- [x] **#11**: 場面変化連動の自動挿絵モード（既定オフ、安全入力・ローカル/`allow_remote`・3 行以上の意味変化・15 秒クールダウン・確認モーダル非割り込みガード付き）

---

## 並行作業とリスク管理

### 並行化の方針
- **順次実施**: Phase 1（Task 1.1 → 1.2）と Phase 2（Task 2.1 → 2.2 → 2.3）は `commands/llm.rs`・`dialogs-llm.mjs`・`ai-panel.mjs`・`sidecar.rs` 等を共有するため、小 PR ごとにテストを通して順次統合する。
- **並行可能**: Phase 3 の **Task 3.1（警告文脈強化）** と **Task 3.2（ERB `LLM_MEM_DELETE` / `LLM_MEM_CLEAR`）** は変更ファイル境界が完全に独立しており並行実行できる。

### リスクと対策
| リスク | 影響 | 対策 |
|---|---|---|
| `saved_presets` 追加による API キー漏洩・誤送信 | 高 | `Debug` / エラー / トレースでの `<redacted>` 徹底、別オリジン時のキー分離、保存済みと下書きの厳格側 `remote_policy` 強制とテスト化 |
| 既存 `llm_config.json` / `bookmarks.json` の読込互換破損 | 高 | 全新規フィールドに `#[serde(default)]` を付け、旧形式 JSON のロード回帰テストを追加 |
| 翻訳辞書・`±20 行`＋関連定義添付によるトークン予算超過 | 中 | 既存トークン概算関数で予算内クリップし、辞書は現在ログ出現語句を優先収容 |
| `#LLM_ENABLE` 未宣言ゲームとの識別子衝突 | 高 | `LLM_MEM_DELETE` / `LLM_MEM_CLEAR` は `#LLM_ENABLE` 宣言時のみ予約し、非有効時の通常識別子テストを追加 |
| 5 言語 i18n キー漏れ | 中 | 各タスクで `ja / en / zh-CN / zh-TW / ko` を同時更新し、`i18n.test.mjs` で自動検知 |
| `chat_stream` の `usage` 非対応サーバーでの失敗 | 中 | SSE 最終チャンクの `usage` は任意フィールドとして扱い、欠落・未対応時は `None` のまま正常完了させる |
