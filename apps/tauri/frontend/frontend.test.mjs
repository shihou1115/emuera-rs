import { testDocument } from "./test-document.mjs";
import test from "node:test";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

import {
  createConsoleState, applyFrontendEvents, spriteAssetUrl, graphicsAssetUrl, cbgLayerGeometry,
  cbgLayerUrls, splitCbgLayers, cbgButtonTooltip, imagePartGeometry, shapePartGeometry, extractPlainLog, fontStyleCss,
  stateFromSnapshot, buttonInputText, rgbCss, createLineRenderer,
} from "./renderer.mjs";
import {
  resolveMacroKey, InputHistory, createMacroController, emptyMacroData, MAX_GROUP, MAX_FKEY,
} from "./macros.mjs";
import {
  CONFIG_FIELDS, CONFIG_TABS, createConfigModel, createDebugModel, createClipboardModel, coerceFieldValue,
  colorToHex, hexToColor, fieldMatches, LLM_PRESETS, DEFAULT_COMFYUI_CONFIG, createLlmModel, showDebugDialog, showMacroDialog, createUpdateModel, showUpdateDialog,
  danbooruSection,
} from "./dialogs.mjs";
import {
  diagnosticsFrom, errorDiagnostic, diagnosticsSummary, diagnosticsText, formatPosition, waitChip,
  resolveAppShortcut, stepZoom, clampZoom, ZOOM_STEPS, findMatches, relativeTime, MAX_DIAGNOSTICS,
} from "./ui.mjs";
import {
  createSessionController, detectInvoke, PRIMITIVE_KIND_MOUSE, PRIMITIVE_KIND_WHEEL, PRIMITIVE_KIND_KEY,
  MOUSE_BUTTON_MASK, keyModifiersMask, bootDom, llmStatusView,
} from "./app.mjs";

test("llmStatusView: hidden when disabled, labels per state", () => {
  assert.equal(llmStatusView({ state: "disabled" }), null);
  assert.equal(llmStatusView(null), null);
  assert.equal(llmStatusView({ state: "online", endpoint: "http://localhost:1234/v1", model: "m", elapsed_ms: 5 }).label, "LLM 接続中");
  assert.match(llmStatusView({ state: "model_missing", endpoint: "e", model: "qwen" }).detail, /qwen/);
  assert.equal(llmStatusView({ state: "offline", endpoint: "e", error: "refused" }).label, "LLM オフライン");
  assert.match(llmStatusView({ state: "offline", endpoint: "e", error: "refused" }).detail, /refused/);
  assert.equal(llmStatusView({ state: "remote", endpoint: "https://api" }).label, "LLM 外部");
});

// ------------------------------------------------------------------ helpers

const C = (r, g, b) => ({ r, g, b });
const textPart = (text, extra = {}) => ({
  Text: { text, style: { color: C(192, 192, 192), button_color: C(255, 255, 0), color_changed: false, font_style: 0, font_name: "" },
    color_changed: false, point_x: 0, width: 0, x_subpixel: 0, error: null, ...extra },
});
const btn = (parts, extra = {}) => ({ parts, is_button: false, is_integer: false, input_int: 0, input_str: "", point_x: 0,
  point_x_locked: false, relative_point_x: 0, width: 0, x_subpixel: 0, generation: 0, title: null, err_pos: null, ...extra });
const line = (text, extra = {}) => ({ line_no: 0, is_logical_line: true, is_temporary: false, align: "Left", aligned: false,
  buttons: [btn([textPart(text)])], ...extra });
const plain = (st) => extractPlainLog(st.lines);

function fakeTimers() {
  let now = 0, seq = 1;
  const q = new Map();
  return {
    setTimeout(fn, ms) { const id = seq++; q.set(id, { at: now + ms, fn, every: null }); return id; },
    clearTimeout(id) { q.delete(id); },
    setInterval(fn, ms) { const id = seq++; q.set(id, { at: now + ms, fn, every: ms }); return id; },
    clearInterval(id) { q.delete(id); },
    now: () => now,
    pending: () => q.size,
    async advance(ms) {
      const end = now + ms;
      for (;;) {
        let best = null;
        for (const [id, t] of q) if (t.at <= end && (!best || t.at < best[1].at)) best = [id, t];
        if (!best) break;
        const [id, t] = best;
        now = Math.max(now, t.at);
        if (t.every) t.at += t.every; else q.delete(id);
        t.fn();
        await flush();
      }
      now = end;
    },
  };
}
const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };

function batch(over = {}) {
  return { events: [], pending_input: null, await_ms: null, step_limit_reached: false, quit: false, rejected: false,
    error: null, asset_version: 0, anime_timer_ms: null, ...over };
}
const req = (over = {}) => ({ id: 1, input_type: "IntValue", need_value: true, one_input: false, stop_messkip: false,
  timelimit: -1, display_time: false, has_def_value: false, def_int_value: 0, def_str_value: "", time_up_mes: "", ...over });
function snapshot(over = {}) {
  return { loaded: true, game_dir: "g", save_dir: "s", debug_mode: false, title: "t", bg_color: C(0, 0, 0), fore_color: C(192, 192, 192),
    focus_color: C(255, 255, 0), font_name: "MS Gothic", font_size: 18, line_height: 19, text_drawing_mode: "TEXTRENDERER", window_x: 760, window_y: 480,
    use_mouse: true, use_menu: true, use_key_macro: true, use_debug_command: false, allow_long_input_by_mouse: false,
    scroll_height: 1, max_log: 5000, tooltip: null, lines: [], cbg: { layers: [], has_button_map: false }, anime_timer_ms: 0,
    asset_version: 3, asset_base_url: "http://emuera.localhost", pending_input: null, running: false, quit: false, error: null,
    warnings: [], ...over };
}
function mockInvoke(handlers = {}) {
  const calls = [];
  const fn = async (cmd, args) => {
    calls.push({ cmd, args });
    const h = handlers[cmd];
    if (h === undefined) throw new Error(`unmocked ${cmd}`);
    return typeof h === "function" ? h(args, calls) : h;
  };
  fn.calls = calls;
  fn.of = (cmd) => calls.filter((c) => c.cmd === cmd).map((c) => c.args);
  return fn;
}
function makeController(handlers, snap = snapshot()) {
  const timers = fakeTimers();
  const invoke = mockInvoke({ get_session_state: snap, ...handlers });
  const ctrl = createSessionController({ invoke, timers });
  return { ctrl, invoke, timers };
}

// ------------------------------------------------------------------ renderer: events

test("applyFrontendEvents: PrintLines / SetTitle / SetBgColor / SetTooltipStyle / SetAnimeTimer / UpdateCbg", () => {
  const s0 = createConsoleState();
  const tip = { fore_color: C(1, 2, 3), back_color: C(4, 5, 6), delay_ms: 100, duration_ms: 900 };
  const cbg = { layers: [{ zdepth: 1 }], has_button_map: true };
  const s1 = applyFrontendEvents(s0, [
    { PrintLines: [line("a"), line("b")] }, { SetTitle: "T" }, { SetBgColor: C(9, 9, 9) },
    { SetTooltipStyle: tip }, { SetAnimeTimer: 40 }, { UpdateCbg: cbg }, { DebugPrint: "x" }, { DebugPrint: "y" },
  ], 100);
  assert.equal(plain(s1), "a\nb");
  assert.equal(s1.title, "T");
  assert.deepEqual(s1.bgColor, C(9, 9, 9));
  assert.deepEqual(s1.tooltip, tip);
  assert.equal(s1.animeTimerMs, 40);
  assert.equal(s1.cbg, cbg);
  assert.equal(s1.debugLog, "xy");
  assert.equal(s0.lines.length, 0, "input state untouched");
  const s2 = applyFrontendEvents(s1, ["DebugClear"], 100);
  assert.equal(s2.debugLog, "");
});

test("applyFrontendEvents: ReuseLastLine replaces the last row (or appends when empty)", () => {
  let s = applyFrontendEvents(createConsoleState(), [{ PrintLines: [line("a"), line("tmp", { is_temporary: true })] }], 10);
  s = applyFrontendEvents(s, [{ ReuseLastLine: line("tmp2", { is_temporary: true }) }], 10);
  assert.equal(plain(s), "a\ntmp2");
  s = applyFrontendEvents(createConsoleState(), [{ ReuseLastLine: line("only") }], 10);
  assert.equal(plain(s), "only");
});

test("applyFrontendEvents: ClearLines removes logical lines with wrapped continuations; ClearDisplay empties", () => {
  const rows = [line("L1"), line("L2a"), line("L2b", { is_logical_line: false }), line("L3a"), line("L3b", { is_logical_line: false })];
  let s = applyFrontendEvents(createConsoleState(), [{ PrintLines: rows }], 0);
  assert.equal(plain(s), "L1\nL2aL2b\nL3aL3b");
  s = applyFrontendEvents(s, [{ ClearLines: 1 }], 0);
  assert.equal(plain(s), "L1\nL2aL2b");
  s = applyFrontendEvents(s, [{ ClearLines: 5 }], 0);
  assert.equal(s.lines.length, 0);
  s = applyFrontendEvents(applyFrontendEvents(s, [{ PrintLines: rows }], 0), ["ClearDisplay"], 0);
  assert.equal(s.lines.length, 0);
});

test("applyFrontendEvents keeps rows independent and caps after logical clears", () => {
  const retained = line("retained");
  const s = applyFrontendEvents(createConsoleState(), [{ PrintLines: [line("old"), retained] }]);
  Object.freeze(s.lines);
  const unchanged = applyFrontendEvents(s, [{ SetTitle: "new" }, { PrintLines: [] }], 2);
  assert.notEqual(unchanged, s);
  assert.notEqual(unchanged.lines, s.lines);
  assert.deepEqual(unchanged.lines, s.lines);

  const last = line("last");
  const next = applyFrontendEvents(s, [
    { PrintLines: [line("temporary"), line("wrap", { is_logical_line: false })] },
    { ClearLines: 1 },
    { PrintLines: [line("replaced")] },
    { ReuseLastLine: last },
  ], 2);
  assert.deepEqual(next.lines, [retained, last]);
  assert.equal(next.lines[0], retained);
  assert.equal(s.lines.length, 2);
  assert.deepEqual(applyFrontendEvents(s, ["ClearDisplay", { ReuseLastLine: last }], 2).lines, [last]);
});

test("applyFrontendEvents: maxLog caps retained rows (keeps newest)", () => {
  const rows = Array.from({ length: 10 }, (_, i) => line(`r${i}`));
  const s = applyFrontendEvents(createConsoleState(), [{ PrintLines: rows }], 4);
  assert.equal(s.lines.length, 4);
  assert.equal(plain(s), "r6\nr7\nr8\nr9");
  const s2 = applyFrontendEvents(s, [{ PrintLines: [line("r10")] }], 4);
  assert.equal(plain(s2), "r7\nr8\nr9\nr10");
});

test("stateFromSnapshot / helpers", () => {
  const st = stateFromSnapshot(snapshot({ lines: [line("x")], title: "Ti", anime_timer_ms: 30 }));
  assert.equal(plain(st), "x");
  assert.equal(st.title, "Ti");
  assert.equal(st.animeTimerMs, 30);
  assert.equal(rgbCss(C(1, 2, 3)), "rgb(1, 2, 3)");
  assert.equal(buttonInputText({ is_integer: true, input_int: 42, input_str: "x" }), "42");
  assert.equal(buttonInputText({ is_integer: false, input_int: 0, input_str: "abc" }), "abc");
  assert.deepEqual(fontStyleCss(1 | 2 | 4 | 8), { "font-weight": "bold", "font-style": "italic", "text-decoration": "underline line-through" });
  assert.deepEqual(fontStyleCss(0, undefined, 15), { "font-size": "15px" });
});

// ------------------------------------------------------------------ renderer: URLs & geometry

test("asset URLs: sprite (Japanese name + tick) and graphics (CbgLayerKind serde schema)", () => {
  const base = "http://emuera.localhost";
  assert.equal(spriteAssetUrl(base, "立ち絵 A/1", 1234, 7),
    `${base}/sprite/${encodeURIComponent("立ち絵 A/1")}?t=1234&v=7`);
  assert.equal(spriteAssetUrl(base, "立ち絵", 0, 0), `${base}/sprite/%E7%AB%8B%E3%81%A1%E7%B5%B5?t=0&v=0`);
  assert.equal(graphicsAssetUrl("emuera://localhost", 12, 5), "emuera://localhost/graphics/12?v=5");
  // Real Rust serde output from CbgLayerKind
  assert.deepEqual(cbgLayerUrls({ kind: { Sprite: { name: "ス", button_name: null } } }, base, 5, 1),
    { normal: `${base}/sprite/${encodeURIComponent("ス")}?t=5&v=1`, hover: null });
  assert.equal(cbgLayerUrls({ kind: { Graphics: { id: 3 } } }, base, 5, 1).normal, `${base}/graphics/3?v=1`);
  const b = cbgLayerUrls({ kind: { Sprite: { name: "n", button_name: "h" } } }, base, 9, 2);
  assert.equal(b.normal, `${base}/sprite/n?t=9&v=2`);
  assert.equal(b.hover, `${base}/sprite/h?t=9&v=2`);
  const cbg = { layers: [{ is_button: true, button_value: 7, tooltip: "ヘルプ" }] };
  assert.equal(cbgButtonTooltip(cbg, 7), "ヘルプ");
  assert.equal(cbgButtonTooltip(cbg, 8), null);
  assert.equal(cbgButtonTooltip(cbg, 0), null);
});

test("CBG geometry: bottom-left anchored with dest_base_pos and clientHeight", () => {
  const layer = { x: 10, y: 4, dest_base_pos: [5, -2], width: 100, height: 60, zdepth: 3 };
  const g = cbgLayerGeometry(layer, 480);
  assert.equal(g.left, 15);                 // x + dx
  assert.equal(g.top, 480 - 60 + 4 + -2);   // clientHeight - h + y + dy
  assert.equal(g.bottom, -(4 - 2));
  assert.equal(cbgLayerGeometry({ x: 0, y: 0, dest_base_pos: [0, 0], width: 2, height: 1 }, 100).top, 99);
  const { background, foreground } = splitCbgLayers({ layers: [{ zdepth: 1 }, { zdepth: -1 }, { zdepth: 5 }] });
  assert.deepEqual(background.map((l) => l.zdepth), [5, 1]);
  assert.deepEqual(foreground.map((l) => l.zdepth), [-1]);
});

test("ImagePart negative dest_w/dest_h become scaleX/scaleY(-1); ShapePart geometry", () => {
  // positive
  assert.deepEqual(imagePartGeometry({ dest_x: 0, dest_y: 3, dest_w: 18, dest_h: 18 }),
    { left: 0, top: 3, width: 18, height: 18, transform: "", flipX: false, flipY: false });
  // negative width: parts.rs sets dest_x = |w|
  const gx = imagePartGeometry({ dest_x: 27, dest_y: 0, dest_w: -27, dest_h: 18 });
  assert.equal(gx.left, 0); assert.equal(gx.width, 27); assert.equal(gx.transform, "scale(-1, 1)"); assert.ok(gx.flipX);
  // negative height: dest_y = top + |h|
  const gy = imagePartGeometry({ dest_x: 0, dest_y: 18, dest_w: 18, dest_h: -18 });
  assert.equal(gy.top, 0); assert.equal(gy.height, 18); assert.equal(gy.transform, "scale(1, -1)");
  const gb = imagePartGeometry({ dest_x: 10, dest_y: 10, dest_w: -10, dest_h: -10 });
  assert.equal(gb.transform, "scale(-1, -1)");
  assert.deepEqual(shapePartGeometry({ kind: "Space", width: 40 }, 19), { kind: "Space", width: 40, height: 19 });
  assert.deepEqual(shapePartGeometry({ kind: "Rect", width: 50, rect_x: 1, rect_y: 2, rect_w: 30, rect_h: 8 }, 19).rect, { x: 1, y: 2, w: 30, h: 8 });
  assert.equal(shapePartGeometry({ kind: "Error", width: 5, alt_text: "<shape>" }, 19).alt, "<shape>");
});

test("extractPlainLog: missing image shows alt text, shape error alt text, wrapped rows joined", () => {
  const l = line("", { buttons: [btn([
    textPart("A"),
    { Image: { missing: true, alt_text: "<img src='x'>" } },
    { Image: { missing: false, alt_text: "ok" } },
    { Shape: { kind: "Rect", alt_text: "r" } },
    { Shape: { kind: "Error", alt_text: "<bad>" } },
  ])] });
  assert.equal(extractPlainLog([l, line("tail", { is_logical_line: false }), line("next")]), "A<img src='x'><bad>tail\nnext");
});

test("createLineRenderer strips tabs in TEXTRENDERER mode and keeps tabs in GRAPHICS mode", () => {
  const doc = testDocument();
  const container = doc.createElement("div");
  container.ownerDocument = doc;
  const renderer = createLineRenderer(container, {
    doc, assetBaseUrl: "http://assets", assetVersion: 1, lineHeight: 16, fontSize: 16,
    textDrawingMode: "TEXTRENDERER",
  });
  const rows = [line(" \t\t\t\t[M]")];
  renderer.render(rows);
  assert.equal(renderer.rows()[0].textContent, " [M]");
  renderer.render(rows, { textDrawingMode: "GRAPHICS" });
  assert.equal(renderer.rows()[0].textContent, " \t\t\t\t[M]");
});

// ------------------------------------------------------------------ macros

const key = (code, extra = {}) => ({ code, key: code, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...extra });
const macroCtx = (extra = {}) => ({ waitingPrimitive: false, useKeyMacro: true, inputText: "hello", selectionEmpty: true,
  activeGroup: 2, macros: Array.from({ length: 10 }, (_, g) => Array.from({ length: 12 }, (_, f) => `g${g}f${f}`)), ...extra });

