# emuera-rs

[English](README.md) | 日本語

**Emuera 1824 + 私家改造版 v24**（`MinorShift` / `妊）|дﾟ)の中の人`）の Rust ベースによるリファクタリングおよび完全互換移植プロジェクトです。

## クイックスタート（起動方法）

- **Windows（このリポジトリから起動する場合）**: リポジトリ直下の **`launch.bat`** をダブルクリックして起動します。初回実行時は自動でリリースビルド（`cargo build --release -p emuera-tauri`、Rust が必要）を作成してから GUI が開きます。ゲームフォルダ（`CSV/` と `ERB/` があるフォルダ）を `launch.bat` にドラッグ＆ドロップするか、`launch.bat <game_dir>` で直接開くこともできます。デバッグモード（`--debug`）で起動する場合は `launch-debug.bat` を使ってください。
- **Windows（ビルド済みの配布版を使う場合）**: [GitHub Releases](https://github.com/shihou1115/emuera-rs/releases) から `emuera-rs-v*-windows-x64.zip` をダウンロードして展開し、`emuera-rs.exe` をダブルクリックしてゲームフォルダを選択します（WebView2 ランタイムが必要。Windows 10/11 では通常標準搭載）。
  - Windows 版の実行ファイルは **コード署名されていない** ため、初回起動時に Microsoft Defender SmartScreen の「Windows によって PC が保護されました」が表示されることがあります。ZIP をこのリポジトリの Releases ページから入手したことを確認し（SHA-256 は同ページの `SHA256SUMS.txt` に記載）、**「詳細情報」→「実行」** を選んでください。
- **Linux（ビルド済みの配布版を使う場合）**: [GitHub Releases](https://github.com/shihou1115/emuera-rs/releases) から `emuera-rs-v*-linux-x64.tar.gz` をダウンロードして展開し、`./emuera-rs [game_dir]` を実行します（WebKitGTK 4.1 と GTK 3 が必要）。
- **Linux（このリポジトリから起動する場合）**: 必要なパッケージをインストールしたうえで `./launch.sh [game_dir]` を実行します（下の [Linux](#linux) を参照）。
- **同梱デモを遊ぶ**: v0.1.7 以降のリリース版には LLM 連携デモバリアント **「喫茶ひだまり」** が `examples/llm-demo/` として同梱されています。ランチャーの **「デモを遊ぶ（喫茶ひだまり）」** ボタンから開けます（このリポジトリから起動する場合は `examples/llm-demo` をゲームフォルダとして開きます）。LLM 未接続でも通常の会話・メニューが遊べます（場面挿絵 `[112]` は ComfyUI 無効時に設定案内と基本プロンプト例を表示）。詳しくは [`examples/llm-demo/README.md`](examples/llm-demo/README.md) を参照してください。

## 画面で見る主な機能

画面はいずれも v0.2.0 の Windows 版です。ローカルの LM Studio と ComfyUI に接続して撮影しました。

### LLM 連携

LM Studio などの OpenAI 互換のローカル LLM と、ERB スクリプトから会話できます。同梱デモ「喫茶ひだまり」では、キャラクターが CSV の設定と好感度などの数値に合わせて返答し、会話の内容を記憶して、セーブと一緒に保存します。返答の逐次表示、生成の中断、サーバー停止時の定型返答への切り替えにも対応しています。LLM がなくても、定型の返答で最後まで遊べます。

![同梱デモで灯に話しかけ、LLM の返答とパラメーターの変化が表示された画面](docs/images/v0.2.0/llm-talk.png)

### エラー・警告の指摘と修正

警告・エラー一覧に、原因の候補と修正案を表示します。静的解析によるクイック修正は LLM なしで動きます。LLM を設定すると、「AI 解説」で原因の説明も読めます。修正案は差分を確認してからファイルに書き込みます。文字コードと改行コードはそのまま保たれ、あとから元に戻せます。

<p>
<img src="docs/images/v0.2.0/diag-ai-quickfix.png" width="400" alt="警告一覧。関数名の綴り違いの候補と AI 解説、ENDIF の閉じ忘れに対するクイック修正が表示されている">
<img src="docs/images/v0.2.0/diag-apply-preview.png" width="400" alt="クイック修正をファイルに適用する前の差分の確認画面">
</p>

### 画像生成（実験的）

ComfyUI とつなぐと、ERB の `LLM_IMAGE` で画像を生成し、ゲーム画面に表示できます。デモの `[112]` では、LLM が現在の相手と会話の流れから英語のプロンプトを作り、ComfyUI で挿絵を描きます。

![デモの [112] で、LLM が作ったプロンプトから ComfyUI が挿絵を生成して表示した画面](docs/images/v0.2.0/comfyui-scene.png)

## 主な機能

- **ランチャー**: 最近遊んだゲームの一覧と、同梱デモをワンクリックで開くボタン。ゲームフォルダはウィンドウへのドラッグ＆ドロップでも開けます。
- **診断**: 「警告・エラー」一覧はオフライン静的解析（LLM 不要）を行い、クイック修正の件数バッジ表示と「クイック修正ありのみ」の絞り込みができます。
- **パッチ適用**: 差分をプレビューしてから `.erb` / `.erh` / `.csv` に適用し、元に戻したり適用履歴を確認したりできます。文字コードと改行コードは保持されます。
- **外部エディタ連携**: `file:line` をクリックすると、プリセット（OS 既定 / VS Code / Cursor / サクラエディタ）または独自のコマンドテンプレートでエディタを開きます。v0.1.9 以降は「参照」からエディタの実行ファイルを指定できます。
- **差分 ERB ホットリロード**: 関数本体だけの変更なら、実行中の状態を保ったまま差し替えます。それ以外はゲームを再起動し、理由を表示します。
- **ウィンドウ状態の保存**: 位置・サイズ・ズームを記憶し、接続中のモニター内へ収めて復元します。
- **診断レポート**（v0.1.9 以降）: 秘密情報や個人のパスを伏せた不具合報告用レポートをコピーできます（設定 → コンフィグ内のボタンから実行）。
- **アップデート**: 手動の「更新を確認」と SHA-256 検証（[アップデート](#アップデート) を参照）。

## アップデート

更新の確認は「更新を確認」を押したときだけ行います（バックグラウンドでのダウンロードはしません）。

- **Windows x64**: アプリがリリースの `.zip` をダウンロードし、SHA-256 を検証して自身を置き換えられます。
- **Linux x64**（v0.1.9 以降）: 最新の `.tar.gz` とその SHA-256 を検出し、Releases ページへ案内します。ダウンロードと展開は手動です（ワンクリックの自己置換は Windows のみ）。
- **v0.1.6 以前**: v0.1.7 で配布バイナリ名が変わったため、一度だけ手動で最新版をダウンロードしてください。

## 互換性と安定性

- 対応している Emuera / EM+EE の機能と既知の制限: [v0.2.0 互換性マトリクス](https://github.com/shihou1115/emuera-rs/blob/master/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations)
- v0.2.0 Stable 公開前の確認項目: [安定版チェックリスト](https://github.com/shihou1115/emuera-rs/blob/master/docs/STABILITY_CHECKLIST_V0_2_0.md)

## アーキテクチャ概要

元の C# WinForms 実装では `GlobalStatic` シングルトンへの強い依存や、スクリプト実行と Windows Forms UI の密結合がありました。`emuera-rs` ではヘッドレスエンジンを明確な責務を持つモジュラーなワークスペースクレートへ分離し、明示的な所有権・依存性注入・`serde` シリアライズ可能な状態／イベント型を採用することで、CLI による検証・テストと **Tauri 2**（WebView2/WebKitGTK HTML）デスクトップフロントエンドの両方を支える設計にしています。

- クレート構成・C# から Rust へのモジュール対応表・VM 設計・Tauri アプリの構成は [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)（英語）を参照してください。
- LLM 接続設定・AI アシスト機能・デバッグ AI ツール・ERB `#LLM_ENABLE` スクリプト連携の詳細は [`docs/LLM_GUIDE.md`](docs/LLM_GUIDE.md) を参照してください。
- 実験的な ComfyUI 画像生成連携（モデル系統別の自動プリセット・カスタムワークフロー・AI アシスト「挿絵」タブ・ERB `LLM_IMAGE`・一時画像保存）の How-To ガイドは [`docs/COMFYUI_GUIDE.md`](docs/COMFYUI_GUIDE.md) を参照してください。
- GPU や ComfyUI がなくても、CPU だけで画像を生成できます。手順は [`docs/CPU_IMAGE_GUIDE.md`](docs/CPU_IMAGE_GUIDE.md) を参照してください。

## ワークスペースクレート

- `crates/emuera-core`: 文字コード判定（`Shift_JIS` / `UTF-8` / `UTF-16` BOM）、SFMT-19937 乱数生成器、`emuera.config` / `_Replace.csv` / `debug.config`、`_Rename.csv`、ストリーム／行連結リーダー、並列ファイル探索／読み込み、音声・キーマクロ補助、字句解析器（`LexicalAnalyzer`、`StrForm`、マクロ）。
- `crates/emuera-content`: リソース CSV スプライト（`ConstImage`、`SpriteF`、`SpriteG`、`SpriteAnime`）、`G*` オフスクリーン描画（`GraphicsImage`、カラーマトリクス、テキスト／線分／回転描画）、CBG 背景レイヤー（`CbgState`）。
- `crates/emuera-data`: `GAMEBASE.CSV`、`VariableCode` と各種フラグ、`ConstantData`（`VariableSize.CSV`、26 種の `*NAME.CSV` テーブル、`CHARA*.CSV`）、`CharacterData`、`VariableData`。
- `crates/emuera-script`: 式 AST・評価器、組み込み式関数、`#DIM` / `#DIMS` / `#DEFINE` ヘッダローダー（`ERH`）、`ERB` パーサ＆ローダー、識別子辞書、命令定義・引数ビルダー。
- `crates/emuera-console`: ヘッドレス仮想コンソール（`VirtualConsole`）、`PRINT*` / `BAR` / `DRAWLINE` 整形、ボタン分割、`HTML_PRINT` パーサ／レイアウト、行ログ、スタイル・`StringMeasure` 抽象、`serde` シリアライズ可能な `FrontendEvent` 型。
- `crates/emuera-runtime`: ステップ／イールド型 VM（`Process`、`SystemStateCode`）、命令・キャラ操作、デバッグコマンド、従来テキスト＆バイナリセーブ／ロード、非同期 ERB `LLM_*` 状態・記憶管理。
- `crates/emuera-llm`: OpenAI 互換 HTTP LLM クライアント（チャット・ストリーミング・埋め込み・構造化出力）、送信ポリシー＆リクエストスケジューラ、ComfyUI ワークフロー／画像生成クライアント、Danbooru タグ／プロンプト補助。
- `crates/emuera-cli`: ヘッドレス CLI ツール（`inspect`、`check`、`eval`、`run`、`ai-playtest`、`replay`、`bench`）。
- `apps/tauri/src-tauri`（フロントエンド: `apps/tauri/frontend`）: Tauri 2 デスクトップ GUI（WebView2/WebKitGTK HTML コンソール、ネイティブメニュー、IPC セッション管理、AI アシスト／ComfyUI 連携、診断とパッチ適用、ストーリーしおり用サイドカー保存、更新確認と Windows 自己アップデータ）。

## 表示言語（インターフェース言語）

アプリ自身の UI（メニュー・ダイアログ・設定・メッセージ）は `日本語` / `English` / `简体中文` / `繁體中文` / `한국어` の 5 言語に対応しています。初回起動時に使用言語を選択でき、あとから「設定 → 言語（*Settings → Language*）」で変更できます。言語設定でゲーム本編のテキストが翻訳されることはありません（LLM に接続すると、`Ctrl+L` の AI 画面翻訳で表示中の本文を翻訳できます）。各言語の文字列は `apps/tauri/frontend/i18n-{en,zh-cn,zh-tw,ko}.mjs` に定義されており、日本語文字列をキーとしています（実行時に埋め込まれる値は `{0}`、`{1}`… のプレースホルダを使用）。

## ビルドとテスト

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p emuera-cli -- inspect <game_dir>
```

`inspect` の主なオプション:
- `--json`: 構造化された JSON レポートを出力します。
- `--debug`: デバッグモードを有効にします（`debug.config`、`;#;` デバッグコメント、デバッグマクロ／変数）。
- `--analysis`: 解析モードを有効にします（`MaxLog` を 10000 に上書きし、警告を全件表示）。

### Linux

Tauri アプリのビルドには WebKitGTK および GTK の開発パッケージが必要です（以下は Debian / Ubuntu 向けのパッケージ名です。その他のディストリビューションは Tauri 公式の [Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux) を参照してください）:

```sh
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev pkg-config
cargo test --workspace
./launch.sh [game_dir]           # 初回実行時にリリースビルドを作成（Windows の launch.bat 相当）
./launch.sh --debug [game_dir]   # --debug 付きデバッグビルドを起動（launch-debug.bat 相当）
```

Windows と同様、ゲームフォルダやファイル名は大文字・小文字を区別せず探索されます（`CSV/` と `csv/` など）。`GDRAWTEXT` で日本語を描画するには日本語フォント（例: `fonts-noto-cjk` や `fonts-ipafont`）をインストールしてください。アプリ内での自己置換は Windows 専用です。ビルド済み配布版は Releases から新しい `.tar.gz` をダウンロードし（[アップデート](#アップデート) を参照）、ソースから使う場合は pull して再ビルドしてください。
