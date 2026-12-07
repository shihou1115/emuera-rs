# 164 件監査パッチの精査・検証・統合サマリー

- **対象アーカイブ**: `emuera-rs-all-164-fixes-patches.zip`（10 領域 / 全 164 件の監査指摘パッチ）
- **ベースコミット**: `master` (`3e1b125` / `v0.1.9`)
- **統合ブランチ**: `fix/audit-all-164`

---

## 方針と全体結果

元のパッチ群は `cargo` / `rustc` が未導入の環境で生成されていたため、全 10 領域を 5 つの独立トラック（Track A〜E）へ分割して以下を実施しました。

1. **実コード・本家 C# 互換照合**: `E:\AI_temp\Emuera1824+v24\src1824+v24`・既存回帰テスト（`perf_golden_v018`・`benchmark_games_keep_v017_save_bytes`・`era紅魔館protoNTR` スモーク等）・Windows/Linux 移植性に対して全ハンクを検証。
2. **誤検知・互換破壊の調整／差し戻し**: 本家挙動や Windows 実行環境を壊すハンクを修正・差し戻し、セキュリティ修正（パス横断、TOCTOU、レッドクション、オーバーフロー／パニック防止）を維持。
3. **クロスクレート結線・新規テスト**: Track D の `RequestRegistry::remove_token` を Track E の `apps/tauri/src-tauri/src/ai.rs`（`RegisteredRequest`）へ統合し、各領域へ回帰テストを追加。

---

## トラック別精査内訳

