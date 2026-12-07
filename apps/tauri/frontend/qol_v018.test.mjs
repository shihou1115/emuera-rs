// qol_v018.test.mjs — v0.1.8 Wave 3 Track E: log search (regex, m / n 件, virtualization-friendly
// matching), パッチ適用履歴, external editor setting and zoom persistence.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { testDocument } from "./test-document.mjs";
import { bootDom } from "./app.mjs";
import {
  SEARCH_REGEX_INVALID, compileSearchMatcher, findLogMatches, findMatches, searchCountText,
} from "./ui.mjs";
import {
  PATCH_STATE_LABELS, createPatchHistoryModel, formatHistoryTime, showPatchHistoryDialog, sortHistoryEntries,
} from "./dialogs-patch-history.mjs";
import {
  EDITOR_PRESETS, createEditorSettingsModel, showConfigDialog, editorSettingsSection,
  editorTemplateForExecutable, inferEditorArgs, quoteEditorProgram, splitEditorTemplate,
} from "./dialogs-config.mjs";

// ------------------------------------------------------------------ helpers

const C = (r, g, b) => ({ r, g, b });
const textPart = (text) => ({
  Text: { text, style: { color: C(192, 192, 192), button_color: C(255, 255, 0), color_changed: false, font_style: 0, font_name: "" },
    color_changed: false, point_x: 0, width: 0, x_subpixel: 0, error: null },
});
const btn = (parts) => ({ parts, is_button: false, is_integer: false, input_int: 0, input_str: "", point_x: 0,
  point_x_locked: false, relative_point_x: 0, width: 0, x_subpixel: 0, generation: 0, title: null, err_pos: null });
const line = (text) => ({ line_no: 0, is_logical_line: true, is_temporary: false, align: "Left", aligned: false,
  buttons: [btn([textPart(text)])] });
function snapshot(over = {}) {
  return { loaded: true, game_dir: "g", save_dir: "s", debug_mode: false, title: "t", bg_color: C(0, 0, 0), fore_color: C(192, 192, 192),
    focus_color: C(255, 255, 0), font_name: "MS Gothic", font_size: 18, line_height: 19, window_x: 760, window_y: 480,
    use_mouse: true, use_menu: true, use_key_macro: true, use_debug_command: false, allow_long_input_by_mouse: false,
    scroll_height: 1, max_log: 5000, tooltip: null, lines: [], cbg: { layers: [], has_button_map: false }, anime_timer_ms: 0,
    asset_version: 3, asset_base_url: "http://emuera.localhost", pending_input: null, running: false, quit: false, error: null,
    warnings: [], epoch: 5, ...over };
}
const LOG = ["森に入った", "町へ戻った", "森の奥で HP 12 回復", "宿屋に泊まった"];
const flush = () => new Promise((resolve) => setImmediate(resolve));

async function boot(handlers = {}) {
  const doc = testDocument();
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  for (const [, tag, attrs] of html.matchAll(/<([a-z]+)\b([^<>]*)>/gi)) {
    const id = attrs.match(/\bid="([^"]+)"/)?.[1];
    const tab = attrs.match(/\bdata-ai-tab="([^"]+)"/)?.[1];
    if (!id && !tab) continue;
    const node = doc.createElement(tag);
    node.id = id;
    node.className = attrs.match(/\bclass="([^"]+)"/)?.[1] ?? "";
    node.hidden = /\shidden(?:\s|$)/.test(attrs);
    if (tab) node.dataset.aiTab = tab;
    (tab ? doc.getElementById("ai-drawer") : doc.body).append(node);
  }
  const calls = [];
  const keys = doc.createElement("window");
  const win = { document: doc, addEventListener: keys.addEventListener.bind(keys), setTimeout: () => 1, clearTimeout() {} };
  const app = bootDom({ window: win, invoke: async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_session_state") return snapshot({ lines: LOG.map(line) });
    return handlers[cmd]?.(args);
  } });
  await flush();
  return { ...app, calls, doc, keys, $: doc.getElementById };
}

