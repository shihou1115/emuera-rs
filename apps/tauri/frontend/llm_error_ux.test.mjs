// llm_error_ux.test.mjs — structured LLM error banners, warning badges, circuit breaker and diagnostic trace UX.

import { test } from "node:test";
import assert from "node:assert/strict";

import {
  RECOVERY_LABELS, recoveryActionsFor, errorBannerModel, renderErrorBanner, renderWarningBadges,
  renderCircuitBanner, redactSecrets, filterTraces, formatTraceMetrics, summarizeTraces, tracesToText, uiMessageText,
} from "./dialogs-llm.mjs";
import { groupWarnings, showDebugDialog } from "./dialogs-debug.mjs";
import { comfyErrorHint } from "./comfy-panel.mjs";
import { createAiPanel } from "./ai-panel.mjs";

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

const timeoutDetail = {
  kind: "timeout", retryable: true, recovery: "retry",
  message: { code: "llm.error.timeout", params: ["timed out"], fallback_ja: "リクエストがタイムアウトしました: timed out" },
};

test("recovery actions follow the detail and keep the Japanese labels", () => {
  assert.deepEqual(RECOVERY_LABELS, {
    retry: "再試行", open_llm_settings: "LLM 接続設定を開く", refresh_models: "モデル一覧を再取得",
    switch_offline: "一時オフライン", open_comfy_settings: "画像生成設定を開く",
  });
  assert.deepEqual(recoveryActionsFor(timeoutDetail), ["retry", "switch_offline"]);
  assert.deepEqual(recoveryActionsFor({ kind: "model_not_found", retryable: false, recovery: "refresh_models",
    message: { code: "llm.error.model_not_found" } }), ["refresh_models", "open_llm_settings"]);
  assert.deepEqual(recoveryActionsFor({ kind: "connection_refused", retryable: true, recovery: "open_comfy_settings",
    message: { code: "comfy.error.connection_refused" } }), ["open_comfy_settings", "retry"]);
  assert.deepEqual(recoveryActionsFor(null), []);
  assert.equal(errorBannerModel({ ok: false, error: "x" }), null);
  assert.equal(errorBannerModel({ error_detail: timeoutDetail }).text, "リクエストがタイムアウトしました: timed out");
  assert.equal(uiMessageText({ code: "only.code" }), "only.code");
});

test("error banner renders the cause and 1-click recovery buttons that call their handlers", async () => {
  const doc = testDocument();
  const host = doc.createElement("div");
  const calls = [];
  const banner = renderErrorBanner(doc, host, { error_detail: timeoutDetail }, {
    retry: () => calls.push("retry"), switch_offline: () => calls.push("offline"),
  });
  assert.equal(banner.role, "alert");
  assert.equal(banner.dataset.kind, "timeout");
  assert.match(host.textContent, /タイムアウト/);
  assert.deepEqual(buttons(host).map((b) => b.textContent), ["再試行", "一時オフライン", "閉じる"]);
  await button(host, "再試行").click();
  assert.deepEqual(calls, ["retry"]);
  assert.equal(host.children.length, 0, "the banner closes when an action runs");
  renderErrorBanner(doc, host, { error_detail: timeoutDetail }, {});
  assert.deepEqual(buttons(host).map((b) => b.textContent), ["閉じる"], "actions without a handler are hidden");
  await button(host, "閉じる").click();
  assert.equal(host.children.length, 0);
});

test("warning badges merge duplicates and circuit banner resumes", async () => {
  const doc = testDocument();
  const host = doc.createElement("div");
  const fallback = { code: "llm.warning.response_format_fallback", params: [], fallback_ja: "JSON 抽出に切り替えました" };
  assert.equal(renderWarningBadges(doc, host, [fallback, fallback, { code: "llm.warning.context_truncated", fallback_ja: "省略しました" }]), 2);
  assert.deepEqual(host.children.map((b) => b.textContent), ["⚠ JSON 抽出に切り替えました ×2", "⚠ 省略しました"]);
  assert.equal(host.children[0].dataset.code, "llm.warning.response_format_fallback");
  assert.equal(renderWarningBadges(doc, host, undefined), 0);

  let resumed = 0;
  assert.equal(renderCircuitBanner(doc, host, { paused: false }), null);
  renderCircuitBanner(doc, host, { paused: true, failures: 3 }, () => resumed++);
  assert.match(host.textContent, /3 回続けて失敗/);
  await button(host, "字幕を再開").click();
  assert.equal(resumed, 1);
  renderCircuitBanner(doc, host, { offline: true }, () => resumed++);
  assert.ok(button(host, "オンラインに戻す"));
});

test("traces are filtered and copied with secrets redacted", () => {
  const traces = [
    { feature: "translate", elapsed_ms: 5, error: "HTTP 401: bad key sk-live-123456", raw_snippet: "Bearer abcdefghij",
      error_detail: { kind: "unauthorized", message: { fallback_ja: "認証に失敗しました" } } },
    { feature: "explain_term", elapsed_ms: 3, warnings: [{ code: "llm.warning.output_truncated", fallback_ja: "打ち切り" }],
      prompt_summary: '{"api_key": "plain-secret-value"}' },
    { feature: "filter_choices", elapsed_ms: 1 },
  ];
  assert.deepEqual(filterTraces(traces, "error").map((t) => t.feature), ["translate"]);
  assert.deepEqual(filterTraces(traces, "warning").map((t) => t.feature), ["explain_term"]);
  assert.equal(filterTraces(traces).length, 3);
  assert.deepEqual(filterTraces(null), []);
  const text = tracesToText(traces, ["filter_choices-secret"]);
  for (const secret of ["sk-live-123456", "abcdefghij", "plain-secret-value"]) assert.ok(!text.includes(secret), secret);
  assert.match(text, /error_kind: unauthorized/);
  assert.match(text, /warning: 打ち切り/);
  assert.equal(redactSecrets("token=abc123 my-key", ["my-key"]), "token=<redacted> <redacted>");
});

