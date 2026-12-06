// dialogs-debug.mjs — Debug, Clipboard, and Keyboard Macro dialogs and models.

import { nextRequestId } from "./ui.mjs";
import { MAX_GROUP, MAX_FKEY } from "./macros.mjs";
import { el, openModal, tabs, aiPrompt } from "./dialogs-modal.mjs";

// ------------------------------------------------------------------ Debug model

export function createDebugModel(invoke) {
  const m = {
    enabled: false,
    watches: [], // [{expr, value}]
    trace: "",
    consoleLog: "",
    lastCommand: null,
    async refresh() {
      const res = await invoke("get_debug_state", { watch_exprs: m.watches.map((w) => w.expr) });
      m.enabled = !!res.enabled;
      m.trace = res.trace ?? "";
      m.consoleLog = res.console_log ?? "";
      const byExpr = new Map((res.watches ?? []).map((w) => [w.expr, w.value]));
      m.watches = m.watches.map((w) => ({ expr: w.expr, value: byExpr.get(w.expr) ?? "" }));
      return m;
    },
    addWatch(expr) {
      const e = String(expr).trim();
      if (!e) return false;
      m.watches.push({ expr: e, value: "" });
      return true;
    },
    editWatch(index, expr) {
      const e = String(expr).trim();
      if (!m.watches[index] || !e) return false;
      m.watches[index] = { expr: e, value: "" };
      return true;
    },
    removeWatch(index) {
      if (!m.watches[index]) return false;
      m.watches.splice(index, 1);
      return true;
    },
    async loadWatchList() {
      const exprs = await invoke("load_watch_list", {});
      m.watches = (exprs ?? []).map((expr) => ({ expr, value: "" }));
      return m.watches;
    },
    async saveWatchList() {
      return invoke("save_watch_list", { exprs: m.watches.map((w) => w.expr) });
    },
    async runCommand(command) {
      const res = await invoke("run_debug_command", { command, output_debug_console: true });
      m.lastCommand = res;
      if (res.debug_console_log != null) m.consoleLog = res.debug_console_log;
      return res;
    },
  };
  return m;
}

// ------------------------------------------------------------------ Clipboard model

export function createClipboardModel(invoke, writeClipboard) {
  const m = {
    text: "",
    async load() { m.text = (await invoke("get_plain_log", {})) ?? ""; return m.text; },
    async copy() { await writeClipboard(m.text); return true; },
  };
  return m;
}

// ------------------------------------------------------------------ DebugDialog