const byClass = (root, name) => root.findAll((node) => node.classList.contains(name));
const buttonByText = (root, label) => {
  const button = root.findAll((node) => node.tagName === "BUTTON" && node.textContent === label).at(-1);
  assert.ok(button, label);
  return button;
};

// ------------------------------------------------------------------ search helpers

test("search matcher: plain substring, regex, invalid regex never throws, legacy findMatches", () => {
  assert.deepEqual(findMatches(LOG, "森"), [0, 2]);
  assert.deepEqual(findMatches(LOG, "hp"), [2], "plain search is case-insensitive");
  assert.deepEqual(findMatches(LOG, ""), []);
  assert.deepEqual(findMatches(LOG, "HP \\d+", { regex: true }), [2]);
  assert.deepEqual(findMatches(LOG, "^(町|宿)"), [], "plain mode does not interpret the pattern");
  assert.deepEqual(findMatches(LOG, "^(町|宿)", { regex: true }), [1, 3]);

  assert.deepEqual(compileSearchMatcher("(", { regex: true }), { test: null, error: SEARCH_REGEX_INVALID });
  assert.deepEqual(findLogMatches(LOG, "[a-", { regex: true }), { indices: [], error: SEARCH_REGEX_INVALID });
  assert.deepEqual(findLogMatches(LOG, "(", { regex: false }), { indices: [], error: null }, "plain mode accepts any text");
  assert.deepEqual(findMatches(LOG, "(", { regex: true }), []);

  // A renderer-like source: count + textAt, no array.
  const seen = [];
  const source = { count: LOG.length, textAt: (i) => { seen.push(i); return LOG[i]; } };
  assert.deepEqual(findLogMatches(source, "った").indices, [0, 1, 3]);
  assert.deepEqual(seen, [0, 1, 2, 3]);

  assert.equal(searchCountText(0, 1), "1 / 1 件");
  assert.equal(searchCountText(4, 12), "5 / 12 件");
  assert.equal(searchCountText(-1, 0), "0 件");
});

test("log search: regex toggle, m / n 件, Enter / Shift+Enter, invalid regex status, AI mode hides the toggle", async () => {
  const { keys, $ } = await boot();
  await keys.dispatch("keydown", { key: "f", ctrlKey: true });
  const rows = $("lines").children.flatMap((chunk) => chunk.children);
  assert.equal(rows.length, LOG.length);
  // Counting must use the renderer's plain text, never the (possibly detached) row DOM.
  for (const row of rows) Object.defineProperty(row, "textContent", { get() { throw new Error("row DOM read while searching"); } });

  const input = $("search-input");
  const regex = $("search-regex");
  assert.notEqual(regex["aria-pressed"], "true");
  input.value = "森";
  await input.dispatch("input");
  assert.equal($("search-count").textContent, "2 / 2 件", "starts from the newest match");
  assert.ok(rows[2].classList.contains("search-current"));
  assert.ok(rows[0].classList.contains("search-hit") && !rows[0].classList.contains("search-current"));
  assert.deepEqual(rows[2].scrolled, { block: "center" });

  await input.dispatch("keydown", { key: "Enter" }); // previous
  assert.equal($("search-count").textContent, "1 / 2 件");
  assert.ok(rows[0].classList.contains("search-current") && !rows[2].classList.contains("search-current"));
  await input.dispatch("keydown", { key: "Enter", shiftKey: true }); // next
  assert.equal($("search-count").textContent, "2 / 2 件");
  assert.ok(rows[2].classList.contains("search-current"));

  input.value = "^(町|宿)";
  await input.dispatch("input");
  assert.equal($("search-count").textContent, "0 件");
  assert.ok($("searchbar").classList.contains("no-hit"));

  await regex.click();
  assert.equal(regex["aria-pressed"], "true");
  assert.equal($("search-count").textContent, "2 / 2 件");
  assert.ok(rows[3].classList.contains("search-current") && rows[1].classList.contains("search-hit"));
  assert.ok(!rows[0].classList.contains("search-hit"), "old marks are cleared");
  await input.dispatch("keydown", { key: "Enter", shiftKey: true }); // wraps around
  assert.equal($("search-count").textContent, "1 / 2 件");
  assert.ok(rows[1].classList.contains("search-current"));

  input.value = "(町";
  await input.dispatch("input");
  assert.equal($("search-count").textContent, SEARCH_REGEX_INVALID);
  assert.ok($("searchbar").classList.contains("no-hit") && $("searchbar").classList.contains("regex-error"));
  assert.ok(!rows.some((row) => row.classList.contains("search-hit")));

  input.value = "";
  await input.dispatch("input");
  assert.equal($("search-count").textContent, "");
  assert.ok(!$("searchbar").classList.contains("regex-error") && !$("searchbar").classList.contains("no-hit"));

  await $("search-mode-ai").click();
  assert.equal(regex.hidden, true);
  assert.equal($("search-prev").hidden, true);
  await $("search-mode-exact").click();
  assert.equal(regex.hidden, false);
});

