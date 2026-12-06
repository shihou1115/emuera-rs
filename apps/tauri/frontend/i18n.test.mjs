import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import {
  ALL_LANGUAGES,
  LANGUAGES,
  LANG_STORAGE_KEY,
  askLanguage,
  compileDictionary,
  createDomLocalizer,
  currentLanguage,
  languageFromMenuAction,
  matchSupportedLanguage,
  registerDictionary,
  savedLanguage,
  suggestedLanguage,
  t,
  translateWith,
} from "./i18n.mjs";
import { EN } from "./i18n-en.mjs";

const en = compileDictionary(EN);

test("exact strings translate and keep surrounding whitespace", () => {
  assert.equal(translateWith(en, "閉じる"), "Close");
  assert.equal(translateWith(en, "  閉じる\n"), "  Close\n");
  assert.equal(translateWith(en, "知らない文字列"), "知らない文字列");
  assert.equal(translateWith(en, ""), "");
});

test("templates fill their values in the English order", () => {
  assert.equal(translateWith(en, "残り 12 秒"), "12 s left");
  assert.equal(translateWith(en, "警告・エラー 3 件（Ctrl+Shift+W）"), "3 warnings/errors (Ctrl+Shift+W)");
  assert.equal(translateWith(en, "SHA-256 チェックサムが一致しません (期待: aa, 実際: bb)。"), "SHA-256 checksum mismatch (expected aa, got bb).");
  // A value that is itself UI text is translated too.
  assert.equal(translateWith(en, "現在のバージョン: 確認前"), "Current version: not checked yet");
  // Multi-line values (an error after the endpoint).
  assert.equal(translateWith(en, "接続できません: http://x\nrefused"), "Cannot connect: http://x\nrefused");
});

test("every template's placeholders appear in its English", () => {
  for (const [ja, english] of Object.entries(EN)) {
    const holes = (s) => (s.match(/\{\d\}/g) ?? []).sort().join();
    assert.equal(holes(english), holes(ja), ja);
  }
});

test("every static Japanese text of index.html has an English entry", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8").replace(/<!--[\s\S]*?-->/g, "");
  const jp = /[぀-ヿ一-鿿]/;
  const texts = [...html.matchAll(/>([^<>]+)</g)].map((m) => m[1].trim())
    .concat([...html.matchAll(/(?:title|placeholder|aria-label)="([^"]*)"/g)].map((m) => m[1]));
  for (const text of texts.filter((s) => jp.test(s))) assert.notEqual(translateWith(en, text), text, text);
});

test("saved and suggested language", () => {
  const store = new Map();
  const win = { localStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) }, navigator: { languages: ["ja-JP"] } };
  assert.equal(savedLanguage(win), null);
  store.set(LANG_STORAGE_KEY, "en");
  assert.equal(savedLanguage(win), "en");
  store.set(LANG_STORAGE_KEY, "fr");
  assert.equal(savedLanguage(win), null);
  assert.equal(suggestedLanguage(win), "ja");
  assert.equal(suggestedLanguage({ navigator: { language: "en-GB" } }), "en");
  assert.equal(suggestedLanguage({}), "en");
});