export function showDebugDialog({ doc, invoke, invokeAi, onError }) {
  const model = createDebugModel(invoke);
  const m = openModal(doc, "デバッグウィンドウ", { wide: true, onClose: () => {
    watchAi.cancel();
    traceAi.cancel();
    traceRead++;
  } });
  const requestAi = invokeAi ?? (async (command, args) => {
    const result = await invoke(command, { ...args, request_id: nextRequestId(command), allow_remote: false });
    return typeof result?.ok === "boolean" ? result : { ok: true, data: result };
  });
  const guard = (f) => async (...a) => { try { await f(...a); } catch (e) { onError?.(e); } };

  const tbody = el(doc, "tbody");
  const drawWatch = () => {
    tbody.replaceChildren();
    model.watches.forEach((w, i) => {
      const exprIn = el(doc, "input", { type: "text", value: w.expr, class: "w-expr" });
      exprIn.addEventListener("change", () => { model.editWatch(i, exprIn.value); drawWatch(); });
      tbody.appendChild(el(doc, "tr", {}, el(doc, "td", {}, exprIn), el(doc, "td", { class: "w-val", text: w.value }),
        el(doc, "td", {}, el(doc, "button", { type: "button", text: "削除", onclick: () => { model.removeWatch(i); drawWatch(); } }))));
    });
  };
  const newExpr = el(doc, "input", { type: "text", placeholder: "式 (例: FLAG:0)", id: "dbg-new-expr" });
  const refresh = guard(async () => { await model.refresh(); drawWatch(); traceEl.textContent = model.trace; consoleEl.textContent = model.consoleLog; });
  const watchPane = el(doc, "div", {},
    el(doc, "div", { class: "row" }, newExpr,
      el(doc, "button", { type: "button", text: "追加", onclick: () => { if (model.addWatch(newExpr.value)) { newExpr.value = ""; drawWatch(); refresh(); } } }),
      el(doc, "button", { type: "button", text: "更新", onclick: refresh }),
      el(doc, "button", { type: "button", text: "ウォッチ読込", onclick: guard(async () => { await model.loadWatchList(); drawWatch(); await refresh(); }) }),
      el(doc, "button", { type: "button", text: "ウォッチ保存", onclick: guard(() => model.saveWatchList()) })),
    el(doc, "table", { class: "watch" }, el(doc, "thead", {}, el(doc, "tr", {}, el(doc, "th", { text: "式" }), el(doc, "th", { text: "値" }), el(doc, "th"))), tbody));
  const traceEl = el(doc, "pre", { class: "logbox", id: "dbg-trace" });
  const consoleEl = el(doc, "pre", { class: "logbox", id: "dbg-console" });
  const cmdIn = el(doc, "input", { type: "text", id: "dbg-cmd", placeholder: "デバッグコマンド" });
  const runCmd = guard(async () => {
    const c = cmdIn.value.trim();
    if (!c) return;
    const res = await model.runCommand(c);
    cmdIn.value = "";
    consoleEl.textContent = model.consoleLog;
    if (res.message) consoleEl.textContent += `\n${res.message}`;
    onError && !res.ok && res.message && onError(new Error(res.message));
  });
  cmdIn.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) runCmd(); });
  const consolePane = el(doc, "div", {}, consoleEl, el(doc, "div", { class: "row" }, cmdIn, el(doc, "button", { type: "button", text: "実行", onclick: runCmd })));
  const watchItem = (w, action) => el(doc, "li", {},
    el(doc, "code", { text: w.expr }),
    w.label && el(doc, "strong", { text: w.label }),
    w.reason && el(doc, "span", { text: w.reason }),
    el(doc, "span", { text: w.valid ? String(w.preview_value ?? "—") : `無効: ${w.validation_error ?? ""}` }),
    el(doc, "button", { type: "button", text: action, disabled: !w.valid,
      onclick: () => { if (w.valid && model.addWatch(w.expr)) { drawWatch(); return refresh(); } } }));
  const watchAi = aiPrompt(doc, {
    id: "dbg-ai-goal", label: "監視したい変数", action: "AI 提案", onError,
    request: (goal, signal) => requestAi("suggest_debug_watches", { goal }, { signal }),
    render: (out, data) => out.append(el(doc, "p", { text: data.summary }),
      el(doc, "ul", {}, ...(data.suggestions ?? []).map((w) => watchItem(w, "追加")))),
  });
  watchPane.prepend(watchAi.root);
  const traceAi = aiPrompt(doc, {
    id: "dbg-trace-question", label: "トレースについての質問", action: "AI 原因分析", onError,
    request: (question, signal) => requestAi("analyze_debug_trace",
      { question, watch_exprs: model.watches.map((w) => w.expr) }, { signal }),
    render: (out, data) => out.append(el(doc, "p", { text: data.summary }),
      el(doc, "ul", {}, ...(data.hypotheses ?? []).map((h) => el(doc, "li", {},
        el(doc, "strong", { text: h.cause }), el(doc, "span", { text: `確信度: ${h.confidence}` }),
        el(doc, "span", { text: h.evidence })))),
      el(doc, "ul", {}, ...(data.cautions ?? []).map((c) => el(doc, "li", { text: c }))),
      el(doc, "ul", {}, ...(data.suggested_watches ?? []).map((w) => watchItem(w, "ウォッチに追加")))),
  });
  const llmRows = el(doc, "ul", { class: "ai-details", role: "status" });
  let traceRead = 0;
  const readTraces = guard(async () => {
    const read = ++traceRead;
    const entries = await invoke("get_llm_traces", {});
    if (read !== traceRead) return;
    llmRows.replaceChildren(...entries.map((t) => el(doc, "li", {},
      el(doc, "strong", { text: [t.feature, t.profile, t.model, `${t.elapsed_ms} ms`].join(" / ") }),
      el(doc, "span", { class: "ai-origin", text: t.is_remote ? "リモート" : "ローカル" }),
      t.fallback_reason && el(doc, "p", { text: t.fallback_reason }),
      t.error && el(doc, "p", { text: t.error }),
      el(doc, "details", {}, el(doc, "summary", { text: "詳細" }),
        ...[["プロンプト要約", t.prompt_summary], ["生の応答", t.raw_snippet], ["検証済みの応答", t.validated_snippet]]
          .map(([label, value]) => el(doc, "div", {}, el(doc, "strong", { text: label }),
            el(doc, "pre", { class: "logbox", text: value ?? "" })))))));
    if (!entries.length) llmRows.textContent = "LLM トレースはありません";
  });
  m.body.appendChild(tabs(doc, [
    { title: "変数ウォッチ", content: watchPane, onShow: refresh },
    { title: "トレース", content: el(doc, "div", {}, traceAi.root, traceEl), onShow: refresh },
    { title: "コンソール", content: consolePane, onShow: refresh },
    { title: "LLM トレース", content: el(doc, "div", {}, el(doc, "button",
      { type: "button", text: "更新", onclick: readTraces }), llmRows), onShow: readTraces },
  ]).root);
  m.foot.append(el(doc, "button", { type: "button", text: "閉じる", onclick: m.close }));
  return { model, modal: m };
}

