// i18n.mjs — interface language (Japanese source text, or translated dictionaries).
//
// The interface is written in Japanese. When another language is active, a MutationObserver
// translates the app's own text as it appears (text nodes and the title / placeholder / aria-label
// attributes), looking it up in the registered dictionary, and remembers the Japanese so switching
// to Japanese or another language needs no reload. The game's output (the console and the stage)
// is never touched, nor are form values the player types.
import { EN, EN_PENDING } from "./i18n-en.mjs";
import { KO } from "./i18n-ko.mjs";
import { ZH_CN } from "./i18n-zh-cn.mjs";
import { ZH_TW } from "./i18n-zh-tw.mjs";

export const LANG_STORAGE_KEY = "emuera-rs.ui-language";
export const LANGUAGES = ["ja", "en", "zh-CN", "zh-TW", "ko"];
export const ALL_LANGUAGES = ["ja", "en", "zh-CN", "zh-TW", "ko"];
export const LANGUAGE_LABELS = {
  ja: "日本語",
  en: "English",
  "zh-CN": "简体中文",
  "zh-TW": "繁體中文",
  ko: "한국어",
};
/** First-start picker: shown before any language is chosen, so it speaks every language at once. */
export const LANGUAGE_PICKER_TITLE = "言語 / Language / 语言 / 語言 / 언어";
export const LANGUAGE_PICKER_PROMPT = [
  "表示言語を選んでください。あとから「設定 → 言語」で変更できます。",
  "Choose the interface language. You can change it later in Settings → Language.",
  "请选择界面语言。之后可在“设置 → 语言”中更改。",
  "請選擇介面語言。之後可在「設定 → 語言」中變更。",
  "인터페이스 언어를 선택하세요. 나중에 \"설정 → 언어\"에서 변경할 수 있습니다.",
];
const DICTS = { en: { ...EN, ...EN_PENDING }, "zh-CN": ZH_CN, "zh-TW": ZH_TW, ko: KO };
const MENU_ACTION_LANGS = {
  "lang-ja": "ja",
  "lang-en": "en",
  "lang-zh-cn": "zh-CN",
  "lang-zh-tw": "zh-TW",
  "lang-ko": "ko",
};
const ATTRS = ["title", "placeholder", "aria-label"];
/** Game output and anything marked data-no-i18n stay as they are. */
const SKIP = "#console-viewport, #stage, [data-no-i18n], script, style";
/** Text inside these is the player's own (a textarea's content); their attributes are still translated. */
const SKIP_TEXT = `${SKIP}, textarea`;

/** Compiles a dictionary: exact strings in a Map, `{n}` templates as anchored patterns. */
export function compileDictionary(dict) {
  const exact = new Map();
  const patterns = [];
  for (const [ja, en] of Object.entries(dict)) {
    if (!/\{\d\}/.test(ja)) { exact.set(ja, en); continue; }
    const order = [];
    const source = ja.split(/(\{\d\})/).map((part) => {
      const m = /^\{(\d)\}$/.exec(part);
      if (!m) return part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      order.push(Number(m[1]));
      return "([\\s\\S]*?)";
    }).join("");
    patterns.push({ re: new RegExp(`^${source}$`), order, en });
  }
  // Longer templates first, so "警告・エラー {0} 件（…）" wins over "{0} 件"-like ones.
  patterns.sort((a, b) => b.re.source.length - a.re.source.length);
  return { exact, patterns };
}

/** Translates one string; returns it unchanged when the dictionary has nothing for it. */
export function translateWith(compiled, text) {
  if (typeof text !== "string" || !text.trim()) return text;
  const lead = text.match(/^\s*/)[0];
  const trail = text.slice(lead.length).match(/\s*$/)[0];
  const core = text.slice(lead.length, text.length - trail.length);
  let out = compiled.exact.get(core);
  if (out === undefined) {
    for (const { re, order, en } of compiled.patterns) {
      const m = re.exec(core);
      if (!m) continue;
      const values = [];
      order.forEach((n, i) => { values[n] = m[i + 1]; });
      out = en.replace(/\{(\d)\}/g, (_, n) => translateWith(compiled, values[Number(n)] ?? ""));
      break;
    }
  }
  return out === undefined ? text : lead + out + trail;
}

const compiledCache = new Map();
function compiledFor(lang) {
  if (!Object.hasOwn(DICTS, lang) || !DICTS[lang]) return null;
  if (!compiledCache.has(lang)) compiledCache.set(lang, compileDictionary(DICTS[lang]));
  return compiledCache.get(lang);
}

