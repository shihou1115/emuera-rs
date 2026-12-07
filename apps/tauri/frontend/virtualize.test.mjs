import assert from "node:assert/strict";
import test from "node:test";
import { createLineRenderer, LINE_CHUNK_ROWS as N } from "./renderer.mjs";
import { testDocument } from "./test-document.mjs";

function fixture(viewport) {
  const doc = testDocument();
  const events = new Map();
  doc.addEventListener = (type, fn) => events.set(type, fn);
  const observers = [];
  let resize;
  const selected = new Set();
  doc.getSelection = () => ({ containsNode: el => selected.has(el) });
  doc.defaultView = {
    innerHeight: 200,
    getComputedStyle: () => ({ font: "16px serif", lineHeight: "20px" }),
    ResizeObserver: class {
      constructor(callback) { resize = callback; }
      observe() {}
    },
    IntersectionObserver: class {
      targets = new Set();
      constructor(callback, options) { Object.assign(this, { callback, options }); observers.push(this); }
      observe(el) { this.targets.add(el); }
      unobserve(el) { this.targets.delete(el); }
      disconnect() { this.targets.clear(); }
      notify(target, isIntersecting) { this.callback([{ target, isIntersecting }]); }
    },
  };
  const container = doc.createElement("div");
  container.ownerDocument = doc;
  container.closest = () => viewport;
  const renderer = createLineRenderer(container, { doc, lineHeight: 20, assetBaseUrl: "/assets" });
  const lines = Array.from({ length: 4 * N }, (_, i) => ({
    buttons: [{ parts: [{ Text: { text: String(i) } }] }],
  }));
  lines[2].buttons[0].parts.push({ Image: { resource_name: "face", width: 20, height: 20 } });
  renderer.render(lines);
  for (const chunk of container.children) {
    chunk.contains = el => el === chunk || chunk.findAll(node => node === el).length > 0;
    chunk.querySelector = () => chunk.findAll(el => el.hovered || el.classList.contains("search-current"))[0];
    chunk.getBoundingClientRect = () => ({ height: Number.parseFloat(chunk.style.height) || chunk.children.length * 20 });
    for (const row of chunk.children) row.getBoundingClientRect = () => ({ height: 20 });
  }
  return { renderer, container, lines, doc, events, observers, selected, resize };
}

test("offscreen chunks retain searchable rows, release sprite sources, and restore synchronously", () => {
  const { container, renderer, observers } = fixture();
  const [sprites, chunks] = observers;
  assert.equal(chunks.options.rootMargin, "400px 0px");
  const first = container.children[0];
  const row = renderer.rows()[2];
  const img = row.querySelector("img[data-sprite]");
  sprites.notify(img, true);
  assert.ok(img.src);
  chunks.notify(first, false);
  assert.equal(first.className, "line-chunk line-chunk-virtual");
  assert.equal(first.style.height, N * 20 + "px");
  assert.equal(first.children.length, 0);
  assert.equal(row.parentNode, null);
  assert.equal(renderer.rows()[1].textContent, "1");
  assert.equal(renderer.rowText(1), "1");
  assert.equal(renderer.rowCount(), 4 * N);
  assert.equal(img.src, undefined);
  assert.ok(!sprites.targets.has(img));
  renderer.updateTicks({ tickMs: 18 });
  assert.equal(renderer.revealRow(row), row);
  assert.equal(row.parentNode, first);
  assert.ok(sprites.targets.has(img));
  chunks.notify(first, false);
  chunks.notify(first, true);
  assert.equal(renderer.revealRow(2), row);
});

test("selection, pointer drag, focus, hover, current hit and newest chunks stay attached", () => {
  const { container, renderer, doc, events, observers, selected } = fixture();
  const first = container.children[0];
  const row = renderer.rows()[1];
  const outside = el => observers[1].notify(el, false);
  for (const tail of container.children.slice(-2)) { outside(tail); assert.equal(tail.children.length, N); }
  for (const [protect, unprotect] of [
    [() => selected.add(first), () => selected.clear()],
    [() => events.get("pointerdown")(), () => events.get("pointerup")()],
    [() => { doc.activeElement = row; }, () => { doc.activeElement = null; }],
    [() => { row.hovered = true; }, () => { row.hovered = false; }],
    [() => row.classList.add("search-current"), () => row.classList.remove("search-current")],
  ]) {
    protect(); outside(first); assert.equal(row.parentNode, first); unprotect();
  }
  for (const event of ["selectionchange", "copy"]) {
    outside(first);
    assert.equal(first.children.length, 0);
    selected.add(first);
    events.get(event)();
    assert.equal(first.children.length, N);
    selected.clear();
  }
});

test("size invalidation observes placeholders again and trimming keeps detached rows in order", () => {
  const { renderer, container, lines, observers, resize } = fixture();
  const [first, second] = container.children;
  observers[1].notify(first, false);
  observers[1].notify(second, false);
  container.clientWidth = 800;
  resize();
  assert.ok(observers.at(-1).targets.has(first));
  renderer.render(lines.slice(15));
  assert.equal(first.children.length, 0);
  assert.equal(first.style.height, (N - 15) * 20 + "px");
  assert.equal(renderer.rowText(0), "15");
  renderer.render(lines.slice(15, N + 9));
  assert.equal(container.children.length, 2);
  assert.equal(second.children.length, 9);
  assert.equal(first.children.length, N - 15);
  assert.equal(renderer.rows().at(-1).textContent, String(N + 8));
});

test("restoring a resized chunk above the viewport preserves the following visible row offset", () => {
  const viewport = { clientHeight: 300, scrollTop: 7000, getBoundingClientRect: () => ({ top: 0 }) };
  const { container, observers, renderer, resize } = fixture(viewport);
  const first = container.children[0];
  let rowHeight = 20;
  first.getBoundingClientRect = () => {
    const height = Number.parseFloat(first.style.height) || first.children.length * rowHeight;
    return { height, top: -6000, bottom: -6000 + height };
  };
  observers[1].notify(first, false);
  resize();
  rowHeight = 21;
  const row = renderer.revealRow(1);
  assert.equal(row.parentNode, first);
  assert.equal(viewport.scrollTop, 7000 + N);
});
