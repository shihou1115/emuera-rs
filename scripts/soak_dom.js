// WebDriver execute/sync evaluates this function in the packaged game's WebView.
// Only DOM state and the same input handlers used by a player are used here.
(function soakDom(command) {
  const body = document.body;
  const input = document.getElementById("input");
  const loaded = body?.dataset.loaded === "1";
  const wait = body?.dataset.wait || "none";
  const kind = document.getElementById("wait-chip")?.dataset.kind || "idle";
  const overlays = document.querySelectorAll(".modal-overlay");
  const modal = overlays[overlays.length - 1];
  const picker = modal?.querySelector(".language-picker");
  const launcher = document.getElementById("launcher");
  let dialog = null;
  if (picker) dialog = "language";
  else if (modal) dialog = modal.querySelector(".modal-head")?.textContent.trim().slice(0, 160) || "modal";
  else if (loaded && launcher && !launcher.classList.contains("hidden")) dialog = "launcher";

  if (command.op === "language") {
    // Select Japanese only in the first-run language picker, never another dialog.
    const button = picker?.querySelector("button[data-lang='ja']");
    if (!button || button.disabled || overlays.length !== 1) return false;
    button.click();
    return true;
  }

  // #lines consists of .line-chunk containers. Older chunks can be virtualized.
  // Walk backwards so polling a full backlog takes bounded time and memory.
  const lines = document.getElementById("lines");
  const tail = [];
  let length = 0;
  for (let chunk = lines?.lastElementChild; chunk && length < 8192; chunk = chunk.previousElementSibling) {
    for (let row = chunk.lastElementChild; row && length < 8192; row = row.previousElementSibling) {
      const line = row.textContent.slice(-(8192 - length));
      tail.push(line);
      length += line.length + 1;
    }
  }
  const text = tail.reverse().join("\n");
  const islandEl = document.getElementById("html-island");
  const island = islandEl && !islandEl.hidden ? islandEl.textContent.slice(0, 8192) : "";

  // Typing, hover, animation and recycling a row with identical contents are
  // not a new prompt. Keep at most the last screen, even in a multi-hour run.
  const key = Symbol.for("emuera-rs.soak.observed-screen");
  const state = window[key] ??= {revision: 0, submitted: -1};
  if (state.text !== text || state.island !== island || state.wait !== wait ||
      state.loaded !== loaded || state.dialog !== dialog) {
    Object.assign(state, {text, island, wait, loaded, dialog});
    state.revision++;
  }
  const revision = state.revision;
  // Edge WebDriver's DevTools console keeps every value returned to the client
  // for the whole session, so polling returns only small state. Screen text
  // stays in the page: patterns are matched here and only the result returns.
  if (command.op === "observe") {
    const diagnostic = document.getElementById("diag-badge")?.dataset.level ?? null;
    return {loaded, wait, kind, dialog, revision, diagnostic};
  }
  if (command.op === "match") {
    const screen = text + "\n" + island;
    const matched = new RegExp(command.expect, "u").test(screen);
    let counter = null;
    if (matched && command.counter) {
      for (const found of screen.matchAll(new RegExp(command.counter, "gu"))) counter = found[1];
      if (counter !== null) counter = counter.normalize("NFKC");
    }
    return {revision, matched, counter};
  }
  if (command.op === "tail") return (text + "\n" + island).slice(-1000);
  if (command.op === "diagnostics") {
    // One entry per row of the warnings panel (same-cause rows are grouped there).
    return Array.from(document.querySelectorAll("#diag-list > li.diag-item"), (item) => ({
      level: item.className.replace(/.*\blvl-(\w+).*/, "$1"),
      position: item.querySelector(".diag-pos")?.textContent ?? "",
      message: (item.querySelector(".diag-msg")?.textContent ?? "").slice(0, 300),
      related: item.querySelectorAll(".diag-related li").length,
    }));
  }

  if (command.op !== "submit" || !loaded || dialog || !input || input.disabled ||
      command.revision !== revision || command.wait !== wait || state.submitted === revision ||
      !["int", "str", "enter", "key"].includes(kind) || typeof command.value !== "string") return false;
  state.submitted = revision;
  input.focus();
  input.value = command.value;
  input.dispatchEvent(new Event("input", {bubbles: true}));
  // The frontend clears the field synchronously when ONEINPUT or AnyKey
  // accepts typed text. Sending Enter then could submit a second action.
  if (command.value && input.value === "") return true;
  const enter = {key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true};
  input.dispatchEvent(new KeyboardEvent("keydown", enter));
  input.dispatchEvent(new KeyboardEvent("keyup", enter));
  return true;
})