/** Registers (or replaces) a dictionary for `lang` and invalidates its compiled cache. */
export function registerDictionary(lang, dict) {
  if (typeof lang !== "string" || !lang.trim() || lang === "ja") return;
  if (!dict || typeof dict !== "object") delete DICTS[lang];
  else DICTS[lang] = dict;
  compiledCache.delete(lang);
}

/** Maps a native menu action id (`lang-ja`, `lang-zh-cn`, ...) to its UI language code, or null. */
export function languageFromMenuAction(id) {
  if (typeof id !== "string") return null;
  const key = id.trim().toLowerCase();
  return Object.hasOwn(MENU_ACTION_LANGS, key) ? MENU_ACTION_LANGS[key] : null;
}

let current = "ja";
/** The interface language now in use ("ja" until one is applied). */
export function currentLanguage() { return current; }
/** Translates a message built in JS (confirm() prompts and the like) into the current language. */
export function t(text) {
  const c = compiledFor(current);
  return c ? translateWith(c, text) : text;
}

/** The saved choice, or null when the player hasn't chosen yet (first start). */
export function savedLanguage(win) {
  try {
    const v = win?.localStorage?.getItem(LANG_STORAGE_KEY);
    return LANGUAGES.includes(v) ? v : null;
  } catch { return null; }
}
export function saveLanguage(win, lang) {
  try { win?.localStorage?.setItem(LANG_STORAGE_KEY, lang); } catch { /* storage unavailable */ }
}

function classifyLanguageTag(raw) {
  const tag = String(raw ?? "").trim().toLowerCase().replace(/_/g, "-");
  if (!tag) return null;
  const parts = tag.split("-").filter(Boolean);
  const primary = parts[0];
  if (primary === "ja") return "ja";
  if (primary === "ko") return "ko";
  if (primary === "en") return "en";
  if (primary === "zh") {
    if (parts.includes("hans")) return "zh-CN";
    if (parts.includes("hant") || parts.some((p) => p === "tw" || p === "hk" || p === "mo")) {
      return "zh-TW";
    }
    return "zh-CN";
  }
  return null;
}

/**
 * Matches a list of BCP-47 language tags against `available` UI languages, falling back to `"en"`
 * (or `available[0]`) when no tag matches an available language.
 */
export function matchSupportedLanguage(rawLangs, available = LANGUAGES) {
  const avail = Array.isArray(available) && available.length ? available : LANGUAGES;
  const candidates = typeof rawLangs === "string"
    ? [rawLangs]
    : Array.isArray(rawLangs)
      ? rawLangs
      : rawLangs && typeof rawLangs[Symbol.iterator] === "function"
        ? Array.from(rawLangs)
        : [];
  for (const raw of candidates) {
    const matched = classifyLanguageTag(raw);
    if (matched && avail.includes(matched)) return matched;
  }
  return avail.includes("en") ? "en" : (avail[0] ?? "en");
}

/** What the system language suggests from navigator.languages / navigator.language. */
export function suggestedLanguage(win) {
  const langs = win?.navigator?.languages?.length ? win.navigator.languages : [win?.navigator?.language ?? ""];
  return matchSupportedLanguage(langs, LANGUAGES);
}

/**
 * Keeps the document in `lang`. Returns { setLanguage(lang) } to switch later.
 * Translated nodes remember their Japanese, so going back to "ja" restores it exactly.
 */
