// dialogs-modal.mjs — Shared DOM element, modal, tabs, picker, and AI prompt helpers for dialogs.

export function el(doc, tag, props = {}, ...kids) {
  const e = doc.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v === true) e.setAttribute(k, "");
    else if (v !== false && v != null) e.setAttribute(k, v);
  }
  for (const kid of kids) if (kid) e.appendChild(typeof kid === "string" ? doc.createTextNode(kid) : kid);
  return e;
}

export function openModal(doc, title, { wide = false, onClose, canClose } = {}) {
  const overlay = el(doc, "div", { class: "modal-overlay" });
  const box = el(doc, "div", { class: "modal" + (wide ? " wide" : ""), role: "dialog", "aria-modal": "true" });
  const head = el(doc, "div", { class: "modal-head" }, el(doc, "span", { text: title }));
  const body = el(doc, "div", { class: "modal-body" });
  const foot = el(doc, "div", { class: "modal-foot" });
  const close = () => { if (canClose && !canClose()) return; onClose?.(); overlay.remove(); };
  head.appendChild(el(doc, "button", { class: "x", type: "button", text: "×", onclick: close, "aria-label": "閉じる" }));
  box.append(head, body, foot);
  overlay.appendChild(box);
  overlay.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } });
  doc.body.appendChild(overlay);
  return { overlay, box, body, foot, close };
}

export function tabs(doc, defs) {
  const bar = el(doc, "div", { class: "tabs", role: "tablist" });
  const panes = el(doc, "div", { class: "tab-panes" });
  const btns = [];
  const els = [];
  defs.forEach((d, i) => {
    const b = el(doc, "button", { type: "button", class: "tab", role: "tab", text: d.title });
    const p = el(doc, "div", { class: "tab-pane", role: "tabpanel" });
    p.appendChild(d.content);
    const sel = () => {
      btns.forEach((x, j) => { x.classList.toggle("active", j === i); els[j].hidden = j !== i; });
      d.onShow?.();
    };
    b.addEventListener("click", sel);
    btns.push(b); els.push(p);
    bar.appendChild(b); panes.appendChild(p);
  });
  const root = el(doc, "div", { class: "tabs-root" }, bar, panes);
  const select = (i) => { btns[i].click(); };
  select(0);
  return { root, select };
}

export function aiPrompt(doc, { id, label, action, request, render, onError }) {
  let active;
  const input = el(doc, "input", { id, type: "text", placeholder: label, "aria-label": label });
  const status = el(doc, "p", { role: "status" });
  const results = el(doc, "div", { class: "ai-details" });
  const cancel = () => {
    if (!active) return;
    active.abort();
    active = undefined;
    stop.disabled = true;
    status.textContent = "中断しました";
  };
  const stop = el(doc, "button", { type: "button", text: "中断", disabled: true, onclick: cancel });
  const run = async () => {
    const goal = input.value.trim();
    if (!goal) return;
    cancel();
    const abort = new AbortController();
    active = abort;
    results.replaceChildren();
    status.textContent = "実行中";
    stop.disabled = false;
    try {
      const result = await request(goal, abort.signal);
      if (abort.signal.aborted) return;
      if (!result || result.cancelled) { status.textContent = "中断しました"; return; }
      if (result.blocked_remote) throw new Error("ローカル限定設定により外部送信をブロックしました");
      if (!result.ok) throw new Error(result.error ?? "AI リクエストに失敗しました");
      render(results, result.data);
      status.textContent = "完了";
    } catch (e) {
      if (!abort.signal.aborted) { status.textContent = String(e.message ?? e); onError?.(e); }
    } finally {
      if (active === abort) { active = undefined; stop.disabled = true; }
    }
  };
  const root = el(doc, "section", {}, el(doc, "div", { class: "row ai-prompt" }, input,
    el(doc, "button", { type: "button", text: action, onclick: run }), stop), status, results);
  return { root, cancel };
}

export function fillPicker(doc, sel, items) {
  const list = items ?? [];
  sel.replaceChildren(
    el(doc, "option", { value: "", text: list.length ? `一覧から選択 (${list.length})` : "一覧なし" }),
    ...list.map((name) => el(doc, "option", { value: name, text: name })),
  );
  sel.value = "";
  sel.disabled = list.length === 0;
}

// 取得した候補の一覧。<datalist> だと WebView2 は入力欄の現在値に一致する候補しか出さず、
// 設定済みのモデル 1 件しか選べなくなるため、全件を並べた <select> を入力欄の横に置く。
// 選ぶと入力欄に書き込み、手入力したときと同じ input / change イベントを発火する。
export function listPicker(doc, id, input) {
  const sel = el(doc, "select", { id, class: "list-picker", "aria-label": "一覧から選択" });
  sel.addEventListener("change", () => {
    const value = sel.value;
    if (!value) return;
    const target = input();
    target.value = value;
    for (const type of ["input", "change"]) target.dispatchEvent?.(new Event(type, { bubbles: true }));
    sel.value = "";
  });
  fillPicker(doc, sel, []);
  return sel;
}
