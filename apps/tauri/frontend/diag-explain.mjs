// diag-explain.mjs — AI diagnostic explanations (fix location, confidence, verified edits), static-analysis
// quick fixes, and grouping of same-cause diagnostics. Shared by the 警告・エラー panel (ai-panel.mjs /
// app.mjs) and the debug window's 警告サマリー (dialogs-debug.mjs). No Tauri access.
//
// Text is Japanese source text; the DOM localizer (i18n.mjs) translates it, so labels are separate text
// nodes or match a dictionary template such as "概要 {0}".

export const FIX_LOCATION_LABELS = {
  script: "スクリプトを修正",
  config: "設定を修正",
  engine: "エンジン側の問題",
  ignorable: "無視してよい",
};
export const CONFIDENCE_LABELS = { low: "低", medium: "中", high: "高" };
export const EDIT_STATUS_LABELS = {
  matched: "照合済み",
  relocated: "位置を補正",
  mismatch: "不一致",
  unreadable: "読めません",
};
export const ENGINE_NOTE = "emuera-rs（エンジン）側の非互換による可能性が高く、スクリプトの修正は不要かもしれません。";
/** Same cap as `MAX_RELATED` in diag_patch.rs. */
export const MAX_RELATED = 10;

function make(doc, tag, { text, className, dataset } = {}, ...kids) {
  const element = doc.createElement(tag);
  if (className) element.className = className;
  if (text != null) element.textContent = String(text);
  if (dataset) Object.assign(element.dataset, dataset);
  if (tag === "button") element.type = "button";
  for (const kid of kids) if (kid) element.append(kid);
  return element;
}

function lines(text) {
  const out = String(text ?? "").replace(/\r\n?/g, "\n").split("\n");
  while (out.length && out.at(-1) === "") out.pop();
  return out;
}

/** `- original` / `+ replacement` lines as a <pre>. */
export function renderDiff(doc, original, replacement) {
  const pre = make(doc, "pre", { className: "diag-diff" });
  for (const line of lines(original)) pre.append(make(doc, "span", { className: "diag-del", text: `-${line}\n` }));
  for (const line of lines(replacement)) pre.append(make(doc, "span", { className: "diag-ins", text: `+${line}\n` }));
  return pre;
}

function lineRange(start, end) {
  if (!(start > 0)) return "";
  return end > start ? `${start}-${end}` : String(start);
}

/** One proposed edit with its verification status (when the backend verified it). */
export function renderEdit(doc, edit) {
  const status = edit.status && EDIT_STATUS_LABELS[edit.status] ? edit.status : null;
  const range = lineRange(edit.line_start, edit.line_end);
  const head = make(doc, "div", { className: "diag-edit-head" },
    make(doc, "code", { className: "diag-pos", text: range ? `${edit.file}:${range}` : String(edit.file ?? ""),
      dataset: fileLinkData(edit.file, edit.line_start) }),
    status && make(doc, "span", { className: "diag-edit-status", dataset: { status }, text: EDIT_STATUS_LABELS[status] }),
    status === "relocated" && edit.stated_line_start > 0 && edit.stated_line_start !== edit.line_start
      && make(doc, "span", { className: "diag-edit-stated", text: `AI の指定: ${edit.stated_line_start} 行目` }));
  return make(doc, "div", { className: "diag-edit", dataset: status ? { status } : undefined },
    head, renderDiff(doc, edit.original, edit.replacement));
}

/** What "パッチをコピー" copies: the unified diff of the verified edits, else the snippet. */
export function patchText(data) {
  return String(data?.unified_diff ?? "") || String(data?.patch_snippet ?? "");
}

/**
 * Renders an explanation (`DiagnosticExplanation`). Returns `{ nodes, patch }`; the caller places
 * the nodes and owns the copy button. `preClass` styles the snippet shown when there are no edits.
 */
