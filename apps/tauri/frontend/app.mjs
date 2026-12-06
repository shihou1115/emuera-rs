// app.mjs — session controller (headless, testable) + DOM wiring (bootDom).
// `invoke` and timers are injectable; nothing here touches Tauri/DOM globals at import time.

import {
  createConsoleState, stateFromSnapshot, applyFrontendEvents, extractPlainLog,
  createLineRenderer, renderCbg, rgbCss, buttonInputText, cbgButtonTooltip,
  renderBgImages, renderHtmlIsland,
} from "./renderer.mjs";
import { InputHistory, createMacroController, resolveMacroKey } from "./macros.mjs";
import { createSoundPlayer } from "./sound.mjs";
import { createDomLocalizer, askLanguage, savedLanguage, saveLanguage, t } from "./i18n.mjs";
import { showConfigDialog, showDebugDialog, showClipboardDialog, showMacroDialog, showLlmDialog, showRemoteConfirmDialog, showUpdateDialog } from "./dialogs.mjs";
import {
  MAX_DIAGNOSTICS, LEVEL_LABEL, diagnosticsFrom, errorDiagnostic, diagnosticsSummary, diagnosticsText, formatPosition,
  waitChip, resolveAppShortcut, stepZoom, clampZoom, findMatches, relativeTime, isLoopbackUrl, isUnsafeForAiAuto, nextRequestId, callWithRemoteConfirm,
} from "./ui.mjs";

export { callWithRemoteConfirm };

export function detectInvoke(g = globalThis) {
  const f = g.__TAURI_INTERNALS__?.invoke ?? g.__TAURI__?.core?.invoke;
  return typeof f === "function" ? f.bind(g.__TAURI_INTERNALS__?.invoke ? g.__TAURI_INTERNALS__ : g.__TAURI__.core) : null;
}

export function defaultTimers(g = globalThis) {
  return {
    setTimeout: (f, ms) => g.setTimeout(f, ms),
    clearTimeout: (id) => g.clearTimeout(id),
    setInterval: (f, ms) => g.setInterval(f, ms),
    clearInterval: (id) => g.clearInterval(id),
    now: () => (g.performance?.now ? g.performance.now() : Date.now()),
  };
}

const WAIT_TEXT_TYPES = new Set(["IntValue", "IntButton", "StrValue", "AnyValue", "EnterKey", "AnyKey"]);

/** C# EmueraConsole.InputMouseKey types (1=mouse, 2=wheel, 3=key). */
export const PRIMITIVE_KIND_MOUSE = 1;
export const PRIMITIVE_KIND_WHEEL = 2;
export const PRIMITIVE_KIND_KEY = 3;
/** DOM mouse button -> WinForms MouseButtons bitmask. */
export const MOUSE_BUTTON_MASK = { 0: 0x100000, 1: 0x400000, 2: 0x200000 };

export function keyModifiersMask(ev) {
  return (ev?.shiftKey ? 0x10000 : 0) | (ev?.ctrlKey ? 0x20000 : 0) | (ev?.altKey ? 0x40000 : 0);
}

export function firstCodePoint(s) {
  const cp = [...String(s)][0];
  return cp ?? "";
}

