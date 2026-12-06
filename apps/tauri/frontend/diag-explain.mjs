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
    make(doc, "code", { className: "diag-pos", text: range ? `${edit.file}:${range}` : String(edit.file ?? "") }),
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
export function renderQuickFixes(doc, analysis, copy) {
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
      edit && make(doc, "code", { className: "diag-pos", text: edit.line > 0 ? `${edit.file}:${edit.line}` : String(edit.file ?? "") }),
      edit && renderDiff(doc, edit.original, edit.replacement),
      button);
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