export function renderExplanation(doc, data, { preClass = "ai-result" } = {}) {
  data = data ?? {};
  const nodes = [];
  const location = FIX_LOCATION_LABELS[data.fix_location] ? data.fix_location : null;
  const confidence = CONFIDENCE_LABELS[data.confidence] ? data.confidence : null;
  if (location || confidence) {
    nodes.push(make(doc, "div", { className: "diag-ai-meta" },
      location && make(doc, "span", { className: "diag-fix-badge", dataset: { location }, text: FIX_LOCATION_LABELS[location] }),
      confidence && make(doc, "span", { className: "diag-confidence", dataset: { confidence },
        text: `確信度: ${CONFIDENCE_LABELS[confidence]}` })));
  }
  if (location === "engine") nodes.push(make(doc, "p", { className: "diag-engine-note", text: ENGINE_NOTE }));
  nodes.push(make(doc, "p", { text: "概要 " + (data.summary ?? "") }), make(doc, "p", { text: "原因 " + (data.root_cause ?? "") }));
  const verified = Array.isArray(data.verified_edits) ? data.verified_edits : [];
  const edits = verified.length ? verified : (Array.isArray(data.edits) ? data.edits : []);
  if (edits.length) {
    nodes.push(make(doc, "div", { className: "diag-edits" },
      make(doc, "strong", { text: "修正案" }), ...edits.map((edit) => renderEdit(doc, edit))));
  } else if (data.patch_snippet) {
    nodes.push(make(doc, "pre", { className: preClass, text: data.patch_snippet }));
  }
  nodes.push(make(doc, "p", { text: "注意点 " + (Array.isArray(data.cautions) ? data.cautions.join(" / ") : (data.cautions ?? "")) }));
  return { nodes, patch: patchText(data) };
}

/**
 * Renders `DiagnosticAnalysis.quick_fixes` (no LLM). `copy(text)` copies a replacement.
 * `analysis` may be null/invalid (the command is missing or failed).
 */
export function renderQuickFixes(doc, analysis, copy, applyControls) {
  const fixes = Array.isArray(analysis?.quick_fixes) ? analysis.quick_fixes : [];
  if (!fixes.length) return [make(doc, "p", { className: "diag-quick-empty", text: "クイック修正はありません" })];
  return [make(doc, "ul", { className: "diag-quick-fixes" }, ...fixes.map((fix) => {
    const edit = fix?.edit;
    let button = null;
    if (edit) {
      button = make(doc, "button", { text: "置換後をコピー" });
      button.addEventListener("click", () => copy?.(String(edit.replacement ?? "")));
    }
    return make(doc, "li", { dataset: { kind: String(fix?.kind ?? "") } },
      make(doc, "strong", { text: fix?.label ?? "" }),
      edit && make(doc, "code", { className: "diag-pos", text: edit.line > 0 ? `${edit.file}:${edit.line}` : String(edit.file ?? ""),
        dataset: fileLinkData(edit.file, edit.line) }),
      edit && renderDiff(doc, edit.original, edit.replacement),
      button,
      edit && applyControls ? applyControls(fix) : null);
  }))];
}

/** The message with numbers folded, so "変数 X:12" and "変数 X:3" are the same kind. */
export function diagnosticKind(message) {
  return String(message ?? "").trim().replace(/\d+/g, "#").replace(/\s+/g, " ");
}

/**
 * Groups diagnostics that likely share a cause: same level and the same message text, or the same
 * file and the same message kind (numbers ignored). The first occurrence is the group's `primary`
 * (stable while new diagnostics arrive); `last` is the index of the newest one.
 */
export function groupDiagnostics(list) {
  const groups = [];
  (list ?? []).forEach((d, index) => {
    const message = String(d.message ?? "").trim();
    const file = d.position?.filename ? String(d.position.filename) : "";
    const fileKind = file ? `${file}\u0000${diagnosticKind(message)}` : "";
    let group = groups.find((g) => g.level === d.level && (g.messages.has(message) || (fileKind && g.fileKinds.has(fileKind))));
    if (!group) {
      group = { level: d.level, primary: d, items: [], messages: new Set(), fileKinds: new Set(), last: index };
      groups.push(group);
    }
    group.items.push(d);
    group.messages.add(message);
    if (fileKind) group.fileKinds.add(fileKind);
    group.last = index;
  });
  return groups;
}