test("groupWarnings folds repeated diagnostics ignoring numbers", () => {
  const groups = groupWarnings([
    { level: "Warn", message: "未定義の変数 A:1", position: { filename: "A.ERB", line_no: 10 } },
    { level: "Error", message: "構文エラー" },
    { level: "Warn", message: "未定義の変数 A:22", position: "A.ERB:12" },
    { level: "Warn", message: "未定義の変数  A:3", position: { filename: "A.ERB", line_no: 10 } },
  ]);
  assert.equal(groups.length, 2);
  assert.deepEqual({ ...groups[0], key: undefined }, {
    key: undefined, level: "Warn", source: "", sample: "未定義の変数 A:1", count: 3, positions: ["A.ERB:10", "A.ERB:12"],
  });
  assert.deepEqual(groupWarnings(undefined), []);
});

test("debug dialog filters the AI trace viewer and copies a redacted trace", async () => {
  const doc = testDocument();
  const copied = [];
  const { modal } = showDebugDialog({
    doc, writeClipboard: async (text) => copied.push(text),
    invoke: async (cmd) => {
      if (cmd === "get_llm_traces") return [
        { feature: "失敗機能", elapsed_ms: 9, is_remote: true, error: "HTTP 401 sk-secret-777777",
          error_detail: { kind: "unauthorized", message: { fallback_ja: "認証に失敗しました" } } },
        { feature: "警告機能", elapsed_ms: 2, warnings: [{ code: "llm.warning.output_truncated", fallback_ja: "打ち切られました" }] },
      ];
      return {};
    },
    invokeAi: async () => ({ ok: true, data: {} }),
  });
  await button(modal.body, "LLM トレース").click();
  assert.match(modal.body.textContent, /原因: unauthorized — 認証に失敗しました/);
  assert.match(modal.body.textContent, /⚠ 打ち切られました/);
  const [filter] = modal.body.findAll((n) => n["aria-label"] === "トレースの絞り込み");
  filter.value = "warning";
  await filter.dispatch("change");
  assert.ok(!modal.body.textContent.includes("失敗機能"));
  assert.ok(modal.body.textContent.includes("警告機能"));
  filter.value = "error";
  await filter.dispatch("change");
  assert.ok(modal.body.textContent.includes("失敗機能") && !modal.body.textContent.includes("警告機能"));
  await button(modal.body, "トレースをコピー").click();
  assert.equal(copied.length, 1);
  assert.ok(copied[0].includes("失敗機能") && !copied[0].includes("sk-secret-777777"));
  assert.match(modal.body.textContent, /マスクしてコピーしました/);
});

test("warning summary groups warnings, explains in the UI language and copies the patch", async () => {
  const doc = testDocument();
  const copied = [];
  const aiCalls = [];
  const { modal } = showDebugDialog({
    doc, uiLang: "zh-TW", writeClipboard: async (text) => copied.push(text),
    invoke: async (cmd) => cmd === "get_llm_warning_summary"
      ? { total: 3, groups: [{ key: "k", level: "Warn", source: "llm_memory", sample: "LLM メモリが壊れています", count: 3, positions: ["a.json"] }] }
      : {},
    invokeAi: async (cmd, args) => {
      aiCalls.push([cmd, args]);
      return { ok: true, data: { summary: "摘要", root_cause: "原因", patch_snippet: "PRINTL fixed", cautions: ["注意"] } };
    },
  });
  await button(modal.body, "警告サマリー").click();
  assert.match(modal.body.textContent, /警告 3 件（1 種類）/);
  assert.match(modal.body.textContent, /警告 ×3/);
  await button(modal.body, "AI 解説").click();
  assert.deepEqual(aiCalls, [["explain_diagnostic",
    { level: "Warn", message: "LLM メモリが壊れています", position: null, ui_lang: "zh-TW" }]]);
  assert.match(modal.body.textContent, /概要 摘要原因 原因PRINTL fixed注意点 注意/);
  await button(modal.body, "パッチをコピー").click();
  assert.deepEqual(copied, ["PRINTL fixed"]);
  await button(modal.body, "再集計").click();
  assert.match(modal.body.textContent, /警告 ×3/);
});

test("comfy error hints name the classified cause", () => {
  assert.match(comfyErrorHint("timeout"), /タイムアウト/);
  assert.match(comfyErrorHint("connection_refused"), /接続できません/);
  assert.match(comfyErrorHint("model_not_found"), /モデルまたはノード/);
  assert.match(comfyErrorHint("api"), /エラー/);
});

function aiPanelHarness(handler) {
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
  const calls = [];
  const toasts = [];
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    return handler(cmd, args);
  };
  const state = { snapshot: { loaded: true }, pending: { input_type: "IntValue" }, busy: false, console: { version: 1 } };
  const viewport = doc.createElement("div");
  const panel = createAiPanel({
    doc, win: null, $, invoke, viewport, viewportBox: doc.createElement("div"),
    input: doc.createElement("input"), getState: () => state, plainLog: () => "", focusInput() {},
    toast: (message) => toasts.push(message), guarded: (fn) => fn(),
  });
  return { doc, $, panel, calls, toasts, viewport, state };
}

test("screen translation runs while the game waits for Enter and outlives the next input", async () => {
  let reply;
  const { doc, $, panel, calls, viewport, state } = aiPanelHarness((cmd) => {
    if (cmd === "get_llm_config") return { enabled: true, base_url: "http://127.0.0.1:1234/v1", translate_lang: "ja" };
    if (cmd === "translate_text") return new Promise((resolve) => { reply = resolve; });
    return {};
  });
  const rect = () => ({ top: 0, bottom: 20, left: 0, right: 100, width: 100, height: 20 });
  const chunk = doc.createElement("div");
  chunk.className = "line-chunk";
  const span = doc.createElement("span");
  span.className = "game-text";
  span.textContent = "Good morning.";
  chunk.append(span);
  viewport.append(chunk);
  for (const el of [viewport, chunk, span]) el.getBoundingClientRect = rect;
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
  const sent = () => calls.filter(([cmd]) => cmd === "translate_text");
  $("ai-screen-translation").checked = true;
  $("ai-drawer").classList.add("hidden");
  state.pending = { input_type: "EnterKey" };
  state.aiInputSensitive = true;
  panel.syncAiState();
  await panel.toggleSubtitle();
  assert.equal($("ai-drawer").classList.contains("hidden"), true, "the panel does not cover the game");
  assert.deepEqual(sent()[0][1].screen_lines, ["Good morning."]);
  panel.cancelBeforeInput();
  panel.syncAiState();
  assert.equal(sent().length, 1);
  assert.ok(!calls.some(([cmd]) => cmd === "cancel_llm_request"));
  reply({ ok: true, data: { translated_text: "1|おはよう。" } });
  await flush();
  assert.equal(span.textContent, "おはよう。");
  await panel.toggleSubtitle();
  assert.equal(span.textContent, "Good morning.");
});

