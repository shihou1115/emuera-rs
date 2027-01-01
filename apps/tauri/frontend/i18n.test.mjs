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

// ---- v0.1.8 Wave 2 / Wave 3 (Track E): every new UI string, warning, error and notice in all 4 dictionaries.

const KANA = /[\u3040-\u30ff]/;
const HAN = /[\u3400-\u4dbf\u4e00-\u9fff]/;
const HANGUL = /[\uac00-\ud7af]/;
// Simplified-only characters that must never appear in Traditional Chinese text.
const SIMPLIFIED_ONLY = /[这个们为设时发开关载检档错误显动执编辑应删处历记录销读写换码无选项输闭链级数据机帮复变网页务线连对组样实际区间过还进远运么认证讯说请让]/;

function realize(template) {
  return template.replace(/\{(\d)\}/g, (_, n) => ["ERB/TEST.ERB", "12", "34"][Number(n)] ?? "X");
}

function expectTranslated(ja, label = ja) {
  const realized = realize(ja);
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    const out = translateWith(compileDictionary(dict), realized);
    // A word spelled the same in Chinese (e.g. "不一致") may stay identical, but only as an explicit entry.
    assert.ok(out !== realized || Object.hasOwn(dict, realized), `${lang}: untranslated ${label}`);
    assert.ok(!KANA.test(out.replace(/[・ー]/g, "")), `${lang}: kana left in ${label} => ${out}`);
    if (lang === "en") assert.ok(!HAN.test(out), `en: CJK left in ${label} => ${out}`);
    if (lang === "ko") assert.ok(!HAN.test(out), `ko: Han characters in ${label} => ${out}`);
  }
}

/** Japanese string literals of a Rust source (tests excluded); `format!` placeholders become {0}, {1}… */
function rustMessages(file) {
  const src = readFileSync(new URL(file, import.meta.url), "utf8").split("#[cfg(test)]")[0];
  const out = new Set();
  for (const line of src.split(/\r?\n/)) {
    if (/^\s*\/\//.test(line) || line.includes("'\"'")) continue;
    for (const m of line.matchAll(/"((?:[^"\\]|\\.)*)"/g)) {
      if (!KANA.test(m[1]) && !HAN.test(m[1])) continue;
      const isFormat = line.slice(0, m.index).includes("format!(");
      let i = 0;
      const text = isFormat ? m[1].replace(/\{\{|\}\}|\{[^{}]*\}/g, (t) => (t === "{{" ? "{" : t === "}}" ? "}" : `{${i++}}`)) : m[1];
      out.add(text.replace(/\\"/g, "\""));
    }
  }
  return [...out];
}

test("v0.1.8 backend IpcError messages (patch, editor, batch analysis) are translated everywhere", () => {
  const messages = ["patch_apply.rs", "editor_open.rs", "diag_batch.rs"]
    .flatMap((f) => rustMessages(`../src-tauri/src/${f}`));
  assert.ok(messages.length >= 40, `found ${messages.length} messages`);
  for (const ja of messages) expectTranslated(ja);
  // A message whose value is itself a translatable reason is translated inside out.
  const en = compileDictionary(EN);
  assert.equal(translateWith(en, "このパスは使用できません（絶対パス）: C:/x.erb"), "This path cannot be used (absolute path): C:/x.erb");
  assert.equal(translateWith(en, "エディタのコマンド設定が不正です: 不明なプレースホルダ {foo}"), "The editor command setting is invalid: unknown placeholder {foo}");
  assert.equal(translateWith(compileDictionary(KO), "修正の数が不正です（1〜64 件）"), "수정 개수가 올바르지 않습니다 (1~64개)");
});