/** The `related` argument of `explain_diagnostic` for a group: distinct non-primary items, capped. */
export function relatedDiagnostics(group, max = MAX_RELATED) {
  const keyOf = (d) => `${d?.message}\u0000${d?.position?.filename ?? ""}\u0000${d?.position?.line_no ?? ""}`;
  const seen = new Set([keyOf(group?.primary)]);
  const out = [];
  for (const d of group?.items ?? []) {
    if (out.length >= max) break;
    const key = keyOf(d);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ message: String(d.message ?? ""), position: d.position ?? null });
  }
  return out;
}

/** `"ERB/A.ERB:12"` → `{ filename, line_no }`; null without a line number. */
export function parsePosition(text) {
  const m = /^(.+):(\d+)$/.exec(String(text ?? "").trim());
  return m ? { filename: m[1], line_no: Number(m[2]) } : null;
}

// ---------------------------------------------------------------------------------------------
// v0.1.8 Track B: direct patch apply / undo, quick-fix badges and the `file:line` opener.
// Commands: preview_diagnostic_patch / apply_diagnostic_patch / undo_diagnostic_patch /
// analyze_diagnostics_batch / open_source_location (docs/V0_1_8_CONTRACTS.md §1–§2).

export const QUICK_FIX_FILTER_LABEL = "クイック修正ありのみ";
export const OS_DEFAULT_NOTICE = "行番号へのジャンプにはエディタ設定が必要です";
export const RELOAD_HINT = "ゲームに反映するには ERB を再読込してください";
export const ENCODING_LABELS = { utf8: "UTF-8", utf8_bom: "UTF-8（BOM 付き）", legacy: "Shift_JIS 等" };
export const LINE_ENDING_LABELS = { crlf: "CRLF", lf: "LF", mixed: "改行混在" };
/** Same cap as `MAX_BATCH_ITEMS` in diag_batch.rs. */
export const MAX_BATCH_ITEMS = 500;

/** "クイック修正 N 件" (the i18n key is the template "クイック修正 {0} 件"). */
export function quickFixBadgeText(count) {
  return `クイック修正 ${Number(count) || 0} 件`;
}

/** `data-file` / `data-line` of a clickable `file:line` (undefined without a file). */
export function fileLinkData(file, line) {
  if (!file) return undefined;
  const data = { file: String(file) };
  if (Number(line) > 0) data.line = String(Number(line));
  return data;
}

/** A clickable `<code class="diag-pos">file:line</code>`. */
export function makeFileLink(doc, file, line) {
  const text = Number(line) > 0 ? `${file}:${line}` : String(file ?? "");
  const link = make(doc, "code", { className: "diag-pos", text, dataset: fileLinkData(file, line) });
  link.title = "クリックで外部エディタを開く";
  return link;
}

/** `{ file, line }` of a `.diag-pos` element (dataset first, else its "file:line" text). */
export function fileLinkTarget(element) {
  const file = element?.dataset?.file;
  if (file) return { file, line: Number(element.dataset.line) > 0 ? Number(element.dataset.line) : null };
  const pos = parsePosition(element?.textContent);
  if (pos) return { file: pos.filename, line: pos.line_no };
  const text = String(element?.textContent ?? "").trim();
  return text ? { file: text, line: null } : null;
}

function hasClass(node, name) {
  return String(node?.className ?? "").split(/\s+/).includes(name);
}

function closestTarget(target) {
  for (let node = target; node; node = node.parentNode ?? node.parentElement) {
    if (node.dataset?.diagAction || hasClass(node, "diag-pos")) return node;
  }
  return null;
}

/**
 * Click delegation (wired once in app.mjs): a `.diag-pos` opens the file in the external editor,
 * a `[data-diag-action="reload"]` button reloads ERB. Returns true when the click was handled.
 */