test("AI panel shows a structured error banner whose retry re-runs the request", async () => {
  let attempt = 0;
  const { $, panel, calls, toasts } = aiPanelHarness((cmd) => {
    if (cmd !== "explain_term") return {};
    attempt++;
    return attempt === 1
      ? { ok: false, error: "timed out", error_detail: timeoutDetail, warnings: [], circuit_paused: false }
      : { ok: true, data: { text: "説明" }, warnings: [{ code: "llm.warning.output_truncated", fallback_ja: "打ち切り" }] };
  });
  const output = $("ai-term-result");
  await panel.runAi("term", "explain_term", "explain_term", { selected_text: "語" }, {
    output, onData: (data) => { output.textContent = data.text; },
  });
  const drawer = $("ai-drawer");
  assert.equal(output.textContent, "timed out");
  assert.deepEqual(toasts, ["timed out"]);
  assert.match(drawer.textContent, /リクエストがタイムアウトしました/);
  await button(drawer, "再試行").click();
  assert.equal(calls.filter(([cmd]) => cmd === "explain_term").length, 2);
  assert.equal(output.textContent, "説明");
  assert.ok(!drawer.textContent.includes("タイムアウト"), "success clears the banner");
  assert.match(drawer.textContent, /⚠ 打ち切り/);
  assert.equal($("ai-status").textContent, "完了（警告あり）");
});

test("AI panel pauses on an open circuit and resumes via reset_llm_circuit", async () => {
  const { $, panel, calls } = aiPanelHarness((cmd) => {
    if (cmd === "translate_text") return { ok: false, circuit_paused: true, error: "一時停止",
      error_detail: { kind: "server_error", retryable: true, recovery: "retry",
        message: { code: "llm.circuit.paused", params: ["3"], fallback_ja: "リアルタイム字幕を一時停止しました" } } };
    if (cmd === "reset_llm_circuit") return { paused: false, consecutive_failures: 0, threshold: 3 };
    return {};
  });
  await panel.runAi("subtitle", "translate_text", "translate", { since_line: 0 }, { output: $("ai-subtitle-result"), automatic: true });
  assert.deepEqual(panel.llmPauseState(), { circuitPaused: true, offline: false, failures: 3 });
  const drawer = $("ai-drawer");
  assert.match(drawer.textContent, /3 回続けて失敗/);
  await button(drawer, "字幕を再開").click();
  assert.ok(calls.some(([cmd]) => cmd === "reset_llm_circuit"));
  assert.deepEqual(panel.llmPauseState(), { circuitPaused: false, offline: false, failures: 0 });
  assert.ok(!drawer.textContent.includes("続けて失敗"));
});

const circuitOpenOutcome = { ok: false, circuit_paused: true, error: "一時停止",
  error_detail: { kind: "server_error", retryable: true, recovery: "retry",
    message: { code: "llm.circuit.paused", params: ["3"], fallback_ja: "リアルタイム字幕を一時停止しました" } } };

test("saving LLM settings resets an open circuit breaker and clears its banner", async () => {
  const { $, panel, calls } = aiPanelHarness((cmd) => {
    if (cmd === "translate_text") return circuitOpenOutcome;
    if (cmd === "reset_llm_circuit") return { paused: false, consecutive_failures: 0, threshold: 3 };
    return {};
  });
  await panel.runAi("subtitle", "translate_text", "translate", { since_line: 0 }, { output: $("ai-subtitle-result"), automatic: true });
  const drawer = $("ai-drawer");
  assert.deepEqual(panel.llmPauseState(), { circuitPaused: true, offline: false, failures: 3 });
  assert.match(drawer.textContent, /3 回続けて失敗/);
  panel.showErrorBanner({ ok: false, error: "timed out", error_detail: timeoutDetail }, () => {});
  assert.equal(drawer.querySelectorAll(".llm-error-banner").length, 1);

  await panel.onLlmConfigSaved({ enabled: true, model: "new-model" });
  assert.ok(calls.some(([cmd]) => cmd === "reset_llm_circuit"), "backend circuit is reset");
  assert.deepEqual(panel.llmPauseState(), { circuitPaused: false, offline: false, failures: 0 });
  assert.ok(!drawer.textContent.includes("続けて失敗"), "circuit banner is gone");
  assert.equal(drawer.querySelectorAll(".llm-error-banner").length, 0, "error banner is cleared");
});

test("saving LLM settings tolerates a missing or failing reset_llm_circuit handler", async () => {
  const { $, panel } = aiPanelHarness((cmd) => {
    if (cmd === "translate_text") return circuitOpenOutcome;
    if (cmd === "reset_llm_circuit") throw new Error("unknown command reset_llm_circuit");
    return {};
  });
  await panel.runAi("subtitle", "translate_text", "translate", { since_line: 0 }, { output: $("ai-subtitle-result"), automatic: true });
  await assert.doesNotReject(panel.onLlmConfigSaved({ enabled: true }));
  assert.deepEqual(panel.llmPauseState(), { circuitPaused: false, offline: false, failures: 0 });
  assert.ok(!$("ai-drawer").textContent.includes("続けて失敗"));
});

