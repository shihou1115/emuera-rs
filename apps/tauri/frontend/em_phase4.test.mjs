import test from "node:test";
import assert from "node:assert/strict";
import {
  createConsoleState,
  applyFrontendEvents,
  stateFromSnapshot,
  bgImageLayers,
  partKind,
  partPlainText,
  renderBgImages,
  renderHtmlIsland,
  buildLineElement,
  createLineRenderer,
  LINE_CHUNK_ROWS,
} from "./renderer.mjs";

// ---------------------------------------------------------------------------
// Minimal fake DOM sufficient for every code path triggered by these tests.
// ---------------------------------------------------------------------------

function makeStyle() {
  const style = {};
  style.setProperty = (k, v) => {
    style[k] = String(v);
  };
  return style;
}

function makeElement(tagName) {
  const el = {
    tagName: tagName.toUpperCase(),
    className: "",
    style: makeStyle(),
    dataset: {},
    children: [],
    hidden: false,
    textContent: "",
    src: "",
    alt: "",
    draggable: true,
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    append(...nodes) {
      for (const n of nodes) this.children.push(n);
    },
    replaceChildren(...nodes) {
      this.children = [...nodes];
    },
    removeChild(child) {
      const i = this.children.indexOf(child);
      if (i >= 0) this.children.splice(i, 1);
      return child;
    },
    get lastChild() {
      return this.children[this.children.length - 1] ?? null;
    },
    addEventListener() {},
    setAttribute(k, v) {
      this[k] = v;
    },
    querySelectorAll() {
      return [];
    },
  };
  return el;
}

function makeDoc() {
  return {
    createElement(tagName) {
      return makeElement(tagName);
    },
  };
}

// ---------------------------------------------------------------------------
// 1. createConsoleState defaults
// ---------------------------------------------------------------------------

test("createConsoleState has empty textBox/textBoxVersion/bgImages/htmlIsland", () => {
  const s = createConsoleState();
  assert.equal(s.textBox, "");
  assert.equal(s.textBoxVersion, 0);
  assert.deepEqual(s.bgImages, []);
  assert.deepEqual(s.htmlIsland, []);
});

// ---------------------------------------------------------------------------
// 2. SetTextBox events increment textBoxVersion and do not mutate input
// ---------------------------------------------------------------------------

test("applyFrontendEvents SetTextBox updates textBox and version without mutating input", () => {
  const state = createConsoleState();
  const frozenLines = state.lines;
  const next = applyFrontendEvents(
    state,
    [{ SetTextBox: "abc" }, { SetTextBox: "x" }],
    100,
  );
  assert.equal(next.textBox, "x");
  assert.equal(next.textBoxVersion, 2);

  // input untouched
  assert.equal(state.textBox, "");
  assert.equal(state.textBoxVersion, 0);
  assert.equal(state.lines, frozenLines);
});

// ---------------------------------------------------------------------------
// 3. UpdateBgImages / UpdateHtmlIsland replace with copies (not same array)
// ---------------------------------------------------------------------------

test("UpdateBgImages and UpdateHtmlIsland replace state fields with copies", () => {
  const state = createConsoleState();
  const bgSrc = [{ sprite_name: "a", depth: 1 }];
  const htmlSrc = [{ buttons: [] }];

  const next = applyFrontendEvents(
    state,
    [
      { UpdateBgImages: bgSrc },
      { UpdateHtmlIsland: htmlSrc },
    ],
    0,
  );

  assert.deepEqual(next.bgImages, bgSrc);
  assert.notEqual(next.bgImages, bgSrc); // copy, not same reference
  assert.deepEqual(next.htmlIsland, htmlSrc);
  assert.notEqual(next.htmlIsland, htmlSrc);

  // input state untouched
  assert.deepEqual(state.bgImages, []);
  assert.deepEqual(state.htmlIsland, []);
});

// ---------------------------------------------------------------------------
// 4. stateFromSnapshot copies bg_images / html_island (defaults to [])
// ---------------------------------------------------------------------------

test("stateFromSnapshot copies bg_images/html_island and defaults to [] when absent", () => {
  const bg = [{ sprite_name: "x", depth: 0 }];
  const html = [{ buttons: [] }];
  const snapshot = {
    lines: [],
    title: "",
    bg_color: null,
    anime_timer_ms: 0,
    bg_images: bg,
    html_island: html,
  };

  const s = stateFromSnapshot(snapshot);
  assert.deepEqual(s.bgImages, bg);
  assert.notEqual(s.bgImages, bg); // copy
  assert.deepEqual(s.htmlIsland, html);
  assert.notEqual(s.htmlIsland, html);

  // absent fields default to []
  const empty = stateFromSnapshot({});
  assert.deepEqual(empty.bgImages, []);
  assert.deepEqual(empty.htmlIsland, []);
});