export function handleDiagClick(event, { open, reload } = {}) {
  const node = closestTarget(event?.target);
  if (!node) return false;
  if (node.dataset?.diagAction === "reload") {
    reload?.(node.dataset.reloadMode || undefined);
    return true;
  }
  if (node.dataset?.diagAction) return false;
  const target = fileLinkTarget(node);
  if (!target || !open) return false;
  open(target.file, target.line);
  return true;
}

/** Text of an `IpcError` (or any thrown value). */
export function ipcErrorText(error) {
  if (error == null) return "";
  if (typeof error === "string") return error;
  const message = error.message;
  if (message && typeof message === "object") return String(message.fallback_ja || message.code || error.code || "");
  return String(message ?? error);
}

/** `QuickFixEdit` → `PatchEdit` (contract §1.2). */
export function quickFixToPatchEdit(edit) {
  const line = Number(edit?.line) || 1;
  const count = Math.max(lines(edit?.original).length, 1);
  return {
    file: String(edit?.file ?? ""), line_start: line, line_end: line + count - 1,
    original: String(edit?.original ?? ""), replacement: String(edit?.replacement ?? ""),
  };
}

/** Raw LLM edits (or verified edits at their stated lines) as `PatchEdit`s. */
export function explanationPatchEdits(data) {
  const raw = Array.isArray(data?.edits) ? data.edits : [];
  const source = raw.length ? raw : (Array.isArray(data?.verified_edits) ? data.verified_edits : []);
  return source.filter((e) => e && e.file).map((e) => ({
    file: String(e.file), line_start: Number(e.stated_line_start ?? e.line_start) || 1,
    line_end: Number(e.stated_line_end ?? e.line_end ?? e.line_start) || 1,
    original: String(e.original ?? ""), replacement: String(e.replacement ?? ""),
  }));
}

/** True when the verified edits contain something the backend can apply. */
export function hasApplicableEdits(data) {
  const verified = Array.isArray(data?.verified_edits) ? data.verified_edits : [];
  return verified.some((e) => e?.status === "matched" || e?.status === "relocated");
}

/** Stable client key of a diagnostic (level, message, position). */
export function diagnosticKey(d) {
  return `${d?.level ?? ""}\u0000${d?.message ?? ""}\u0000${d?.position?.filename ?? ""}\u0000${d?.position?.line_no ?? ""}`.slice(0, 128);
}

/** `analyze_diagnostics_batch` items for diagnostics (deduplicated by key, capped at 500). */
export function batchItems(list, keyOf = diagnosticKey) {
  const seen = new Set();
  const items = [];
  for (const d of list ?? []) {
    const key = keyOf(d);
    if (seen.has(key)) continue;
    seen.add(key);
    items.push({ key, level: String(d?.level ?? ""), message: String(d?.message ?? ""), position: d?.position ?? null });
    if (items.length >= MAX_BATCH_ITEMS) break;
  }
  return items;
}

/**
 * Badge results tagged with `source_revision`. `accept(result)` drops a result older than the newest
 * revision seen (a patch was applied after the request) and returns the accepted entries.
 */
export function createBadgeStore() {
  const counts = new Map();
  const store = {
    revision: -1,
    counts,
    accept(result) {
      const revision = Number(result?.source_revision);
      if (!Array.isArray(result?.entries) || !(revision >= store.revision)) return [];
      if (revision > store.revision) counts.clear();
      store.revision = revision;
      const done = result.entries.filter((e) => e?.status !== "skipped");
      for (const entry of done) counts.set(entry.key, Number(entry.quick_fix_count) || 0);
      return done;
    },
    /** A newer revision is known (apply / undo): older results are dropped from now on. */
    invalidate(revision) {
      if (Number(revision) > store.revision) { store.revision = Number(revision); counts.clear(); }
    },
    count(key) { return counts.get(key); },
  };
  return store;
}

