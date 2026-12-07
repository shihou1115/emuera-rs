// macros.mjs — KeyMacro state/controller + input history, ported from MainWindow.cs:89-163 / 414-478.
// Pure logic; the IPC `invoke` is injected so it is testable in Node.

export const MAX_GROUP = 10;
export const MAX_FKEY = 12;
export const HISTORY_SIZE = 100;

export function emptyMacroData() {
  return {
    groups: Array.from({ length: MAX_GROUP }, (_, i) => `グループ${i}`),
    macros: Array.from({ length: MAX_GROUP }, () => Array.from({ length: MAX_FKEY }, () => "")),
  };
}

/** Parse `F1`..`F12` from a KeyboardEvent-like object; returns 0-based index or -1. */
export function fkeyIndex(ev) {
  const m = /^F(\d{1,2})$/.exec(ev.code || ev.key || "");
  if (!m) return -1;
  const n = Number(m[1]);
  return n >= 1 && n <= MAX_FKEY ? n - 1 : -1;
}

/** Ctrl+0..9 / Numpad0..9 → group number or -1. */
export function groupDigit(ev) {
  const code = ev.code || "";
  let m = /^Digit(\d)$/.exec(code) || /^Numpad(\d)$/.exec(code);
  if (m) return Number(m[1]);
  if (!code && /^\d$/.test(ev.key || "")) return Number(ev.key);
  return -1;
}

/**
 * Decide what a keydown means for the macro layer (MainWindow.ProcessCmdKey).
 * ev: { key, code, ctrlKey, shiftKey, altKey, metaKey }
 * ctx: { waitingPrimitive, useKeyMacro, inputText, selectionEmpty, activeGroup, macros }
 * Returns null (let the browser handle it) or an action:
 *   {type:'minimize'} | {type:'clipboard'} | {type:'fill', text} |
 *   {type:'save', fkey, text} | {type:'group', group}
 */
export function resolveMacroKey(ev, ctx) {
  // MainWindow.cs:85 — INPUTMOUSEKEY wait swallows every key for ERB.
  if (ctx.waitingPrimitive) return null;
  const ctrl = !!ev.ctrlKey;
  const shift = !!ev.shiftKey;
  const alt = !!ev.altKey || !!ev.metaKey;
  const key = (ev.key || "").toLowerCase();
  if (ctrl && !shift && !alt && key === "b") return { type: "minimize" };
  if ((ctrl && !shift && !alt && (key === "c" || ev.code === "KeyC")) || (ctrl && ev.code === "Insert")) {
    if (ctx.selectionEmpty !== false) return { type: "clipboard" };
    return null;
  }
  if (!ctx.useKeyMacro) return null;
  const f = fkeyIndex(ev);
  if (f >= 0) {
    if (alt || ctrl) return null;
    if (shift) {
      if (ctx.inputText) return { type: "save", fkey: f, text: ctx.inputText };
      return { type: "noop" };
    }
    const row = ctx.macros?.[ctx.activeGroup] ?? [];
    return { type: "fill", text: row[f] ?? "" };
  }
  if (ctrl && !shift && !alt) {
    const g = groupDigit(ev);
    if (g >= 0) return { type: "group", group: g };
  }
  return null;
}

/** Input history (prevInputs ring buffer of 100), behaviour-identical to MainWindow.cs. */
export class InputHistory {
  constructor(size = HISTORY_SIZE) {
    this.size = size;
    this.prev = new Array(size).fill("");
    this.selected = size;
    this.lastSelected = size;
  }

  /** updateInputs(cur): called when input is submitted. */
  push(cur) {
    if (!cur) return;
    const n = this.size;
    if (this.selected === n || cur !== this.prev[n - 1]) {
      for (let i = 0; i < n - 1; i++) this.prev[i] = this.prev[i + 1];
      this.prev[n - 1] = cur;
      if (this.selected > 0 && this.selected !== n && cur === this.prev[this.selected - 1]) {
        this.selected -= 1;
        this.lastSelected = this.selected;
      } else {
        this.lastSelected = n;
      }
    } else {
      this.lastSelected = this.selected;
    }
    this.selected = n;
  }

  /**
   * movePrev(-1 = ArrowUp, +1 = ArrowDown). Returns null when nothing changes,
   * else { text, selectAll } for the input box.
   */
  movePrev(move) {
    if (move === 0) return null;
    const n = this.size;
    let next;
    if (this.lastSelected !== n && this.selected === n) {
      if (move === -1) move = 0;
      next = this.lastSelected + move;
      this.lastSelected = n;
    } else {
      next = this.selected + move;
    }
    if (next < 0 || next > n) return null;
    if (next === n) {
      this.selected = next;
      return { text: "", selectAll: false };
    }
    if (!this.prev[next]) {
      next += 1;
      if (next === n) return null;
    }
    this.selected = next;
    return { text: this.prev[next], selectAll: true };
  }
}

/** Macro controller bound to an injectable `invoke`. */
export function createMacroController(invoke, initial = emptyMacroData()) {
  let data = { groups: initial.groups.slice(), macros: initial.macros.map((r) => r.slice()) };
  let activeGroup = 0;
  const listeners = new Set();
  const emit = () => listeners.forEach((f) => f(ctrl));
  const ctrl = {
    get groups() { return data.groups; },
    get macros() { return data.macros; },
    get activeGroup() { return activeGroup; },
    onChange(f) { listeners.add(f); return () => listeners.delete(f); },
    async refresh() {
      data = await invoke("get_macros", {});
      emit();
      return data;
    },
    setActiveGroup(g) {
      if (!Number.isInteger(g) || g < 0 || g >= MAX_GROUP) return false;
      activeGroup = g;
      emit();
      return true;
    },
    getMacro(fkey, group = activeGroup) { return data.macros?.[group]?.[fkey] ?? ""; },
    async setMacro(fkey, text, group = activeGroup) {
      data = await invoke("set_macro", { group, fkey, text });
      emit();
      return data;
    },
    /** Resolve a key event and perform side effects; returns the action (or null). */
    async handleKey(ev, ctx) {
      const action = resolveMacroKey(ev, { ...ctx, activeGroup, macros: data.macros });
      if (!action) return null;
      if (action.type === "save") await ctrl.setMacro(action.fkey, action.text);
      else if (action.type === "group") ctrl.setActiveGroup(action.group);
      return action;
    },
  };
  return ctrl;
}
