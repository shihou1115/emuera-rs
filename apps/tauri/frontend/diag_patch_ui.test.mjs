// diag_patch_ui.test.mjs — v0.1.8 Track B UI: preview → apply → undo with reload recommendation,
// "クイック修正 N 件" badges + filter, and the clickable `file:line` opener (docs/V0_1_8_CONTRACTS.md §7 B).

import { test } from "node:test";
import assert from "node:assert/strict";

import {
  MAX_BATCH_ITEMS, OS_DEFAULT_NOTICE, QUICK_FIX_FILTER_LABEL, RELOAD_HINT, batchItems, createBadgeStore, createPatchControls,
  createSourceOpener, diagnosticKey, explanationPatchEdits, fileLinkTarget, filterByQuickFix, handleDiagClick,
  hasApplicableEdits, ipcErrorText, makeFileLink, quickFixBadgeText, quickFixToPatchEdit, renderEdit, renderQuickFixes,
  renderUnifiedDiff,
} from "./diag-explain.mjs";
import { createAiPanel } from "./ai-panel.mjs";
import { showDebugDialog } from "./dialogs-debug.mjs";

class El {
  constructor(tag, doc) {
    this.tagName = tag.toUpperCase();
    this.doc = doc;
    this.children = [];
    this.listeners = new Map();
    this.dataset = {};
    this.style = {};
    this.value = "";
    this.className = "";
    this.ownText = "";
    this.hidden = false;
    this.disabled = false;
    this.classList = {
      contains: (name) => this.className.split(" ").includes(name),
      toggle: (name, force = !this.classList.contains(name)) => {
        const names = this.className.split(" ").filter((n) => n && n !== name);
        if (force) names.push(name);
        this.className = names.join(" ");
      },
      add: (...names) => names.forEach((name) => this.classList.toggle(name, true)),
      remove: (...names) => names.forEach((name) => this.classList.toggle(name, false)),
    };
  }
  get textContent() { return this.ownText + this.children.map((child) => child.textContent).join(""); }
  set textContent(text) { this.replaceChildren(); this.ownText = String(text ?? ""); }
  get lastChild() { return this.children.at(-1); }
  appendChild(child) { this.append(child); return child; }
  append(...children) { for (const child of children) { child.parentNode = this; this.children.push(child); } }
  prepend(child) { child.parentNode = this; this.children.unshift(child); }
  after(node) {
    const siblings = this.parentNode.children;
    node.parentNode = this.parentNode;
    siblings.splice(siblings.indexOf(this) + 1, 0, node);
  }
  removeChild(child) { this.children.splice(this.children.indexOf(child), 1); child.parentNode = null; }
  remove() { this.parentNode?.removeChild(this); }
  replaceChildren(...children) { while (this.lastChild) this.lastChild.remove(); this.ownText = ""; this.append(...children); }
  setAttribute(key, value) { this[key] = ["disabled", "hidden"].includes(key) ? true : value; }
  addEventListener(name, listener) {
    const listeners = this.listeners.get(name) ?? [];
    listeners.push(listener);
    this.listeners.set(name, listeners);
  }
  removeEventListener() {}
  dispatch(name, event = {}) {
    return Promise.all((this.listeners.get(name) ?? []).map((fn) =>
      fn({ target: this, preventDefault() {}, stopPropagation() {}, ...event })));
  }
  click() { if (!this.disabled) return this.dispatch("click"); }
  contains(node) { return node === this || this.children.some((child) => child.contains(node)); }
  closest() { return null; }
  focus() { this.doc.activeElement = this; }
  findAll(predicate) {
    return this.children.flatMap((child) => [...(predicate(child) ? [child] : []), ...child.findAll(predicate)]);
  }
  querySelectorAll(selector) {
    if (selector.startsWith(".")) return this.findAll((node) => node.classList.contains(selector.slice(1)));
    return [];
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0]; }
}

function testDocument() {
  const doc = {};
  doc.createElement = (tag) => new El(tag, doc);
  doc.createTextNode = (text) => Object.assign(doc.createElement("#text"), { textContent: text });
  doc.body = doc.createElement("body");
  doc.getElementById = (id) => doc.body.findAll((node) => node.id === id)[0];
  return doc;
}