test("matchSupportedLanguage covers all 5 languages and available fallbacks", () => {
  assert.deepEqual(LANGUAGES, ["ja", "en"]);
  assert.deepEqual(ALL_LANGUAGES, ["ja", "en", "zh-CN", "zh-TW", "ko"]);

  // 5-language available list
  assert.equal(matchSupportedLanguage(["ja-JP"], ALL_LANGUAGES), "ja");
  assert.equal(matchSupportedLanguage(["ja"], ALL_LANGUAGES), "ja");
  assert.equal(matchSupportedLanguage(["zh-Hans"], ALL_LANGUAGES), "zh-CN");
  assert.equal(matchSupportedLanguage(["zh-CN"], ALL_LANGUAGES), "zh-CN");
  assert.equal(matchSupportedLanguage(["zh-SG"], ALL_LANGUAGES), "zh-CN");
  assert.equal(matchSupportedLanguage(["zh"], ALL_LANGUAGES), "zh-CN");
  assert.equal(matchSupportedLanguage(["zh-Hans-TW"], ALL_LANGUAGES), "zh-CN");
  assert.equal(matchSupportedLanguage(["zh-Hant"], ALL_LANGUAGES), "zh-TW");
  assert.equal(matchSupportedLanguage(["zh-TW"], ALL_LANGUAGES), "zh-TW");
  assert.equal(matchSupportedLanguage(["zh-HK"], ALL_LANGUAGES), "zh-TW");
  assert.equal(matchSupportedLanguage(["zh-MO"], ALL_LANGUAGES), "zh-TW");
  assert.equal(matchSupportedLanguage(["zh_TW"], ALL_LANGUAGES), "zh-TW");
  assert.equal(matchSupportedLanguage(["ko"], ALL_LANGUAGES), "ko");
  assert.equal(matchSupportedLanguage(["ko-KR"], ALL_LANGUAGES), "ko");
  assert.equal(matchSupportedLanguage(["en-US"], ALL_LANGUAGES), "en");
  assert.equal(matchSupportedLanguage(["fr-FR"], ALL_LANGUAGES), "en");
  assert.equal(matchSupportedLanguage(["fr-FR", "ko-KR"], ALL_LANGUAGES), "ko");
  assert.equal(matchSupportedLanguage([], ALL_LANGUAGES), "en");

  // 2-language default available list (ja, en)
  assert.equal(matchSupportedLanguage(["zh-CN"]), "en");
  assert.equal(matchSupportedLanguage(["zh-TW"]), "en");
  assert.equal(matchSupportedLanguage(["ko-KR"]), "en");
  assert.equal(matchSupportedLanguage(["zh-TW", "ja-JP"]), "ja");
  assert.equal(matchSupportedLanguage(["ja-JP"]), "ja");

  // Fallback to available[0] when "en" is not in available
  assert.equal(matchSupportedLanguage(["fr-FR"], ["ja", "ko"]), "ja");
  assert.equal(matchSupportedLanguage(["zh-TW"], ["ja", "zh-CN"]), "ja");
});

test("languageFromMenuAction maps all 5 menu action IDs and ignores others", () => {
  assert.equal(languageFromMenuAction("lang-ja"), "ja");
  assert.equal(languageFromMenuAction("lang-en"), "en");
  assert.equal(languageFromMenuAction("lang-zh-cn"), "zh-CN");
  assert.equal(languageFromMenuAction("lang-zh-tw"), "zh-TW");
  assert.equal(languageFromMenuAction("lang-ko"), "ko");
  assert.equal(languageFromMenuAction("lang-zh-CN"), "zh-CN");
  assert.equal(languageFromMenuAction("open"), null);
  assert.equal(languageFromMenuAction(""), null);
  assert.equal(languageFromMenuAction(null), null);
});

// A minimal DOM: elements with attributes, text nodes and closest() for the selectors used.
function miniDom(defaultView = null) {
  class Node {
    constructor(type, doc) { this.nodeType = type; this.childNodes = []; this.parentElement = null; this.ownerDocument = doc; }
    appendChild(kid) { kid.parentElement = this; this.childNodes.push(kid); return kid; }
    append(...kids) { for (const k of kids) this.appendChild(k); }
    remove() {
      if (!this.parentElement) return;
      this.parentElement.childNodes = this.parentElement.childNodes.filter((c) => c !== this);
      this.parentElement = null;
    }
  }
  class Element extends Node {
    constructor(tag, doc, id) {
      super(1, doc);
      this.tag = tag;
      this.tagName = tag.toUpperCase();
      this.id = id ?? "";
      this.attrs = new Map();
      this.dataset = {};
      this.style = {};
      this.listeners = new Map();
    }
    hasAttribute(a) { return this.attrs.has(a); }
    getAttribute(a) { return this.attrs.get(a) ?? null; }
    setAttribute(a, v) { this.attrs.set(a, String(v)); }
    addEventListener(type, fn) {
      const list = this.listeners.get(type) ?? [];
      list.push(fn);
      this.listeners.set(type, list);
    }
    click() {
      for (const fn of this.listeners.get("click") ?? []) fn({ target: this });
    }
    focus() { this.focused = true; }
    closest(selector) {
      const parts = selector.split(",").map((s) => s.trim());
      const ids = parts.filter((s) => s.startsWith("#")).map((s) => s.slice(1));
      const tags = parts.filter((s) => /^[a-z]+$/.test(s));
      for (let n = this; n; n = n.parentElement) if (ids.includes(n.id) || tags.includes(n.tag)) return n;
      return null;
    }
  }
  const doc = {
    documentElement: {},
    defaultView,
    createElement: (tag) => new Element(tag, doc),
  };
  doc.body = new Element("body", doc);
  const el = (tag, id) => new Element(tag, doc, id);
  const text = (s) => Object.assign(new Node(3, doc), { nodeValue: s });
  return { doc, el, text };
}

