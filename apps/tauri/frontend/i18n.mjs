// i18n.mjs — interface language (Japanese, the source text, or English).
//
// The interface is written in Japanese. In English, a MutationObserver translates the app's own
// text as it appears (text nodes and the title / placeholder / aria-label attributes), looking it
// up in i18n-en.mjs, and remembers the Japanese so switching back needs no reload. The game's
// output (the console and the stage) is never touched, nor are form values the player types.
import { EN } from "./i18n-en.mjs";

export const LANG_STORAGE_KEY = "emuera-rs.ui-language";
export const LANGUAGES = ["ja", "en"];
const DICTS = { en: EN };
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
  if (!DICTS[lang]) return null;
  if (!compiledCache.has(lang)) compiledCache.set(lang, compileDictionary(DICTS[lang]));
  return compiledCache.get(lang);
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
/** What the system language suggests: Japanese for a Japanese system, English otherwise. */
export function suggestedLanguage(win) {
  const langs = win?.navigator?.languages?.length ? win.navigator.languages : [win?.navigator?.language ?? ""];
  return String(langs[0] ?? "").toLowerCase().startsWith("ja") ? "ja" : "en";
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
    current = LANGUAGES.includes(next) ? next : "ja";
    doc.documentElement.lang = current;
    observer?.disconnect();
    observer = null;
    compiled = compiledFor(current);
    if (!compiled) { restore(doc.body); return; }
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
 * First start: asks which language to use (English / 日本語), saves the answer and resolves with it.
 * The suggested language (from the system) is focused, so Enter picks it.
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
    box.setAttribute("aria-label", "Language / 言語");
    const head = doc.createElement("div");
    head.className = "modal-head";
    head.textContent = "Language / 言語";
    const body = doc.createElement("div");
    body.className = "modal-body";
    body.textContent = "Choose the interface language. You can change it later in Settings → Language.\n"
      + "表示言語を選んでください。あとから「設定 → 言語」で変更できます。";
    body.style.whiteSpace = "pre-line";
    const foot = doc.createElement("div");
    foot.className = "modal-foot";
    const choose = (lang) => {
      saveLanguage(win, lang);
      overlay.remove();
      resolve(lang);
    };
    const buttons = { en: "English", ja: "日本語" };
    const els = {};
    for (const lang of ["en", "ja"]) {
      const b = doc.createElement("button");
      b.type = "button";
      b.textContent = buttons[lang];
      b.className = lang === suggested ? "primary" : "";
      b.addEventListener("click", () => choose(lang));
      els[lang] = b;
      foot.appendChild(b);
    }
    box.append(head, body, foot);
    overlay.appendChild(box);
    doc.body.appendChild(overlay);
    els[suggested].focus?.();
  });
}