// ------------------------------------------------------------------ patch history

const entry = (id, created, state, extra = {}) => ({
  id, created_unix_ms: created, undone_unix_ms: null, origin: "quick_fix", label: `修正 ${id}`, state,
  files: [{ file: "ERB/SHOP.ERB", before_sha256: "a", after_sha256: "b", encoding: "legacy", line_ending: "crlf", edit_count: 2, first_line: 120 }],
  ...extra,
});
const HISTORY = {
  game_key: "k",
  entries: [
    entry("0000000000001-0001", 1000, "undone", { undone_unix_ms: 1500, origin: "manual" }),
    entry("0000000000003-0003", 3000, "applied", { origin: "llm_explanation" }),
    entry("0000000000002-0002", 2000, "conflicted"),
  ],
  undo_target: "0000000000003-0003",
};

test("patch history model: newest first, undo sends the epoch and entry id, errors become text", async () => {
  assert.deepEqual(sortHistoryEntries(HISTORY.entries).map((e) => e.state), ["applied", "conflicted", "undone"]);
  assert.equal(formatHistoryTime(0), "");
  assert.match(formatHistoryTime(Date.UTC(2026, 0, 2, 3, 4, 5)), /^2026\/01\/0\d \d\d:\d\d:05$/);
  const calls = [];
  let fail = null;
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "list_patch_history") return HISTORY;
    if (cmd === "undo_diagnostic_patch") {
      if (fail) throw fail;
      return { entry: { ...HISTORY.entries[1], state: "undone" }, reload_recommended: true, suggested_reload_mode: "differential", source_revision: 4 };
    }
    return undefined;
  };
  const model = createPatchHistoryModel({ invoke, getEpoch: () => 5 });
  await model.refresh();
  assert.deepEqual(calls[0], ["list_patch_history", { limit: 50 }]);
  assert.equal(model.undoTarget, "0000000000003-0003");
  assert.ok(model.canUndo(model.entries[0]) && !model.canUndo(model.entries[1]));

  const result = await model.undo("0000000000003-0003");
  assert.equal(result.suggested_reload_mode, "differential");
  assert.deepEqual(calls[1], ["undo_diagnostic_patch", { request: { epoch: 5, entry_id: "0000000000003-0003" } }]);
  assert.equal(calls[2][0], "list_patch_history", "refreshes after an undo");

  fail = { code: "patch.undo_conflict", message: { code: "patch.undo_conflict", params: ["ERB/SHOP.ERB"],
    fallback_ja: "適用後にファイルが変更されたため元に戻せません: ERB/SHOP.ERB" }, file: "ERB/SHOP.ERB", retryable: false };
  assert.equal(await model.undo(), null);
  assert.deepEqual(calls.at(-2), ["undo_diagnostic_patch", { request: { epoch: 5, entry_id: null } }]);
  assert.equal(model.error, "適用後にファイルが変更されたため元に戻せません: ERB/SHOP.ERB");

  const noGame = createPatchHistoryModel({ invoke: async () => { throw { code: "patch.no_game", message: { fallback_ja: "x" } }; }, getEpoch: () => null });
  await noGame.refresh();
  assert.equal(noGame.error, "ゲームが読み込まれていません");
  assert.deepEqual(noGame.entries, []);
  assert.equal(await noGame.undo("x"), null);

  const empty = createPatchHistoryModel({ invoke: async () => null, getEpoch: () => 1 });
  await empty.refresh();
  assert.deepEqual(empty.entries, []);
  assert.equal(empty.undoTarget, null);
});