const buttons = (root) => root.findAll((n) => n.tagName === "BUTTON");
const button = (root, label) => {
  const found = buttons(root).filter((n) => n.textContent === label).at(-1);
  assert.ok(found, `button ${label}`);
  return found;
};
const byClass = (root, name) => root.findAll((n) => n.classList.contains(name));
const settle = async () => { for (let i = 0; i < 5; i++) await new Promise((resolve) => setImmediate(resolve)); };

function recorder(handlers) {
  const calls = [];
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    const handler = handlers[cmd];
    if (!handler) return {};
    return handler(args, calls);
  };
  return { calls, invoke };
}

// ------------------------------------------------------------------------------------------------
// Pure helpers

test("badge text, quick-fix and explanation edits follow the contract shapes", () => {
  assert.equal(quickFixBadgeText(3), "クイック修正 3 件");
  assert.equal(quickFixBadgeText(undefined), "クイック修正 0 件");
  assert.deepEqual(quickFixToPatchEdit({ file: "erb\\A.ERB", line: 4, original: "IF X\r\nENDIF\r\n", replacement: "IF Y" }),
    { file: "erb\\A.ERB", line_start: 4, line_end: 5, original: "IF X\r\nENDIF\r\n", replacement: "IF Y" });
  assert.deepEqual(quickFixToPatchEdit({ file: "A.ERB", line: 2, original: "", replacement: "x" }).line_end, 2);

  const verified = { file: "ERB/A.ERB", line_start: 9, line_end: 9, stated_line_start: 3, stated_line_end: 3,
    original: "CALL FOO", replacement: "CALL FOO2", status: "relocated" };
  assert.deepEqual(explanationPatchEdits({ verified_edits: [verified] }),
    [{ file: "ERB/A.ERB", line_start: 3, line_end: 3, original: "CALL FOO", replacement: "CALL FOO2" }],
    "verified edits are re-sent at the stated lines so the backend re-verifies them");
  const raw = { file: "ERB/A.ERB", line_start: 3, line_end: 3, original: "CALL FOO", replacement: "CALL FOO2" };
  assert.deepEqual(explanationPatchEdits({ edits: [raw], verified_edits: [verified] }), [raw]);
  assert.equal(hasApplicableEdits({ verified_edits: [verified] }), true);
  assert.equal(hasApplicableEdits({ verified_edits: [{ ...verified, status: "mismatch" }] }), false);
  assert.equal(hasApplicableEdits({}), false);

  assert.equal(ipcErrorText({ code: "patch.mismatch", message: { code: "patch.mismatch", params: [], fallback_ja: "一致しません" } }), "一致しません");
  assert.equal(ipcErrorText("plain"), "plain");
  assert.equal(ipcErrorText(new Error("boom")), "boom");
});

test("batch items are deduplicated by key and capped at 500", () => {
  const d = { level: "Warn", message: "m", position: { filename: "A.ERB", line_no: 1 } };
  const many = Array.from({ length: 700 }, (_, i) => ({ level: "Warn", message: `m${i}`, position: null }));
  assert.equal(batchItems([d, { ...d }, ...many]).length, MAX_BATCH_ITEMS);
  const [item] = batchItems([d, { ...d }]);
  assert.deepEqual(item, { key: diagnosticKey(d), level: "Warn", message: "m", position: d.position });
  assert.ok(diagnosticKey({ message: "x".repeat(400) }).length <= 128);
});

test("badge store drops results of an older source revision", () => {
  const store = createBadgeStore();
  assert.deepEqual(store.accept({}), []);
  assert.equal(store.accept({ source_revision: 0, entries: [
    { key: "a", status: "done", quick_fix_count: 2 }, { key: "b", status: "skipped", quick_fix_count: 0 },
  ] }).length, 1);
  assert.equal(store.count("a"), 2);
  assert.equal(store.count("b"), undefined, "skipped entries stay unknown");
  store.invalidate(2);
  assert.equal(store.count("a"), undefined, "a newer revision clears the counts");
  assert.deepEqual(store.accept({ source_revision: 1, entries: [{ key: "a", status: "done", quick_fix_count: 5 }] }), [], "stale");
  assert.equal(store.accept({ source_revision: 2, entries: [{ key: "a", status: "done", quick_fix_count: 1 }] }).length, 1);
  assert.equal(store.count("a"), 1);
  const items = ["a", "b", "c"];
  const counts = { a: 1, b: 0 };
  assert.deepEqual(filterByQuickFix(items, (k) => counts[k], true), ["a"]);
  assert.deepEqual(filterByQuickFix(items, (k) => counts[k], false), items);
});

