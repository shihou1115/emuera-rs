# emuera-rs

English | [日本語](README.ja.md)

Rust-based refactoring and full-compatibility port of **Emuera 1824 + 私家改造版 v24** (`MinorShift` / `妊）|дﾟ)の中の人`).

## Quick Start

- **Windows (source checkout)**: Double-click **`launch.bat`** in the repository root to start the app. On the first run, it automatically builds the release binary (`cargo build --release -p emuera-tauri`, requires Rust) and opens the GUI. You can also drag and drop a game folder (containing `CSV/` and `ERB/`) onto `launch.bat`, or run `launch.bat <game_dir>`. For debug mode (`--debug`), use `launch-debug.bat`.
- **Windows (prebuilt release)**: Download and extract `emuera-rs-v*-windows-x64.zip` from [GitHub Releases](https://github.com/shihou1115/emuera-rs/releases), then double-click `emuera-rs.exe` and choose your game folder (requires Microsoft Edge WebView2 Runtime, preinstalled on Windows 10/11).
  - The Windows binaries are **not code-signed**, so Microsoft Defender SmartScreen may show "Windows protected your PC" on first launch. Check that the ZIP came from this repository's Releases page (its SHA-256 is listed in `SHA256SUMS.txt` there), then choose **More info → Run anyway**.
- **Linux (prebuilt release)**: Download `emuera-rs-v*-linux-x64.tar.gz` from [GitHub Releases](https://github.com/shihou1115/emuera-rs/releases), extract it and run `./emuera-rs [game_dir]`. WebKitGTK 4.1 and GTK 3 must be installed.
- **Linux (source checkout)**: Run `./launch.sh [game_dir]` after installing the required packages (see [Linux](#linux) below).
- **Try the bundled demo**: Release packages (from v0.1.7) include the LLM demo variant **Cafe Hidamari** (喫茶ひだまり) in `examples/llm-demo/`. Click **Play Demo (Cafe Hidamari)** in the launcher to open it, or open `examples/llm-demo` as the game folder in a source checkout. Core conversations and menus work offline without LLM/ComfyUI (scene illustration `[112]` shows setup guidance and a sample prompt when ComfyUI is disabled); see [`examples/llm-demo/README.md`](examples/llm-demo/README.md).

## Feature tour

All screenshots show the v0.2.0 Windows build (Japanese UI) connected to a local LM Studio and ComfyUI.

### LLM integration

ERB scripts can talk to a local OpenAI-compatible LLM such as LM Studio. In the bundled demo *Café Hidamari*, characters answer according to their CSV profiles and stats such as affection, remember what was said, and keep those memories with the save. Streaming replies, cancelling a generation, and falling back to canned replies when the server stops are all supported. Without an LLM the demo still plays to the end with canned replies.

![Talking to Akari in the bundled demo: the LLM reply and the resulting stat changes](docs/images/v0.2.0/llm-talk.png)

### Diagnostics and fixes

The warnings and errors list shows likely causes and suggested fixes. Static quick fixes work without an LLM; with an LLM configured, "AI 解説" (AI explanation) also explains the cause. A fix is written to the file only after you review its diff. The file's encoding and line endings are kept, and the change can be undone.

<p>
<img src="docs/images/v0.2.0/diag-ai-quickfix.png" width="400" alt="Warnings list with a misspelled function name candidate, an AI explanation and a quick fix for a missing ENDIF">
<img src="docs/images/v0.2.0/diag-apply-preview.png" width="400" alt="Diff preview before a quick fix is written to the file">
</p>

### Image generation (experimental)

Connected to ComfyUI, ERB's `LLM_IMAGE` generates an image and shows it in the game. In the demo's `[112]`, the LLM writes an English prompt from the current character and the conversation, and ComfyUI draws the illustration.

![Demo [112]: ComfyUI draws an illustration from a prompt the LLM wrote](docs/images/v0.2.0/comfyui-scene.png)

## Features

- **Launcher**: recently played games and a one-click button for the bundled demo; a game folder can also be dragged onto the window.
- **Diagnostics**: the warnings & errors list runs offline static analysis (no LLM needed), shows quick-fix count badges and can filter to items that have one.
- **Patching**: preview a diff, apply it to the `.erb` / `.erh` / `.csv` file, undo it, and review the patch history. Encoding and line endings are preserved.
- **External editor**: click a `file:line` to open it in your editor, using a preset (OS default / VS Code / Cursor / Sakura Editor) or your own command template. v0.1.9 adds a file picker for choosing the editor executable.
- **Differential ERB hot reload**: when only function bodies changed, they are swapped in and the running game state is kept; otherwise the app restarts the game and says why.
- **Window state**: window position, size and zoom are remembered and clamped back onto a connected monitor.
- **Diagnostic report** (from v0.1.9): export a report with secrets and personal paths redacted to attach to a bug report (button in *Settings → Configuration*).
- **Updates**: a manual *Check for Updates* with SHA-256 verification (see [Updating](#updating)).

## Updating

Updates are checked only when you ask (*Check for Updates*); nothing is downloaded in the background.

- **Windows x64**: the app can download the release `.zip`, verify its SHA-256 and replace itself.
- **Linux x64** (from v0.1.9): the check finds the latest `.tar.gz` and its SHA-256 and links to the Releases page. Download and extract it yourself; one-click self-replacement is Windows only.
- **v0.1.6 or older**: download the current release by hand once (the packaged binary was renamed in v0.1.7).

## Compatibility and stability

- Supported Emuera / EM+EE features and known limitations: [v0.2.0 compatibility matrix](https://github.com/shihou1115/emuera-rs/blob/master/docs/EM_EE_COMPAT_PLAN.md#v020-stable-compatibility-matrix--known-limitations) (Japanese).
- Checks required before v0.2.0 Stable: [stability checklist](https://github.com/shihou1115/emuera-rs/blob/master/docs/STABILITY_CHECKLIST_V0_2_0.md).

## Architecture Overview

Unlike the original C# WinForms codebase—which relied heavily on `GlobalStatic` singletons and coupled script execution tightly to Windows Forms UI—`emuera-rs` separates the headless engine into clean, modular workspace crates with explicit ownership, dependency injection, and `serde`-serializable state/event types supporting both CLI inspection/testing and the **Tauri 2** (WebView2/WebKitGTK HTML) desktop frontend.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the crate layout, C#-to-Rust module mapping, VM design and Tauri app structure.
See [`docs/LLM_GUIDE.md`](docs/LLM_GUIDE.md) for the Japanese manual covering LLM connection settings, AI assist features, debug AI tools, and ERB `#LLM_ENABLE` scripting.
See [`docs/COMFYUI_GUIDE.md`](docs/COMFYUI_GUIDE.md) for the Japanese How-To guide covering the experimental ComfyUI image generation integration (auto model presets, custom workflows, AI Assist "挿絵" tab, ERB `LLM_IMAGE`, and temporary image storage).
Images can also be generated on the CPU alone, without a GPU or ComfyUI; see [`docs/CPU_IMAGE_GUIDE.md`](docs/CPU_IMAGE_GUIDE.md) (Japanese).

## Workspace Crates

- `crates/emuera-core`: Encoding detection (`Shift_JIS` / `UTF-8` / `UTF-16` BOM), SFMT-19937 RNG, `emuera.config` / `_Replace.csv` / `debug.config`, `_Rename.csv`, stream/line-continuation reader, parallel file discovery/loading, sound & key-macro helpers, and lexical analyzer (`LexicalAnalyzer`, `StrForm`, macros).
- `crates/emuera-content`: Resource CSV sprites (`ConstImage`, `SpriteF`, `SpriteG`, `SpriteAnime`), `G*` offscreen graphics (`GraphicsImage`, color matrices, text/line/rotated drawing), and CBG background layers (`CbgState`).
- `crates/emuera-data`: `GAMEBASE.CSV`, `VariableCode` & flags, `ConstantData` (`VariableSize.CSV`, 26 `*NAME.CSV` tables, `CHARA*.CSV`), `CharacterData`, and `VariableData`.
- `crates/emuera-script`: Expression AST & evaluator, built-in expression methods, `#DIM` / `#DIMS` / `#DEFINE` header loader (`ERH`), `ERB` parser & loader, identifier dictionary, and instruction definitions/argument builders.
- `crates/emuera-console`: Headless virtual console (`VirtualConsole`), `PRINT*` / `BAR` / `DRAWLINE` formatting, button parsing, `HTML_PRINT` parser/layout, line log, style & `StringMeasure` abstraction, and `serde`-serializable `FrontendEvent` types.
- `crates/emuera-runtime`: Step/yield VM (`Process`, `SystemStateCode`), execution and character ops, debug commands, legacy text & binary save/load, and async ERB `LLM_*` state/memory.
- `crates/emuera-llm`: OpenAI-compatible HTTP LLM client (chat, streaming, embeddings, structured output), send-policy & request scheduler, ComfyUI workflow/image generation client, and Danbooru tag/prompt helpers.
- `crates/emuera-cli`: Headless CLI tool (`inspect`, `check`, `eval`, `run`, `ai-playtest`, `replay`, `bench`).
- `apps/tauri/src-tauri` (with `apps/tauri/frontend`): Tauri 2 desktop GUI (WebView2/WebKitGTK HTML console, native menus, IPC session management, AI assist / ComfyUI integration, diagnostics and patching, story bookmark sidecar storage, update check and Windows self-updater).

## Interface language

The app's own interface (menus, dialogs, settings, messages) is available in five languages:
日本語 (Japanese), English, 简体中文 (Simplified Chinese), 繁體中文 (Traditional Chinese) and 한국어 (Korean).
The first start asks which one to use; change it later in *Settings → Language / 言語*. The game's
text is not affected by this setting (with an LLM connected, AI screen translation, `Ctrl+L`, can translate the visible game text). Translations live in `apps/tauri/frontend/i18n-{en,zh-cn,zh-tw,ko}.mjs`,
keyed by the Japanese text (`{0}`, `{1}`… for values filled in at run time).

## Build & Test

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p emuera-cli -- inspect <game_dir>
```

Options for `inspect`:
- `--json`: Output structured JSON report.
- `--debug`: Enable debug mode (`debug.config`, `;#;` debug comments, debug macros/vars).
- `--analysis`: Enable analysis mode (`MaxLog` override to 10000, full warning display).

### Linux

The Tauri app needs WebKitGTK and GTK development packages (Debian/Ubuntu names; see Tauri's
[Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux) for other distributions):

```sh
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev pkg-config
cargo test --workspace
./launch.sh [game_dir]           # builds the release app on first run, like launch.bat
./launch.sh --debug [game_dir]   # debug build with --debug, like launch-debug.bat
```

Game folders and files are found regardless of case (`CSV/` or `csv/`), as on Windows. For
Japanese text in `GDRAWTEXT`, install a Japanese font (e.g. `fonts-noto-cjk` or `fonts-ipafont`).
In-app self-replacement is Windows-only: with a prebuilt archive, download the new `.tar.gz` from
Releases (see [Updating](#updating)); with a source checkout, pull and rebuild.