export function createDomLocalizer(doc, lang = "ja") {
  const win = doc.defaultView;
  const originals = new WeakMap(); // node -> { text?: string, [attr]: string }
  const written = new WeakMap(); // node -> { text?: string, [attr]: string } (what we set, to ignore our own changes)
  let compiled = null;
  let observer = null;

  const skipped = (node) => {
    const elNode = node.nodeType === 1 ? node : node.parentElement;
    return !elNode || !!elNode.closest?.(node.nodeType === 1 ? SKIP : SKIP_TEXT);
  };
  const record = (node, key, value) => {
    const o = originals.get(node) ?? {};
    o[key] = value;
    originals.set(node, o);
  };
  const mark = (node, key, value) => {
    const w = written.get(node) ?? {};
    w[key] = value;
    written.set(node, w);
  };

  function translateText(node) {
    if (!compiled || skipped(node)) return;
    const value = node.nodeValue;
    if (written.get(node)?.text === value) return;
    const out = translateWith(compiled, value);
    record(node, "text", value);
    if (out !== value) { mark(node, "text", out); node.nodeValue = out; }
  }
  function translateAttr(el, attr) {
    if (!compiled || skipped(el) || !el.hasAttribute(attr)) return;
    const value = el.getAttribute(attr);
    if (written.get(el)?.[attr] === value) return;
    const out = translateWith(compiled, value);
    record(el, attr, value);
    if (out !== value) { mark(el, attr, out); el.setAttribute(attr, out); }
  }
  function walk(root) {
    if (!root) return;
    if (root.nodeType === 3) { translateText(root); return; }
    if (root.nodeType !== 1 && root.nodeType !== 9) return;
    if (root.nodeType === 1) {
      if (skipped(root)) return;
      for (const a of ATTRS) translateAttr(root, a);
      if (root.tagName === "TEXTAREA") return;
    }
    for (const kid of Array.from(root.childNodes)) walk(kid);
  }
  function restore(root) {
    if (!root) return;
    const o = originals.get(root);
    if (o) {
      if (root.nodeType === 3 && o.text !== undefined && written.get(root)?.text === root.nodeValue) root.nodeValue = o.text;
      if (root.nodeType === 1) {
        for (const a of ATTRS) if (o[a] !== undefined && written.get(root)?.[a] === root.getAttribute(a)) root.setAttribute(a, o[a]);
      }
      originals.delete(root);
      written.delete(root);
    }
    for (const kid of Array.from(root.childNodes ?? [])) restore(kid);
  }

  function setLanguage(next) {
    const hasDict = typeof next === "string" && Object.hasOwn(DICTS, next) && !!DICTS[next];
    current = next === "ja" || LANGUAGES.includes(next) || hasDict ? next : "ja";
    doc.documentElement.lang = current;
    observer?.disconnect();
    observer = null;
    // Always restore Japanese originals first so switching between two non-Japanese languages
    // (e.g. en -> zh-CN) translates from Japanese rather than leaving stale previous text.
    restore(doc.body);
    compiled = compiledFor(current);
    if (!compiled) return;
    walk(doc.body);
    if (!win?.MutationObserver) return;
    observer = new win.MutationObserver((records) => {
      for (const r of records) {
        if (r.type === "childList") r.addedNodes.forEach(walk);
        else if (r.type === "characterData") translateText(r.target);
        else if (r.type === "attributes") translateAttr(r.target, r.attributeName);
      }
    });
    observer.observe(doc.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ATTRS });
  }

  setLanguage(lang);
  return { setLanguage };
}

/**
 * First start: asks which language to use (日本語 / English / 简体中文 / 繁體中文 / 한국어), saves the
 * answer and resolves with it. The suggested language (from the system) is focused, so Enter picks it.
 */
export function askLanguage(doc) {
  const win = doc.defaultView;
  const suggested = suggestedLanguage(win);
  return new Promise((resolve) => {
    const overlay = doc.createElement("div");
    overlay.className = "modal-overlay";
    overlay.dataset.noI18n = "";
    const box = doc.createElement("div");
    box.className = "modal language-picker";
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-modal", "true");
    box.setAttribute("aria-label", LANGUAGE_PICKER_TITLE);
    const head = doc.createElement("div");
    head.className = "modal-head";
    head.textContent = LANGUAGE_PICKER_TITLE;
    const body = doc.createElement("div");
    body.className = "modal-body language-picker-body";
    body.textContent = LANGUAGE_PICKER_PROMPT.join("\n");
    body.style.whiteSpace = "pre-line";
    const foot = doc.createElement("div");
    foot.className = "modal-foot language-picker-choices";
    const choose = (lang) => {
      saveLanguage(win, lang);
      overlay.remove();
      resolve(lang);
    };
    const els = {};
    for (const lang of LANGUAGES) {
      const b = doc.createElement("button");
      b.type = "button";
      b.textContent = LANGUAGE_LABELS[lang] ?? lang;
      b.className = lang === suggested ? "primary" : "";
      b.lang = lang;
      b.dataset.lang = lang;
      b.addEventListener("click", () => choose(lang));
      els[lang] = b;
      foot.appendChild(b);
    }
    box.append(head, body, foot);
    overlay.appendChild(box);
    doc.body.appendChild(overlay);
    (els[suggested] ?? Object.values(els)[0])?.focus?.();
  });
}
