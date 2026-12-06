# emuera-rs

English | [日本語](README.ja.md)

Rust-based refactoring and full-compatibility port of **Emuera 1824 + 私家改造版 v24** (`MinorShift` / `妊）|дﾟ)の中の人`).

## Quick Start

- **Windows (source checkout)**: Double-click **`launch.bat`** in the repository root to start the app. On the first run, it automatically builds the release binary (`cargo build --release -p emuera-tauri`, requires Rust) and opens the GUI. You can also drag and drop a game folder (containing `CSV/` and `ERB/`) onto `launch.bat`, or run `launch.bat <game_dir>`. For debug mode (`--debug`), use `launch-debug.bat`.
- **Windows (prebuilt release)**: Download and extract `emuera-rs-v*-windows-x64.zip` from [GitHub Releases](https://github.com/shihou1115/emuera-rs/releases), then double-click `emuera-tauri.exe` and choose your game folder (requires Microsoft Edge WebView2 Runtime, preinstalled on Windows 10/11).
- **Linux**: Run `./launch.sh [game_dir]` after installing the required packages (see [Linux](#linux) below).
- **Try the bundled demo**: Release packages (from v0.1.7) include the LLM demo variant **Cafe Hidamari** (喫茶ひだまり) in `examples/llm-demo/`. Click **Play Demo (Cafe Hidamari)** in the launcher to open it, or open `examples/llm-demo` as the game folder in a source checkout. Core conversations and menus work offline without LLM/ComfyUI (scene illustration `[112]` shows setup guidance and a sample prompt when ComfyUI is disabled); see [`examples/llm-demo/README.md`](examples/llm-demo/README.md).

## Architecture Overview

Unlike the original C# WinForms codebase—which relied heavily on `GlobalStatic` singletons and coupled script execution tightly to Windows Forms UI—`emuera-rs` separates the headless engine into clean, modular workspace crates with explicit ownership, dependency injection, and `serde`-serializable state/event types supporting both CLI inspection/testing and the **Tauri 2** (WebView2/WebKitGTK HTML) desktop frontend.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the C#-to-Rust module mapping, VM design, and phased roadmap.
See [`docs/LLM_GUIDE.md`](docs/LLM_GUIDE.md) for the Japanese manual covering LLM connection settings, AI assist features, debug AI tools, and ERB `#LLM_ENABLE` scripting.
See [`docs/COMFYUI_GUIDE.md`](docs/COMFYUI_GUIDE.md) for the Japanese How-To guide covering the experimental ComfyUI image generation integration (auto model presets, custom workflows, AI Assist "挿絵" tab, ERB `LLM_IMAGE`, and temporary image storage).

## Workspace Crates

- `crates/emuera-core`: Encoding detection (`Shift_JIS` / `UTF-8` / `UTF-16` BOM), SFMT-19937 RNG, `emuera.config` / `_Replace.csv` / `debug.config`, `_Rename.csv`, stream/line-continuation reader, parallel file discovery/loading, sound & key-macro helpers, and lexical analyzer (`LexicalAnalyzer`, `StrForm`, macros).
- `crates/emuera-content`: Resource CSV sprites (`ConstImage`, `SpriteF`, `SpriteG`, `SpriteAnime`), `G*` offscreen graphics (`GraphicsImage`, color matrices, text/line/rotated drawing), and CBG background layers (`CbgState`).
- `crates/emuera-data`: `GAMEBASE.CSV`, `VariableCode` & flags, `ConstantData` (`VariableSize.CSV`, 26 `*NAME.CSV` tables, `CHARA*.CSV`), `CharacterData`, and `VariableData`.
- `crates/emuera-script`: Expression AST & evaluator, built-in expression methods, `#DIM` / `#DIMS` / `#DEFINE` header loader (`ERH`), `ERB` parser & loader, identifier dictionary, and instruction definitions/argument builders.
- `crates/emuera-console`: Headless virtual console (`VirtualConsole`), `PRINT*` / `BAR` / `DRAWLINE` formatting, button parsing, `HTML_PRINT` parser/layout, line log, style & `StringMeasure` abstraction, and `serde`-serializable `FrontendEvent` types.
- `crates/emuera-runtime`: Step/yield VM (`Process`, `SystemStateCode`), execution and character ops, debug commands, legacy text & binary save/load, and async ERB `LLM_*` state/memory.
- `crates/emuera-llm`: OpenAI-compatible HTTP LLM client (chat, streaming, embeddings, structured output), send-policy & request scheduler, ComfyUI workflow/image generation client, and Danbooru tag/prompt helpers.
- `crates/emuera-cli`: Headless CLI tool (`inspect`, `check`, `eval`, `run`, `ai-playtest`, `replay`, `bench`).
- `apps/tauri/src-tauri` (with `apps/tauri/frontend`): Tauri 2 desktop GUI (WebView2/WebKitGTK HTML console, native menus, IPC session management, AI assist / ComfyUI integration, story bookmark sidecar storage, and Windows self-updater).

## Interface language

The app's own interface (menus, dialogs, settings, messages) is available in five languages:
日本語 (Japanese), English, 简体中文 (Simplified Chinese), 繁體中文 (Traditional Chinese) and 한국어 (Korean).
The first start asks which one to use; change it later in *Settings → Language / 言語*. The game's
text is never translated. Translations live in `apps/tauri/frontend/i18n-{en,zh-cn,zh-tw,ko}.mjs`,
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
Self-update is Windows-only; on Linux, update from the source.
