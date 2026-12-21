// dialogs-debug.mjs — Debug, Clipboard, and Keyboard Macro dialogs and models.

import { nextRequestId } from "./ui.mjs";
import { MAX_GROUP, MAX_FKEY } from "./macros.mjs";
import { el, openModal, tabs, aiPrompt } from "./dialogs-modal.mjs";
import { currentLanguage } from "./i18n.mjs";
import {
  MAX_RELATED, createPatchControls, explanationPatchEdits, hasApplicableEdits, makeFileLink, parsePosition,
  quickFixBadgeText, renderExplanation,
} from "./diag-explain.mjs";
import {
  filterTraces, formatTraceMetrics, redactSecrets, renderWarningBadges, summarizeTraces, tracesToText, uiMessageText,
} from "./dialogs-llm.mjs";

const TRACE_FILTERS = [["all", "すべて"], ["error", "エラーのみ"], ["warning", "警告のみ"]];
const LEVEL_NAMES = { Error: "エラー", Warn: "警告", Info: "情報", Fatal: "致命的" };

function normalizeWarningText(text) {
  return String(text ?? "").trim().replace(/\d+/g, "#").replace(/\s+/g, " ");
}

/**
 * Groups identical / repeated diagnostics (numbers such as line numbers are ignored), most
 * frequent first. Mirrors `group_warnings` in ui_error.rs for lists the frontend already holds.
 */
export function groupWarnings(items) {
  const groups = new Map();
  for (const item of items ?? []) {
    const level = item.level ?? "Warn";
    const source = item.source ?? "";
    const key = `${level}|${source}|${normalizeWarningText(item.message)}`;
    let group = groups.get(key);
    if (!group) {
      group = { key, level, source, sample: String(item.message ?? "").trim(), count: 0, positions: [] };
      groups.set(key, group);
    }
    group.count++;
    const position = typeof item.position === "string" ? item.position.trim()
      : item.position?.filename ? `${item.position.filename}:${item.position.line_no}` : "";
    if (position && group.positions.length < 5 && !group.positions.includes(position)) group.positions.push(position);
  }
  return [...groups.values()].sort((a, b) => b.count - a.count);
}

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

