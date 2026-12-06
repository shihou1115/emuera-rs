import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import {
  ALL_LANGUAGES,
  LANGUAGES,
  LANG_STORAGE_KEY,
  LANGUAGE_PICKER_PROMPT,
  LANGUAGE_PICKER_TITLE,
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
import { KO } from "./i18n-ko.mjs";
import { ZH_CN } from "./i18n-zh-cn.mjs";
import { ZH_TW } from "./i18n-zh-tw.mjs";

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
  assert.deepEqual(LANGUAGES, ["ja", "en", "zh-CN", "zh-TW", "ko"]);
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

  // The default available list is all 5 languages now.
  assert.equal(matchSupportedLanguage(["zh-CN"]), "zh-CN");
  assert.equal(matchSupportedLanguage(["zh-TW"]), "zh-TW");
  assert.equal(matchSupportedLanguage(["ko-KR"]), "ko");
  assert.equal(matchSupportedLanguage(["zh-TW", "ja-JP"]), "zh-TW");
  assert.equal(matchSupportedLanguage(["ja-JP"]), "ja");
  // A 2-language list (ja, en) still falls back to English.
  assert.equal(matchSupportedLanguage(["zh-CN"], ["ja", "en"]), "en");
  assert.equal(matchSupportedLanguage(["ko-KR"], ["ja", "en"]), "en");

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
    // Put the bundled Simplified Chinese dictionary back for the other tests.
    registerDictionary("zh-CN", ZH_CN);
  }
});

test("askLanguage shows all 5 languages, focuses the suggested one and resolves the choice", async () => {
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
  assert.equal(foot.childNodes.length, 5);
  assert.deepEqual(foot.childNodes.map((b) => b.textContent), ["日本語", "English", "简体中文", "繁體中文", "한국어"]);
  assert.deepEqual(foot.childNodes.map((b) => b.dataset.lang), ["ja", "en", "zh-CN", "zh-TW", "ko"]);
  assert.equal(foot.childNodes[1].className, "primary");
  assert.equal(foot.childNodes[1].focused, true);
  assert.equal(foot.childNodes.filter((b) => b.className === "primary").length, 1);
  assert.match(foot.className, /language-picker-choices/);
  // The instructions speak every language, since none has been chosen yet.
  const body = box.childNodes[1];
  assert.deepEqual(body.textContent.split("\n"), LANGUAGE_PICKER_PROMPT);
  for (const sample of ["表示言語", "interface language", "界面语言", "介面語言", "인터페이스 언어"]) {
    assert.ok(body.textContent.includes(sample), sample);
  }
  assert.equal(box.childNodes[0].textContent, LANGUAGE_PICKER_TITLE);

  foot.childNodes[0].click();
  const chosen = await promise;
  assert.equal(chosen, "ja");
  assert.equal(store.get(LANG_STORAGE_KEY), "ja");
  assert.equal(doc.body.childNodes.length, 0);
});

test("askLanguage picks a Chinese or Korean suggestion from the system language", async () => {
  for (const [system, expected] of [["zh-TW", "zh-TW"], ["zh-Hans-CN", "zh-CN"], ["ko-KR", "ko"]]) {
    const store = new Map();
    const win = {
      localStorage: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v) },
      navigator: { languages: [system] },
    };
    const { doc } = miniDom(win);
    const promise = askLanguage(doc);
    const foot = doc.body.childNodes[0].childNodes[0].childNodes[2];
    const suggested = foot.childNodes.find((b) => b.className === "primary");
    assert.equal(suggested.dataset.lang, expected, system);
    assert.equal(suggested.focused, true);
    suggested.click();
    assert.equal(await promise, expected);
    assert.equal(store.get(LANG_STORAGE_KEY), expected);
    assert.equal(savedLanguage(win), expected);
  }
});

const TRANSLATIONS = { en: EN, "zh-CN": ZH_CN, "zh-TW": ZH_TW, ko: KO };
const holes = (s) => (s.match(/\{\d+\}/g) ?? []).sort().join();

test("all 4 translation dictionaries share exactly the same keys", () => {
  const keys = Object.keys(EN).sort();
  assert.ok(keys.length > 700, `EN has ${keys.length} keys`);
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    const own = Object.keys(dict).sort();
    assert.deepEqual(own.filter((k) => !Object.hasOwn(EN, k)), [], `${lang}: keys not in EN`);
    assert.deepEqual(keys.filter((k) => !Object.hasOwn(dict, k)), [], `${lang}: keys missing`);
    assert.equal(own.length, keys.length, lang);
  }
});

test("every key keeps exactly its {n} placeholders in all 4 dictionaries", () => {
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    for (const [ja, value] of Object.entries(dict)) assert.equal(holes(value), holes(ja), `${lang}: ${ja} => ${value}`);
  }
});

