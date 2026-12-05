# emuera-rs

Rust-based refactoring and full-compatibility port of **Emuera 1824 + 私家改造版 v24** (`MinorShift` / `妊）|дﾟ)の中の人`).

## Architecture Overview

Unlike the original C# WinForms codebase—which relied heavily on `GlobalStatic` singletons and coupled script execution tightly to Windows Forms UI—`emuera-rs` separates the headless engine into clean, modular workspace crates with explicit ownership, dependency injection, and `serde`-serializable state/event types designed to support both CLI inspection/testing and a future **Tauri 2** (WebView2/HTML) frontend.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the C#-to-Rust module mapping, VM design, and phased roadmap.
See [`docs/LLM_GUIDE.md`](docs/LLM_GUIDE.md) for the Japanese manual covering LLM connection settings, AI assist features, debug AI tools, and ERB `#LLM_ENABLE` scripting.
See [`docs/COMFYUI_GUIDE.md`](docs/COMFYUI_GUIDE.md) for the Japanese How-To guide covering the experimental ComfyUI image generation integration (auto model presets, custom workflows, AI Assist "挿絵" tab, ERB `LLM_IMAGE`, and temporary image storage).

## Workspace Crates (Phase 1)

- `crates/emuera-core`: Encoding detection (`Shift_JIS` / `UTF-8` / `UTF-16` BOM), SFMT-19937 RNG, `emuera.config` / `_Replace.csv` / `debug.config`, `_Rename.csv`, stream/line-continuation reader, file discovery, and lexical analyzer (`LexicalAnalyzer`, `StrForm`, macros).
- `crates/emuera-data`: `GAMEBASE.CSV`, `VariableCode` & flags, `ConstantData` (`VariableSize.CSV`, 26 `*NAME.CSV` tables, `CHARA*.CSV`), `CharacterData`, and `VariableData`.
- `crates/emuera-cli`: CLI inspection and verification tool (`inspect`).

## Interface language

The app's own interface (menus, dialogs, settings, messages) is available in Japanese and English.
The first start asks which one to use; change it later in *Settings → Language / 言語*. The game's
text is never translated. English strings live in `apps/tauri/frontend/i18n-en.mjs`, keyed by the
Japanese text (`{0}`, `{1}`… for values filled in at run time).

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
