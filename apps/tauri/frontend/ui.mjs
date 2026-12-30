// ui.mjs — pure helpers for the app chrome (diagnostics, wait chip, shortcuts, zoom, search, launcher).
// No DOM / Tauri access, so everything here is covered by frontend.test.mjs.


export const MAX_DIAGNOSTICS = 500;
const LEVEL_RANK = { Info: 0, Warn: 1, Error: 2, Fatal: 3 };
export const LEVEL_LABEL = { Info: "情報", Warn: "警告", Error: "エラー", Fatal: "致命的" };

/** Backend `Warning` list → diagnostics entries. */
export function diagnosticsFrom(warnings, source) {
  return (warnings ?? []).map((w) => ({
    level: w.level in LEVEL_RANK ? w.level : "Warn",
    message: String(w.message ?? ""),
    position: w.position ?? null,
    source,
  }));
}

export function errorDiagnostic(message) {
  return { level: "Error", message: String(message ?? ""), position: null, source: "error" };
}

export function diagnosticsSummary(list) {
  let worst = null;
  let errors = 0;
  for (const d of list ?? []) {
    if (LEVEL_RANK[d.level] >= LEVEL_RANK.Error) errors++;
    if (worst == null || LEVEL_RANK[d.level] > LEVEL_RANK[worst]) worst = d.level;
  }
  const count = list?.length ?? 0;
  return { count, errors, warnings: count - errors, worst };
}

export function formatPosition(pos) {
  if (!pos || !pos.filename) return "";
  return pos.line_no > 0 ? `${pos.filename}:${pos.line_no}` : pos.filename;
}

export function diagnosticsText(list) {
  return (list ?? []).map((d) => {
    const where = formatPosition(d.position);
    return `[${LEVEL_LABEL[d.level] ?? d.level}] ${where ? `${where} ` : ""}${d.message}`;
  }).join("\n");
}

const WAIT_LABELS = {
  EnterKey: ["enter", "Enter で続行"],
  AnyKey: ["key", "キーを押して続行"],
  IntValue: ["int", "数値入力"],
  IntButton: ["int", "数値入力"],
  StrValue: ["str", "文字列入力"],
  AnyValue: ["str", "入力待ち"],
  PrimitiveMouseKey: ["mouse", "マウス / キー入力待ち"],
  Void: ["run", "待機中"],
};

/** Input-bar status chip: what the game is waiting for right now. */
export function waitChip({ loaded, pending, pendingAsync, busy, quit, error } = {}) {
  if (!loaded) return { kind: "idle", text: "" };
  if (quit) return { kind: "quit", text: "終了" };
  if (pendingAsync) {
    return {
      kind: "run",
      text: pendingAsync.kind === "image_gen" ? "ComfyUI で画像を生成中…" : "AI 生成中…",
      cancelText: "中断",
    };
  }
  if (busy || !pending) return error ? { kind: "error", text: "停止中" } : { kind: "run", text: "実行中" };
  const [kind, base] = WAIT_LABELS[pending.input_type] ?? ["str", "入力待ち"];
  let text = base;
  if (pending.one_input && (kind === "int" || kind === "str")) text += "・1文字";
  if (pending.timelimit != null && pending.timelimit >= 0) text += "・時間制限";
  return { kind, text };
}

/**
 * App-level keyboard shortcuts (shown in the native menu). Returns an action id or null.
 * Never fires while INPUTMOUSEKEY waits, so the game receives every key. Does not overlap
 * the key-macro shortcuts (F1-F12, Ctrl+0-9, Ctrl+B, Ctrl+C / Ctrl+Insert).
 */
export function resolveAppShortcut(e, { waitingPrimitive = false } = {}) {
  if (waitingPrimitive || !e || e.altKey || !(e.ctrlKey || e.metaKey)) return null;
  const key = String(e.key ?? "");
  const k = key.length === 1 ? key.toLowerCase() : key;
  if (k === "r") return e.shiftKey ? "reboot" : "reload";
  if (k === "w") return e.shiftKey ? "warnings" : null;
  if (e.shiftKey && !["+", "=", ";"].includes(k)) return null;
  switch (k) {
    case "o": return "open";
    case "t": return "title";
    case "s": return "savelog";
    case "f": return "search";
    case "l": return "ai-subtitle";
    case ",": return "config";
    case "End": return "latest";
    case "+": case "=": case ";": return "zoom-in";
    case "-": return "zoom-out";
    default: return null;
  }
}

export const ZOOM_STEPS = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];

/** Next zoom step in `dir` (+1 / -1); 0 resets to 100%. */
export function stepZoom(current, dir) {
  if (dir === 0) return 1;
  const z = Number.isFinite(current) ? current : 1;
  if (dir > 0) return ZOOM_STEPS.find((s) => s > z + 1e-6) ?? ZOOM_STEPS[ZOOM_STEPS.length - 1];
  return [...ZOOM_STEPS].reverse().find((s) => s < z - 1e-6) ?? ZOOM_STEPS[0];
}

export function clampZoom(z) {
  const n = Number(z);
  if (!Number.isFinite(n)) return 1;
  return Math.min(ZOOM_STEPS[ZOOM_STEPS.length - 1], Math.max(ZOOM_STEPS[0], n));
}

