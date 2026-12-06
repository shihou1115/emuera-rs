import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { compileDictionary, translateWith, createDomLocalizer, savedLanguage, suggestedLanguage, LANG_STORAGE_KEY } from "./i18n.mjs";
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

// A minimal DOM: elements with attributes, text nodes and closest() for the selectors used.
function miniDom() {
  class Node {
    constructor(type, doc) { this.nodeType = type; this.childNodes = []; this.parentElement = null; this.ownerDocument = doc; }
    appendChild(kid) { kid.parentElement = this; this.childNodes.push(kid); return kid; }
  }
  class Element extends Node {
    constructor(tag, doc, id) { super(1, doc); this.tag = tag; this.tagName = tag.toUpperCase(); this.id = id ?? ""; this.attrs = new Map(); }
    hasAttribute(a) { return this.attrs.has(a); }
    getAttribute(a) { return this.attrs.get(a) ?? null; }
    setAttribute(a, v) { this.attrs.set(a, String(v)); }
    closest(selector) {
      const parts = selector.split(",").map((s) => s.trim());
      const ids = parts.filter((s) => s.startsWith("#")).map((s) => s.slice(1));
      const tags = parts.filter((s) => /^[a-z]+$/.test(s));
      for (let n = this; n; n = n.parentElement) if (ids.includes(n.id) || tags.includes(n.tag)) return n;
      return null;
    }
  }
  const doc = { documentElement: {}, defaultView: null };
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
  createDomLocalizer(doc, "en");
  assert.equal(area.getAttribute("placeholder"), "Optional system prompt");
  assert.equal(typed.nodeValue, "閉じる");
});