test("patch history dialog: badges, clickable file:line, per-entry and latest undo, reload offer", async () => {
  const doc = testDocument();
  const calls = [];
  const opened = [];
  const reloads = [];
  let history = HISTORY;
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "list_patch_history") return history;
    if (cmd === "undo_diagnostic_patch") {
      history = { ...HISTORY, entries: HISTORY.entries.map((e) => (e.state === "applied" ? { ...e, state: "undone" } : e)), undo_target: null };
      return { entry: {}, reload_recommended: true, suggested_reload_mode: "full", source_revision: 2 };
    }
    return undefined;
  };
  const dialog = await showPatchHistoryDialog({
    doc, invoke, getEpoch: () => 9,
    onReload: (mode) => { reloads.push(mode); },
    onOpenLocation: (file, line) => opened.push([file, line]),
  });
  const items = byClass(doc.body, "patch-history-item");
  assert.deepEqual(items.map((li) => li.dataset.entryId), ["0000000000003-0003", "0000000000002-0002", "0000000000001-0001"]);
  assert.deepEqual(items.map((li) => byClass(li, "patch-state")[0].textContent),
    [PATCH_STATE_LABELS.applied, PATCH_STATE_LABELS.conflicted, PATCH_STATE_LABELS.undone]);
  assert.equal(byClass(items[0], "patch-history-origin")[0].textContent, "AI 解説");
  assert.equal(byClass(items[2], "patch-history-origin")[0].textContent, "手動");
  assert.equal(byClass(items[0], "patch-history-target")[0].textContent, "直近");
  // Only applied entries can be undone individually.
  assert.equal(byClass(items[0], "patch-history-undo").length, 1);
  assert.equal(byClass(items[1], "patch-history-undo").length, 0);

  const link = byClass(items[0], "diag-pos")[0];
  assert.equal(link.textContent, "ERB/SHOP.ERB:120");
  assert.deepEqual({ file: link.dataset.file, line: link.dataset.line }, { file: "ERB/SHOP.ERB", line: "120" });
  await link.click();
  assert.deepEqual(opened, [["ERB/SHOP.ERB", 120]]);

  const latest = doc.getElementById("patch-history-undo-latest");
  assert.equal(latest.disabled, false);
  await latest.click();
  assert.deepEqual(calls.find(([cmd]) => cmd === "undo_diagnostic_patch")[1], { request: { epoch: 9, entry_id: null } });
  assert.equal(byClass(doc.body, "patch-history-status")[0].textContent, "元に戻しました");
  assert.equal(doc.getElementById("patch-history-undo-latest").disabled, true, "nothing left to undo");
  const reloadBox = byClass(doc.body, "patch-history-reload")[0];
  assert.equal(reloadBox.hidden, false);
  await buttonByText(reloadBox, "再読込").click();
  assert.deepEqual(reloads, ["full"]);
  assert.equal(reloadBox.hidden, true);

  // An undo error (structured IpcError) is shown and the list stays usable.
  history = HISTORY;
  await dialog.refresh();
  const failing = async (cmd) => {
    if (cmd === "undo_diagnostic_patch") throw { code: "patch.undo_conflict", message: { fallback_ja: "適用後にファイルが変更されたため元に戻せません: ERB/SHOP.ERB" } };
    return HISTORY;
  };
  const doc2 = testDocument();
  await showPatchHistoryDialog({ doc: doc2, invoke: failing, getEpoch: () => 9 });
  await byClass(doc2.body, "patch-history-undo")[0].click();
  const status = byClass(doc2.body, "patch-history-status")[0];
  assert.equal(status.textContent, "適用後にファイルが変更されたため元に戻せません: ERB/SHOP.ERB");
  assert.ok(status.classList.contains("error"));
  assert.equal(byClass(doc2.body, "patch-history-item").length, 3);
  dialog.close();
  assert.equal(byClass(doc.body, "patch-history-item").length, 0);
});

