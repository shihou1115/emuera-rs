// dialogs-comfyui.mjs — ComfyUI config schema/validation, Danbooru bulk lookup, and ComfyUI settings UI.

import { isLoopbackUrl } from "./ui.mjs";
import { createCpuImageBox } from "./dialogs-cpu-image.mjs";
import { el, fillPicker, listPicker } from "./dialogs-modal.mjs";

export function isLlmEndpoint(raw) {
  try {
    return ["http:", "https:"].includes(new URL(raw).protocol);
  } catch {
    return false;
  }
}

export const DEFAULT_COMFYUI_CONFIG = {
  enabled: false,
  base_url: "http://127.0.0.1:8188",
  api_key: "",
  timeout_secs: 180,
  workflow_json: "",
  loader_mode: "checkpoint",
  checkpoint: "",
  unet_name: "",
  unet_weight_dtype: "default",
  clip_name: "",
  clip_name2: "",
  clip_type: "",
  vae_name: "",
  latent_type: "standard",
  sampler_name: "euler",
  scheduler: "normal",
  default_negative: "lowres, bad anatomy, bad hands, text, error, watermark, blurry",
  style_prefix: "",
  prompt_style: "auto",
  light_prompt: false,
  light_dictionary: "",
  width: 768,
  height: 1024,
  steps: 20,
  cfg: 7.0,
  free_vram_after: false,
  remote_policy: "local_only",
  loras: [],
  saved_presets: [],
  temp_max_files: 0,
  temp_max_mb: 0,
  engine: null,
  cpu: { quality: "standard", threads: 0, idle_minutes: 10 },
};

/** `engine` is null in settings saved before the CPU engine existed; those draw with ComfyUI. */
export function usesCpuImage(comfyui) {
  return comfyui?.engine === "cpu";
}

/** Engine to preselect: whoever has not set up ComfyUI starts with the CPU engine. */
export function preferredImageEngine(comfyui) {
  if (comfyui?.engine) return comfyui.engine;
  const c = comfyui ?? {};
  const configured = c.enabled || c.checkpoint || c.unet_name || c.workflow_json || c.saved_presets?.length;
  return configured ? "comfyui" : "cpu";
}

function intInRange(raw, min, max) {
  const s = String(raw ?? "").trim();
  const n = Number(s);
  return s !== "" && Number.isInteger(n) && n >= min && n <= max ? n : null;
}

const DEFAULT_SINGLE_CLIP_TYPES = [
  "stable_diffusion", "stable_cascade", "sd3", "stable_audio", "mochi",
  "ltxv", "pixart", "cosmos", "lumina2", "wan", "hidream", "chroma",
  "ace", "omnigen2", "qwen_image", "hunyuan_image",
];

const DEFAULT_DUAL_CLIP_TYPES = [
  "sdxl", "sd3", "flux", "hunyuan_video", "hidream", "hunyuan_image", "hunyuan_video_15",
];

export const EMPTY_COMFY_CATALOG = {
  checkpoints: [], unets: [], unet_weight_dtypes: [], clips: [],
  clip_types: [], dual_clip_types: [], vaes: [], samplers: [], schedulers: [], loras: [],
};

export function applyComfyField(target, key, raw) {
  switch (key) {
    case "enabled":
    case "light_prompt":
    case "free_vram_after":
      target[key] = !!raw;
      return true;
    case "engine":
      if (!["comfyui", "cpu"].includes(raw)) return false;
      target.engine = raw;
      return true;
    case "cpu.quality":
      if (!["fast", "standard", "high"].includes(raw)) return false;
      target.cpu = { ...DEFAULT_COMFYUI_CONFIG.cpu, ...target.cpu, quality: raw };
      return true;
    case "cpu.threads":
    case "cpu.idle_minutes": {
      const n = intInRange(raw, 0, key === "cpu.threads" ? 256 : 1440);
      if (n === null) return false;
      target.cpu = { ...DEFAULT_COMFYUI_CONFIG.cpu, ...target.cpu, [key.slice(4)]: n };
      return true;
    }
    case "remote_policy":
      if (!["local_only", "confirm_remote", "allow_remote"].includes(raw)) return false;
      target.remote_policy = raw;
      return true;
    case "loader_mode":
      if (!["checkpoint", "unet"].includes(raw)) return false;
      target.loader_mode = raw;
      return true;
    case "unet_weight_dtype":
      if (!["default", "fp8_e4m3fn", "fp8_e4m3fn_fast", "fp8_e5m2"].includes(raw)) return false;
      target.unet_weight_dtype = raw;
      return true;
    case "latent_type":
      if (!["standard", "sd3"].includes(raw)) return false;
      target.latent_type = raw;
      return true;
    case "light_dictionary":
      if (typeof raw !== "string" || raw.length > 16000) return false;
      target.light_dictionary = raw;
      return true;
    case "prompt_style":
      if (!["auto", "tags", "mixed", "natural"].includes(raw)) return false;
      target.prompt_style = raw;
      return true;
    case "base_url": {
      const v = String(raw ?? "").trim();
      if (!isLlmEndpoint(v)) return false;
      target.base_url = v;
      return true;
    }
    case "api_key":
    case "checkpoint":
    case "unet_name":
    case "clip_name":
    case "clip_name2":
    case "clip_type":
    case "vae_name":
    case "sampler_name":
    case "scheduler":
    case "style_prefix":
    case "default_negative":
      target[key] = String(raw ?? "");
      return true;
    case "width":
    case "height": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 64 || n > 4096) return false;
      target[key] = n;
      return true;
    }
    case "steps": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 1 || n > 150) return false;
      target.steps = n;
      return true;
    }
    case "cfg": {
      const s = String(raw ?? "").trim();
      if (s === "") return false;
      const n = Number(s);
      if (!Number.isFinite(n) || n < 0 || n > 30) return false;
      target.cfg = n;
      return true;
    }
    case "timeout_secs": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 5 || n > 600) return false;
      target.timeout_secs = n;
      return true;
    }
    case "temp_max_files": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 0 || n > 10000) return false;
      target.temp_max_files = n;
      return true;
    }
    case "temp_max_mb": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 0 || n > 100000) return false;
      target.temp_max_mb = n;
      return true;
    }
    case "loras": {
      if (!Array.isArray(raw) || raw.length > 4) return false;
      const normalized = [];
      for (const item of raw) {
        if (!item || typeof item !== "object") return false;
        const sm = Number(item.strength_model ?? 1);
        const sc = Number(item.strength_clip ?? 1);
        if (!Number.isFinite(sm) || sm < -5 || sm > 5) return false;
        if (!Number.isFinite(sc) || sc < -5 || sc > 5) return false;
        normalized.push({
          name: String(item.name ?? ""),
          strength_model: sm,
          strength_clip: sc,
          enabled: item.enabled !== false,
        });
      }
      target.loras = normalized;
      return true;
    }
    case "workflow_json": {
      const s = String(raw ?? "");
      if (s.trim() === "") {
        target.workflow_json = "";
        return true;
      }
      try {
        const substituted = s.replace(/\{\{(?:seed|width|height|steps|cfg)\}\}/g, "1");
        const parsed = JSON.parse(substituted);
        if (!parsed || Array.isArray(parsed) || typeof parsed !== "object") return false;
        target.workflow_json = s;
        return true;
      } catch {
        return false;
      }
    }
    default:
      return false;
  }
}