/** Status text shown in the search bar when the regular expression does not compile. */
export const SEARCH_REGEX_INVALID = "正規表現が無効です";

/**
 * Line matcher for the log search: `{ test, error }`. Plain mode is a case-insensitive substring
 * test; `regex` mode compiles `query` case-insensitively. An invalid pattern never throws: `test` is
 * null and `error` is SEARCH_REGEX_INVALID. An empty query gives `{ test: null, error: null }`.
 */
export function compileSearchMatcher(query, { regex = false } = {}) {
  const raw = String(query ?? "");
  if (!raw) return { test: null, error: null };
  if (!regex) {
    const q = raw.toLowerCase();
    return { test: (text) => String(text ?? "").toLowerCase().includes(q), error: null };
  }
  let re;
  try { re = new RegExp(raw, "i"); } catch { return { test: null, error: SEARCH_REGEX_INVALID }; }
  return { test: (text) => re.test(String(text ?? "")), error: null };
}

/**
 * Indices of matching lines plus the compile error, if any. `texts` is an array, or
 * `{ count, textAt(i) }` so a virtualized renderer can be searched without touching the DOM.
 */
export function findLogMatches(texts, query, { regex = false } = {}) {
  const { test, error } = compileSearchMatcher(query, { regex });
  if (!test) return { indices: [], error };
  const count = Array.isArray(texts) ? texts.length : Number(texts?.count) || 0;
  const textAt = Array.isArray(texts) ? (i) => texts[i] : (i) => texts.textAt(i);
  const indices = [];
  for (let i = 0; i < count; i++) if (test(textAt(i))) indices.push(i);
  return { indices, error: null };
}

/** Indices of `texts` containing `query` (case-insensitive); `{ regex: true }` treats it as a pattern. */
export function findMatches(texts, query, { regex = false } = {}) {
  return findLogMatches(texts, query, { regex }).indices;
}

/** "m / n 件" for the search bar (m is 1-based), "0 件" with no hits. */
export function searchCountText(current, total) {
  return total > 0 ? `${current + 1} / ${total} 件` : "0 件";
}

/** "たった今" / "N分前" / "N時間前" / "N日前" / "YYYY/MM/DD" for the launcher. */
export function relativeTime(sec, nowSec) {
  if (!sec) return "";
  const d = Math.max(0, nowSec - sec);
  if (d < 60) return "たった今";
  if (d < 3600) return `${Math.floor(d / 60)}分前`;
  if (d < 86400) return `${Math.floor(d / 3600)}時間前`;
  if (d < 86400 * 30) return `${Math.floor(d / 86400)}日前`;
  const dt = new Date(sec * 1000);
  return `${dt.getFullYear()}/${String(dt.getMonth() + 1).padStart(2, "0")}/${String(dt.getDate()).padStart(2, "0")}`;
}

export const LLM_PROFILE_KEYS = ["fast_ui", "translate", "deep_debug", "structured_json", "image_prompt", "embedding", "story"];
export const LLM_PROFILE_LABELS = {
  fast_ui: "軽量 UI", translate: "リアルタイム翻訳", deep_debug: "詳細デバッグ",
  structured_json: "構造化 JSON", image_prompt: "挿絵プロンプト", embedding: "意味検索 Embedding", story: "あらすじ要約",
};

/** 翻訳・字幕の翻訳先 (`translate_lang`)。 */
export const LLM_TRANSLATE_LANGS = [
  ["ja", "日本語"], ["en", "英語"], ["zh-CN", "中国語（簡体字）"], ["zh-TW", "中国語（繁体字）"], ["ko", "韓国語"],
];

export function isLoopbackUrl(url) {
  try {
    const parsed = new URL(url);
    if (!["http:", "https:"].includes(parsed.protocol) || !/^https?:\/\/[^/]/i.test(url.trim())) return false;
    const host = parsed.hostname.toLowerCase();
    return host === "localhost" || /^127(?:\.\d{1,3}){3}$/.test(host) || host === "[::1]";
  } catch {
    return false;
  }
}

export function isUnsafeForAiAuto(pending, inputSensitive) {
  if (inputSensitive != null) return inputSensitive;
  return !!pending && (/^(?:PrimitiveMouseKey|EnterKey|AnyKey|Void|TINPUTS?|INPUTMOUSEKEY|TWAIT)$/i.test(pending.input_type)
    || (pending.timelimit != null && pending.timelimit !== -1));
}

export async function callWithRemoteConfirm(invokeCmd, argsBuilder, { confirmRemote, signal } = {}) {
  if (signal?.aborted) return null;
  let result = await invokeCmd(argsBuilder(false));
  while (!signal?.aborted && !result.blocked_remote && !result.cancelled && result.needs_confirmation && confirmRemote) {
    const approved = await confirmRemote(result.needs_confirmation, signal);
    if (!approved || signal?.aborted) return null;
    result = await invokeCmd(argsBuilder(true, result.needs_confirmation.confirm_token));
  }
  return signal?.aborted ? null : result;
}

let requestSequence = 0;
export function nextRequestId(prefix = "llm") {
  return prefix + "-" + Date.now() + "-" + ++requestSequence;
}