/** Items to keep with "クイック修正ありのみ" on: those whose count is known and positive. */
export function filterByQuickFix(items, countOf, onlyWithFixes) {
  if (!onlyWithFixes) return [...(items ?? [])];
  return (items ?? []).filter((item) => Number(countOf(item)) > 0);
}

/** A unified diff as a coloured `<pre>`. */
export function renderUnifiedDiff(doc, text) {
  const pre = make(doc, "pre", { className: "diag-diff diag-unified" });
  for (const line of lines(text)) {
    const className = line.startsWith("@@") ? "diag-hunk"
      : line.startsWith("+++") || line.startsWith("---") ? "diag-file"
      : line.startsWith("+") ? "diag-ins" : line.startsWith("-") ? "diag-del" : "diag-ctx";
    pre.append(make(doc, "span", { className, text: `${line}\n` }));
  }
  return pre;
}

function isApplicable(edit) {
  return edit?.status === "matched" || edit?.status === "relocated";
}

/**
 * Opens `file:line` with `open_source_location`. The first OS-default open (no editor template)
 * shows OS_DEFAULT_NOTICE once.
 */
export function createSourceOpener({ invoke, getEpoch, toast }) {
  let noticeShown = false;
  return async function openSource(file, line) {
    const epoch = await getEpoch?.();
    if (epoch == null) { toast?.("ゲームが読み込まれていません"); return null; }
    try {
      const result = await invoke("open_source_location", { request: { epoch, file, line: Number(line) > 0 ? Number(line) : null } });
      if (result?.opener === "os_default" && !noticeShown) {
        noticeShown = true;
        toast?.(OS_DEFAULT_NOTICE);
      }
      return result;
    } catch (error) {
      toast?.(ipcErrorText(error) || "ファイルを開けませんでした");
      return null;
    }
  };
}

/**
 * "ファイルに適用" controls: preview (diff + bases) → confirm & apply → one-click undo, with a
 * "再読込" button (`data-diag-action="reload"`, delegated in app.mjs). `edits` are `PatchEdit`s.
 */