test("app: パッチ履歴 opens the dialog, reload toasts its message, erb-reloaded refreshes the open dialog", async () => {
  const report = { outcome: "differential", swapped_functions: ["SHOP"], fallback_reason: null };
  const { ctrl, calls, doc, $ } = await boot({
    list_patch_history: () => HISTORY,
    undo_diagnostic_patch: () => ({ entry: {}, reload_recommended: true, suggested_reload_mode: "differential", source_revision: 1 }),
    reload_erb: () => ({ snapshot: snapshot({ lines: LOG.map(line) }), report }),
  });
  assert.ok($("diag-history"), "#diag-history exists in index.html");
  await $("diag-history").click();
  await flush();
  const listCalls = () => calls.filter(([cmd]) => cmd === "list_patch_history").length;
  assert.equal(listCalls(), 1);
  assert.equal(byClass(doc.body, "patch-history-item").length, 3);

  await byClass(doc.body, "patch-history-undo")[0].click();
  await flush();
  assert.deepEqual(calls.find(([cmd]) => cmd === "undo_diagnostic_patch")[1].request, { epoch: 5, entry_id: "0000000000003-0003" });
  await buttonByText(byClass(doc.body, "patch-history-reload")[0], "再読込").click();
  await flush();
  assert.deepEqual(calls.find(([cmd]) => cmd === "reload_erb")[1], { mode: "differential" });
  assert.equal($("status").textContent, "ERB を差分再読込しました（1 関数を更新）");

  const before = listCalls();
  ctrl.onErbReloaded(report);
  await flush();
  assert.equal(listCalls(), before + 1, "an open dialog refreshes on erb-reloaded");

  // Clicking the button again while open refreshes instead of stacking a second dialog.
  await $("diag-history").click();
  await flush();
  assert.equal(byClass(doc.body, "patch-history-modal").length, 1);
  byClass(doc.body, "patch-history-modal")[0].findAll((n) => n.tagName === "BUTTON" && n.textContent === "×")[0].click();
  const afterClose = listCalls();
  ctrl.onErbReloaded(report);
  await flush();
  assert.equal(listCalls(), afterClose, "a closed dialog is not refreshed");
});

test("app: the delegated 再読込 button (diag panel) toasts the reload result", async () => {
  const report = { outcome: "no_changes", fallback_reason: null };
  let clickHandler;
  const doc = testDocument();
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  for (const [, tag, attrs] of html.matchAll(/<([a-z]+)\b([^<>]*)>/gi)) {
    const id = attrs.match(/\bid="([^"]+)"/)?.[1];
    const tab = attrs.match(/\bdata-ai-tab="([^"]+)"/)?.[1];
    if (!id && !tab) continue;
    const node = doc.createElement(tag);
    node.id = id;
    node.className = attrs.match(/\bclass="([^"]+)"/)?.[1] ?? "";
    if (tab) node.dataset.aiTab = tab;
    (tab ? doc.getElementById("ai-drawer") : doc.body).append(node);
  }
  doc.addEventListener = (type, fn) => { if (type === "click") clickHandler = fn; };
  const keys = doc.createElement("window");
  const calls = [];
  bootDom({ window: { document: doc, addEventListener: keys.addEventListener.bind(keys), setTimeout: () => 1, clearTimeout() {} },
    invoke: async (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === "get_session_state") return snapshot({ lines: LOG.map(line) });
      if (cmd === "reload_erb") return { snapshot: snapshot({ lines: LOG.map(line) }), report };
      return undefined;
    } });
  await flush();
  const button = doc.createElement("button");
  button.dataset.diagAction = "reload";
  button.dataset.reloadMode = "full";
  clickHandler({ target: button });
  await flush();
  assert.deepEqual(calls.find(([cmd]) => cmd === "reload_erb")[1], { mode: "full" });
  assert.equal(doc.getElementById("status").textContent, "変更されたファイルはありません");
});

// ------------------------------------------------------------------ zoom persistence

