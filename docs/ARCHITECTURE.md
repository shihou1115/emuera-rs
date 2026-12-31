# emuera-rs Architecture

`emuera-rs` is a Rust refactoring of **Emuera 1824 + 私家改造版 v24** (`MinorShift` / `妊）|дﾟ)の中の人`) plus the EM+EE extensions. It targets compatibility with existing CSV / ERH / ERB / SAV / resource variants while removing global mutable singletons and the coupling to WinForms.

Compatibility status is tracked in [`EM_EE_COMPAT_PLAN.md`](EM_EE_COMPAT_PLAN.md).

## 1. Workspace

Nine crates: eight under `crates/` and the Tauri app under `apps/tauri/src-tauri`.

| Crate | Depends on (workspace) | Responsibility |
|---|---|---|
| `emuera-core` | — | Encoding detection (`Shift_JIS` / `UTF-8` / `UTF-16`), SFMT-19937 RNG, `emuera.config` / `_Replace.csv` / `debug.config`, `_Rename.csv`, stream / line-continuation reader, file discovery and parallel loading, diagnostics, sound and key-macro helpers, lexical analyzer, and shared text/HTML helpers (`html_text.rs`, `text.rs`). |
| `emuera-content` | core | Resource CSV sprites, `G*` offscreen graphics (`canvas.rs`: idle 16×16 shared tile compression), text drawing, CBG layers, sprite asset cache. |
| `emuera-console` | core | Headless virtual console: line buffer and log, `PRINT*` formatting, button parsing, `HTML_PRINT` parser / layout, style and `StringMeasure`, `FrontendEvent`. |
| `emuera-data` | core | `GAMEBASE.CSV`, `VariableCode`, `ConstantData`, character and variable storage, ERD, EM extension data (`em_ext/`: XML, XPath subset, MAP, DataTable). |
| `emuera-script` | core, data | Lexed expressions to AST, evaluator, built-in expression methods (`methods/`), `ERH` header loader, ERB parser and loader (`erb_loader/`), `program/packed.rs` (`PackedBody` `zlib-rs` deflate storage), identifier dictionary, instruction and argument definitions. |
| `emuera-llm` | — | OpenAI-compatible HTTP client (chat, SSE streaming, embeddings, structured output), send policy, scheduler, ComfyUI client, CPU image engine client, Danbooru helpers. |
| `emuera-runtime` | core, content, console, data, script | Step/yield VM (`process/`), system flow, save/load (`save_load/`), differential hot reload, debug commands, script-side `LLM_*` state. Does not depend on `emuera-llm` or any GUI. |
| `emuera-cli` | core, content, data, script, runtime, llm | `inspect`, `check`, `eval`, `run`, `bench`, `ai-playtest`, `replay`. |
| `emuera-tauri` | core, content, console, data, runtime, llm | Tauri 2 desktop app (section 5). Frontend in `apps/tauri/frontend`. |

Network I/O lives only in `emuera-llm` and the Tauri app. The VM asks its host to perform LLM and image work and is resumed with the result.

### Split modules

- `emuera-runtime/src/process/`: `mod.rs` (`Process`, `RuntimeGame`, `RunOutcome`, `StepResult`), `driver.rs` (run loop, input submission), `exec.rs` (instruction stepping), `control.rs` (`IF` / `SELECTCASE` / loops), `calls.rs` (argument binding), `refs.rs` (private and `REF` variables), `eval_env.rs`, `invoker.rs` (`#FUNCTION` calls), `input.rs`, `data_ref.rs` (`PRINTDATA` / `STRDATA` / `REF`), `graphics.rs`, `helpers.rs`.
- `emuera-runtime/src/save_load/`: `api.rs` (save / load / delete entry points), `binary.rs`, `text.rs`, `codec.rs` (including EM sections), `vars.rs` (variable-to-record mapping), `check.rs`.
- `emuera-script/src/erb_loader/`: `preprocess.rs`, `pass1.rs` (pre-parse), `pass2.rs` (arguments and locals), `pass3.rs` (script checks), `control_flow.rs` (nesting and jumps), `call_depth.rs`.
- `emuera-script/src/program/packed.rs`: `PackedBody` (`MIN_PACK_LINES = 16`), position-independent encoding compressed with `zlib-rs` and decoded lazily on first `FunctionLabel::lines` call.
- `emuera-content/src/canvas.rs`: `Canvas` deduplicated 16×16 tile storage for idle `GCREATE` graphics.
- `emuera-core/src/{html_text.rs,text.rs}`: shared text helpers (`convert_to_int32`, `same_name`, `dotnet_double_to_string`).