export function createPatchControls(doc, { invoke, getEpoch, edits, origin = "quick_fix", label = "", notify, onChange } = {}) {
  const root = make(doc, "div", { className: "diag-patch" });
  const start = make(doc, "button", { className: "diag-patch-start", text: "ファイルに適用" });
  const body = make(doc, "div", { className: "diag-patch-body" });
  const status = make(doc, "p", { className: "diag-patch-status" });
  status.setAttribute?.("role", "status");
  root.append(start, status, body);
  const state = { phase: "idle", preview: null, edits: [...(edits ?? [])], result: null, undone: null };
  let busy = false;
  const setStatus = (text) => { status.textContent = text ?? ""; };
  const run = (fn) => async () => {
    if (busy) return;
    busy = true;
    start.disabled = true;
    try { await fn(); } finally { busy = false; start.disabled = state.phase === "applied"; }
  };
  const fail = (error, retry) => {
    state.phase = "error";
    setStatus(ipcErrorText(error) || "失敗しました");
    const nodes = [];
    if (retry) {
      const again = make(doc, "button", { text: "もう一度プレビュー" });
      again.addEventListener("click", run(preview));
      nodes.push(again);
    }
    body.replaceChildren(...nodes);
  };
  const reloadButton = (mode) => make(doc, "button", { className: "diag-reload", text: "再読込",
    dataset: { diagAction: "reload", reloadMode: String(mode ?? "") } });

  async function requestPreview(epoch, list) {
    return invoke("preview_diagnostic_patch", { request: { epoch, origin, edits: list } });
  }

  async function preview() {
    const epoch = await getEpoch?.();
    if (epoch == null) { fail("ゲームが読み込まれていません"); return; }
    setStatus("プレビューを作成中…");
    let list = [...(edits ?? [])];
    let result;
    try {
      result = await requestPreview(epoch, list);
      // Drop edits that cannot apply (mismatch, unreadable, overlapping) and preview the rest again.
      if (!result?.applicable && Array.isArray(result?.verified_edits)) {
        const overlapping = new Set(result.overlapping ?? []);
        const subset = list.filter((_, i) => isApplicable(result.verified_edits[i]) && !overlapping.has(i));
        if (subset.length && subset.length < list.length) {
          list = subset;
          result = await requestPreview(epoch, list);
        }
      }
    } catch (error) { fail(error, false); return; }
    state.preview = result;
    state.edits = list;
    state.phase = "preview";
    const skipped = (edits?.length ?? 0) - list.length;
    setStatus(result?.applicable ? "次の変更をファイルに書き込みます" : "このパッチは直接適用できません（不一致・重複・文字コードを確認してください）");
    const bases = make(doc, "ul", { className: "diag-patch-bases" }, ...(result?.bases ?? []).map((base) =>
      make(doc, "li", {}, makeFileLink(doc, base.file),
        make(doc, "span", { text: ` ${ENCODING_LABELS[base.encoding] ?? base.encoding} / ${LINE_ENDING_LABELS[base.line_ending] ?? base.line_ending}` }))));
    const confirm = make(doc, "button", { className: "diag-patch-apply", text: "適用する" });
    confirm.disabled = !result?.applicable;
    confirm.addEventListener("click", run(apply));
    const cancel = make(doc, "button", { text: "キャンセル" });
    cancel.addEventListener("click", () => { state.phase = "idle"; setStatus(""); body.replaceChildren(); });
    body.replaceChildren(...[
      skipped > 0 ? make(doc, "p", { className: "diag-patch-skipped", text: `適用できない修正 ${skipped} 件を除外しました` }) : null,
      bases,
      result?.unified_diff ? renderUnifiedDiff(doc, result.unified_diff) : null,
      make(doc, "div", { className: "diag-patch-actions" }, confirm, cancel),
    ].filter(Boolean));
  }

  async function apply() {
    const p = state.preview;
    if (!p?.applicable) return;
    setStatus("ファイルに書き込み中…");
    let result;
    try {
      result = await invoke("apply_diagnostic_patch", { request: {
        epoch: p.epoch, origin, edits: state.edits, bases: p.bases, label: String(label ?? "").slice(0, 200) } });
    } catch (error) {
      fail(error, ["patch.stale_preview", "patch.concurrent_modification", "patch.io"].includes(error?.code));
      return;
    }
    state.result = result;
    state.phase = "applied";
    const files = result?.files ?? [];
    setStatus(`ファイルに適用しました（${files.length} ファイル）`);
    const undo = make(doc, "button", { className: "diag-patch-undo", text: "元に戻す" });
    undo.addEventListener("click", run(undoApply));
    body.replaceChildren(
      make(doc, "ul", { className: "diag-patch-files" }, ...files.map((f) => make(doc, "li", {},
        makeFileLink(doc, f.file, f.edits?.[0]?.line_start)))),
      make(doc, "p", { className: "diag-reload-hint", text: RELOAD_HINT }),
      make(doc, "div", { className: "diag-patch-actions" }, undo, reloadButton(result?.suggested_reload_mode)),
    );
    notify?.("ファイルに適用しました");
    onChange?.(result);
  }

  async function undoApply() {
    const entry = state.result?.entry;
    if (!entry) return;
    const epoch = await getEpoch?.();
    let result;
    try {
      result = await invoke("undo_diagnostic_patch", { request: { epoch, entry_id: entry.id } });
    } catch (error) {
      setStatus(ipcErrorText(error) || "元に戻せませんでした");
      return;
    }
    state.undone = result;
    state.phase = "undone";
    setStatus("元に戻しました");
    body.replaceChildren(
      make(doc, "p", { className: "diag-reload-hint", text: RELOAD_HINT }),
      make(doc, "div", { className: "diag-patch-actions" }, reloadButton(result?.suggested_reload_mode)),
    );
    notify?.("元に戻しました");
    onChange?.(result);
  }

  start.addEventListener("click", run(preview));
  return { root, state, preview: run(preview) };
}