// ---------------------------------------------------------------------------
// 5. bgImageLayers sorts by depth descending, stable for equal depths, no mutation
// ---------------------------------------------------------------------------

test("bgImageLayers sorts by depth descending, stable, does not mutate input", () => {
  const a = { id: "a", depth: 1 };
  const b = { id: "b", depth: 3 };
  const c = { id: "c", depth: 1 };
  const d = { id: "d", depth: 0 };
  const input = [a, b, c, d];
  const originalOrder = [...input];

  const out = bgImageLayers(input);

  // descending by depth; equal depths preserve original order (a before c)
  assert.deepEqual(out.map((l) => l.id), ["b", "a", "c", "d"]);

  // input not mutated
  assert.equal(input.length, originalOrder.length);
  for (let i = 0; i < input.length; i++) {
    assert.equal(input[i], originalOrder[i]);
  }
});

// ---------------------------------------------------------------------------
// 6. partKind / partPlainText for Div joins children lines' plain text with "\n"
// ---------------------------------------------------------------------------

function makeTextPart(text) {
  return { Text: { text, style: {} } };
}

function makeDisplayLine(parts) {
  // Shape expected by linePlainText: { buttons: [{ parts: [...] }] }
  return {
    buttons: [{ parts, is_button: false }],
    is_logical_line: true,
    align: "Left",
  };
}

test("partKind detects Div and partPlainText joins child lines with newline", () => {
  const divPart = {
    Div: {
      children: [
        makeDisplayLine([makeTextPart("hello")]),
        makeDisplayLine([makeTextPart("world")]),
      ],
    },
  };

  assert.equal(partKind(divPart), "Div");
  assert.equal(partPlainText(divPart), "hello\nworld");
});

// ---------------------------------------------------------------------------
// 7. renderBgImages / renderHtmlIsland / Div part in buildLineElement
// ---------------------------------------------------------------------------

test("renderBgImages creates imgs in depth-descending order with clamped opacity and sprite src", () => {
  const doc = makeDoc();
  const container = makeElement("div");
  const layers = [
    { sprite_name: "low", depth: -1, opacity: -1 },
    { sprite_name: "high", depth: 3, opacity: 3 },
    { sprite_name: "mid", depth: 0, opacity: 0.5 },
  ];
  const ctx = { assetBaseUrl: "http://assets", tickMs: 0, assetVersion: 0 };

  renderBgImages(doc, container, layers, ctx);

  // sorted descending by depth: high(3), mid(0), low(-1)
  assert.equal(container.children.length, 3);
  const imgs = container.children;
  assert.ok(imgs.every((el) => el.tagName === "IMG"));

  // src contains sprite name
  assert.match(imgs[0].src, /high/);
  assert.match(imgs[1].src, /mid/);
  assert.match(imgs[2].src, /low/);

  // opacity clamped: 3 -> "1", -1 -> "0"
  assert.equal(imgs[0].style.opacity, "1");
  assert.equal(imgs[2].style.opacity, "0");
});

test("renderHtmlIsland sets hidden true for empty and false otherwise", () => {
  const doc = makeDoc();
  const container = makeElement("div");
  const ctx = { doc, assetBaseUrl: "", assetVersion: 0, tickMs: 0 };

  renderHtmlIsland(doc, container, [], ctx);
  assert.equal(container.hidden, true);

  const line = makeDisplayLine([makeTextPart("hi")]);
  renderHtmlIsland(doc, container, [line], ctx);
  assert.equal(container.hidden, false);
});

