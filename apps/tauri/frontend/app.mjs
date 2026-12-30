// app.mjs — Entrypoint re-exports + DOM wiring (bootDom).
// `invoke` and timers are injectable; nothing here touches Tauri/DOM globals at import time.

import {
  createLineRenderer, renderCbg, rgbCss, buttonInputText, cbgButtonTooltip,
  renderBgImages, renderHtmlIsland,
} from "./renderer.mjs";
import { createMacroController, resolveMacroKey } from "./macros.mjs";
import { createSoundPlayer } from "./sound.mjs";
import { renderTooltipContent } from "./tooltip.mjs";
import { createDomLocalizer, askLanguage, savedLanguage, saveLanguage, t } from "./i18n.mjs";
import { showConfigDialog, showDebugDialog, showClipboardDialog, showMacroDialog, showLlmDialog, showRemoteConfirmDialog, showUpdateDialog } from "./dialogs.mjs";
import {
  LEVEL_LABEL, diagnosticsSummary, diagnosticsText, formatPosition,
  waitChip, resolveAppShortcut, stepZoom, clampZoom, findLogMatches, searchCountText, relativeTime,
} from "./ui.mjs";
import { showPatchHistoryDialog } from "./dialogs-patch-history.mjs";
import {
  callWithRemoteConfirm, detectInvoke, detectListen, defaultTimers,
  PRIMITIVE_KIND_MOUSE, PRIMITIVE_KIND_WHEEL, PRIMITIVE_KIND_KEY,
  MOUSE_BUTTON_MASK, keyModifiersMask, firstCodePoint, createSessionController,
} from "./session-controller.mjs";
import {
  canAutoSubtitle, llmStatusView, renderSemanticHits, createAiPanel,
} from "./ai-panel.mjs";
import { createComfyPanel } from "./comfy-panel.mjs";
import { groupDiagnostics, handleDiagClick, relatedDiagnostics } from "./diag-explain.mjs";
import { initDemoLauncher } from "./launcher-demo.mjs";

export {
  callWithRemoteConfirm,
  detectInvoke,
  detectListen,
  defaultTimers,
  PRIMITIVE_KIND_MOUSE,
  PRIMITIVE_KIND_WHEEL,
  PRIMITIVE_KIND_KEY,
  MOUSE_BUTTON_MASK,
  keyModifiersMask,
  firstCodePoint,
  createSessionController,
  canAutoSubtitle,
  llmStatusView,
};