test("stale in-flight failures from before saving LLM settings do not re-open the circuit", async () => {
  let resolveStale;
  const stalePromise = new Promise((resolve) => { resolveStale = resolve; });
  const { $, panel } = aiPanelHarness((cmd) => (cmd === "translate_text" ? stalePromise : {}));
  const pending = panel.runAi("subtitle", "translate_text", "translate", { since_line: 0 }, {
    output: $("ai-subtitle-result"), automatic: true,
  });
  await panel.onLlmConfigSaved({ enabled: true, model: "new-model" });
  resolveStale(circuitOpenOutcome);
  await pending;
  assert.deepEqual(panel.llmPauseState(), { circuitPaused: false, offline: false, failures: 0 });
  assert.ok(!$("ai-drawer").textContent.includes("続けて失敗"));
  assert.equal($("ai-drawer").querySelectorAll(".llm-error-banner").length, 0);
});

test("saving LLM settings keeps the manual offline switch", async () => {
  const { $, panel } = aiPanelHarness((cmd) => cmd === "explain_term"
    ? { ok: false, error: "refused", error_detail: { kind: "connection_refused", retryable: true, recovery: "switch_offline",
      message: { code: "llm.error.connection_refused", fallback_ja: "サーバーに接続できませんでした" } } }
    : {});
  await panel.runAi("term", "explain_term", "explain_term", {}, { output: $("ai-term-result") });
  const drawer = $("ai-drawer");
  await button(drawer, "一時オフライン").click();
  await panel.onLlmConfigSaved({ enabled: true });
  assert.equal(panel.llmPauseState().offline, true);
  assert.match(drawer.textContent, /一時オフライン中/);
  assert.ok(!drawer.textContent.includes("サーバーに接続できませんでした"));
});

test("AI panel offline switch stops automatic requests until resumed", async () => {
  const { $, panel } = aiPanelHarness((cmd) => cmd === "explain_term"
    ? { ok: false, error: "refused", error_detail: { kind: "connection_refused", retryable: true, recovery: "switch_offline",
      message: { code: "llm.error.connection_refused", fallback_ja: "サーバーに接続できませんでした" } } }
    : {});
  await panel.runAi("term", "explain_term", "explain_term", {}, { output: $("ai-term-result") });
  const drawer = $("ai-drawer");
  await button(drawer, "一時オフライン").click();
  assert.equal(panel.llmPauseState().offline, true);
  assert.match(drawer.textContent, /一時オフライン中/);
  await button(drawer, "オンラインに戻す").click();
  assert.equal(panel.llmPauseState().offline, false);
});

test("diagnostic AI explanation sends the UI language", async () => {
  const { panel, calls } = aiPanelHarness((cmd) => cmd === "explain_diagnostic"
    ? { ok: true, data: { summary: "s", root_cause: "r", patch_snippet: "p", cautions: [] } }
    : {});
  const controls = panel.diagnosticAiControls({ level: "Warn", message: "msg", position: null });
  await button(controls, "AI 解説").click();
  const [, args] = calls.find(([cmd]) => cmd === "explain_diagnostic");
  assert.equal(args.ui_lang, "ja");
  assert.equal(args.message, "msg");
  assert.ok(!("related" in args), "no related key without a group");
});

test("diagnostic AI explanation sends the same-cause group and renders verified edits", async () => {
  const data = {
    summary: "s", root_cause: "r", cautions: [], fix_location: "script", confidence: "medium", patch_snippet: "snippet",
    edits: [{ file: "ERB/A.ERB", line_start: 3, line_end: 3, original: "CALL FOO", replacement: "CALL FOO2" }],
    verified_edits: [{ file: "ERB/A.ERB", line_start: 3, line_end: 3, stated_line_start: 3, stated_line_end: 3,
      original: "CALL FOO", replacement: "CALL FOO2", status: "matched" }],
    unified_diff: "--- a/ERB/A.ERB\n+++ b/ERB/A.ERB\n",
  };
  const { panel, calls } = aiPanelHarness((cmd) => cmd === "explain_diagnostic"
    ? { ok: true, data, warnings: [{ code: "llm.warning.context_truncated", fallback_ja: "コンテキストを短縮しました" }] }
    : {});
  const d = { level: "Warn", message: "未定義の関数 FOO", position: { filename: "ERB/A.ERB", line_no: 3 } };
  const related = [{ message: "未定義の関数 FOO", position: { filename: "ERB/B.ERB", line_no: 8 } }];
  panel.diagnosticAiControls(d, []);
  const controls = panel.diagnosticAiControls(d, related); // re-render with a grown group keeps the controls
  await button(controls, "AI 解説").click();
  const [, args] = calls.find(([cmd]) => cmd === "explain_diagnostic");
  assert.deepEqual(args.related, related);
  assert.deepEqual(args.position, d.position);
  assert.match(controls.textContent, /スクリプトを修正確信度: 中/);
  assert.match(controls.textContent, /ERB\/A\.ERB:3照合済み-CALL FOO\n\+CALL FOO2\n/);
  assert.match(controls.textContent, /⚠ コンテキストを短縮しました/);
  assert.equal(button(controls, "パッチをコピー").disabled, false);
});

test("expanding the static analysis shows quick fixes once and tolerates a missing command", async () => {
  let analyses = 0;
  const { panel } = aiPanelHarness((cmd, args) => {
    if (cmd !== "analyze_diagnostic") return {};
    analyses++;
    assert.deepEqual(args, { level: "Warn", message: "m", position: null });
    return { category: "unknown_function", quick_fixes: [
      { kind: "rename", label: "FOO2 に置換", edit: { file: "ERB/A.ERB", line: 3, original: "CALL FOO", replacement: "CALL FOO2" } },
    ] };
  });
  const controls = panel.diagnosticAiControls({ level: "Warn", message: "m", position: null });
  const details = controls.findAll((n) => n.className === "diag-analysis")[0];
  assert.ok(details, "static analysis section");
  details.open = true;
  await details.dispatch("toggle");
  await details.dispatch("toggle");
  assert.equal(analyses, 1);
  assert.match(details.textContent, /FOO2 に置換ERB\/A\.ERB:3-CALL FOO\n\+CALL FOO2\n置換後をコピー/);

  const failing = aiPanelHarness((cmd) => { if (cmd === "analyze_diagnostic") throw new Error("unknown command"); return {}; });
  const other = failing.panel.diagnosticAiControls({ level: "Warn", message: "m", position: null });
  const section = other.findAll((n) => n.className === "diag-analysis")[0];
  section.open = true;
  await section.dispatch("toggle");
  assert.match(section.textContent, /静的解析を利用できません/);
});