/** Bulk Danbooru lookup of the loaded game's character CSV names; runs only when the player presses the button. */
export function danbooruSection(doc, invoke, subscribe, onError, translateNames) {
  const summary = el(doc, "div", { id: "danbooru-summary", class: "cfg-meta" });
  const retry = el(doc, "input", { type: "checkbox", id: "danbooru-retry" });
  const useLlm = el(doc, "input", { type: "checkbox", id: "danbooru-use-llm" });
  useLlm.checked = !!translateNames;
  useLlm.disabled = !translateNames;
  let cancelled = false;
  let disposed = false;
  let running = false;
  let activeUnsub = null;
  let translateAbort = null;
  const start = el(doc, "button", { type: "button", id: "danbooru-prefetch-btn", text: "遊んでいるバリアントのキャラを一括取得" });
  const cancel = el(doc, "button", { type: "button", id: "danbooru-cancel-btn", text: "中止" });
  const progress = el(doc, "div", { id: "danbooru-progress", class: "danbooru-progress", role: "status" });
  cancel.disabled = true;
  const describe = (s) => {
    if (!s?.loaded) return "ゲームを読み込むと、そのバリアントのキャラ CSV の名前をまとめて検索できます。";
    if (!s.names) return `${s.variant}: キャラ CSV に名前がありません。`;
    return `${s.variant}: キャラ ${s.names} 人のうち 対応済み ${s.resolved} / 該当なし ${s.unresolved} / 未検索 ${Math.max(0, s.names - s.resolved - s.unresolved)}・英訳済み ${s.translated ?? 0}（辞書のキャラ ${s.cached_characters} 件）`;
  };
  const refresh = async () => {
    if (disposed) return;
    try {
      const s = await invoke("danbooru_dict_summary", {});
      if (disposed) return;
      summary.textContent = describe(s);
      start.disabled = !s?.loaded || !s.names || s.running;
      cancel.disabled = !s?.running;
    } catch (e) {
      if (!disposed) summary.textContent = String(e?.message ?? e);
    }
  };
  const show = (p) => {
    if (!p || disposed) return;
    const counts = `対応 ${p.resolved} / 該当なし ${p.unresolved} / スキップ ${p.skipped}${p.errors ? ` / エラー ${p.errors}` : ""}`;
    if (p.finished) {
      const head = p.cancelled ? "中止しました" : p.errors && p.done < p.total ? "通信エラーが続いたため止めました" : "完了しました";
      progress.textContent = `${head}（${p.done}/${p.total}）${counts}${p.last_error ? ` — ${p.last_error}` : ""}`;
    } else {
      progress.textContent = `取得中 ${p.done}/${p.total}${p.current ? `「${p.current}」` : ""} — ${counts}`;
    }
  };
  // LLM translation in batches; stops on failure (the Danbooru search still runs with the Japanese names).
  const translateAll = async (signal) => {
    let done = 0;
    let prevRemaining = Infinity;
    for (;;) {
      if (cancelled || disposed) return "英訳を中止しました";
      progress.textContent = `LLM で名前を英訳中…（${done} 人済み）`;
      const result = await translateNames({ names: null, retranslate: false }, { signal });
      if (cancelled || disposed) return "英訳を中止しました";
      if (!result?.ok) {
        return `英訳できませんでした（${result?.error ?? (result?.needs_confirmation || result?.blocked_remote ? "外部送信が許可されていません" : "不明なエラー")}）。日本語名だけで検索します`;
      }
      const batchCount = result.data?.translated?.length ?? 0;
      const remaining = Number(result.data?.remaining ?? 0);
      done += batchCount;
      if (!remaining) return "";
      if (batchCount === 0 && remaining >= prevRemaining) {
        return "一部の名前を英訳できませんでした。日本語名とあわせて検索します";
      }
      prevRemaining = remaining;
    }
  };
  start.addEventListener("click", async () => {
    if (running || disposed) return;
    running = true;
    start.disabled = true;
    cancel.disabled = false;
    cancelled = false;
    progress.textContent = "開始しています…";
    let translateNote = "";
    if (useLlm.checked && translateNames) {
      translateAbort = new AbortController();
      try {
        translateNote = await translateAll(translateAbort.signal);
      } catch (e) {
        translateNote = `英訳できませんでした（${String(e?.message ?? e)}）。日本語名だけで検索します`;
      } finally {
        translateAbort = null;
      }
      if (cancelled || disposed) {
        if (!disposed) {
          progress.textContent = translateNote;
          cancel.disabled = true;
        }
        running = false;
        if (!disposed) await refresh();
        return;
      }
    }
    activeUnsub = subscribe?.(show) ?? null;
    try {
      const res = await invoke("danbooru_prefetch_start", { retry_unresolved: retry.checked });
      if (!disposed) {
        show(res);
        if (translateNote) progress.textContent += ` — ${translateNote}`;
      }
    } catch (e) {
      if (!disposed) {
        progress.textContent = String(e?.message ?? e);
        onError?.(e);
      }
    } finally {
      activeUnsub?.();
      activeUnsub = null;
      running = false;
      if (!disposed) {
        cancel.disabled = true;
        await refresh();
      }
    }
  });
  cancel.addEventListener("click", async () => {
    cancel.disabled = true;
    cancelled = true;
    translateAbort?.abort();
    try { await invoke("danbooru_prefetch_cancel", {}); } catch (e) { onError?.(e); }
  });
  refresh();
  const root = el(doc, "div", { class: "llm-danbooru" },
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" },
        el(doc, "span", { class: "cfg-label", text: "Danbooru 外見辞書" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", {
          text: "キャラ名を danbooru.donmai.us で検索し、キャラクタータグとよく描かれる外見タグを手元の辞書に保存します。日本語名のままでは見つからないキャラが多いため、先に LLM で名前をローマ字・英語名・タグ候補に直してから検索します。作品と名前が確実に一致したキャラだけを自動登録し、曖昧な名前は挿絵タブの「Danbooru で検索」で選べます。Danbooru へ送るのはキャラ名と検索語だけで、ボタンを押したときだけ通信します。",
        }))),
      el(doc, "div", { class: "cfg-control" }, summary)),
    el(doc, "label", { class: "row" }, useLlm, "LLM で名前を英訳してから検索する（推奨・LLM 接続設定を使用）"),
    el(doc, "label", { class: "row" }, retry, "「該当なし」になった名前も検索し直す"),
    el(doc, "div", { class: "row" }, start, cancel),
    progress,
  );
  root.dispose = () => {
    disposed = true;
    cancelled = true;
    translateAbort?.abort();
    translateAbort = null;
    activeUnsub?.();
    activeUnsub = null;
    if (running) invoke("danbooru_prefetch_cancel", {}).catch(() => {});
  };
  return root;
}