test("v0.1.8 differential reload notices are translated for every outcome and reason", async () => {
  const { erbReloadMessage } = await import("./session-controller.mjs");
  const reasons = ["erh_changed", "csv_changed", "config_changed", "file_set_changed", "declaration_changed",
    "chara_data_changed", "signature_changed", "private_dim_changed", "active_frame", "not_running", "internal"];
  const reports = [
    { outcome: "differential", swapped_functions: ["A", "B"] },
    { outcome: "no_changes" },
    { outcome: "no_changes", fallback_reason: "parse_error" },
    { outcome: "full_reboot", fallback_reason: "requested" },
    ...reasons.map((fallback_reason) => ({ outcome: "full_reboot", fallback_reason, blocking_functions: ["SHOP", "EVENTTURNEND"] })),
  ];
  for (const report of reports) {
    const message = erbReloadMessage(report);
    expectTranslated(message, `${report.outcome}/${report.fallback_reason ?? "-"}`);
  }
  const tw = compileDictionary(ZH_TW);
  assert.equal(translateWith(tw, erbReloadMessage({ outcome: "full_reboot", fallback_reason: "active_frame", blocking_functions: ["SHOP"] })),
    "無法增量重新載入，已重新啟動：正在執行的函式已變更：SHOP");
  assert.equal(translateWith(compileDictionary(EN), erbReloadMessage({ outcome: "differential", swapped_functions: ["A", "B", "C"] })),
    "Reloaded the changed ERB (3 functions updated)");
});

test("v0.1.9 reload notices without function names are translated cleanly in every language", async () => {
  const { erbReloadMessage } = await import("./session-controller.mjs");
  const expected = {
    en: "Restarted because the changes cannot be reloaded in place: Running functions changed",
    "zh-CN": "无法增量重新加载，已重启：正在执行的函数已更改",
    "zh-TW": "無法增量重新載入，已重新啟動：正在執行的函式已變更",
    ko: "변경분만 다시 불러올 수 없어 재시작했습니다: 실행 중인 함수가 변경되었습니다",
  };
  for (const fallback_reason of ["signature_changed", "private_dim_changed", "active_frame"]) {
    for (const blocking_functions of [undefined, []]) {
      const message = erbReloadMessage({ outcome: "full_reboot", fallback_reason, blocking_functions });
      expectTranslated(message, `${fallback_reason}/${JSON.stringify(blocking_functions)}`);
      for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
        const out = translateWith(compileDictionary(dict), message);
        assert.doesNotMatch(out, /[:：]\s*$/, `${lang}: dangling colon in ${out}`);
      }
    }
  }
  const message = erbReloadMessage({ outcome: "full_reboot", fallback_reason: "active_frame", blocking_functions: [] });
  for (const [lang, text] of Object.entries(expected)) {
    assert.equal(translateWith(compileDictionary(TRANSLATIONS[lang]), message), text, lang);
  }
});

test("v0.1.9 editor Browse button and Linux update-check strings are translated everywhere", () => {
  const updater = rustMessages("../src-tauri/src/updater.rs");
  const linux = updater.filter((m) => m.includes("Linux"));
  assert.equal(linux.length, 2, linux.join("\n"));
  for (const ja of [
    ...linux,
    "参照…", "エディタの実行ファイルを選択", "実行ファイルを選択できませんでした",
    "新しいバージョン v0.1.9 が利用可能です。リリースページからダウンロードしてください。",
    "新しいバージョン v0.1.9 が利用可能です。アップデートを実行しますか？",
    "診断レポートをコピー",
    "診断レポートをクリップボードにコピーしました",
    "クリップボードへのコピーに失敗しました",
  ]) expectTranslated(ja);
});

test("v0.1.8 diagnostic patch, history, search and editor-setting labels are translated everywhere", async () => {
  const diag = await import("./diag-explain.mjs");
  const history = await import("./dialogs-patch-history.mjs");
  const config = await import("./dialogs-config.mjs");
  const ui = await import("./ui.mjs");
  const labels = [
    ...Object.values(diag.EDIT_STATUS_LABELS),
    ...Object.values(history.PATCH_STATE_LABELS),
    ...Object.values(history.PATCH_ORIGIN_LABELS),
    ...config.EDITOR_PRESETS.map((p) => p.label).filter((label) => KANA.test(label) || HAN.test(label)),
    history.NO_GAME_TEXT,
    ui.SEARCH_REGEX_INVALID,
    ui.searchCountText(0, 3),
    ui.searchCountText(-1, 0),
    "パッチ適用履歴", "直近を元に戻す", "適用履歴はありません。", "元に戻しています…", "（ラベルなし）", "2 か所",
    "外部エディタ", "コマンドテンプレート", "エディタ設定を保存", "エディタ設定を保存しました",
    `使えるプレースホルダ: ${config.EDITOR_PLACEHOLDERS.join(" ")}`,
    "クイック修正ありのみ", "クイック修正 3 件", "ファイルに適用しました（2 ファイル）", "適用できない修正 1 件を除外しました",
    "行番号へのジャンプにはエディタ設定が必要です", "ゲームに反映するには ERB を再読込してください",
  ];
  for (const ja of labels) expectTranslated(ja);
  assert.equal(translateWith(compileDictionary(EN), ui.searchCountText(1, 7)), "2 / 7");
  assert.equal(translateWith(compileDictionary(ZH_CN), ui.searchCountText(1, 7)), "2 / 7 条");
  assert.equal(translateWith(compileDictionary(KO), ui.searchCountText(1, 7)), "2 / 7건");
});

