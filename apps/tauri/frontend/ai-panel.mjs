// ai-panel.mjs — AI drawer, live subtitle, choice filter, term explanation, story bookmarks, and LLM status chip.

import { showRemoteConfirmDialog, showLlmDialog } from "./dialogs.mjs";
import { renderCircuitBanner, renderErrorBanner, renderWarningBadges } from "./dialogs-llm.mjs";
import { currentLanguage } from "./i18n.mjs";
import {
  QUICK_FIX_FILTER_LABEL, createBadgeStore, createPatchControls, createSourceOpener, diagnosticKey,
  explanationPatchEdits, hasApplicableEdits, quickFixBadgeText, quickFixToPatchEdit, renderExplanation, renderQuickFixes,
} from "./diag-explain.mjs";
import { isLoopbackUrl, isUnsafeForAiAuto, nextRequestId, callWithRemoteConfirm } from "./ui.mjs";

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

function choiceFilterBlock(state) {
  if (!state.snapshot?.loaded) return "ゲームを開くと選択肢を絞り込めます。";
  if (state.busy) return "ゲームの処理が終わるまでお待ちください。";
  if (isUnsafeForAiAuto(state.pending, state.aiInputSensitive)) return "時間制限付き入力・待機中、またはマウス／キー入力待ちでは絞り込めません。";
  return "";
}