export function showDebugDialog({ doc, invoke, invokeAi, onError, writeClipboard, uiLang, getEpoch }) {
  const model = createDebugModel(invoke);
  let closed = false;
  let summaryRead = 0;
  const explainAborts = new Map();
  const m = openModal(doc, "デバッグウィンドウ", { wide: true, onClose: () => {
    closed = true;
    watchAi.cancel();
    traceAi.cancel();
    for (const abort of explainAborts.values()) abort.abort();
    explainAborts.clear();
    traceRead++;
    summaryRead++;
  } });
  const requestAi = invokeAi ?? (async (command, args) => {
    const result = await invoke(command, { ...args, request_id: nextRequestId(command), allow_remote: false });
    return typeof result?.ok === "boolean" ? result : { ok: true, data: result };
  });
  const guard = (f) => async (...a) => { try { await f(...a); } catch (e) { onError?.(e); } };
  const copyText = (text) => (writeClipboard ?? ((t) => doc.defaultView?.navigator?.clipboard?.writeText(t)))(text);
  const language = () => uiLang ?? currentLanguage();
  // v0.1.8 B: the session epoch for patch / batch requests (the caller may pass it; else the snapshot's).
  const sessionEpoch = async () => {
    if (getEpoch) return getEpoch();
    try { return (await invoke("get_session_state", {}))?.epoch ?? null; } catch { return null; }
  };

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
    request: (goal, signal) => requestAi("suggest_debug_watches", { goal, ui_lang: language() }, { signal }),
    render: (out, data) => out.append(el(doc, "p", { text: data.summary }),
      el(doc, "ul", {}, ...(data.suggestions ?? []).map((w) => watchItem(w, "追加")))),
  });
  watchPane.prepend(watchAi.root);
  const traceAi = aiPrompt(doc, {
    id: "dbg-trace-question", label: "トレースについての質問", action: "AI 原因分析", onError,
    request: (question, signal) => requestAi("analyze_debug_trace",
      { question, watch_exprs: model.watches.map((w) => w.expr), ui_lang: language() }, { signal }),
    render: (out, data) => out.append(el(doc, "p", { text: data.summary }),
      el(doc, "ul", {}, ...(data.hypotheses ?? []).map((h) => el(doc, "li", {},
        el(doc, "strong", { text: h.cause }), el(doc, "span", { text: `確信度: ${h.confidence}` }),
        el(doc, "span", { text: h.evidence })))),
      el(doc, "ul", {}, ...(data.cautions ?? []).map((c) => el(doc, "li", { text: c }))),
      el(doc, "ul", {}, ...(data.suggested_watches ?? []).map((w) => watchItem(w, "ウォッチに追加")))),
  });
  const llmRows = el(doc, "ul", { class: "ai-details", role: "status" });
  const llmSummary = el(doc, "p", { class: "llm-trace-summary", role: "status" });
  const llmStatus = el(doc, "p", { class: "llm-trace-status", role: "status" });
  let traceRead = 0;
  let traceEntries = [];
  let traceFilter = "all";
  const filterSel = el(doc, "select", { "aria-label": "トレースの絞り込み", class: "llm-trace-filter" },
    ...TRACE_FILTERS.map(([value, label]) => el(doc, "option", { value, text: label })));
  const drawTraces = () => {
    const entries = filterTraces(traceEntries, traceFilter);
    const s = summarizeTraces(entries);
    if (!entries.length) llmSummary.textContent = "";
    else if (s.hasTokens && s.avgTokensPerSec != null) {
      llmSummary.textContent = `${s.count} 件 / 合計 入力 ${s.totalPromptTokens}・出力 ${s.totalCompletionTokens} tok / 平均 ${s.avgTokensPerSec.toFixed(1)} tok/s`;
    } else if (s.hasTokens) {
      llmSummary.textContent = `${s.count} 件 / 合計 入力 ${s.totalPromptTokens}・出力 ${s.totalCompletionTokens} tok`;
    } else {
      llmSummary.textContent = `${s.count} 件 / 平均 ${Math.round(s.avgElapsedMs ?? 0)} ms`;
    }
    llmRows.replaceChildren(...entries.map((t) => {
      const badges = el(doc, "div", { class: "llm-warning-badges" });
      renderWarningBadges(doc, badges, t.warnings);
      const metrics = formatTraceMetrics(t);
      return el(doc, "li", { class: t.error ? "llm-trace llm-trace-error" : "llm-trace" },
        el(doc, "strong", { text: [t.feature, t.profile, t.model, `${t.elapsed_ms} ms`].join(" / ") }),
        el(doc, "span", { class: "ai-origin", text: t.is_remote ? "リモート" : "ローカル" }),
        metrics ? el(doc, "span", { class: "llm-trace-metrics", text: metrics }) : null,
        t.fallback_reason && el(doc, "p", { text: t.fallback_reason }),
        t.error && el(doc, "p", { text: t.error }),
        t.error_detail && el(doc, "p", { class: "llm-trace-cause",
          text: `原因: ${t.error_detail.kind} — ${uiMessageText(t.error_detail.message)}` }),
        badges.children.length ? badges : null,
        el(doc, "details", {}, el(doc, "summary", { text: "詳細" }),
          ...[["プロンプト要約", t.prompt_summary], ["生の応答", t.raw_snippet], ["検証済みの応答", t.validated_snippet]]
            .map(([label, value]) => el(doc, "div", {}, el(doc, "strong", { text: label }),
              el(doc, "pre", { class: "logbox", text: redactSecrets(value ?? "") })))));
    }));
    if (!traceEntries.length) llmRows.textContent = "LLM トレースはありません";
    else if (!entries.length) llmRows.textContent = "条件に合うトレースはありません";
  };
  filterSel.addEventListener("change", () => { traceFilter = filterSel.value; drawTraces(); });
  const readTraces = guard(async () => {
    const read = ++traceRead;
    const entries = await invoke("get_llm_traces", {});
    if (read !== traceRead) return;
    traceEntries = Array.isArray(entries) ? entries : [];
    drawTraces();
  });
  const copyTraces = guard(async () => {
    await copyText(tracesToText(filterTraces(traceEntries, traceFilter)));
    llmStatus.textContent = "トレースをマスクしてコピーしました";
  });

  // 警告サマリー: 同じ警告をまとめて件数を表示し、AI 解説（UI 言語）とパッチのコピーを 1 クリックで行う。
  const summaryRows = el(doc, "ul", { class: "ai-details warning-summary", role: "status" });
  const summaryStatus = el(doc, "p", { class: "warning-summary-status", role: "status" });
  const explainGroup = (group, out) => guard(async () => {
    if (closed) return;
    explainAborts.get(out)?.abort();
    const abort = new AbortController();
    explainAborts.set(out, abort);
    out.replaceChildren(el(doc, "p", { text: "AI 解説を取得中…" }));
    try {
      // The group's positions ("file:line") become the primary position and the related diagnostics.
      const positions = (group.positions ?? []).map(parsePosition).filter(Boolean);
      const related = positions.slice(1, MAX_RELATED + 1).map((position) => ({ message: group.sample, position }));
      const result = await requestAi("explain_diagnostic", {
        level: group.level, message: group.sample, position: positions[0] ?? null, ui_lang: language(),
        ...(related.length ? { related } : {}),
      }, { signal: abort.signal });
      if (abort.signal.aborted || closed) return;
      if (!result?.ok) {
        out.replaceChildren(el(doc, "p", { text: result?.error_detail ? uiMessageText(result.error_detail.message) : (result?.error ?? "AI 解説に失敗しました") }));
        return;
      }
      const { nodes, patch } = renderExplanation(doc, result.data, { preClass: "logbox" });
      const copy = el(doc, "button", { type: "button", text: "パッチをコピー", disabled: !patch,
        onclick: guard(async () => { await copyText(patch); summaryStatus.textContent = "パッチをコピーしました"; }) });
      const apply = hasApplicableEdits(result.data) ? createPatchControls(doc, {
        invoke, getEpoch: sessionEpoch, edits: explanationPatchEdits(result.data), origin: "llm_explanation",
        label: group.sample, notify: (text) => { summaryStatus.textContent = text; },
      }).root : null;
      out.replaceChildren(...nodes, copy, ...(apply ? [apply] : []));
    } finally {
      if (explainAborts.get(out) === abort) explainAborts.delete(out);
    }
  });
  const readSummary = guard(async () => {
    const read = ++summaryRead;
    const summary = await invoke("get_llm_warning_summary", {});
    if (read !== summaryRead || closed) return;
    for (const abort of explainAborts.values()) abort.abort();
    explainAborts.clear();
    const groups = Array.isArray(summary?.groups) ? summary.groups : [];
    summaryStatus.textContent = groups.length ? `警告 ${summary.total ?? groups.length} 件（${groups.length} 種類）` : "";
    const badges = new Map();
    summaryRows.replaceChildren(...groups.map((group, index) => {
      const out = el(doc, "div", { class: "warning-summary-ai" });
      const badge = el(doc, "span", { class: "diag-qf-badge" });
      badge.hidden = true;
      badges.set(`g${index}`, badge);
      // Each "file:line" is a clickable link (delegated in app.mjs to open_source_location).
      const positions = group.positions?.length ? el(doc, "span", { class: "warning-summary-positions" },
        ...group.positions.flatMap((text, i) => {
          const pos = parsePosition(text);
          const link = pos ? makeFileLink(doc, pos.filename, pos.line_no) : el(doc, "span", { text });
          return i ? [", ", link] : [link];
        })) : null;
      return el(doc, "li", {},
        el(doc, "strong", { text: `${LEVEL_NAMES[group.level] ?? group.level} ×${group.count}` }),
        badge,
        group.source && el(doc, "span", { class: "ai-origin", text: group.source }),
        el(doc, "p", { text: group.sample }),
        positions,
        el(doc, "button", { type: "button", text: "AI 解説", onclick: explainGroup(group, out) }),
        out);
    }));
    if (!groups.length) summaryRows.textContent = "警告はありません";
    else await readBadges(groups, badges);
  });
  // Quick-fix badges for the summary groups (offline static analysis, no LLM).
  const readBadges = async (groups, badges) => {
    const items = groups.map((group, index) => ({ group, key: `g${index}`, position: parsePosition(group.positions?.[0]) }))
      .filter((item) => item.position).slice(0, 500)
      .map(({ group, key, position }) => ({ key, level: String(group.level ?? ""), message: String(group.sample ?? ""), position }));
    if (!items.length) return;
    const epoch = await sessionEpoch();
    if (epoch == null) return;
    let result;
    try { result = await invoke("analyze_diagnostics_batch", { request: { epoch, items } }); } catch { return; }
    for (const entry of result?.entries ?? []) {
      const badge = badges.get(entry.key);
      const count = Number(entry.quick_fix_count) || 0;
      if (!badge || entry.status === "skipped") continue;
      badge.textContent = count > 0 ? quickFixBadgeText(count) : "";
      badge.hidden = count === 0;
    }
  };
  m.body.appendChild(tabs(doc, [
    { title: "変数ウォッチ", content: watchPane, onShow: refresh },
    { title: "トレース", content: el(doc, "div", {}, traceAi.root, traceEl), onShow: refresh },
    { title: "コンソール", content: consolePane, onShow: refresh },
    { title: "LLM トレース", content: el(doc, "div", {},
      el(doc, "div", { class: "row" }, filterSel,
        el(doc, "button", { type: "button", text: "トレースをコピー", onclick: copyTraces }),
        el(doc, "button", { type: "button", text: "更新", onclick: readTraces })),
      llmStatus, llmSummary, llmRows), onShow: readTraces },
    { title: "警告サマリー", content: el(doc, "div", {},
      el(doc, "button", { type: "button", text: "再集計", onclick: readSummary }), summaryStatus, summaryRows),
      onShow: readSummary },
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
    request: (goal, signal) => invokeAi("draft_key_macro", { goal, ui_lang: currentLanguage() }, { signal }),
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