export function createComfyUiSection({ doc, model, invoke, subscribeDanbooru, subscribeCpuImage, onError, translateNames, setBusy }) {
  const fillDatalist = (sel, items) => fillPicker(doc, sel, items);
  const comfyEnabledIn = el(doc, "input", { type: "checkbox", id: "comfy-enabled" });
  const promptMethod = el(doc, "select", { id: "image-prompt-method" },
    el(doc, "option", { value: "llm", text: "標準（LLM）" }),
    el(doc, "option", { value: "light", text: "軽量（辞書・LLM 不要）" }),
  );
  const dictionary = el(doc, "textarea", { id: "image-light-dictionary", class: "llm-textarea", rows: 4,
    maxlength: 16000, spellcheck: "false", placeholder: "お茶を淹れる=holding cup, tea" });
  const dictionaryBox = el(doc, "div", {},
    el(doc, "p", { text: "選んだコマンド名・場面の文章・補足を辞書と照合して英語タグを作ります。" }),
    el(doc, "label", { for: "image-light-dictionary", class: "cfg-label", text: "追加辞書（任意）" }),
    el(doc, "p", { class: "cfg-meta", text: "1 行に「日本語=英語タグ」を入力します。同じ語は上書きし、形式が違う行は無視します。" }),
    dictionary,
  );
  const engineSel = el(doc, "select", { id: "image-engine" },
    el(doc, "option", { value: "cpu", text: "CPU（GPU 不要・この PC で生成）" }),
    el(doc, "option", { value: "comfyui", text: "ComfyUI（別途用意した ComfyUI で生成）" }),
  );
  const comfyBaseUrlIn = el(doc, "input", { type: "text", id: "comfy-base-url", placeholder: "http://127.0.0.1:8188" });
  const comfyBadge = el(doc, "span", { class: "llm-endpoint-badge" });
  const comfyPolicySel = el(doc, "select", { id: "comfy-remote-policy", "aria-label": "ComfyUI 外部送信ポリシー" },
    el(doc, "option", { value: "local_only", text: "推奨・ローカル限定" }),
    el(doc, "option", { value: "confirm_remote", text: "送信前に確認" }),
    el(doc, "option", { value: "allow_remote", text: "常に許可" }),
  );
  const comfyApiKeyIn = el(doc, "input", { type: "password", id: "comfy-api-key", autocomplete: "off", placeholder: "ローカル環境では空欄可" });
  const comfyToggleKeyBtn = el(doc, "button", { type: "button", text: "表示" });
  comfyToggleKeyBtn.addEventListener("click", () => {
    const show = comfyApiKeyIn.type === "password";
    comfyApiKeyIn.type = show ? "text" : "password";
    comfyToggleKeyBtn.textContent = show ? "隠す" : "表示";
  });
  const comfyQuickModelSel = el(doc, "select", { id: "comfy-quick-model" },
    el(doc, "option", { value: "", text: "（モデル一覧を取得後に Checkpoint / UNET を選択）" }),
  );
  const comfyAutoDetectIn = el(doc, "input", { type: "checkbox", id: "comfy-auto-detect" });
  comfyAutoDetectIn.checked = true;
  const comfyAutoFillBtn = el(doc, "button", { type: "button", id: "comfy-auto-fill", text: "現在のモデルから自動補完" });
  const comfyAutoStatusBox = el(doc, "div", { id: "comfy-auto-status", class: "llm-auto-status hidden" });
  const comfyLoaderModeSel = el(doc, "select", { id: "comfy-loader-mode" },
    el(doc, "option", { value: "checkpoint", text: "チェックポイント (CheckpointLoaderSimple)" }),
    el(doc, "option", { value: "unet", text: "拡散モデル個別読込 (UNETLoader)" }),
  );
  const comfyCkptList = listPicker(doc, "comfy-checkpoint-list", () => comfyCkptIn);
  const comfyCkptIn = el(doc, "input", { type: "text", id: "comfy-checkpoint", placeholder: "空欄時は ComfyUI の先頭モデルを自動選択" });
  const comfyFetchBtn = el(doc, "button", { type: "button", id: "comfy-fetch-checkpoints", text: "モデル一覧を取得" });
  const comfyUnetList = listPicker(doc, "comfy-unet-list", () => comfyUnetIn);
  const comfyUnetIn = el(doc, "input", { type: "text", id: "comfy-unet-name", placeholder: "空欄時は diffusion_models 先頭を自動選択" });
  const comfyUnetDtypeSel = el(doc, "select", { id: "comfy-unet-dtype" },
    el(doc, "option", { value: "default", text: "default" }),
    el(doc, "option", { value: "fp8_e4m3fn", text: "fp8_e4m3fn" }),
    el(doc, "option", { value: "fp8_e4m3fn_fast", text: "fp8_e4m3fn_fast" }),
    el(doc, "option", { value: "fp8_e5m2", text: "fp8_e5m2" }),
  );
  const comfyClipList = listPicker(doc, "comfy-clip-list", () => comfyClipIn);
  const comfyClip2List = listPicker(doc, "comfy-clip2-list", () => comfyClip2In);
  const comfyClipIn = el(doc, "input", { type: "text", id: "comfy-clip-name", placeholder: "任意: checkpoint 未同梱時 (例: JANIMA_v10_txt.safetensors)" });
  const comfyClip2In = el(doc, "input", { type: "text", id: "comfy-clip-name2", placeholder: "任意: 2つ目指定時 DualCLIPLoader を使用 (例: t5xxl_fp8_e4m3fn.safetensors)" });
  const comfyClipTypeList = listPicker(doc, "comfy-clip-type-list", () => comfyClipTypeIn);
  const comfyClipTypeIn = el(doc, "input", { type: "text", id: "comfy-clip-type", placeholder: "空欄時: 単体=stable_diffusion / Dual=flux (Anima=stable_diffusion)" });
  const comfyVaeList = listPicker(doc, "comfy-vae-list", () => comfyVaeIn);
  const comfyVaeIn = el(doc, "input", { type: "text", id: "comfy-vae-name", placeholder: "任意: checkpoint 未同梱時 (例: qwen_image_vae.safetensors / ae.safetensors)" });
  const comfyLatentSel = el(doc, "select", { id: "comfy-latent-type" },
    el(doc, "option", { value: "standard", text: "標準 4ch (EmptyLatentImage / SD1.5・SDXL・Illustrious・Anima)" }),
    el(doc, "option", { value: "sd3", text: "16ch (EmptySD3LatentImage / Flux・SD3・Z-Image・Qwen)" }),
  );
  const comfySamplerList = listPicker(doc, "comfy-sampler-list", () => comfySamplerIn);
  const comfySamplerIn = el(doc, "input", { type: "text", id: "comfy-sampler-name", placeholder: "euler / er_sde / dpmpp_2m 等" });
  const comfySchedulerList = listPicker(doc, "comfy-scheduler-list", () => comfySchedulerIn);
  const comfySchedulerIn = el(doc, "input", { type: "text", id: "comfy-scheduler", placeholder: "normal / simple / sgm_uniform 等" });
  const comfyWidthIn = el(doc, "input", { type: "number", id: "comfy-width", min: "64", max: "4096" });
  const comfyHeightIn = el(doc, "input", { type: "number", id: "comfy-height", min: "64", max: "4096" });
  const comfyStepsIn = el(doc, "input", { type: "number", id: "comfy-steps", min: "1", max: "150" });
  const comfyCfgIn = el(doc, "input", { type: "number", id: "comfy-cfg", step: "0.5", min: "0", max: "30" });
  const comfyTimeoutIn = el(doc, "input", { type: "number", id: "comfy-timeout", min: "5", max: "600" });
  const comfyStyleIn = el(doc, "input", { type: "text", id: "comfy-style-prefix", placeholder: "例: masterpiece, best quality" });
  const comfyPromptStyleSel = el(doc, "select", { id: "comfy-prompt-style" },
    el(doc, "option", { value: "auto", text: "自動（モデル名から判定）" }),
    el(doc, "option", { value: "tags", text: "Danbooru タグ（SDXL・Illustrious・Pony 等）" }),
    el(doc, "option", { value: "mixed", text: "タグ＋短文（Anima）" }),
    el(doc, "option", { value: "natural", text: "自然文（Flux・Qwen-Image・Z-Image 等）" }),
  );
  const comfyNegIn = el(doc, "textarea", { id: "comfy-default-negative", class: "llm-textarea", rows: "2", placeholder: "既定のネガティブプロンプト" });
  const comfyFreeVramIn = el(doc, "input", { type: "checkbox", id: "comfy-free-vram" });
  const comfyTempMaxFilesIn = el(doc, "input", { type: "number", id: "comfy-temp-max-files", min: "0", max: "10000" });
  const comfyTempMaxMbIn = el(doc, "input", { type: "number", id: "comfy-temp-max-mb", min: "0", max: "100000" });
  const comfySavedPresetSel = el(doc, "select", { id: "comfy-saved-preset-select", "aria-label": "保存済み ComfyUI プリセット" });
  const comfySavedPresetApplyBtn = el(doc, "button", { type: "button", id: "comfy-saved-preset-apply", text: "適用" });
  const comfySavedPresetDeleteBtn = el(doc, "button", { type: "button", id: "comfy-saved-preset-delete", text: "削除" });
  const comfySavedPresetNameIn = el(doc, "input", { type: "text", id: "comfy-saved-preset-name", maxlength: "64", placeholder: "構成名（例: SDXL 高画質）" });
  const comfySavedPresetSaveBtn = el(doc, "button", { type: "button", id: "comfy-saved-preset-save", text: "構成を保存" });
  const comfySavedPresetStatus = el(doc, "div", { id: "comfy-saved-preset-status", class: "cfg-meta" });
  const comfyLorasHost = el(doc, "div", { id: "comfy-loras", class: "comfy-lora-list" });
  const comfyLoraAddBtn = el(doc, "button", { type: "button", id: "comfy-lora-add", text: "LoRA を追加" });
  const comfyWorkflowIn = el(doc, "textarea", {
    id: "comfy-workflow-json",
    class: "llm-textarea",
    rows: "4",
    placeholder: "空欄時は標準 txt2img を使用。カスタム時は {{prompt}} / {{negative}} / {{seed}} / {{width}} / {{height}} / {{steps}} / {{cfg}} / {{checkpoint}} が使えます",
  });
  const comfyTestBtn = el(doc, "button", { type: "button", id: "comfy-test-btn", text: "ComfyUI 接続テスト" });
  const comfyResultBox = el(doc, "div", { id: "comfy-test-result", class: "llm-test-result hidden" });
  const comfyTracked = [
    comfyEnabledIn, engineSel, promptMethod, dictionary, comfyBaseUrlIn, comfyPolicySel, comfyApiKeyIn, comfyLoaderModeSel,
    comfyCkptIn, comfyUnetIn, comfyUnetDtypeSel, comfyClipIn, comfyClip2In, comfyClipTypeIn,
    comfyVaeIn, comfyLatentSel, comfySamplerIn, comfySchedulerIn,
    comfyWidthIn, comfyHeightIn, comfyStepsIn, comfyCfgIn, comfyTimeoutIn,
    comfyStyleIn, comfyPromptStyleSel, comfyNegIn, comfyFreeVramIn,
    comfyTempMaxFilesIn, comfyTempMaxMbIn, comfyWorkflowIn,
  ];
  const syncComfySavedPresets = () => {
    const presets = model.comfySavedPresets();
    const prev = comfySavedPresetSel.value;
    const opts = [el(doc, "option", { value: "", text: "（保存済み構成を選択）" }),
      ...presets.map((p) => el(doc, "option", { value: p.name, text: p.name }))];
    comfySavedPresetSel.replaceChildren(...opts);
    comfySavedPresetSel.value = presets.some((p) => p.name === prev) ? prev : "";
    const hasSel = Boolean(comfySavedPresetSel.value);
    comfySavedPresetApplyBtn.disabled = !hasSel;
    comfySavedPresetDeleteBtn.disabled = !hasSel;
  };
  const loraPickers = [];
  const syncComfyLoras = () => {
    const loras = Array.isArray(model.comfyDraft().loras) ? model.comfyDraft().loras : [];
    const catalogLoras = Array.isArray(model.comfyCatalog?.loras) ? model.comfyCatalog.loras : [];
    loraPickers.length = 0;
    const rows = loras.map((lora, idx) => {
      const enabledIn = el(doc, "input", { type: "checkbox", "aria-label": `LoRA ${idx + 1} を有効化` });
      enabledIn.checked = lora.enabled !== false;
      const nameIn = el(doc, "input", { type: "text", value: lora.name ?? "", placeholder: "LoRA ファイル名（例: style.safetensors）", "aria-label": `LoRA ${idx + 1} 名前` });
      const picker = listPicker(doc, `comfy-lora-list-${idx}`, () => nameIn);
      fillDatalist(picker, catalogLoras);
      loraPickers.push(picker);
      const modelStrIn = el(doc, "input", { type: "number", step: "0.05", min: "-5", max: "5", value: String(lora.strength_model ?? 1), "aria-label": `LoRA ${idx + 1} モデル強度` });
      const clipStrIn = el(doc, "input", { type: "number", step: "0.05", min: "-5", max: "5", value: String(lora.strength_clip ?? 1), "aria-label": `LoRA ${idx + 1} CLIP 強度` });
      const delBtn = el(doc, "button", { type: "button", text: "削除" });
      const commitRow = () => {
        const next = (Array.isArray(model.comfyDraft().loras) ? model.comfyDraft().loras : []).slice();
        next[idx] = {
          name: nameIn.value,
          strength_model: modelStrIn.value,
          strength_clip: clipStrIn.value,
          enabled: enabledIn.checked,
        };
        const ok = model.setComfyField("loras", next);
        modelStrIn.classList.toggle("invalid", !ok);
        clipStrIn.classList.toggle("invalid", !ok);
      };
      enabledIn.addEventListener("change", commitRow);
      nameIn.addEventListener("input", commitRow);
      modelStrIn.addEventListener("input", commitRow);
      clipStrIn.addEventListener("input", commitRow);
      delBtn.addEventListener("click", () => {
        const next = (Array.isArray(model.comfyDraft().loras) ? model.comfyDraft().loras : []).filter((_, i) => i !== idx);
        model.setComfyField("loras", next);
        syncComfyLoras();
      });
      return el(doc, "div", { class: "comfy-lora-row" }, enabledIn, nameIn, picker, modelStrIn, clipStrIn, delBtn);
    });
    comfyLorasHost.replaceChildren(...rows);
    comfyLoraAddBtn.disabled = loras.length >= 4;
  };
  const comfyCkptRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-checkpoint", class: "cfg-label", text: "チェックポイント名" })),
    el(doc, "div", { class: "cfg-control" }, comfyCkptIn, comfyCkptList));
  const comfyUnetRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-unet-name", class: "cfg-label", text: "拡散モデル (UNETLoader)" })),
    el(doc, "div", { class: "cfg-control" }, comfyUnetIn, comfyUnetList));
  const comfyUnetDtypeRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-unet-dtype", class: "cfg-label", text: "UNET 量子化 (weight_dtype)" })),
    el(doc, "div", { class: "cfg-control" }, comfyUnetDtypeSel));

  let quickModelKeys = new Set();
  const syncComfyQuickModel = () => {
    const cc = model.comfyDraft();
    const mode = cc.loader_mode === "unet" ? "unet" : "checkpoint";
    const name = mode === "unet" ? (cc.unet_name ?? "").trim() : (cc.checkpoint ?? "").trim();
    const key = name ? `${mode}::${name}` : "";
    comfyQuickModelSel.value = quickModelKeys.has(key) ? key : "";
  };
  const syncComfyClipTypes = () => {
    const dual = comfyClip2In.value.trim() !== "";
    const cat = model.comfyCatalog;
    const list = dual
      ? (cat?.dual_clip_types?.length ? cat.dual_clip_types : DEFAULT_DUAL_CLIP_TYPES)
      : (cat?.clip_types?.length ? cat.clip_types : DEFAULT_SINGLE_CLIP_TYPES);
    fillDatalist(comfyClipTypeList, list);
  };
  const applyComfyCatalog = (cat) => {
    if (!cat) return;
    fillDatalist(comfyCkptList, cat.checkpoints);
    fillDatalist(comfyUnetList, cat.unets);
    fillDatalist(comfyClipList, cat.clips);
    fillDatalist(comfyClip2List, cat.clips);
    fillDatalist(comfyVaeList, cat.vaes);
    fillDatalist(comfySamplerList, cat.samplers);
    fillDatalist(comfySchedulerList, cat.schedulers);
    for (const picker of loraPickers) fillDatalist(picker, cat.loras ?? []);

    quickModelKeys = new Set();
    const opts = [el(doc, "option", { value: "", text: "（選択すると CLIP / VAE・方式を自動設定）" })];
    if (cat.checkpoints?.length) {
      const grp = el(doc, "optgroup", { label: "Checkpoints (CheckpointLoaderSimple)" },
        ...cat.checkpoints.map((name) => {
          const val = `checkpoint::${name}`;
          quickModelKeys.add(val);
          return el(doc, "option", { value: val, text: name });
        }));
      opts.push(grp);
    }
    if (cat.unets?.length) {
      const grp = el(doc, "optgroup", { label: "Diffusion Models (UNETLoader)" },
        ...cat.unets.map((name) => {
          const val = `unet::${name}`;
          quickModelKeys.add(val);
          return el(doc, "option", { value: val, text: name });
        }));
      opts.push(grp);
    }
    comfyQuickModelSel.replaceChildren(...opts);
    syncComfyQuickModel();
    syncComfyClipTypes();
  };
  const syncComfyMode = () => {
    const unetMode = comfyLoaderModeSel.value === "unet";
    comfyCkptRow.hidden = unetMode;
    comfyUnetRow.hidden = !unetMode;
    comfyUnetDtypeRow.hidden = !unetMode;
    comfyClipIn.placeholder = unetMode
      ? "必須: text_encoders 内 (例: clip_l.safetensors / qwen_3_06b_base.safetensors)"
      : "任意: checkpoint 未同梱時 (例: JANIMA_v10_txt.safetensors)";
    comfyVaeIn.placeholder = unetMode
      ? "必須: 外部 VAE (例: ae.safetensors / qwen_image_vae.safetensors)"
      : "任意: checkpoint 未同梱時 (例: qwen_image_vae.safetensors / ae.safetensors)";
    syncComfyClipTypes();
  };
  const syncComfyEndpoint = () => {
    const cc = model.comfyDraft();
    const local = isLoopbackUrl(cc.base_url);
    comfyBadge.textContent = local ? "LOCAL" : "REMOTE";
    comfyBadge.dataset.remote = String(!local);
  };
  const syncEngine = () => {
    const cpu = engineSel.value === "cpu";
    cpuBox.element.hidden = !cpu;
    for (const group of comfyOnly) group.hidden = cpu;
  };
  const syncMethod = () => {
    dictionaryBox.hidden = promptMethod.value !== "light";
    promptStyleRow.hidden = !dictionaryBox.hidden;
  };
  const syncComfy = () => {
    const cc = model.comfyDraft();
    comfyEnabledIn.checked = !!cc.enabled;
    engineSel.value = preferredImageEngine(cc);
    promptMethod.value = cc.light_prompt ? "light" : "llm";
    dictionary.value = cc.light_dictionary ?? "";
    syncMethod();
    cpuBox.sync(cc.cpu);
    syncEngine();
    comfyBaseUrlIn.value = cc.base_url ?? "";
    comfyPolicySel.value = cc.remote_policy ?? "local_only";
    comfyApiKeyIn.value = cc.api_key ?? "";
    comfyLoaderModeSel.value = cc.loader_mode ?? "checkpoint";
    comfyCkptIn.value = cc.checkpoint ?? "";
    comfyUnetIn.value = cc.unet_name ?? "";
    comfyUnetDtypeSel.value = cc.unet_weight_dtype ?? "default";
    comfyClipIn.value = cc.clip_name ?? "";
    comfyClip2In.value = cc.clip_name2 ?? "";
    comfyClipTypeIn.value = cc.clip_type ?? "";
    comfyVaeIn.value = cc.vae_name ?? "";
    comfyLatentSel.value = cc.latent_type ?? "standard";
    comfySamplerIn.value = cc.sampler_name ?? "euler";
    comfySchedulerIn.value = cc.scheduler ?? "normal";
    comfyWidthIn.value = cc.width ?? 768;
    comfyHeightIn.value = cc.height ?? 1024;
    comfyStepsIn.value = cc.steps ?? 20;
    comfyCfgIn.value = cc.cfg ?? 7.0;
    comfyTimeoutIn.value = cc.timeout_secs ?? 180;
    comfyStyleIn.value = cc.style_prefix ?? "";
    comfyPromptStyleSel.value = cc.prompt_style ?? "auto";
    comfyNegIn.value = cc.default_negative ?? "";
    comfyFreeVramIn.checked = !!cc.free_vram_after;
    comfyTempMaxFilesIn.value = cc.temp_max_files ?? 0;
    comfyTempMaxMbIn.value = cc.temp_max_mb ?? 0;
    comfyWorkflowIn.value = cc.workflow_json ?? "";
    syncComfySavedPresets();
    syncComfyLoras();
    syncComfyEndpoint();
    syncComfyMode();
    syncComfyQuickModel();
    comfyTracked.forEach((ctrl) => ctrl.classList.remove("invalid"));
  };

  const bindComfy = (input, key, read = () => input.value) => {
    const evt = input.type === "checkbox" || input.tagName === "SELECT" ? "change" : "input";
    input.addEventListener(evt, () => {
      input.classList.toggle("invalid", Boolean(input.validity?.badInput) || !model.setComfyField(key, read()));
    });
  };
  const cpuBox = createCpuImageBox({ doc, invoke, subscribe: subscribeCpuImage, onError, bind: bindComfy });
  comfyTracked.push(...cpuBox.tracked);
  bindComfy(comfyEnabledIn, "enabled", () => comfyEnabledIn.checked);
  bindComfy(promptMethod, "light_prompt", () => promptMethod.value === "light");
  promptMethod.addEventListener("change", syncMethod);
  bindComfy(dictionary, "light_dictionary");
  // Settings without an engine mean ComfyUI, so store the engine the user sees when they turn it on.
  comfyEnabledIn.addEventListener("change", () => { if (comfyEnabledIn.checked) model.setComfyField("engine", engineSel.value); });
  engineSel.addEventListener("change", () => {
    model.setComfyField("engine", engineSel.value);
    // Refill the inputs: an invalid value in the part now hidden must not block saving.
    syncComfy();
  });
  bindComfy(comfyBaseUrlIn, "base_url");
  comfyBaseUrlIn.addEventListener("input", syncComfyEndpoint);
  bindComfy(comfyPolicySel, "remote_policy");
  bindComfy(comfyApiKeyIn, "api_key");
  bindComfy(comfyLoaderModeSel, "loader_mode");
  comfyLoaderModeSel.addEventListener("change", syncComfyMode);
  bindComfy(comfyCkptIn, "checkpoint");
  bindComfy(comfyUnetIn, "unet_name");
  bindComfy(comfyUnetDtypeSel, "unet_weight_dtype");
  bindComfy(comfyClipIn, "clip_name");
  bindComfy(comfyClip2In, "clip_name2");
  comfyClip2In.addEventListener("input", syncComfyClipTypes);
  bindComfy(comfyClipTypeIn, "clip_type");
  bindComfy(comfyVaeIn, "vae_name");
  bindComfy(comfyLatentSel, "latent_type");
  bindComfy(comfySamplerIn, "sampler_name");
  bindComfy(comfySchedulerIn, "scheduler");
  bindComfy(comfyWidthIn, "width");
  bindComfy(comfyHeightIn, "height");
  bindComfy(comfyStepsIn, "steps");
  bindComfy(comfyCfgIn, "cfg");
  bindComfy(comfyTimeoutIn, "timeout_secs");
  bindComfy(comfyStyleIn, "style_prefix");
  bindComfy(comfyPromptStyleSel, "prompt_style");
  bindComfy(comfyNegIn, "default_negative");
  bindComfy(comfyFreeVramIn, "free_vram_after", () => comfyFreeVramIn.checked);
  bindComfy(comfyTempMaxFilesIn, "temp_max_files");
  bindComfy(comfyTempMaxMbIn, "temp_max_mb");
  bindComfy(comfyWorkflowIn, "workflow_json");
  comfySavedPresetSel.addEventListener("change", () => {
    const hasSel = Boolean(comfySavedPresetSel.value);
    comfySavedPresetApplyBtn.disabled = !hasSel;
    comfySavedPresetDeleteBtn.disabled = !hasSel;
  });
  comfySavedPresetApplyBtn.addEventListener("click", () => {
    const name = comfySavedPresetSel.value;
    if (!name) return;
    if (model.applyComfySavedPreset(name)) {
      syncComfy();
      comfySavedPresetStatus.textContent = `構成「${name}」を適用しました`;
    }
  });
  comfySavedPresetSaveBtn.addEventListener("click", () => {
    const res = model.saveComfyNamedPreset(comfySavedPresetNameIn.value);
    if (!res.ok) {
      comfySavedPresetStatus.textContent = res.error;
      return;
    }
    comfySavedPresetNameIn.value = "";
    syncComfySavedPresets();
    comfySavedPresetSel.value = res.name;
    comfySavedPresetApplyBtn.disabled = false;
    comfySavedPresetDeleteBtn.disabled = false;
    comfySavedPresetStatus.textContent = `構成「${res.name}」を保存しました`;
  });
  comfySavedPresetDeleteBtn.addEventListener("click", () => {
    const name = comfySavedPresetSel.value;
    if (!name) return;
    if (model.deleteComfySavedPreset(name)) {
      syncComfySavedPresets();
      comfySavedPresetStatus.textContent = `構成「${name}」を削除しました`;
    }
  });
  comfyLoraAddBtn.addEventListener("click", () => {
    const current = Array.isArray(model.comfyDraft().loras) ? model.comfyDraft().loras.slice() : [];
    if (current.length >= 4) return;
    current.push({ name: "", strength_model: 1.0, strength_clip: 1.0, enabled: true });
    if (model.setComfyField("loras", current)) syncComfyLoras();
  });

  const comfyShowResult = (ok, title, lines = []) => {
    comfyResultBox.className = `llm-test-result ${ok ? "ok" : "err"}`;
    comfyResultBox.replaceChildren(el(doc, "div", { class: "llm-meta", text: title }));
    for (const line of lines) {
      if (line) comfyResultBox.appendChild(el(doc, "div", { class: "llm-reply", text: line }));
    }
  };
  let autoDetectSeq = 0;
  const showComfyAutoStatus = (hasWarn, title, warnings = []) => {
    if (!title && !warnings.length) {
      comfyAutoStatusBox.className = "llm-auto-status hidden";
      comfyAutoStatusBox.replaceChildren();
      return;
    }
    comfyAutoStatusBox.className = `llm-auto-status ${hasWarn ? "warn" : "ok"}`;
    const nodes = [];
    if (title) nodes.push(el(doc, "div", { class: "llm-meta", text: title }));
    for (const w of warnings) {
      if (w) nodes.push(el(doc, "div", { class: "llm-reply", text: w }));
    }
    comfyAutoStatusBox.replaceChildren(...nodes);
  };
  const runComfyAutoDetect = async (loaderMode, modelName, { showWhenUnmatched = false } = {}) => {
    const seq = ++autoDetectSeq;
    const trimmed = String(modelName ?? "").trim();
    if (!trimmed) {
      if (showWhenUnmatched) showComfyAutoStatus(true, "モデル名が未入力です");
      else showComfyAutoStatus(false, "", []);
      return null;
    }
    try {
      const res = await model.suggestComfyPreset(loaderMode, trimmed);
      if (seq !== autoDetectSeq || !res) return null;
      const warnings = Array.isArray(res.warnings) ? res.warnings : [];
      if (res.matched) {
        model.applyComfySuggestion(res);
        syncComfy();
        const clipText = res.clip_name2
          ? `${res.clip_name || "?"} + ${res.clip_name2}`
          : (res.clip_name || "同梱/なし");
        const vaeText = res.vae_name || "同梱/なし";
        const stepsText = res.steps != null ? `${res.steps} steps` : "-";
        const cfgText = res.cfg != null ? `CFG ${res.cfg}` : "-";
        const summary = `自動設定 [${res.family_label}]: CLIP=${clipText} / VAE=${vaeText} / ${res.sampler_name}・${res.scheduler} / ${stepsText} / ${cfgText}`;
        showComfyAutoStatus(warnings.length > 0, summary, warnings);
      } else if (showWhenUnmatched || warnings.length) {
        showComfyAutoStatus(true, `${res.family_label || "判定不可"}`, warnings);
      }
      return res;
    } catch (e) {
      if (showWhenUnmatched) showComfyAutoStatus(true, "自動補完に失敗しました", [String(e)]);
      return null;
    }
  };
  comfyQuickModelSel.addEventListener("change", async () => {
    const raw = comfyQuickModelSel.value;
    if (!raw) return;
    const idx = raw.indexOf("::");
    if (idx <= 0) return;
    const mode = raw.slice(0, idx);
    const name = raw.slice(idx + 2);
    model.setComfyField("loader_mode", mode);
    model.setComfyField(mode === "unet" ? "unet_name" : "checkpoint", name);
    syncComfy();
    if (comfyAutoDetectIn.checked) {
      await runComfyAutoDetect(mode, name, { showWhenUnmatched: true });
    }
  });
  comfyAutoFillBtn.addEventListener("click", async () => {
    const mode = comfyLoaderModeSel.value === "unet" ? "unet" : "checkpoint";
    const name = (mode === "unet" ? comfyUnetIn.value : comfyCkptIn.value).trim();
    await runComfyAutoDetect(mode, name, { showWhenUnmatched: true });
  });
  comfyCkptIn.addEventListener("change", async () => {
    syncComfyQuickModel();
    if (comfyAutoDetectIn.checked && comfyCkptIn.value.trim()) {
      await runComfyAutoDetect("checkpoint", comfyCkptIn.value.trim());
    }
  });
  comfyUnetIn.addEventListener("change", async () => {
    syncComfyQuickModel();
    if (comfyAutoDetectIn.checked && comfyUnetIn.value.trim()) {
      await runComfyAutoDetect("unet", comfyUnetIn.value.trim());
    }
  });

  comfyFetchBtn.addEventListener("click", async () => {
    setBusy(true);
    try {
      const cat = await model.fetchComfyModels();
      if (cat === null) return;
      applyComfyCatalog(cat);
      const ckpts = cat.checkpoints ?? [];
      const unets = cat.unets ?? [];
      const clips = cat.clips ?? [];
      const vaes = cat.vaes ?? [];
      const samplers = cat.samplers ?? [];
      const loras = cat.loras ?? [];
      if (!ckpts.length && !unets.length && !clips.length && !vaes.length && !loras.length) {
        comfyShowResult(false, "モデルが見つかりません（0 件）", ["ComfyUI の models/checkpoints・diffusion_models・text_encoders・vae を確認してください。"]);
      } else {
        const previewLines = [];
        if (ckpts.length) previewLines.push(`Checkpoints: ${ckpts.join(", ")}`);
        if (unets.length) previewLines.push(`UNET: ${unets.join(", ")}`);
        if (clips.length) previewLines.push(`CLIP: ${clips.join(", ")}`);
        if (vaes.length) previewLines.push(`VAE: ${vaes.join(", ")}`);
        if (loras.length) previewLines.push(`LoRA: ${loras.join(", ")}`);
        comfyShowResult(
          true,
          `一覧を取得しました（Checkpoint:${ckpts.length} / UNET:${unets.length} / CLIP:${clips.length} / VAE:${vaes.length} / Sampler:${samplers.length} / LoRA:${loras.length}）`,
          previewLines,
        );
      }
    } catch (e) {
      comfyShowResult(false, "モデル一覧の取得に失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });
  comfyTestBtn.addEventListener("click", async () => {
    setBusy(true);
    comfyShowResult(true, "ComfyUI 接続テスト実行中…");
    try {
      const res = await model.testComfyConnection();
      if (res === null) { comfyResultBox.classList.add("hidden"); return; }
      if (res.ok) {
        if (Array.isArray(res.checkpoints) && res.checkpoints.length) {
          fillDatalist(comfyCkptList, res.checkpoints);
        }
        const ver = res.comfyui_version ? `ComfyUI ${res.comfyui_version}` : "ComfyUI";
        const dev = res.device_name ? ` / ${res.device_name}` : "";
        const cnt = ` / モデル数: ${(res.checkpoints ?? []).length}`;
        comfyShowResult(true, `成功 (${res.elapsed_ms} ms) — ${ver}${dev}${cnt}`);
      } else {
        comfyShowResult(false, `失敗 (${res.elapsed_ms} ms)`, [res.error ?? "不明なエラー"]);
      }
    } catch (e) {
      comfyShowResult(false, "ComfyUI 接続テストに失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  // Rows only ComfyUI uses; the rest applies to both engines.
  const comfyOnly = [
    el(doc, "div", {},
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-base-url", class: "cfg-label", text: "ComfyUI URL" })),
        el(doc, "div", { class: "cfg-control" }, comfyBaseUrlIn, comfyBadge)),
      el(doc, "label", { class: "llm-profile-field", text: "ComfyUI 外部送信ポリシー" }, comfyPolicySel),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-api-key", class: "cfg-label", text: "ComfyUI API キー / Bearer" })),
        el(doc, "div", { class: "cfg-control" }, comfyApiKeyIn, comfyToggleKeyBtn)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-quick-model", class: "cfg-label", text: "モデル選択（自動設定）" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "「モデル一覧を取得」後にここから選ぶと CLIP / VAE・方式を自動設定" }))),
        el(doc, "div", { class: "cfg-control" }, comfyQuickModelSel, comfyFetchBtn)),
      el(doc, "div", { class: "row" },
        el(doc, "label", { class: "row" }, comfyAutoDetectIn, "モデル選択時に CLIP / VAE・方式を自動設定"),
        comfyAutoFillBtn),
      comfyAutoStatusBox,
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-loader-mode", class: "cfg-label", text: "読込モード" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "Checkpoint 一括、または UNET + 外部 CLIP / VAE 個別指定" }))),
        el(doc, "div", { class: "cfg-control" }, comfyLoaderModeSel)),
      comfyCkptRow,
      comfyUnetRow,
      comfyUnetDtypeRow,
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-clip-name", class: "cfg-label", text: "外部 CLIP 1 (CLIPLoader)" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "text_encoders 内（空欄時は Checkpoint 同梱 CLIP）" }))),
        el(doc, "div", { class: "cfg-control" }, comfyClipIn, comfyClipList)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-clip-name2", class: "cfg-label", text: "外部 CLIP 2 (DualCLIPLoader)" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "指定時は DualCLIPLoader を使用（Flux 等）" }))),
        el(doc, "div", { class: "cfg-control" }, comfyClip2In, comfyClip2List)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-clip-type", class: "cfg-label", text: "CLIP タイプ (CLIPLoader / DualCLIP type)" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "Anima=stable_diffusion / Z-Image=lumina2 / Qwen=qwen_image / Flux=flux" }))),
        el(doc, "div", { class: "cfg-control" }, comfyClipTypeIn, comfyClipTypeList)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-vae-name", class: "cfg-label", text: "外部 VAE (VAELoader)" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "空欄時は Checkpoint 同梱 VAE を使用" }))),
        el(doc, "div", { class: "cfg-control" }, comfyVaeIn, comfyVaeList)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-latent-type", class: "cfg-label", text: "Latent 形式" })),
        el(doc, "div", { class: "cfg-control" }, comfyLatentSel)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-sampler-name", class: "cfg-label", text: "サンプラー (sampler_name)" })),
        el(doc, "div", { class: "cfg-control" }, comfySamplerIn, comfySamplerList)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-scheduler", class: "cfg-label", text: "スケジューラ (scheduler)" })),
        el(doc, "div", { class: "cfg-control" }, comfySchedulerIn, comfySchedulerList)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-width", class: "cfg-label", text: "幅 (64〜4096 px)" })),
        el(doc, "div", { class: "cfg-control" }, comfyWidthIn)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-height", class: "cfg-label", text: "高さ (64〜4096 px)" })),
        el(doc, "div", { class: "cfg-control" }, comfyHeightIn)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-steps", class: "cfg-label", text: "ステップ数 (1〜150)" })),
        el(doc, "div", { class: "cfg-control" }, comfyStepsIn)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-cfg", class: "cfg-label", text: "CFG スケール (0〜30)" })),
        el(doc, "div", { class: "cfg-control" }, comfyCfgIn)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-timeout", class: "cfg-label", text: "タイムアウト（5〜600 秒）" })),
        el(doc, "div", { class: "cfg-control" }, comfyTimeoutIn)),
    ),
    el(doc, "div", {},
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-default-negative", class: "cfg-label", text: "既定ネガティブ" })),
        el(doc, "div", { class: "cfg-control" }, comfyNegIn)),
      el(doc, "label", { class: "row" }, comfyFreeVramIn, "生成後に ComfyUI の VRAM を解放する (/free)"),
      el(doc, "p", { class: "llm-caution", text: "※ 単一 GPU (VRAM 16GB クラス) でローカル LLM（LM Studio 等）と併用する場合、VRAM 溢れや極端な速度低下を防ぐためオン推奨です。" }),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "span", { class: "cfg-label", text: "名前付き構成プリセット" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "URL・API キー・一時保存上限はそのままに、モデル・LoRA・生成設定を切替（最大 32 件）" }))),
        el(doc, "div", { class: "cfg-control" },
          el(doc, "div", { class: "row" }, comfySavedPresetSel, comfySavedPresetApplyBtn, comfySavedPresetDeleteBtn),
          el(doc, "div", { class: "row" }, comfySavedPresetNameIn, comfySavedPresetSaveBtn),
          comfySavedPresetStatus)),
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "span", { class: "cfg-label", text: "組み込み LoRA（最大 4 件）" }),
          el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "標準 txt2img 時に LoraLoader を直列接続（有効チェック・ファイル名・モデル強度・CLIP 強度）" }))),
        el(doc, "div", { class: "cfg-control" }, comfyLorasHost, comfyLoraAddBtn)),
    ),
    el(doc, "div", {},
      el(doc, "div", { class: "cfg-row" },
        el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-workflow-json", class: "cfg-label", text: "カスタムワークフロー JSON" })),
        el(doc, "div", { class: "cfg-control" }, comfyWorkflowIn)),
      el(doc, "div", { class: "row" }, comfyTestBtn),
      comfyResultBox,
    ),
  ];
  const promptStyleRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-prompt-style", class: "cfg-label", text: "プロンプト形式" }),
      el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "挿絵タブの自動プロンプトをモデルに合う書き方で作成" }))),
    el(doc, "div", { class: "cfg-control" }, comfyPromptStyleSel));
  const styleRows = el(doc, "div", {},
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-style-prefix", class: "cfg-label", text: "スタイル接頭辞" })),
      el(doc, "div", { class: "cfg-control" }, comfyStyleIn)),
    promptStyleRow,
  );
  const tempRows = el(doc, "div", {},
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-temp-max-files", class: "cfg-label", text: "一時保存ファイル数上限（0=無制限）" })),
      el(doc, "div", { class: "cfg-control" }, comfyTempMaxFilesIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-temp-max-mb", class: "cfg-label", text: "一時保存容量上限 MB（0=無制限）" })),
      el(doc, "div", { class: "cfg-control" }, comfyTempMaxMbIn)),
  );
  const element = el(doc, "details", { class: "llm-profiles llm-comfyui" },
    el(doc, "summary", { text: "画像生成設定" }),
    el(doc, "label", { class: "row" }, comfyEnabledIn, "画像生成を有効にする（LLM_IMAGE_READY() / 挿絵パネル）"),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "image-engine", class: "cfg-label", text: "生成方法" })),
      el(doc, "div", { class: "cfg-control" }, engineSel)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "image-prompt-method", class: "cfg-label", text: "プロンプト作成方法" })),
      el(doc, "div", { class: "cfg-control" }, promptMethod)),
    dictionaryBox,
    cpuBox.element,
    comfyOnly[0],
    styleRows,
    comfyOnly[1],
    tempRows,
    comfyOnly[2],
  );
  const danbooruEl = danbooruSection(doc, invoke, subscribeDanbooru, onError, translateNames);
  element.appendChild(danbooruEl);

  return {
    element,
    sync: syncComfy,
    tracked: comfyTracked,
    dispose: () => { danbooruEl.dispose?.(); cpuBox.dispose(); },
    setBusy: (on) => {
      comfyFetchBtn.disabled = on;
      comfyTestBtn.disabled = on;
    },
  };
}