## 2. C# to Rust Mapping

| Original C# directory / file | Rust location |
|---|---|
| `_Library/`, `Config/`, `Sub/EraStreamReader.cs`, `Sub/StringStream.cs`, `Sub/Word*.cs`, `Sub/LexicalAnalyzer.cs`, `GameData/DefineMacro.cs` | `emuera-core` |
| `GameData/GameBase.cs`, `GameData/ConstantData.cs`, `GameData/Variable/` | `emuera-data` |
| `GameData/Expression/`, `GameData/Function/`, `GameData/StrForm.cs`, `GameProc/HeaderFileLoader.cs`, `GameProc/ErbLoader.cs`, `GameProc/LogicalLine*.cs`, `GameProc/Function/` | `emuera-script` |
| `GameProc/Process*.cs`, `Sub/EraDataStream.cs`, `Sub/EraBinaryData*.cs` | `emuera-runtime` |
| `GameView/` | `emuera-console` (model), `apps/tauri/frontend/renderer.mjs` (drawing) |
| `Content/` | `emuera-content` |
| `Program.cs` (analysis mode) | `emuera-cli` |
| `Forms/` | `apps/tauri` |

## 3. Eliminating `GlobalStatic`

In the C# source, `GlobalStatic.cs` held static mutable references (window, console, process, game data, variables, identifier and label dictionaries) used from parsers, config loaders and variable tokens alike. That made isolated testing, clean reboots and headless embedding brittle.

In `emuera-rs`, game state is owned explicitly:

- `RuntimeGame` holds the loaded program and data, and `Process` owns it together with the console and the interpreter position.
- Configuration, diagnostics, RNG, macro providers and variable storage are plain structs passed by reference.
- Output goes through the `RuntimeConsole` trait, so the CLI, tests and the GUI share one engine.
- A reboot reconstructs the state instead of resetting globals.

## 4. Step/Yield VM

The VM never blocks on a UI message loop. `Process::run(step_limit)` executes until it has to hand control back, and returns a `RunOutcome`:

| `RunOutcome` | Host action |
|---|---|
| `WaitInput(InputRequest)` | Collect input, then `Process::submit_input`. |
| `Await { ms }` | Wait, then continue (`AWAIT` / `REDRAW`). |
| `AwaitAsync(AsyncLlmRequest)` | Perform the LLM or image request off the session thread, then resume with the result. |
| `Quit` | End the session. |
| `StepLimitReached { steps }` | Runaway-script guard. |

Display changes reach the frontend as serializable `FrontendEvent` values (printed and cleared lines, title, colors, tooltip style, CBG, background images, HTML island, text box, sound).

## 5. Tauri Application

### 5.1 Session thread and IPC

All engine state lives on one dedicated `emuera-session` thread. `SessionHost` (`commands/`) queues jobs to it over a channel and catches panics there. `session/` (`AppSession`) holds the loaded game and builds the `SessionSnapshot` returned to the frontend. Commands are `#[tauri::command]` functions; progress and streaming use events (`llm-stream`, `llm-async-chunk`, `comfyui-progress`, `danbooru-progress`, `cpu-image-install-progress`, `updater-progress`, `erb-reloaded`, `menu-action`). Native menus are built in `lib.rs` in five languages.

A session *epoch* guards late results: replies produced for an earlier game session are discarded.

### 5.2 Backend modules (`apps/tauri/src-tauri/src`)