test("buildLineElement renders a Div part with em-div class, absolute position, width, and computed marginTop", () => {
  const doc = makeDoc();
  const ctx = {
    doc,
    assetBaseUrl: "",
    assetVersion: 0,
    tickMs: 0,
    fontSize: 20,
  };

  const divPart = {
    Div: {
      display: "Absolute",
      width: 200,
      box_model: {
        margin: { top: { num: 50, is_px: false } },
      },
      children: [],
    },
  };

  const line = makeDisplayLine([divPart]);
  const row = buildLineElement(line, ctx);

  // Find the em-div element within the produced tree.
  function findDiv(el) {
    if (el.className === "em-div") return el;
    for (const child of el.children ?? []) {
      const found = findDiv(child);
      if (found) return found;
    }
    return null;
  }

  const divEl = findDiv(row);
  assert.ok(divEl, "expected an em-div element to be produced");
  assert.equal(divEl.className, "em-div");
  assert.equal(divEl.style.position, "absolute");
  assert.equal(divEl.style.width, "200px");

  // EE: margin は外枠 (width×height) の内側。枠線・背景を持つ内箱が margin 分だけ内側に置かれる。
  // MixedNum {num:50,is_px:false} with fontSize 20 -> (50*20)/100 = 10 -> "10px"
  const box = divEl.children[0];
  assert.equal(box.className, "em-div-box");
  assert.equal(box.style.top, "10px");
  assert.equal(box.style.boxSizing, "border-box");
});

test("relative Div takes no inline width: zero-size anchor at the current position (EE SetWidth is empty)", () => {
  const doc = makeDoc();
  const ctx = { doc, assetBaseUrl: "", assetVersion: 0, tickMs: 0, fontSize: 16 };
  const mk = (xpos) => ({ Div: { display: "Relative", xpos, ypos: 5, width: 300, height: 100, box_model: {}, children: [] } });
  const row = buildLineElement(makeDisplayLine([mk(14), mk(369)]), ctx);
  const anchors = [];
  (function walk(el) {
    if (el.className === "em-div-anchor") anchors.push(el);
    for (const c of el.children ?? []) walk(c);
  })(row);
  assert.equal(anchors.length, 2);
  for (const a of anchors) {
    assert.equal(a.style.width, "0");
    assert.equal(a.style.position, "relative");
    const div = a.children[0];
    assert.equal(div.className, "em-div");
    assert.equal(div.style.position, "absolute");
  }
  assert.equal(anchors[0].children[0].style.left, "14px");
  assert.equal(anchors[1].children[0].style.left, "369px");
});

test("Div negates and clamps depth, marks em-div-hit boxes, and aligns Absolute on positioned rows", () => {
  const doc = makeDoc();
  const ctx = { doc, assetBaseUrl: "", assetVersion: 0, tickMs: 0, fontSize: 16 };
  const findAll = (root, pred, out = []) => {
    if (pred(root)) out.push(root);
    for (const c of root.children ?? []) findAll(c, pred, out);
    return out;
  };
  const mkDiv = (extra) => ({
    Div: { display: "Relative", xpos: 30, ypos: 5, width: 100, height: 40, box_model: {}, children: [], ...extra },
  });

  // depth -> negated i32-clamped zIndex & transparent vs opaque/hover/button/tooltip hit class
  const depthLine = {
    align: "Left",
    buttons: [
      { is_button: false, point_x: 0, parts: [mkDiv({ depth: 10 })] },
      { is_button: false, point_x: 0, parts: [mkDiv({ depth: 1, box_model: { background_color: { r: 1, g: 2, b: 3 } } })] },
      { is_button: false, point_x: 0, parts: [mkDiv({ depth: 0, box_model: { hover_background_color: { r: 4, g: 5, b: 6 } } })] },
      { is_button: true, is_integer: true, input_int: 7, point_x: 0, parts: [mkDiv({ depth: -1 })] },
      { is_button: false, title: "tip", point_x: 0, parts: [mkDiv({ depth: -2147483648 })] },
      { is_button: false, point_x: 0, parts: [mkDiv({ depth: 2147483647 })] },
    ],
  };
  const row = buildLineElement(depthLine, ctx);
  const divs = findAll(row, (el) => el.className === "em-div");
  const boxes = findAll(row, (el) => String(el.className).includes("em-div-box"));
  assert.deepEqual(divs.map((d) => d.style.zIndex), ["-10", "-1", "0", "1", "2147483647", "-2147483647"]);
  assert.deepEqual(boxes.map((b) => b.className), [
    "em-div-box",
    "em-div-box em-div-hit",
    "em-div-box em-div-hit",
    "em-div-box em-div-hit",
    "em-div-box em-div-hit",
    "em-div-box",
  ]);

  // nonbutton tooltip inside Div gets data-has-tooltip="1", plain nonbutton does not
  const tipLine = makeDisplayLine([
    mkDiv({
      children: [{
        align: "Left",
        buttons: [
          { is_button: false, point_x: 0, title: "hint", parts: [makeTextPart("t")] },
          { is_button: false, point_x: 10, parts: [makeTextPart("plain")] },
        ],
      }],
    }),
  ]);
  const segs = findAll(buildLineElement(tipLine, ctx), (el) => el.className === "seg");
  assert.equal(segs.at(-2).dataset.hasTooltip, "1");
  assert.equal(segs.at(-1).dataset.hasTooltip, undefined);

  // Absolute on a positioned row subtracts button.point_x so div left stays relative to row edge 0
  const posLine = {
    align: "Left",
    buttons: [
      { is_button: false, point_x: 0, parts: [makeTextPart("PRE")] },
      { is_button: false, point_x: 45, parts: [mkDiv({ display: "Absolute", xpos: 30 }), mkDiv({ display: "Relative", xpos: 30 })] },
    ],
  };
  const posRow = buildLineElement(posLine, ctx);
  const posDivs = findAll(posRow, (el) => el.className === "em-div");
  assert.equal(posDivs[0].style.left, "-15px");
  assert.equal(posDivs[1].style.left, "30px");
});