test("the localizer translates the app, leaves the game alone, and switches back", () => {
  const { doc, el, text } = miniDom();
  const button = doc.body.appendChild(el("button"));
  const label = button.appendChild(text("閉じる"));
  button.setAttribute("title", "閉じる (Esc)");
  const game = doc.body.appendChild(el("div", "console-viewport"));
  const gameLine = game.appendChild(el("div")).appendChild(text("閉じる"));

  const loc = createDomLocalizer(doc, "en");
  assert.equal(label.nodeValue, "Close");
  assert.equal(button.getAttribute("title"), "Close (Esc)");
  assert.equal(gameLine.nodeValue, "閉じる", "game output must not be translated");
  assert.equal(doc.documentElement.lang, "en");

  loc.setLanguage("ja");
  assert.equal(label.nodeValue, "閉じる");
  assert.equal(button.getAttribute("title"), "閉じる (Esc)");
  assert.equal(doc.documentElement.lang, "ja");
});

test("a textarea's placeholder is translated but what the player typed is not", () => {
  const { doc, el, text } = miniDom();
  const area = doc.body.appendChild(el("textarea"));
  area.setAttribute("placeholder", "任意のシステムプロンプト");
  const typed = area.appendChild(text("閉じる"));
  const loc = createDomLocalizer(doc, "en");
  assert.equal(area.getAttribute("placeholder"), "Optional system prompt");
  assert.equal(typed.nodeValue, "閉じる");
  loc.setLanguage("ja");
});

test("switching en -> registered test dictionary -> ja restores originals and invalidates cache", () => {
  const { doc, el, text } = miniDom();
  const button = doc.body.appendChild(el("button"));
  const label = button.appendChild(text("閉じる"));
  button.setAttribute("title", "閉じる (Esc)");
  const untranslatedInEn = doc.body.appendChild(el("span"));
  const extraLabel = untranslatedInEn.appendChild(text("未翻訳テスト語"));
  const game = doc.body.appendChild(el("div", "console-viewport"));
  const gameLine = game.appendChild(el("div")).appendChild(text("閉じる"));

  registerDictionary("zh-CN", {
    "閉じる": "关闭",
    "閉じる (Esc)": "关闭 (Esc)",
    "未翻訳テスト語": "测试词",
  });
  try {
    const loc = createDomLocalizer(doc, "en");
    assert.equal(label.nodeValue, "Close");
    assert.equal(button.getAttribute("title"), "Close (Esc)");
    assert.equal(extraLabel.nodeValue, "未翻訳テスト語");

    loc.setLanguage("zh-CN");
    assert.equal(currentLanguage(), "zh-CN");
    assert.equal(doc.documentElement.lang, "zh-CN");
    assert.equal(label.nodeValue, "关闭");
    assert.equal(button.getAttribute("title"), "关闭 (Esc)");
    assert.equal(extraLabel.nodeValue, "测试词");
    assert.equal(gameLine.nodeValue, "閉じる");
    assert.equal(t("閉じる"), "关闭");

    // Re-registering updates the compiled dictionary cache immediately.
    registerDictionary("zh-CN", { "閉じる": "关闭2" });
    assert.equal(t("閉じる"), "关闭2");
    loc.setLanguage("zh-CN");
    assert.equal(label.nodeValue, "关闭2");
    assert.equal(button.getAttribute("title"), "閉じる (Esc)");
    assert.equal(extraLabel.nodeValue, "未翻訳テスト語");

    loc.setLanguage("ja");
    assert.equal(currentLanguage(), "ja");
    assert.equal(doc.documentElement.lang, "ja");
    assert.equal(label.nodeValue, "閉じる");
    assert.equal(button.getAttribute("title"), "閉じる (Esc)");
    assert.equal(extraLabel.nodeValue, "未翻訳テスト語");
  } finally {
    registerDictionary("zh-CN", null);
  }
});

test("askLanguage builds buttons for active LANGUAGES and resolves chosen language", async () => {
  const store = new Map();
  const win = {
    localStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
    navigator: { languages: ["en-US"] },
  };
  const { doc } = miniDom(win);
  const promise = askLanguage(doc);
  const overlay = doc.body.childNodes[0];
  const box = overlay.childNodes[0];
  const foot = box.childNodes[2];
  assert.equal(foot.childNodes.length, LANGUAGES.length);
  assert.deepEqual(foot.childNodes.map((b) => b.textContent), ["日本語", "English"]);
  assert.equal(foot.childNodes[1].className, "primary");
  assert.equal(foot.childNodes[1].focused, true);

  foot.childNodes[0].click();
  const chosen = await promise;
  assert.equal(chosen, "ja");
  assert.equal(store.get(LANG_STORAGE_KEY), "ja");
  assert.equal(doc.body.childNodes.length, 0);
});