test("macros: F1..F12 fill input from active group", () => {
  for (let f = 1; f <= 12; f++) {
    assert.deepEqual(resolveMacroKey(key(`F${f}`), macroCtx()), { type: "fill", text: `g2f${f - 1}` });
  }
  assert.equal(MAX_GROUP, 10); assert.equal(MAX_FKEY, 12);
  assert.equal(resolveMacroKey(key("F13"), macroCtx()), null);
});

test("macros: Shift+F1..F12 save current input; empty input is a no-op; disabled when use_key_macro=false", () => {
  for (let f = 1; f <= 12; f++) {
    assert.deepEqual(resolveMacroKey(key(`F${f}`, { shiftKey: true }), macroCtx()), { type: "save", fkey: f - 1, text: "hello" });
  }
  assert.deepEqual(resolveMacroKey(key("F1", { shiftKey: true }), macroCtx({ inputText: "" })), { type: "noop" });
  assert.equal(resolveMacroKey(key("F1"), macroCtx({ useKeyMacro: false })), null);
});

test("macros: Ctrl+0..9 and Numpad0..9 switch group", () => {
  for (let g = 0; g <= 9; g++) {
    assert.deepEqual(resolveMacroKey(key(`Digit${g}`, { ctrlKey: true }), macroCtx()), { type: "group", group: g });
    assert.deepEqual(resolveMacroKey(key(`Numpad${g}`, { ctrlKey: true }), macroCtx()), { type: "group", group: g });
  }
  assert.equal(resolveMacroKey(key("Digit1"), macroCtx()), null, "no ctrl → no switch");
});

test("macros: Ctrl+B minimize, Ctrl+C / Ctrl+Insert clipboard only when selection empty", () => {
  assert.deepEqual(resolveMacroKey(key("KeyB", { key: "b", ctrlKey: true }), macroCtx()), { type: "minimize" });
  assert.deepEqual(resolveMacroKey(key("KeyC", { key: "c", ctrlKey: true }), macroCtx()), { type: "clipboard" });
  assert.deepEqual(resolveMacroKey(key("Insert", { key: "Insert", ctrlKey: true }), macroCtx()), { type: "clipboard" });
  assert.equal(resolveMacroKey(key("KeyC", { key: "c", ctrlKey: true }), macroCtx({ selectionEmpty: false })), null);
});

test("macros: INPUTMOUSEKEY (waitingPrimitive) bypasses every macro/clipboard shortcut", () => {
  const ctx = macroCtx({ waitingPrimitive: true });
  for (const ev of [key("F1"), key("F1", { shiftKey: true }), key("Digit3", { ctrlKey: true }),
    key("KeyC", { key: "c", ctrlKey: true }), key("KeyB", { key: "b", ctrlKey: true })]) {
    assert.equal(resolveMacroKey(ev, ctx), null);
  }
});

test("macro controller: set_macro / get_macros IPC and group switching", async () => {
  const data = emptyMacroData();
  const invoke = mockInvoke({
    get_macros: () => data,
    set_macro: ({ group, fkey, text }) => { data.macros[group][fkey] = text; return data; },
  });
  const m = createMacroController(invoke);
  await m.refresh();
  assert.ok(m.setActiveGroup(4));
  assert.equal(m.setActiveGroup(10), false);
  const a = await m.handleKey(key("F3", { shiftKey: true }), { waitingPrimitive: false, useKeyMacro: true, inputText: "ラベル", selectionEmpty: true });
  assert.equal(a.type, "save");
  assert.deepEqual(invoke.of("set_macro"), [{ group: 4, fkey: 2, text: "ラベル" }]);
  assert.equal(m.getMacro(2), "ラベル");
  const f = await m.handleKey(key("F3"), { waitingPrimitive: false, useKeyMacro: true, inputText: "", selectionEmpty: true });
  assert.deepEqual(f, { type: "fill", text: "ラベル" });
  await m.handleKey(key("Digit7", { ctrlKey: true }), { waitingPrimitive: false, useKeyMacro: true, inputText: "", selectionEmpty: true });
  assert.equal(m.activeGroup, 7);
});

test("InputHistory: ArrowUp/ArrowDown, 100-entry ring, duplicate handling", () => {
  const h = new InputHistory();
  assert.equal(h.movePrev(-1), null, "empty history: nothing to recall");
  for (let i = 0; i < 105; i++) h.push(`e${i}`);
  // newest first
  assert.deepEqual(h.movePrev(-1), { text: "e104", selectAll: true });
  assert.deepEqual(h.movePrev(-1), { text: "e103", selectAll: true });
  assert.deepEqual(h.movePrev(1), { text: "e104", selectAll: true });
  assert.deepEqual(h.movePrev(1), { text: "", selectAll: false }, "past the newest entry clears the box");
  // walk to the oldest retained entry: ring holds exactly 100
  let last = null, steps = 0;
  for (;;) { const r = h.movePrev(-1); if (!r) break; last = r.text; steps++; }
  assert.equal(steps, 100);
  assert.equal(last, "e5");
  assert.equal(h.prev.length, 100);
  // submitting the same text as the newest does not duplicate it
  const h2 = new InputHistory();
  h2.push("a"); h2.push("b");
  assert.equal(h2.movePrev(-1).text, "b");
  assert.equal(h2.movePrev(-1).text, "a");
  h2.push(""); // empty submit ignored
  assert.equal(h2.prev[99], "b");
});

// ------------------------------------------------------------------ session controller

test("startup: get_session_state seeds state, assets and theme data", async () => {
  const { ctrl, invoke } = makeController({}, snapshot({ lines: [line("hello")], asset_version: 9, asset_base_url: "emuera://localhost" }));
  await ctrl.init();
  assert.deepEqual(invoke.of("get_session_state"), [{}]);
  assert.equal(ctrl.state.assetVersion, 9);
  assert.equal(ctrl.state.assetBaseUrl, "emuera://localhost");
  assert.equal(plain(ctrl.state.console), "hello");
});

test("load_game / pick_game_dir flow", async () => {
  const { ctrl, invoke } = makeController({
    pick_game_dir: "E:\\game", load_game: snapshot({ game_dir: "E:\\game", lines: [line("loaded")] }),
  });
  await ctrl.pickAndLoad();
  assert.deepEqual(invoke.of("load_game"), [{ game_dir: "E:\\game" }]);
  assert.equal(plain(ctrl.state.console), "loaded");
  const { ctrl: c2, invoke: i2 } = makeController({ pick_game_dir: null });
  assert.equal(await c2.pickAndLoad(), null);
  assert.equal(i2.of("load_game").length, 0, "cancelled picker does not load");
  const { ctrl: c3, invoke: i3 } = makeController({ load_game: snapshot() });
  await c3.loadGame("D:\\g", "D:\\s", true);
  assert.deepEqual(i3.of("load_game"), [{ game_dir: "D:\\g", save_dir: "D:\\s", debug_mode: true }]);
});

test("IME guard: ONEINPUTS never auto-submits during composition; submits single char otherwise", async () => {
  const { ctrl, invoke } = makeController({ submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 5, input_type: "StrValue", one_input: true }) }));
  // composing (e.g. typing "あ" through IME) → no submit
  assert.equal(ctrl.onInputChanged("あ", { isComposing: true }), null);
  assert.equal(ctrl.onEnter("あ", { isComposing: true }), null, "Enter during composition is ignored");
  await flush();
  assert.equal(invoke.of("submit_text_input").length, 0);
  // composition ended → single char submitted
  await ctrl.onInputChanged("あい", { isComposing: false });
  assert.deepEqual(invoke.of("submit_text_input"), [{ text: "あ" }]);
  // non-IME ASCII
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 6, input_type: "StrValue", one_input: true }) }));
  await ctrl.onInputChanged("x", { isComposing: false });
  assert.deepEqual(invoke.of("submit_text_input")[1], { text: "x" });
});

test("non-one-input: typing never auto-submits; Enter submits full text; AnyKey auto-submits empty", async () => {
  const { ctrl, invoke } = makeController({ submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ input_type: "StrValue", one_input: false }) }));
  assert.equal(ctrl.onInputChanged("abc", { isComposing: false }), null);
  await ctrl.onEnter("abc");
  assert.deepEqual(invoke.of("submit_text_input"), [{ text: "abc" }]);
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 2, input_type: "AnyKey" }) }));
  assert.equal(ctrl.onInputChanged("z", { isComposing: true }), null);
  await ctrl.onInputChanged("z", { isComposing: false });
  assert.deepEqual(invoke.of("submit_text_input")[1], { text: "" });
});

test("ONEINPUT button click: long text only with allow_long_input_by_mouse; by_mouse flag set", async () => {
  const b = btn([textPart("[12] go")], { is_button: true, input_str: "12", is_integer: false });
  const run = async (allow) => {
    const { ctrl, invoke } = makeController({ submit_text_input: batch() });
    ctrl.applySnapshot(snapshot({ allow_long_input_by_mouse: allow, pending_input: req({ input_type: "StrValue", one_input: true }) }));
    await ctrl.onButtonClick(b);
    return invoke.of("submit_text_input")[0];
  };
  assert.deepEqual(await run(true), { text: "12", by_mouse: true });
  assert.deepEqual(await run(false), { text: "1", by_mouse: true });
  // integer button on a normal IntValue request
  const { ctrl, invoke } = makeController({ submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req() }));
  await ctrl.onButtonClick(btn([textPart("x")], { is_button: true, is_integer: true, input_int: 7 }), { rightHeld: true });
  assert.deepEqual(invoke.of("submit_text_input"), [{ text: "7", mes_skip: true, by_mouse: true }]);
});

test("button pressed during a TINPUT timeout step is replayed on the next request, not dropped", async () => {
  let release;
  const { ctrl, invoke } = makeController({
    submit_timeout: () => new Promise((r) => { release = () => r(batch({ pending_input: req({ id: 2, input_type: "StrValue", timelimit: 100 }) })); }),
    submit_text_input: batch(),
  });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 1, input_type: "StrValue", timelimit: 100 }) }));
  const timeout = ctrl.submitTimeout(1);
  await Promise.resolve();
  assert.equal(ctrl.state.busy, true);
  const b = btn([textPart("[Click or Hit Return key]")], { is_button: true, input_str: "1", is_integer: false });
  assert.equal(ctrl.onButtonClick(b), null, "deferred while busy");
  assert.equal(invoke.of("submit_text_input").length, 0);
  release();
  await timeout;
  for (let i = 0; i < 5; i++) await Promise.resolve();
  assert.deepEqual(invoke.of("submit_text_input"), [{ text: "1", by_mouse: true }]);
});

test("TINPUT timeout: submit_timeout dispatched after timelimit; countdown shown; cleared on input", async () => {
  const { ctrl, invoke, timers } = makeController({ submit_timeout: batch({ events: [{ PrintLines: [line("time up")] }] }), submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 77, input_type: "IntValue", timelimit: 3000, display_time: true }) }));
  assert.equal(ctrl.state.countdown.requestId, 77);
  assert.equal(ctrl.state.countdown.displayTime, true);
  await timers.advance(1000);
  assert.equal(Math.ceil(ctrl.state.countdown.remainingMs / 1000), 2);
  assert.equal(invoke.of("submit_timeout").length, 0);
  await timers.advance(2100);
  assert.deepEqual(invoke.of("submit_timeout"), [{ request_id: 77 }]);
  assert.equal(plain(ctrl.state.console), "time up");
  assert.equal(ctrl.state.countdown, null);

  // typing an answer clears the old timer — no stale timeout fires
  const t = makeController({ submit_timeout: batch(), submit_text_input: batch() });
  t.ctrl.applySnapshot(snapshot({ pending_input: req({ id: 8, timelimit: 5000 }) }));
  await t.ctrl.onEnter("1");
  await t.timers.advance(10000);
  assert.equal(t.invoke.of("submit_timeout").length, 0);
  assert.equal(t.timers.pending(), 0);

  // reboot/snapshot clears timers too
  const r = makeController({ submit_timeout: batch() });
  r.ctrl.applySnapshot(snapshot({ pending_input: req({ id: 9, timelimit: 4000, display_time: true }) }));
  r.ctrl.applySnapshot(snapshot());
  await r.timers.advance(10000);
  assert.equal(r.invoke.of("submit_timeout").length, 0);
});

test("rejected TINPUT keeps running timer intact without resetting (M7)", async () => {
  const { ctrl, invoke, timers } = makeController({
    submit_text_input: batch({ rejected: true, pending_input: req({ id: 3, timelimit: 2000 }) }),
    submit_timeout: batch(),
  });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 3, timelimit: 2000 }) }));
  await timers.advance(1500);
  await ctrl.onEnter("bad");
  await timers.advance(600);
  assert.equal(invoke.of("submit_timeout").length, 1, "original timer fired without reset after rejection");
});

test("await_ms continuation loop calls continue_run until pending input / quit", async () => {
  let n = 0;
  const { ctrl, invoke, timers } = makeController({
    continue_run: () => {
      n++;
      if (n === 1) return batch({ await_ms: 500 });
      if (n === 2) return batch({ step_limit_reached: true });
      return batch({ pending_input: req({ id: 4 }), events: [{ PrintLines: [line("done")] }] });
    },
    submit_text_input: batch({ await_ms: 250 }),
  });
  ctrl.applyBatch(batch({ await_ms: 300 }));
  await timers.advance(299);
  assert.equal(invoke.of("continue_run").length, 0);
  await timers.advance(2);
  assert.equal(invoke.of("continue_run").length, 1);
  await timers.advance(490);
  assert.equal(invoke.of("continue_run").length, 1);
  await timers.advance(15); // run #2 at t=800 (await_ms=500 respected), step_limit_reached → run #3 immediately
  assert.equal(invoke.of("continue_run").length, 3);
  assert.equal(ctrl.state.pending.id, 4);
  assert.equal(plain(ctrl.state.console), "done");
  await timers.advance(5000);
  assert.equal(invoke.of("continue_run").length, 3, "loop stops when input is pending");
  // quit stops everything
  ctrl.applyBatch(batch({ await_ms: 100, quit: true }));
  await timers.advance(1000);
  assert.equal(invoke.of("continue_run").length, 3);
  assert.equal(ctrl.state.quit, true);
});

test("running snapshot starts continue_run loop; SetAnimeTimer drives an interval tick", async () => {
  const ticks = [];
  const timers = fakeTimers();
  const invoke = mockInvoke({ continue_run: batch({ events: [{ SetAnimeTimer: 50 }], pending_input: req() }) });
  const ctrl = createSessionController({ invoke, timers, onChange: (c, what) => what === "tick" && ticks.push(c.tickMs) });
  ctrl.applySnapshot(snapshot({ running: true }));
  await timers.advance(1);
  assert.equal(invoke.of("continue_run").length, 1);
  assert.equal(ctrl.state.console.animeTimerMs, 50);
  await timers.advance(160);
  assert.equal(ticks.length, 3);
  ctrl.applyBatch(batch({ events: [{ SetAnimeTimer: 0 }], pending_input: req() }));
  await timers.advance(500);
  assert.equal(ticks.length, 3, "timer stopped");
  ctrl.dispose();
});

test("batch applies assets version, events, error and rejected notifications", async () => {
  const notes = [];
  const timers = fakeTimers();
  const invoke = mockInvoke({ submit_text_input: batch({ asset_version: 11, rejected: true, error: "boom", events: [{ PrintLines: [line("x")] }], pending_input: req({ id: 2 }) }) });
  const ctrl = createSessionController({ invoke, timers, onNotify: (n) => notes.push(n.kind) });
  ctrl.applySnapshot(snapshot({ pending_input: req() }));
  await ctrl.onEnter("1");
  assert.equal(ctrl.state.assetVersion, 11);
  assert.deepEqual(notes, ["rejected", "error"]);
  assert.equal(ctrl.state.error, "boom");
});

test("INPUTMOUSEKEY: keydown -> kind=3+mods, mousedown -> kind=1+MouseButtons, wheel -> kind=2 (H1)", async () => {
  const { ctrl, invoke } = makeController({ submit_primitive_input: batch(), submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ input_type: "PrimitiveMouseKey" }) }));
  assert.equal(ctrl.onEnter("x"), null, "Enter does not submit text during PrimitiveMouseKey");
  assert.equal(ctrl.onPrimitiveKey({ keyCode: 70, shiftKey: true, ctrlKey: false, altKey: true }), true);
  await flush();
  assert.deepEqual(invoke.of("submit_primitive_input")[0], { kind: PRIMITIVE_KIND_KEY, key_or_button: 70, modifiers: 0x50000 });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 2, input_type: "PrimitiveMouseKey" }) }));
  const r = ctrl.onConsoleMouseDown({ button: 0, x: 11, y: 22 }, { isBacklog: false });
  assert.equal(r.action, "primitive");
  await flush();
  assert.deepEqual(invoke.of("submit_primitive_input")[1], { kind: PRIMITIVE_KIND_MOUSE, key_or_button: MOUSE_BUTTON_MASK[0], x: 11, y: 22 });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 3, input_type: "PrimitiveMouseKey" }) }));
  assert.equal(ctrl.onConsoleWheel({ deltaY: -100, x: 15, y: 25 }), true);
  await flush();
  assert.deepEqual(invoke.of("submit_primitive_input")[2], { kind: PRIMITIVE_KIND_WHEEL, key_or_button: 120, x: 15, y: 25 });
  assert.equal(keyModifiersMask({ shiftKey: true, ctrlKey: true, altKey: false }), 0x30000);
  // not waiting → key ignored
  ctrl.applySnapshot(snapshot());
  assert.equal(ctrl.onPrimitiveKey({ keyCode: 13 }), false);
});