test("Traditional Chinese has no Simplified-only characters and Korean has no Han or kana", () => {
  for (const [ja, value] of Object.entries(ZH_TW)) {
    assert.ok(!SIMPLIFIED_ONLY.test(value), `zh-TW: simplified character in ${ja} => ${value}`);
    assert.ok(!KANA.test(value.replace(/[・ー]/g, "")), `zh-TW: kana in ${ja} => ${value}`);
  }
  for (const [ja, value] of Object.entries(KO)) {
    assert.ok(!KANA.test(value.replace(/[・ー]/g, "")), `ko: kana in ${ja} => ${value}`);
    if (HAN.test(value)) assert.ok(!HANGUL.test(value) && value === ja, `ko: Han characters in ${ja} => ${value}`);
  }
});

test("dictionary placeholders are numeric only ({0}, {1}…), never named", () => {
  for (const [lang, dict] of Object.entries(TRANSLATIONS)) {
    for (const [ja, value] of Object.entries(dict)) {
      for (const text of [ja, value]) {
        const named = text.replace(/\{\{[^{}]*\}\}/g, "").match(/\{[a-z_]+\}/gi)?.filter((m) => !["{file}", "{line}", "{column}", "{dir}"].includes(m));
        assert.ok(!named?.length, `${lang}: named placeholder ${named} in ${ja}`);
      }
    }
  }
});

test("v0.2.4 Phase 1 LLM preset, profile check and trace metric strings are translated everywhere", () => {
  for (const ja of [
    "Gemini (OpenAI 互換)",
    "保存済みプリセット:",
    "保存済みプリセット",
    "（なし）",
    "プリセット名（例: ローカル通常）",
    "現在の設定を保存",
    "プリセット名を入力してください（1〜64 文字）",
    "保存済みプリセットは最大 32 件までです",
    "プリセット名は 1〜64 文字で指定してください",
    "同じ名前のプリセットが既に存在します: {0}",
    "プリセット「{0}」を保存候補に追加しました（「保存」で確定）",
    "プリセット「{0}」を適用しました",
    "プリセット「{0}」を削除しました",
    "プロファイル「{0}」のモデル一覧を取得します。",
    "プロファイル「{0}」のモデル一覧を取得し、接続をテストします。",
    "入力 {0} / 出力 {1} tok",
    "入力 {0} / 出力 {1} tok ({2} tok/s)",
    "{0} 件 / 合計 入力 {1}・出力 {2} tok / 平均 {3} tok/s",
    "{0} 件 / 合計 入力 {1}・出力 {2} tok",
    "{0} 件 / 平均 {1} ms",
  ]) expectTranslated(ja);
});

test("v0.2.4 Phase 2 scene Q&A, overlay, glossary and bookmark history strings are translated everywhere", () => {
  for (const ja of [
    "この場面について質問…",
    "場面について質問",
    "質問する",
    "質問を入力してください",
    "ドロワー閉鎖時にオーバーレイ表示",
    "オーバーレイ字幕を隠す",
    "翻訳辞書（カスタム用語）",
    "原文の用語",
    "訳語",
    "補足（任意）",
    "用語を追加",
    "翻訳辞書を保存しました",
    "翻訳辞書はまだありません。",
    "翻訳辞書は最大 200 件までです",
    "用語と訳語はどちらも入力してください",
    "用語・訳語は 80 文字以内で指定してください",
    "補足は 160 文字以内で指定してください",
    "同じ用語が重複しています: {0}",
    "編集",
    "履歴タイムライン",
    "履歴はまだありません。",
    "この版を復元",
    "しおりを保存しました",
    "履歴から復元しました",
    "あらすじは 8000 文字以内で入力してください",
    "指定された履歴が見つかりません",
    "復元",
    "あらすじを編集…",
    "あらすじを編集",
  ]) expectTranslated(ja);
});