const ZOOM_STORAGE_KEY = "emuera.zoom";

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
  const cpuImageProgressListeners = new Set();
  const diagPanel = $("diag-panel");
  const diagBadge = $("diag-badge");
  const searchBar = $("searchbar");
  const searchInput = $("search-input");
  const jumpBtn = $("jump-latest");
  const zoomEl = $("zoom-indicator");
  let zoom = 1;
  // VVII 版 Emuera.NET の absolute-lefttop / absolute-leftbottom の div は表示領域を原点に固定配置し、
  // その行が画面内にある間だけ見せる (Emuera.NET は表示中の行の要素だけを描く)。
  // CSS zoom が掛かった #stage 内では position: fixed の座標も zoom 倍されるため、zoom で割った CSS px を渡す。
  const clientDivRows = new WeakMap();
  const syncClientRect = () => {
    const r = viewport.getBoundingClientRect?.();
    if (!r) return;
    const z = zoom || 1;
    root.style.setProperty("--em-client-left", `${r.left / z}px`);
    root.style.setProperty("--em-client-top", `${r.top / z}px`);
    root.style.setProperty("--em-client-bottom", `${r.bottom / z}px`);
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
  const untrackClientDiv = (row) => {
    if (!clientDivRows.has(row)) return;
    clientDivRows.delete(row);
    clientDivObserver?.unobserve(row);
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
  let openingGame = false;
  let menuKey = "";
  let zoomTimer = null;
  let searchHits = [];
  let searchIdx = -1;
  let semanticSearch = false;
  let searchRegex = false;
  let searchError = "";
  let patchHistory = null; // the open パッチ適用履歴 dialog ({ refresh, close }), if any
  let zoomTouched = false;
  // Commands added in v0.1.8 E are optional: an older backend (or a test double) may not know them.
  const softInvoke = (cmd, args) => {
    try { return Promise.resolve(invoke(cmd, args)).catch(() => undefined); } catch { return Promise.resolve(undefined); }
  };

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

  let aiPanel;
  const ctrl = createSessionController({
    invoke,
    confirmRemote: ({ endpoint, preview }, signal) => showRemoteConfirmDialog({ doc, endpoint, preview, signal }),
    onChange: (c, what) => {
      render(what);
      if (what === "state") aiPanel.syncAiState();
    },
    onBeforeInput: () => aiPanel.cancelBeforeInput(),
    onNotify: (n) => {
      if (n.kind === "error") toast(`エラー: ${n.message}`, 10000);
      else if (n.kind === "quit") { sound.stopAll(); toast("ゲームが終了しました", 0); }
      else if (n.kind === "sound") sound.handle(n.cmd);
      else if (n.kind === "erb-reloaded") patchHistory?.refresh().catch(() => {});
      else if (n.kind === "diagnostics") { renderDiagnostics(); diagBadge.classList.add("pulse"); win.setTimeout(() => diagBadge.classList.remove("pulse"), 1200); }
    },
  });

  asyncCancelButton.addEventListener("click", () => ctrl.cancelAsync());

  const subscribeDanbooru = (fn) => {
    danbooruProgressListeners.add(fn);
    return () => danbooruProgressListeners.delete(fn);
  };
  const subscribeCpuImage = (fn) => {
    cpuImageProgressListeners.add(fn);
    return () => cpuImageProgressListeners.delete(fn);
  };
  let comfyPanel;
  aiPanel = createAiPanel({
    doc,
    win,
    $,
    invoke,
    viewport,
    viewportBox,
    input,
    getState: () => ctrl.state,
    plainLog: () => ctrl.plainLog(),
    focusInput,
    toast,
    guarded,
    subscribeDanbooru,
    subscribeCpuImage,
    onOpenImageTab: () => comfyPanel.refreshImages(),
    onConfigSaved: (cfg) => comfyPanel.onConfigSaved(cfg),
    onAiTurnReady: (ctx) => comfyPanel.maybeAutoIllustrate(ctx),
    onSnapshotChange: (state) => {
      resetSemanticSearch();
      comfyPanel.syncLoaded(!!state.snapshot?.loaded);
      comfyPanel.resetAutoScene();
    },
  });
  comfyPanel = createComfyPanel({
    doc,
    $,
    invoke,
    getAssetBaseUrl: () => ctrl.state.assetBaseUrl,
    isLoaded: () => !!ctrl.state.snapshot?.loaded,
    runAi: aiPanel.runAi,
    isChannelRequestActive: aiPanel.isChannelRequestActive,
    hasChannelRequest: aiPanel.hasChannelRequest,
    getPlainLog: () => ctrl.plainLog(),
    guarded,
    toast,
  });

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
  let lastClientSizeKey = "";
  let lastClientSnap = null;
  const sendClientSize = ({ force = false } = {}) => {
    if (!ctrl.state.snapshot?.loaded) return;
    const rect = stageRect();
    if (!rect || (rect.width <= 0 && rect.height <= 0)) return;
    const width = Math.round(rect.width / zoom);
    const height = Math.round(rect.height / zoom);
    const key = `${width}|${height}`;
    if (!force && key === lastClientSizeKey) return;
    lastClientSizeKey = key;
    ctrl.updateHostInput({ client_width: width, client_height: height }, { immediate: force });
  };
  const onViewportResized = () => {
    syncClientRect();
    sendClientSize();
  };
  if (win?.ResizeObserver) {
    const vpResizeObserver = new win.ResizeObserver(onViewportResized);
    vpResizeObserver.observe(viewport);
    if (stageFrame !== viewport) vpResizeObserver.observe(stageFrame);
  }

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
      renderTooltipContent(doc, tooltipEl, text, tip, { assetBaseUrl: ctrl.state.assetBaseUrl, assetVersion: ctrl.state.assetVersion });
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
    if (what === "recent") { renderLauncher(); if (st.recent.length) aiPanel.refreshBookmarks(); return; }
    if (what === "diagnostics") { renderDiagnostics(); return; }
    if (!snap) return;
    // ゲームを開いた (切り替えた) とき: 接続状態を確認し、設定に応じてモデルを先読みさせる。
    aiPanel.syncStatusForSnapshot(snap);
    if (what === "async_chunk") {
      const wasBottom = !isBacklog();
      renderAsyncStream();
      if (wasBottom) snapBottom();
      return;
    }
    const c = st.console;
    doc.body.dataset.loaded = snap.loaded ? "1" : "0";
    if (snap.loaded && snap !== lastClientSnap) {
      lastClientSnap = snap;
      syncClientRect();
      sendClientSize({ force: true });
    } else if (!snap.loaded) {
      lastClientSnap = null;
    }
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
      fontSize: snap.font_size, textDrawingMode: snap.text_drawing_mode,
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
      untrackClientDiv,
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
      const islandEl = $("html-island");
      for (const child of [...(islandEl?.children ?? [])]) untrackClientDiv(child);
      renderHtmlIsland(doc, islandEl, c.htmlIsland ?? [], ctx);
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
    if (on) initDemoLauncher({ doc, invoke, openGame, toast });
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
    // Same-cause diagnostics (same message, or same file + same message kind) share one row and one AI request.
    const groups = groupDiagnostics(list).sort((a, b) => b.last - a.last);
    ul.replaceChildren(...groups.map((group) => {
      const d = group.primary;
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
      body.append(msg);
      if (group.items.length > 1) {
        const others = doc.createElement("details"); others.className = "diag-related";
        const summary = doc.createElement("summary"); summary.textContent = `同じ原因と思われる警告 ${group.items.length - 1} 件`;
        const items = doc.createElement("ul");
        items.append(...group.items.filter((item) => item !== d).slice(0, 50).map((item) => {
          const row = doc.createElement("li");
          const at = formatPosition(item.position);
          row.textContent = at ? `${at} ${item.message}` : item.message;
          return row;
        }));
        others.append(summary, items);
        body.append(others);
      }
      body.append(aiPanel.diagnosticAiControls(d, relatedDiagnostics(group)));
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
  // v0.1.8 B: `file:line` (.diag-pos) opens the external editor; "再読込" after a patch reloads ERB.
  const reloadErbAndToast = (mode) => guarded(async () => {
    const result = await ctrl.reloadErb(mode);
    if (result?.message) toast(result.message, 10000);
    return result;
  });
  const openSourceLocation = (file, line) => guarded(() => aiPanel.openSourceLocation(file, line));
  doc.addEventListener?.("click", (e) => handleDiagClick(e, { open: openSourceLocation, reload: reloadErbAndToast }));
  // v0.1.8 E: パッチ適用履歴 (list / undo, one-click reload). Refreshed on every `erb-reloaded`.
  let patchHistoryOpening = null;
  async function openPatchHistory() {
    if (patchHistory) { await patchHistory.refresh(); return patchHistory; }
    if (patchHistoryOpening) return patchHistoryOpening; // a second click while the first load runs
    patchHistoryOpening = createPatchHistory().finally(() => { patchHistoryOpening = null; });
    return patchHistoryOpening;
  }
  async function createPatchHistory() {
    const dialog = await showPatchHistoryDialog({
      doc,
      invoke,
      getEpoch: () => ctrl.state.epoch ?? ctrl.state.snapshot?.epoch ?? null,
      onReload: reloadErbAndToast,
      onOpenLocation: openSourceLocation,
      onClose: () => { if (patchHistory === dialog) patchHistory = null; },
      notify: (text) => toast(text, 3000),
    });
    patchHistory = dialog;
    return dialog;
  }
  $("diag-history")?.addEventListener("click", () => guarded(openPatchHistory));
  $("diag-close").addEventListener("click", () => toggleDiagnostics(false));
  $("diag-clear").addEventListener("click", () => ctrl.clearDiagnostics());
  $("diag-copy").addEventListener("click", () => guarded(async () => {
    await win.navigator?.clipboard?.writeText(diagnosticsText(ctrl.state.diagnostics));
    toast("警告・エラーをコピーしました", 3000);
  }));
  diagPanel.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); toggleDiagnostics(false); } });

  // ---------- log search (Ctrl+F)
  function clearSearchMarks() {
    for (const el of searchHits) el.classList.remove("search-hit", "search-current");
    searchHits = [];
  }
  function runSearch({ keepIndex = false, scroll = true } = {}) {
    if (semanticSearch) return;
    const prevCurrent = searchHits[searchIdx];
    clearSearchMarks();
    searchError = "";
    const q = searchInput.value;
    if (!q) {
      searchIdx = -1;
      $("search-count").textContent = "";
      searchBar.classList.remove("no-hit", "regex-error");
      return;
    }
    // Match against the renderer's plain text (no DOM), so virtualized chunks stay detached;
    // the row elements are only class-marked here and attached by revealRow() when focused.
    const rows = renderer?.rows() ?? [];
    const count = renderer?.rowCount?.() ?? rows.length;
    const textAt = renderer?.rowText ? (i) => renderer.rowText(i) : (i) => rows[i]?.textContent ?? "";
    const { indices, error } = findLogMatches({ count, textAt }, q, { regex: searchRegex });
    searchError = error ?? "";
    searchHits = indices.map((i) => rows[i]).filter(Boolean);
    for (const el of searchHits) el.classList.add("search-hit");
    if (keepIndex && prevCurrent && searchHits.includes(prevCurrent)) searchIdx = searchHits.indexOf(prevCurrent);
    else searchIdx = searchHits.length - 1; // start from the newest match
    focusHit(scroll);
  }
  function focusHit(scroll = true) {
    const n = searchHits.length;
    $("search-count").textContent = searchError || searchCountText(searchIdx, n);
    searchBar.classList.toggle("no-hit", !!searchInput.value && n === 0);
    searchBar.classList.toggle("regex-error", !!searchError);
    searchHits.forEach((el, i) => el.classList.toggle("search-current", i === searchIdx));
    if (scroll && n) { renderer.revealRow(searchHits[searchIdx]).scrollIntoView({ block: "center" }); updateBacklogUi(); }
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
    aiPanel.cancelAi("search");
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
    const regexToggle = $("search-regex");
    if (regexToggle) regexToggle.hidden = ai;
    $("search-count").textContent = "";
    searchBar.classList.remove("no-hit", "regex-error");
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
    return aiPanel.runAi("search", "semantic_search_log", undefined, { query, max_results: 20 }, {
      output,
      onData: (data, result) => renderSemanticHits(doc, output, data, result, (index) => {
        const row = rows[index];
        if (!row || !renderer?.rows().includes(row)) return;
        clearSearchMarks();
        searchHits = [row];
        row.classList.add("search-hit", "search-current");
        renderer.revealRow(row).scrollIntoView({ block: "center" });
        updateBacklogUi();
      }),
    });
  }

  $("search-mode-exact").addEventListener("click", () => setSearchMode(false));
  $("search-mode-ai").addEventListener("click", () => setSearchMode(true));
  $("search-run-ai").addEventListener("click", runSemanticSearch);
  searchBar.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); e.stopPropagation(); closeSearch(); }
  });
  searchInput.addEventListener("input", () => semanticSearch ? resetSemanticSearch() : runSearch());
  searchInput.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter") { e.preventDefault(); if (semanticSearch) runSemanticSearch(); else moveHit(e.shiftKey ? 1 : -1); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeSearch(); }
  });
  $("search-regex")?.addEventListener("click", () => {
    searchRegex = !searchRegex;
    $("search-regex").setAttribute("aria-pressed", String(searchRegex));
    searchBar.classList.toggle("regex", searchRegex);
    if (!semanticSearch) runSearch();
    searchInput.focus();
  });
  $("search-prev").addEventListener("click", () => moveHit(-1));
  $("search-next").addEventListener("click", () => moveHit(1));
  $("search-close").addEventListener("click", closeSearch);

  // ---------- zoom (CSS zoom on the stage keeps the game's pixel layout intact)
  function setZoom(z, { announce = true, persist = announce } = {}) {
    const wasBottom = !isBacklog();
    zoom = clampZoom(z);
    stage.style.zoom = String(zoom);
    syncClientRect();
    try { win.localStorage?.setItem(ZOOM_STORAGE_KEY, String(zoom)); } catch { /* storage unavailable */ }
    // v0.1.8 E: ui_state.json keeps the zoom next to the window geometry (merged by the backend).
    if (persist) { zoomTouched = true; softInvoke("save_ui_state", { state: { zoom } }); }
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
  // The saved ui_state.json zoom wins over localStorage, unless the player already zoomed meanwhile.
  softInvoke("get_ui_state", {}).then((saved) => {
    if (!zoomTouched && typeof saved?.zoom === "number" && Number.isFinite(saved.zoom)) setZoom(saved.zoom, { announce: false });
  });

  function focusInput() { if (!isTextSelected()) input.focus(); }
  function isTextSelected() { const sel = win.getSelection?.(); return !!sel && !sel.isCollapsed && viewport.contains(sel.anchorNode); }

  async function guarded(f) { try { return await f(); } catch (e) { toast(`エラー: ${e?.message ?? e}`, 10000); } }

  // ---------- opening games
  async function openGame(path, { confirmed = false } = {}) {
    if (openingGame || loading) return;
    openingGame = true;
    try {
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
    } finally {
      openingGame = false;
    }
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
    "lang-zh-cn": () => setLanguage("zh-CN"),
    "lang-zh-tw": () => setLanguage("zh-TW"),
    "lang-ko": () => setLanguage("ko"),
    title: () => confirmUi("タイトルへ戻りますか？") && guarded(() => ctrl.gotoTitle()),
    reload: () => confirmUi("ERBを再読込しますか？") && guarded(async () => { const { message } = await ctrl.reloadErb(); toast(message, 10000); }),
    reboot: () => confirmUi("ゲームを再起動しますか？") && guarded(() => { sound.stopAll(); return ctrl.rebootGame(); }),
    savelog: () => guarded(async () => { const r = await ctrl.outputLog(); toast(`ログを保存しました: ${r?.saved_path ?? ""}`); }),
    cliplog: () => guarded(() => showClipboardDialog({ doc, invoke, onError: (e) => toast(String(e)) })),
    config: () => guarded(() => showConfigDialog({
      doc,
      invoke,
      onSaved: (snap, reboot) => { if (reboot) sound.stopAll(); return ctrl.applySnapshot(snap); },
      onError: (e) => toast(String(e)),
      onOpenUpdate: () => actions.update(),
      onCopyDiagReport: async () => {
        try {
          const text = await invoke("export_diagnostic_report", {});
          if (win.navigator?.clipboard?.writeText) {
            await win.navigator.clipboard.writeText(text);
            toast("診断レポートをクリップボードにコピーしました", 4000);
          } else {
            toast("クリップボードへのコピーに失敗しました", 5000);
          }
        } catch (e) {
          toast(String(e), 8000);
        }
      },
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
    macro: () => showMacroDialog({ doc, macros, invokeAi: aiPanel.invokeAi, onError: (e) => toast(String(e)) }),
    llm: () => guarded(() => showLlmDialog({ doc, invoke, translateNames: (args, opts) => aiPanel.invokeAi("danbooru_translate_names", args, opts), subscribeDanbooru, subscribeCpuImage, onSaved: (config) => {
      aiPanel.onLlmConfigSaved(config);
      toast("LLM 接続設定を保存しました", 3000);
    }, onError: (e) => toast(String(e), 10000) })),
    "ai-drawer": () => aiPanel.toggleDrawer(),
    "ai-subtitle": () => guarded(aiPanel.toggleSubtitle),
    debug: () => ctrl.state.snapshot?.debug_mode && showDebugDialog({ doc, invoke, invokeAi: aiPanel.invokeAi, onError: (e) => toast(String(e)) }),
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
    listen("llm-stream", (e) => aiPanel.onAiStream(e.payload)).catch(() => {});
    listen("comfyui-progress", (e) => comfyPanel.onComfyProgress(e.payload)).catch(() => {});
    listen("updater-progress", (e) => { for (const fn of updaterProgressListeners) fn(e.payload); }).catch(() => {});
    listen("danbooru-progress", (e) => { for (const fn of danbooruProgressListeners) fn(e.payload); }).catch(() => {});
    listen("cpu-image-install-progress", (e) => { for (const fn of cpuImageProgressListeners) fn(e.payload); }).catch(() => {});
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
      if (action.type === "fill") {
        input.value = action.text;
        input.setSelectionRange(input.value.length, input.value.length);
        lastLength = input.value.length;
        ctrl.updateHostInput({ text_box: input.value });
      }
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
      if (ctrl.state.pending_async) return;
      ctrl.state.mesSkip = true;
      const p = ctrl.onEnter(input.value, { isComposing: false, mesSkip: true });
      if (p) { input.value = ""; lastLength = 0; p.catch(() => {}); }
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      const r = ctrl.state.history.movePrev(e.key === "ArrowUp" ? -1 : 1);
      if (r) {
        input.value = r.text;
        lastLength = input.value.length;
        ctrl.updateHostInput({ text_box: input.value });
        if (r.selectAll) input.select();
      }
    }
  });
  input.addEventListener("keyup", () => ctrl.state.mesSkip && (ctrl.state.mesSkip = false));

  // ---------- console mouse & wheel
  viewport.addEventListener("scroll", updateBacklogUi);
  viewportBox.addEventListener("contextmenu", (e) => e.preventDefault());
  // DOM button order differs from Win32 VK_*BUTTON. INPUTMOUSEKEY uses a
  // separate WinForms mask, while GETKEY/TRIGGERED poll virtual keys.
  const mouseKeys = [1, 4, 2, 5, 6];
  const heldMouseKeys = new Set();
  function releaseMouseKey(vk) {
    if (heldMouseKeys.delete(vk)) ctrl.updateHostInput({ vk, key_down: false });
  }
  function handleConsoleMouseDown(e) {
    const btnEl = e.target?.closest?.(".btn");
    const onButton = !!btnEl;
    const button = btnEl
      ? (btnEl.dataset?.btnIsInt === "1"
        ? { is_integer: true, input_int: Number(btnEl.dataset.btnInt) }
        : { is_integer: false, input_str: btnEl.dataset?.btnStr ?? "" })
      : null;
    const pos = viewportCoords(e);
    ctrl.updateHostInput({ mouse_x: pos.x, mouse_y: pos.y, client_width: pos.width, client_height: pos.height,
      is_active: doc.hasFocus?.() ?? true }, { immediate: true });
    const vk = mouseKeys[e.button];
    if (vk && ctrl.state.snapshot?.loaded && !heldMouseKeys.has(vk)) {
      heldMouseKeys.add(vk);
      ctrl.updateHostInput({ vk, key_down: true });
    }
    const r = ctrl.onConsoleMouseDown({ button: e.button, x: pos.x, y: pos.y }, { isBacklog: isBacklog(), onButton, button });
    if (r.snapToBottom) snapBottom();
    focusInput();
  }
  function handleConsoleWheel(e) {
    const pos = viewportCoords(e);
    if (ctrl.onConsoleWheel({ deltaY: e.deltaY, x: pos.x, y: pos.y })) e.preventDefault();
  }
  viewport.addEventListener("mousedown", handleConsoleMouseDown);
  viewportBox.addEventListener("wheel", (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    setZoom(stepZoom(zoom, e.deltaY < 0 ? 1 : -1));
  }, { passive: false, capture: true });
  viewport.addEventListener("wheel", handleConsoleWheel, { passive: false });
  const islandEl = $("html-island");
  if (islandEl) {
    islandEl.addEventListener("mousedown", handleConsoleMouseDown);
    islandEl.addEventListener("wheel", handleConsoleWheel, { passive: false });
  }
  win.addEventListener("mouseup", (e) => {
    releaseMouseKey(mouseKeys[e.button]);
    if (e.button === 2) ctrl.state.mesSkip = false;
  }, true);
  viewportBox.addEventListener("mousemove", (e) => {
    if (!ctrl.state.snapshot?.loaded) return;
    lastMouseClient = { x: e.clientX, y: e.clientY };
    const pos = viewportCoords(e);
    ctrl.updateHostInput({ mouse_x: pos.x, mouse_y: pos.y, client_width: pos.width, client_height: pos.height });
  });
  win.addEventListener("focus", () => ctrl.updateHostInput({ is_active: true }, { immediate: true }));
  win.addEventListener("blur", () => {
    heldMouseKeys.forEach(releaseMouseKey);
    ctrl.state.mesSkip = false;
    ctrl.updateHostInput({ is_active: false }, { immediate: true });
  });
  win.addEventListener("keydown", (e) => ctrl.updateHostInput({ vk: e.keyCode, key_down: true, mes_skip: !!ctrl.state.mesSkip }));
  win.addEventListener("keyup", (e) => ctrl.updateHostInput({ vk: e.keyCode, key_down: false }));
  win.addEventListener("resize", () => {
    syncClientRect();
    sendClientSize();
    render("state");
  });
  doc.addEventListener("keydown", (e) => {
    if (doc.querySelector(".modal-overlay")) return;
    if (e.key === "Escape" && aiPanel.handleEscape()) {
      e.preventDefault();
      return;
    }
    if (aiPanel.containsTarget(e.target) || (semanticSearch && searchBar.contains(e.target))) return;
    // Leave typing in any text field (game input, log search, config) alone.
    if (/^(INPUT|TEXTAREA|SELECT)$/.test(doc.activeElement?.tagName ?? "")) return;
    if (ctrl.onPrimitiveKey(e)) { e.preventDefault(); return; }
    if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key.length === 1 && ctrl.state.snapshot?.loaded) input.focus();
  });

  ctrl.init().then(() => macros.refresh().catch(() => {})).then(() => focusInput());
  return { ctrl, macros, actions, runAction };
}

// Auto-boot in a browser/WebView (skipped in Node tests: no `window`).
if (typeof window !== "undefined" && typeof document !== "undefined" && document.getElementById("console-viewport")) {
  bootDom();
}