test("INPUTMOUSEKEY: mousedown forwards clicked int/str button metadata when present", async () => {
  const { ctrl, invoke } = makeController({ submit_primitive_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 1, input_type: "PrimitiveMouseKey" }) }));
  ctrl.onConsoleMouseDown({ button: 0, x: 5, y: 6 }, { button: { is_integer: true, input_int: 99 } });
  await flush();
  assert.deepEqual(invoke.of("submit_primitive_input")[0], {
    kind: PRIMITIVE_KIND_MOUSE, key_or_button: MOUSE_BUTTON_MASK[0], x: 5, y: 6, button_int: 99,
  });

  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 2, input_type: "PrimitiveMouseKey" }) }));
  ctrl.onConsoleMouseDown({ button: 0, x: 7, y: 8 }, { button: { is_integer: false, input_str: "CANCEL" } });
  await flush();
  assert.deepEqual(invoke.of("submit_primitive_input")[1], {
    kind: PRIMITIVE_KIND_MOUSE, key_or_button: MOUSE_BUTTON_MASK[0], x: 7, y: 8, button_str: "CANCEL",
  });

  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 3, input_type: "PrimitiveMouseKey" }) }));
  ctrl.onConsoleMouseDown({ button: 0, x: 9, y: 10 }, {});
  await flush();
  assert.deepEqual(invoke.of("submit_primitive_input")[2], {
    kind: PRIMITIVE_KIND_MOUSE, key_or_button: MOUSE_BUTTON_MASK[0], x: 9, y: 10,
  });
});

test("right click on EnterKey wait → mes_skip; left click → plain; backlog click snaps to bottom first", async () => {
  const { ctrl, invoke } = makeController({ submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ input_type: "EnterKey" }) }));
  let r = ctrl.onConsoleMouseDown({ button: 2, x: 0, y: 0 }, { isBacklog: true });
  assert.equal(r.snapToBottom, true);
  assert.equal(r.action, "none", "backlog click only snaps back");
  await flush();
  assert.equal(invoke.of("submit_text_input").length, 0);
  r = ctrl.onConsoleMouseDown({ button: 2, x: 0, y: 0 }, { isBacklog: false });
  assert.equal(r.action, "enter");
  await flush();
  assert.deepEqual(invoke.of("submit_text_input")[0], { text: "", mes_skip: true, by_mouse: true });
  assert.equal(ctrl.state.mesSkip, true);
  ctrl.state.mesSkip = false;
  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 2, input_type: "AnyKey" }) }));
  ctrl.onConsoleMouseDown({ button: 0, x: 0, y: 0 }, { isBacklog: false });
  await flush();
  assert.deepEqual(invoke.of("submit_text_input")[1], { text: "", by_mouse: true });
  // use_mouse=false disables everything
  ctrl.applySnapshot(snapshot({ use_mouse: false, pending_input: req({ id: 3, input_type: "EnterKey" }) }));
  assert.equal(ctrl.onConsoleMouseDown({ button: 0, x: 0, y: 0 }, {}).action, "none");
});

test("CBG button click submits cbg value; update_host_input queues keys without coalescing & throttles mouse", async () => {
  const { ctrl, invoke, timers } = makeController({ update_host_input: { cbg_hit: 5 }, submit_text_input: batch() });
  ctrl.applySnapshot(snapshot({ pending_input: req({ input_type: "IntValue" }) }));
  await ctrl.updateHostInput({ mouse_x: 1, mouse_y: 2, client_width: 760, client_height: 480 }, { immediate: true });
  assert.equal(ctrl.state.cbgHit, 5);
  assert.deepEqual(invoke.of("update_host_input")[0], { mouse_x: 1, mouse_y: 2, client_width: 760, client_height: 480 });
  // rapid key events within 50ms are queued sequentially and never coalesced
  ctrl.updateHostInput({ vk: 65, key_down: true });
  ctrl.updateHostInput({ vk: 65, key_down: false });
  ctrl.updateHostInput({ vk: 66, key_down: true });
  await flush();
  assert.deepEqual(invoke.of("update_host_input").slice(1, 4), [
    { vk: 65, key_down: true },
    { vk: 65, key_down: false },
    { vk: 66, key_down: true },
  ]);
  // two quick mouse calls are coalesced into one trailing call
  ctrl.updateHostInput({ mouse_x: 3 });
  ctrl.updateHostInput({ mouse_y: 4 });
  await timers.advance(60);
  assert.deepEqual(invoke.of("update_host_input")[4], { mouse_x: 3, mouse_y: 4 });
  ctrl.onConsoleMouseDown({ button: 0, x: 1, y: 2 }, {});
  await flush();
  assert.deepEqual(invoke.of("submit_text_input")[0], { text: "5", by_mouse: true });
});

test("menu actions IPC: goto_title / reboot_game / reload_erb / output_log / minimize_window / get_plain_log", async () => {
  const { ctrl, invoke } = makeController({
    goto_title: snapshot({ title: "A" }), reboot_game: snapshot({ title: "B" }), reload_erb: { snapshot: snapshot({ title: "C" }), report: { outcome: "full_reboot", fallback_reason: "requested" } },
    output_log: { saved_path: "E:\\log.txt" }, minimize_window: null, get_plain_log: "plain!",
  });
  await ctrl.gotoTitle(); assert.equal(ctrl.state.snapshot.title, "A");
  await ctrl.rebootGame(); assert.equal(ctrl.state.snapshot.title, "B");
  await ctrl.reloadErb(); assert.equal(ctrl.state.snapshot.title, "C");
  assert.deepEqual(await ctrl.outputLog(), { saved_path: "E:\\log.txt" });
  await ctrl.minimizeWindow();
  assert.deepEqual(invoke.of("output_log"), [{}]);
  assert.deepEqual(invoke.calls.map((c) => c.cmd), ["goto_title", "reboot_game", "reload_erb", "output_log", "minimize_window"]);
  const cm = createClipboardModel(invoke, async (t) => { cm.copied = t; });
  assert.equal(await cm.load(), "plain!");
  await cm.copy();
  assert.equal(cm.copied, "plain!");
});

test("detectInvoke: __TAURI_INTERNALS__ preferred, __TAURI__.core fallback, none → null", async () => {
  assert.equal(detectInvoke({}), null);
  const a = detectInvoke({ __TAURI_INTERNALS__: { invoke: async (c) => `i:${c}` } });
  assert.equal(await a("x"), "i:x");
  const b = detectInvoke({ __TAURI__: { core: { invoke: async (c) => `c:${c}` } } });
  assert.equal(await b("y"), "c:y");
});

// ------------------------------------------------------------------ ConfigDialog

const RUST_CONFIG_EDITABLE_KEYS = [
  "ignore_case", "use_rename_file", "use_replace_file", "use_mouse", "use_menu", "use_debug_command", "allow_multiple_instances",
  "auto_save", "use_key_macro", "sizable_window", "text_drawing_mode", "window_x", "window_y", "window_pos_x", "window_pos_y",
  "set_window_pos", "window_maximized", "max_log", "print_c_per_line", "print_c_length", "font_name", "font_size", "line_height",
  "fore_color", "back_color", "focus_color", "log_color", "fps", "skip_frame", "scroll_height", "infinite_loop_alert_time",
  "display_warning_level", "display_report", "reduce_argument_on_load", "ignore_uncalled_function", "function_not_found_warning",
  "function_not_called_warning", "change_master_name_if_debug", "button_wrap", "search_subdirectory", "sort_with_filename", "last_key",
  "save_data_nos", "warn_back_compatibility", "allow_function_overloading", "warn_function_overloading", "text_editor", "editor_type",
  "editor_argument", "warn_normal_function_overloading", "compati_error_line", "compati_callname", "use_save_folder", "compati_rand",
  "compati_function_noignore_case", "system_allow_full_space", "system_save_in_utf8", "compati_linefeed_as_1739", "use_language",
  "allow_long_input_by_mouse", "compati_call_event", "compati_sp_chara", "system_save_in_binary", "compati_func_arg_optional",
  "compati_func_arg_auto_convert", "system_ignore_triple_symbol", "times_not_rigorous_calculation", "system_no_target",
  "system_ignore_string_set", "forbid_update_check", "use_erd", "varsize_dim_config", "check_duplicate_identifier",
  "replace_continuation_br", "valid_extension", "zip_save_data",
];

function sampleConfig() {
  const cfg = {};
  for (const f of CONFIG_FIELDS) {
    cfg[f.key] = { bool: false, int: 1, string: "s", color: C(1, 2, 3), enum: f.options?.[0] }[f.type];
  }
  cfg.window_maximized = false; cfg.use_language = "Japanese";
  Object.assign(cfg, { ic_function: true, ic_variable: true, drawing_param_shape_position_shift: 0, drawable_width: 0, fixed_items: ["WindowMaximixed"] });
  return cfg;
}

test("ConfigDialog schema: 4 tabs, covers every editable Config field exactly once, code names match ConfigCode::code_name()", () => {
  assert.deepEqual(CONFIG_TABS.map((t) => t.title), ["環境 / 表示", "テキスト / 色", "システム / 解析", "互換オプション"]);
  const keys = CONFIG_FIELDS.map((f) => f.key);
  assert.equal(new Set(keys).size, keys.length, "no duplicates");
  assert.deepEqual([...keys].sort(), [...RUST_CONFIG_EDITABLE_KEYS].sort());
  const code = Object.fromEntries(CONFIG_FIELDS.map((f) => [f.key, f.code]));
  assert.equal(code.window_maximized, "WindowMaximixed");
  assert.equal(code.use_language, "useLanguage");
  assert.equal(code.fps, "FPS");
  assert.equal(code.compati_callname, "CompatiCALLNAME");
  assert.equal(code.system_save_in_utf8, "SystemSaveInUTF8");
  assert.equal(code.use_erd, "UseERD");
  assert.equal(code.varsize_dim_config, "VarsizeDimConfig");
  assert.equal(code.check_duplicate_identifier, "CheckDuplicateIdentifier");
  assert.equal(code.replace_continuation_br, "ReplaceContinuationBR");
  assert.equal(code.valid_extension, "ValidExtension");
  assert.equal(code.forbid_update_check, "ForbidUpdateCheck");
  assert.equal(code.zip_save_data, "ZipSaveData");
});

test("ConfigDialog model: fixed_keys fields are protected; save_config reboot true/false; derived fields pass through", async () => {
  const cfg = sampleConfig();
  const invoke = mockInvoke({
    get_config: { config: cfg, fixed_keys: ["WindowMaximixed", "useLanguage"] },
    save_config: snapshot({ title: "saved" }),
  });
  const m = createConfigModel(invoke);
  await m.load();
  const byKey = (k) => CONFIG_FIELDS.find((f) => f.key === k);
  assert.ok(m.isFixed(byKey("window_maximized")));
  assert.ok(m.isFixed(byKey("use_language")));
  assert.ok(!m.isFixed(byKey("max_log")));
  assert.equal(m.set("window_maximized", true), false, "locked by _fixed.config");
  assert.equal(m.set("use_language", "Korean"), false);
  assert.equal(m.get("window_maximized"), false);
  assert.ok(m.set("max_log", "1234"));
  assert.ok(m.set("font_name", "Meiryo"));
  assert.ok(m.set("fore_color", "#ff8000"));
  assert.ok(m.set("text_drawing_mode", "WinApi"));
  assert.equal(m.set("text_drawing_mode", "Nope"), false);
  assert.equal(m.set("max_log", "abc"), false);
  assert.equal(m.set("unknown_key", 1), false);
  assert.ok(m.dirty);

  await m.save(false);
  await m.save(true);
  const [a, b] = invoke.of("save_config");
  assert.equal(a.reboot, false);
  assert.equal(b.reboot, true);
  assert.equal(a.config.max_log, 1234);
  assert.equal(a.config.font_name, "Meiryo");
  assert.deepEqual(a.config.fore_color, C(255, 128, 0));
  assert.equal(a.config.text_drawing_mode, "WinApi");
  assert.equal(a.config.window_maximized, false);
  assert.equal(a.config.ic_function, true, "derived runtime fields preserved");
  assert.deepEqual(a.config.fixed_items, ["WindowMaximixed"]);
  assert.equal(cfg.max_log, 1, "original config object not mutated");
  m.reset();
  assert.equal(m.get("max_log"), 1);
});

test("config value coercion helpers", () => {
  const f = (k) => CONFIG_FIELDS.find((x) => x.key === k);
  assert.equal(coerceFieldValue(f("max_log"), " 42 "), 42);
  assert.equal(coerceFieldValue(f("max_log"), ""), undefined);
  assert.equal(coerceFieldValue(f("max_log"), "3.9"), 3);
  assert.equal(coerceFieldValue(f("use_mouse"), 1), true);
  assert.deepEqual(hexToColor("#0a0b0c"), C(10, 11, 12));
  assert.equal(hexToColor("zzz"), null);
  assert.equal(colorToHex(C(255, 0, 16)), "#ff0010");
});

// ------------------------------------------------------------------ DebugDialog

test("DebugDialog model: watch add/edit/delete, get_debug_state, run_debug_command, load/save watch list", async () => {
  const invoke = mockInvoke({
    get_debug_state: ({ watch_exprs }) => ({ enabled: true, watches: watch_exprs.map((e) => ({ expr: e, value: `v(${e})` })), trace: "TRACE", console_log: "LOG" }),
    run_debug_command: { ok: true, message: null, events: [], debug_console_log: "LOG\n> cmd" },
    load_watch_list: ["A", "B:1"],
    save_watch_list: true,
  });
  const d = createDebugModel(invoke);
  assert.ok(d.addWatch("FLAG:0"));
  assert.ok(d.addWatch("  NO  "));
  assert.equal(d.addWatch("   "), false);
  assert.ok(d.editWatch(1, "MONEY"));
  assert.equal(d.editWatch(9, "x"), false);
  await d.refresh();
  assert.deepEqual(invoke.of("get_debug_state"), [{ watch_exprs: ["FLAG:0", "MONEY"] }]);
  assert.deepEqual(d.watches, [{ expr: "FLAG:0", value: "v(FLAG:0)" }, { expr: "MONEY", value: "v(MONEY)" }]);
  assert.equal(d.enabled, true); assert.equal(d.trace, "TRACE"); assert.equal(d.consoleLog, "LOG");
  assert.ok(d.removeWatch(0));
  assert.deepEqual(d.watches.map((w) => w.expr), ["MONEY"]);
  const res = await d.runCommand("MONEY = 99");
  assert.deepEqual(invoke.of("run_debug_command"), [{ command: "MONEY = 99", output_debug_console: true }]);
  assert.equal(res.ok, true);
  assert.equal(d.consoleLog, "LOG\n> cmd");
  await d.loadWatchList();
  assert.deepEqual(d.watches.map((w) => w.expr), ["A", "B:1"]);
  assert.equal(await d.saveWatchList(), true);
  assert.deepEqual(invoke.of("save_watch_list"), [{ exprs: ["A", "B:1"] }]);
});

// ------------------------------------------------------------------ app chrome (ui.mjs, launcher, diagnostics)

const kev = (k, mods = {}) => ({ key: k, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods });

test("resolveAppShortcut: menu shortcuts, no clash with key macros, disabled during INPUTMOUSEKEY", () => {
  const C_ = { ctrlKey: true };
  assert.equal(resolveAppShortcut(kev("o", C_)), "open");
  assert.equal(resolveAppShortcut(kev("O", { ...C_, shiftKey: true })), null);
  assert.equal(resolveAppShortcut(kev("t", C_)), "title");
  assert.equal(resolveAppShortcut(kev("r", C_)), "reload");
  assert.equal(resolveAppShortcut(kev("R", { ...C_, shiftKey: true })), "reboot");
  assert.equal(resolveAppShortcut(kev("s", C_)), "savelog");
  assert.equal(resolveAppShortcut(kev("f", C_)), "search");
  assert.equal(resolveAppShortcut(kev(",", C_)), "config");
  assert.equal(resolveAppShortcut(kev("W", { ...C_, shiftKey: true })), "warnings");
  assert.equal(resolveAppShortcut(kev("w", C_)), null);
  assert.equal(resolveAppShortcut(kev("End", C_)), "latest");
  for (const k of ["+", "=", ";"]) assert.equal(resolveAppShortcut(kev(k, C_)), "zoom-in");
  assert.equal(resolveAppShortcut(kev("+", { ...C_, shiftKey: true })), "zoom-in", "Shift is needed for + on many layouts");
  assert.equal(resolveAppShortcut(kev("-", C_)), "zoom-out");
  // key-macro shortcuts stay with resolveMacroKey
  for (const k of ["0", "5", "9", "b", "c", "Insert", "F1"]) assert.equal(resolveAppShortcut(kev(k, C_)), null, k);
  assert.equal(resolveAppShortcut(kev("o")), null, "Ctrl is required");
  assert.equal(resolveAppShortcut(kev("o", { ...C_, altKey: true })), null, "AltGr / Alt combos are ignored");
  assert.equal(resolveAppShortcut(kev("o", C_), { waitingPrimitive: true }), null);
});

test("waitChip: describes what the game waits for", () => {
  assert.deepEqual(waitChip({ loaded: false }), { kind: "idle", text: "" });
  assert.equal(waitChip({ loaded: true, quit: true }).kind, "quit");
  assert.deepEqual(waitChip({ loaded: true, pending: null }), { kind: "run", text: "実行中" });
  assert.equal(waitChip({ loaded: true, pending: req(), busy: true }).kind, "run");
  assert.equal(waitChip({ loaded: true, pending: null, error: "x" }).kind, "error");
  assert.deepEqual(waitChip({ loaded: true, pending: req({ input_type: "EnterKey" }) }), { kind: "enter", text: "Enter で続行" });
  assert.equal(waitChip({ loaded: true, pending: req({ input_type: "IntValue", one_input: true }) }).text, "数値入力・1文字");
  assert.equal(waitChip({ loaded: true, pending: req({ input_type: "StrValue", timelimit: 3000 }) }).text, "文字列入力・時間制限");
  assert.equal(waitChip({ loaded: true, pending: req({ input_type: "PrimitiveMouseKey" }) }).kind, "mouse");
});