| トラック | 対象パッチ（領域） | コミット | 集計単位 / 内訳 | 主な対応・調整・差し戻し内容 |
|---|---|---|---|---|
| **Track A** | `01-emuera-core` + `02-emuera-data` | `83e6297` | 論理 44 項目<br>採用 20 / 調整 2 / 戻し 22 | **採用**: `parallel.rs` パニック時デッドロック解消、非日本語設定/マクロの UTF-8+BOM 保存、UTF-32 途中終端、DataTable 検証 6 件、各種オーバーフロー保護。<br>**調整**: `key_macro.rs` の BOM 書き出し共通化、`xml_pair.rs` 空テーブル名保存互換維持。<br>**戻し**: `constant.rs` 既定長変更（`v017` セーブ 3082 vs 3078 バイト不一致）、`game_base.rs` `-1` バージョン拒否、`lexer.rs`/`rename.rs`/`stream.rs`/`config.rs`/`variable.rs` の C# 仕様乖離。 |
| **Track B** | `03-emuera-script-parser` + `04-emuera-script-eval` | `47d3f1d` | 論理 43 項目<br>採用 38 / 調整 2 / 戻し 3 | **採用**: ネスト三項右結合、`ERH` `#DIM REF` 禁止・`[IF]`/`[SKIPSTART]`、`TRYCALLF`/`TRYCALLFORMF` リンク、`RAND`/`STRJOIN`/`TOSTR(i64::MIN)`/`ARRAYMSORT`/`REGEXPMATCH` 境界・オーバーフロー修正、`CBRT(64)==4`・`UNICODE(0x1F)` 警告（意図的改善として採用）。<br>**調整**: `reflect.rs` `VARSETEX` キャラ無指定時を `TARGET` へ統一、`pass1.rs` doc コメント位置修正。<br>**戻し**: `CASE IS` 演算子制限（`&` 等の互換維持）、`RETURNFORM` 区切り制限、`SUMCARRAY` 等の `start >= CHARANUM` エラー維持。 |
| **Track C** | `05-emuera-runtime-exec` + `06-save-load-and-console` | `6351d16` | 論理 39 項目<br>採用 26 / 調整 4 / 戻し 9 | **採用**: `@COM0` 無限ループ修正（`NEXTCOM=-1`）、`SKIPDISP` 同期、`INPUT` 既定値、`REF` と `REFBYNAME` 分離、スコープ・制御文字セーブ検証、`HTML_STRING*` の仮想コンソールレイアウト委譲、`i32` 飽和演算、`HeadlessConsole.record_output_events` 維持。<br>**調整**: `ONEINPUT` ボタン `AllowLongInputByMouse` 準拠、Windows 原子的セーブ置換のアクセス拒否時 4 回リトライ、デバッグコマンド巻き戻し調整、未使用 `u64()` 除去。<br>**戻し**: `FOR`/`BREAK`/`RETURN`/`ClearCommands` 順序、`PrintBuffer` 2000 文字制限、折り返し、画面消去バッファ／PRINTC 列、文字/バイナリ `LOADGLOBAL` 重複上書き・EM グローバル消去。 |
| **Track D** | `07-content-and-cli` + `08-emuera-llm` | `d33276f` | 78 ハンク<br>採用 66 / 調整 11 / 戻し 1 | **採用**: `InputType::StrButton` パニック解消、巨大スプライト上限、`AppearanceBook`/ComfyUI パス横断防止、単一パス置換、`RequestRegistry::remove_token` 追加、`ApiChoiceMessage` / SSE エラー処理。<br>**調整**: `resources/` 内相対 `..` 許可と `\\?\` 接頭辞除去・RAM ディスク fallback・clippy 修正、Windows ComfyUI `\` サブフォルダ・`a..b` 名・固定シード保持、壊れた JSON 抽出エラー化。<br>**戻し**: アニメ境界 `<= → <`（`CroppedImage.cs` 準拠）および CSV 矩形切り詰め（`AppContents.cs` 準拠）。 |
| **Track E** | `09-tauri-backend` + `10-tauri-frontend` | `f40cba1` | 対象 31 件<br>採用 29 / 調整 2 / 戻し 0 | **採用**: `/sound/` シンボリックリンク・パス横断拒否、アップデータ SHA-256 TOCTOU 解消と URL 正規化後検証、`editor_open` deny-list（PATH/Windows 互換維持）、`diag_report` シークレット優先マスキング維持（Linux CI 対策）、Tokio `call_await`、フロントエンド競合／リーク／5 言語 `送信先 {0}` 同期。<br>**調整**: `session.rs` マクロ 1 MiB 上限のネスト重複課金バグ修正、`commands.rs` URL ユーザー名の 8 文字未満誤爆回避。 |

---

## 注意すべき挙動変更点（リリースノート・確認向け）

1. **セーブ・互換維持の上で残る改善点**:
   - `CBRT(64)` は C# 浮動小数誤差の `3` ではなく厳密な `4` を返します。
   - `UNICODE(0x1F)` 等の制御文字はエラーにせず警告のみを出します。
2. **セキュリティ強化による制約変更**:
   - `emuera-content`: `resources/` 外を指すシンボリックリンク／ジャンクション経由の画像は読み込まれません（通常実ゲーム複数タイトルで既存アセットに影響なしを確認済み）。
   - `emuera-llm`: ユーザー名・パスワード・クエリ・フラグメントを含む LLM エンドポイント URL は拒否されます。
   - `emuera-llm`: `{{prompt}}` テンプレートでもリクエストの `width` / `height` / `seed` が適用されます（テンプレート側固定 `seed` がある場合はリクエスト未指定時に保持）。

---

## Codex レビュー指摘への追加修正（P1 × 4 / P2 × 3）

| # | 重要度 | 対象 | 修正内容 | 回帰テスト |
|---|---|---|---|---|
| 1 | P1 | `apps/tauri/src-tauri/src/session.rs` `/sound/` | `sound/` フォルダ自体がシンボリックリンク／ジャンクションなら拒否し、正規化後に `game_dir` 内であることを要求。配信は既知の音声拡張子（mp3/ogg/opus/wav/m4a/aac/flac/webm/mid/midi/wma/aif/aiff）に限定し、`.txt`/`.sav`/`.json` 等は 404。 | `sound_asset_tests`（正常音声 200・非音声 404・`sound/` 内リンク 404・外部を指す `sound/` リンク／ジャンクション 404） |
| 2 | P1 | `crates/emuera-content/src/resources.rs` | `ContentStore` に `ResourceRoot` を保持し、遅延デコード（`const_image_bitmap`）と生ファイル配信（`whole_file_asset`）の直前に `ResourceRoot::verify_path` で再検証（全コンポーネントが通常名・非リンク／非リパースポイント・最終要素が通常ファイル・正規化可能なら root 内）。RAM ディスク等で正規化不可でもリンクと `..` は拒否。静的スプライトの画像が読めない場合は空 PNG ではなく `None`。 | ロード後に画像をシンボリックリンク／ディレクトリをジャンクションへ差し替えると `render_sprite_png`/`render_sprite_asset` が `None`、`canonical: None` でもリンク・`..` を拒否 |
| 3 | P1 | `apps/tauri/src-tauri/src/ai.rs` / `commands.rs` | `(request_id, epoch)` 共有の `auto_comfyui_approved` と RAII ガードを廃止。`authorize_auto_comfyui` はモジュール外で生成不能な `BundledAutoApproval` を返し、`generate_comfyui_image_with_config` 内の呼び出し連鎖（`generate_scene_prompt_inner` → `structured_with_bundled_approval` → `infer_with_bundled`、`generate_comfyui_panel` → `run_comfyui_raw`）にのみ明示的に渡す。`Allowed`/`BlockedRemote` を先に判定し、バンドル承認は `NeedsConfirmation` の `generate_scene_prompt`/`comfyui_generate` だけに効く。 | 同一 `(request_id, epoch)` の独立呼び出しは引き続き確認要求、他機能名は素通りしない、`BlockedRemote` は常に拒否 |
| 4 | P1 | `crates/emuera-data/src/em_ext/datatable/xml_pair.rs` | 名前なしテーブルの読み込み時に限り、旧形式 `<xs:element name="">`（行 0 件）を受理。空の列名は引き続き拒否。 | `legacy_empty_name_zero_row_xml_restores_columns` |
| 5 | P2 | `apps/tauri/frontend/session-controller.mjs` | `cancel_async_llm` 失敗後の強制再開でも旧 `resolve_async_llm` の完了を `Promise.allSettled` で待機。旧呼び出しの生結果を中断後も記録し、同 epoch の確定バッチがあればそれを適用して重複解決しない。 | 旧解決がデータなしで終わる場合（待ってから再解決）／データ付きで終わる場合（そのまま適用・再解決なし） |
| 6 | P2 | `apps/tauri/src-tauri/src/diag_report.rs` | URL 資格情報マスキングの走査を `'` と `)`（RFC 3986 userinfo の sub-delims）で止めない。 | `https://user:p'a)ss@…`・`(https://u:p@host)`・`(https://example.com) user@host` |
| 7 | P2 | `apps/tauri/src-tauri/src/recent.rs` | `\?\UNC\server\share\…`（`UNC` は大小無視）を `\server\share\…` と同じキーへ正規化。 | `\?\UNC\Server\Share\Game`・`\?\unc\Server\Share//Game/` |

**検証結果（本修正後）**: `cargo clippy --workspace --all-targets -- -D warnings` 警告 0 / `cargo test --workspace` 737 passed・0 failed・3 ignored / `real_game_read_only_title_smoke` 1 passed（実ゲーム読み込み） / フロントエンド `node --test` 207 passed・0 failed。

---

## OneDrive 互換調整と `v0.1.10` 版数準備

- **`ResourceRoot::verify_path` の調整**（`crates/emuera-content/src/resources.rs`）: Windows 11 の OneDrive ファイル オンデマンドは通常の同期ファイル／フォルダにも `FILE_ATTRIBUTE_REPARSE_POINT`（`IO_REPARSE_TAG_CLOUD`）を付与するため、`0x400` による一律拒否を `self.canonical.is_none()`（RAM ディスク等で root を正規化できない fallback）の場合に限定しました。`canonical` が `Some(root)` の場合は `fs::canonicalize` 後の `starts_with(root)` で `resources/` 外への脱出を防ぎます。`is_symlink()` による拒否は無条件のまま維持しており、Rust std はシンボリックリンクと NTFS ジャンクション（name-surrogate リパースポイント）を `is_symlink() == true` と報告するため、ジャンクションは `resources/` 内を指す場合も含め引き続き拒否されます（クラウドタグは name-surrogate ではないため影響を受けません）。
- **テスト更新**: `verify_path_rejects_linked_intermediate_directories` は `out_link`（`resources/` 外を指すリンク）を `canonical: None` / `Some` の両方で拒否することを確認し、`in_link`（`resources/real` を指すリンク）は `canonical: None` では拒否、`Some` ではシンボリックリンク扱いでない非 surrogate リパースポイントの場合のみ許可（正規化後パスが `resources/` 内）と判定します。`image_dir_swapped_for_link_after_load_is_not_followed` は変更なしで通過します。
- **版数**: `Cargo.toml` の `[workspace.package].version` と `apps/tauri/src-tauri/tauri.conf.json` を `0.1.10` へ更新し、`docs/RELEASE_NOTES_V0_1_10.md` を追加しました。

**検証結果（`v0.1.10` 準備後）**: `cargo clippy --workspace --all-targets -- -D warnings` 警告 0 / `cargo test --workspace` 737 passed・0 failed・3 ignored（44 テストバイナリ） / `real_game_read_only_title_smoke` 1 passed / フロントエンド `node --test` 207 passed・0 failed / `python scripts/package-release.py check-version --tag v0.1.10` 成功（`v0.1.10`）。