| Module | Responsibility |
|---|---|
| `commands/` | IPC command layer and `SessionHost` (including per-profile model fetch/test, scene Q&A, translation glossary, bookmark editing/history, and diagnostic context with related definitions). |
| `session/` | Game session, snapshots, input handling, `emuera://` asset handling, and diagnostic definition extraction. |
| `ai/` | `AiHub`: AI assist features, remote-send confirmation, traces (with prompt/completion tokens and `tok/s`), LLM circuit breaker, generated-image cache. |
| `cpu_image/` | CPU image engine: consented download with SHA-256 pinning, `sd-server` process (loopback only, low priority, stopped when idle), files under `<app_data>/cpu_image/`. |
| `ui_error.rs` | Structured, localizable errors, recovery actions, and UI language mapping. |
| `diag_analysis.rs` | Offline, deterministic ERB diagnostic analysis and quick fixes. |
| `diag_batch.rs` | Batch analysis for the quick-fix count badges. |
| `diag_patch.rs` | Verifies proposed edits against real sources, renders unified diffs, and composes diagnostic prompts with source excerpts and related definitions. |
| `patch_apply.rs` | Atomic patch application, backups under `<app_data>/patch_backups/`, undo, history, crash recovery. |
| `erb_reload.rs` | IPC types for `reload_erb`; the engine side is `emuera-runtime/src/hot_reload.rs`. |
| `editor_open.rs` | Opens `file:line` in an external editor. No shell is ever involved. |
| `updater.rs` | GitHub Releases check with SHA-256 verification; self-replacement on Windows x64. |
| `ui_state.rs` | Window geometry and zoom persistence (`ui_state.json`), clamped to connected monitors. |
| `sidecar.rs` | Story bookmarks (with revision history) and per-game translation glossaries under `<app_data>/ai_sidecars/`, outside the game folder. |
| `recent.rs` | Recent-games list and game-folder resolution for drag & drop. |
| `diag_report.rs` | Redacted crash logs (`<app_data>/logs/crash-*.log`) and clipboard diagnostic report export. |

### 5.3 `emuera://` asset protocol

Images and sounds are served by a custom URI scheme (`http://emuera.localhost/...` on Windows), registered in `lib.rs`:

| Path | Content |
|---|---|
| `/sprite/<name>` | Rendered resource sprite. |
| `/graphics/<id>` | `G*` offscreen graphics as PNG. |
| `/sound/<name>` | File from the game's `sound/` folder (no sub-folders or `..`). |
| `/comfy/<id>` | Generated image from the in-memory cache. |

Static sprites requested with the current `?v=` asset version are cached as `immutable`; everything dynamic is `no-store`. The CSP in `tauri.conf.json` limits image and media sources to the app and this scheme.

### 5.4 Frontend (`apps/tauri/frontend`)

Plain ES modules with no bundler and no npm dependencies. Dependencies such as `invoke`, timers and `document` are injected, so `node --test` covers the logic without a browser.

| Modules | Responsibility |
|---|---|
| `app.mjs`, `session-controller.mjs` | Entry point and DOM wiring; headless session controller. |
| `renderer.mjs`, `tooltip.mjs`, `sound.mjs`, `ui.mjs`, `macros.mjs` | Console rendering with off-screen chunk virtualization, tooltips, audio, shared helpers, key macros. |
| `ai-panel.mjs`, `comfy-panel.mjs`, `diag-explain.mjs`, `launcher-demo.mjs` | AI drawer, illustration tab, diagnostics (quick fixes, patch controls, `file:line` links), bundled-demo button. |
| `dialogs.mjs` and `dialogs-*.mjs` | Config, LLM, ComfyUI, debug, updater, patch-history and shared modal dialogs. |
| `i18n.mjs`, `i18n-{en,zh-cn,zh-tw,ko}.mjs` | Five-language UI keyed by the Japanese source text. |

## 6. Verification and Release

- CI (`.github/workflows/ci.yml`, Ubuntu and Windows): build, `clippy -D warnings`, workspace tests, frontend tests, Python script unit tests (`python -m unittest discover -s scripts -p "test_*.py"`), version consistency and a packaging dry run.
- Releases (`.github/workflows/release.yml`): `scripts/package-release.py` builds the Windows `.zip` and Linux `.tar.gz`.
- Manual gate before v0.2.0: [`STABILITY_CHECKLIST_V0_2_0.md`](STABILITY_CHECKLIST_V0_2_0.md).