test("zoom steps clamp to the ladder; 0 resets", () => {
  assert.equal(stepZoom(1, 1), 1.1);
  assert.equal(stepZoom(1, -1), 0.9);
  assert.equal(stepZoom(1.2, 1), 1.25, "between steps snaps to the next one");
  assert.equal(stepZoom(ZOOM_STEPS.at(-1), 1), ZOOM_STEPS.at(-1));
  assert.equal(stepZoom(ZOOM_STEPS[0], -1), ZOOM_STEPS[0]);
  assert.equal(stepZoom(2, 0), 1);
  assert.equal(clampZoom("abc"), 1);
  assert.equal(clampZoom(9), ZOOM_STEPS.at(-1));
  assert.equal(clampZoom(0.1), ZOOM_STEPS[0]);
});

test("findMatches / relativeTime / formatPosition", () => {
  assert.deepEqual(findMatches(["Alpha", "beta", "ALPHABET", ""], "alpha"), [0, 2]);
  assert.deepEqual(findMatches(["a"], ""), []);
  const now = 1_700_000_000;
  assert.equal(relativeTime(0, now), "");
  assert.equal(relativeTime(now - 5, now), "たった今");
  assert.equal(relativeTime(now - 125, now), "2分前");
  assert.equal(relativeTime(now - 7200, now), "2時間前");
  assert.equal(relativeTime(now - 86400 * 3, now), "3日前");
  assert.match(relativeTime(now - 86400 * 90, now), /^\d{4}\/\d{2}\/\d{2}$/);
  assert.equal(formatPosition({ filename: "A.ERB", line_no: 12 }), "A.ERB:12");
  assert.equal(formatPosition({ filename: "A.ERB", line_no: 0 }), "A.ERB");
  assert.equal(formatPosition(null), "");
});

test("diagnostics helpers: mapping, summary and copy text", () => {
  const list = [
    ...diagnosticsFrom([{ message: "w", level: "Warn", position: { filename: "X.ERB", line_no: 3 } }, { message: "odd", level: "?" }], "load"),
    errorDiagnostic("boom"),
  ];
  assert.equal(list[1].level, "Warn", "unknown levels fall back to Warn");
  assert.deepEqual(diagnosticsSummary(list), { count: 3, errors: 1, warnings: 2, worst: "Error" });
  assert.deepEqual(diagnosticsSummary([]), { count: 0, errors: 0, warnings: 0, worst: null });
  assert.equal(diagnosticsText(list), "[警告] X.ERB:3 w\n[警告] odd\n[エラー] boom");
});

test("controller diagnostics: snapshot replaces, batches append new warnings and errors, rejected input is not logged", async () => {
  const notes = [];
  const timers = fakeTimers();
  const invoke = mockInvoke({
    get_session_state: snapshot({ warnings: [{ message: "load", level: "Warn", position: null }], pending_input: req() }),
    submit_text_input: (a) => (a.text === "bad"
      ? batch({ rejected: true, error: "数値を入力してください", pending_input: req() })
      : batch({ warnings: [{ message: "rt", level: "Warn", position: null }], error: "runtime boom", pending_input: req({ id: 2 }) })),
  });
  const ctrl = createSessionController({ invoke, timers, onNotify: (n) => notes.push(n) });
  await ctrl.init();
  assert.deepEqual(ctrl.state.diagnostics.map((d) => d.message), ["load"]);
  await ctrl.submitText("bad");
  assert.equal(ctrl.state.diagnostics.length, 1, "rejected input feedback is not a diagnostic");
  await ctrl.submitText("1");
  assert.deepEqual(ctrl.state.diagnostics.map((d) => [d.level, d.message, d.source]),
    [["Warn", "load", "load"], ["Warn", "rt", "runtime"], ["Error", "runtime boom", "error"]]);
  assert.ok(notes.some((n) => n.kind === "diagnostics" && n.added === 2));
  ctrl.clearDiagnostics();
  assert.equal(ctrl.state.diagnostics.length, 0);
  ctrl.applySnapshot(snapshot({ warnings: [] }));
  assert.equal(ctrl.state.diagnostics.length, 0);
  const many = Array.from({ length: MAX_DIAGNOSTICS + 10 }, (_, i) => ({ message: `m${i}`, level: "Warn" }));
  ctrl.applyBatch(batch({ warnings: many }));
  assert.equal(ctrl.state.diagnostics.length, MAX_DIAGNOSTICS, "capped, newest kept");
  assert.equal(ctrl.state.diagnostics.at(-1).message, `m${MAX_DIAGNOSTICS + 9}`);
  ctrl.dispose();
});

test("controller launcher IPC: get_recent_games / remove_recent_game / resolve_game_dir", async () => {
  const entry = { path: "E:/g", title: "G", last_played: 1, exists: true };
  const { ctrl, invoke } = makeController({
    get_recent_games: [entry],
    remove_recent_game: [],
    resolve_game_dir: (a) => (a.path.endsWith("Emuera.exe") ? "E:/g" : null),
  });
  assert.deepEqual(await ctrl.loadRecent(), [entry]);
  assert.deepEqual(await ctrl.removeRecent("E:/g"), []);
  assert.deepEqual(invoke.of("remove_recent_game"), [{ path: "E:/g" }]);
  assert.equal(await ctrl.resolveDroppedDir("E:/g/Emuera.exe"), "E:/g");
  assert.equal(await ctrl.resolveDroppedDir("E:/x.txt"), null);
  const failing = makeController({ get_recent_games: () => { throw new Error("io"); } });
  assert.deepEqual(await failing.ctrl.loadRecent(), [], "launcher still renders when the list cannot be read");
});

test("ConfigDialog model: defaults, change tracking, reset to default (fixed fields untouched), search", async () => {
  const cfg = sampleConfig();
  const defaults = { ...sampleConfig(), max_log: 5000, fore_color: C(192, 192, 192), window_maximized: true };
  const invoke = mockInvoke({ get_config: { config: cfg, fixed_keys: ["WindowMaximixed"], defaults } });
  const m = createConfigModel(invoke);
  await m.load();
  assert.ok(m.hasDefaults);
  assert.equal(m.isChanged("max_log"), false);
  assert.ok(m.differsFromDefault("max_log"));
  assert.ok(m.set("max_log", "77"));
  assert.ok(m.isChanged("max_log"));
  assert.ok(m.resetToDefault("max_log"));
  assert.equal(m.get("max_log"), 5000);
  assert.equal(m.differsFromDefault("max_log"), false);
  assert.ok(m.set("fore_color", "#010203"));
  assert.ok(m.differsFromDefault("window_maximized"), "fixed field differs…");
  const changed = m.resetAllToDefault();
  assert.ok(changed.includes("fore_color"));
  assert.ok(!changed.includes("window_maximized"), "…but stays as _fixed.config set it");
  assert.equal(m.get("window_maximized"), cfg.window_maximized);
  assert.deepEqual(m.get("fore_color"), C(192, 192, 192));
  assert.equal(m.resetToDefault("window_maximized"), false);

  const noDefaults = createConfigModel(mockInvoke({ get_config: { config: sampleConfig(), fixed_keys: [] } }));
  await noDefaults.load();
  assert.equal(noDefaults.hasDefaults, false);
  assert.equal(noDefaults.differsFromDefault("max_log"), false);
  assert.equal(noDefaults.resetToDefault("max_log"), false);

  const f = (k) => CONFIG_FIELDS.find((x) => x.key === k);
  assert.ok(fieldMatches(f("max_log"), "履歴"), "label");
  assert.ok(fieldMatches(f("max_log"), "maxlog"), "code name, case-insensitive");
  assert.ok(fieldMatches(f("scroll_height"), "ホイール"), "description");
  assert.ok(!fieldMatches(f("max_log"), "フォント"));
  assert.ok(fieldMatches(f("max_log"), "  "), "blank query matches everything");
});

test("LlmDialog model: load, validation/coercion, presets, fetchModels, testConnection, save", async () => {
  const initial = {
    enabled: false, base_url: "http://localhost:1234/v1", api_key: "", model: "",
    reasoning_effort: "none", temperature: 0.7, max_tokens: 512, timeout_secs: 60, system_prompt: "",
  };
  const invoke = mockInvoke({
    get_llm_config: initial,
    list_llm_models: [{ id: "gemma4-12b-qat-uncensored-hauhaucs-balanced", owned_by: "organization_owner" }],
    test_llm_connection: (a) => ({
      ok: true, endpoint: a.config.base_url, model: a.config.model, reply: "接続OK",
      usage: { prompt_tokens: 10, completion_tokens: 2, total_tokens: 12 }, models_count: 1, elapsed_ms: 42, error: null,
    }),
    save_llm_config: (a) => a.config,
  });

  const m = createLlmModel(invoke);
  assert.equal(LLM_PRESETS.length, 6);
  assert.deepEqual(LLM_PRESETS.map((p) => p.id), ["lmstudio", "ollama", "llamacpp", "openai", "openrouter", "gemini"]);
  await m.load();
  assert.equal(m.dirty, false);

  assert.equal(m.set("temperature", "2.5"), false, "temperature out of range");
  assert.equal(m.set("max_tokens", "0"), false, "max_tokens < 1");
  assert.equal(m.set("timeout_secs", "0"), false, "timeout < 1");
  assert.equal(m.set("reasoning_effort", "invalid"), false);

  assert.ok(m.applyPreset("openai"));
  assert.equal(m.config.base_url, "https://api.openai.com/v1");
  assert.equal(m.config.reasoning_effort, null);
  assert.ok(m.set("api_key", "sk-secret"));
  assert.ok(m.applyPreset("openrouter"));
  assert.equal(m.config.base_url, "https://openrouter.ai/api/v1");
  assert.equal(m.config.api_key, "sk-secret", "remote preset preserves api_key");
  assert.ok(m.applyPreset("gemini"));
  assert.equal(m.config.base_url, "https://generativelanguage.googleapis.com/v1beta/openai");
  assert.equal(m.config.api_key, "sk-secret", "remote preset preserves api_key");
  assert.ok(m.applyPreset("ollama"));
  assert.equal(m.config.base_url, "http://localhost:11434/v1");
  assert.equal(m.config.api_key, "", "local preset clears cloud api_key");
  assert.ok(m.set("api_key", "sk-secret"));
  assert.ok(m.applyPreset("llamacpp"));
  assert.equal(m.config.base_url, "http://127.0.0.1:8080/v1");
  assert.equal(m.config.api_key, "", "local preset clears cloud api_key");
  assert.equal(m.config.reasoning_effort, "none");
  assert.ok(m.set("api_key", "sk-secret"));
  assert.ok(m.applyPreset("lmstudio"));
  assert.equal(m.config.base_url, "http://localhost:1234/v1");
  assert.equal(m.config.api_key, "", "local preset clears cloud api_key");
  assert.equal(m.config.reasoning_effort, "none");

  const models = await m.fetchModels();
  assert.equal(models.length, 1);
  assert.ok(m.set("model", models[0].id));
  assert.ok(m.set("enabled", true));
  assert.ok(m.set("temperature", ""));
  assert.equal(m.config.temperature, null);
  assert.ok(m.dirty);

  const testRes = await m.testConnection("  テスト  ");
  assert.ok(testRes.ok);
  assert.equal(testRes.reply, "接続OK");
  assert.equal(invoke.of("test_llm_connection")[0].prompt, "テスト");

  await m.save();
  assert.equal(m.dirty, false);
  assert.equal(invoke.of("save_llm_config")[0].config.enabled, true);

  assert.ok(m.set("model", "other"));
  m.reset();
  assert.equal(m.dirty, false);
  assert.equal(m.config.model, "gemma4-12b-qat-uncensored-hauhaucs-balanced");
});


test("AI helpers identify loopback endpoints and unsafe input modes", async () => {
  const { isLoopbackUrl, isUnsafeForAiAuto, LLM_PROFILE_KEYS, LLM_PROFILE_LABELS, nextRequestId } = await import("./ui.mjs");
  for (const url of ["http://localhost:1234/v1", "http://127.42.0.1", "http://[::1]:1234"]) {
    assert.equal(isLoopbackUrl(url), true, url);
  }
  for (const url of ["localhost", "http://x.localhost", "http://localhost.", "ftp://localhost", "https://127.example.com", "https://localhost.example.com", "https://localhost@remote.example", "http://[::2]"]) {
    assert.equal(isLoopbackUrl(url), false, url);
  }
  for (const pending of [null, req(), req({ timelimit: -1 })]) {
    assert.equal(isUnsafeForAiAuto(pending), false);
  }
  for (const pending of [req({ timelimit: 0 }), req({ timelimit: 100 }), req({ input_type: "PrimitiveMouseKey" }),
    req({ input_type: "EnterKey" }), req({ input_type: "AnyKey" }), req({ input_type: "Void" })]) {
    assert.equal(isUnsafeForAiAuto(pending), true);
  }
  assert.deepEqual(LLM_PROFILE_KEYS, ["fast_ui", "translate", "deep_debug", "structured_json", "image_prompt", "embedding", "story"]);
  assert.deepEqual(Object.keys(LLM_PROFILE_LABELS), LLM_PROFILE_KEYS);
  const first = nextRequestId("translate");
  const second = nextRequestId("translate");
  assert.match(first, /^translate-\d+-\d+$/);
  assert.equal(Number(second.split("-").at(-1)), Number(first.split("-").at(-1)) + 1);
});

test("LLM policy, profile overrides and remote connection opt-in preserve legacy settings", async () => {
  const initial = { enabled: true, base_url: "http://localhost:1234/v1" };
  const invoke = mockInvoke({
    get_llm_config: initial,
    save_llm_config: ({ config }) => config,
    list_llm_models: { ok: true, data: [{ id: "model" }] },
    test_llm_connection: { ok: true, data: { ok: true, reply: "ok" } },
  });
  const m = await createLlmModel(invoke).load();
  assert.deepEqual(m.config, initial);
  assert.equal(m.dirty, false);
  assert.equal(m.setProfileField("translate", "max_tokens", "128"), true);
  assert.equal(m.setProfileField("translate", "max_tokens", "1.5"), false);
  assert.equal(m.setProfileField("translate", "temperature", "2.1"), false);
  assert.equal(m.setProfileField("translate", "timeout_secs", "601"), false);
  assert.equal(m.setProfileField("translate", "reasoning_effort", "invalid"), false);
  assert.equal(m.setProfileField("invalid", "model", "test"), false);
  assert.equal(m.setProfileField("translate", "enabled", true), false);
  assert.equal(m.setProfileField("translate", "base_url", "invalid"), false);
  assert.equal(m.setProfileField("story", "base_url", "https://example.com/v1"), true);
  m.clearProfile("story");
  assert.deepEqual(m.config.profiles, { translate: { max_tokens: 128 } });
  m.setProfileField("translate", "max_tokens", "");
  assert.deepEqual(m.config, initial);
  assert.equal(m.dirty, false);
  m.setProfileField("embedding", "model", "embedder");
  assert.equal(m.clearProfile("embedding"), true);
  assert.equal(m.dirty, false);
  assert.equal(m.set("remote_policy", "invalid"), false);
  assert.equal(m.set("remote_policy", "confirm_remote"), true);
  assert.equal(m.set("mask_sensitive", false), true);
  m.setProfileField("translate", "model", "translator");
  await m.save();
  assert.equal(m.dirty, false);
  assert.equal(m.config.remote_policy, "confirm_remote");
  assert.equal(m.config.mask_sensitive, false);
  assert.deepEqual(m.config.profiles.translate, { model: "translator" });
  assert.deepEqual(await m.fetchModels(), [{ id: "model" }]);
  assert.equal(Object.hasOwn(invoke.of("list_llm_models")[0], "allow_remote"), false);
  assert.equal((await m.testConnection("確認", true)).reply, "ok");
  assert.equal(invoke.of("test_llm_connection")[0].allow_remote, true);
});

test("settings model retries a backend confirmation with its token and original draft", async () => {
  const draft = { base_url: "https://remote.example", enabled: true, remote_policy: "confirm_remote" };
  const needed = { endpoint: draft.base_url, preview: "テスト", confirm_token: "settings-token" };
  const invoke = mockInvoke({
    get_llm_config: draft,
    list_llm_models: (args) => args.confirm_token === needed.confirm_token
      ? { ok: true, data: [{ id: "model" }] } : { needs_confirmation: needed },
  });
  const model = await createLlmModel(invoke, async (confirmation) => {
    assert.deepEqual(confirmation, needed);
    model.set("base_url", "https://new.example");
    return true;
  }).load();
  assert.deepEqual(await model.fetchModels(), [{ id: "model" }]);
  assert.deepEqual(invoke.of("list_llm_models"), [
    { config: draft },
    { config: draft, allow_remote: true, confirm_token: "settings-token" },
  ]);
});