test("ComfyUI enhancement strings are translated across all 5 languages", () => {
  for (const ja of [
    "場面から一発生成",
    "場面ログを保存",
    "直近のログ最大200行・選択コマンド・登場人物をJSONで保存します",
    "生成サイズ",
    "設定の既定サイズ",
    "シード（空欄=ランダム）",
    "シード",
    "ランダム",
    "ローカル接続または「常に許可」設定時のみ自動実行します（GPU・CPU の負荷に注意）",
    "場面変化で自動挿絵",
    "設定を再利用",
    "拡大表示",
    "一時保存フォルダを開く",
    "挿絵プロンプト",
    "生成画像プレビュー",
    "選択中の画像の設定を入力欄へ復元しました",
    "一時保存フォルダを開きました: {0}",
    "自動挿絵 OFF",
    "画像生成を有効にし、軽量モードを選ぶか LLM を有効にしてください",
    "プロンプト作成方法",
    "標準（LLM）",
    "軽量（辞書・LLM 不要）",
    "選んだコマンド名・場面の文章・補足を辞書と照合して英語タグを作ります。",
    "追加辞書（任意）",
    "1 行に「日本語=英語タグ」を入力します。同じ語は上書きし、形式が違う行は無視します。",
    "自動挿絵はローカル接続または「常に許可」設定時のみ動作します",
    "自動挿絵 ON（次の場面変化で生成します）",
    "保存済み ComfyUI プリセット",
    "適用",
    "構成名（例: SDXL 高画質）",
    "構成を保存",
    "（保存済み構成を選択）",
    "名前付き構成プリセット",
    "URL・API キー・一時保存上限はそのままに、モデル・LoRA・生成設定を切替（最大 32 件）",
    "構成「{0}」を適用しました",
    "構成「{0}」を保存しました",
    "構成「{0}」を削除しました",
    "組み込み LoRA（最大 4 件）",
    "標準 txt2img 時に LoraLoader を直列接続（有効チェック・ファイル名・モデル強度・CLIP 強度）",
    "LoRA を追加",
    "LoRA ファイル名（例: style.safetensors）",
    "LoRA {0} を有効化",
    "LoRA {0} 名前",
    "LoRA {0} モデル強度",
    "LoRA {0} CLIP 強度",
    "一時保存ファイル数上限（0=無制限）",
    "一時保存容量上限 MB（0=無制限）",
    "一覧を取得しました（Checkpoint:{0} / UNET:{1} / CLIP:{2} / VAE:{3} / Sampler:{4} / LoRA:{5}）",
    "ComfyUI で生成中… ({0}/{1} steps)",
    "一時画像保存フォルダの作成または特定に失敗しました。",
    "フォルダを開くための OS 既定アプリが見つかりません。",
    "一時画像保存フォルダを開けませんでした: {0}",
  ]) expectTranslated(ja);
});

test("CPU image engine texts, from the dialog and from Rust, are translated everywhere", () => {
  const jp = /[\u3040-\u30ff\u4e00-\u9fff]/;
  const kana = /[\u3040-\u30ff]/;
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8").replace(/\r/g, "");
  const quoted = (source) => [...source.matchAll(/"((?:[^"\\\n]|\\.)*)"|`([^`]*)`/g)].map((m) => m[1] ?? m[2]);
  const rust = ["cpu_image/mod.rs", "cpu_image/install.rs", "cpu_image/process.rs", "commands/cpu_image.rs"]
    .map((f) => read(`../src-tauri/src/${f}`))
    .concat(read("../../../crates/emuera-llm/src/cpu_image.rs").split("#[cfg(test)]")[0]);
  const texts = [...quoted(read("./dialogs-cpu-image.mjs")), ...rust.flatMap(quoted)]
    .filter((s) => jp.test(s))
    .map((s) => s.replace("{MAX_CPU_IMAGE_THREADS}", "256").replace("{MAX_CPU_IMAGE_IDLE_MINUTES}", "1440")
      .replace(/\$?\{[^}]*(?:\([^)]*\))?[^}]*\}/g, "X1"));
  assert.ok(texts.length > 40);
  for (const [lang, dict] of [["en", EN], ["zh-CN", ZH_CN], ["zh-TW", ZH_TW], ["ko", KO]]) {
    const compiled = compileDictionary(dict);
    for (const text of texts) assert.doesNotMatch(translateWith(compiled, text), kana, `${lang}: ${text}`);
  }
});