export function createSessionController({
  invoke, timers = defaultTimers(), onChange = () => {}, onNotify = () => {}, onBeforeInput = () => {}, confirmRemote,
}) {
  if (typeof invoke !== "function") throw new Error("invoke is required");
  const s = {
    snapshot: null,
    console: createConsoleState(),
    pending: null,
    pending_async: null,
    epoch: null,
    asyncStreamText: "",
    assetBaseUrl: "http://emuera.localhost",
    assetVersion: 0,
    mesSkip: false,
    cbgHit: -1,
    quit: false,
    busy: false,
    error: null,
    countdown: null, // { requestId, remainingMs, displayTime }
    history: new InputHistory(),
    diagnostics: [], // [{ level, message, position, source }] — warnings + errors, newest last
    recent: [], // launcher entries from get_recent_games
  };
  let asyncWork = null;
  let continueTimer = null;
  let timeoutTimer = null;
  let countdownTimer = null;
  let timeoutFor = null;
  let animeTimer = null;
  let animeMs = 0;
  let t0 = timers.now();
  let chain = Promise.resolve();
  let hostPatch = null;
  let hostTimer = null;
  let lastHostFlush = -Infinity;
  const keyQueue = [];
  let keyFlushChain = Promise.resolve();
  // A button pressed while a step is running (e.g. a TINPUT timeout being processed) is
  // replayed once the step finishes instead of being dropped.
  let deferredButton = null;

  const emit = (what = "state") => onChange(ctrl, what);
  const maxLog = () => s.snapshot?.max_log ?? 0;
  const exclusive = (fn) => {
    const run = chain.then(fn, fn);
    chain = run.catch(() => {});
    return run;
  };

  function clearContinue() { if (continueTimer != null) { timers.clearTimeout(continueTimer); continueTimer = null; } }
  function clearInputTimers() {
    if (timeoutTimer != null) timers.clearTimeout(timeoutTimer);
    if (countdownTimer != null) timers.clearInterval(countdownTimer);
    timeoutTimer = countdownTimer = null;
    timeoutFor = null;
    s.countdown = null;
  }
  function setAnime(ms) {
    if (animeTimer != null) { timers.clearInterval(animeTimer); animeTimer = null; }
    animeMs = ms > 0 ? ms : 0;
    if (animeMs > 0) animeTimer = timers.setInterval(() => emit("tick"), animeMs);
  }

  function armTimeout() {
    const p = s.pending;
    if (!p || p.timelimit == null || p.timelimit < 0) { clearInputTimers(); return; }
    if (timeoutFor === p.id) return; // same request: keep the running timer
    clearInputTimers();
    timeoutFor = p.id;
    const deadline = timers.now() + p.timelimit;
    s.countdown = { requestId: p.id, remainingMs: p.timelimit, displayTime: !!p.display_time };
    timeoutTimer = timers.setTimeout(() => {
      timeoutTimer = null;
      const id = p.id;
      clearInputTimers();
      ctrl.submitTimeout(id).catch(fail);
    }, p.timelimit);
    if (p.display_time) {
      countdownTimer = timers.setInterval(() => {
        if (s.countdown) { s.countdown.remainingMs = Math.max(0, deadline - timers.now()); emit("countdown"); }
      }, 100);
    }
  }

  function addDiagnostics(added) {
    if (!added.length) return;
    s.diagnostics = [...s.diagnostics, ...added].slice(-MAX_DIAGNOSTICS);
    onNotify({ kind: "diagnostics", added: added.length });
  }

  function fail(e) {
    s.error = String(e?.message ?? e);
    addDiagnostics([errorDiagnostic(s.error)]);
    onNotify({ kind: "error", message: s.error });
    emit();
  }

  function applyAssets(o) {
    if (o?.asset_version != null) s.assetVersion = o.asset_version;
    if (o?.asset_base_url) s.assetBaseUrl = o.asset_base_url;
  }

  function setPendingAsync(update) {
    const pending = update.pending_async ?? null;
    const epoch = update.epoch ?? s.epoch;
    const changed = pending?.request_id !== s.pending_async?.request_id || epoch !== s.epoch;
    s.epoch = epoch;
    s.pending_async = pending;
    if (!changed) return;
    const previous = asyncWork;
    if (previous) {
      previous.abort.abort();
      previous.cancelled = invoke("cancel_llm_request", { request_id: "async-" + previous.id }).catch(() => {});
    }
    asyncWork = null;
    s.asyncStreamText = "";
    if (!pending) return;

    const work = { id: pending.request_id, epoch, abort: new AbortController() };
    asyncWork = work;
    work.done = Promise.resolve().then(async () => {
      // A newer epoch can retain the same request. Let the previous resolver release its registration.
      if (previous?.id === work.id) await Promise.all([previous.done, previous.cancelled]);
      if (work.abort.signal.aborted) return;
      const result = await callWithRemoteConfirm(
        (args) => invoke("resolve_async_llm", args),
        (allow_remote, confirm_token) => ({ request_id: work.id, allow_remote, ...(confirm_token && { confirm_token }) }),
        { confirmRemote, signal: work.abort.signal },
      );
      if (asyncWork !== work || work.abort.signal.aborted) return;
      if (result === null) {
        await ctrl.cancelAsync("declined");
      } else if (result.epoch === work.epoch && result.data) {
        ctrl.applyBatch(result.data);
      } else if (!result.needs_confirmation) {
        await ctrl.init();
      }
    }).catch(async (error) => {
      if (asyncWork === work && !work.abort.signal.aborted) {
        fail(error);
        await ctrl.init().catch(() => {});
      }
    });
  }

  function resetForSnapshot() {
    clearContinue();
    clearInputTimers();
    deferredButton = null;
  }

  function step(cmd, args) {
    return exclusive(async () => {
      s.busy = true;
      clearContinue();
      try {
        if (cmd.startsWith("submit_")) onBeforeInput();
        return ctrl.applyBatch(await invoke(cmd, args));
      }
      finally {
        s.busy = false;
        emit();
        const pressed = deferredButton;
        deferredButton = null;
        if (pressed) ctrl.onButtonClick(pressed.button, pressed.opts)?.catch(fail);
      }
    });
  }

  function drainKeyQueue() {
    if (keyQueue.length === 0) return keyFlushChain;
    keyFlushChain = keyFlushChain.then(async () => {
      while (keyQueue.length > 0) {
        const nextKey = keyQueue.shift();
        try {
          await invoke("update_host_input", nextKey);
        } catch {
          // Ignore key delivery error when unloaded
        }
      }
    });
    return keyFlushChain;
  }

  const ctrl = {
    state: s,
    get tickMs() { return Math.max(0, Math.round(timers.now() - t0)); },
    get canInput() { return !!s.pending && !s.pending_async && !s.busy; },

    async cancelAsync(reason = "user_cancel") {
      const pending = s.pending_async;
      if (!pending || asyncWork?.cancelling) return null;
      const work = asyncWork;
      if (work) {
        work.cancelling = true;
        work.abort.abort();
      }
      try {
        const batch = await invoke("cancel_async_llm", { request_id: pending.request_id, reason });
        if (asyncWork === work) return ctrl.applyBatch(batch);
      } catch (error) {
        if (asyncWork === work) {
          if (work) work.cancelling = false;
          // The server may have committed a result just before this cancellation arrived.
          await ctrl.init();
          if (asyncWork === work) fail(error);
        }
      }
      return null;
    },

    onAsyncChunk({ request_id, delta_content, epoch } = {}) {
      if (epoch !== s.epoch || request_id !== s.pending_async?.request_id
          || !s.pending_async?.stream || asyncWork?.abort.signal.aborted || !delta_content) return false;
      s.asyncStreamText += delta_content;
      emit("async_chunk");
      return true;
    },

    applySnapshot(snap) {
      if (snap.epoch != null && s.epoch != null && snap.epoch < s.epoch) return snap;
      resetForSnapshot();
      s.snapshot = snap;
      s.console = stateFromSnapshot(snap);
      s.pending = snap.pending_input ?? null;
      s.aiInputSensitive = snap.ai_input_sensitive;
      setPendingAsync(snap);
      s.quit = !!snap.quit;
      s.error = snap.error ?? null;
      s.cbgHit = -1;
      applyAssets(snap);
      t0 = timers.now();
      setAnime(snap.anime_timer_ms ?? 0);
      // The snapshot carries the full list: replace (load / reboot start a fresh list).
      s.diagnostics = diagnosticsFrom(snap.warnings, "load").slice(-MAX_DIAGNOSTICS);
      if (snap.error) s.diagnostics.push(errorDiagnostic(snap.error));
      if (s.diagnostics.length) onNotify({ kind: "diagnostics", added: s.diagnostics.length });
      armTimeout();
      if (snap.running && !s.pending && !s.pending_async) scheduleContinue(0);
      emit();
      return snap;
    },

    /** Apply a StepBatch and schedule continuation. */
    applyBatch(batch) {
      if (!batch || (batch.epoch != null && s.epoch != null && batch.epoch < s.epoch)) return batch;
      applyAssets(batch);
      if (batch.events?.length) s.console = applyFrontendEvents(s.console, batch.events, maxLog());
      // EM+EE PLAYSOUND / PLAYBGM...: side effects, handled by the DOM layer's sound player.
      for (const ev of batch.events ?? []) {
        if (ev && typeof ev === "object" && "Sound" in ev) onNotify({ kind: "sound", cmd: ev.Sound });
      }
      if (batch.anime_timer_ms != null) s.console.animeTimerMs = batch.anime_timer_ms;
      if (s.console.animeTimerMs !== animeMs) setAnime(s.console.animeTimerMs);
      s.pending = batch.pending_input ?? null;
      s.aiInputSensitive = batch.ai_input_sensitive;
      setPendingAsync(batch);
      if (batch.rejected) onNotify({ kind: "rejected" });
      const added = diagnosticsFrom(batch.warnings, "runtime");
      // A rejected input's message (e.g. "数値を入力してください") is feedback, not a diagnostic.
      if (batch.error && !batch.rejected) added.push(errorDiagnostic(batch.error));
      addDiagnostics(added);
      if (batch.error) { s.error = batch.error; onNotify({ kind: "error", message: batch.error }); }
      if (batch.quit) { s.quit = true; clearContinue(); clearInputTimers(); onNotify({ kind: "quit" }); }
      else {
        // M7: rejected input on same TINPUT keeps the running timer alive instead of resetting.
        if (!(batch.rejected && s.pending?.id === timeoutFor)) {
          if (!batch.rejected) clearInputTimers();
          armTimeout();
        }
        if (batch.await_ms != null && batch.await_ms >= 0) scheduleContinue(batch.await_ms);
        else if (batch.step_limit_reached && !s.pending && !s.pending_async) scheduleContinue(0);
      }
      emit();
      return batch;
    },

    async init() {
      try { return ctrl.applySnapshot(await invoke("get_session_state", {})); } catch (e) { fail(e); return null; }
    },
    async loadGame(gameDir, saveDir, debugMode) {
      const args = { game_dir: gameDir };
      if (saveDir) args.save_dir = saveDir;
      if (debugMode != null) args.debug_mode = !!debugMode;
      return ctrl.applySnapshot(await invoke("load_game", args));
    },
    async pickAndLoad() {
      const dir = await invoke("pick_game_dir", {});
      if (!dir) return null;
      return ctrl.loadGame(dir);
    },
    async gotoTitle() { return ctrl.applySnapshot(await invoke("goto_title", {})); },
    async rebootGame() { return ctrl.applySnapshot(await invoke("reboot_game", {})); },
    async reloadErb() { return ctrl.applySnapshot(await invoke("reload_erb", {})); },
    async minimizeWindow() { return invoke("minimize_window", {}); },
    async outputLog(hideInfo) {
      const args = {};
      if (hideInfo != null) args.hide_info = hideInfo;
      return invoke("output_log", args);
    },

    // ---- stepping (serialised)
    async submitText(text, { mesSkip = false, byMouse = false } = {}) {
      if (!s.pending || s.pending_async) return null;
      s.history.push(text);
      const args = { text };
      if (mesSkip || s.mesSkip) args.mes_skip = true;
      if (byMouse) args.by_mouse = true;
      return step("submit_text_input", args);
    },
    async submitPrimitive({ kind, keyOrButton, modifiers, x, y }) {
      if (!s.pending || s.pending.input_type !== "PrimitiveMouseKey") return null;
      const args = { kind, key_or_button: keyOrButton };
      if (modifiers != null) args.modifiers = modifiers;
      if (x != null) args.x = x;
      if (y != null) args.y = y;
      return step("submit_primitive_input", args);
    },
    async submitTimeout(requestId) {
      return step("submit_timeout", { request_id: requestId ?? s.pending?.id });
    },
    async continueRun() { return step("continue_run", {}); },

    // ---- input semantics
    /** Enter key. Ignored while IME composing. Returns promise|null. */
    onEnter(text, { isComposing = false, mesSkip = false } = {}) {
      if (isComposing || !s.pending || s.busy) return null;
      if (s.pending.input_type === "PrimitiveMouseKey") return null;
      return ctrl.submitText(text, { mesSkip });
    },
    /** Text changed in the input box: ONEINPUT(S)/AnyKey auto-submit. NEVER during IME composition. */
    onInputChanged(text, { isComposing = false, lastLength = 0 } = {}) {
      const p = s.pending;
      if (isComposing || !p || s.busy || !text) return null;
      if (p.input_type === "PrimitiveMouseKey") return null;
      if (text.length <= lastLength) return null;
      if (p.input_type === "AnyKey") return ctrl.submitText("");
      if (p.one_input) return ctrl.submitText(firstCodePoint(text.slice(lastLength)));
      return null;
    },
    /** Left-click on a display button (`MainWindow.cs:370-382`). */
    onButtonClick(button, { rightHeld = false } = {}) {
      if (s.busy) { deferredButton = { button, opts: { rightHeld } }; return null; }
      const p = s.pending;
      if (!p || p.input_type === "PrimitiveMouseKey" || !WAIT_TEXT_TYPES.has(p.input_type)) return null;
      let text = buttonInputText(button);
      if (p.one_input && !s.snapshot?.allow_long_input_by_mouse) text = firstCodePoint(text);
      return ctrl.submitText(text, { byMouse: true, mesSkip: rightHeld });
    },
    /**
     * Mouse down on console background (`MainWindow.mainPicBox_MouseDown`).
     * ev: {button:0|1|2, x, y} where (x, y) is viewport top-left.
     */
    onConsoleMouseDown(ev, { isBacklog = false, onButton = false } = {}) {
      const res = { snapToBottom: false, action: "none" };
      if (!s.snapshot?.use_mouse || s.busy) return res;
      const p = s.pending;
      if (p?.input_type === "PrimitiveMouseKey") {
        res.action = "primitive";
        ctrl.submitPrimitive({
          kind: PRIMITIVE_KIND_MOUSE,
          keyOrButton: MOUSE_BUTTON_MASK[ev.button] ?? 0,
          x: ev.x,
          y: ev.y,
        }).catch(fail);
        return res;
      }
      if (isBacklog && (ev.button === 0 || ev.button === 2)) res.snapToBottom = true;
      if (onButton) return res;
      if (p && (p.input_type === "EnterKey" || p.input_type === "AnyKey")) {
        if (isBacklog) return res;
        if (ev.button === 0 || ev.button === 2) {
          res.action = "enter";
          if (ev.button === 2) s.mesSkip = true;
          ctrl.submitText("", { mesSkip: ev.button === 2, byMouse: true }).catch(fail);
        }
        return res;
      }
      if (p && s.cbgHit >= 0 && ev.button === 0 && WAIT_TEXT_TYPES.has(p.input_type)) {
        res.action = "cbg";
        ctrl.submitText(String(s.cbgHit), { byMouse: true }).catch(fail);
      }
      return res;
    },
    /** Mouse wheel while `INPUTMOUSEKEY` is pending. */
    onConsoleWheel(ev) {
      const p = s.pending;
      if (!s.snapshot?.use_mouse || s.busy || p?.input_type !== "PrimitiveMouseKey") return false;
      const delta = ev.deltaY < 0 ? 120 : -120;
      ctrl.submitPrimitive({
        kind: PRIMITIVE_KIND_WHEEL,
        keyOrButton: delta,
        x: ev.x,
        y: ev.y,
      }).catch(fail);
      return true;
    },
    /** keydown while INPUTMOUSEKEY is pending (`kind=3`, `vk`, WinForms modifier bitmask). */
    onPrimitiveKey(ev) {
      if (s.pending?.input_type !== "PrimitiveMouseKey") return false;
      const vk = ev.keyCode ?? ev.vk ?? 0;
      ctrl.submitPrimitive({
        kind: PRIMITIVE_KIND_KEY,
        keyOrButton: vk,
        modifiers: keyModifiersMask(ev),
      }).catch(fail);
      return true;
    },

    // ---- host input: queue key transitions in order (M6), coalesce mouse/size patches
    updateHostInput(patch, { immediate = false } = {}) {
      if (patch && patch.vk !== undefined && patch.key_down !== undefined) {
        const keyPatch = { vk: patch.vk, key_down: patch.key_down };
        if (patch.mes_skip !== undefined) keyPatch.mes_skip = patch.mes_skip;
        keyQueue.push(keyPatch);
        const rest = { ...patch };
        delete rest.vk;
        delete rest.key_down;
        delete rest.mes_skip;
        if (Object.keys(rest).length === 0) return drainKeyQueue();
        drainKeyQueue();
        patch = rest;
      }
      hostPatch = { ...(hostPatch ?? {}), ...patch };
      const flush = async () => {
        hostTimer = null;
        const p = hostPatch; hostPatch = null;
        lastHostFlush = timers.now();
        if (!p) return null;
        try {
          const r = await invoke("update_host_input", p);
          if (r && typeof r.cbg_hit === "number" && r.cbg_hit !== s.cbgHit) { s.cbgHit = r.cbg_hit; emit("cbg_hit"); }
          return r;
        } catch { return null; }
      };
      if (immediate || timers.now() - lastHostFlush >= 50) return flush();
      if (hostTimer == null) hostTimer = timers.setTimeout(flush, 50 - (timers.now() - lastHostFlush));
      return null;
    },

    clearDiagnostics() { s.diagnostics = []; emit("diagnostics"); },

    // ---- launcher
    async loadRecent() {
      try { s.recent = (await invoke("get_recent_games", {})) ?? []; } catch { s.recent = []; }
      emit("recent");
      return s.recent;
    },
    async removeRecent(path) {
      s.recent = (await invoke("remove_recent_game", { path })) ?? [];
      emit("recent");
      return s.recent;
    },
    /** Dropped path → game folder, or null when it is not a game. */
    async resolveDroppedDir(path) { return invoke("resolve_game_dir", { path }); },

    plainLog() { return extractPlainLog(s.console.lines); },
    dispose() { clearContinue(); clearInputTimers(); setAnime(0); if (hostTimer != null) timers.clearTimeout(hostTimer); },
  };

  function scheduleContinue(ms) {
    clearContinue();
    continueTimer = timers.setTimeout(() => {
      continueTimer = null;
      if (s.quit) return;
      ctrl.continueRun().catch(fail);
    }, ms);
  }

  return ctrl;
}

// ====================================================================== DOM wiring

/** `listen` from the global Tauri API (`app.withGlobalTauri`), or null outside Tauri. */
export function detectListen(g = globalThis) {
  const f = g.__TAURI__?.event?.listen;
  return typeof f === "function" ? f.bind(g.__TAURI__.event) : null;
}

function canSendAutoSubtitle(config) {
  if (config?.remote_policy === "allow_remote") return true;
  const translateUrl = config?.profiles?.translate?.base_url;
  return isLoopbackUrl(translateUrl ?? config?.base_url);
}

export function canAutoSubtitle(state, config) {
  return !!(state.snapshot?.loaded && state.pending && !state.busy && !state.quit
    && !isUnsafeForAiAuto(state.pending, state.aiInputSensitive) && config?.enabled
    && canSendAutoSubtitle(config));
}

const ZOOM_STORAGE_KEY = "emuera.zoom";

function choiceFilterBlock(state) {
  if (!state.snapshot?.loaded) return "ゲームを開くと選択肢を絞り込めます。";
  if (state.busy) return "ゲームの処理が終わるまでお待ちください。";
  if (isUnsafeForAiAuto(state.pending, state.aiInputSensitive)) return "時間制限付き入力・待機中、またはマウス／キー入力待ちでは絞り込めません。";
  return "";
}

function scenePromptStatus(data) {
  const style = { tags: "Danbooru タグ", mixed: "タグ＋短文", natural: "自然文" }[data.prompt_style];
  const base = data.summary_ja ? `場面: ${data.summary_ja}` : "プロンプトを作成しました";
  return style ? `${base}（形式: ${style}）` : base;
}

