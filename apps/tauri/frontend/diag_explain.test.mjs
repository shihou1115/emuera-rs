// diag_explain.test.mjs — AI diagnostic explanation renderer, quick fixes and same-cause grouping.

import { test } from "node:test";
import assert from "node:assert/strict";

import {
  ENGINE_NOTE, MAX_RELATED, diagnosticKind, groupDiagnostics, parsePosition, patchText, relatedDiagnostics,
  renderEdit, renderExplanation, renderQuickFixes,
} from "./diag-explain.mjs";
import { EN } from "./i18n-en.mjs";
import { compileDictionary, translateWith } from "./i18n.mjs";

class Node {
  constructor(tag) {
    this.tagName = tag.toUpperCase();
    this.children = [];
    this.dataset = {};
    this.className = "";
    this.ownText = "";
    this.listeners = new Map();
  }
  get textContent() { return this.ownText + this.children.map((child) => child.textContent).join(""); }
  set textContent(text) { this.children = []; this.ownText = String(text ?? ""); }
  append(...kids) { this.children.push(...kids); }
  addEventListener(name, fn) { this.listeners.set(name, [...(this.listeners.get(name) ?? []), fn]); }
  click() { for (const fn of this.listeners.get("click") ?? []) fn({}); }
  findAll(predicate) { return this.children.flatMap((child) => [...(predicate(child) ? [child] : []), ...child.findAll(predicate)]); }
}
const doc = { createElement: (tag) => new Node(tag) };
const root = (nodes) => { const r = new Node("div"); r.append(...nodes); return r; };
const byClass = (node, name) => node.findAll((n) => n.className.split(" ").includes(name));

test("explanation shows the fix location, confidence and verified edits with their status", () => {
  const data = {
    summary: "関数が未定義", root_cause: "綴り違い", cautions: ["他の呼び出しも確認"], fix_location: "script", confidence: "high",
    patch_snippet: "--- a/ERB/A.ERB\n...", unified_diff: "--- a/ERB/A.ERB\n+++ b/ERB/A.ERB\n@@ -1,1 +1,1 @@\n-CALL FOO\n+CALL FOO2\n",
    edits: [{ file: "ERB/A.ERB", line_start: 3, line_end: 3, original: "CALL FOO", replacement: "CALL FOO2" }],
    verified_edits: [
      { file: "ERB/A.ERB", line_start: 5, line_end: 5, stated_line_start: 3, stated_line_end: 3, original: "CALL FOO", replacement: "CALL FOO2", status: "relocated" },
      { file: "ERB/B.ERB", line_start: 9, line_end: 10, stated_line_start: 9, stated_line_end: 10, original: "A\r\nB", replacement: "C", status: "mismatch" },
    ],
  };
  const { nodes, patch } = renderExplanation(doc, data);
  const r = root(nodes);
  assert.equal(byClass(r, "diag-fix-badge")[0].textContent, "スクリプトを修正");
  assert.equal(byClass(r, "diag-fix-badge")[0].dataset.location, "script");
  assert.equal(byClass(r, "diag-confidence")[0].textContent, "確信度: 高");
  assert.match(r.textContent, /概要 関数が未定義原因 綴り違い/);
  assert.match(r.textContent, /注意点 他の呼び出しも確認$/);
  const edits = byClass(r, "diag-edit");
  assert.equal(edits.length, 2, "verified edits are preferred over the raw edits");
  assert.deepEqual(edits.map((e) => e.dataset.status), ["relocated", "mismatch"]);
  assert.match(edits[0].textContent, /^ERB\/A\.ERB:5位置を補正AI の指定: 3 行目-CALL FOO\n\+CALL FOO2\n$/);
  assert.match(edits[1].textContent, /^ERB\/B\.ERB:9-10不一致-A\n-B\n\+C\n$/);
  assert.ok(!byClass(r, "ai-result").length, "no free-text snippet when there are edits");
  assert.equal(patch, data.unified_diff);
  assert.ok(!r.textContent.includes(ENGINE_NOTE));
});

test("engine answers carry a note and fall back to the snippet; unverified edits render without status", () => {
  const engine = root(renderExplanation(doc, {
    summary: "s", root_cause: "r", cautions: [], fix_location: "engine", confidence: "medium", patch_snippet: "", edits: [],
  }).nodes);
  assert.equal(byClass(engine, "diag-fix-badge")[0].textContent, "エンジン側の問題");
  assert.equal(byClass(engine, "diag-engine-note")[0].textContent, ENGINE_NOTE);
  assert.ok(!byClass(engine, "diag-edits").length);

  // An older backend: no new fields at all → the old layout.
  const old = renderExplanation(doc, { summary: "s", root_cause: "r", patch_snippet: "PRINTL x", cautions: "c" }, { preClass: "logbox" });
  const oldRoot = root(old.nodes);
  assert.equal(oldRoot.textContent, "概要 s原因 rPRINTL x注意点 c");
  assert.equal(byClass(oldRoot, "logbox").length, 1);
  assert.ok(!byClass(oldRoot, "diag-ai-meta").length);
  assert.equal(old.patch, "PRINTL x");

  const edit = renderEdit(doc, { file: "ERB/A.ERB", line_start: 2, line_end: 2, original: "X", replacement: "" });
  assert.equal(edit.textContent, "ERB/A.ERB:2-X\n");
  assert.equal(edit.dataset.status, undefined);
  assert.equal(patchText({ unified_diff: "", patch_snippet: "snippet" }), "snippet");
  assert.equal(patchText(null), "");
});