test("file:line links carry their target and clicks are delegated", () => {
  const doc = testDocument();
  const link = makeFileLink(doc, "erb/SHOP.ERB", 12);
  assert.equal(link.textContent, "erb/SHOP.ERB:12");
  assert.deepEqual(link.dataset, { file: "erb/SHOP.ERB", line: "12" });
  assert.deepEqual(fileLinkTarget(link), { file: "erb/SHOP.ERB", line: 12 });
  const plain = doc.createElement("code");
  plain.className = "diag-pos";
  plain.textContent = "ERB/A B.ERB:7";
  assert.deepEqual(fileLinkTarget(plain), { file: "ERB/A B.ERB", line: 7 }, "app.mjs rows only have the text");

  const opened = [];
  const reloads = [];
  const handlers = { open: (file, line) => opened.push([file, line]), reload: (mode) => reloads.push(mode) };
  const inner = doc.createElement("span");
  link.append(inner);
  assert.equal(handleDiagClick({ target: inner }, handlers), true, "a click inside the link bubbles to it");
  assert.equal(handleDiagClick({ target: plain }, handlers), true);
  assert.deepEqual(opened, [["erb/SHOP.ERB", 12], ["ERB/A B.ERB", 7]]);
  const reload = doc.createElement("button");
  reload.dataset.diagAction = "reload";
  reload.dataset.reloadMode = "differential";
  assert.equal(handleDiagClick({ target: reload }, handlers), true);
  assert.deepEqual(reloads, ["differential"]);
  assert.equal(handleDiagClick({ target: doc.createElement("div") }, handlers), false);
  assert.equal(handleDiagClick({ target: null }, handlers), false);
});

test("edits and quick fixes render clickable positions and an optional apply control", () => {
  const doc = testDocument();
  const edit = renderEdit(doc, { file: "ERB/A.ERB", line_start: 5, line_end: 6, original: "A", replacement: "B", status: "matched" });
  assert.deepEqual(byClass(edit, "diag-pos")[0].dataset, { file: "ERB/A.ERB", line: "5" });
  const analysis = { quick_fixes: [
    { kind: "rename", label: "FOO2 に置換", edit: { file: "ERB/A.ERB", line: 3, original: "CALL FOO", replacement: "CALL FOO2" } },
    { kind: "signature", label: "仕様", edit: null },
  ] };
  const seen = [];
  const host = doc.createElement("div");
  host.append(...renderQuickFixes(doc, analysis, () => {}, (fix) => { seen.push(fix.label); return doc.createElement("aside"); }));
  assert.deepEqual(seen, ["FOO2 に置換"], "only fixes with an edit get the apply control");
  assert.deepEqual(byClass(host, "diag-pos")[0].dataset, { file: "ERB/A.ERB", line: "3" });
  const li = host.findAll((n) => n.tagName === "LI")[0];
  assert.deepEqual(li.children.map((n) => n.tagName), ["STRONG", "CODE", "PRE", "BUTTON", "ASIDE"]);
  const diff = renderUnifiedDiff(doc, "--- a/A\n+++ b/A\n@@ -1,1 +1,1 @@\n-x\n+y\n z\n");
  assert.deepEqual(diff.children.map((n) => n.className), ["diag-file", "diag-file", "diag-hunk", "diag-del", "diag-ins", "diag-ctx"]);
});

test("the source opener sends the epoch and shows the OS-default notice once", async () => {
  const toasts = [];
  let opener = "os_default";
  const { calls, invoke } = recorder({ open_source_location: () => ({ opener, line_honored: opener !== "os_default" }) });
  const open = createSourceOpener({ invoke, getEpoch: () => 4, toast: (text) => toasts.push(text) });
  await open("erb/A.ERB", 9);
  await open("erb/A.ERB", null);
  assert.deepEqual(calls.map(([, args]) => args), [
    { request: { epoch: 4, file: "erb/A.ERB", line: 9 } }, { request: { epoch: 4, file: "erb/A.ERB", line: null } },
  ]);
  assert.deepEqual(toasts, [OS_DEFAULT_NOTICE]);
  opener = "template";
  await open("erb/A.ERB", 1);
  assert.equal(toasts.length, 1);

  const failing = createSourceOpener({
    invoke: async () => { throw { code: "editor.shell_forbidden", message: { code: "editor.shell_forbidden", fallback_ja: "シェルは指定できません" } }; },
    getEpoch: async () => 1, toast: (text) => toasts.push(text),
  });
  await failing("erb/A.ERB", 1);
  assert.equal(toasts.at(-1), "シェルは指定できません");
  const noGame = createSourceOpener({ invoke: async () => assert.fail("no call"), getEpoch: () => null, toast: (text) => toasts.push(text) });
  await noGame("erb/A.ERB", 1);
  assert.equal(toasts.at(-1), "ゲームが読み込まれていません");
});

