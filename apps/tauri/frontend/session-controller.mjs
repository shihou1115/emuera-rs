// session-controller.mjs — Headless session controller + Tauri invoke/listen/timer helpers.
// `invoke` and timers are injectable; nothing here touches Tauri/DOM globals at import time.

import {
  createConsoleState, stateFromSnapshot, applyFrontendEvents, extractPlainLog, buttonInputText,
} from "./renderer.mjs";
import { InputHistory } from "./macros.mjs";
import { MAX_DIAGNOSTICS, diagnosticsFrom, errorDiagnostic, callWithRemoteConfirm } from "./ui.mjs";

export { callWithRemoteConfirm };

export function detectInvoke(g = globalThis) {
  const f = g.__TAURI_INTERNALS__?.invoke ?? g.__TAURI__?.core?.invoke;
  return typeof f === "function" ? f.bind(g.__TAURI_INTERNALS__?.invoke ? g.__TAURI_INTERNALS__ : g.__TAURI__.core) : null;
}

/** `listen` from the global Tauri API (`app.withGlobalTauri`), or null outside Tauri. */
export function detectListen(g = globalThis) {
  const f = g.__TAURI__?.event?.listen;
  return typeof f === "function" ? f.bind(g.__TAURI__.event) : null;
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

/** `ReloadFallbackReason` → text (docs/V0_1_8_CONTRACTS.md §3.5). */
const RELOAD_REASONS = {
  erh_changed: "ERH が変更されました",
  csv_changed: "CSV が変更されました",
  config_changed: "設定ファイルが変更されました",
  file_set_changed: "ERB ファイルが追加・削除されました",
  declaration_changed: "#DIM などの宣言が変更されました",
  chara_data_changed: "CHARADATA 定義が変更されました",
  signature_changed: "関数の定義（引数・属性）が変更されました: {fns}",
  private_dim_changed: "関数内 #DIM が変更されました: {fns}",
  active_frame: "実行中の関数が変更されました: {fns}",
  not_running: "ゲームが実行されていません",
  internal: "内部エラー",
};

/** The notification for a `ReloadErbReport`. */
export function erbReloadMessage(report) {
  const { outcome, fallback_reason: reason } = report;
  if (outcome === "differential") return `ERB を差分再読込しました（${report.swapped_functions?.length ?? 0} 関数を更新）`;
  if (outcome === "no_changes") {
    return reason === "parse_error"
      ? "再読込を中止しました: 変更後の ERB にエラーがあります（現在の状態を維持）"
      : "変更されたファイルはありません";
  }
  if (!reason || reason === "requested") return "ゲームを再起動しました";
  const fns = (Array.isArray(report.blocking_functions) ? report.blocking_functions : [])
    .map((name) => String(name ?? "").trim()).filter(Boolean).join(", ");
  const template = RELOAD_REASONS[reason] ?? RELOAD_REASONS.internal;
  // Without function names, drop the ": {fns}" tail instead of leaving a dangling colon.
  const text = fns ? template.replace("{fns}", () => fns) : template.replace(/\s*[:：]\s*\{fns\}$/, "");
  return `差分再読込できないため再起動しました: ${text}`;
}

export function createSessionController({
  invoke, timers = defaultTimers(), onChange = () => {}, onNotify = () => {}, onBeforeInput = () => {}, confirmRemote,
  listen = detectListen(),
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

  function setPendingAsync(update, { forceRestart = false } = {}) {
    const pending = update.pending_async ?? null;
    const epoch = update.epoch ?? s.epoch;
    const changed = pending?.request_id !== s.pending_async?.request_id || epoch !== s.epoch;
    s.epoch = epoch;
    s.pending_async = pending;
    if (!changed && !forceRestart) return;
    const previous = asyncWork;
    if (previous && !forceRestart) {
      previous.abort.abort();
      previous.cancelled = invoke("cancel_llm_request", { request_id: "async-" + previous.id }).catch(() => {});
    }
    asyncWork = null;
    if (!forceRestart) s.asyncStreamText = "";
    if (!pending) return;

    const work = { id: pending.request_id, epoch, abort: new AbortController() };
    asyncWork = work;
    work.done = Promise.resolve().then(async () => {
      // A newer epoch can retain the same request. Let the previous resolver release its registration.
      // A forced restart (after a failed cancel) must also wait: the old resolver may still be
      // in flight, and its result may already carry the committed batch.
      if (previous?.id === work.id) {
        await Promise.allSettled([previous.done, previous.cancelled]);
      }
      if (work.abort.signal.aborted) return;
      if (forceRestart && previous?.id === work.id && previous.result?.epoch === work.epoch && previous.result?.data) {
        if (asyncWork === work) ctrl.applyBatch(previous.result.data);
        return;
      }
      const result = await callWithRemoteConfirm(
        // Record the raw outcome even when this work was aborted meanwhile (the helper then
        // returns null), so a forced restart can apply a batch the server already committed.
        async (args) => (work.result = await invoke("resolve_async_llm", args)),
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

  function resetForSnapshot(keepTimerFor) {
    clearContinue();
    if (keepTimerFor == null || keepTimerFor !== timeoutFor) clearInputTimers();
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
          if (asyncWork === work) {
            if (s.pending_async) {
              setPendingAsync({ pending_async: s.pending_async, epoch: s.epoch }, { forceRestart: true });
            }
            fail(error);
          }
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

    /** `keepInputTimer`: the same input request is still waiting, so its time limit keeps running. */
    applySnapshot(snap, { keepInputTimer = false } = {}) {
      if (snap.epoch != null && s.epoch != null && snap.epoch < s.epoch) return snap;
      resetForSnapshot(keepInputTimer ? snap.pending_input?.id : null);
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
      return exclusive(async () => {
        s.busy = true;
        clearContinue();
        try {
          return ctrl.applySnapshot(await invoke("load_game", args));
        } finally {
          s.busy = false;
          emit();
        }
      });
    },
    async pickAndLoad() {
      const dir = await invoke("pick_game_dir", {});
      if (!dir) return null;
      return ctrl.loadGame(dir);
    },
    async gotoTitle() {
      return exclusive(async () => {
        s.busy = true;
        clearContinue();
        try {
          return ctrl.applySnapshot(await invoke("goto_title", {}));
        } finally {
          s.busy = false;
          emit();
        }
      });
    },
    async rebootGame() {
      return exclusive(async () => {
        s.busy = true;
        clearContinue();
        try {
          return ctrl.applySnapshot(await invoke("reboot_game", {}));
        } finally {
          s.busy = false;
          emit();
        }
      });
    },
    /** `mode`: "differential" (default) or "full". Resolves to `{ snapshot, report, message }`. */
    async reloadErb(mode) {
      // Serialised with stepping: the epoch does not change, so a late batch would be applied twice.
      return exclusive(async () => {
        s.busy = true;
        try {
          const { snapshot, report } = await invoke("reload_erb", mode ? { mode } : {});
          ctrl.applySnapshot(snapshot, { keepInputTimer: report.outcome !== "full_reboot" });
          return { snapshot, report, message: erbReloadMessage(report) };
        } finally {
          s.busy = false;
          emit();
        }
      });
    },
    /** The `erb-reloaded` event, sent after every reload whoever asked for it. */
    onErbReloaded(report) {
      s.lastReload = report;
      onNotify({ kind: "erb-reloaded", report, message: erbReloadMessage(report) });
      emit("erb_reloaded");
    },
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
    async submitPrimitive({ kind, keyOrButton, modifiers, x, y, buttonInt, buttonStr }) {
      if (!s.pending || s.pending_async || s.pending.input_type !== "PrimitiveMouseKey") return null;
      const args = { kind, key_or_button: keyOrButton };
      if (modifiers != null) args.modifiers = modifiers;
      if (x != null) args.x = x;
      if (y != null) args.y = y;
      if (buttonInt != null) args.button_int = buttonInt;
      if (buttonStr != null) args.button_str = buttonStr;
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
    onConsoleMouseDown(ev, { isBacklog = false, onButton = false, button = null } = {}) {
      const res = { snapToBottom: false, action: "none" };
      if (!s.snapshot?.use_mouse || s.busy) return res;
      const p = s.pending;
      if (p?.input_type === "PrimitiveMouseKey" && !s.pending_async) {
        res.action = "primitive";
        const prim = {
          kind: PRIMITIVE_KIND_MOUSE,
          keyOrButton: MOUSE_BUTTON_MASK[ev.button] ?? 0,
          x: ev.x,
          y: ev.y,
        };
        if (button) {
          if (button.is_integer) prim.buttonInt = button.input_int;
          else prim.buttonStr = button.input_str ?? "";
        }
        ctrl.submitPrimitive(prim).catch(fail);
        return res;
      }
      if (isBacklog && (ev.button === 0 || ev.button === 2)) res.snapToBottom = true;
      if (onButton || s.pending_async) return res;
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
      if (!s.snapshot?.use_mouse || s.busy || s.pending_async || p?.input_type !== "PrimitiveMouseKey") return false;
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
      if (s.pending_async || s.pending?.input_type !== "PrimitiveMouseKey") return false;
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
        if (hostTimer != null) { timers.clearTimeout(hostTimer); hostTimer = null; }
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
    dispose() { unlistenReload?.then((off) => off?.()).catch(() => {}); clearContinue(); clearInputTimers(); setAnime(0); if (hostTimer != null) timers.clearTimeout(hostTimer); },
  };

  const unlistenReload = listen
    ? Promise.resolve(listen("erb-reloaded", (e) => ctrl.onErbReloaded(e.payload))).catch(() => null)
    : null;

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