test("zoom: restored from get_ui_state, saved through save_ui_state, tolerant of an old backend", async () => {
  const saved = [];
  const { actions, $, calls } = await boot({
    get_ui_state: () => ({ x: 10, y: 20, width: 900, height: 700, maximized: false, zoom: 1.5 }),
    save_ui_state: (args) => { saved.push(args); return { zoom: args.state.zoom }; },
  });
  assert.ok(calls.some(([cmd]) => cmd === "get_ui_state"));
  assert.equal($("stage").style.zoom, "1.5");
  assert.deepEqual(saved, [], "restoring does not write the file back");
  actions["zoom-in"]();
  assert.equal($("stage").style.zoom, "1.75");
  assert.deepEqual(saved, [{ state: { zoom: 1.75 } }]);
  actions["zoom-reset"]();
  assert.deepEqual(saved.at(-1), { state: { zoom: 1 } });

  // Unmocked commands resolve to undefined; a rejecting backend is ignored too.
  const old = await boot({ get_ui_state: () => { throw new Error("unknown command"); }, save_ui_state: () => Promise.reject(new Error("unknown")) });
  assert.equal(old.$("stage").style.zoom, "1");
  old.actions["zoom-out"]();
  await flush();
  assert.equal(old.$("stage").style.zoom, "0.9");
  const bad = await boot({ get_ui_state: () => ({ zoom: "big" }) });
  assert.equal(bad.$("stage").style.zoom, "1");
});

// ------------------------------------------------------------------ external editor setting

const CONFIG_HANDLERS = { get_config: () => ({ config: {}, defaults: {}, fixed_keys: [] }) };

test("editor settings model: load, save (empty = OS default), structured validation errors", async () => {
  const calls = [];
  let reject = null;
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_editor_settings") return { command_template: 'code -g "{file}:{line}"' };
    if (cmd === "save_editor_settings") {
      if (reject) throw reject;
      return { command_template: args.settings.command_template };
    }
    return undefined;
  };
  const model = await createEditorSettingsModel(invoke).load();
  assert.equal(model.available, true);
  assert.equal(model.template, 'code -g "{file}:{line}"');
  assert.equal(await model.save("  "), true);
  assert.deepEqual(calls.at(-1), ["save_editor_settings", { settings: { command_template: null } }]);
  assert.equal(model.saved, "");
  reject = { code: "editor.shell_forbidden", message: { code: "editor.shell_forbidden", params: ["cmd"],
    fallback_ja: "シェルやスクリプト実行環境はエディタとして指定できません: cmd" }, retryable: false };
  assert.equal(await model.save("cmd /c x {file}"), false);
  assert.equal(model.error, "シェルやスクリプト実行環境はエディタとして指定できません: cmd");

  const missing = await createEditorSettingsModel(async () => { throw new Error("unknown command get_editor_settings"); }).load();
  assert.equal(missing.available, false);
  assert.match(missing.error, /unknown command/);
});

