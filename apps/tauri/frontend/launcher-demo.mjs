// launcher-demo.mjs — "Play the bundled demo" entry on the launcher screen.
// DOM, invoke, openGame and toast are injected; nothing touches globals at import time.

const BUTTON_ID = "launcher-demo-btn";
const LABEL = "デモを遊ぶ（喫茶ひだまり）";
const TITLE = "同梱のデモバリアント（喫茶ひだまり）を開きます";
const MISSING = "同梱デモが見つかりませんでした。";

const inflight = new WeakMap();

async function lookup(invoke) {
  try {
    const path = await invoke("get_bundled_demo_path");
    return typeof path === "string" && path.trim() !== "" ? path : null;
  } catch {
    return null;
  }
}

/**
 * Adds the demo button to the launcher when the app ships `examples/llm-demo`.
 * Idempotent: repeated calls neither duplicate the button nor start a second lookup
 * while one is in flight. Resolves to the button, or null when there is no demo.
 */
export function initDemoLauncher({ doc, invoke, openGame, toast }) {
  const existing = doc.getElementById(BUTTON_ID);
  if (existing) return Promise.resolve(existing);
  if (inflight.has(doc)) return inflight.get(doc);

  const task = (async () => {
    const path = await lookup(invoke);
    if (!path || doc.getElementById(BUTTON_ID)) return doc.getElementById(BUTTON_ID) ?? null;
    const actions = doc.getElementById("launcher-actions") ?? doc.querySelector(".launcher-actions");
    if (!actions) return null;
    const btn = doc.createElement("button");
    btn.id = BUTTON_ID;
    btn.type = "button";
    btn.className = "secondary";
    btn.textContent = LABEL;
    btn.title = TITLE;
    btn.addEventListener("click", async () => {
      const current = (await lookup(invoke)) ?? null;
      if (!current) {
        toast(MISSING);
        return;
      }
      openGame(String(current));
    });
    actions.appendChild(btn);
    return btn;
  })().finally(() => inflight.delete(doc));
  inflight.set(doc, task);
  return task;
}