test("warning summary sends parsed group positions as position and related", async () => {
  const doc = testDocument();
  const aiCalls = [];
  const { modal } = showDebugDialog({
    doc, uiLang: "en",
    invoke: async (cmd) => cmd === "get_llm_warning_summary"
      ? { total: 3, groups: [{ key: "k", level: "Warn", source: "", sample: "未定義", count: 3, positions: ["ERB/A.ERB:3", "ERB/B.ERB:8", "x"] }] }
      : {},
    invokeAi: async (cmd, args) => {
      aiCalls.push(args);
      return { ok: true, data: { summary: "s", root_cause: "r", patch_snippet: "", cautions: [], fix_location: "engine", confidence: "low", edits: [] } };
    },
  });
  await button(modal.body, "警告サマリー").click();
  await button(modal.body, "AI 解説").click();
  assert.deepEqual(aiCalls[0].position, { filename: "ERB/A.ERB", line_no: 3 });
  assert.deepEqual(aiCalls[0].related, [{ message: "未定義", position: { filename: "ERB/B.ERB", line_no: 8 } }]);
  assert.match(modal.body.textContent, /エンジン側の問題確信度: 低emuera-rs（エンジン）側の非互換/);
  assert.equal(button(modal.body, "パッチをコピー").disabled, true);
});

test("AI panel supports scene Q&A, inline language switching, subtitle overlay, glossary and bookmark history", async () => {
  const calls = [];
  const doc = testDocument();
  const elements = new Map();
  const $ = (id) => {
    if (!elements.has(id)) {
      const node = doc.createElement(id === "ai-drawer" ? "aside" : "div");
      node.id = id;
      if (id === "ai-subtitle-overlay-toggle") node.checked = true;
      elements.set(id, node);
      doc.body.append(node);
    }
    return elements.get(id);
  };
  let savedGlossary = [];
  let bookmark = {
    game_key: "g", game_title: "Demo", rolling_summary: "Current", last_summarized_lines: 5, updated_at: 10,
    slots: {}, last_source: "ai",
    history: [{ summary: "Older", last_summarized_lines: 2, updated_at: 5, source: "manual" }],
  };
  const state = { snapshot: { loaded: true, epoch: 1 }, pending: { input_type: "IntValue" }, busy: false, console: { version: 2 } };
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_llm_config") return { enabled: true, base_url: "http://127.0.0.1:1234/v1", translate_lang: "ja" };
    if (cmd === "ask_scene_question") return { ok: true, epoch: 1, data: { text: "Scene answer" } };
    if (cmd === "translate_text") return { ok: true, epoch: 1, data: { translated_text: "Hello!", total_lines: 1, unchanged: false } };
    if (cmd === "get_translation_glossary") return { entries: savedGlossary };
    if (cmd === "save_translation_glossary") { savedGlossary = args.entries; return { entries: savedGlossary }; }
    if (cmd === "get_story_bookmarks") return bookmark;
    if (cmd === "save_story_bookmark") {
      bookmark = { ...bookmark, rolling_summary: args.summary, history: [{ summary: "Current", source: "ai" }, ...bookmark.history] };
      return bookmark;
    }
    if (cmd === "restore_story_bookmark") {
      bookmark = { ...bookmark, rolling_summary: "Older", last_source: "restore" };
      return bookmark;
    }
    return {};
  };
  const panel = createAiPanel({
    doc, win: null, $, invoke, viewport: doc.createElement("div"), viewportBox: doc.createElement("div"),
    input: doc.createElement("input"), getState: () => state, plainLog: () => "こんにちは", focusInput() {},
    toast() {}, guarded: (fn) => fn(),
  });

  // Scene Q&A
  $("ai-scene-question").value = "誰がいますか？";
  await panel.askSceneQuestion();
  assert.equal($("ai-term-result").textContent, "Scene answer");
  const askCall = calls.find(([cmd]) => cmd === "ask_scene_question");
  assert.equal(askCall[1].question, "誰がいますか？");
  assert.equal(askCall[1].ui_lang, "ja");

  // Live subtitles + inline language switch + overlay visibility
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
  await panel.toggleSubtitle();
  await flush();
  assert.equal($("ai-subtitle-overlay").classList.contains("hidden"), true, "overlay stays hidden while drawer is open");
  assert.equal($("ai-subtitle-overlay-text").textContent, "Hello!");
  $("ai-drawer").classList.add("hidden");
  panel.syncSubtitleOverlay();
  assert.equal($("ai-subtitle-overlay").classList.contains("hidden"), false, "overlay shows when drawer closes");
  await $("ai-subtitle-overlay-hide").click();
  assert.equal($("ai-subtitle-overlay").classList.contains("hidden"), true);
  assert.equal($("ai-subtitle-overlay-toggle").checked, false);

  panel.setTranslateLang("en", true);
  await flush();
  assert.equal($("ai-term-lang").value, "en");
  assert.equal($("ai-subtitle-lang").value, "en");
  assert.equal(calls.filter(([cmd]) => cmd === "translate_text").at(-1)[1].target_lang, "en");

  // Custom glossary add & delete
  $("ai-glossary-source").value = "Cafe";
  $("ai-glossary-target").value = "喫茶";
  $("ai-glossary-note").value = "店";
  await $("ai-glossary-add").click();
  assert.deepEqual(savedGlossary, [{ source: "Cafe", target: "喫茶", note: "店" }]);
  assert.match($("ai-glossary-list").textContent, /Cafe => 喫茶 \(店\)/);
  await button($("ai-glossary-list"), "削除").click();
  assert.deepEqual(savedGlossary, []);

  // Bookmark manual edit & history restore
  await panel.refreshBookmarks();
  await $("ai-story-edit").click();
  assert.equal($("ai-story-editor").value, "Current");
  $("ai-story-editor").value = "Manual summary";
  await $("ai-story-save").click();
  assert.equal($("ai-story-summary").textContent, "Manual summary");
  assert.match($("ai-story-history").textContent, /Current/);
  await button($("ai-story-history"), "この版を復元").click();
  assert.equal($("ai-story-summary").textContent, "Older");
  assert.match($("ai-story-status").textContent, /復元しました/);
});