test("quick fixes show label, edit and a copy button; absence is tolerated", () => {
  const copied = [];
  const nodes = renderQuickFixes(doc, { quick_fixes: [
    { kind: "rename", label: "FOO2 に置換", edit: { file: "ERB/A.ERB", line: 4, original: "CALL FOO", replacement: "CALL FOO2" } },
    { kind: "signature", label: "引数は 1〜2 個", edit: null },
  ] }, (text) => copied.push(text));
  const r = root(nodes);
  assert.equal(byClass(r, "diag-quick-fixes")[0].children.length, 2);
  assert.match(r.textContent, /FOO2 に置換ERB\/A\.ERB:4-CALL FOO\n\+CALL FOO2\n置換後をコピー引数は 1〜2 個/);
  const buttons = r.findAll((n) => n.tagName === "BUTTON");
  assert.equal(buttons.length, 1);
  buttons[0].click();
  assert.deepEqual(copied, ["CALL FOO2"]);
  for (const missing of [null, {}, { quick_fixes: "x" }]) {
    assert.equal(root(renderQuickFixes(doc, missing)).textContent, "クイック修正はありません");
  }
});

test("same message or same file + same kind are grouped; the first occurrence stays primary", () => {
  const pos = (filename, line_no) => ({ filename, line_no });
  const list = [
    { level: "Warn", message: "未定義の変数 X:1", position: pos("ERB/A.ERB", 3) },
    { level: "Warn", message: "未定義の関数 FOO", position: pos("ERB/B.ERB", 9) },
    { level: "Warn", message: "未定義の変数 X:2", position: pos("ERB/A.ERB", 7) }, // same file, same kind
    { level: "Warn", message: "未定義の変数 X:2", position: pos("ERB/C.ERB", 1) }, // same message text
    { level: "Warn", message: "未定義の変数 X:5", position: pos("ERB/D.ERB", 2) }, // other file, other text
    { level: "Error", message: "未定義の関数 FOO", position: pos("ERB/B.ERB", 9) }, // other level
    { level: "Warn", message: "未定義の関数 FOO", position: pos("ERB/B.ERB", 9) }, // duplicate
  ];
  const groups = groupDiagnostics(list);
  assert.deepEqual(groups.map((g) => g.items.length), [3, 2, 1, 1]);
  assert.equal(groups[0].primary, list[0]);
  assert.equal(groups[1].last, 6);
  assert.deepEqual(relatedDiagnostics(groups[0]), [
    { message: "未定義の変数 X:2", position: pos("ERB/A.ERB", 7) },
    { message: "未定義の変数 X:2", position: pos("ERB/C.ERB", 1) },
  ]);
  assert.deepEqual(relatedDiagnostics(groups[1]), [], "the duplicate of the primary is not repeated");
  assert.equal(diagnosticKind("  a 12\tb 3 "), "a # b #");

  const many = Array.from({ length: 30 }, (_, i) => ({ level: "Warn", message: "同じ", position: pos("ERB/A.ERB", i + 1) }));
  assert.equal(relatedDiagnostics(groupDiagnostics(many)[0]).length, MAX_RELATED);
  assert.deepEqual(groupDiagnostics(null), []);
});

test("positions parse from file:line strings", () => {
  assert.deepEqual(parsePosition("ERB/A.ERB:12"), { filename: "ERB/A.ERB", line_no: 12 });
  assert.deepEqual(parsePosition("C:\\game\\ERB\\A.ERB:3"), { filename: "C:\\game\\ERB\\A.ERB", line_no: 3 });
  assert.equal(parsePosition("a.json"), null);
  assert.equal(parsePosition(""), null);
});

test("new diagnostic UI strings are in EN", () => {
  const strings = [
    "スクリプトを修正", "設定を修正", "エンジン側の問題", "無視してよい", "照合済み", "位置を補正", "不一致", "読めません",
    "修正案", "静的解析とクイック修正", "解析中…", "クイック修正はありません", "静的解析を利用できません", "置換後をコピー",
    "置換後のテキストをコピーしました", ENGINE_NOTE,
  ];
  for (const ja of strings) assert.ok(Object.hasOwn(EN, ja), ja);
  const en = compileDictionary(EN);
  assert.equal(translateWith(en, "確信度: 高"), "Confidence: high");
  assert.equal(translateWith(en, "AI の指定: 3 行目"), "AI said: line 3");
  assert.equal(translateWith(en, "同じ原因と思われる警告 4 件"), "4 more warnings that look like the same cause");
  assert.equal(translateWith(en, "「FINDELEMENT」の引数仕様"), "Arguments of \"FINDELEMENT\"");
  assert.equal(translateWith(en, "「TAREGT」の綴り違いの可能性: TARGET"), "Possible typo for \"TAREGT\": TARGET");
  assert.equal(translateWith(en, "「VAR」の定義: ERB/A.ERB:10"), "Definition of \"VAR\": ERB/A.ERB:10");
  assert.equal(translateWith(en, "閉じられていない '%' を削除"), "Remove unclosed '%'");
  assert.equal(translateWith(en, "文字として表示するため '\\%' にエスケープ"), "Escape as '\\%' to print literally");
  assert.equal(
    translateWith(en, "目安: 通常 512〜1024 / 思考オン・診断用途は 2048 以上（診断・構造化出力時は自動で底上げ）"),
    "Guide: 512–1024 normally / 2048+ for reasoning or diagnostics (raised automatically for diagnostics and structured JSON)",
  );
});
