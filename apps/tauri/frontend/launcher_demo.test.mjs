import test from "node:test";
import assert from "node:assert/strict";
import { initDemoLauncher } from "./launcher-demo.mjs";

function makeDoc({ withActions = true } = {}) {
  const byId = new Map();
  const mk = (tag) => {
    const el = {
      tag, id: "", textContent: "", title: "", type: "", className: "", children: [], listeners: {},
      addEventListener(ev, fn) { this.listeners[ev] = fn; },
      appendChild(child) { this.children.push(child); if (child.id) byId.set(child.id, child); return child; },
    };
    return el;
  };
  const actions = mk("div");
  if (withActions) byId.set("launcher-actions", actions);
  return {
    actions,
    createElement: mk,
    getElementById: (id) => byId.get(id) ?? null,
    querySelector: () => null,
  };
}

test("adds the demo button and opens the bundled path on click", async () => {
  const doc = makeDoc();
  const opened = [];
  const calls = [];
  const invoke = async (cmd) => { calls.push(cmd); return "C:\\app\\examples\\llm-demo"; };
  const btn = await initDemoLauncher({ doc, invoke, openGame: (p) => opened.push(p), toast: () => {} });
  assert.equal(btn.id, "launcher-demo-btn");
  assert.equal(btn.className, "secondary");
  assert.equal(btn.textContent, "デモを遊ぶ（喫茶ひだまり）");
  assert.equal(btn.title, "同梱のデモバリアント（喫茶ひだまり）を開きます");
  assert.equal(doc.actions.children.length, 1);
  await btn.listeners.click();
  assert.deepEqual(opened, ["C:\\app\\examples\\llm-demo"]);
  assert.ok(calls.every((c) => c === "get_bundled_demo_path"));
});

test("is idempotent, including concurrent calls", async () => {
  const doc = makeDoc();
  let n = 0;
  const invoke = async () => { n += 1; return "/demo"; };
  const args = { doc, invoke, openGame() {}, toast() {} };
  const [a, b] = await Promise.all([initDemoLauncher(args), initDemoLauncher(args)]);
  await initDemoLauncher(args);
  assert.equal(a, b);
  assert.equal(doc.actions.children.length, 1);
  assert.equal(n, 1);
});

test("adds nothing when no demo is bundled or the lookup fails", async () => {
  for (const invoke of [async () => null, async () => "", async () => { throw new Error("x"); }]) {
    const doc = makeDoc();
    const btn = await initDemoLauncher({ doc, invoke, openGame() {}, toast() {} });
    assert.equal(btn, null);
    assert.equal(doc.actions.children.length, 0);
  }
});

test("toasts instead of opening when the demo disappears before click", async () => {
  const doc = makeDoc();
  let path = "/demo";
  const toasts = [];
  const opened = [];
  const btn = await initDemoLauncher({ doc, invoke: async () => path, openGame: (p) => opened.push(p), toast: (m) => toasts.push(m) });
  path = null;
  await btn.listeners.click();
  assert.deepEqual(opened, []);
  assert.deepEqual(toasts, ["同梱デモが見つかりませんでした。"]);
});

test("does nothing when the launcher actions container is missing", async () => {
  const doc = makeDoc({ withActions: false });
  assert.equal(await initDemoLauncher({ doc, invoke: async () => "/demo", openGame() {}, toast() {} }), null);
});