export function appendAiText(doc, parent, tag, text) {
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

export function renderSemanticHits(doc, output, data, result, selectHit) {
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

export function createAiPanel({
  doc, win, $, invoke, viewport, viewportBox, input, getState, plainLog, focusInput, toast, guarded,
  onOpenImageTab, onSnapshotChange, subscribeDanbooru,
}) {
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
  llmChip?.addEventListener("click", async () => {
    await refreshLlmStatus();
    toast(llmChip.title, 6000);
  });

  const drawer = $("ai-drawer");
  const selectionChip = $("ai-selection-chip");
  const tabButtons = [...drawer.querySelectorAll("[data-ai-tab]")];
  const aiRequests = new Map();
  const diagnosticControls = new WeakMap();
  const diagnosticRelated = new WeakMap();
  // v0.1.8 B: quick-fix badges (analyze_diagnostics_batch), the "クイック修正ありのみ" filter and patch apply.
  const currentEpoch = () => { const s = getState?.(); return s?.epoch ?? s?.snapshot?.epoch ?? null; };
  const badgeStore = createBadgeStore();
  const badgeEntries = new Map();
  const badgeQueue = new Map();
  let badgeFlushScheduled = false;
  let badgeFilterOn = false;
  let badgeFilterInstalled = false;
  let filterScheduled = false;
  const scheduleFilter = () => {
    if (filterScheduled) return;
    filterScheduled = true;
    Promise.resolve().then(() => { filterScheduled = false; applyBadgeFilter(); });
  };
  const openSourceLocation = createSourceOpener({ invoke, getEpoch: currentEpoch, toast });
  let selectedText = "";
  let chipText = "";
  let activeTab = "term";
  let aiConfig = null;
  let subtitleToggleVersion = 0;
  let configGeneration = 0;
  let liveSubtitle = false;
  let lastTranslatedLine = 0;
  let lastSubtitleAttempt = null;
  let aiSnapshot = null;
  let bookmarkRead = 0;
  // 構造化エラー・警告・サーキットブレーカーの表示領域 (index.html を変えずにドロワー先頭へ追加する)。
  let circuitPaused = false;
  let offline = false;
  let circuitFailures = 0;
  const noticeHost = doc.createElement("div");
  noticeHost.className = "ai-notices";
  const circuitHost = doc.createElement("div");
  const errorHost = doc.createElement("div");
  const warningHost = doc.createElement("div");
  warningHost.className = "llm-warning-badges";
  noticeHost.append(circuitHost, errorHost, warningHost);
  drawer.prepend(noticeHost);

  function openLlmSettings(section) {
    return guarded(() => showLlmDialog({
      doc, invoke, section, subscribeDanbooru,
      translateNames: (args, opts) => invokeAi("danbooru_translate_names", args, opts),
      onSaved: (config) => { panel.onLlmConfigSaved(config); toast("LLM 接続設定を保存しました", 3000); },
      onError: (e) => toast(String(e), 10000),
    }));
  }

  function drawCircuit() {
    renderCircuitBanner(doc, circuitHost, { paused: circuitPaused, offline, failures: circuitFailures }, resumeOnline);
  }

  async function resumeOnline() {
    if (circuitPaused) {
      try { await invoke("reset_llm_circuit", {}); }
      catch (e) { toast(String(e?.message ?? e)); return; }
    }
    circuitPaused = offline = false;
    circuitFailures = 0;
    lastSubtitleAttempt = null;
    drawCircuit();
    errorHost.replaceChildren();
    maybeTranslate();
  }

  function goOffline() {
    offline = true;
    cancelAi("subtitle");
    drawCircuit();
  }

  /** Shows the structured error banner of a failed outcome with its 1-click recovery buttons. */
  function showErrorBanner(result, retry, host = errorHost) {
    return renderErrorBanner(doc, host, result, {
      retry,
      open_llm_settings: () => openLlmSettings(),
      refresh_models: () => openLlmSettings("models"),
      switch_offline: goOffline,
      open_comfy_settings: () => openLlmSettings("comfyui"),
    });
  }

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

  async function runAi(channel, command, feature, args, options = {}) {
    const { output, automatic, onData, onError } = options;
    cancelAi(channel);
    const reqConfigGen = configGeneration;
    const startEpoch = currentEpoch();
    const request = { id: nextRequestId(feature ?? command), feature, output, abort: new AbortController(), epoch: startEpoch };
    aiRequests.set(channel, request);
    if (output) output.textContent = "";
    aiStatus("実行中");
    let statusMessage = "完了";
    try {
      const result = await invokeAi(command, args, { signal: request.abort.signal, id: request.id, automatic, request });
      if (request.abort.signal.aborted || reqConfigGen !== configGeneration) return;
      const nowEpoch = currentEpoch();
      const epochMismatch = (request.epoch != null && nowEpoch != null && request.epoch !== nowEpoch)
        || (result?.epoch != null && request.epoch != null && result.epoch !== request.epoch)
        || (result?.epoch != null && nowEpoch != null && result.epoch !== nowEpoch);
      if (!result || result.cancelled || epochMismatch) {
        statusMessage = "中断しました";
        if (output) output.textContent = statusMessage;
        return;
      }
      if (result.blocked_remote) throw new Error("ローカル限定設定により外部送信をブロックしました");
      if (result.needs_confirmation) throw new Error("字幕の外部送信には設定画面での許可が必要です");
      renderWarningBadges(doc, warningHost, result.warnings);
      if (typeof result.circuit_paused === "boolean" && result.circuit_paused !== circuitPaused) {
        circuitPaused = result.circuit_paused;
        if (circuitPaused) cancelAi("subtitle");
        drawCircuit();
      }
      if (!result.ok) {
        if (result.error_detail) {
          if (result.circuit_paused && channel === "subtitle") circuitFailures = Number(result.error_detail.message?.params?.[0]) || circuitFailures;
          const retry = () => runAi(channel, command, feature, args, options);
          const handled = onError?.(result.error_detail, result, (host) => showErrorBanner(result, retry, host));
          if (!handled) showErrorBanner(result, retry);
          if (circuitPaused) drawCircuit();
        }
        throw new Error(result.error ?? "AI リクエストに失敗しました");
      }
      errorHost.replaceChildren();
      onData?.(result.data, result);
      if (result.fallback_used) statusMessage = "完了（代替処理）";
      if (result.warnings?.length) statusMessage = statusMessage === "完了" ? "完了（警告あり）" : statusMessage;
    } catch (e) {
      if (request.abort.signal.aborted || reqConfigGen !== configGeneration) return;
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

  function openAiTab(tab = activeTab) {
    activeTab = tab;
    drawer.classList.remove("hidden");
    for (const button of tabButtons) {
      const key = button.dataset.aiTab;
      button.setAttribute("aria-pressed", String(tab === key));
      $("ai-" + key).hidden = tab !== key;
    }
    if (tab === "story") refreshBookmarks();
    if (tab === "image") onOpenImageTab?.();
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
    const state = getState();
    if (!liveSubtitle || circuitPaused || offline || !canAutoSubtitle(state, aiConfig) || aiRequests.has("subtitle")) return;
    const consoleState = state.console;
    const plainText = plainLog();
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
    const reason = choiceFilterBlock(getState());
    $("ai-choice-filter").disabled = !!reason;
    $("ai-choice-status").textContent = reason;
  }

  $("ai-choice-filter").addEventListener("click", () => {
    syncChoiceFilter();
    if (choiceFilterBlock(getState())) return;
    const goal = $("ai-choice-goal").value.trim();
    if (!goal) return;
    const output = $("ai-choice-results");
    return runAi("choices", "filter_choices", undefined, { goal }, {
      output,
      onData: (data) => renderChoiceMatches(doc, output, data, input, focusInput),
    });
  });

  function syncAiState() {
    const state = getState();
    syncChoiceFilter();
    if (choiceFilterBlock(state)) {
      cancelAi("choices");
      $("ai-choice-results").replaceChildren();
    }
    if (aiSnapshot !== state.snapshot) {
      aiSnapshot = state.snapshot;
      for (const channel of aiRequests.keys()) cancelAi(channel);
      onSnapshotChange?.(state);
      $("ai-choice-results").replaceChildren();
      lastTranslatedLine = 0;
      lastSubtitleAttempt = null;
      selectedText = "";
      chipText = "";
      $("ai-explain").disabled = $("ai-translate").disabled = true;
      $("ai-story-update").disabled = !state.snapshot?.loaded;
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
    const state = getState();
    selectionChip.classList.add("hidden");
    if (state.busy || isUnsafeForAiAuto(state.pending, state.aiInputSensitive)) return;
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
    const state = getState();
    selectionChip.classList.add("hidden");
    if (!chipText || isUnsafeForAiAuto(state.pending, state.aiInputSensitive)) return;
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

  /**
   * AI explanation + static-analysis controls of one diagnostic. `related` are the other diagnostics of
   * its same-cause group (`relatedDiagnostics`); they are explained in the same request.
   */
  function diagnosticAiControls(d, related = []) {
    diagnosticRelated.set(d, Array.isArray(related) ? related : []);
    if (diagnosticControls.has(d)) { scheduleFilter(); return diagnosticControls.get(d); }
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
    const warningsHost = make("div", "");
    warningsHost.className = "diag-ai-warnings llm-warning-badges";
    const feedback = make("p", "");
    feedback.setAttribute("role", "status");
    cancel.disabled = copy.disabled = card.hidden = true;
    card.className = "ai-diag-result";
    card.append(make("summary", "AI 解析 (推定)"), result, warningsHost, feedback, copy);
    // Static analysis (no LLM): loaded the first time it is expanded.
    const analysis = make("details", "");
    const analysisBody = make("div", "");
    analysis.className = "diag-analysis";
    analysis.append(make("summary", "静的解析とクイック修正"), analysisBody);
    let analysisLoaded = false;
    analysis.addEventListener("toggle", () => guarded(async () => {
      if (!analysis.open || analysisLoaded) return;
      analysisLoaded = true;
      analysisBody.replaceChildren(make("p", "解析中…"));
      let data = null;
      try {
        data = await invoke("analyze_diagnostic", { level: d.level, message: d.message, position: d.position ?? null });
      } catch {
        analysisBody.replaceChildren(make("p", "静的解析を利用できません"));
        return;
      }
      analysisBody.replaceChildren(...renderQuickFixes(doc, data, (text) => guarded(async () => {
        await win.navigator.clipboard.writeText(text);
        toast("置換後のテキストをコピーしました", 3000);
      }), (fix) => patchControls([quickFixToPatchEdit(fix.edit)], "quick_fix", fix.label || d.message).root));
    }));
    const badge = make("span", "");
    badge.className = "diag-qf-badge";
    badge.hidden = true;
    controls.append(badge, explain, cancel, card, analysis);
    controls.addEventListener("mousedown", keepInputFocus);
    const key = diagnosticKey(d);
    badgeEntries.delete(key);
    badgeEntries.set(key, { d, badge, controls });
    if (badgeEntries.size > 2000) badgeEntries.delete(badgeEntries.keys().next().value);
    badgeQueue.set(key, d);
    installBadgeFilter();
    scheduleBadges();
    scheduleFilter();
    let patch = "";
    explain.addEventListener("click", async () => {
      explain.disabled = copy.disabled = true;
      cancel.disabled = card.hidden = false;
      card.open = true;
      result.replaceChildren();
      warningsHost.replaceChildren();
      const related = diagnosticRelated.get(d) ?? [];
      await runAi(d, "explain_diagnostic", "explain_diagnostic", {
        level: d.level, message: d.message, position: d.position ?? null, ui_lang: currentLanguage(),
        ...(related.length ? { related } : {}),
      }, {
        output: feedback,
        onData: (data, outcome) => {
          feedback.textContent = "";
          const rendered = renderExplanation(doc, data, { preClass: "ai-result" });
          patch = rendered.patch;
          result.append(...rendered.nodes);
          if (hasApplicableEdits(data)) {
            result.append(patchControls(explanationPatchEdits(data), "llm_explanation", d.message).root);
          }
          renderWarningBadges(doc, warningsHost, outcome?.warnings);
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

  function patchControls(edits, origin, label) {
    return createPatchControls(doc, {
      invoke, getEpoch: currentEpoch, edits, origin, label, notify: (text) => toast(text, 3000),
      onChange: (result) => refreshQuickFixBadges(result?.source_revision),
    });
  }

  function scheduleBadges(delay = 0) {
    if (badgeFlushScheduled || !badgeQueue.size) return;
    badgeFlushScheduled = true;
    const run = () => { badgeFlushScheduled = false; flushBadges(); };
    if (win?.setTimeout) win.setTimeout(run, delay);
    else Promise.resolve().then(run);
  }

  /** Requests badge counts for queued diagnostics; skipped items are re-requested on a later tick. */
  async function flushBadges() {
    const epoch = currentEpoch();
    if (epoch == null || !badgeQueue.size) return;
    const items = [...badgeQueue].slice(0, 500).map(([key, d]) => ({
      key, level: String(d.level ?? ""), message: String(d.message ?? ""), position: d.position ?? null,
    }));
    let result;
    try { result = await invoke("analyze_diagnostics_batch", { request: { epoch, items } }); }
    catch { return; /* badges are optional (older backend / stale epoch) */ }
    if (result?.epoch != null && result.epoch !== currentEpoch()) return;
    for (const entry of badgeStore.accept(result)) {
      badgeQueue.delete(entry.key);
      const target = badgeEntries.get(entry.key);
      if (!target) continue;
      const count = Number(entry.quick_fix_count) || 0;
      target.badge.textContent = count > 0 ? quickFixBadgeText(count) : "";
      target.badge.hidden = count === 0;
      target.controls.dataset.quickFixes = String(count);
    }
    applyBadgeFilter();
    if (result?.truncated) scheduleBadges(50);
  }

  /** After apply / undo: counts of older revisions are stale, so every badge is requested again. */
  function refreshQuickFixBadges(revision) {
    if (revision != null) badgeStore.invalidate(revision);
    for (const [key, { d }] of badgeEntries) badgeQueue.set(key, d);
    scheduleBadges();
  }

  function installBadgeFilter() {
    if (badgeFilterInstalled) return;
    const title = $("diag-title");
    if (!title?.parentNode) return;
    badgeFilterInstalled = true;
    const label = doc.createElement("label");
    label.className = "diag-qf-filter";
    const box = doc.createElement("input");
    box.type = "checkbox";
    const text = doc.createElement("span");
    text.textContent = QUICK_FIX_FILTER_LABEL;
    label.append(box, text);
    box.addEventListener("change", () => { badgeFilterOn = !!box.checked; applyBadgeFilter(); });
    if (title.after) title.after(label);
    else title.parentNode.append(label);
  }

  /** Hides diagnostic rows without quick fixes while the filter is on (rows with unknown counts stay). */
  function applyBadgeFilter() {
    for (const { controls } of badgeEntries.values()) {
      let row = controls.parentNode;
      while (row && !String(row.className ?? "").split(/\s+/).includes("diag-item")) row = row.parentNode;
      if (!row) continue;
      const count = controls.dataset.quickFixes;
      row.hidden = badgeFilterOn && count !== undefined && Number(count) === 0;
    }
  }

  syncChoiceFilter();

  const panel = {
    invokeAi,
    cancelAi,
    runAi,
    onAiStream,
    syncAiState,
    syncStatusForSnapshot(snap) {
      const statusDir = snap.loaded ? (snap.game_dir ?? "") : null;
      if (statusDir !== llmStatusDir) { llmStatusDir = statusDir; refreshLlmStatus(statusDir != null); }
    },
    refreshBookmarks,
    toggleSubtitle,
    toggleDrawer() {
      if (drawer.classList.contains("hidden")) openAiTab();
      else drawer.classList.add("hidden");
    },
    /**
     * New LLM settings: forget the circuit breaker's failure streak (the old endpoint's failures say
     * nothing about the new one) and the stale error banner. The manual offline switch is kept.
     * Returns a promise that settles once the backend circuit has been reset (errors are ignored).
     */
    onLlmConfigSaved(config) {
      ++subtitleToggleVersion;
      ++configGeneration;
      for (const channel of [...aiRequests.keys()]) cancelAi(channel);
      aiConfig = config;
      lastSubtitleAttempt = null;
      circuitPaused = false;
      circuitFailures = 0;
      errorHost.replaceChildren();
      drawCircuit();
      let reset;
      try { reset = Promise.resolve(invoke?.("reset_llm_circuit", {})); }
      catch (e) { reset = Promise.reject(e); }
      const done = reset.catch(() => { /* no backend handler (tests / older builds): nothing to reset */ });
      syncAiState();
      refreshLlmStatus();
      return done;
    },
    cancelBeforeInput() {
      cancelAi("subtitle");
      for (const [channel, request] of aiRequests) {
        if (request.confirming) cancelAi(channel);
      }
      selectionChip.classList.add("hidden");
    },
    diagnosticAiControls,
    /** v0.1.8 B: opens `file:line` in the external editor (app.mjs click delegation). */
    openSourceLocation,
    refreshQuickFixBadges,
    /** Re-applies the "クイック修正ありのみ" filter after the diagnostics list was rebuilt. */
    applyQuickFixFilter: () => applyBadgeFilter(),
    isChannelRequestActive(channel, requestId) {
      const request = aiRequests.get(channel);
      return !!request && request.id === requestId && !request.abort.signal.aborted;
    },
    handleEscape() {
      if (drawer.contains(doc.activeElement)) {
        drawer.classList.add("hidden");
        return true;
      }
      if (!selectionChip.classList.contains("hidden")) {
        selectionChip.classList.add("hidden");
        return true;
      }
      return false;
    },
    containsTarget(target) {
      return drawer.contains(target) || target === selectionChip;
    },
    /** Circuit-breaker / offline state of background requests (for tests and the status bar). */
    llmPauseState() {
      return { circuitPaused, offline, failures: circuitFailures };
    },
    resumeOnline,
    showErrorBanner,
  };
  return panel;
}