test("createLineRenderer keeps existing rows when maxLog trims lines from the front", () => {
  // 履歴上限到達後: 先頭行が捨てられても、残りの行の DOM を外して付け直さないこと
  // (以前は先頭不一致で全行を remove/append しており、上限到達後に毎回 O(全行) になっていた)。
  const doc = makeDoc();
  let built = 0;
  const countingDoc = { createElement: (t) => { if (t === "div") built++; return doc.createElement(t); } };
  const container = makeElement("div");
  const ctx = { doc: countingDoc, assetBaseUrl: "", assetVersion: 0, tickMs: 0, lineHeight: 19, focusColor: "#ff0" };
  const r = createLineRenderer(container, ctx);
  let state = createConsoleState();
  const lines = (n, from) => Array.from({ length: n }, (_, i) => makeDisplayLine([makeTextPart(`L${from + i}`)]));
  state = applyFrontendEvents(state, [{ PrintLines: lines(10, 0) }], 10);
  r.render(state.lines, ctx);
  const kept = r.rows().slice(3);
  built = 0;
  state = applyFrontendEvents(state, [{ PrintLines: lines(3, 10) }], 10);
  r.render(state.lines, ctx);
  assert.equal(r.rows().length, 10);
  assert.equal(built, 3, "only the 3 new rows are built");
  assert.deepEqual(r.rows().slice(0, 7), kept, "surviving rows are the same elements");
  assert.deepEqual(container.children.flatMap((c) => c.children), r.rows());
});

test("createLineRenderer groups rows into chunks and trims whole chunks from either end", () => {
  // 履歴が数万行あると、平坦な子要素の列では出力のたびに全行のレイアウトがやり直しになる。
  const doc = makeDoc();
  const container = makeElement("div");
  const ctx = { doc, assetBaseUrl: "", assetVersion: 0, tickMs: 0, lineHeight: 19, focusColor: "#ff0" };
  const r = createLineRenderer(container, ctx);
  const N = LINE_CHUNK_ROWS;
  const all = Array.from({ length: N * 3 }, (_, i) => makeDisplayLine([makeTextPart(`L${i}`)]));
  const check = (lines) => {
    r.render(lines, ctx);
    const flat = container.children.flatMap((c) => c.children);
    assert.equal(flat.length, lines.length);
    assert.deepEqual(flat, r.rows());
    assert.ok(container.children.every((c) => c.className === "line-chunk" && c.children.length > 0 && c.children.length <= N));
  };
  check(all.slice(0, N * 2 + 10));
  assert.equal(container.children.length, 3);
  const second = container.children[1];
  check(all.slice(N + 5, N * 2 + 10)); // drops chunk 1 whole and 5 rows of chunk 2
  assert.equal(container.children[0], second);
  assert.equal(second.children.length, N - 5);
  check(all.slice(N + 5, N + 20)); // ClearLines-style trim from the back across a chunk boundary
  assert.equal(container.children.length, 1);
  check(all.slice(N + 5, N * 3)); // refill
  check([]);
  assert.equal(container.children.length, 0);
});