test("config dialog: 外部エディタ tab with presets, save and inline errors; opens without the editor commands", async () => {
  const presetsOk = EDITOR_PRESETS.every((p) => !p.template || (!/^\S*\{/.test(p.template) && /\{file\}/.test(p.template)));
  assert.ok(presetsOk, "templates start with a program and pass {file}");
  assert.deepEqual(EDITOR_PRESETS.map((p) => p.id), ["os", "vscode", "cursor", "sakura"]);

  const doc = testDocument();
  const calls = [];
  let reject = null;
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_editor_settings") return { command_template: null };
    if (cmd === "save_editor_settings") {
      if (reject) throw reject;
      return { command_template: args.settings.command_template };
    }
    return CONFIG_HANDLERS[cmd]?.(args);
  };
  await showConfigDialog({ doc, invoke });
  const input = doc.getElementById("cfg-editor-template");
  assert.ok(input, "#cfg-editor-template");
  assert.equal(input.value, "");
  assert.ok(doc.body.findAll((n) => n.textContent === "外部エディタ" && n.classList.contains("tab")).length === 1);
  const presetButton = (id) => doc.body.findAll((n) => n.dataset.preset === id)[0];
  await presetButton("vscode").click();
  assert.equal(input.value, EDITOR_PRESETS[1].template);
  await doc.getElementById("cfg-editor-save").click();
  assert.deepEqual(calls.at(-1), ["save_editor_settings", { settings: { command_template: 'code -g "{file}:{line}:{column}"' } }]);
  const status = byClass(doc.body, "cfg-editor-status")[0];
  assert.equal(status.textContent, "エディタ設定を保存しました");

  reject = { code: "editor.program_not_found", message: { fallback_ja: "エディタのプログラムが見つかりません: sakura" } };
  await presetButton("sakura").click();
  await doc.getElementById("cfg-editor-save").click();
  assert.equal(status.textContent, "エディタのプログラムが見つかりません: sakura");
  assert.ok(status.classList.contains("error") && input.classList.contains("invalid"));
  await doc.getElementById("cfg-editor-reset").click();
  assert.equal(input.value, 'code -g "{file}:{line}:{column}"', "reset restores the last saved template");
  await presetButton("os").click();
  assert.equal(input.value, "");

  // An older backend (mock without the editor commands) still opens the dialog.
  const doc2 = testDocument();
  const res = await showConfigDialog({ doc: doc2, invoke: async (cmd, args) => CONFIG_HANDLERS[cmd]?.(args) });
  assert.ok(res.modal);
  assert.equal(doc2.getElementById("cfg-editor-template").value, "");
  const doc3 = testDocument();
  await showConfigDialog({ doc: doc3, invoke: async (cmd, args) => {
    if (cmd === "get_editor_settings") throw new Error("unknown command");
    return CONFIG_HANDLERS[cmd]?.(args);
  } });
  assert.ok(byClass(doc3.body, "cfg-editor-status")[0].classList.contains("error"));
});

test("editor template helpers quote program paths and tokenize like editor_open.rs", () => {
  assert.equal(quoteEditorProgram("C:\\Tools\\code.exe"), "C:\\Tools\\code.exe");
  assert.equal(quoteEditorProgram("C:\\Program Files\\Microsoft VS Code\\Code.exe"), '"C:\\Program Files\\Microsoft VS Code\\Code.exe"');
  assert.equal(quoteEditorProgram('/opt/we"ird/ed'), '"/opt/we""ird/ed"');
  assert.deepEqual(splitEditorTemplate('"C:\\Program Files\\ed.exe"  -n{line} "{file}"'), { program: "C:\\Program Files\\ed.exe", args: '-n{line} "{file}"' });
  assert.deepEqual(splitEditorTemplate('"/opt/we""ird/ed" {file}'), { program: '/opt/we"ird/ed', args: "{file}" });
  assert.deepEqual(splitEditorTemplate("  code  "), { program: "code", args: "" });
  assert.deepEqual(splitEditorTemplate(""), { program: "", args: "" });
  assert.equal(inferEditorArgs("C:\\Program Files\\sakura\\sakura.exe"), '-Y={line} -X={column} "{file}"');
  assert.equal(inferEditorArgs("C:\\Users\\me\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe"), '-g "{file}:{line}:{column}"');
  assert.equal(inferEditorArgs("C:\\x\\bin\\code.cmd"), '-g "{file}:{line}:{column}"');
  assert.equal(inferEditorArgs("/usr/bin/cursor"), '-g "{file}:{line}:{column}"');
  assert.equal(inferEditorArgs("/usr/bin/gedit"), '"{file}"');
});

