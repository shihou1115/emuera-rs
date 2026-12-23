import test from "node:test";
import assert from "node:assert/strict";
import {
  composeCells, createScreenTranslation, lookupTranslation, needsScreenTranslation, translationEntry,
} from "./screen-translation.mjs";
import { testDocument } from "./test-document.mjs";

function memoryStorage() {
  const data = {};
  const hide = (value) => ({ value, enumerable: false });
  return Object.defineProperties(data, {
    getItem: hide((key) => data[key] ?? null),
    setItem: hide((key, value) => { data[key] = value; }),
    removeItem: hide((key) => { delete data[key]; }),
  });
}

function fixture(texts, { lang = "ja", storage } = {}) {
  const doc = testDocument();
  const viewport = doc.createElement("div");
  const rect = () => ({ top: 0, bottom: 20, left: 0, right: 100, width: 100, height: 20 });
  viewport.getBoundingClientRect = rect;
  const chunk = doc.createElement("div");
  chunk.className = "line-chunk";
  chunk.getBoundingClientRect = rect;
  viewport.append(chunk);
  const spans = texts.map((text) => {
    const span = doc.createElement("span");
    span.className = "game-text";
    span.textContent = text;
    span.getBoundingClientRect = rect;
    chunk.append(span);
    return span;
  });
  const screen = createScreenTranslation(viewport, { storage });
  screen.open("game", lang);
  return { spans, screen };
}

test("only visible words are sent, and only complete records are painted", () => {
  const { spans, screen } = fixture([" [12]  Shop  ", "Shop", "■■□□", "123", "Exit", "old"]);
  spans[5].getBoundingClientRect = () => ({ top: -20, bottom: 0, width: 1, height: 20 });
  const batch = screen.batch();
  assert.deepEqual(batch.lines, ["Shop", "Exit"]);
  batch.accept("0|bad\n1|店\n1|duplicate\n2|Ex");
  assert.deepEqual(spans.map((s) => s.textContent), [" [12]  店  ", "店", "■■□□", "123", "Exit", "old"]);
  batch.accept("1|店\n2|<b>終了</b>", true);
  assert.equal(spans[4].textContent, "<b>終了</b>");
  assert.equal(spans[4].children.length, 0, "model output is text, never markup");
  assert.deepEqual(screen.batch().lines, []);
  screen.reset();
  assert.equal(spans[0].textContent, " [12]  Shop  ");
  assert.deepEqual(screen.batch().lines, [], "turning it off and on again costs no request");
  assert.equal(spans[1].textContent, "店");
});

test("gauges, menu keys and columns stay in place around translated cells", () => {
  const words = { 体力: "HP", 目を覚ます: "Wake Up", 設定: "Settings" };
  const lookup = (s) => words[s];
  assert.equal(composeCells("体力▅▅▅▅ ( 2500/ 2500)", "en", lookup), "HP▅▅▅▅ ( 2500/ 2500)");
  assert.equal(composeCells("[ 0] 目を覚ます      [ 1] 設定", "en", lookup), "[ 0] Wake Up         [ 1] Settings");
  assert.equal(composeCells("設定      体力", "en", lookup), "Settings  HP");
  assert.equal(composeCells("目を覚ます    体力", "en", lookup), "Wake Up       HP");
  assert.equal(composeCells("体力    ", "en", lookup, true), "HP      ", "a gauge in the next span does not move");
});

test("text already in the target language is not sent", () => {
  for (const [text, lang, expected] of [
    ["目を覚ます", "ja", false], ["能力表示", "ja", true], ["开始游戏", "ja", true], ["HP", "ja", false],
    ["美丽の少女", "ja", true], ["Buy", "ja", true], ["Buy item", "en", false], ["霊夢 Lv", "en", true],
    ["저장", "ko", false], ["設定", "ko", true], ["設定", "zh-CN", true], ["▅▅ 25", "en", false],
  ]) assert.equal(needsScreenTranslation(text, lang), expected, `${text} -> ${lang}`);
  const { screen } = fixture(["目を覚ます", "能力表示", "おはよう"]);
  const batch = screen.batch();
  assert.equal(batch.sameLanguage, true);
  assert.deepEqual(batch.lines, []);
});

test("a translation is reused for other numbers only when its numbers map one to one", () => {
  const reuse = (source, value, other) => lookupTranslation(new Map([translationEntry(source, value)]), other);
  assert.equal(reuse("所持金: 50 (3日目)", "Day 3, Money: 50", "所持金: 700 (12日目)"), "Day 12, Money: 700");
  assert.equal(reuse("所持金: 50", "Money: 50", "所持金: 50"), "Money: 50");
  assert.equal(reuse("1日", "1st", "2日"), undefined);
  assert.equal(reuse("12月", "December", "3月"), undefined);
  assert.equal(reuse("5 / 5", "5 of 5", "4 / 5"), undefined);
});

test("large screens are split and a line the model keeps skipping is given up", () => {
  const { screen } = fixture(Array.from({ length: 45 }, (_, i) => "key" + String.fromCharCode(97 + i % 26) + (i > 25 ? "x" : "")));
  const first = screen.batch();
  assert.equal(first.lines.length, 40);
  first.accept(first.lines.slice(1).map((_, i) => `${i + 2}|訳`).join("\n"), true);
  const second = screen.batch();
  assert.equal(second.lines.length, 6);
  second.accept("", true);
  assert.equal(screen.batch().lines.length, 5);
});

test("a request stays wanted only while its unfinished lines are on screen", () => {
  const { spans, screen } = fixture(["Shop", "Exit"]);
  const batch = screen.batch();
  assert.equal(batch.wanted(), true);
  spans[1].getBoundingClientRect = () => ({ top: -20, bottom: 0, width: 1, height: 20 });
  assert.equal(batch.wanted(), true);
  batch.accept("1|店\n");
  assert.equal(batch.wanted(), false);
});

test("translations are kept per game and language, and glossary changes drop only their lines", () => {
  const storage = memoryStorage();
  const first = fixture(["Shop", "Exit"], { storage });
  first.screen.batch().accept("1|店\n2|終了", true);
  const second = fixture(["Shop", "Exit"], { storage });
  assert.deepEqual(second.screen.batch().lines, []);
  assert.deepEqual(second.spans.map((s) => s.textContent), ["店", "終了"]);
  second.screen.forget(["shop"]);
  assert.deepEqual(second.screen.batch().lines, ["Shop"]);
  assert.equal(second.spans[0].textContent, "Shop");
  second.screen.open("other", "ja");
  assert.deepEqual(second.screen.batch().lines, ["Shop", "Exit"]);
});