test("trace token metrics and summary format and render cleanly in debug dialog", async () => {
  const traces = [
    { feature: "explain_term", elapsed_ms: 500, prompt_tokens: 100, completion_tokens: 50, tokens_per_sec: 100.0 },
    { feature: "translate", elapsed_ms: 1000, prompt_tokens: 40, completion_tokens: 20, tokens_per_sec: 20.0 },
  ];
  assert.equal(formatTraceMetrics(traces[0]), "入力 100 / 出力 50 tok (100.0 tok/s)");
  assert.equal(formatTraceMetrics({ prompt_tokens: 12, completion_tokens: 3 }), "入力 12 / 出力 3 tok");
  assert.equal(formatTraceMetrics({}), "");
  assert.deepEqual(summarizeTraces(traces), {
    count: 2, hasTokens: true, totalPromptTokens: 140, totalCompletionTokens: 70, avgTokensPerSec: 60.0, avgElapsedMs: 750,
  });
  assert.match(tracesToText(traces), /tokens: in=100 out=50 \(100\.0 tok\/s\)/);

  const doc = testDocument();
  const { modal } = showDebugDialog({
    doc,
    invoke: async (cmd) => (cmd === "get_llm_traces" ? traces : {}),
    invokeAi: async () => ({ ok: true, data: {} }),
  });
  await button(modal.body, "LLM トレース").click();
  assert.match(modal.body.textContent, /2 件 \/ 合計 入力 140・出力 70 tok \/ 平均 60\.0 tok\/s/);
  assert.match(modal.body.textContent, /入力 100 \/ 出力 50 tok \(100\.0 tok\/s\)/);
});

test("comfy panel helpers parse size/seed, guard auto-illustrate, and detect scene changes", async () => {
  const { parseImageSize, parseImageSeed, canAutoIllustrate, sceneChangeSignature } = await import("./comfy-panel.mjs");
  assert.deepEqual(parseImageSize("768x1024"), { width: 768, height: 1024 });
  assert.deepEqual(parseImageSize("bad"), { width: null, height: null });
  assert.equal(parseImageSeed("42"), 42);
  assert.equal(parseImageSeed("-1"), null);
  assert.equal(parseImageSeed(""), null);

  const state = { snapshot: { loaded: true }, pending: { input_type: "IntValue" }, busy: false, quit: false };
  const localCfg = {
    enabled: true,
    base_url: "http://127.0.0.1:1234/v1",
    remote_policy: "local_only",
    comfyui: { enabled: true, base_url: "http://127.0.0.1:8188", remote_policy: "local_only" },
  };
  assert.equal(canAutoIllustrate(state, localCfg, {}), true);
  assert.equal(canAutoIllustrate(state, localCfg, { paused: true }), false);
  assert.equal(canAutoIllustrate(state, localCfg, { offline: true }), false);
  assert.equal(canAutoIllustrate(state, { ...localCfg, profiles: { image_prompt: { base_url: "https://api.example/v1" } } }, {}), false);
  assert.equal(canAutoIllustrate(state, { ...localCfg, remote_policy: "allow_remote", profiles: { image_prompt: { base_url: "https://api.example/v1" } } }, {}), true);
  assert.equal(canAutoIllustrate(state, { ...localCfg, comfyui: { enabled: true, base_url: "https://comfy.example", remote_policy: "confirm_remote" } }, {}), false);
  const light = {
    ...localCfg, enabled: false, base_url: "https://unused.example/v1",
    comfyui: { ...localCfg.comfyui, light_prompt: true, engine: "cpu" },
  };
  assert.equal(canAutoIllustrate(state, light, { paused: true }), true);
  assert.equal(canAutoIllustrate(state, light, { offline: true }), false);
  assert.equal(canAutoIllustrate({ ...state, aiInputSensitive: true }, light), false);
  assert.equal(canAutoIllustrate(state, { ...light, comfyui: { ...light.comfyui, enabled: false } }), false);
  assert.equal(canAutoIllustrate(state, { ...light, comfyui: { ...light.comfyui, light_prompt: false } }), false);
  assert.equal(canAutoIllustrate(state, { ...light, comfyui: {
    ...light.comfyui, engine: "comfyui", base_url: "https://comfy.example", remote_policy: "confirm_remote",
  } }), false);

  const s1 = sceneChangeSignature("-----\n行1\n行2");
  const s2 = sceneChangeSignature("-----\n行1\n行2\n行3\n行4\n行5");
  assert.equal(s1.meaningfulLines, 2);
  assert.equal(s2.meaningfulLines, 5);
  assert.notEqual(s1.tailKey, s2.tailKey);
});