// ------------------------------------------------------------------ ClipboardDialog

export async function showClipboardDialog({ doc, invoke, writeClipboard, onError }) {
  const model = createClipboardModel(invoke, writeClipboard ?? ((t) => doc.defaultView?.navigator?.clipboard?.writeText(t)));
  await model.load();
  const m = openModal(doc, "ログのコピー", { wide: true });
  const ta = el(doc, "textarea", { readonly: true, class: "clip-text", id: "clip-text" });
  ta.value = model.text;
  m.body.appendChild(ta);
  m.foot.append(
    el(doc, "button", { type: "button", id: "clip-copy", text: "クリップボードにコピー", onclick: async () => { try { await model.copy(); } catch (e) { onError?.(e); } } }),
    el(doc, "button", { type: "button", text: "閉じる", onclick: m.close }),
  );
  ta.scrollTop = ta.scrollHeight;
  return { model, modal: m };
}

// ------------------------------------------------------------------ MacroDialog

export function showMacroDialog({ doc, macros, invokeAi, onError }) {
  const m = openModal(doc, "キーボードマクロ", { onClose: () => draft?.cancel() });
  const sel = el(doc, "select", { id: "macro-group" });
  const rows = el(doc, "div", { class: "macro-rows" });
  const draw = () => {
    sel.replaceChildren();
    for (let g = 0; g < MAX_GROUP; g++) {
      const o = el(doc, "option", { value: String(g), text: `${g}: ${macros.groups[g] ?? ""}` });
      if (g === macros.activeGroup) o.selected = true;
      sel.appendChild(o);
    }
    rows.replaceChildren();
    for (let f = 0; f < MAX_FKEY; f++) {
      const input = el(doc, "input", { type: "text", value: macros.getMacro(f), "data-fkey": String(f) });
      input.addEventListener("change", async () => { try { await macros.setMacro(f, input.value); } catch (e) { onError?.(e); } });
      rows.appendChild(el(doc, "label", { class: "macro-row" }, el(doc, "span", { text: `F${f + 1}` }), input));
    }
  };
  sel.addEventListener("change", () => { macros.setActiveGroup(Number(sel.value)); draw(); });
  draw();
  const draft = invokeAi && aiPrompt(doc, {
    id: "macro-ai-goal", label: "マクロで行いたい操作", action: "AI 下書き", onError,
    request: (goal, signal) => invokeAi("draft_key_macro", { goal }, { signal }),
    render: (out, data) => {
      const key = el(doc, "select", { "aria-label": "反映先のキー" },
        ...Array.from({ length: MAX_FKEY }, (_, f) => el(doc, "option", { value: String(f), text: `F${f + 1}` })));
      const apply = el(doc, "button", { type: "button", text: "キーに反映", onclick: async () => {
        apply.disabled = true;
        try { await macros.setMacro(Number(key.value), data.sequence); draw(); }
        catch (e) { onError?.(e); }
        finally { apply.disabled = false; }
      } });
      out.append(el(doc, "p", { text: data.summary }), el(doc, "pre", { class: "logbox", text: data.sequence }),
        el(doc, "p", { text: data.explanation }),
        el(doc, "ul", {}, ...(data.cautions ?? []).map((c) => el(doc, "li", { text: c }))), key, apply);
    },
  });
  m.body.append(el(doc, "div", { class: "row" }, el(doc, "span", { text: "グループ: " }), sel), rows);
  if (draft) m.body.prepend(draft.root);
  m.foot.append(el(doc, "button", { type: "button", text: "閉じる", onclick: m.close }));
  return { modal: m, redraw: draw };
}