// ------------------------------------------------------------------------------------------------
// Preview → apply → undo

const base = { file: "erb/A.ERB", sha256: "ab".repeat(32), encoding: "legacy", line_ending: "crlf", has_final_newline: true };
const goodEdit = { file: "erb\\A.ERB", line_start: 3, line_end: 3, original: "CALL FOO", replacement: "CALL FOO2" };
const badEdit = { file: "erb\\A.ERB", line_start: 9, line_end: 9, original: "NOPE", replacement: "X" };

function patchHandlers(overrides = {}) {
  return {
    preview_diagnostic_patch: ({ request }) => request.edits.length === 2
      ? { epoch: request.epoch, applicable: false, overlapping: [], bases: [base], unified_diff: "",
        verified_edits: [{ ...goodEdit, status: "matched" }, { ...badEdit, status: "mismatch" }] }
      : { epoch: request.epoch, applicable: true, overlapping: [], bases: [base],
        unified_diff: "--- a/erb/A.ERB\n+++ b/erb/A.ERB\n@@ -3,1 +3,1 @@\n-CALL FOO\n+CALL FOO2\n",
        verified_edits: [{ ...goodEdit, status: "matched" }] },
    apply_diagnostic_patch: ({ request }) => ({
      entry: { id: "0001733500000000-0001", state: "applied", files: [] }, reload_recommended: true,
      suggested_reload_mode: "differential", source_revision: 3,
      files: [{ file: "erb/A.ERB", encoding: "legacy", codepage: "Shift_JIS", line_ending: "crlf", edits: [{ ...request.edits[0], status: "matched" }] }],
    }),
    undo_diagnostic_patch: () => ({ entry: { id: "0001733500000000-0001", state: "undone" }, reload_recommended: true,
      suggested_reload_mode: "differential", source_revision: 4 }),
    ...overrides,
  };
}

test("preview drops inapplicable edits, apply sends the bases, undo restores and offers a reload", async () => {
  const doc = testDocument();
  const { calls, invoke } = recorder(patchHandlers());
  const changes = [];
  const notes = [];
  const controls = createPatchControls(doc, {
    invoke, getEpoch: async () => 7, edits: [goodEdit, badEdit], origin: "llm_explanation", label: "未定義の関数 FOO",
    notify: (text) => notes.push(text), onChange: (result) => changes.push(result.source_revision),
  });
  await button(controls.root, "ファイルに適用").click();
  assert.deepEqual(calls.map(([cmd]) => cmd), ["preview_diagnostic_patch", "preview_diagnostic_patch"]);
  assert.deepEqual(calls[1][1].request, { epoch: 7, origin: "llm_explanation", edits: [goodEdit] });
  assert.match(controls.root.textContent, /適用できない修正 1 件を除外しました/);
  assert.match(controls.root.textContent, /erb\/A\.ERB Shift_JIS 等 \/ CRLF/);
  assert.match(controls.root.textContent, /-CALL FOO\n\+CALL FOO2\n/);
  assert.equal(button(controls.root, "適用する").disabled, false);

  await button(controls.root, "適用する").click();
  const [, applyArgs] = calls.find(([cmd]) => cmd === "apply_diagnostic_patch");
  assert.deepEqual(applyArgs.request, { epoch: 7, origin: "llm_explanation", edits: [goodEdit], bases: [base], label: "未定義の関数 FOO" });
  assert.equal(controls.state.phase, "applied");
  assert.match(controls.root.textContent, /ファイルに適用しました（1 ファイル）/);
  assert.ok(controls.root.textContent.includes(RELOAD_HINT));
  const reload = button(controls.root, "再読込");
  assert.deepEqual(reload.dataset, { diagAction: "reload", reloadMode: "differential" });
  assert.equal(button(controls.root, "ファイルに適用").disabled, true, "no second apply of the same patch");
  assert.deepEqual(byClass(controls.root, "diag-patch-files")[0].children[0].children[0].dataset, { file: "erb/A.ERB", line: "3" });

  await button(controls.root, "元に戻す").click();
  const [, undoArgs] = calls.find(([cmd]) => cmd === "undo_diagnostic_patch");
  assert.deepEqual(undoArgs, { request: { epoch: 7, entry_id: "0001733500000000-0001" } });
  assert.match(controls.root.textContent, /元に戻しました/);
  assert.ok(buttons(controls.root).some((b) => b.textContent === "再読込"));
  assert.deepEqual(changes, [3, 4]);
  assert.deepEqual(notes, ["ファイルに適用しました", "元に戻しました"]);
});