test("comfy panel supports one-click generate, reuse, lightbox zoom, progress bar, open temp dir, and auto mode", async () => {
  const { createComfyPanel } = await import("./comfy-panel.mjs");
  const doc = testDocument();
  const els = new Map();
  const makeEl = (tag, id) => {
    const e = doc.createElement(tag);
    e.id = id;
    els.set(id, e);
    return e;
  };
  const $ = (id) => els.get(id) ?? null;
  makeEl("input", "ai-image-hint");
  makeEl("button", "ai-image-auto-generate");
  makeEl("button", "ai-image-draft");
  const sizeSel = makeEl("select", "ai-image-size");
  sizeSel.options = [{ value: "" }, { value: "1024x768" }];
  sizeSel.value = "1024x768";
  const seedIn = makeEl("input", "ai-image-seed");
  seedIn.value = "77";
  makeEl("button", "ai-image-seed-random");
  const autoBox = makeEl("input", "ai-image-auto-mode");
  makeEl("textarea", "ai-image-prompt");
  makeEl("textarea", "ai-image-negative");
  makeEl("button", "ai-image-generate");
  makeEl("button", "ai-image-reuse");
  makeEl("button", "ai-image-zoom");
  makeEl("button", "ai-image-save");
  makeEl("button", "ai-image-open-temp");
  makeEl("button", "ai-image-clear");
  makeEl("p", "ai-image-status");
  makeEl("progress", "ai-image-progress");
  makeEl("figure", "ai-image-preview");
  makeEl("img", "ai-image-img");
  makeEl("figcaption", "ai-image-caption");
  makeEl("div", "ai-image-gallery");
  makeEl("details", "ai-image-chars");
  makeEl("button", "ai-image-chars-reload");
  makeEl("div", "ai-image-chars-info");
  makeEl("div", "ai-image-chars-list");

  const runCalls = [];
  const invokes = [];
  const toasts = [];
  let clock = 1000;
  let plainText = "line1\nline2";
  const cfg = {
    enabled: true,
    base_url: "http://127.0.0.1:1234/v1",
    remote_policy: "local_only",
    comfyui: { enabled: true, base_url: "http://127.0.0.1:8188", remote_policy: "local_only" },
  };
  const state = { snapshot: { loaded: true }, pending: { input_type: "IntValue" }, busy: false, quit: false };
  const panel = createComfyPanel({
    doc, $,
    invoke: async (cmd, args) => {
      invokes.push([cmd, args]);
      if (cmd === "open_comfyui_temp_dir") return "C:\\temp_images\\demo";
      if (cmd === "get_llm_config") return cfg;
      return {};
    },
    getAssetBaseUrl: () => "http://emuera.localhost",
    isLoaded: () => true,
    runAi: async (channel, cmd, feature, args, opts) => {
      runCalls.push({ channel, cmd, feature, args, automatic: !!opts.automatic });
      opts.onData?.({
        id: "img-1",
        asset_path: "/comfy/img-1",
        prompt: "cozy cafe, rain",
        negative: "blurry",
        width: 1024,
        height: 768,
        seed: 77,
        elapsed_ms: 120,
        summary_ja: "雨の喫茶店",
      });
    },
    isChannelRequestActive: (_ch, id) => id === "req-ws",
    hasChannelRequest: () => false,
    getPlainLog: () => plainText,
    guarded: (fn) => fn(),
    toast: (m) => toasts.push(m),
    now: () => clock,
    autoIllustrateCooldownMs: 15_000,
  });

  // 1-click generate sends size & seed and updates inputs + gallery
  await $("ai-image-auto-generate").click();
  assert.equal(runCalls[0].args.auto_prompt, true);
  assert.equal(runCalls[0].args.width, 1024);
  assert.equal(runCalls[0].args.height, 768);
  assert.equal(runCalls[0].args.seed, 77);
  assert.equal($("ai-image-prompt").value, "cozy cafe, rain");
  assert.equal($("ai-image-reuse").disabled, false);
  assert.equal($("ai-image-zoom").disabled, false);

  // Random clears seed; reuse restores it
  await $("ai-image-seed-random").click();
  assert.equal($("ai-image-seed").value, "");
  await $("ai-image-reuse").click();
  assert.equal($("ai-image-seed").value, "77");
  assert.equal($("ai-image-size").value, "1024x768");

  // Progress bar responds to step/max_steps
  panel.onComfyProgress({ request_id: "req-ws", step: 3, max_steps: 10, message: "3/10" });
  assert.equal($("ai-image-progress").value, 3);
  assert.equal($("ai-image-progress").max, 10);
  assert.equal($("ai-image-progress").classList.contains("hidden"), false);

  // Open temp dir
  await $("ai-image-open-temp").click();
  assert.ok(invokes.some(([c]) => c === "open_comfyui_temp_dir"));
  assert.ok(toasts.some((m) => m.includes("temp_images")));

  // Lightbox zoom opens modal with enlarged image
  await $("ai-image-zoom").click();
  assert.ok(doc.body.querySelector(".ai-image-lightbox-img"));

  // Auto-illustrate triggers only after >= 3 meaningful new lines and respects cooldown
  autoBox.checked = true;
  await autoBox.dispatch("change");
  plainText = "line1\nline2\nline3\nline4";
  assert.equal(panel.maybeAutoIllustrate({ state, config: cfg, plainText }), false);
  plainText = "line1\nline2\nline3\nline4\nline5";
  clock = 20_000;
  assert.equal(panel.maybeAutoIllustrate({ state, config: cfg, plainText }), true);
  assert.equal(runCalls.at(-1).automatic, true);
  plainText = "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\nline9";
  clock = 25_000;
  assert.equal(panel.maybeAutoIllustrate({ state, config: cfg, plainText }), false, "cooldown suppresses repeat");

  // The CPU engine draws small and quick, and rests longer, counted from the end of the picture
  const cpuCfg = { ...cfg, comfyui: { enabled: true, engine: "cpu", base_url: "https://unused.example", remote_policy: "local_only" } };
  $("ai-image-size").value = "1024x768";
  clock = 40_000;
  assert.equal(panel.maybeAutoIllustrate({ state, config: cpuCfg, plainText }), false);
  clock = 90_000;
  assert.equal(panel.maybeAutoIllustrate({ state, config: cpuCfg, plainText }), true);
  const { quality, width, height } = runCalls.at(-1).args;
  assert.deepEqual({ quality, width, height }, { quality: "fast", width: null, height: null });
  clock = 120_000;
  await new Promise((resolve) => setImmediate(resolve));
  plainText += "\na1\na2\na3\na4";
  clock = 170_000;
  assert.equal(panel.maybeAutoIllustrate({ state, config: cpuCfg, plainText }), false, "50 s after the last picture");
  clock = 181_000;
  assert.equal(panel.maybeAutoIllustrate({ state, config: cpuCfg, plainText }), true);
  // A picture asked for by hand keeps the picked size and the configured quality
  await $("ai-image-auto-generate").click();
  assert.equal(runCalls.at(-1).args.width, 1024);
  assert.equal("quality" in runCalls.at(-1).args, false);
});