function appendAiText(doc, parent, tag, text) {
  const node = doc.createElement(tag);
  node.textContent = text;
  parent.appendChild(node);
  return node;
}

function renderChoiceMatches(doc, output, data, input, focusInput) {
  appendAiText(doc, output, "p", data.summary);
  const list = appendAiText(doc, output, "ul", "");
  for (const match of data.matches ?? []) {
    const row = appendAiText(doc, list, "li", "");
    appendAiText(doc, row, "strong", `${match.label} (${match.value})`);
    appendAiText(doc, row, "p", match.reason);
    const button = appendAiText(doc, row, "button", "入力欄にセット");
    button.type = "button";
    button.addEventListener("click", () => {
      input.value = String(match.value);
      focusInput();
    });
  }
}

function renderSemanticHits(doc, output, data, result, selectHit) {
  if (result.fallback_used === "keyword_ngram" || data.mode === "keyword_ngram") {
    appendAiText(doc, output, "p", "キーワード検索（代替処理）");
  }
  if (!data.hits?.length) appendAiText(doc, output, "p", "0 件");
  for (const hit of data.hits ?? []) {
    const button = appendAiText(doc, output, "button", hit.preview);
    button.type = "button";
    button.addEventListener("click", () => selectHit(hit.line_index));
  }
}

/** Label and tooltip of the status-bar LLM chip for an `llm_status` result (null = hidden). */
export function llmStatusView(st) {
  if (!st || st.state === "disabled") return null;
  const where = `${st.endpoint ?? ""}${st.model ? ` / ${st.model}` : ""}`;
  switch (st.state) {
    case "online": return { label: "LLM 接続中", detail: `接続中: ${where}（${st.elapsed_ms ?? 0}ms）` };
    case "model_missing": return { label: "LLM モデル未検出", detail: `サーバーには接続できますが、モデル「${st.model}」が一覧にありません（LM Studio 等でロードしてください）: ${st.endpoint ?? ""}` };
    case "no_model": return { label: "LLM モデル未指定", detail: "LLM 接続設定でモデル名を指定してください" };
    case "remote": return { label: "LLM 外部", detail: `外部の接続先のため自動確認はしていません（送信ポリシー「常に許可」のときだけ確認します）: ${where}` };
    default: return { label: "LLM オフライン", detail: `接続できません: ${st.endpoint ?? ""}${st.error ? `\n${st.error}` : ""}` };
  }
}