test("automatic subtitles require safe pending input, an enabled LLM and an authorized endpoint", async () => {
  const { canAutoSubtitle } = await import("./app.mjs");
  const state = { snapshot: { loaded: true }, pending: req() };
  const config = { enabled: true, base_url: "http://localhost:1234" };
  assert.equal(canAutoSubtitle(state, config), true);
  for (const pending of [null, req({ timelimit: 0 }), req({ input_type: "PrimitiveMouseKey" })]) {
    assert.equal(canAutoSubtitle({ ...state, pending }, config), false);
  }
  assert.equal(canAutoSubtitle({ ...state, busy: true }, config), false);
  assert.equal(canAutoSubtitle(state, { ...config, enabled: false }), false);
  const remote = { ...config, profiles: { translate: { base_url: "https://remote.example" } } };
  assert.equal(canAutoSubtitle(state, { ...remote, remote_policy: "confirm_remote" }), false);
  assert.equal(canAutoSubtitle(state, { ...remote, remote_policy: "allow_remote" }), true);
});

test("AI remote confirmation retries only after approval and respects cancellation", async () => {
  const { callWithRemoteConfirm } = await import("./app.mjs");
  const confirmation = { endpoint: "https://remote.example", preview: "masked", confirm_token: "token-1" };
  const args = (allow_remote, confirm_token) => ({ request_id: "test", allow_remote, confirm_token });
  const calls = [];
  const invoke = async (payload) => {
    calls.push(payload);
    return payload.allow_remote && payload.confirm_token === confirmation.confirm_token
      ? { ok: true } : { needs_confirmation: confirmation };
  };
  assert.deepEqual(await callWithRemoteConfirm(invoke, args, { confirmRemote: async (details) => {
    assert.deepEqual(details, confirmation);
    return true;
  } }), { ok: true });
  assert.deepEqual(calls, [args(false), args(true, "token-1")]);
  calls.length = 0;
  assert.equal(await callWithRemoteConfirm(invoke, args, { confirmRemote: async () => false }), null);
  const abort = new AbortController();
  assert.equal(await callWithRemoteConfirm(invoke, args, { signal: abort.signal, confirmRemote: async () => {
    abort.abort();
    return true;
  } }), null);
  assert.deepEqual(calls, [args(false), args(false)]);
});

test("line sprites release their source offscreen and dropped rows cannot reload it", () => {
  const doc = testDocument();
  let intersection;
  const observed = new Set();
  doc.defaultView = {
    IntersectionObserver: class {
      constructor(callback) { intersection = callback; }
      observe(img) { observed.add(img); }
      unobserve(img) { observed.delete(img); }
    },
  };
  const container = doc.createElement("div");
  container.ownerDocument = doc;
  const renderer = createLineRenderer(container, {
    doc, assetBaseUrl: "http://assets", assetVersion: 1, lineHeight: 19, tickMs: 0,
  });
  const spriteRow = line("sprite");
  spriteRow.buttons[0].parts = [{ Image: { resource_name: "face", width: 20, height: 20 } }];
  const lines = [spriteRow];
  renderer.render(lines);
  const [img] = observed;
  assert.ok(img);
  assert.equal(img.src, undefined);
  const show = (isIntersecting) => intersection([{ target: img, isIntersecting }]);
  show(true);
  assert.equal(img.src, "http://assets/sprite/face?t=0&v=1");
  show(false);
  renderer.updateTicks({ tickMs: 500 });
  assert.equal(img.src, undefined);
  show(true);
  assert.equal(img.src, "http://assets/sprite/face?t=500&v=1");
  renderer.render([]);
  assert.equal(observed.size, 0);
  assert.equal(container.children.length, 0);
  show(true);
  assert.equal(img.src, undefined);
});

function buttonByText(root, label) {
  const button = root.findAll((node) => node.tagName === "BUTTON" && node.textContent === label).at(-1);
  assert.ok(button, label);
  return button;
}

test("debug AI previews validated watches and adds them without executing debug commands", async () => {
  const calls = [];
  const doc = testDocument();
  const { model, modal } = showDebugDialog({ doc, invoke: async (cmd, args) => {
    calls.push([cmd, args]);
    return {};
  }, invokeAi: async (cmd, args) => {
    calls.push([cmd, args]);
    return { ok: true, data: { summary: "候補", suggestions: [
      { expr: "FLAG:0", label: "進行状況", reason: "条件分岐", valid: true, preview_value: 0 },
      { expr: "BAD", valid: false, validation_error: "未定義" },
    ] } };
  } });
  doc.getElementById("dbg-ai-goal").value = "条件を調べたい";
  await buttonByText(modal.body, "AI 提案").click();
  assert.deepEqual(calls.find(([cmd]) => cmd === "suggest_debug_watches")[1], { goal: "条件を調べたい", ui_lang: "ja" });
  assert.match(modal.body.textContent, /FLAG:0進行状況条件分岐0/);
  assert.match(modal.body.textContent, /無効: 未定義/);
  const buttons = modal.body.findAll((n) => n.tagName === "BUTTON" && n.textContent === "追加");
  const [valid, invalid] = buttons;
  assert.equal(invalid.disabled, true);
  invalid.click();
  assert.deepEqual(model.watches, []);
  await valid.click();
  assert.deepEqual(model.watches.map((w) => w.expr), ["FLAG:0"]);
  assert.deepEqual(calls.at(-1), ["get_debug_state", { watch_exprs: ["FLAG:0"] }]);
  assert.ok(!calls.some(([cmd]) => cmd === "run_debug_command"));
});

test("debug cause analysis and LLM traces render structured fields", async () => {
  const calls = [];
  const doc = testDocument();
  const { model, modal } = showDebugDialog({ doc, invoke: async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_llm_traces") return [{
      feature: "分析", profile: "deep_debug", model: "モデル", is_remote: true, elapsed_ms: 32,
      fallback_reason: "代替理由", error: "失敗理由", prompt_summary: "要約", raw_snippet: "<raw>",
      validated_snippet: "検証済み",
    }];
    if (cmd === "analyze_debug_trace") return { ok: true, data: {
      summary: "調査結果", hypotheses: [{ cause: "条件分岐", evidence: "記録の根拠", confidence: 0.8 }],
      cautions: ["要確認"], suggested_watches: [{ expr: "FLAG:1", valid: true, preview_value: 42 },
        { expr: "ERR", valid: false, validation_error: "無効な式" }],
    } };
    return {};
  } });
  model.addWatch("FLAG:0");
  await buttonByText(modal.body, "トレース").click();
  doc.getElementById("dbg-trace-question").value = "なぜ止まった？";
  await buttonByText(modal.body, "AI 原因分析").click();
  const [, args] = calls.find(([cmd]) => cmd === "analyze_debug_trace");
  assert.deepEqual({ ...args, request_id: undefined }, {
    question: "なぜ止まった？", watch_exprs: ["FLAG:0"], ui_lang: "ja", allow_remote: false, request_id: undefined,
  });
  assert.ok(args.request_id);
  assert.match(modal.body.textContent, /調査結果条件分岐確信度: 0.8記録の根拠要確認/);
  const [valid, invalid] = modal.body.findAll((n) => n.textContent === "ウォッチに追加" && n.tagName === "BUTTON");
  assert.equal(invalid.disabled, true);
  await valid.click();
  assert.deepEqual(model.watches.map((w) => w.expr), ["FLAG:0", "FLAG:1"]);
  await buttonByText(modal.body, "LLM トレース").click();
  await buttonByText(modal.body, "更新").click();
  assert.deepEqual(calls.filter(([cmd]) => cmd === "get_llm_traces"), [["get_llm_traces", {}], ["get_llm_traces", {}]]);
  for (const text of ["分析", "deep_debug", "モデル", "リモート", "32 ms", "代替理由", "失敗理由", "要約", "<raw>", "検証済み"]) {
    assert.ok(modal.body.textContent.includes(text), text);
  }
  assert.equal(modal.body.findAll((n) => n.tagName === "DETAILS").length, 1);
});

test("macro draft only writes the explicitly selected key", async () => {
  const doc = testDocument();
  const calls = [];
  const macros = { groups: [], activeGroup: 0, getMacro: () => "", setMacro: (...args) => calls.push(args) };
  const { modal } = showMacroDialog({ doc, macros, invokeAi: async (cmd, args) => {
    assert.equal(cmd, "draft_key_macro");
    assert.deepEqual(args, { goal: "二つの操作", ui_lang: "ja" });
    return { ok: true, data: { summary: "下書き", sequence: "1\\n2", explanation: "順に入力", cautions: ["順序を確認"] } };
  } });
  doc.getElementById("macro-ai-goal").value = "二つの操作";
  await buttonByText(modal.body, "AI 下書き").click();
  assert.ok(modal.body.textContent.includes("1\\n2順に入力順序を確認"));
  assert.deepEqual(calls, []);
  const [key] = modal.body.findAll((n) => n["aria-label"] === "反映先のキー");
  assert.deepEqual(key.children.map((n) => n.textContent), Array.from({ length: 12 }, (_, i) => `F${i + 1}`));
  key.value = "11";
  await buttonByText(modal.body, "キーに反映").click();
  assert.deepEqual(calls, [[11, "1\\n2"]]);
});

async function testBoot(handlers) {
  const doc = testDocument();
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const sourceTags = html.matchAll(/<([a-z]+)\b([^<>]*)>/gi);
  for (const [, tag, attrs] of sourceTags) {
    const id = attrs.match(/\bid="([^"]+)"/)?.[1];
    const tab = attrs.match(/\bdata-ai-tab="([^"]+)"/)?.[1];
    if (!id && !tab) continue;
    const node = doc.createElement(tag);
    node.id = id;
    node.className = attrs.match(/\bclass="([^"]+)"/)?.[1] ?? "";
    node.hidden = /\shidden(?:\s|$)/.test(attrs);
    node.disabled = /\sdisabled(?:\s|$)/.test(attrs);
    if (tab) node.dataset.aiTab = tab;
    (tab ? doc.getElementById("ai-drawer") : doc.body).append(node);
  }
  const calls = [];
  const keys = doc.createElement("window");
  const win = { document: doc, addEventListener: keys.addEventListener.bind(keys), setTimeout: () => 1, clearTimeout() {} };
  const app = bootDom({ window: win, invoke: async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_session_state") return snapshot({ lines: [line("森に入った"), line("町へ戻った")] });
    return handlers[cmd]?.(args);
  } });
  await new Promise((resolve) => setImmediate(resolve));
  return { ...app, calls, doc, keys, $: doc.getElementById };
}

test("console mouse buttons send VK edges with current coordinates and clear on blur", async () => {
  const { calls, keys, $ } = await testBoot();
  $("stage-frame").getBoundingClientRect = () => ({ left: 10, top: 20, width: 800, height: 600 });
  const down = (button) => $("console-viewport").dispatch("mousedown", { button, clientX: 52, clientY: 61 });
  await down(0);
  await keys.dispatch("mouseup", { button: 0 });
  await down(1);
  await down(2);
  await keys.dispatch("blur", {});
  await keys.dispatch("mouseup", { button: 2 });
  await new Promise((resolve) => setImmediate(resolve));
  const patches = calls.filter(([cmd]) => cmd === "update_host_input").map(([, p]) => p);
  assert.ok(patches.some(p => p.mouse_x === 42 && p.mouse_y === 41 && p.is_active));
  assert.deepEqual(patches.filter(p => p.vk != null).map(p => [p.vk, p.key_down]), [
    [1, true], [1, false], [4, true], [2, true], [4, false], [2, false],
  ]);
});

test("bootDom handles mousedown on #html-island buttons during PrimitiveMouseKey and background during EnterKey", async () => {
  const { ctrl, calls, $ } = await testBoot({
    submit_primitive_input: batch(),
    submit_text_input: batch(),
  });
  $("stage-frame").getBoundingClientRect = () => ({ left: 10, top: 20, width: 800, height: 600 });

  ctrl.applySnapshot(snapshot({
    pending_input: req({ id: 1, input_type: "PrimitiveMouseKey" }),
    html_island: [
      line("", { buttons: [btn([textPart("POPUP")], { is_button: true, is_integer: false, input_str: "POPUP_OK" })] }),
      line("", { buttons: [btn([textPart("NUM")], { is_button: true, is_integer: true, input_int: 42 })] }),
    ],
  }));
  const [strBtn, intBtn] = $("html-island").findAll((n) => n.classList.contains("btn"));
  assert.ok(strBtn && intBtn, "expected buttons rendered inside #html-island");
  const childSpan = strBtn.children[0];
  childSpan.closest = (sel) => (sel === ".btn" ? strBtn : null);
  await $("html-island").dispatch("mousedown", { button: 0, clientX: 30, clientY: 50, target: childSpan });
  await flush();
  assert.deepEqual(calls.find(([c]) => c === "submit_primitive_input")?.[1], {
    kind: PRIMITIVE_KIND_MOUSE, key_or_button: MOUSE_BUTTON_MASK[0], x: 20, y: 30, button_str: "POPUP_OK",
  });

  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 2, input_type: "PrimitiveMouseKey" }) }));
  intBtn.closest = (sel) => (sel === ".btn" ? intBtn : null);
  await $("html-island").dispatch("mousedown", { button: 0, clientX: 35, clientY: 55, target: intBtn });
  await flush();
  const primCalls = calls.filter(([c]) => c === "submit_primitive_input").map(([, args]) => args);
  assert.deepEqual(primCalls[1], {
    kind: PRIMITIVE_KIND_MOUSE, key_or_button: MOUSE_BUTTON_MASK[0], x: 25, y: 35, button_int: 42,
  });

  ctrl.applySnapshot(snapshot({ pending_input: req({ id: 3, input_type: "EnterKey" }) }));
  await $("html-island").dispatch("mousedown", { button: 0, clientX: 40, clientY: 60, target: $("html-island") });
  await flush();
  assert.deepEqual(calls.find(([c]) => c === "submit_text_input")?.[1], { text: "", by_mouse: true });
});

test("bootDom syncs zoom-scaled client rect vars and client size on load and zoom", async () => {
  const { ctrl, calls, doc, $, runAction } = await testBoot({
    get_ui_state: () => ({}),
    save_ui_state: () => ({}),
  });
  const vars = {};
  doc.documentElement.style.setProperty = (k, v) => { vars[k] = v; };
  const rect = { left: 0, top: 6, width: 880, height: 480, bottom: 486 };
  $("stage-frame").getBoundingClientRect = () => rect;
  $("console-viewport").getBoundingClientRect = () => rect;

  ctrl.applySnapshot(snapshot({ game_dir: "g2" }));
  await flush();
  const hostCalls = () => calls.filter(([c]) => c === "update_host_input").map(([, args]) => args);
  assert.deepEqual(hostCalls().at(-1), { client_width: 880, client_height: 480 });

  const countBeforeZoom = hostCalls().length;
  runAction("zoom-in"); // 1.0 -> 1.1
  await new Promise((r) => setTimeout(r, 70));
  await flush();
  assert.equal(vars["--em-client-left"], "0px");
  assert.equal(vars["--em-client-top"], `${6 / 1.1}px`);
  assert.equal(vars["--em-client-bottom"], `${486 / 1.1}px`);
  assert.equal(hostCalls().length, countBeforeZoom + 1);
  assert.deepEqual(hostCalls().at(-1), {
    client_width: Math.round(880 / 1.1),
    client_height: Math.round(480 / 1.1),
  });
});

test("choices tab blocks timed and primitive waits and only sets the input field", async () => {
  const { ctrl, calls, doc, $ } = await testBoot({ filter_choices: () => ({ ok: true, data: {
    summary: "候補", matches: [{ value: 0, label: "町へ", reason: "安全な道", score: 0.9 }],
  } }) });
  await $("ai-drawer").findAll((node) => node.dataset.aiTab === "choices")[0].click();
  assert.equal($("ai-choices").hidden, false);
  $("ai-choice-goal").value = "安全な道";
  for (const pending of [
    req({ timelimit: 0 }), req({ input_type: "PrimitiveMouseKey" }),
    ...["TINPUT", "INPUTMOUSEKEY", "TWAIT"].map((input_type) => req({ input_type })),
  ]) {
    ctrl.applySnapshot(snapshot({ pending_input: pending }));
    assert.equal($("ai-choice-filter").disabled, true);
    assert.match($("ai-choice-status").textContent, /絞り込めません/);
    await $("ai-choice-filter").dispatch("click");
  }
  assert.ok(!calls.some(([cmd]) => cmd === "filter_choices"));
  ctrl.applySnapshot(snapshot({ pending_input: req({ one_input: true }) }));
  await $("ai-choice-filter").click();
  const [, args] = calls.find(([cmd]) => cmd === "filter_choices");
  assert.equal(args.goal, "安全な道");
  assert.equal(args.allow_remote, false);
  assert.match($("ai-choice-results").textContent, /町へ \(0\)安全な道/);
  await buttonByText($("ai-choice-results"), "入力欄にセット").click();
  assert.equal($("input").value, "0");
  assert.equal(doc.activeElement, $("input"));
  assert.ok(!calls.some(([cmd]) => cmd.startsWith("submit_")));
});

test("Ctrl+F exact search and semantic search with fallback and hit navigation", async () => {
  const { ctrl, calls, keys, $ } = await testBoot({ semantic_search_log: () => ({ ok: true, fallback_used: "keyword_ngram",
    data: { mode: "keyword_ngram", hits: [{ line_index: 1, preview: "町へ戻った", score: 0.8 }] },
  }) });
  await keys.dispatch("keydown", { key: "f", ctrlKey: true });
  assert.equal($("searchbar").classList.contains("hidden"), false);
  const [first, second] = $("lines").children[0].children; // rows live in .line-chunk blocks
  const input = $("search-input");
  input.value = "森";
  await input.dispatch("input");
  assert.equal($("search-count").textContent, "1 / 1 件");
  assert.ok(first.classList.contains("search-current"));
  assert.ok(!second.classList.contains("search-hit"));
  assert.ok(!calls.some(([cmd]) => cmd === "semantic_search_log"));
  await $("search-mode-ai").click();
  assert.equal($("search-mode-exact")["aria-pressed"], "false");
  assert.equal($("search-mode-ai")["aria-pressed"], "true");
  input.value = "帰還";
  await input.dispatch("keydown", { key: "Enter" });
  await new Promise((resolve) => setImmediate(resolve));
  const [, args] = calls.find(([cmd]) => cmd === "semantic_search_log");
  assert.equal(args.query, "帰還");
  assert.equal(args.allow_remote, false);
  assert.ok(args.request_id && args.max_results > 0);
  assert.match($("search-ai-results").textContent, /キーワード検索（代替処理）/);
  await buttonByText($("search-ai-results"), "町へ戻った").click();
  assert.deepEqual(second.scrolled, { block: "center" });
  assert.ok(second.classList.contains("search-hit") && second.classList.contains("search-current"));
  assert.ok(!first.classList.contains("search-hit"));
  ctrl.applySnapshot(snapshot());
  assert.equal($("search-ai-results").hidden, true);
  assert.equal($("search-ai-results").textContent, "");
});

