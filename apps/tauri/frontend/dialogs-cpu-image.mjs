// dialogs-cpu-image.mjs — settings of the CPU image engine: install with licence consent, quality, threads, idle stop.

import { el } from "./dialogs-modal.mjs";

const POLL_MS = 2000;
const LICENSE_URL = "https://huggingface.co/circlestone-labs/Anima/blob/main/LICENSE.md";

export function formatInstallSize(bytes) {
  const n = Number(bytes) || 0;
  return n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.max(n > 0 ? 1 : 0, Math.round(n / 1e6))} MB`;
}

export function cpuInstallProgressText(p) {
  switch (p?.stage) {
    case "downloading": return `ダウンロード中… ${formatInstallSize(p.downloaded_bytes)} / ${formatInstallSize(p.total_bytes)}`;
    case "verifying": return `ファイルを確認中…（${p.file}）`;
    case "extracting": return "エンジンを展開中…";
    case "done": return "導入が完了しました";
    default: return "";
  }
}

/** The CPU engine's part of the image generation settings. `bind` ties an input to a config field. */
export function createCpuImageBox({ doc, invoke, subscribe, onError, bind }) {
  let status = null;
  let own = false; // This dialog started the running install.
  let removing = false;
  let confirmRemove = false;
  let disposed = false;
  let unsubscribe = null;
  let timer = null;

  const statusLine = el(doc, "div", { id: "cpu-image-status", class: "cfg-meta", role: "status" });
  const consent = el(doc, "input", { type: "checkbox", id: "cpu-image-consent" });
  const install = el(doc, "button", { type: "button", id: "cpu-image-install", text: "エンジンを導入" });
  const cancel = el(doc, "button", { type: "button", id: "cpu-image-cancel", text: "中止" });
  const remove = el(doc, "button", { type: "button", id: "cpu-image-remove", text: "エンジンとモデルを削除" });
  const bar = el(doc, "progress", { id: "cpu-image-progress", class: "ai-image-progress", max: "100", value: "0" });
  const note = el(doc, "div", { id: "cpu-image-note", class: "cfg-meta", role: "status" });
  const quality = el(doc, "select", { id: "cpu-image-quality" },
    el(doc, "option", { value: "fast", text: "速い（512×512・3 ステップ）" }),
    el(doc, "option", { value: "standard", text: "標準（512×512・4 ステップ）" }),
    el(doc, "option", { value: "high", text: "高画質（832×1216・標準の 3 倍ほどの時間）" }));
  const threads = el(doc, "input", { type: "number", id: "cpu-image-threads", min: "0", max: "256" });
  const idle = el(doc, "input", { type: "number", id: "cpu-image-idle", min: "0", max: "1440" });
  bind(quality, "cpu.quality");
  bind(threads, "cpu.threads");
  bind(idle, "cpu.idle_minutes");

  const consentBox = el(doc, "div", {},
    el(doc, "p", { class: "llm-caution", text: "画像モデル Anima は非商用利用に限るライセンスです。導入する前に内容を確認してください。" }),
    el(doc, "div", { class: "cfg-meta", text: LICENSE_URL }),
    el(doc, "label", { class: "row" }, consent, "ライセンスを確認し、同意してダウンロードする"));

  const describe = () => {
    if (!status) return "状態を確認中…";
    if (!status.supported) return "この OS / CPU では使えません。ComfyUI を選んでください。";
    if (status.installing) return "導入中です。この画面を閉じても続きます。";
    if (status.installed) return status.running ? "導入済み（起動中）" : "導入済み（使うときに自動で起動します）";
    return `未導入（ダウンロード ${formatInstallSize(status.missing_bytes)}）`;
  };

  const render = () => {
    const usable = !!status?.supported;
    const installing = !!status?.installing;
    const installed = !!status?.installed;
    statusLine.textContent = status?.dir && usable ? `${describe()} — ${status.dir}` : describe();
    consentBox.hidden = !usable || installed || installing;
    install.hidden = !usable || installed || installing;
    install.disabled = !consent.checked || removing;
    cancel.hidden = !installing;
    bar.hidden = !installing;
    remove.hidden = !usable || installing || !status.has_files;
    remove.disabled = removing;
    remove.textContent = confirmRemove ? "もう一度押すと削除します" : "エンジンとモデルを削除";
  };

  const refresh = async () => {
    try {
      const next = await invoke("cpu_image_status", {});
      if (disposed) return;
      status = next;
      render();
    } catch (e) {
      if (!disposed) statusLine.textContent = String(e?.message ?? e);
      return;
    }
    // An install started before this dialog opened reports its end only through the status.
    if (status?.installing && !own && timer === null) {
      timer = setTimeout(() => { timer = null; if (!disposed) refresh(); }, POLL_MS);
      timer.unref?.();
    }
  };

  const showProgress = (p) => {
    if (disposed || !status?.installing) return;
    note.textContent = cpuInstallProgressText(p);
    if (p?.total_bytes > 0) bar.value = Math.min(100, (p.downloaded_bytes / p.total_bytes) * 100);
  };
  unsubscribe = subscribe?.(showProgress) ?? null;

  consent.addEventListener("change", render);
  install.addEventListener("click", async () => {
    if (own || removing || !consent.checked) return;
    own = true;
    confirmRemove = false;
    status = { ...status, installing: true };
    note.textContent = "開始しています…";
    bar.value = 0;
    cancel.disabled = false;
    render();
    let text = "";
    try {
      const done = await invoke("cpu_image_install", { accept_license: true });
      text = done ? "導入が完了しました" : "導入を中止しました。次は続きから再開します";
    } catch (e) {
      text = String(e?.message ?? e);
      onError?.(e);
    }
    own = false;
    if (disposed) return;
    await refresh();
    note.textContent = text;
  });
  cancel.addEventListener("click", async () => {
    cancel.disabled = true;
    try { await invoke("cpu_image_cancel_install", {}); } catch (e) { cancel.disabled = false; onError?.(e); }
  });
  remove.addEventListener("click", async () => {
    if (removing) return;
    if (!confirmRemove) {
      confirmRemove = true;
      render();
      return;
    }
    confirmRemove = false;
    removing = true;
    render();
    let text = "削除しました";
    try {
      status = await invoke("cpu_image_remove", {});
      consent.checked = false;
    } catch (e) {
      text = String(e?.message ?? e);
      onError?.(e);
    }
    removing = false;
    if (disposed) return;
    await refresh();
    note.textContent = text;
  });

  const row = (id, label, meta, control) => el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: id, class: "cfg-label", text: label }),
      el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: meta }))),
    el(doc, "div", { class: "cfg-control" }, control));
  const element = el(doc, "div", { id: "cpu-image-box" },
    statusLine, consentBox,
    el(doc, "div", { class: "row" }, install, cancel, remove),
    bar, note,
    row("cpu-image-quality", "画質", "自動挿絵は常に「速い」で描きます", quality),
    row("cpu-image-threads", "スレッド数（0〜256）", "0 = すべてのコアを低い優先度で使用", threads),
    row("cpu-image-idle", "自動停止までの時間（0〜1440 分）", "使わない間はエンジンを止めてメモリを空けます（0 = 描き終えたらすぐ停止）", idle),
    el(doc, "p", { class: "llm-caution", text: "※ GPU は不要です。生成中は 2〜3 GB ほどのメモリと CPU を使います。画像はこの PC の中だけで作られ、外部へ送信しません。" }));
  render();
  refresh();

  return {
    element,
    tracked: [quality, threads, idle],
    sync(cpu) {
      quality.value = cpu?.quality ?? "standard";
      threads.value = cpu?.threads ?? 0;
      idle.value = cpu?.idle_minutes ?? 10;
    },
    dispose() {
      disposed = true;
      unsubscribe?.();
      unsubscribe = null;
      if (timer !== null) clearTimeout(timer);
    },
  };
}