test("a stale preview error offers a fresh preview; an inapplicable patch cannot be applied", async () => {
  const doc = testDocument();
  let applies = 0;
  const { calls, invoke } = recorder(patchHandlers({
    apply_diagnostic_patch: () => {
      applies++;
      throw { code: "patch.stale_preview", message: { code: "patch.stale_preview", params: ["erb/A.ERB"],
        fallback_ja: "プレビュー後にファイルが変更されました。もう一度プレビューしてください: erb/A.ERB" }, retryable: false };
    },
  }));
  const controls = createPatchControls(doc, { invoke, getEpoch: () => 2, edits: [goodEdit] });
  await controls.preview();
  await button(controls.root, "適用する").click();
  assert.equal(applies, 1);
  assert.match(controls.root.textContent, /もう一度プレビューしてください/);
  await button(controls.root, "もう一度プレビュー").click();
  assert.equal(calls.filter(([cmd]) => cmd === "preview_diagnostic_patch").length, 2);
  assert.equal(controls.state.phase, "preview");

  const blocked = createPatchControls(doc, {
    invoke: async () => ({ epoch: 2, applicable: false, overlapping: [1], bases: [], unified_diff: "",
      verified_edits: [{ status: "matched" }, { status: "matched" }] }),
    getEpoch: () => 2, edits: [goodEdit],
  });
  await blocked.preview();
  assert.equal(button(blocked.root, "適用する").disabled, true);
  assert.match(blocked.root.textContent, /直接適用できません/);
  const noGame = createPatchControls(doc, { invoke: async () => assert.fail("no call"), getEpoch: () => null, edits: [goodEdit] });
  await noGame.preview();
  assert.match(noGame.root.textContent, /ゲームが読み込まれていません/);
});

// ------------------------------------------------------------------------------------------------
// AI panel and debug dialog wiring

function aiPanelHarness(handlers, state = { epoch: 7, snapshot: { loaded: true, epoch: 7 }, pending: null, busy: false }) {
  const doc = testDocument();
  const elements = new Map();
  const $ = (id) => {
    if (!elements.has(id)) {
      const element = doc.createElement(id === "ai-drawer" ? "aside" : "div");
      element.id = id;
      elements.set(id, element);
      doc.body.append(element);
    }
    return elements.get(id);
  };
  const { calls, invoke } = recorder(handlers);
  const toasts = [];
  const panel = createAiPanel({
    doc, win: null, $, invoke, viewport: doc.createElement("div"), viewportBox: doc.createElement("div"),
    input: doc.createElement("input"), getState: () => state, plainLog: () => "", focusInput() {},
    toast: (message) => toasts.push(message), guarded: (fn) => fn(),
  });
  return { doc, $, panel, calls, toasts };
}

test("diagnostic rows get quick-fix badges from one batch request and can be filtered", async () => {
  const { doc, $, panel, calls } = aiPanelHarness({
    analyze_diagnostics_batch: ({ request }) => ({
      epoch: request.epoch, source_revision: 0, truncated: false,
      entries: request.items.map((item) => ({ key: item.key, status: "done", category: "other", resolved_file: null, line: null,
        quick_fix_count: item.message === "fixable" ? 2 : 0, hint_count: 1 })),
    }),
  });
  const list = $("diag-list");
  const title = $("diag-title");
  const rows = ["fixable", "hint only"].map((message) => {
    const d = { level: "Warn", message, position: { filename: "erb/A.ERB", line_no: 3 } };
    const li = doc.createElement("li");
    li.className = "diag-item lvl-warn";
    li.append(panel.diagnosticAiControls(d, []));
    list.append(li);
    return li;
  });
  await settle();
  const batches = calls.filter(([cmd]) => cmd === "analyze_diagnostics_batch");
  assert.equal(batches.length, 1, "both rows share one request");
  assert.equal(batches[0][1].request.epoch, 7);
  assert.deepEqual(batches[0][1].request.items.map((i) => i.message), ["fixable", "hint only"]);
  const [badgeA, badgeB] = rows.map((row) => byClass(row, "diag-qf-badge")[0]);
  assert.equal(badgeA.textContent, "クイック修正 2 件");
  assert.equal(badgeA.hidden, false);
  assert.equal(badgeB.hidden, true, "no badge without quick fixes");

  const filter = byClass(title.parentNode, "diag-qf-filter")[0];
  assert.ok(filter, "filter installed next to the panel title");
  assert.match(filter.textContent, new RegExp(QUICK_FIX_FILTER_LABEL));
  const box = filter.children[0];
  box.checked = true;
  await box.dispatch("change");
  assert.deepEqual(rows.map((r) => r.hidden), [false, true]);
  box.checked = false;
  await box.dispatch("change");
  assert.deepEqual(rows.map((r) => r.hidden), [false, false]);

  // After an apply the badges are requested again for the new revision.
  panel.refreshQuickFixBadges(1);
  await settle();
  assert.equal(calls.filter(([cmd]) => cmd === "analyze_diagnostics_batch").length, 2);
});