test("semantic search cancels replaced and closed requests and ignores late results", async () => {
  const inflight = [];
  const { calls, actions, $ } = await testBoot({
    semantic_search_log: (args) => new Promise((resolve) => inflight.push({ args, resolve })),
  });
  actions.search();
  await $("search-mode-ai").click();
  $("search-input").value = "帰還";
  const first = $("search-run-ai").click();
  const second = $("search-run-ai").click();
  await $("search-input").dispatch("keydown", { key: "Escape" });
  assert.deepEqual(calls.filter(([cmd]) => cmd === "cancel_llm_request").map(([, args]) => args.request_id),
    inflight.map(({ args }) => args.request_id));
  assert.equal(inflight.length, 2);
  for (const { resolve } of inflight) resolve({ ok: true, data: { hits: [{ line_index: 0, preview: "古い結果" }] } });
  await Promise.all([first, second]);
  assert.equal($("search-ai-results").hidden, true);
  assert.equal($("search-ai-results").textContent, "");
});


test("script LLM IPC failure refreshes and clears the async wait", async () => {
  const invoke = mockInvoke({
    resolve_async_llm: async () => { throw new Error("IPC disconnected"); },
    get_session_state: snapshot({ epoch: 2, pending_input: req() }),
    cancel_llm_request: true,
  });
  const ctrl = createSessionController({ invoke });
  ctrl.applySnapshot(snapshot({ epoch: 1, pending_async: { request_id: 42, kind: "chat" } }));
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(ctrl.state.pending_async, null);
  assert.equal(ctrl.state.epoch, 2);
  assert.equal(invoke.of("get_session_state").length, 1);
  assert.deepEqual(invoke.of("cancel_llm_request"), [{ request_id: "async-42" }]);
});

test("script LLM confirmation decline cancels the request and resumes from its batch", async () => {
  const pending_async = { request_id: 17, kind: "chat", prompt_preview: "質問", stream: false };
  const invoke = mockInvoke({
    resolve_async_llm: { epoch: 7, needs_confirmation: { endpoint: "https://example.invalid", preview: "質問" } },
    cancel_async_llm: batch({ epoch: 8, pending_input: req() }),
  });
  const ctrl = createSessionController({
    invoke, timers: fakeTimers(), confirmRemote: async (details) => {
      assert.equal(details.preview, "質問");
      return false;
    },
  });
  ctrl.applySnapshot(snapshot({ epoch: 7, pending_async, pending_input: req() }));
  assert.equal(ctrl.state.pending_async, pending_async);
  assert.equal(ctrl.canInput, false);
  assert.equal(await ctrl.submitText("42"), null);
  await flush();
  assert.deepEqual(invoke.calls, [
    { cmd: "resolve_async_llm", args: { request_id: 17, allow_remote: false } },
    { cmd: "cancel_async_llm", args: { request_id: 17, reason: "declined" } },
    { cmd: "cancel_llm_request", args: { request_id: "async-17" } },
  ]);
  assert.equal(ctrl.state.pending_async, null);
  assert.equal(ctrl.canInput, true);
});

test("script LLM wait chip streams live text and its cancel button discards stale events", async () => {
  let resolve;
  const inference = new Promise((done) => { resolve = done; });
  const { ctrl, calls, $ } = await testBoot({
    resolve_async_llm: () => inference,
    cancel_async_llm: () => batch({ epoch: 10, pending_input: req() }),
  });
  const pending_async = { request_id: 22, kind: "stream", prompt_preview: "物語", stream: true };
  ctrl.applyBatch(batch({ epoch: 9, pending_async }));
  const chip = $("wait-chip");
  assert.match(chip.textContent, /AI 生成中…/);
  assert.equal($("input").disabled, true);
  assert.equal(ctrl.onAsyncChunk({ request_id: 22, epoch: 8, delta_content: "古い" }), false);
  assert.equal(ctrl.onAsyncChunk({ request_id: 22, epoch: 9, delta_content: "続き" }), true);
  assert.equal($("console-viewport").textContent, "続き");
  await buttonByText(chip, "中断").click();
  assert.deepEqual(calls.find(([name]) => name === "cancel_async_llm"), [
    "cancel_async_llm", { request_id: 22, reason: "user_cancel" },
  ]);
  assert.equal($("input").disabled, false);
  assert.equal(ctrl.state.asyncStreamText, "");
  assert.equal(ctrl.onAsyncChunk({ request_id: 22, epoch: 9, delta_content: "古い" }), false);
  resolve({ epoch: 9, data: batch({ epoch: 10, quit: true }) });
  ctrl.applySnapshot(snapshot({ epoch: 9, pending_async }));
  await flush();
  assert.equal(ctrl.state.pending_async, null);
  assert.equal(ctrl.state.quit, false);
});

function failedCancelHarness() {
  const pending_async = { request_id: 31, kind: "chat", stream: false };
  const resolvers = [];
  const invoke = mockInvoke({
    resolve_async_llm: () => new Promise((resolve) => resolvers.push(resolve)),
    cancel_async_llm: async () => { throw new Error("cancel IPC failed"); },
    get_session_state: snapshot({ epoch: 3, pending_async, pending_input: req() }),
  });
  const ctrl = createSessionController({ invoke, timers: fakeTimers() });
  ctrl.applySnapshot(snapshot({ epoch: 3, pending_async, pending_input: req() }));
  return { ctrl, invoke, resolvers };
}

test("failed cancel restart waits for the in-flight resolver before resolving again", async () => {
  const { ctrl, invoke, resolvers } = failedCancelHarness();
  await flush();
  assert.equal(resolvers.length, 1);
  await ctrl.cancelAsync();
  await flush();
  // The restarted work must not race the old `resolve_async_llm` (it would see an empty outcome).
  assert.equal(invoke.of("resolve_async_llm").length, 1);
  assert.notEqual(ctrl.state.pending_async, null);
  resolvers[0]({ ok: false, epoch: 3, cancelled: true });
  await flush();
  assert.equal(invoke.of("resolve_async_llm").length, 2);
  resolvers[1]({ ok: true, epoch: 3, data: batch({ epoch: 4, pending_input: req() }) });
  await flush();
  assert.equal(ctrl.state.pending_async, null);
  assert.equal(ctrl.state.epoch, 4);
});

test("failed cancel restart applies the old resolver's committed batch without resolving twice", async () => {
  const { ctrl, invoke, resolvers } = failedCancelHarness();
  await flush();
  await ctrl.cancelAsync();
  await flush();
  assert.equal(invoke.of("resolve_async_llm").length, 1);
  resolvers[0]({ ok: true, epoch: 3, data: batch({ epoch: 4, pending_input: req() }) });
  await flush();
  assert.equal(invoke.of("resolve_async_llm").length, 1);
  assert.equal(ctrl.state.pending_async, null);
  assert.equal(ctrl.state.epoch, 4);
  assert.equal(ctrl.canInput, true);
});

test("positioned rows let clicks through to overflowing EM+EE <div> buttons", () => {
  // erablue_resort: <div> の高さが行高を超えて後続の空行に重なる。後続の .line.positioned が
  // div より上に積まれてもクリックを奪わないこと (行は素通し、中身の .btn/.seg のみヒット)。
  const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
  assert.match(css, /\.line\.positioned\s*\{\s*pointer-events:\s*none;\s*\}/);
  assert.match(css, /\.line\.positioned > \.btn, \.line\.positioned > \.seg\s*\{\s*pointer-events:\s*auto;\s*\}/);
  // depth > 0 (z-index < 0) や重なる透明/右寄せ空白入り div が後ろのボタンを塞がないこと。
  assert.match(css, /\.lines\s*\{[^}]*pointer-events:\s*none;/);
  assert.match(css, /\.line-chunk\s*\{\s*pointer-events:\s*none;\s*\}/);
  assert.match(css, /\.line\s*\{[^}]*position:\s*relative;\s*pointer-events:\s*none;/);
  assert.match(css, /\.em-div,\s*\.em-div-box\s*\{\s*pointer-events:\s*none;\s*\}/);
  assert.match(css, /\.em-div-box\.em-div-hit,\s*\.em-div \.btn\s*\{\s*pointer-events:\s*auto;\s*\}/);
  assert.match(css, /\.em-div \.line > \.seg,\s*\.em-div \.line\.positioned > \.seg\s*\{\s*pointer-events:\s*none;\s*\}/);
  assert.match(css, /\.em-div \.seg\[data-has-tooltip="1"\]\s*\{\s*pointer-events:\s*auto;\s*\}/);
  assert.match(css, /\.html-island \.em-div-box\.em-div-hit\s*\{\s*pointer-events:\s*auto;\s*\}/);
});

test("waitChip shows the image label when pendingAsync.kind is image_gen", () => {
  const loaded = true;
  assert.equal(
    waitChip({ loaded, pendingAsync: { request_id: 1, kind: "image_gen" } }).text,
    "画像を生成中…",
  );
  assert.equal(
    waitChip({ loaded, pendingAsync: { request_id: 2, kind: "chat" } }).text,
    "AI 生成中…",
  );
});

test("LlmDialog model handles ComfyUI validation, legacy preservation, checkpoints, and testConnection", async () => {
  const initial = {
    enabled: false, base_url: "http://localhost:1234/v1", api_key: "", model: "",
  };
  const invoke = mockInvoke({
    get_llm_config: initial,
    list_comfyui_checkpoints: ({ config }) => ({
      ok: true,
      data: [`ckpt_for_${config.width}x${config.height}.safetensors`],
    }),
    test_comfyui_connection: () => ({
      ok: true,
      data: {
        ok: true,
        elapsed_ms: 12,
        comfyui_version: "0.3.20",
        device_name: "RTX 5080",
        checkpoints: ["illustrious.safetensors"],
        error: null,
      },
    }),
    save_llm_config: ({ config }) => config,
  });

  const m = await createLlmModel(invoke).load();
  assert.deepEqual(m.config, initial);
  assert.equal(m.dirty, false);
  assert.deepEqual(m.comfyDraft(), DEFAULT_COMFYUI_CONFIG);

  assert.equal(m.setComfyField("base_url", "ftp://bad"), false);
  assert.equal(m.setComfyField("width", "32"), false);
  assert.equal(m.setComfyField("height", "5000"), false);
  assert.equal(m.setComfyField("steps", "0"), false);
  assert.equal(m.setComfyField("cfg", "31"), false);
  assert.equal(m.setComfyField("timeout_secs", "4"), false);
  assert.equal(m.setComfyField("workflow_json", "{broken"), false);
  assert.equal(m.setComfyField("workflow_json", "[1,2]"), false);
  assert.equal(m.dirty, false, "invalid ComfyUI edits must not dirty legacy config");

  const tmpl = '{"5":{"inputs":{"seed":{{seed}},"width":{{width}},"height":{{height}},"steps":{{steps}},"cfg":{{cfg}}}}}';
  assert.equal(m.setComfyField("workflow_json", tmpl), true);
  assert.equal(m.setComfyField("enabled", true), true);
  assert.equal(m.setComfyField("width", "512"), true);
  assert.equal(m.setComfyField("height", "768"), true);
  assert.equal(m.setComfyField("free_vram_after", true), true);
  assert.equal(m.dirty, true);

  const ckpts = await m.fetchComfyCheckpoints();
  assert.deepEqual(ckpts, ["ckpt_for_512x768.safetensors"]);
  const tested = await m.testComfyConnection();
  assert.equal(tested.comfyui_version, "0.3.20");
  assert.equal(m.lastComfyTest.device_name, "RTX 5080");

  await m.save();
  assert.equal(m.dirty, false);
  assert.equal(invoke.of("save_llm_config")[0].config.comfyui.free_vram_after, true);
});

test("scene log export only invokes the local save command", async () => {
  const { calls, $ } = await testBoot({ save_scene_log: () => "scene.json" });
  const before = calls.length;
  await $("ai-image-save-scene").click();
  await flush();
  assert.deepEqual(calls.slice(before).map(([cmd]) => cmd), ["save_scene_log"]);
});

test("image tab character appearance tags: load, LLM draft, save, and prompt style in status", async () => {
  const saved = [];
  const { calls, $ } = await testBoot({
    list_comfyui_images: () => [],
    get_scene_characters: () => ({
      variant: "eraTW", prompt_style: "tags", prompt_style_label: "Danbooru タグ",
      characters: [
        { name: "八雲藍", callname: "藍", role: "target", game_tags: "", user_tags: "" },
        { name: "橙", callname: "橙", role: "companion", game_tags: "cat ears, red dress", user_tags: "" },
      ],
    }),
    draft_character_appearance: ({ name }) => ({ ok: true, data: { tags: `${name} tags, fox ears`, note_ja: "東方の原作", model: "m" } }),
    save_character_appearance: ({ name, tags }) => { saved.push([name, tags]); return tags.trim(); },
    generate_scene_prompt: () => ({ ok: true, data: { prompt: "1girl", negative: "", summary_ja: "台所", prompt_style: "natural" } }),
  });
  await $("ai-image-chars-reload").click();
  await flush();
  assert.equal($("ai-image-chars-info").textContent, "プロンプト形式: Danbooru タグ");
  const rows = $("ai-image-chars-list").children;
  assert.equal(rows.length, 2);
  assert.match(rows[0].textContent, /八雲藍（藍） — 相手/);
  const [, ranTags, ranActions] = rows[0].children;
  assert.match(rows[1].children[1].placeholder, /ゲーム定義のタグを使用中: cat ears, red dress/);

  const [draftBtn, , saveBtn, status] = ranActions.children;
  await draftBtn.click();
  await flush();
  assert.equal(ranTags.value, "八雲藍 tags, fox ears");
  assert.match(status.textContent, /東方の原作/);
  ranTags.value = " yakumo ran, fox ears ";
  await saveBtn.click();
  await flush();
  assert.deepEqual(saved, [["八雲藍", " yakumo ran, fox ears "]]);
  assert.equal(ranTags.value, "yakumo ran, fox ears");
  assert.equal(status.textContent, "保存しました");
  assert.ok(calls.some(([cmd, args]) => cmd === "draft_character_appearance" && args.name === "八雲藍"));

  await $("ai-image-draft").click();
  await flush();
  assert.equal($("ai-image-status").textContent, "場面: 台所（形式: 自然文）");
});

test("image tab Danbooru search picks a character tag, fills tags, and can be undone", async () => {
  const { calls, $ } = await testBoot({
    list_comfyui_images: () => [],
    get_scene_characters: () => ({
      variant: "eraTW", prompt_style: "tags", prompt_style_label: "Danbooru タグ",
      characters: [
        { name: "八雲藍", callname: "藍", role: "target", game_tags: "", user_tags: "", danbooru_tag: null, danbooru_tags: "" },
        { name: "橙", callname: "橙", role: "companion", game_tags: "", user_tags: "", danbooru_tag: "chen", danbooru_tags: "chen, cat ears" },
      ],
    }),
    danbooru_search: ({ query }) => [
      { tag: "yakumo_ran", label: "yakumo ran", post_count: 23410, matched_name: query },
      { tag: "aiko_yakumo", label: "aiko yakumo", post_count: 2, matched_name: "八雲藍弧" },
    ],
    danbooru_pick: ({ name, tag }) => ({ name, tag, post_count: 23410, tags: tag ? "yakumo ran, blonde hair, fox tail" : "", cached: false }),
    danbooru_forget: () => null,
    danbooru_translate_names: ({ names }) => ({ ok: true, data: { remaining: 0, model: "m", translated: [{
      name: names[0],
      translation: { romaji: "yakumo_ran", english: "Ran Yakumo", tags: ["yakumo_ran"], copyright: "touhou", work: "touhou" },
      queries: ["yakumo_ran", "ran_yakumo"],
    }] } }),
  });
  await $("ai-image-chars-reload").click();
  await flush();
  const [ran, chen] = $("ai-image-chars-list").children;
  assert.match(chen.children[1].placeholder, /Danbooru 辞書のタグを使用中: chen, cat ears/);
  assert.match(chen.textContent, /Danbooru: chen/);
  assert.doesNotMatch(ran.textContent, /Danbooru: /, "not looked up yet");

  const [, ranTags, ranActions, , panel] = ran.children;
  const [, searchBtn, , status] = ranActions.children;
  assert.equal(panel.hidden, true);
  assert.equal(calls.some(([cmd]) => cmd === "danbooru_search"), false, "no request before the player searches");
  await searchBtn.click();
  assert.equal(panel.hidden, false);
  const [query, bar, note, results] = panel.children;
  const [go, translateBtn] = bar.children;
  assert.equal(query.value, "八雲藍");
  await go.click();
  await flush();
  assert.equal(results.children.length, 2);
  assert.match(results.children[0].textContent, /yakumo ran（投稿 23410 件） ← 八雲藍/);
  await results.children[0].click();
  await flush();
  assert.ok(calls.some(([cmd, args]) => cmd === "danbooru_pick" && args.name === "八雲藍" && args.tag === "yakumo_ran"));
  assert.equal(ranTags.value, "yakumo ran, blonde hair, fox tail");
  assert.match(status.textContent, /yakumo_ran を登録しました/);
  assert.match(ran.textContent, /Danbooru: yakumo_ran/);
  assert.equal(panel.hidden, true);
  ranTags.value = "custom hair";
  await ran.children[3].children.find((c) => c.textContent === "Danbooru から再取得").click();
  await flush();
  assert.ok(calls.some(([cmd, args]) => cmd === "danbooru_pick" && args.tag === "yakumo_ran" && args.refresh === true));
  assert.equal(ranTags.value, "custom hair");

  // LLM translation: the translated queries are searched and merged without duplicates.
  await searchBtn.click();
  const searchesBefore = calls.filter(([cmd]) => cmd === "danbooru_search").length;
  await translateBtn.click();
  await flush();
  await flush();
  assert.ok(calls.some(([cmd, args]) => cmd === "danbooru_translate_names" && args.names[0] === "八雲藍" && args.retranslate === true));
  assert.match(note.textContent, /英訳: yakumo_ran \/ ran_yakumo（作品: touhou）/);
  assert.equal(query.value, "yakumo_ran");
  const searched = calls.filter(([cmd]) => cmd === "danbooru_search").slice(searchesBefore).map(([, args]) => args.query);
  assert.deepEqual(searched, ["yakumo_ran", "ran_yakumo"]);
  assert.equal(results.children.length, 2, "same tags from both queries are listed once");

  const forget = chen.children[3].children.find((c) => c.textContent === "解除");
  await forget.click();
  await flush();
  assert.ok(calls.some(([cmd, args]) => cmd === "danbooru_forget" && args.name === "橙"));
  assert.doesNotMatch(chen.textContent, /Danbooru: chen/);
  assert.doesNotMatch(chen.children[1].placeholder, /Danbooru/);
});