export function bootDom({ window: win = globalThis.window, invoke = detectInvoke(win), listen = detectListen(win), confirmFn } = {}) {
  const doc = win.document;
  const $ = (id) => doc.getElementById(id);
  const confirmUi = confirmFn ?? ((m) => (win.confirm ? win.confirm(t(m)) : true));
  const root = doc.documentElement;
  // Interface language: the saved choice, or on the first start a question (English / 日本語).
  // Without storage (Node tests) there is nowhere to keep an answer: stay in Japanese.
  const hasStorage = (() => { try { return !!win.localStorage; } catch { return false; } })();
  const firstLanguage = hasStorage ? savedLanguage(win) : "ja";
  const localizer = createDomLocalizer(doc, firstLanguage ?? "ja");
  const syncMenuLanguage = (lang) => invoke?.("set_menu_language", { lang }).catch?.(() => {});
  const setLanguage = (lang) => {
    saveLanguage(win, lang);
    localizer.setLanguage(lang);
    syncMenuLanguage(lang);
  };
  if (firstLanguage) syncMenuLanguage(firstLanguage);
  else askLanguage(doc).then(setLanguage);
  if (!invoke) {
    $("launcher")?.classList.remove("hidden");
    $("empty-msg") && ($("empty-msg").textContent = "Tauri バックエンドに接続できません (invoke が見つかりません)。");
    return null;
  }

  const viewportBox = $("viewport");
  const stageFrame = $("stage-frame") ?? viewportBox;
  const stage = $("stage");
  const viewport = $("console-viewport");
  const lines = $("lines");
  const input = $("input");
  const status = $("status");
  const countdownEl = $("countdown");
  const tooltipEl = $("tooltip");
  const chipEl = $("wait-chip");
  const chipLabel = doc.createElement("span");
  const asyncCancelButton = doc.createElement("button");
  asyncCancelButton.type = "button";
  chipEl.replaceChildren(chipLabel);
  const asyncStream = doc.createElement("div");
  asyncStream.className = "line";
  asyncStream.style.whiteSpace = "pre-wrap";
  asyncStream.hidden = true;
  viewport.append(asyncStream);
  const launcher = $("launcher");
  let appVersion = "";
  const updaterProgressListeners = new Set();
  const danbooruProgressListeners = new Set();
  const diagPanel = $("diag-panel");
  const diagBadge = $("diag-badge");
  const llmChip = $("llm-chip");
  // LLM の接続状態 (ステータスバー)。有効時だけ表示し、1 分ごとと設定保存時・ゲーム読み込み時に確認する。
  let llmStatusDir;
  let llmStatusBusy = false;
  async function refreshLlmStatus(warmup = false) {
    if (llmStatusBusy || !llmChip) return;
    llmStatusBusy = true;
    let st;
    try { st = await invoke("llm_status", { warmup }); }
    catch (e) { st = { state: "offline", error: String(e?.message ?? e) }; }
    finally { llmStatusBusy = false; }
    const view = llmStatusView(st);
    llmChip.classList.toggle("hidden", !view);
    if (!view) return;
    llmChip.dataset.state = st.state;
    llmChip.textContent = view.label;
    llmChip.title = view.detail;
  }
  if (win?.setInterval) win.setInterval(() => { if (!llmChip?.classList.contains("hidden")) refreshLlmStatus(); }, 60000);
  const searchBar = $("searchbar");
  const searchInput = $("search-input");
  const jumpBtn = $("jump-latest");
  const zoomEl = $("zoom-indicator");
  // VVII 版 Emuera.NET の absolute-lefttop / absolute-leftbottom の div は表示領域を原点に固定配置し、
  // その行が画面内にある間だけ見せる (Emuera.NET は表示中の行の要素だけを描く)。
  const clientDivRows = new WeakMap();
  const syncClientRect = () => {
    const r = viewport.getBoundingClientRect?.();
    if (!r) return;
    root.style.setProperty("--em-client-left", `${r.left}px`);
    root.style.setProperty("--em-client-top", `${r.top}px`);
    root.style.setProperty("--em-client-bottom", `${r.bottom}px`);
  };
  const clientDivObserver = win?.IntersectionObserver
    ? new win.IntersectionObserver((entries) => {
        for (const entry of entries) {
          // HTML_PRINT_ISLAND の行は表示領域の外 (常に表示)。
          const visible = entry.isIntersecting || !viewport.contains(entry.target);
          for (const el of clientDivRows.get(entry.target) ?? []) el.style.visibility = visible ? "" : "hidden";
        }
      }, { root: viewport })
    : null;
  if (win?.ResizeObserver) new win.ResizeObserver(syncClientRect).observe(viewport);
  win?.addEventListener?.("resize", syncClientRect);
  const trackClientDiv = (row, el) => {
    syncClientRect();
    if (!clientDivObserver) return;
    const list = clientDivRows.get(row);
    if (list) list.push(el);
    else {
      clientDivRows.set(row, [el]);
      clientDivObserver.observe(row);
    }
  };
  let composing = false;
  let lastLength = 0;
  let renderer = null;
  let lastVersion = -1;
  let tipTimer = null;
  let tipHide = null;
  let tipSource = null; // "button" | "cbg" | null
  let lastMouseClient = { x: 0, y: 0 };
  let statusTimer = null;
  let launcherOverlay = false; // launcher opened from the menu while a game is loaded
  let recentFetched = false;
  let loading = false;
  let menuKey = "";
  let zoom = 1;
  let zoomTimer = null;
  let searchHits = [];
  let searchIdx = -1;
  let semanticSearch = false;

  const macros = createMacroController(invoke);
  const sound = createSoundPlayer({
    getAssetBaseUrl: () => ctrl.state.assetBaseUrl,
    onLog: (msg) => console.warn(`[sound] ${msg}`),
  });
  const toast = (msg, ms = 6000) => {
    status.textContent = msg;
    win.clearTimeout(statusTimer);
    if (ms > 0) statusTimer = win.setTimeout(() => { status.textContent = ""; }, ms);
  };

  const ctrl = createSessionController({
    invoke,
    confirmRemote: ({ endpoint, preview }, signal) => showRemoteConfirmDialog({ doc, endpoint, preview, signal }),
    onChange: (c, what) => {
      render(what);
      if (what === "state") syncAiState();
    },
    onBeforeInput: () => {
      cancelAi("subtitle");
      for (const [channel, request] of aiRequests) {
        if (request.confirming) cancelAi(channel);
      }
      selectionChip.classList.add("hidden");
    },
    onNotify: (n) => {
      if (n.kind === "error") toast(`エラー: ${n.message}`, 10000);
      else if (n.kind === "quit") { sound.stopAll(); toast("ゲームが終了しました", 0); }
      else if (n.kind === "sound") sound.handle(n.cmd);
      else if (n.kind === "diagnostics") { renderDiagnostics(); diagBadge.classList.add("pulse"); win.setTimeout(() => diagBadge.classList.remove("pulse"), 1200); }
    },
  });

  asyncCancelButton.addEventListener("click", () => ctrl.cancelAsync());

  // ---------- AI assist
  const drawer = $("ai-drawer");
  const selectionChip = $("ai-selection-chip");
  const tabButtons = [...drawer.querySelectorAll("[data-ai-tab]")];
  const aiRequests = new Map();
  const diagnosticControls = new WeakMap();
  let selectedText = "";
  let chipText = "";
  let activeTab = "term";
  let aiConfig = null;
  let subtitleToggleVersion = 0;
  let liveSubtitle = false;
  let lastTranslatedLine = 0;
  let lastSubtitleAttempt = null;
  let aiSnapshot = null;
  let bookmarkRead = 0;
  let comfyImages = [];
  let selectedComfyId = null;
  let comfyRead = 0;

  function aiStatus(message) {
    $("ai-status").textContent = message;
    $("ai-cancel").disabled = aiRequests.size === 0;
  }

  function invokeAi(command, args, { signal, id = nextRequestId(command), automatic, request } = {}) {
    const cancel = () => invoke("cancel_llm_request", { request_id: id }).catch(() => {});
    signal?.addEventListener("abort", cancel, { once: true });
    return callWithRemoteConfirm(
      (payload) => invoke(command, payload),
      (allow_remote, confirm_token) => ({ ...args, request_id: id, allow_remote, ...(confirm_token && { confirm_token }) }),
      {
        signal,
        confirmRemote: automatic ? undefined : async ({ endpoint, preview }) => {
          if (request) request.confirming = true;
          try { return await showRemoteConfirmDialog({ doc, endpoint, preview, signal }); }
          finally { if (request) request.confirming = false; }
        },
      },
    ).finally(() => signal?.removeEventListener("abort", cancel));
  }

  function cancelAi(channel) {
    const request = aiRequests.get(channel);
    if (!request) return;
    aiRequests.delete(channel);
    request.abort.abort();
    if (request.output) request.output.textContent = "中断しました";
    aiStatus(aiRequests.size ? "実行中" : "中断しました");
  }

  async function runAi(channel, command, feature, args, { output, automatic, onData } = {}) {
    cancelAi(channel);
    const request = { id: nextRequestId(feature ?? command), feature, output, abort: new AbortController() };
    aiRequests.set(channel, request);
    if (output) output.textContent = "";
    aiStatus("実行中");
    let statusMessage = "完了";
    try {
      const result = await invokeAi(command, args, { signal: request.abort.signal, id: request.id, automatic, request });
      if (request.abort.signal.aborted) return;
      if (!result || result.cancelled || (request.epoch != null && result.epoch !== request.epoch)) {
        statusMessage = "中断しました";
        if (output) output.textContent = statusMessage;
        return;
      }
      if (result.blocked_remote) throw new Error("ローカル限定設定により外部送信をブロックしました");
      if (result.needs_confirmation) throw new Error("字幕の外部送信には設定画面での許可が必要です");
      if (!result.ok) throw new Error(result.error ?? "AI リクエストに失敗しました");
      onData?.(result.data, result);
      if (result.fallback_used) statusMessage = "完了（代替処理）";
    } catch (e) {
      if (request.abort.signal.aborted) return;
      statusMessage = "エラー";
      const message = String(e?.message ?? e);
      if (output) output.textContent = message;
      toast(message);
    } finally {
      if (aiRequests.get(channel) === request) {
        aiRequests.delete(channel);
        aiStatus(aiRequests.size ? "実行中" : statusMessage);
      }
    }
  }

  function onAiStream({ request_id, feature, delta_content, epoch, done }) {
    const request = [...aiRequests.values()].find((item) => item.id === request_id);
    const streamFeature = feature === "translate_text" ? "translate" : feature;
    if (!request?.output || streamFeature !== request.feature || request.done) return;
    if (request.epoch != null && request.epoch !== epoch) return;
    request.epoch = epoch;
    if (delta_content) request.output.textContent += delta_content;
    request.done = done;
  }

  function onComfyProgress(payload) {
    if (!payload) return;
    const request = aiRequests.get("image");
    if (!request || request.id !== payload.request_id || request.abort.signal.aborted) return;
    if (payload.message) $("ai-image-status").textContent = payload.message;
  }

  function renderComfyGallery() {
    const selected = comfyImages.find((item) => item.id === selectedComfyId) ?? comfyImages[0] ?? null;
    selectedComfyId = selected?.id ?? null;
    $("ai-image-save").disabled = !selected;
    $("ai-image-clear").disabled = comfyImages.length === 0;
    const preview = $("ai-image-preview");
    preview.classList.toggle("hidden", !selected);
    if (selected) {
      const imgEl = $("ai-image-img");
      imgEl.src = `${ctrl.state.assetBaseUrl}${selected.asset_path}`;
      imgEl.alt = selected.summary_ja || selected.prompt || "ComfyUI 生成画像";
      const lines = [];
      if (selected.summary_ja) lines.push(selected.summary_ja);
      lines.push(`${selected.width}×${selected.height} / seed=${selected.seed} / ${selected.elapsed_ms} ms`);
      if (selected.saved_path) lines.push(`保存先: ${selected.saved_path}`);
      if (selected.prompt) lines.push(selected.prompt);
      $("ai-image-caption").textContent = lines.join("\n");
    } else {
      $("ai-image-img").src = "";
      $("ai-image-caption").textContent = "";
    }
    $("ai-image-gallery").replaceChildren(...comfyImages.map((item) => {
      const thumbImg = doc.createElement("img");
      thumbImg.src = `${ctrl.state.assetBaseUrl}${item.asset_path}`;
      thumbImg.alt = item.summary_ja || item.prompt || item.id;
      const btn = doc.createElement("button");
      btn.type = "button";
      btn.className = "ai-image-thumb";
      btn.setAttribute("aria-pressed", String(item.id === selectedComfyId));
      btn.title = item.summary_ja || item.prompt || item.id;
      btn.append(thumbImg);
      btn.addEventListener("click", () => {
        selectedComfyId = item.id;
        renderComfyGallery();
      });
      return btn;
    }));
  }

  function upsertComfyImage(img) {
    if (!img?.id) return;
    comfyImages = [img, ...comfyImages.filter((item) => item.id !== img.id)];
    selectedComfyId = img.id;
    renderComfyGallery();
  }

  async function refreshComfyImages() {
    const read = ++comfyRead;
    try {
      const list = await invoke("list_comfyui_images", {});
      if (read !== comfyRead || !Array.isArray(list)) return;
      comfyImages = list;
      if (!comfyImages.some((item) => item.id === selectedComfyId)) {
        selectedComfyId = comfyImages[0]?.id ?? null;
      }
      renderComfyGallery();
    } catch { /* Ignore image history lookup failures outside panel use. */ }
  }

  function openAiTab(tab = activeTab) {
    activeTab = tab;
    drawer.classList.remove("hidden");
    for (const button of tabButtons) {
      const key = button.dataset.aiTab;
      button.setAttribute("aria-pressed", String(tab === key));
      $("ai-" + key).hidden = tab !== key;
    }
    if (tab === "story") refreshBookmarks();
    if (tab === "image") refreshComfyImages();
  }

  function renderBookmarks(bookmarks) {
    const summary = bookmarks?.rolling_summary ?? "";
    $("ai-story-summary").textContent = summary || "あらすじはまだありません。";
    $("ai-story-slots").replaceChildren(...Object.entries(bookmarks?.slots ?? {}).map(([key, slot]) => {
      const item = doc.createElement("li");
      item.className = "ai-result";
      item.textContent = (slot.slot_key ?? key) + " " + (slot.summary ?? "");
      return item;
    }));
    const banner = $("ai-launcher-bookmark");
    banner.classList.toggle("hidden", !summary);
    banner.textContent = summary ? (bookmarks.game_title || "あらすじ") + "\n" + summary : "";
  }

  async function refreshBookmarks() {
    const read = ++bookmarkRead;
    try {
      const bookmarks = await invoke("get_story_bookmarks", {});
      if (read === bookmarkRead) renderBookmarks(bookmarks);
    } catch { /* Bookmark lookup must not block the launcher. */ }
  }

  function maybeTranslate() {
    if (!liveSubtitle || !canAutoSubtitle(ctrl.state, aiConfig) || aiRequests.has("subtitle")) return;
    const consoleState = ctrl.state.console;
    const plainText = ctrl.plainLog();
    const count = plainText ? plainText.split("\n").length : 0;
    if (count < lastTranslatedLine) lastTranslatedLine = 0;
    if (count <= lastTranslatedLine || lastSubtitleAttempt === consoleState.version) return;
    const version = consoleState.version;
    const output = $("ai-subtitle-result");
    lastSubtitleAttempt = version;
    runAi("subtitle", "translate_text", "translate", {
      since_line: lastTranslatedLine,
    }, {
      output, automatic: true,
      onData: (data) => {
        lastTranslatedLine = data.total_lines ?? count;
        // 新しい行がすべて訳済み (画面の再描画など) なら、前の字幕をそのまま残す。
        if (!data.unchanged) output.textContent = data.translated_text ?? "";
      },
    });
  }

  function syncChoiceFilter() {
    const reason = choiceFilterBlock(ctrl.state);
    $("ai-choice-filter").disabled = !!reason;
    $("ai-choice-status").textContent = reason;
  }

  $("ai-choice-filter").addEventListener("click", () => {
    syncChoiceFilter();
    if (choiceFilterBlock(ctrl.state)) return;
    const goal = $("ai-choice-goal").value.trim();
    if (!goal) return;
    const output = $("ai-choice-results");
    return runAi("choices", "filter_choices", undefined, { goal }, {
      output,
      onData: (data) => renderChoiceMatches(doc, output, data, input, focusInput),
    });
  });

  function syncAiState() {
    const state = ctrl.state;
    syncChoiceFilter();
    if (choiceFilterBlock(state)) {
      cancelAi("choices");
      $("ai-choice-results").replaceChildren();
    }
    if (aiSnapshot !== state.snapshot) {
      aiSnapshot = state.snapshot;
      for (const channel of aiRequests.keys()) cancelAi(channel);
      resetSemanticSearch();
      $("ai-choice-results").replaceChildren();
      lastTranslatedLine = 0;
      lastSubtitleAttempt = null;
      selectedText = "";
      chipText = "";
      $("ai-explain").disabled = $("ai-translate").disabled = true;
      $("ai-story-update").disabled = !state.snapshot?.loaded;
      $("ai-image-draft").disabled = !state.snapshot?.loaded;
      $("ai-term-source").textContent = "ゲーム画面で文字を選択してください。";
      $("ai-term-result").textContent = $("ai-subtitle-result").textContent = "";
      selectionChip.classList.add("hidden");
      renderBookmarks(null);
      refreshBookmarks();
    }
    if (!canAutoSubtitle(state, aiConfig)) {
      cancelAi("subtitle");
    }
    if (!state.pending || state.busy || isUnsafeForAiAuto(state.pending, state.aiInputSensitive)) {
      selectionChip.classList.add("hidden");
    }
    maybeTranslate();
  }

  async function toggleSubtitle() {
    liveSubtitle = !liveSubtitle;
    const version = ++subtitleToggleVersion;
    const button = $("ai-subtitle-toggle");
    button.textContent = "リアルタイム字幕 " + (liveSubtitle ? "ON" : "OFF");
    button.setAttribute("aria-pressed", String(liveSubtitle));
    if (!liveSubtitle) { cancelAi("subtitle"); return; }
    openAiTab("subtitle");
    lastSubtitleAttempt = null;
    aiConfig = null;
    const config = await invoke("get_llm_config", {});
    if (version !== subtitleToggleVersion) return;
    aiConfig = config;
    if (!aiConfig.enabled) toast("LLM 接続設定で AI を有効にしてください");
    else if (!canSendAutoSubtitle(aiConfig)) toast("字幕の外部送信には設定画面での許可が必要です");
    maybeTranslate();
  }

  function updateSelectionChip() {
    selectionChip.classList.add("hidden");
    if (ctrl.state.busy || isUnsafeForAiAuto(ctrl.state.pending, ctrl.state.aiInputSensitive)) return;
    const selection = win.getSelection();
    if (!selection?.rangeCount || selection.isCollapsed) return;
    const range = selection.getRangeAt(0);
    if (!viewport.contains(range.commonAncestorContainer)) return;
    const text = selection.toString().trim();
    if (!text || text.length > 400) return;
    chipText = text;
    const rect = range.getBoundingClientRect();
    selectionChip.classList.remove("hidden");
    selectionChip.style.left = Math.max(4, Math.min(rect.left, win.innerWidth - selectionChip.offsetWidth - 4)) + "px";
    selectionChip.style.top = Math.max(4, rect.top - selectionChip.offsetHeight - 5) + "px";
  }

  function explainSelection(translate = false) {
    if (!selectedText) return;
    const output = $("ai-term-result");
    if (translate) {
      runAi("term", "translate_text", "translate", { text_override: selectedText }, {
        output, onData: (data) => { output.textContent = data.translated_text ?? ""; },
      });
    } else {
      runAi("term", "explain_term", "explain_term", { selected_text: selectedText }, {
        output, onData: (data) => { output.textContent = data.text ?? ""; },
      });
    }
  }

  viewportBox.addEventListener("mouseup", updateSelectionChip);
  viewportBox.addEventListener("keyup", (e) => { if (e.key !== "Escape") updateSelectionChip(); });
  const keepInputFocus = (e) => {
    if (e.target.closest("button, summary") && doc.activeElement === input) e.preventDefault();
  };
  drawer.addEventListener("mousedown", keepInputFocus);
  selectionChip.addEventListener("mousedown", (e) => e.preventDefault());
  selectionChip.addEventListener("click", () => {
    selectionChip.classList.add("hidden");
    if (!chipText || isUnsafeForAiAuto(ctrl.state.pending, ctrl.state.aiInputSensitive)) return;
    selectedText = chipText;
    $("ai-term-source").textContent = selectedText;
    $("ai-explain").disabled = $("ai-translate").disabled = false;
    openAiTab("term");
    explainSelection();
  });
  for (const button of tabButtons) button.addEventListener("click", () => openAiTab(button.dataset.aiTab));
  $("ai-close").addEventListener("click", () => drawer.classList.add("hidden"));
  $("ai-cancel").addEventListener("click", () => { for (const channel of aiRequests.keys()) cancelAi(channel); });
  $("ai-explain").addEventListener("click", () => explainSelection());
  $("ai-translate").addEventListener("click", () => explainSelection(true));
  $("ai-subtitle-toggle").addEventListener("click", () => guarded(toggleSubtitle));
  $("ai-story-update").addEventListener("click", () => runAi("story", "update_story_bookmark", null, {}, {
    onData: (data) => { ++bookmarkRead; renderBookmarks(data); },
  }));
  // The Japanese summary of the last drafted prompt, attached to the image while the prompt is unchanged.
  let draftedPrompt = null;
  $("ai-image-draft").addEventListener("click", () => {
    const hint = $("ai-image-hint").value.trim() || null;
    return runAi("image", "generate_scene_prompt", "generate_scene_prompt", { instruction: hint }, {
      output: $("ai-image-status"),
      onData: (data) => {
        draftedPrompt = { prompt: data.prompt ?? "", summary_ja: data.summary_ja ?? null };
        $("ai-image-prompt").value = data.prompt ?? "";
        if (data.negative) $("ai-image-negative").value = data.negative;
        $("ai-image-status").textContent = scenePromptStatus(data);
      },
    });
  });
  $("ai-image-generate").addEventListener("click", () => {
    const prompt = $("ai-image-prompt").value.trim();
    if (!prompt) {
      $("ai-image-status").textContent = "プロンプトを入力するか「プロンプト作成」を押してください";
      return;
    }
    const negative = $("ai-image-negative").value.trim() || null;
    return runAi("image", "generate_comfyui_image", "generate_comfyui_image", {
      prompt,
      negative,
      auto_prompt: false,
    }, {
      output: $("ai-image-status"),
      onData: (img) => {
        const summary = draftedPrompt?.prompt === prompt ? draftedPrompt.summary_ja : null;
        const item = (!img.summary_ja && summary) ? { ...img, summary_ja: summary } : img;
        upsertComfyImage(item);
        $("ai-image-status").textContent = `生成完了 (${item.width}×${item.height}, ${item.elapsed_ms} ms)`;
      },
    });
  });
  $("ai-image-save").addEventListener("click", () => {
    if (!selectedComfyId) return;
    return guarded(async () => {
      const savedPath = await invoke("save_comfyui_image", { image_id: selectedComfyId });
      if (savedPath) toast(`画像を保存しました: ${savedPath}`, 4000);
    });
  });
  $("ai-image-clear").addEventListener("click", () => guarded(async () => {
    await invoke("clear_comfyui_images", {});
    comfyImages = [];
    selectedComfyId = null;
    renderComfyGallery();
    $("ai-image-status").textContent = "履歴をクリアしました";
  }));

  // キャラ外見タグ: 場面にいるキャラごとに固定の外見タグを保存し、プロンプト作成時に必ず含める。
  const ROLE_LABELS = { target: "相手", companion: "同室", assistant: "助手" };
  const STYLE_HINT = { tags: "Danbooru タグ", mixed: "タグ＋短文", natural: "自然文" };
  function renderSceneCharacters(result) {
    const list = $("ai-image-chars-list");
    const chars = result?.characters ?? [];
    $("ai-image-chars-info").textContent = result
      ? `プロンプト形式: ${result.prompt_style_label ?? STYLE_HINT[result.prompt_style] ?? ""}`
      : "";
    if (!chars.length) {
      list.replaceChildren(appendAiText(doc, doc.createElement("div"), "p", "場面にいるキャラが見つかりません（相手が設定されている場面で読み込んでください）。"));
      return;
    }
    list.replaceChildren(...chars.map((chara) => {
      const row = doc.createElement("div");
      row.className = "ai-image-char";
      const role = ROLE_LABELS[chara.role] ?? chara.role;
      const label = chara.callname && chara.callname !== chara.name ? `${chara.name}（${chara.callname}）` : chara.name;
      appendAiText(doc, row, "span", `${label} — ${role}`).className = "ai-image-char-name";
      const tags = doc.createElement("textarea");
      tags.className = "ai-image-textarea";
      tags.rows = 2;
      tags.value = chara.user_tags ?? "";
      const fallbackPlaceholder = () => chara.danbooru_tags
        ? `Danbooru 辞書のタグを使用中: ${chara.danbooru_tags}`
        : chara.game_tags
          ? `ゲーム定義のタグを使用中: ${chara.game_tags}`
          : "例: blonde hair, short hair, fox ears, nine tails, yellow eyes, white dress";
      tags.placeholder = fallbackPlaceholder();
      tags.setAttribute("aria-label", `${chara.name} の外見タグ`);
      row.appendChild(tags);
      const actions = doc.createElement("div");
      actions.className = "ai-image-char-actions";
      const draft = doc.createElement("button");
      draft.type = "button";
      draft.textContent = "LLM で下書き";
      const search = doc.createElement("button");
      search.type = "button";
      search.textContent = "Danbooru で検索";
      search.title = "名前を danbooru.donmai.us に送ってキャラクタータグを探します（押したときだけ通信します）";
      const save = doc.createElement("button");
      save.type = "button";
      save.textContent = "保存";
      const status = doc.createElement("span");
      status.className = "ai-image-char-status";
      status.setAttribute("role", "status");
      actions.append(draft, search, save, status);
      row.appendChild(actions);
      const mapping = doc.createElement("div");
      mapping.className = "ai-image-danbooru-mapping";
      const refreshPlaceholder = () => { tags.placeholder = fallbackPlaceholder(); };
      renderDanbooruMapping(mapping, chara, status, refreshPlaceholder);
      row.appendChild(mapping);
      const panel = doc.createElement("div");
      panel.className = "ai-image-danbooru";
      panel.hidden = true;
      row.appendChild(panel);
      search.addEventListener("click", () => {
        panel.hidden = !panel.hidden;
        if (!panel.hidden && !panel.children.length) {
          buildDanbooruPanel(panel, chara, status, (pick) => {
            chara.danbooru_tag = pick.tag;
            chara.danbooru_tags = pick.tags;
            if (pick.tags) tags.value = pick.tags;
            refreshPlaceholder();
            renderDanbooruMapping(mapping, chara, status, refreshPlaceholder);
          });
        }
      });
      draft.addEventListener("click", () => runAi("image-chars", "draft_character_appearance", "draft_character_appearance",
        { name: chara.name }, {
          output: status,
          onData: (data) => {
            tags.value = data.tags ?? "";
            status.textContent = data.note_ja ? `下書き: ${data.note_ja}（確認して保存してください）` : "下書きしました（確認して保存してください）";
          },
        }));
      save.addEventListener("click", () => guarded(async () => {
        const saved = await invoke("save_character_appearance", { name: chara.name, tags: tags.value });
        tags.value = saved ?? "";
        status.textContent = saved ? "保存しました" : "削除しました（ゲーム定義のタグがあればそれを使います）";
      }));
      return row;
    }));
  }
  // Danbooru: 名前 → キャラクタータグを選ぶと、外見タグがローカル辞書に入り以後は通信せずに使われる。
  function renderDanbooruMapping(line, chara, status, onChange) {
    line.replaceChildren();
    if (chara.danbooru_tag === undefined || chara.danbooru_tag === null) return;
    appendAiText(doc, line, "span", chara.danbooru_tag ? `Danbooru: ${chara.danbooru_tag}` : "Danbooru: 該当なし");
    const forget = doc.createElement("button");
    forget.type = "button";
    forget.textContent = "解除";
    forget.addEventListener("click", () => guarded(async () => {
      await invoke("danbooru_forget", { name: chara.name });
      chara.danbooru_tag = null;
      chara.danbooru_tags = "";
      renderDanbooruMapping(line, chara, status, onChange);
      status.textContent = "Danbooru の対応付けを解除しました";
      onChange();
    }));
    line.appendChild(forget);
  }
  function buildDanbooruPanel(panel, chara, status, onPick) {
    const query = doc.createElement("input");
    query.type = "text";
    query.value = chara.name;
    query.setAttribute("aria-label", `${chara.name} の Danbooru 検索語`);
    const go = doc.createElement("button");
    go.type = "button";
    go.textContent = "検索";
    const translate = doc.createElement("button");
    translate.type = "button";
    translate.textContent = "LLM で英訳して検索";
    translate.title = "LLM でローマ字・英語名・Danbooru タグ候補に直してから検索します";
    const none = doc.createElement("button");
    none.type = "button";
    none.textContent = "該当なしにする";
    none.title = "一括取得でこの名前を飛ばします";
    const results = doc.createElement("div");
    results.className = "ai-image-danbooru-results";
    const note = doc.createElement("div");
    note.className = "ai-image-danbooru-note";
    query.className = "ai-image-danbooru-query";
    const bar = doc.createElement("div");
    bar.className = "ai-image-danbooru-bar";
    bar.append(go, translate, none);
    panel.append(query, bar, note, results);
    const pick = (tag) => guarded(async () => {
      status.textContent = tag ? "外見タグを取得中…" : "";
      const picked = await invoke("danbooru_pick", { name: chara.name, tag });
      onPick(picked);
      status.textContent = tag
        ? `Danbooru: ${picked.tag} を登録しました${picked.cached ? "（辞書から）" : ""}。保存しなくても次のプロンプトから使われます`
        : "該当なしとして記録しました";
      panel.hidden = true;
    });
    // Searches each query in turn and lists the character tags found, without duplicates.
    const searchAll = async (queries) => {
      results.replaceChildren(appendAiText(doc, doc.createElement("div"), "span", "検索中…"));
      const found = [];
      for (const q of queries) {
        for (const c of (await invoke("danbooru_search", { query: q })) ?? []) {
          if (!found.some((f) => f.tag === c.tag)) found.push(c);
        }
      }
      return found;
    };
    const run = (queries = [query.value]) => guarded(async () => {
      const found = await searchAll(queries);
      if (!found?.length) {
        results.replaceChildren(appendAiText(doc, doc.createElement("div"), "span",
          "キャラクタータグが見つかりません。読み方やローマ字（例: yakumo ran）でも試せます。"));
        return;
      }
      results.replaceChildren(...found.slice(0, 12).map((c) => {
        const button = doc.createElement("button");
        button.type = "button";
        button.className = "ai-image-danbooru-candidate";
        const matched = c.matched_name ? ` ← ${c.matched_name}` : "";
        button.textContent = `${c.label}（投稿 ${c.post_count} 件）${matched}`;
        button.addEventListener("click", () => pick(c.tag));
        return button;
      }));
    });
    go.addEventListener("click", () => run());
    query.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); run(); } });
    translate.addEventListener("click", () => runAi(`danbooru-${chara.name}`, "danbooru_translate_names", "danbooru_translate_names",
      { names: [chara.name], retranslate: true }, {
        output: note,
        onData: (data) => {
          const item = data?.translated?.[0];
          const queries = item?.queries ?? [];
          const t = item?.translation ?? {};
          const work = t.copyright || t.work;
          note.textContent = queries.length
            ? `英訳: ${queries.join(" / ")}${work ? `（作品: ${work}）` : ""}`
            : "英訳できませんでした（原作のないキャラかもしれません）";
          if (queries.length) {
            query.value = queries[0];
            run(queries);
          }
        },
      }));
    none.addEventListener("click", () => pick(""));
  }
  async function loadSceneCharacters() {
    $("ai-image-chars-info").textContent = "読み込み中…";
    try {
      renderSceneCharacters(await invoke("get_scene_characters", {}));
    } catch (e) {
      $("ai-image-chars-info").textContent = String(e?.message ?? e);
    }
  }
  $("ai-image-chars-reload").addEventListener("click", () => loadSceneCharacters());
  $("ai-image-chars").addEventListener("toggle", () => {
    if ($("ai-image-chars").open && ctrl.state.snapshot?.loaded) loadSceneCharacters();
  });

  function diagnosticAiControls(d) {
    if (diagnosticControls.has(d)) return diagnosticControls.get(d);
    const make = (tag, text) => {
      const element = doc.createElement(tag);
      element.textContent = text;
      if (tag === "button") element.type = "button";
      return element;
    };
    const controls = make("div", "");
    const explain = make("button", "AI 解説");
    const cancel = make("button", "中断");
    const copy = make("button", "パッチをコピー");
    const card = make("details", "");
    const result = make("div", "");
    const feedback = make("p", "");
    feedback.setAttribute("role", "status");
    cancel.disabled = copy.disabled = card.hidden = true;
    card.className = "ai-diag-result";
    card.append(make("summary", "AI 解析 (推定)"), result, feedback, copy);
    controls.append(explain, cancel, card);
    controls.addEventListener("mousedown", keepInputFocus);
    let patch = "";
    explain.addEventListener("click", async () => {
      explain.disabled = copy.disabled = true;
      cancel.disabled = card.hidden = false;
      card.open = true;
      result.replaceChildren();
      await runAi(d, "explain_diagnostic", "explain_diagnostic", {
        level: d.level, message: d.message, position: d.position ?? null,
      }, {
        output: feedback,
        onData: (data) => {
          feedback.textContent = "";
          patch = data.patch_snippet ?? "";
          const snippet = make("pre", patch);
          snippet.className = "ai-result";
          result.append(
            make("p", "概要 " + (data.summary ?? "")),
            make("p", "原因 " + (data.root_cause ?? "")),
            snippet,
            make("p", "注意点 " + (Array.isArray(data.cautions) ? data.cautions.join(" / ") : (data.cautions ?? ""))),
          );
          copy.disabled = !patch;
        },
      });
      explain.disabled = false;
      cancel.disabled = true;
    });
    cancel.addEventListener("click", () => cancelAi(d));
    copy.addEventListener("click", () => guarded(async () => {
      await win.navigator.clipboard.writeText(patch);
      toast("パッチをコピーしました", 3000);
    }));
    diagnosticControls.set(d, controls);
    return controls;
  }

  // ---------- coordinates & scrolling (game pixels = CSS px inside the zoomed stage)
  const isBacklog = () => viewport.scrollTop + viewport.clientHeight < viewport.scrollHeight - 2;
  const updateBacklogUi = () => {
    const back = isBacklog();
    viewport.classList.toggle("is-backlog", back);
    jumpBtn.classList.toggle("hidden", !back || !ctrl.state.snapshot?.loaded);
    if (!back) jumpBtn.classList.remove("has-new");
  };
  const snapBottom = () => { viewport.scrollTop = viewport.scrollHeight; updateBacklogUi(); };
  const stageRect = () => stageFrame.getBoundingClientRect();
  const viewportCoords = (e) => {
    const rect = stageRect();
    return {
      x: Math.round((e.clientX - rect.left) / zoom),
      y: Math.round((e.clientY - rect.top) / zoom),
      width: Math.round(rect.width / zoom),
      height: Math.round(rect.height / zoom),
    };
  };
  const sendClientSize = () => {
    if (!ctrl.state.snapshot?.loaded) return;
    const rect = stageRect();
    ctrl.updateHostInput({ client_width: Math.round(rect.width / zoom), client_height: Math.round(rect.height / zoom) });
  };

  function applyTheme(snap) {
    if (!snap) return;
    const set = (k, v) => root.style.setProperty(k, v);
    set("--fore", rgbCss(snap.fore_color, "#c0c0c0"));
    set("--back", rgbCss(ctrl.state.console.bgColor ?? snap.bg_color, "#000"));
    set("--focus", rgbCss(snap.focus_color, "#ff0"));
    set("--log", rgbCss(snap.log_color, rgbCss(snap.fore_color, "#c0c0c0")));
    set("--window-x", `${snap.window_x ?? 760}px`);
    if (snap.font_name) {
      const safeFont = String(snap.font_name).replace(/["\\]/g, "");
      if (safeFont) set("--font-family", `"${safeFont}", "MS Gothic", "Meiryo", monospace`);
    }
    set("--font-size", `${snap.font_size ?? 18}px`);
    set("--line-height", `${snap.line_height ?? 19}px`);
  }

  function showTooltip(text, clientX, clientY, on, source = "button") {
    win.clearTimeout(tipTimer); win.clearTimeout(tipHide);
    if (!on || !text) {
      if (tipSource === source || !on) {
        tipSource = null;
        tooltipEl.classList.add("hidden");
      }
      return;
    }
    tipSource = source;
    const tip = ctrl.state.console.tooltip;
    const duration = tip.duration_ms > 0 ? tip.duration_ms : 5000;
    tipTimer = win.setTimeout(() => {
      tooltipEl.textContent = text;
      tooltipEl.style.left = `${clientX + 12}px`;
      tooltipEl.style.top = `${clientY + 18}px`;
      tooltipEl.classList.remove("hidden");
      tipHide = win.setTimeout(() => { tipSource = null; tooltipEl.classList.add("hidden"); }, duration);
    }, tip.delay_ms ?? 500);
  }

  // ---------- render
  function render(what) {
    const st = ctrl.state;
    const snap = st.snapshot;
    if (what === "recent") { renderLauncher(); if (st.recent.length) refreshBookmarks(); return; }
    if (what === "diagnostics") { renderDiagnostics(); return; }
    if (!snap) return;
    // ゲームを開いた (切り替えた) とき: 接続状態を確認し、設定に応じてモデルを先読みさせる。
    const statusDir = snap.loaded ? (snap.game_dir ?? "") : null;
    if (statusDir !== llmStatusDir) { llmStatusDir = statusDir; refreshLlmStatus(statusDir != null); }
    if (what === "async_chunk") {
      const wasBottom = !isBacklog();
      renderAsyncStream();
      if (wasBottom) snapBottom();
      return;
    }
    const c = st.console;
    doc.body.dataset.loaded = snap.loaded ? "1" : "0";
    syncMenu(snap);
    showLauncher(!snap.loaded || launcherOverlay);
    doc.title = c.title || snap.title || "Emuera";
    applyTheme(snap);
    if (what === "countdown") { renderCountdown(); return; }
    const tip = c.tooltip;
    root.style.setProperty("--tip-fore", rgbCss(tip.fore_color));
    root.style.setProperty("--tip-back", rgbCss(tip.back_color));
    const ctx = {
      doc, assetBaseUrl: st.assetBaseUrl, assetVersion: st.assetVersion,
      tickMs: c.animeTimerMs > 0 ? ctrl.tickMs : 0,
      lineHeight: snap.line_height, focusColor: rgbCss(snap.focus_color, "#ff0"),
      fontSize: snap.font_size,
      cbgHit: st.cbgHit,
      // EM+EE MOUSEB: tell the runtime which button is under the mouse.
      onButtonHover: (b, on) => ctrl.updateHostInput({ hovered_button: on ? buttonInputText(b) : "" }),
      onButtonClick: (b, e) => {
        // mousedown: the viewport handler still runs (backlog snap, host input) and skips
        // its own background handling because the target is a button.
        if (e.button === 0) {
          ctrl.onButtonClick(b, { rightHeld: ((e.buttons ?? 0) & 2) !== 0 })?.catch(() => {});
          focusInput();
        }
      },
      onTooltip: (text, e, on) => showTooltip(text, e.clientX, e.clientY, on, "button"),
      trackClientDiv,
      viewportRect: () => viewport.getBoundingClientRect?.() ?? null,
    };
    if (!renderer) renderer = createLineRenderer(lines, ctx);
    if (what === "cbg_hit") {
      renderCbg(doc, $("cbg-bg"), $("cbg-fg"), c.cbg, { ...ctx, clientHeight: viewport.clientHeight });
      if (tipSource !== "button") {
        const cbgTip = cbgButtonTooltip(c.cbg, st.cbgHit);
        showTooltip(cbgTip, lastMouseClient.x, lastMouseClient.y, !!cbgTip, "cbg");
      }
      return;
    }
    if (what === "tick") {
      renderer.updateTicks(ctx);
      renderCbg(doc, $("cbg-bg"), $("cbg-fg"), c.cbg, { ...ctx, clientHeight: viewport.clientHeight });
      return;
    }
    const wasBottom = !isBacklog();
    if (c.version !== lastVersion || what === "state") {
      const grew = c.version !== lastVersion && lastVersion !== -1;
      renderer.render(c.lines, ctx);
      lastVersion = c.version;
      renderCbg(doc, $("cbg-bg"), $("cbg-fg"), c.cbg, { ...ctx, clientHeight: viewport.clientHeight });
      if (grew && !wasBottom) jumpBtn.classList.add("has-new");
      if (!searchBar.classList.contains("hidden")) runSearch({ keepIndex: true, scroll: false });
    }
    renderEmLayers(c, ctx);
    renderAsyncStream();
    if (wasBottom) snapBottom();
    else updateBacklogUi();
    renderCountdown();
    renderChip();
    const p = st.pending;
    input.disabled = !!st.pending_async;
    input.placeholder = p ? placeholderFor(p) : (st.quit ? "終了" : "実行中…");
    doc.body.dataset.wait = p?.input_type ?? "none";
    if (!p) { lastLength = 0; }
  }

  function placeholderFor(p) {
    const t = { EnterKey: "Enter で続行", AnyKey: "任意のキー", IntValue: "数値を入力", IntButton: "数値を入力", StrValue: "文字列を入力", AnyValue: "入力", PrimitiveMouseKey: "マウス/キー入力待ち", Void: "" }[p.input_type] ?? "";
    return p.one_input ? `${t} (1文字)` : t;
  }

  // EM+EE layers: SETBGIMAGE backgrounds, HTML_PRINT_ISLAND overlay, SETTEXTBOX, tooltip font.
  let lastBgImages = null;
  let lastIsland = null;
  let lastTextBoxVersion = 0;
  function renderEmLayers(c, ctx) {
    if (c.bgImages !== lastBgImages) {
      lastBgImages = c.bgImages;
      renderBgImages(doc, $("bg-images"), c.bgImages ?? [], ctx);
    }
    if (c.htmlIsland !== lastIsland) {
      lastIsland = c.htmlIsland;
      renderHtmlIsland(doc, $("html-island"), c.htmlIsland ?? [], ctx);
    }
    // MOVETEXTBOX applies only while INPUT / INPUTS waits; afterwards the box returns.
    const place = c.textBoxPlace;
    const waitsText = ["IntValue", "StrValue", "AnyValue"].includes(ctrl.state.pending?.input_type);
    if (place && waitsText && !isBacklog()) {
      const z = zoom || 1;
      input.classList.add("moved");
      input.style.left = `${place[0] * z}px`;
      input.style.bottom = `${place[1] * z}px`;
      input.style.width = `${Math.max(16, place[2] * z)}px`;
    } else if (input.classList.contains("moved")) {
      input.classList.remove("moved");
      input.style.left = input.style.bottom = input.style.width = "";
    }
    if ((c.textBoxVersion ?? 0) !== lastTextBoxVersion) {
      lastTextBoxVersion = c.textBoxVersion ?? 0;
      input.value = c.textBox ?? "";
      lastLength = input.value.length;
    }
    const tip = c.tooltip ?? {};
    tooltipEl.style.fontFamily = tip.font_name ? `"${String(tip.font_name).replace(/["\\]/g, "")}", var(--ui-font)` : "";
    tooltipEl.style.fontSize = tip.font_size > 0 ? `${tip.font_size}px` : "";
  }

  function renderChip() {
    const st = ctrl.state;
    const chip = waitChip({ loaded: !!st.snapshot?.loaded, pending: st.pending, pendingAsync: st.pending_async,
      busy: st.busy, quit: st.quit, error: st.error });
    chipLabel.textContent = chip.text;
    if (chip.cancelText && asyncCancelButton.parentNode !== chipEl) {
      asyncCancelButton.textContent = chip.cancelText;
      chipEl.append(asyncCancelButton);
    } else if (!chip.cancelText) {
      asyncCancelButton.remove();
    }
    chipEl.dataset.kind = chip.kind;
    chipEl.classList.toggle("hidden", !chip.text);
  }

  function renderAsyncStream() {
    asyncStream.textContent = ctrl.state.asyncStreamText;
    asyncStream.hidden = !ctrl.state.asyncStreamText;
  }

  function renderCountdown() {
    const cd = ctrl.state.countdown;
    if (cd && cd.displayTime) {
      countdownEl.classList.remove("hidden");
      countdownEl.textContent = `残り ${Math.ceil(cd.remainingMs / 1000)} 秒`;
    } else countdownEl.classList.add("hidden");
  }

  function syncMenu(snap) {
    const visible = snap.use_menu !== false;
    const debug = !!snap.debug_mode;
    const key = `${visible}|${debug}`;
    if (key === menuKey) return;
    menuKey = key;
    invoke("sync_menu", { visible, debug }).catch(() => {});
  }

  // ---------- launcher
  function showLauncher(on) {
    const wasHidden = launcher.classList.contains("hidden");
    launcher.classList.toggle("hidden", !on);
    launcher.classList.toggle("overlay", on && !!ctrl.state.snapshot?.loaded);
    $("launcher-close").classList.toggle("hidden", !ctrl.state.snapshot?.loaded);
    const msg = $("empty-msg");
    const err = ctrl.state.snapshot && !ctrl.state.snapshot.loaded ? ctrl.state.snapshot.error : null;
    msg.textContent = loading ? "読み込み中…" : (err ? `読み込みに失敗しました: ${err}` : "ゲームフォルダを選んでください。");
    msg.classList.toggle("error", !!err && !loading);
    launcher.classList.toggle("busy", loading);
    // Refresh whenever the launcher appears (and once at startup, when it is visible from the start).
    if (on && (wasHidden || !recentFetched)) { recentFetched = true; ctrl.loadRecent(); }
  }

  function renderLauncher() {
    const list = $("recent-list");
    const items = ctrl.state.recent ?? [];
    const now = Math.floor(Date.now() / 1000);
    list.replaceChildren(...items.map((g) => {
      const li = doc.createElement("li");
      li.className = "recent-item" + (g.exists ? "" : " missing");
      const open = doc.createElement("button");
      open.type = "button";
      open.className = "recent-open";
      open.title = g.exists ? `${g.path} を開く` : "フォルダが見つかりません";
      const title = doc.createElement("span"); title.className = "recent-title"; title.textContent = g.title || g.path;
      const path = doc.createElement("span"); path.className = "recent-path"; path.textContent = g.path;
      const when = doc.createElement("span"); when.className = "recent-when"; when.textContent = g.exists ? relativeTime(g.last_played, now) : "見つかりません";
      open.append(title, path, when);
      open.addEventListener("click", () => {
        if (!g.exists) { toast("フォルダが見つかりません。移動または削除された可能性があります。"); return; }
        openGame(String(g.path));
      });
      const del = doc.createElement("button");
      del.type = "button"; del.className = "recent-remove x"; del.textContent = "×";
      del.title = "一覧から削除"; del.setAttribute("aria-label", `${g.title || g.path} を一覧から削除`);
      del.addEventListener("click", (e) => { e.stopPropagation(); guarded(() => ctrl.removeRecent(g.path)); });
      li.append(open, del);
      return li;
    }));
    $("recent-empty").classList.toggle("hidden", items.length > 0);
  }

  // ---------- diagnostics panel
  function renderDiagnostics() {
    const list = ctrl.state.diagnostics;
    const sum = diagnosticsSummary(list);
    diagBadge.classList.toggle("hidden", sum.count === 0);
    diagBadge.dataset.level = sum.worst ?? "";
    diagBadge.textContent = sum.errors > 0 ? `✕ ${sum.errors}${sum.warnings ? `  ⚠ ${sum.warnings}` : ""}` : `⚠ ${sum.count}`;
    diagBadge.title = `警告・エラー ${sum.count} 件（Ctrl+Shift+W）`;
    $("diag-title").textContent = `警告・エラー（${sum.count}）`;
    const ul = $("diag-list");
    ul.replaceChildren(...[...list].reverse().map((d) => {
      const li = doc.createElement("li");
      li.className = `diag-item lvl-${d.level.toLowerCase()}`;
      const lvl = doc.createElement("span"); lvl.className = "diag-lvl"; lvl.textContent = LEVEL_LABEL[d.level] ?? d.level;
      const body = doc.createElement("div"); body.className = "diag-body";
      const where = formatPosition(d.position);
      if (where) { const pos = doc.createElement("code"); pos.className = "diag-pos"; pos.textContent = where; body.appendChild(pos); }
      const msg = doc.createElement("div"); msg.className = "diag-msg"; msg.textContent = d.message;
      const label = doc.createElement("strong");
      label.textContent = "元警告 (確定情報)";
      body.prepend(label);
      body.append(msg, diagnosticAiControls(d));
      li.append(lvl, body);
      return li;
    }));
    ul.classList.toggle("hidden", sum.count === 0);
    $("diag-empty").classList.toggle("hidden", sum.count > 0);
  }
  function toggleDiagnostics(force) {
    const on = force ?? diagPanel.classList.contains("hidden");
    diagPanel.classList.toggle("hidden", !on);
    if (on) { renderDiagnostics(); $("diag-close").focus(); } else focusInput();
  }
  diagBadge.addEventListener("click", () => toggleDiagnostics());
  llmChip?.addEventListener("click", async () => {
    await refreshLlmStatus();
    toast(llmChip.title, 6000);
  });
  $("diag-close").addEventListener("click", () => toggleDiagnostics(false));
  $("diag-clear").addEventListener("click", () => ctrl.clearDiagnostics());
  $("diag-copy").addEventListener("click", () => guarded(async () => {
    await win.navigator?.clipboard?.writeText(diagnosticsText(ctrl.state.diagnostics));
    toast("警告・エラーをコピーしました", 3000);
  }));
  diagPanel.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); toggleDiagnostics(false); } });

  // ---------- log search (Ctrl+F)
  function clearSearchMarks() {
    for (const el of lines.querySelectorAll(".search-hit")) el.classList.remove("search-hit", "search-current");
    searchHits = [];
  }
  function runSearch({ keepIndex = false, scroll = true } = {}) {
    if (semanticSearch) return;
    const prevCurrent = searchHits[searchIdx];
    clearSearchMarks();
    const q = searchInput.value;
    if (!q) { searchIdx = -1; $("search-count").textContent = ""; return; }
    const rows = [...(renderer?.rows() ?? [])];
    searchHits = findMatches(rows.map((r) => r.textContent), q).map((i) => rows[i]);
    for (const el of searchHits) el.classList.add("search-hit");
    if (keepIndex && prevCurrent && searchHits.includes(prevCurrent)) searchIdx = searchHits.indexOf(prevCurrent);
    else searchIdx = searchHits.length - 1; // start from the newest match
    focusHit(scroll);
  }
  function focusHit(scroll = true) {
    const n = searchHits.length;
    $("search-count").textContent = n ? `${searchIdx + 1} / ${n}` : "0 件";
    searchBar.classList.toggle("no-hit", !!searchInput.value && n === 0);
    searchHits.forEach((el, i) => el.classList.toggle("search-current", i === searchIdx));
    if (scroll && n) { searchHits[searchIdx].scrollIntoView({ block: "center" }); updateBacklogUi(); }
  }
  function moveHit(dir) {
    if (!searchHits.length) { runSearch(); return; }
    searchIdx = (searchIdx + dir + searchHits.length) % searchHits.length;
    focusHit();
  }
  function openSearch() {
    if (!ctrl.state.snapshot?.loaded) return;
    searchBar.classList.remove("hidden");
    searchInput.focus();
    searchInput.select();
    if (searchInput.value) runSearch({ keepIndex: true });
  }
  function closeSearch() {
    searchBar.classList.add("hidden");
    resetSemanticSearch();
    clearSearchMarks();
    searchIdx = -1;
    focusInput();
  }
  function resetSemanticSearch() {
    cancelAi("search");
    const results = $("search-ai-results");
    results.replaceChildren();
    results.hidden = true;
    if (semanticSearch) clearSearchMarks();
  }

  function setSearchMode(ai) {
    resetSemanticSearch();
    semanticSearch = ai;
    clearSearchMarks();
    $("search-mode-exact").setAttribute("aria-pressed", String(!ai));
    $("search-mode-ai").setAttribute("aria-pressed", String(ai));
    $("search-run-ai").hidden = !ai;
    $("search-prev").hidden = $("search-next").hidden = ai;
    $("search-count").textContent = "";
    searchBar.classList.remove("no-hit");
    if (!ai) runSearch();
    searchInput.focus();
  }

  function runSemanticSearch() {
    resetSemanticSearch();
    const query = searchInput.value.trim();
    if (!semanticSearch || !query || !ctrl.state.snapshot?.loaded) return;
    const output = $("search-ai-results");
    output.hidden = false;
    const rows = [...(renderer?.rows() ?? [])];
    return runAi("search", "semantic_search_log", undefined, { query, max_results: 20 }, {
      output,
      onData: (data, result) => renderSemanticHits(doc, output, data, result, (index) => {
        const row = rows[index];
        if (!row || !renderer?.rows().includes(row)) return;
        clearSearchMarks();
        row.classList.add("search-hit", "search-current");
        row.scrollIntoView({ block: "center" });
        updateBacklogUi();
      }),
    });
  }

  $("search-mode-exact").addEventListener("click", () => setSearchMode(false));
  $("search-mode-ai").addEventListener("click", () => setSearchMode(true));
  $("search-run-ai").addEventListener("click", runSemanticSearch);
  searchBar.addEventListener("keydown", (e) => {
    if (semanticSearch && e.key === "Escape" && !e.isComposing) { e.stopPropagation(); closeSearch(); }
  });
  searchInput.addEventListener("input", () => semanticSearch ? resetSemanticSearch() : runSearch());
  searchInput.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter") { e.preventDefault(); if (semanticSearch) runSemanticSearch(); else moveHit(e.shiftKey ? 1 : -1); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeSearch(); }
  });
  $("search-prev").addEventListener("click", () => moveHit(-1));
  $("search-next").addEventListener("click", () => moveHit(1));
  $("search-close").addEventListener("click", closeSearch);

  // ---------- zoom (CSS zoom on the stage keeps the game's pixel layout intact)
  function setZoom(z, { announce = true } = {}) {
    const wasBottom = !isBacklog();
    zoom = clampZoom(z);
    stage.style.zoom = String(zoom);
    try { win.localStorage?.setItem(ZOOM_STORAGE_KEY, String(zoom)); } catch { /* storage unavailable */ }
    sendClientSize();
    if (wasBottom) snapBottom(); else updateBacklogUi();
    if (announce) {
      zoomEl.textContent = `${Math.round(zoom * 100)}%`;
      zoomEl.classList.remove("hidden");
      win.clearTimeout(zoomTimer);
      zoomTimer = win.setTimeout(() => zoomEl.classList.add("hidden"), 1200);
    }
  }
  try { setZoom(Number(win.localStorage?.getItem(ZOOM_STORAGE_KEY) ?? 1) || 1, { announce: false }); } catch { setZoom(1, { announce: false }); }

  function focusInput() { if (!isTextSelected()) input.focus(); }
  function isTextSelected() { const sel = win.getSelection?.(); return !!sel && !sel.isCollapsed && viewport.contains(sel.anchorNode); }

  async function guarded(f) { try { return await f(); } catch (e) { toast(`エラー: ${e?.message ?? e}`, 10000); } }

  // ---------- opening games
  async function openGame(path, { confirmed = false } = {}) {
    await guarded(async () => {
      if (!path) {
        path = await invoke("pick_game_dir", {});
        if (!path) return;
      }
      const running = !!ctrl.state.snapshot?.loaded && !ctrl.state.quit;
      if (running && !confirmed && !confirmUi("現在のゲームを終了して開きますか？")) return;
      loading = true;
      showLauncher(true);
      try {
        const snap = await ctrl.loadGame(path);
        if (snap?.loaded) launcherOverlay = false;
      } finally {
        loading = false;
        render("state");
      }
      await macros.refresh();
      focusInput();
    });
  }
  $("open-btn").addEventListener("click", () => openGame());
  $("load-btn").addEventListener("click", () => { const v = $("path-input").value.trim(); if (v) openGame(v); });
  $("path-input").addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) $("load-btn").click(); });
  $("launcher-close").addEventListener("click", () => { launcherOverlay = false; render("state"); focusInput(); });
  $("launcher-update-btn")?.addEventListener("click", () => actions.update());
  launcher.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && launcherOverlay) { e.stopPropagation(); launcherOverlay = false; render("state"); focusInput(); }
  });

  async function openDropped(path) {
    const dir = await ctrl.resolveDroppedDir(path);
    if (!dir) { toast("ゲームフォルダではありません（csv と erb フォルダが必要です）"); return; }
    await openGame(String(dir));
  }

  // ---------- actions (native menu ids and shortcuts share these keys)
  const actions = {
    open: () => openGame(),
    launcher: () => { launcherOverlay = true; render("state"); },
    "lang-en": () => setLanguage("en"),
    "lang-ja": () => setLanguage("ja"),
    title: () => confirmUi("タイトルへ戻りますか？") && guarded(() => ctrl.gotoTitle()),
    reload: () => confirmUi("ERBを再読込しますか？") && guarded(() => ctrl.reloadErb()),
    reboot: () => confirmUi("ゲームを再起動しますか？") && guarded(() => ctrl.rebootGame()),
    savelog: () => guarded(async () => { const r = await ctrl.outputLog(); toast(`ログを保存しました: ${r?.saved_path ?? ""}`); }),
    cliplog: () => guarded(() => showClipboardDialog({ doc, invoke, onError: (e) => toast(String(e)) })),
    config: () => guarded(() => showConfigDialog({
      doc,
      invoke,
      onSaved: (snap) => ctrl.applySnapshot(snap),
      onError: (e) => toast(String(e)),
      onOpenUpdate: () => actions.update(),
    })),
    update: () => showUpdateDialog({
      doc,
      invoke,
      currentVersion: appVersion,
      gameLoaded: !!ctrl.state.snapshot?.loaded,
      subscribeProgress: (fn) => {
        updaterProgressListeners.add(fn);
        return () => updaterProgressListeners.delete(fn);
      },
      onError: (e) => toast(String(e), 10000),
    }),
    macro: () => showMacroDialog({ doc, macros, invokeAi, onError: (e) => toast(String(e)) }),
    llm: () => guarded(() => showLlmDialog({ doc, invoke, translateNames: (args) => invokeAi("danbooru_translate_names", args), subscribeDanbooru: (fn) => {
      danbooruProgressListeners.add(fn);
      return () => danbooruProgressListeners.delete(fn);
    }, onSaved: (config) => {
      ++subtitleToggleVersion;
      aiConfig = config;
      lastSubtitleAttempt = null;
      syncAiState();
      refreshLlmStatus();
      toast("LLM 接続設定を保存しました", 3000);
    }, onError: (e) => toast(String(e), 10000) })),
    "ai-drawer": () => {
      if (drawer.classList.contains("hidden")) openAiTab();
      else drawer.classList.add("hidden");
    },
    "ai-subtitle": () => guarded(toggleSubtitle),
    debug: () => ctrl.state.snapshot?.debug_mode && showDebugDialog({ doc, invoke, invokeAi, onError: (e) => toast(String(e)) }),
    search: () => openSearch(),
    latest: () => snapBottom(),
    warnings: () => toggleDiagnostics(),
    "zoom-in": () => setZoom(stepZoom(zoom, 1)),
    "zoom-out": () => setZoom(stepZoom(zoom, -1)),
    "zoom-reset": () => setZoom(1),
  };
  function runAction(id) {
    const m = /^macro-group-(\d)$/.exec(String(id));
    if (m) { macros.setActiveGroup(Number(m[1])); toast(`マクログループ ${m[1]}`, 3000); return; }
    actions[id]?.();
  }
  jumpBtn.addEventListener("click", () => { snapBottom(); focusInput(); });

  if (listen) {
    listen("llm-async-chunk", (e) => ctrl.onAsyncChunk(e.payload)).catch(() => {});
    listen("llm-stream", (e) => onAiStream(e.payload)).catch(() => {});
    listen("comfyui-progress", (e) => onComfyProgress(e.payload)).catch(() => {});
    listen("updater-progress", (e) => { for (const fn of updaterProgressListeners) fn(e.payload); }).catch(() => {});
    listen("danbooru-progress", (e) => { for (const fn of danbooruProgressListeners) fn(e.payload); }).catch(() => {});
    listen("menu-action", (e) => runAction(e.payload)).catch(() => {});
    const overlay = $("drop-overlay");
    listen("tauri://drag-enter", () => overlay.classList.remove("hidden")).catch(() => {});
    listen("tauri://drag-leave", () => overlay.classList.add("hidden")).catch(() => {});
    listen("tauri://drag-drop", (e) => {
      overlay.classList.add("hidden");
      const path = e.payload?.paths?.[0];
      if (path) guarded(() => openDropped(path));
    }).catch(() => {});
  }
  invoke("get_ui_env", {}).then((env) => {
    if (env?.mica) root.dataset.mica = "1";
    if (env?.app_version) {
      appVersion = env.app_version;
      const verEl = $("launcher-version");
      if (verEl) verEl.textContent = `v${appVersion}`;
    }
  }).catch(() => {});

  // App shortcuts run in the capture phase so they win over the input box and the game.
  win.addEventListener("keydown", (e) => {
    if (doc.querySelector(".modal-overlay")) return;
    const id = resolveAppShortcut(e, { waitingPrimitive: ctrl.state.pending?.input_type === "PrimitiveMouseKey" });
    if (!id) return;
    e.preventDefault();
    e.stopPropagation();
    runAction(id);
  }, true);

  // ---------- input bar
  input.addEventListener("compositionstart", () => { composing = true; });
  input.addEventListener("compositionend", () => {
    composing = false;
    afterInput();
  });
  function afterInput() {
    const p = ctrl.onInputChanged(input.value, { isComposing: composing, lastLength });
    if (p) { input.value = ""; lastLength = 0; p.catch(() => {}); } else lastLength = Math.min(lastLength, input.value.length);
  }
  input.addEventListener("input", (e) => {
    // EM+EE GETTEXTBOX reads the live input-box contents.
    ctrl.updateHostInput({ text_box: input.value });
    if (e.isComposing || composing) return;
    afterInput();
  });
  input.addEventListener("keydown", (e) => {
    if (ctrl.onPrimitiveKey(e)) { e.preventDefault(); return; }
    if (e.isComposing || composing || e.keyCode === 229) return; // IME guard
    const selEmpty = input.selectionStart === input.selectionEnd;
    // H3: resolve synchronously and preventDefault before any async invoke.
    const action = resolveMacroKey(e, {
      waitingPrimitive: ctrl.state.pending?.input_type === "PrimitiveMouseKey",
      useKeyMacro: ctrl.state.snapshot?.use_key_macro !== false,
      inputText: input.value, selectionEmpty: selEmpty,
      activeGroup: macros.activeGroup, macros: macros.macros,
    });
    if (action) {
      e.preventDefault();
      if (action.type === "fill") { input.value = action.text; input.setSelectionRange(input.value.length, input.value.length); }
      else if (action.type === "save") { macros.setMacro(action.fkey, action.text).catch((err) => toast(String(err))); }
      else if (action.type === "group") { macros.setActiveGroup(action.group); toast(`マクログループ ${action.group}`, 3000); }
      else if (action.type === "clipboard") actions.cliplog();
      else if (action.type === "minimize") ctrl.minimizeWindow().catch(() => {});
      return;
    }
    if (isBacklog() && !["PageUp", "PageDown"].includes(e.key)) snapBottom();
    if (e.key === "PageUp" || e.key === "PageDown") { e.preventDefault(); viewport.scrollBy(0, (e.key === "PageUp" ? -1 : 1) * 10 * (ctrl.state.snapshot?.line_height ?? 19)); return; }
    if (e.key === "Enter") {
      e.preventDefault();
      const p = ctrl.onEnter(input.value, { isComposing: false });
      if (p) { input.value = ""; lastLength = 0; p.catch(() => {}); }
    } else if (e.key === "Escape") {
      e.preventDefault();
      ctrl.state.mesSkip = true;
      const p = ctrl.onEnter(input.value, { isComposing: false, mesSkip: true });
      if (p) { input.value = ""; p.catch(() => {}); }
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      const r = ctrl.state.history.movePrev(e.key === "ArrowUp" ? -1 : 1);
      if (r) { input.value = r.text; if (r.selectAll) input.select(); }
    }
  });
  input.addEventListener("keyup", () => ctrl.state.mesSkip && (ctrl.state.mesSkip = false));

  // ---------- console mouse & wheel
  viewport.addEventListener("scroll", updateBacklogUi);
  viewportBox.addEventListener("contextmenu", (e) => e.preventDefault());
  viewport.addEventListener("mousedown", (e) => {
    const onButton = !!e.target.closest?.(".btn");
    const pos = viewportCoords(e);
    ctrl.updateHostInput({ client_width: pos.width, client_height: pos.height }, { immediate: true });
    const r = ctrl.onConsoleMouseDown({ button: e.button, x: pos.x, y: pos.y }, { isBacklog: isBacklog(), onButton });
    if (r.snapToBottom) snapBottom();
    focusInput();
  });
  viewportBox.addEventListener("wheel", (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    setZoom(stepZoom(zoom, e.deltaY < 0 ? 1 : -1));
  }, { passive: false, capture: true });
  viewport.addEventListener("wheel", (e) => {
    const pos = viewportCoords(e);
    if (ctrl.onConsoleWheel({ deltaY: e.deltaY, x: pos.x, y: pos.y })) e.preventDefault();
  }, { passive: false });
  viewport.addEventListener("mouseup", (e) => { if (e.button === 2) ctrl.state.mesSkip = false; });
  viewportBox.addEventListener("mousemove", (e) => {
    if (!ctrl.state.snapshot?.loaded) return;
    lastMouseClient = { x: e.clientX, y: e.clientY };
    const pos = viewportCoords(e);
    ctrl.updateHostInput({ mouse_x: pos.x, mouse_y: pos.y, client_width: pos.width, client_height: pos.height });
  });
  win.addEventListener("focus", () => ctrl.updateHostInput({ is_active: true }, { immediate: true }));
  win.addEventListener("blur", () => ctrl.updateHostInput({ is_active: false }, { immediate: true }));
  win.addEventListener("keydown", (e) => ctrl.updateHostInput({ vk: e.keyCode, key_down: true, mes_skip: !!ctrl.state.mesSkip }));
  win.addEventListener("keyup", (e) => ctrl.updateHostInput({ vk: e.keyCode, key_down: false }));
  win.addEventListener("resize", () => {
    sendClientSize();
    render("state");
  });
  doc.addEventListener("keydown", (e) => {
    if (doc.querySelector(".modal-overlay")) return;
    if (e.key === "Escape") {
      if (drawer.contains(doc.activeElement)) {
        drawer.classList.add("hidden");
        e.preventDefault();
        return;
      }
      if (!selectionChip.classList.contains("hidden")) {
        selectionChip.classList.add("hidden");
        e.preventDefault();
        return;
      }
    }
    if (drawer.contains(e.target) || e.target === selectionChip || (semanticSearch && searchBar.contains(e.target))) return;
    // Leave typing in any text field (game input, log search, config) alone.
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(doc.activeElement?.tagName ?? "")) return;
    if (ctrl.onPrimitiveKey(e)) { e.preventDefault(); return; }
    if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key.length === 1 && ctrl.state.snapshot?.loaded) input.focus();
  });

  syncChoiceFilter();
  $("ai-image-draft").disabled = !ctrl.state.snapshot?.loaded;
  ctrl.init().then(() => macros.refresh().catch(() => {})).then(() => focusInput());
  return { ctrl, macros, actions, runAction };
}

// Auto-boot in a browser/WebView (skipped in Node tests: no `window`).
if (typeof window !== "undefined" && typeof document !== "undefined" && document.getElementById("console-viewport")) {
  bootDom();
}