test("badges are skipped without a loaded session and AI edits get an apply control", async () => {
  const none = aiPanelHarness({}, { snapshot: { loaded: false } });
  none.panel.diagnosticAiControls({ level: "Warn", message: "m", position: null });
  await settle();
  assert.ok(!none.calls.some(([cmd]) => cmd === "analyze_diagnostics_batch"), "no epoch, no request");

  const data = {
    summary: "s", root_cause: "r", cautions: [], fix_location: "script", confidence: "high", patch_snippet: "",
    edits: [goodEdit], unified_diff: "--- a/erb/A.ERB\n",
    verified_edits: [{ ...goodEdit, stated_line_start: 3, stated_line_end: 3, status: "matched" }],
  };
  const { panel, calls } = aiPanelHarness({
    explain_diagnostic: () => ({ ok: true, data }),
    analyze_diagnostics_batch: () => ({ entries: [] }),
    ...patchHandlers(),
  });
  const controls = panel.diagnosticAiControls({ level: "Warn", message: "未定義", position: null });
  await button(controls, "AI 解説").click();
  await button(controls, "ファイルに適用").click();
  const [, args] = calls.find(([cmd]) => cmd === "preview_diagnostic_patch");
  assert.deepEqual(args.request, { epoch: 7, origin: "llm_explanation", edits: [goodEdit] });
  await button(controls, "適用する").click();
  assert.ok(calls.some(([cmd]) => cmd === "apply_diagnostic_patch"));
  assert.equal(typeof panel.openSourceLocation, "function");
});

test("warning summary links each position and shows quick-fix badges", async () => {
  const doc = testDocument();
  const { calls, invoke } = recorder({
    get_llm_warning_summary: () => ({ total: 3, groups: [
      { key: "k", level: "Warn", source: "", sample: "未定義", count: 2, positions: ["ERB/A.ERB:3", "ERB/B.ERB:8"] },
      { key: "j", level: "Warn", source: "", sample: "その他", count: 1, positions: [] },
    ] }),
    analyze_diagnostics_batch: ({ request }) => ({ epoch: request.epoch, source_revision: 0, truncated: false,
      entries: request.items.map((item) => ({ key: item.key, status: "done", quick_fix_count: 1, hint_count: 0 })) }),
  });
  const { modal } = showDebugDialog({ doc, invoke, invokeAi: async () => ({ ok: false }), getEpoch: () => 5, uiLang: "ja" });
  await button(modal.body, "警告サマリー").click();
  await settle();
  const links = byClass(modal.body, "diag-pos");
  assert.deepEqual(links.map((l) => l.dataset), [{ file: "ERB/A.ERB", line: "3" }, { file: "ERB/B.ERB", line: "8" }]);
  assert.match(modal.body.textContent, /ERB\/A\.ERB:3, ERB\/B\.ERB:8/);
  const [, batch] = calls.find(([cmd]) => cmd === "analyze_diagnostics_batch");
  assert.deepEqual(batch.request, { epoch: 5, items: [{ key: "g0", level: "Warn", message: "未定義", position: { filename: "ERB/A.ERB", line_no: 3 } }] });
  const badges = byClass(modal.body, "diag-qf-badge");
  assert.deepEqual(badges.map((b) => [b.textContent, b.hidden]), [["クイック修正 1 件", false], ["", true]]);
});
