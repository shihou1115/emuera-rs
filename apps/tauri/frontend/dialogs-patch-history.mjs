// dialogs-patch-history.mjs — v0.1.8 Track E: パッチ適用履歴 (list_patch_history / undo_diagnostic_patch).
//
// Text is Japanese source text; the DOM localizer (i18n.mjs) translates it, so dynamic labels match a
// dictionary template such as "{0} ファイル". Backend errors are `IpcError`s whose `fallback_ja` is
// translated the same way.

import { el, openModal } from "./dialogs-modal.mjs";
import { fileLinkTarget, ipcErrorText, makeFileLink } from "./diag-explain.mjs";

export const PATCH_HISTORY_LIMIT = 50;
export const PATCH_STATE_LABELS = {
  pending: "処理中",
  applied: "適用済み",
  undone: "元に戻し済み",
  conflicted: "競合",
  rolled_back: "ロールバック済み",
};
export const PATCH_ORIGIN_LABELS = {
  quick_fix: "クイック修正",
  llm_explanation: "AI 解説",
  ai_explanation: "AI 解説",
  manual: "手動",
};
export const NO_GAME_TEXT = "ゲームが読み込まれていません";

/** `YYYY/MM/DD HH:MM:SS` in local time ("" for a missing timestamp). */
export function formatHistoryTime(ms) {
  const n = Number(ms);
  if (!Number.isFinite(n) || n <= 0) return "";
  const d = new Date(n);
  const p = (v) => String(v).padStart(2, "0");
  return `${d.getFullYear()}/${p(d.getMonth() + 1)}/${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

/** Entries newest first (by `created_unix_ms`, then id), whatever order the backend sent. */
export function sortHistoryEntries(entries) {
  return [...(entries ?? [])].sort((a, b) =>
    (Number(b?.created_unix_ms) || 0) - (Number(a?.created_unix_ms) || 0) || String(b?.id ?? "").localeCompare(String(a?.id ?? "")));
}

/**
 * Headless model: `refresh()` loads the history, `undo(entryId?)` undoes one entry (or the newest
 * applied one when `entryId` is omitted) and refreshes. Errors are kept as text in `error`.
 */
export function createPatchHistoryModel({ invoke, getEpoch, limit = PATCH_HISTORY_LIMIT }) {
  const model = {
    history: null,
    entries: [],
    error: "",
    loading: false,
    lastUndo: null,
    get undoTarget() { return model.history?.undo_target ?? null; },
    async refresh() {
      model.loading = true;
      try {
        const history = await invoke("list_patch_history", { limit });
        model.history = history ?? { entries: [], undo_target: null };
        model.entries = sortHistoryEntries(model.history.entries);
        model.error = "";
      } catch (error) {
        model.history = null;
        model.entries = [];
        model.error = error?.code === "patch.no_game" ? NO_GAME_TEXT : (ipcErrorText(error) || "履歴を読み込めませんでした");
      } finally {
        model.loading = false;
      }
      return model;
    },
    canUndo(entry) { return entry?.state === "applied"; },
    /** Resolves to the `UndoPatchResult`, or null on failure (`error` then holds the message). */
    async undo(entryId) {
      const epoch = await getEpoch?.();
      if (epoch == null) { model.error = NO_GAME_TEXT; return null; }
      let result;
      try {
        result = await invoke("undo_diagnostic_patch", { request: { epoch, entry_id: entryId ?? null } });
      } catch (error) {
        model.error = ipcErrorText(error) || "元に戻せませんでした";
        await model.refresh().catch(() => {});
        // Keep the undo error visible even though the refresh succeeded.
        model.error = ipcErrorText(error) || "元に戻せませんでした";
        return null;
      }
      model.lastUndo = result;
      await model.refresh();
      return result;
    },
  };
  return model;
}

function badge(doc, state) {
  return el(doc, "span", { class: `patch-state patch-state-${state}`, text: PATCH_STATE_LABELS[state] ?? String(state ?? "") });
}

function entryFiles(doc, entry, onOpenLocation) {
  const list = el(doc, "ul", { class: "patch-history-files" });
  for (const file of entry?.files ?? []) {
    const link = makeFileLink(doc, file.file, file.first_line);
    if (onOpenLocation) {
      // Handled here, so the delegated document handler in app.mjs must not open it a second time.
      link.addEventListener("click", (e) => {
        e.stopPropagation?.();
        const target = fileLinkTarget(link);
        if (target) onOpenLocation(target.file, target.line);
      });
    }
    const count = Number(file.edit_count) || 0;
    list.appendChild(el(doc, "li", {}, link, count > 1 ? el(doc, "span", { class: "patch-edit-count", text: ` ${count} か所` }) : null));
  }
  return list;
}

/**
 * Opens the パッチ適用履歴 modal. `onReload(mode)` runs the suggested ERB reload (app.mjs calls
 * `ctrl.reloadErb(mode)` and toasts the result); `onOpenLocation(file, line)` opens the editor (when
 * omitted, `.diag-pos` clicks bubble to the delegated handler in app.mjs). Resolves to
 * `{ model, modal, refresh, close }`; `refresh()` is what app.mjs calls on `erb-reloaded`.
 */
export async function showPatchHistoryDialog({ doc, invoke, getEpoch, onReload, onOpenLocation, onClose, notify } = {}) {
  const model = createPatchHistoryModel({ invoke, getEpoch });
  let closed = false;
  let reloadSeq = 0;
  const m = openModal(doc, "パッチ適用履歴", { wide: true, onClose: () => { closed = true; onClose?.(); } });
  m.box.classList.add("patch-history-modal");
  const status = el(doc, "p", { class: "patch-history-status", role: "status" });
  const toolbar = el(doc, "div", { class: "patch-history-toolbar" });
  const list = el(doc, "ul", { class: "patch-history-list" });
  const empty = el(doc, "p", { class: "patch-history-empty", text: "適用履歴はありません。" });
  const reloadBox = el(doc, "div", { class: "patch-history-reload" });
  reloadBox.hidden = true;
  m.body.append(toolbar, status, reloadBox, list, empty);
  let busy = false;

  const showReload = (result) => {
    const mode = result?.suggested_reload_mode;
    if (!result?.reload_recommended && !mode) { reloadBox.hidden = true; return; }
    const button = el(doc, "button", { type: "button", class: "primary patch-history-reload-btn", text: "再読込" });
    button.addEventListener("click", async () => {
      button.disabled = true;
      try { await onReload?.(mode || undefined); reloadBox.hidden = true; } finally { button.disabled = false; }
    });
    reloadBox.replaceChildren(el(doc, "span", { text: "ゲームに反映するには ERB を再読込してください" }), button);
    reloadBox.hidden = false;
  };

  const undo = async (entryId) => {
    if (busy || closed) return;
    busy = true;
    reloadSeq++;
    status.textContent = "元に戻しています…";
    status.classList.remove("error");
    try {
      const result = await model.undo(entryId);
      if (closed) return;
      if (result) {
        render();
        status.textContent = "元に戻しました";
        showReload(result);
        notify?.("元に戻しました");
      } else {
        render();
      }
    } finally { busy = false; }
  };

  function render() {
    status.textContent = model.error;
    status.classList.toggle("error", !!model.error);
    const target = model.undoTarget;
    const undoLatest = el(doc, "button", { type: "button", id: "patch-history-undo-latest", text: "直近を元に戻す" });
    undoLatest.disabled = !target;
    undoLatest.addEventListener("click", () => undo(undefined));
    const refresh = el(doc, "button", { type: "button", id: "patch-history-refresh", class: "ghost", text: "更新" });
    refresh.addEventListener("click", () => reload());
    toolbar.replaceChildren(undoLatest, refresh);
    list.replaceChildren(...model.entries.map((entry) => {
      const head = el(doc, "div", { class: "patch-history-head" },
        badge(doc, entry.state),
        el(doc, "span", { class: "patch-history-time", text: formatHistoryTime(entry.created_unix_ms) }),
        el(doc, "span", { class: "patch-history-origin", text: PATCH_ORIGIN_LABELS[entry.origin] ?? String(entry.origin ?? "") }),
        entry.id === target ? el(doc, "span", { class: "patch-history-target", text: "直近" }) : null);
      const label = el(doc, "div", { class: "patch-history-label", text: entry.label || "（ラベルなし）" });
      const actions = el(doc, "div", { class: "patch-history-actions" });
      if (model.canUndo(entry)) {
        const button = el(doc, "button", { type: "button", class: "patch-history-undo", text: "元に戻す" });
        button.dataset.entryId = entry.id;
        button.addEventListener("click", () => undo(entry.id));
        actions.appendChild(button);
      }
      if (entry.undone_unix_ms) {
        actions.appendChild(el(doc, "span", { class: "patch-history-undone", text: formatHistoryTime(entry.undone_unix_ms) }));
      }
      const li = el(doc, "li", { class: `patch-history-item patch-${entry.state}` }, head, label, entryFiles(doc, entry, onOpenLocation), actions);
      li.dataset.entryId = entry.id;
      return li;
    }));
    empty.hidden = model.entries.length > 0 || !!model.error;
  }

  async function reload() {
    if (closed || busy) return model;
    const seq = ++reloadSeq;
    status.textContent = "読み込み中…";
    await model.refresh();
    if (closed || seq !== reloadSeq) return model;
    render();
    return model;
  }

  await reload();
  return { model, modal: m, refresh: reload, close: m.close, undo };
}