test("settings Danbooru section translates names with the LLM in batches before the search", async () => {
  const doc = testDocument();
  const batches = [];
  const translateNames = async (args) => {
    batches.push(args);
    return { ok: true, data: { translated: new Array(30).fill({}), remaining: batches.length === 1 ? 5 : 0 } };
  };
  const invoke = mockInvoke({
    danbooru_dict_summary: () => ({ loaded: true, variant: "eraMegaten", names: 35, resolved: 0, unresolved: 0, translated: 0, cached_characters: 0, running: false }),
    danbooru_prefetch_start: () => ({ done: 35, total: 35, resolved: 20, unresolved: 15, skipped: 0, errors: 0, finished: true, cancelled: false, current: "", last_error: "" }),
  });
  doc.body.append(danbooruSection(doc, invoke, () => () => {}, () => {}, translateNames));
  await flush();
  assert.equal(doc.getElementById("danbooru-use-llm").checked, true);
  assert.equal(batches.length, 0, "nothing is translated before the button");
  doc.getElementById("danbooru-prefetch-btn").click();
  await flush();
  await flush();
  assert.deepEqual(batches, [{ names: null, retranslate: false }, { names: null, retranslate: false }]);
  assert.equal(invoke.of("danbooru_prefetch_start").length, 1, "search runs after translation");
  assert.match(doc.getElementById("danbooru-progress").textContent, /完了しました（35\/35）対応 20/);

  // A failed translation still searches with the Japanese names and says so.
  const failing = testDocument();
  const invoke2 = mockInvoke({
    danbooru_dict_summary: () => ({ loaded: true, variant: "eraMegaten", names: 1, resolved: 0, unresolved: 0, cached_characters: 0, running: false }),
    danbooru_prefetch_start: () => ({ done: 1, total: 1, resolved: 0, unresolved: 1, skipped: 0, errors: 0, finished: true, cancelled: false }),
  });
  failing.body.append(danbooruSection(failing, invoke2, () => () => {}, () => {}, async () => ({ ok: false, error: "LLM が無効です" })));
  await flush();
  failing.getElementById("danbooru-prefetch-btn").click();
  await flush();
  await flush();
  assert.equal(invoke2.of("danbooru_prefetch_start").length, 1);
  assert.match(failing.getElementById("danbooru-progress").textContent, /英訳できませんでした（LLM が無効です）/);
});

test("settings Danbooru section prefetches only on demand, shows progress, and cancels", async () => {
  const doc = testDocument();
  let listener = null;
  let finish;
  const invoke = mockInvoke({
    danbooru_dict_summary: () => ({ loaded: true, variant: "eraTW", names: 10, resolved: 3, unresolved: 2, cached_characters: 4, running: false }),
    danbooru_prefetch_start: () => new Promise((resolve) => { finish = resolve; }),
    danbooru_prefetch_cancel: () => true,
  });
  const section = danbooruSection(doc, invoke, (fn) => { listener = fn; return () => { listener = null; }; }, () => {});
  doc.body.append(section);
  await flush();
  assert.deepEqual(invoke.calls.map((c) => c.cmd), ["danbooru_dict_summary"], "opening settings must not contact Danbooru");
  assert.match(doc.getElementById("danbooru-summary").textContent, /キャラ 10 人のうち 対応済み 3 \/ 該当なし 2 \/ 未検索 5/);
  doc.getElementById("danbooru-retry").checked = true;
  doc.getElementById("danbooru-prefetch-btn").click();
  await flush();
  assert.deepEqual(invoke.of("danbooru_prefetch_start"), [{ retry_unresolved: true }]);
  assert.equal(doc.getElementById("danbooru-prefetch-btn").disabled, true);
  listener({ done: 2, total: 10, current: "八雲藍", resolved: 1, unresolved: 1, skipped: 0, errors: 0, finished: false });
  assert.match(doc.getElementById("danbooru-progress").textContent, /取得中 2\/10「八雲藍」/);
  doc.getElementById("danbooru-cancel-btn").click();
  await flush();
  assert.equal(invoke.of("danbooru_prefetch_cancel").length, 1);
  finish({ done: 3, total: 10, resolved: 2, unresolved: 1, skipped: 0, errors: 0, finished: true, cancelled: true, current: "", last_error: "" });
  await flush();
  assert.match(doc.getElementById("danbooru-progress").textContent, /中止しました（3\/10）/);
  assert.equal(listener, null, "unsubscribed after the run");
});

test("AI drawer image tab drafts prompts, tracks progress, renders gallery, and clears history", async () => {
  const { actions, $ } = await testBoot({
    list_comfyui_images: () => [],
    generate_scene_prompt: (args) => ({
      ok: true,
      data: {
        prompt: "cozy cafe, sunlight",
        negative: "blurry",
        summary_ja: `ひだまりの昼下がり(${args.instruction ?? ""})`,
        model: "local",
        elapsed_ms: 15,
      },
    }),
    generate_comfyui_image: (args) => ({
      ok: true,
      data: {
        id: "comfy-1",
        asset_path: "/comfy/comfy-1",
        mime_type: "image/png",
        prompt: args.prompt,
        negative: args.negative ?? "",
        seed: 77,
        width: 768,
        height: 1024,
        elapsed_ms: 120,
        summary_ja: null,
        created_at: 1,
        saved_path: "E:/AI_temp/emuera-rs/temp_images/llm-demo/panel.png",
      },
    }),
    clear_comfyui_images: () => null,
    save_comfyui_image: () => "C:/out/comfy-1.png",
  });

  actions["ai-drawer"]();
  const imageTabBtn = $("ai-drawer").querySelectorAll("[data-ai-tab]").find((b) => b.dataset.aiTab === "image");
  assert.ok(imageTabBtn);
  await imageTabBtn.click();
  assert.equal($("ai-image").hidden, false);

  $("ai-image-hint").value = "午後の店内";
  await $("ai-image-draft").click();
  await flush();
  await $("ai-image-generate").click();
  await flush();

  assert.equal($("ai-image-prompt").value, "cozy cafe, sunlight");
  assert.equal($("ai-image-img").src, "http://emuera.localhost/comfy/comfy-1");
  assert.match($("ai-image-caption").textContent, /ひだまりの昼下がり\(午後の店内\)/);
  assert.match($("ai-image-caption").textContent, /保存先: E:\/AI_temp\/emuera-rs\/temp_images\/llm-demo\/panel\.png/);
  assert.equal($("ai-image-gallery").children.length, 1);
  assert.equal($("ai-image-save").disabled, false);
  assert.equal($("ai-image-clear").disabled, false);

  await $("ai-image-save").click();
  await $("ai-image-clear").click();
  await flush();
  assert.equal($("ai-image-gallery").children.length, 0);
  assert.equal($("ai-image-clear").disabled, true);
  assert.ok($("ai-image-preview").classList.contains("hidden"));
});

test("comfyui-progress event updates #ai-image-status for active image request", async () => {
  const doc = testDocument();
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  const voidTags = new Set(["meta", "link", "input", "img", "br", "hr"]);
  const stack = [doc.body];
  for (const m of html.matchAll(/<\/?([a-z]+)\b([^<>]*)>/gi)) {
    const raw = m[0];
    const tag = m[1].toLowerCase();
    if (["html", "head", "body", "meta", "title", "link", "script"].includes(tag)) continue;
    if (raw.startsWith("</")) {
      if (stack.length > 1) stack.pop();
      continue;
    }
    const node = doc.createElement(tag);
    for (const [, k, v] of m[2].matchAll(/([a-z-]+)(?:="([^"]*)")?/gi)) {
      if (k === "id") node.id = v;
      else if (k === "class") node.className = v;
      else node.setAttribute(k, v ?? "");
    }
    stack.at(-1).append(node);
    if (!voidTags.has(tag)) stack.push(node);
  }

  let finishGen;
  let capturedReqId = null;
  const listeners = new Map();
  const win = {
    document: doc,
    innerWidth: 1024,
    innerHeight: 768,
    setTimeout,
    clearTimeout,
    setInterval: () => 0,
    clearInterval: () => {},
    addEventListener() {},
    confirm: () => true,
  };
  const invoke = async (cmd, args) => {
    if (cmd === "get_session_state") return snapshot();
    if (cmd === "get_macros") return { groups: [], macros: [] };
    if (cmd === "llm_status") return { state: "disabled" };
    if (cmd === "list_comfyui_images") return [];
    if (cmd === "get_story_bookmarks") return null;
    if (cmd === "generate_comfyui_image") {
      capturedReqId = args.request_id;
      return await new Promise((resolve) => { finishGen = resolve; });
    }
    return null;
  };
  const listen = async (event, cb) => {
    listeners.set(event, cb);
    return () => {};
  };

  bootDom({ window: win, invoke, listen });
  await flush();
  doc.getElementById("ai-image-prompt").value = "starry sky";
  const pending = doc.getElementById("ai-image-generate").click();
  await flush();
  assert.ok(capturedReqId);
  listeners.get("comfyui-progress")({
    payload: { request_id: capturedReqId, stage: "polling", message: "ComfyUI で画像を生成中…", epoch: 0 },
  });
  assert.equal(doc.getElementById("ai-image-status").textContent, "ComfyUI で画像を生成中…");
  finishGen({
    ok: true,
    data: {
      id: "comfy-2",
      asset_path: "/comfy/comfy-2",
      mime_type: "image/png",
      prompt: "starry sky",
      negative: "",
      seed: 1,
      width: 64,
      height: 64,
      elapsed_ms: 10,
      summary_ja: null,
      created_at: 2,
    },
  });
  await pending;
  assert.equal(doc.getElementById("ai-image-img").src, "http://emuera.localhost/comfy/comfy-2");
});

test("createUpdateModel only checks and applies on explicit calls", async () => {
  const invoke = mockInvoke({
    check_for_updates: ({ tag } = {}) => ({
      current_version: "0.1.4",
      latest_version: tag === "same" ? "0.1.4" : "0.1.5",
      tag_name: "v0.1.5",
      update_available: true,
      release_name: "v0.1.5",
      release_notes: "## 改善点",
      release_url: "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.5",
      published_at: "2026-12-04T00:00:00Z",
      asset_name: "emuera-rs-v0.1.5-windows-x64.zip",
      download_url: "https://github.com/shihou1115/emuera-rs/releases/download/v0.1.5/emuera-rs-v0.1.5-windows-x64.zip",
      asset_size: 12345678,
      expected_sha256: "a".repeat(64),
      can_self_update: true,
      self_update_block_reason: null,
    }),
    apply_update: () => ({
      updated_version: "0.1.5",
      replaced_files: ["emuera-tauri.exe"],
      restarting: true,
    }),
    cancel_update: () => true,
    open_release_page: () => null,
  });

  const model = createUpdateModel(invoke, "0.1.4");
  assert.equal(invoke.calls.length, 0, "creating model must not check updates automatically");
  assert.equal(model.status, "idle");

  const res = await model.check();
  assert.equal(res.update_available, true);
  assert.equal(model.status, "available");
  assert.equal(invoke.of("check_for_updates").length, 1);

  await model.openReleasePage();
  assert.deepEqual(invoke.of("open_release_page")[0], {
    url: "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.5",
  });

  await model.cancel();
  assert.equal(invoke.of("cancel_update").length, 1);

  const applied = await model.apply();
  assert.equal(applied.restarting, true);
  assert.equal(model.status, "restarting");
  assert.deepEqual(invoke.of("apply_update")[0], { tag_name: "v0.1.5" });
});

test("manual update dialog never checks until clicked and honors decline vs apply", async () => {
  const doc = testDocument();
  const calls = [];
  let progressCb = null;
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "check_for_updates") {
      return {
        current_version: "0.1.4",
        latest_version: "0.1.5",
        tag_name: "v0.1.5",
        update_available: true,
        release_name: "v0.1.5",
        release_notes: "新しいリリース内容",
        release_url: "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.5",
        published_at: "2026-12-04T00:00:00Z",
        asset_name: "emuera-rs-v0.1.5-windows-x64.zip",
        download_url: "https://github.com/shihou1115/emuera-rs/releases/download/v0.1.5/emuera-rs-v0.1.5-windows-x64.zip",
        asset_size: 1024 * 1024,
        expected_sha256: "b".repeat(64),
        can_self_update: true,
        self_update_block_reason: null,
      };
    }
    if (cmd === "apply_update") {
      progressCb?.({ stage: "applying", message: "新しいファイルを適用中…", downloaded_bytes: 0, total_bytes: null });
      return { updated_version: "0.1.5", replaced_files: ["emuera-tauri.exe"], restarting: true };
    }
    return null;
  };

  showUpdateDialog({
    doc,
    invoke,
    currentVersion: "0.1.4",
    gameLoaded: true,
    subscribeProgress: (fn) => { progressCb = fn; return () => { progressCb = null; }; },
  });
  assert.equal(calls.length, 0, "opening dialog must not auto-check");
  assert.equal(doc.getElementById("upd-apply").hidden, true);

  await doc.getElementById("upd-check").click();
  assert.equal(calls.filter(([c]) => c === "check_for_updates").length, 1);
  assert.equal(doc.getElementById("upd-notes").textContent, "新しいリリース内容");
  assert.equal(doc.getElementById("upd-game-warn").hidden, false);
  assert.equal(doc.getElementById("upd-apply").hidden, false);
  assert.equal(doc.getElementById("upd-apply").disabled, false);
  assert.equal(doc.getElementById("upd-close").textContent, "今はしない");

  // User chooses not to update right now
  await doc.getElementById("upd-close").click();
  assert.equal(calls.some(([c]) => c === "apply_update"), false);

  // Re-open, check, and execute update
  showUpdateDialog({
    doc,
    invoke,
    currentVersion: "0.1.4",
    gameLoaded: false,
    subscribeProgress: (fn) => { progressCb = fn; return () => { progressCb = null; }; },
  });
  await doc.getElementById("upd-check").click();
  await doc.getElementById("upd-apply").click();
  assert.deepEqual(calls.find(([c]) => c === "apply_update"), ["apply_update", { tag_name: "v0.1.5" }]);
  assert.match(doc.getElementById("upd-status").textContent, /再起動しています/);
});

test("testBoot wires launcher update button without automatic update check on startup", async () => {
  const { actions, calls, $ } = await testBoot({
    check_for_updates: () => ({
      current_version: "0.1.4",
      latest_version: "0.1.4",
      tag_name: "v0.1.4",
      update_available: false,
      release_name: "v0.1.4",
      release_notes: "",
      release_url: "https://github.com/shihou1115/emuera-rs/releases/tag/v0.1.4",
      published_at: null,
      asset_name: "emuera-rs-v0.1.4-windows-x64.zip",
      download_url: null,
      asset_size: null,
      expected_sha256: null,
      can_self_update: false,
      self_update_block_reason: null,
    }),
  });

  await flush();
  assert.equal(calls.some(([c]) => c === "check_for_updates"), false, "startup must never call check_for_updates");

  actions.update();
  assert.equal(calls.some(([c]) => c === "check_for_updates"), false, "opening dialog must not auto-check");
  await $("upd-check").click();
  assert.equal(calls.filter(([c]) => c === "check_for_updates").length, 1);
  assert.match($("upd-status").textContent, /最新です/);
});