test("translations are non-empty and the CJK dictionaries really translate", () => {
  const kana = /[\u3040-\u30ff]/;
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    let translated = 0;
    for (const [ja, value] of Object.entries(dict)) {
      assert.equal(typeof value, "string", `${lang}: ${ja}`);
      assert.ok(value.trim().length > 0, `${lang}: empty translation for ${ja}`);
      if (value !== ja) translated++;
      // No Japanese kana left in a translation (the Japanese bullet "・" is punctuation, not kana).
      if (lang !== "en") assert.ok(!kana.test(value.replace(/[・ー]/g, "")), `${lang}: kana left in ${ja} => ${value}`);
    }
    // Proper nouns ("GitHub", "JSON") and kanji words shared with Chinese may stay identical; nearly all must differ.
    const ratio = translated / Object.keys(dict).length;
    assert.ok(ratio > 0.95, `${lang}: only ${(ratio * 100).toFixed(1)}% translated`);
  }
});

test("Wave 2 error UX and bundled-demo strings are translated in every language", () => {
  const samples = [
    "デモを遊ぶ（喫茶ひだまり）",
    "同梱のデモバリアント（喫茶ひだまり）を開きます",
    "同梱デモが見つかりませんでした。",
    "再試行",
    "字幕を再開",
    "警告サマリー",
    "リクエストがタイムアウトしました: {0}",
    "LLM への接続に {0} 回続けて失敗したため、リアルタイム字幕を一時停止しました。",
  ];
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    for (const ja of samples) assert.ok(Object.hasOwn(dict, ja) && dict[ja] !== ja, `${lang}: ${ja}`);
  }
  assert.equal(EN["デモを遊ぶ（喫茶ひだまり）"], "Play Demo (Cafe Hidamari)");
  const ko = compileDictionary(KO);
  assert.equal(translateWith(ko, "警告 3 件（2 種類）"), "경고 3건 (2종류)");
  assert.equal(translateWith(ko, "⚠ 再試行 ×2"), "⚠ 다시 시도 ×2");
  const tw = compileDictionary(ZH_TW);
  assert.equal(translateWith(tw, "LLM への接続に 3 回続けて失敗したため、リアルタイム字幕を一時停止しました。"), "連線 LLM 連續失敗 3 次，已暫停即時字幕。");
});

test("every static Japanese text of index.html is translated in all 4 dictionaries", () => {
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8").replace(/<!--[\s\S]*?-->/g, "");
  const jp = /[\u3040-\u30ff\u4e00-\u9fff]/;
  const texts = [...html.matchAll(/>([^<>]+)</g)].map((m) => m[1].trim())
    .concat([...html.matchAll(/(?:title|placeholder|aria-label)="([^"]*)"/g)].map((m) => m[1]));
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    const compiled = compileDictionary(dict);
    for (const text of texts.filter((s) => jp.test(s))) {
      assert.ok(Object.hasOwn(dict, text) || translateWith(compiled, text) !== text, `${lang}: ${text}`);
    }
  }
});

test("the localizer round-trips ja -> en -> zh-CN -> zh-TW -> ko -> ja", () => {
  const { doc, el, text } = miniDom();
  const button = doc.body.appendChild(el("button"));
  const label = button.appendChild(text("閉じる"));
  button.setAttribute("title", "閉じる (Esc)");
  const status = doc.body.appendChild(el("span")).appendChild(text("警告 3 件（2 種類）"));
  const game = doc.body.appendChild(el("div", "console-viewport"));
  const gameLine = game.appendChild(el("div")).appendChild(text("閉じる"));

  const loc = createDomLocalizer(doc, "ja");
  const seen = { ja: [label.nodeValue, button.getAttribute("title"), status.nodeValue] };
  assert.deepEqual(seen.ja, ["閉じる", "閉じる (Esc)", "警告 3 件（2 種類）"]);
  for (const lang of ["en", "zh-CN", "zh-TW", "ko"]) {
    loc.setLanguage(lang);
    const compiled = compileDictionary(TRANSLATIONS[lang]);
    assert.equal(currentLanguage(), lang);
    assert.equal(doc.documentElement.lang, lang);
    assert.equal(label.nodeValue, translateWith(compiled, "閉じる"), lang);
    assert.equal(button.getAttribute("title"), translateWith(compiled, "閉じる (Esc)"), lang);
    assert.equal(status.nodeValue, translateWith(compiled, "警告 3 件（2 種類）"), lang);
    assert.notEqual(label.nodeValue, "閉じる", lang);
    assert.notEqual(status.nodeValue, "警告 3 件（2 種類）", lang);
    assert.equal(gameLine.nodeValue, "閉じる", `${lang}: game output untouched`);
    seen[lang] = [label.nodeValue, button.getAttribute("title"), status.nodeValue];
    assert.equal(t("閉じる"), label.nodeValue);
  }
  // Each language shows its own text (no stale text left from the previous one).
  assert.equal(new Set(Object.values(seen).map((v) => v.join("|"))).size, 5);
  assert.equal(seen["zh-CN"][2], "警告 3 条（2 种）");
  assert.equal(seen["zh-TW"][2], "警告 3 筆（2 種）");
  assert.equal(seen.ko[2], "경고 3건 (2종류)");
  loc.setLanguage("ja");
  assert.equal(currentLanguage(), "ja");
  assert.deepEqual([label.nodeValue, button.getAttribute("title"), status.nodeValue], seen.ja);
});