test("picking an editor executable keeps the player's own arguments and infers preset ones", () => {
  const vscode = "C:\\Program Files\\Microsoft VS Code\\Code.exe";
  // Empty or preset arguments are replaced by the inferred preset.
  assert.equal(editorTemplateForExecutable(vscode, ""), `"${vscode}" -g "{file}:{line}:{column}"`);
  assert.equal(editorTemplateForExecutable("D:\\sakura\\sakura.exe", 'code -g "{file}:{line}:{column}"'),
    'D:\\sakura\\sakura.exe -Y={line} -X={column} "{file}"');
  assert.equal(editorTemplateForExecutable("/usr/bin/kate", 'sakura -Y={line} -X={column}   "{file}"'), '/usr/bin/kate "{file}"');
  assert.equal(editorTemplateForExecutable("/usr/bin/code", "gedit \"{file}\""), '/usr/bin/code -g "{file}:{line}:{column}"');
  // Custom arguments survive a program change.
  assert.equal(editorTemplateForExecutable("C:\\Tools\\Notepad++\\notepad++.exe", 'npp -n{line} "{file}"'),
    'C:\\Tools\\Notepad++\\notepad++.exe -n{line} "{file}"');
  assert.equal(editorTemplateForExecutable("C:\\My Tools\\ed.exe", '"C:\\Old Tools\\ed.exe" --goto {file}:{line}'),
    '"C:\\My Tools\\ed.exe" --goto {file}:{line}');
});

test("config dialog Browse button fills the template from pick_editor_executable", async () => {
  const doc = testDocument();
  const calls = [];
  let picked = "C:\\Program Files\\Microsoft VS Code\\Code.exe";
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_editor_settings") return { command_template: null };
    if (cmd === "pick_editor_executable") {
      if (picked instanceof Error) throw picked;
      return picked;
    }
    return CONFIG_HANDLERS[cmd]?.(args);
  };
  const { editor } = await showConfigDialog({ doc, invoke });
  const browse = doc.getElementById("cfg-editor-browse");
  const input = doc.getElementById("cfg-editor-template");
  assert.ok(browse, "#cfg-editor-browse");
  assert.equal(browse.textContent, "参照…");
  assert.equal(browse.hidden, false);
  await browse.click();
  assert.deepEqual(calls.at(-1), ["pick_editor_executable", {}]);
  assert.equal(input.value, '"C:\\Program Files\\Microsoft VS Code\\Code.exe" -g "{file}:{line}:{column}"');
  assert.equal(editor.model.template, input.value);
  // Cancelling the picker leaves the template alone.
  picked = null;
  await browse.click();
  assert.equal(input.value, '"C:\\Program Files\\Microsoft VS Code\\Code.exe" -g "{file}:{line}:{column}"');
  // A picker failure is shown inline.
  picked = new Error("dialog failed");
  await browse.click();
  const status = byClass(doc.body, "cfg-editor-status")[0];
  assert.ok(status.classList.contains("error"));
  assert.equal(browse.disabled, false);
});

test("editorSettingsSection works without invoke (model picker) and hides Browse with no picker", async () => {
  const model = { template: "", saved: "", available: true, error: "", save: async () => true };
  const bare = editorSettingsSection(testDocument(), model);
  assert.equal(bare.browse.hidden, true);
  const withPicker = editorSettingsSection(testDocument(), { ...model, pickExecutable: async () => "/usr/bin/code" });
  assert.equal(withPicker.browse.hidden, false);
  await withPicker.browse.click();
  assert.equal(withPicker.input.value, '/usr/bin/code -g "{file}:{line}:{column}"');
  const viaModel = await createEditorSettingsModel(async (cmd) => (cmd === "pick_editor_executable" ? "/bin/ed" : { command_template: "" })).load();
  assert.equal(await viaModel.pickExecutable(), "/bin/ed");
});

test("config dialog renders Copy diagnostic report button only when onCopyDiagReport is given", async () => {
  const doc1 = testDocument();
  await showConfigDialog({ doc: doc1, invoke: async (cmd, args) => CONFIG_HANDLERS[cmd]?.(args) });
  assert.equal(doc1.getElementById("cfg-copy-diag-report"), undefined);

  let copied = 0;
  const doc2 = testDocument();
  await showConfigDialog({
    doc: doc2,
    invoke: async (cmd, args) => CONFIG_HANDLERS[cmd]?.(args),
    onCopyDiagReport: () => { copied++; },
  });
  const btn = doc2.getElementById("cfg-copy-diag-report");
  assert.ok(btn, "#cfg-copy-diag-report");
  assert.equal(btn.textContent, "診断レポートをコピー");
  await btn.click();
  assert.equal(copied, 1);
});