test("ComfyUI model and dialog handle loader modes, external CLIP/VAE, catalog fetch, and legacy compatibility", async () => {
  const { showLlmDialog } = await import("./dialogs.mjs");
  const initial = {
    enabled: false, base_url: "http://localhost:1234/v1", api_key: "", model: "",
  };
  const catalogPayload = {
    checkpoints: ["illustrious.safetensors", "ANIMA\\JANIMA29b_V1.1_bf16.safetensors"],
    unets: ["flux\\flux1-dev.safetensors"],
    unet_weight_dtypes: ["default", "fp8_e4m3fn"],
    clips: ["JANIMA_v10_txt.safetensors", "clip_l.safetensors", "t5xxl_fp8_e4m3fn.safetensors"],
    clip_types: ["stable_diffusion", "qwen_image", "lumina2"],
    dual_clip_types: ["flux", "sd3"],
    vaes: ["qwen_image_vae.safetensors", "ae.safetensors"],
    samplers: ["euler", "er_sde"],
    schedulers: ["normal", "simple"],
  };
  const invoke = mockInvoke({
    get_llm_config: initial,
    list_comfyui_models: () => ({ ok: true, data: catalogPayload }),
    suggest_comfyui_preset: ({ loader_mode, model_name, catalog }) => {
      const mLower = model_name.toLowerCase();
      if (mLower.includes("anima")) {
        return {
          family: "anima",
          family_label: "Anima",
          matched: true,
          loader_mode,
          unet_weight_dtype: "default",
          clip_name: catalog.clips.find((c) => c.startsWith("JANIMA")) ?? "",
          clip_name2: "",
          clip_type: "stable_diffusion",
          vae_name: catalog.vaes.find((v) => v.includes("qwen_image_vae")) ?? "",
          latent_type: "standard",
          sampler_name: "er_sde",
          scheduler: "simple",
          steps: 30,
          cfg: 4.0,
          warnings: [],
        };
      }
      if (mLower.includes("flux")) {
        return {
          family: "flux",
          family_label: "Flux",
          matched: true,
          loader_mode,
          unet_weight_dtype: "default",
          clip_name: "clip_l.safetensors",
          clip_name2: "t5xxl_fp8_e4m3fn.safetensors",
          clip_type: "flux",
          vae_name: "ae.safetensors",
          latent_type: "sd3",
          sampler_name: "euler",
          scheduler: "simple",
          steps: 20,
          cfg: 1.0,
          warnings: [],
        };
      }
      return {
        family: "sdxl",
        family_label: "SDXL / Illustrious / Pony（CLIP/VAE 同梱）",
        matched: true,
        loader_mode,
        unet_weight_dtype: "default",
        clip_name: "",
        clip_name2: "",
        clip_type: "",
        vae_name: "",
        latent_type: "standard",
        sampler_name: "euler",
        scheduler: "normal",
        steps: 20,
        cfg: 7.0,
        warnings: [],
      };
    },
    save_llm_config: ({ config }) => config,
  });

  // Model-level defaults, validation, legacy compatibility, and fetchComfyModels()
  const m = await createLlmModel(invoke).load();
  assert.equal(DEFAULT_COMFYUI_CONFIG.loader_mode, "checkpoint");
  assert.equal(DEFAULT_COMFYUI_CONFIG.unet_weight_dtype, "default");
  assert.equal(DEFAULT_COMFYUI_CONFIG.latent_type, "standard");
  assert.equal(DEFAULT_COMFYUI_CONFIG.sampler_name, "euler");
  assert.equal(DEFAULT_COMFYUI_CONFIG.scheduler, "normal");
  assert.deepEqual(m.config, initial);
  assert.equal(m.dirty, false);
  assert.equal(m.applyComfySuggestion(null), false);
  assert.equal(m.applyComfySuggestion({ matched: false }), false);
  assert.equal(m.dirty, false);

  assert.equal(m.setComfyField("loader_mode", "bad"), false);
  assert.equal(m.setComfyField("unet_weight_dtype", "int4"), false);
  assert.equal(m.setComfyField("latent_type", "lat"), false);
  assert.equal(m.dirty, false);

  assert.equal(m.setComfyField("loader_mode", "unet"), true);
  assert.equal(m.setComfyField("unet_weight_dtype", "fp8_e4m3fn"), true);
  assert.equal(m.setComfyField("latent_type", "sd3"), true);
  assert.equal(m.setComfyField("clip_name", "clip_l.safetensors"), true);
  assert.equal(m.setComfyField("clip_name2", "t5xxl_fp8_e4m3fn.safetensors"), true);
  assert.equal(m.setComfyField("clip_type", "flux"), true);
  assert.equal(m.setComfyField("vae_name", "ae.safetensors"), true);
  assert.equal(m.setComfyField("sampler_name", "er_sde"), true);
  assert.equal(m.setComfyField("scheduler", "simple"), true);
  assert.equal(m.dirty, true);

  const fetched = await m.fetchComfyModels();
  assert.deepEqual(fetched, catalogPayload);
  assert.deepEqual(m.comfyCheckpoints, catalogPayload.checkpoints);

  // Dialog UI wiring: loader mode row visibility, dual clip types, datalist population, and quick-model auto-detect
  const doc = testDocument();
  await showLlmDialog({ doc, invoke });
  const ckptIn = doc.getElementById("comfy-checkpoint");
  const unetIn = doc.getElementById("comfy-unet-name");
  const ckptRow = ckptIn.parentNode.parentNode;
  const unetRow = unetIn.parentNode.parentNode;
  const dtypeRow = doc.getElementById("comfy-unet-dtype").parentNode.parentNode;

  assert.equal(ckptRow.hidden, false);
  assert.equal(unetRow.hidden, true);
  assert.equal(dtypeRow.hidden, true);
  assert.equal(doc.getElementById("comfy-auto-detect").checked, true);

  await doc.getElementById("comfy-fetch-checkpoints").click();
  assert.deepEqual(
    doc.getElementById("comfy-unet-list").children.slice(1).map((o) => o.value),
    ["flux\\flux1-dev.safetensors"],
  );
  assert.deepEqual(
    doc.getElementById("comfy-vae-list").children.slice(1).map((o) => o.value),
    ["qwen_image_vae.safetensors", "ae.safetensors"],
  );
  assert.deepEqual(
    doc.getElementById("comfy-sampler-list").children.slice(1).map((o) => o.value),
    ["euler", "er_sde"],
  );
  assert.deepEqual(
    doc.getElementById("comfy-clip-type-list").children.slice(1).map((o) => o.value),
    ["stable_diffusion", "qwen_image", "lumina2"],
  );

  // Quick-model select Anima auto-fills external CLIP / VAE / sampler / steps / CFG
  const quickSel = doc.getElementById("comfy-quick-model");
  quickSel.value = "checkpoint::ANIMA\\JANIMA29b_V1.1_bf16.safetensors";
  await quickSel.dispatch("change");
  assert.equal(ckptIn.value, "ANIMA\\JANIMA29b_V1.1_bf16.safetensors");
  assert.equal(doc.getElementById("comfy-clip-name").value, "JANIMA_v10_txt.safetensors");
  assert.equal(doc.getElementById("comfy-clip-type").value, "stable_diffusion");
  assert.equal(doc.getElementById("comfy-vae-name").value, "qwen_image_vae.safetensors");
  assert.equal(doc.getElementById("comfy-latent-type").value, "standard");
  assert.equal(doc.getElementById("comfy-sampler-name").value, "er_sde");
  assert.equal(doc.getElementById("comfy-scheduler").value, "simple");
  assert.equal(doc.getElementById("comfy-steps").value, 30);
  assert.equal(doc.getElementById("comfy-cfg").value, 4.0);
  assert.match(doc.getElementById("comfy-auto-status").textContent, /自動設定 \[Anima\]/);

  // Quick-model select Flux switches to UNETLoader + DualCLIPLoader + EmptySD3LatentImage
  quickSel.value = "unet::flux\\flux1-dev.safetensors";
  await quickSel.dispatch("change");
  assert.equal(doc.getElementById("comfy-loader-mode").value, "unet");
  assert.equal(unetIn.value, "flux\\flux1-dev.safetensors");
  assert.equal(doc.getElementById("comfy-clip-name").value, "clip_l.safetensors");
  assert.equal(doc.getElementById("comfy-clip-name2").value, "t5xxl_fp8_e4m3fn.safetensors");
  assert.equal(doc.getElementById("comfy-vae-name").value, "ae.safetensors");
  assert.equal(doc.getElementById("comfy-latent-type").value, "sd3");

  // Quick-model select Illustrious clears external CLIP / VAE and returns to checkpoint mode
  quickSel.value = "checkpoint::illustrious.safetensors";
  await quickSel.dispatch("change");
  assert.equal(doc.getElementById("comfy-loader-mode").value, "checkpoint");
  assert.equal(doc.getElementById("comfy-clip-name").value, "");
  assert.equal(doc.getElementById("comfy-clip-name2").value, "");
  assert.equal(doc.getElementById("comfy-vae-name").value, "");

  // Turning off auto-detect preserves manual settings when switching quick-model, until manual button is clicked
  doc.getElementById("comfy-auto-detect").checked = false;
  quickSel.value = "checkpoint::ANIMA\\JANIMA29b_V1.1_bf16.safetensors";
  await quickSel.dispatch("change");
  assert.equal(doc.getElementById("comfy-clip-name").value, "", "auto-detect off must preserve manual fields");
  await doc.getElementById("comfy-auto-fill").click();
  assert.equal(doc.getElementById("comfy-clip-name").value, "JANIMA_v10_txt.safetensors");

  // Switching clip_name2 non-empty switches clip type datalist to dual_clip_types
  const clip2 = doc.getElementById("comfy-clip-name2");
  clip2.value = "t5xxl_fp8_e4m3fn.safetensors";
  await clip2.dispatch("input");
  assert.deepEqual(
    doc.getElementById("comfy-clip-type-list").children.slice(1).map((o) => o.value),
    ["flux", "sd3"],
  );

  // Switching loader mode toggles checkpoint vs unet rows
  const loaderSel = doc.getElementById("comfy-loader-mode");
  loaderSel.value = "unet";
  await loaderSel.dispatch("change");
  assert.equal(ckptRow.hidden, true);
  assert.equal(unetRow.hidden, false);
  assert.equal(dtypeRow.hidden, false);
});

test("LLM model picker lists every fetched model, not only ones matching the current value", async () => {
  const { showLlmDialog } = await import("./dialogs.mjs");
  const ids = ["gemma4-12b-qat-uncensored-hauhaucs-balanced", "huihui-qwen3.8-27b-abliterated", "thinkingmachines/inkling-2-mini"];
  const invoke = mockInvoke({
    get_llm_config: { enabled: true, base_url: "http://localhost:1234/v1", api_key: "", model: ids[0] },
    list_llm_models: ids.map((id) => ({ id, owned_by: "organization_owner" })),
    save_llm_config: (a) => a.config,
  });
  const doc = testDocument();
  await showLlmDialog({ doc, invoke });
  const picker = doc.getElementById("llm-model-list");
  const modelIn = doc.getElementById("llm-model");
  assert.equal(picker.tagName, "SELECT");
  assert.equal(modelIn.list, undefined, "no <datalist>: WebView2 filters it by the current value");
  assert.equal(picker.disabled, true);

  await doc.getElementById("llm-fetch-models").click();
  assert.equal(picker.disabled, false);
  assert.deepEqual(picker.children.slice(1).map((o) => o.value), ids);
  assert.match(picker.children[0].textContent, /3/);

  picker.value = ids[1];
  await picker.dispatch("change");
  assert.equal(modelIn.value, ids[1]);
  assert.equal(picker.value, "", "picker resets to its placeholder after a pick");
  await doc.getElementById("llm-save").click();
  assert.equal(invoke.of("save_llm_config").at(-1).config.model, ids[1]);
});

test("LLM per-profile fetchModels/testConnection pass profile only when set", async () => {
  const invoke = mockInvoke({
    get_llm_config: { enabled: true, base_url: "http://localhost:1234/v1", model: "base" },
    list_llm_models: (args) => [{ id: args.profile ? `${args.profile}-model` : "base-model" }],
    test_llm_connection: (args) => ({ ok: true, model: args.profile ? "deep-model" : "base", reply: "ok", elapsed_ms: 12 }),
  });
  const m = await createLlmModel(invoke).load();
  assert.deepEqual(await m.fetchModels(), [{ id: "base-model" }]);
  assert.equal(Object.hasOwn(invoke.of("list_llm_models")[0], "profile"), false);
  assert.deepEqual(await m.fetchModels(false, "translate"), [{ id: "translate-model" }]);
  assert.equal(invoke.of("list_llm_models")[1].profile, "translate");
  assert.deepEqual(m.profileModels.translate, [{ id: "translate-model" }]);

  await m.testConnection("ping", false, "deep_debug");
  assert.equal(invoke.of("test_llm_connection")[0].profile, "deep_debug");
  assert.equal(m.lastProfileTest.profile, "deep_debug");
  assert.equal(m.lastProfileTest.result.model, "deep-model");
});

test("LLM saved presets save, overwrite, apply without touching comfyui, enforce limits, and delete cleanly", async () => {
  const initial = {
    enabled: true,
    base_url: "http://localhost:1234/v1",
    api_key: "",
    model: "local-a",
    remote_policy: "local_only",
    mask_sensitive: true,
    translate_lang: "ja",
    warmup_on_load: false,
    comfyui: { enabled: true, base_url: "http://127.0.0.1:8188", checkpoint: "keep.safetensors" },
  };
  const invoke = mockInvoke({ get_llm_config: initial });
  const m = await createLlmModel(invoke).load();

  assert.equal(m.saveNamedPreset("   ").ok, false);
  assert.equal(m.saveNamedPreset("あ".repeat(65)).ok, false);
  assert.equal(m.saveNamedPreset("ローカル通常").ok, true);
  assert.equal(m.dirty, true);
  assert.equal(Object.hasOwn(m.config.saved_presets[0], "comfyui"), false);
  assert.equal(m.deleteSavedPreset("ローカル通常"), true);
  assert.equal(Object.hasOwn(m.config, "saved_presets"), false);
  assert.equal(m.dirty, false, "deleting the only added preset removes saved_presets when absent originally");

  // Save, overwrite same name case-insensitively and verify apply leaves comfyui & enabled untouched
  assert.equal(m.saveNamedPreset("ローカル通常").ok, true);
  m.set("model", "local-b");
  m.set("base_url", "http://127.0.0.1:8080/v1");
  m.setProfileField("translate", "model", "tr-b");
  assert.equal(m.saveNamedPreset("ローカル通常").ok, true);
  assert.equal(m.savedPresets().length, 1);
  m.set("model", "other");
  m.setComfyField("checkpoint", "changed.safetensors");
  assert.equal(m.applySavedPreset("ローカル通常"), true);
  assert.equal(m.config.model, "local-b");
  assert.equal(m.config.base_url, "http://127.0.0.1:8080/v1");
  assert.deepEqual(m.config.profiles, { translate: { model: "tr-b" } });
  assert.equal(m.config.comfyui.checkpoint, "changed.safetensors");

  assert.equal(m.deleteSavedPreset("ローカル通常"), true);
  assert.equal(Object.hasOwn(m.config, "saved_presets"), false);

  for (let i = 0; i < 32; i++) assert.equal(m.saveNamedPreset(`p${i}`).ok, true);
  assert.equal(m.saveNamedPreset("overflow").ok, false);
});

test("ComfyUI model supports LoRA validation, temp rotation limits, and saved presets", async () => {
  const invoke = mockInvoke({
    get_llm_config: () => ({
      enabled: true,
      base_url: "http://127.0.0.1:1234/v1",
      model: "m",
      comfyui: {
        ...DEFAULT_COMFYUI_CONFIG,
        enabled: false,
        base_url: "http://127.0.0.1:8188",
        api_key: "comfy-secret",
        remote_policy: "local_only",
        timeout_secs: 180,
        temp_max_files: 20,
        temp_max_mb: 128,
        checkpoint: "sdxl.safetensors",
        steps: 24,
        cfg: 6.5,
      },
    }),
  });
  const m = createLlmModel(invoke);
  await m.load();

  assert.equal(m.setComfyField("temp_max_files", "-1"), false);
  assert.equal(m.setComfyField("temp_max_files", "10001"), false);
  assert.equal(m.setComfyField("temp_max_files", "25"), true);
  assert.equal(m.setComfyField("temp_max_mb", "100001"), false);
  assert.equal(m.setComfyField("temp_max_mb", "512"), true);
  assert.equal(m.setComfyField("loras", [{ name: "a.safetensors", strength_model: 6, strength_clip: 1, enabled: true }]), false);
  assert.equal(m.setComfyField("loras", Array.from({ length: 5 }, (_, i) => ({ name: `l${i}`, strength_model: 1, strength_clip: 1, enabled: true }))), false);
  assert.equal(m.setComfyField("loras", [{ name: "style.safetensors", strength_model: "0.75", strength_clip: "0.5", enabled: true }]), true);
  assert.equal(m.config.comfyui.loras[0].strength_model, 0.75);

  assert.equal(m.saveComfyNamedPreset("").ok, false);
  assert.equal(m.saveComfyNamedPreset("SDXL High").ok, true);
  assert.equal(Object.hasOwn(m.comfySavedPresets()[0], "api_key"), false);
  assert.equal(Object.hasOwn(m.comfySavedPresets()[0], "base_url"), false);
  assert.equal(Object.hasOwn(m.comfySavedPresets()[0], "temp_max_files"), false);

  m.setComfyField("checkpoint", "other.safetensors");
  m.setComfyField("steps", 8);
  m.setComfyField("loras", []);
  m.setComfyField("api_key", "updated-secret");
  m.setComfyField("temp_max_files", 99);
  assert.equal(m.applyComfySavedPreset("sdxl high"), true);
  assert.equal(m.config.comfyui.checkpoint, "sdxl.safetensors");
  assert.equal(m.config.comfyui.steps, 24);
  assert.equal(m.config.comfyui.loras.length, 1);
  assert.equal(m.config.comfyui.api_key, "updated-secret");
  assert.equal(m.config.comfyui.temp_max_files, 99);

  assert.equal(m.deleteComfySavedPreset("SDXL HIGH"), true);
  assert.equal(m.comfySavedPresets().length, 0);
});