test("CPU image engine: preselection, settings, install with consent, progress and removal", async () => {
  const { showLlmDialog } = await import("./dialogs-llm.mjs");
  const { preferredImageEngine } = await import("./dialogs-comfyui.mjs");
  const { formatInstallSize } = await import("./dialogs-cpu-image.mjs");
  assert.equal(preferredImageEngine(undefined), "cpu");
  assert.equal(preferredImageEngine({ enabled: true }), "comfyui", "old settings keep ComfyUI");
  assert.equal(preferredImageEngine({ enabled: false, checkpoint: "a.safetensors" }), "comfyui");
  assert.equal(preferredImageEngine({ enabled: true, engine: "cpu" }), "cpu");
  assert.equal(formatInstallSize(2_065_214_887), "2.1 GB");
  assert.equal(formatInstallSize(21_088_491), "21 MB");

  const doc = testDocument();
  const status = { supported: true, installed: false, installing: false, running: false, total_bytes: 2e9, missing_bytes: 2e9, has_files: false, dir: "C:\\x" };
  const calls = [];
  const errors = [];
  let listener = null;
  let finish = null;
  let saved = null;
  const invoke = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "get_llm_config") return { enabled: true, base_url: "http://127.0.0.1:1/v1", api_key: "", model: "" };
    if (cmd === "cpu_image_status") return { ...status };
    if (cmd === "cpu_image_install") return new Promise((resolve, reject) => { finish = { resolve, reject }; });
    if (cmd === "cpu_image_remove") {
      Object.assign(status, { installed: false, missing_bytes: 2e9, has_files: false });
      return { ...status };
    }
    if (cmd === "save_llm_config") { saved = args.config; return args.config; }
    return null;
  };
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  const { model } = await showLlmDialog({
    doc, invoke, onError: (e) => errors.push(e),
    subscribeCpuImage: (fn) => { listener = fn; return () => { listener = null; }; },
  });
  await settle();
  const $ = (id) => doc.getElementById(id);
  assert.equal($("image-engine").value, "cpu");
  assert.equal($("image-prompt-method").value, "llm");
  assert.equal($("image-light-dictionary").parentNode.hidden, true);
  assert.equal($("cpu-image-box").hidden, false);
  assert.equal($("comfy-base-url").parentNode.parentNode.parentNode.hidden, true);
  assert.equal(model.dirty, false, "looking at the settings changes nothing");
  assert.match($("cpu-image-status").textContent, /未導入（ダウンロード 2\.0 GB）/);

  // No download without consent
  assert.equal($("cpu-image-install").disabled, true);
  await $("cpu-image-install").click();
  assert.equal(calls.some(([c]) => c === "cpu_image_install"), false);
  $("cpu-image-consent").checked = true;
  await $("cpu-image-consent").dispatch("change");

  // Cancelled, then failed, then finished
  let run = $("cpu-image-install").click();
  assert.equal($("cpu-image-cancel").hidden, false);
  listener({ stage: "downloading", file: "a", downloaded_bytes: 5e8, total_bytes: 2e9 });
  assert.equal($("cpu-image-progress").value, 25);
  assert.match($("cpu-image-note").textContent, /500 MB \/ 2\.0 GB/);
  await $("cpu-image-cancel").click();
  assert.ok(calls.some(([c]) => c === "cpu_image_cancel_install"));
  status.has_files = true;
  finish.resolve(false);
  await run;
  assert.match($("cpu-image-note").textContent, /中止しました/);
  assert.equal($("cpu-image-remove").hidden, false, "a partial download can be removed");
  run = $("cpu-image-install").click();
  finish.reject(new Error("disk full"));
  await run;
  assert.equal($("cpu-image-note").textContent, "disk full");
  assert.equal(errors.length, 1);
  run = $("cpu-image-install").click();
  Object.assign(status, { installed: true, missing_bytes: 0 });
  finish.resolve(true);
  await run;
  assert.equal($("cpu-image-install").hidden, true);
  assert.match($("cpu-image-status").textContent, /導入済み/);

  // Turning it on stores the engine; bad numbers block saving, but not from a hidden part
  $("comfy-enabled").checked = true;
  await $("comfy-enabled").dispatch("change");
  $("llm-enabled").checked = false;
  await $("llm-enabled").dispatch("change");
  $("image-prompt-method").value = "light";
  await $("image-prompt-method").dispatch("change");
  assert.equal($("image-light-dictionary").parentNode.hidden, false);
  assert.equal($("comfy-prompt-style").parentNode.parentNode.hidden, true);
  $("image-light-dictionary").value = "お茶=tea, cup\n走る=running";
  await $("image-light-dictionary").dispatch("input");
  $("cpu-image-quality").value = "high";
  await $("cpu-image-quality").dispatch("change");
  $("cpu-image-threads").value = "999";
  await $("cpu-image-threads").dispatch("input");
  assert.equal($("cpu-image-threads").classList.contains("invalid"), true);
  $("image-engine").value = "comfyui";
  await $("image-engine").dispatch("change");
  assert.equal($("cpu-image-box").hidden, true);
  assert.equal($("cpu-image-threads").classList.contains("invalid"), false);
  $("image-engine").value = "cpu";
  await $("image-engine").dispatch("change");

  // Removal asks twice
  await $("cpu-image-remove").click();
  assert.equal(calls.some(([c]) => c === "cpu_image_remove"), false);
  await $("cpu-image-remove").click();
  assert.ok(calls.some(([c]) => c === "cpu_image_remove"));
  assert.match($("cpu-image-status").textContent, /未導入/);

  await $("llm-save").click();
  assert.equal(saved.comfyui.engine, "cpu");
  assert.equal(saved.enabled, false);
  assert.equal(saved.comfyui.light_prompt, true);
  assert.equal(saved.comfyui.light_dictionary, "お茶=tea, cup\n走る=running");
  assert.equal(saved.comfyui.enabled, true);
  assert.deepEqual(saved.comfyui.cpu, { quality: "high", threads: 0, idle_minutes: 10 });
  assert.equal(listener, null, "closing the dialog unsubscribes");
});
