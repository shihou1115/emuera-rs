// dialogs-updater.mjs — Manual updater headless model and UpdateDialog UI.

import { el, openModal } from "./dialogs-modal.mjs";

function formatBytes(bytes) {
  if (!Number.isFinite(bytes) || bytes < 0) return "";
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KiB`;
  return `${bytes} B`;
}

function recordError(model, error, action) {
  const message = String(error?.message ?? error);
  const marker = "[retryable] ";
  model.retryAction = message.startsWith(marker) ? action : null;
  model.error = model.retryAction ? message.slice(marker.length) : message;
}

export function createUpdateModel(invoke, currentVersion = "") {
  const m = {
    status: "idle",
    currentVersion: String(currentVersion ?? ""),
    result: null,
    progress: null,
    error: null,
    retryAction: null,
    busy: false,
    locked: false,
    onProgress(ev) {
      if (!ev) return;
      m.progress = ev;
      if (ev.stage === "applying" || ev.stage === "restarting") {
        m.locked = true;
      }
      if (ev.stage === "restarting") {
        m.status = "restarting";
      }
    },
    async check() {
      if (m.busy) return m.result;
      m.busy = true;
      m.locked = false;
      m.error = null;
      m.retryAction = null;
      m.progress = null;
      m.result = null;
      m.status = "checking";
      try {
        const res = await invoke("check_for_updates", {});
        m.result = res;
        if (res?.current_version) m.currentVersion = res.current_version;
        m.status = res?.update_available ? "available" : "up_to_date";
        return res;
      } catch (e) {
        m.status = "error";
        recordError(m, e, "check");
        throw e;
      } finally {
        m.busy = false;
      }
    },
    async apply() {
      if (!m.result?.update_available || !m.result?.can_self_update) {
        throw new Error("適用可能なアップデートがありません");
      }
      if (m.busy) return null;
      m.busy = true;
      m.locked = false;
      m.error = null;
      m.retryAction = null;
      m.progress = null;
      m.status = "applying";
      try {
        const res = await invoke("apply_update", { tag_name: m.result.tag_name });
        m.locked = false;
        m.status = res?.restarting ? "restarting" : "applied";
        m.appliedVersion = res?.updated_version;
        return res;
      } catch (e) {
        m.locked = false;
        m.status = "error";
        recordError(m, e, "apply");
        throw e;
      } finally {
        m.busy = false;
      }
    },
    async cancel() {
      return invoke("cancel_update", {});
    },
    async openReleasePage() {
      if (!m.result?.release_url) return;
      return invoke("open_release_page", { url: m.result.release_url });
    },
  };
  return m;
}

export function showUpdateDialog({
  doc, invoke, currentVersion = "", gameLoaded = false, subscribeProgress, onError,
}) {
  const model = createUpdateModel(invoke, currentVersion);
  let unsub = null;
  const m = openModal(doc, "アップデートを確認", {
    wide: true,
    canClose: () => !model.locked,
    onClose: () => {
      unsub?.();
      unsub = null;
      if (model.busy && !model.locked) {
        model.cancel().catch(() => {});
      }
    },
  });

  const curVerEl = el(doc, "span", { id: "upd-current-version" });
  const checkBtn = el(doc, "button", { type: "button", id: "upd-check", text: "更新を確認" });
  const statusEl = el(doc, "p", { id: "upd-status", class: "upd-status", role: "status" });
  const metaEl = el(doc, "div", { id: "upd-meta", class: "upd-meta" });
  const notesEl = el(doc, "pre", { id: "upd-notes", class: "upd-notes" });
  const gameWarnEl = el(doc, "p", {
    id: "upd-game-warn",
    class: "upd-warn",
    text: "※ アップデートを実行すると Emuera が再起動します。プレイ中のゲームは先にセーブしてください。",
  });
  const blockEl = el(doc, "p", { id: "upd-block-reason", class: "upd-block" });
  const detailsEl = el(doc, "div", { id: "upd-details", class: "upd-details" }, metaEl, notesEl, gameWarnEl, blockEl);

  const progressText = el(doc, "div", { id: "upd-progress-text", class: "upd-meta" });
  const progressBar = el(doc, "div", { id: "upd-progress-bar", class: "upd-progress-bar" });
  const progressWrap = el(doc, "div", { id: "upd-progress-wrap", class: "upd-progress-wrap" },
    progressText,
    el(doc, "div", { class: "upd-progress-track" }, progressBar),
  );

  const openReleaseBtn = el(doc, "button", { type: "button", id: "upd-open-release", text: "リリースページを開く" });
  const cancelBtn = el(doc, "button", { type: "button", id: "upd-cancel", text: "中断" });
  const closeBtn = el(doc, "button", { type: "button", id: "upd-close", text: "閉じる", onclick: m.close });
  const retryBtn = el(doc, "button", { type: "button", id: "upd-retry", class: "primary", text: "再試行" });
  const applyBtn = el(doc, "button", { type: "button", id: "upd-apply", class: "primary", text: "アップデートを実行" });

  const renderState = () => {
    const r = model.result;
    curVerEl.textContent = `現在のバージョン: ${model.currentVersion ? `v${model.currentVersion}` : "確認前"}`;
    retryBtn.hidden = !model.retryAction;
    checkBtn.hidden = Boolean(model.retryAction);
    checkBtn.disabled = model.busy;

    switch (model.status) {
      case "idle":
        statusEl.textContent = "「更新を確認」ボタンを押すと GitHub Releases の最新バージョンを確認します。（自動更新は行いません）";
        break;
      case "checking":
        statusEl.textContent = "GitHub Releases を確認中…";
        break;
      case "up_to_date":
        statusEl.textContent = r
          ? `お使いのバージョン (v${r.current_version}) は最新です。`
          : "アップデートを適用しました。手動で再起動してください。";
        break;
      case "available":
        statusEl.textContent = r.can_self_update
          ? `新しいバージョン v${r.latest_version} が利用可能です。アップデートを実行しますか？`
          : `新しいバージョン v${r.latest_version} が利用可能です。リリースページからダウンロードしてください。`;
        break;
      case "applying":
        statusEl.textContent = model.progress?.message || "アップデートを適用中…";
        break;
      case "applied":
        statusEl.textContent = `v${model.appliedVersion} を適用しました。Emuera を手動で再起動してください。`;
        break;
      case "restarting":
        statusEl.textContent = "アップデートを適用しました。新しいバージョンを再起動しています…";
        break;
      case "error":
        statusEl.textContent = `エラー: ${model.error ?? "不明なエラー"}`;
        break;
    }

    detailsEl.hidden = !r;
    if (r) {
      const parts = [`最新バージョン: ${r.tag_name}`];
      if (r.published_at) parts.push(`公開日: ${r.published_at.slice(0, 10)}`);
      if (r.asset_name) {
        const size = r.asset_size != null ? formatBytes(r.asset_size) : "";
        parts.push(size ? `${r.asset_name} (${size})` : r.asset_name);
      }
      // A manual download needs the whole checksum to verify against.
      if (r.expected_sha256) {
        parts.push(r.can_self_update ? `SHA-256: ${r.expected_sha256.slice(0, 16)}…` : `SHA-256: ${r.expected_sha256}`);
      }
      metaEl.textContent = parts.join(" / ");
      notesEl.textContent = r.release_notes || "リリースノートはありません。";
      gameWarnEl.hidden = !(r.update_available && r.can_self_update && gameLoaded);
      blockEl.hidden = !(r.update_available && !r.can_self_update);
      blockEl.textContent = r.self_update_block_reason ?? "";
    }

    const showProgress = model.status === "applying" || model.status === "restarting";
    progressWrap.hidden = !showProgress;
    if (showProgress) {
      const ev = model.progress;
      let label = ev?.message ?? "準備中…";
      let pct = 0;
      if (ev?.stage === "downloading" && ev.total_bytes > 0) {
        pct = Math.min(100, Math.round((ev.downloaded_bytes / ev.total_bytes) * 100));
        label += ` (${formatBytes(ev.downloaded_bytes)} / ${formatBytes(ev.total_bytes)}, ${pct}%)`;
      } else if (ev?.stage === "downloading") {
        // Unknown total: show the bytes so far, or nothing rather than "()".
        const done = formatBytes(ev.downloaded_bytes);
        if (done) label += ` (${done})`;
      } else if (ev?.stage === "verifying" || ev?.stage === "verified") pct = 100;
      else if (ev?.stage === "extracting") pct = 100;
      else if (ev?.stage === "applying" || ev?.stage === "restarting") pct = 100;
      progressText.textContent = label;
      progressBar.style.width = `${pct}%`;
    }

    openReleaseBtn.hidden = !r?.release_url;
    cancelBtn.hidden = !(model.busy && !model.locked);
    closeBtn.disabled = model.locked;
    const headX = m.box.children?.[0]?.children?.[1];
    if (headX) headX.disabled = model.locked;
    closeBtn.textContent = r?.update_available && !model.busy ? "今はしない" : "閉じる";
    applyBtn.hidden = !r?.update_available || model.status !== "available";
    applyBtn.disabled = !(r?.can_self_update && !model.busy);
  };

  if (subscribeProgress) {
    unsub = subscribeProgress((ev) => {
      model.onProgress(ev);
      renderState();
    });
  }

  const run = async (action) => {
    const pending = model[action]();
    renderState();
    try {
      await pending;
    } catch {
      onError?.(new Error(model.error));
    } finally {
      renderState();
    }
  };
  checkBtn.addEventListener("click", () => run("check"));
  applyBtn.addEventListener("click", () => run("apply"));
  retryBtn.addEventListener("click", () => model.retryAction && run(model.retryAction));

  cancelBtn.addEventListener("click", () => {
    model.cancel().catch(() => {});
  });

  openReleaseBtn.addEventListener("click", () => {
    model.openReleasePage().catch((e) => onError?.(e));
  });

  m.body.append(
    el(doc, "div", { class: "upd-head-row" }, curVerEl, checkBtn),
    statusEl,
    detailsEl,
    progressWrap,
  );
  m.foot.append(
    openReleaseBtn,
    el(doc, "span", { class: "spacer" }),
    cancelBtn,
    closeBtn,
    applyBtn,
    retryBtn,
  );
  renderState();
  checkBtn.focus?.();
  return { model, modal: m };
}