test("createLineRenderer.updateTicks refreshes only sprites in rows inside the viewport", () => {
  // アニメタイマーのたびに履歴全体の画像を取り直すと、画像要求で入力処理が詰まる。
  const mkRow = (top) => {
    const img = { dataset: { sprite: `S${top}` }, src: "old" };
    return {
      img,
      getBoundingClientRect: () => ({ top, bottom: top + 20 }),
      querySelectorAll: () => [img],
    };
  };
  const tops = [-200, -60, -10, 50, 90, 130];
  const container = makeElement("div");
  const ctx = { doc: makeDoc(), assetBaseUrl: "http://x", assetVersion: 1, tickMs: 0, lineHeight: 19, focusColor: "#ff0" };
  const r = createLineRenderer(container, ctx);
  r.render(tops.map((t) => makeDisplayLine([makeTextPart(`L${t}`)])), ctx);
  const rows = r.rows().map((row, i) => Object.assign(row, mkRow(tops[i])));
  r.updateTicks({ tickMs: 300, viewportRect: () => ({ top: 0, bottom: 100 }) });
  assert.deepEqual(rows.map((row) => row.img.src !== "old"), [false, false, true, true, true, false]);
  assert.equal(rows[3].img.src, "http://x/sprite/S50?t=300&v=1");
  // 表示領域が分からない場合 (テスト環境など) は従来どおり全部。
  r.updateTicks({ tickMs: 400 });
  assert.ok(rows.every((row) => row.img.src.includes("t=400")));
});


// ---------------------------------------------------------------------------
// TOOLTIP_IMG / TOOLTIP_FORMAT rendering (tooltip.mjs)
// ---------------------------------------------------------------------------
import { tooltipFormatStyle, parseTooltipParts, renderTooltipContent } from "./tooltip.mjs";

function tipDoc() {
  const mk = (tag) => {
    const el = { tag, children: [], style: {}, attrs: {}, _text: null };
    el.appendChild = (c) => { el.children.push(c); return c; };
    Object.defineProperty(el, "textContent", {
      get: () => el._text,
      set: (v) => { el._text = v; el.children = []; },
    });
    return el;
  };
  return { createElement: mk, createTextNode: (text) => ({ tag: "#text", text }) };
}

test("tooltipFormatStyle maps TextFormatFlags alignment and single-line", () => {
  assert.deepEqual(tooltipFormatStyle(0), { textAlign: "left", whiteSpace: "pre-wrap" });
  assert.equal(tooltipFormatStyle(1).textAlign, "center");
  assert.equal(tooltipFormatStyle(2).textAlign, "right");
  assert.equal(tooltipFormatStyle(0x20 | 1).whiteSpace, "pre");
  assert.equal(tooltipFormatStyle(NaN).textAlign, "left");
});

test("parseTooltipParts splits text, br and img; clamps sizes; ignores src-less img", () => {
  const parts = parseTooltipParts("a<br>b<img src='face' width=32 height=\"9999\">c<img width=5>");
  assert.deepEqual(parts.map((p) => p.kind), ["text", "br", "text", "img", "text", "text"]);
  assert.deepEqual(parts[3], { kind: "img", src: "face", width: 32, height: 2048 });
  assert.equal(parts[5].text, "<img width=5>");
});

test("renderTooltipContent builds DOM nodes and never injects markup", () => {
  const doc = tipDoc();
  const el = doc.createElement("div");
  const evil = "<script>alert(1)</script><img src='x\" onerror=\"y'>";
  const parts = renderTooltipContent(doc, el, evil, { custom: true, img_mode: true, format: 1 }, { assetBaseUrl: "emuera://a", assetVersion: 3 });
  assert.equal(el.style.textAlign, "center");
  assert.equal(el.children[0].text, "<script>alert(1)</script>");
  const img = el.children[1];
  assert.equal(img.tag, "img");
  assert.ok(img.src.startsWith("emuera://a/sprite/"));
  assert.ok(!img.src.includes('"'));
  assert.equal(img.onerror, undefined);
  assert.equal(parts.length, 2);
});

test("renderTooltipContent is plain text when TOOLTIP_IMG is off or custom is off", () => {
  const doc = tipDoc();
  const el = doc.createElement("div");
  renderTooltipContent(doc, el, "<img src='a'>", { custom: true, img_mode: false, format: 2 });
  assert.equal(el.textContent, "<img src='a'>");
  assert.equal(el.style.textAlign, "right");
  renderTooltipContent(doc, el, "<img src='a'>", { custom: false, img_mode: true, format: 2 });
  assert.equal(el.textContent, "<img src='a'>");
  assert.equal(el.style.textAlign, "left");
});