// dialogs-llm.mjs — LLM settings, presets, remote confirmation dialog, and headless LLM model.

import { callWithRemoteConfirm, isLoopbackUrl, LLM_PROFILE_KEYS, LLM_PROFILE_LABELS, LLM_TRANSLATE_LANGS } from "./ui.mjs";
import { el, openModal, fillPicker, listPicker } from "./dialogs-modal.mjs";
import {
  DEFAULT_COMFYUI_CONFIG, EMPTY_COMFY_CATALOG, applyComfyField, isLlmEndpoint, createComfyUiSection,
} from "./dialogs-comfyui.mjs";

export const LLM_PRESETS = [
  { id: "lmstudio", label: "LM Studio", base_url: "http://localhost:1234/v1", api_key: "", reasoning_effort: "none" },
  { id: "ollama", label: "Ollama", base_url: "http://localhost:11434/v1", api_key: "", reasoning_effort: null },
  { id: "llamacpp", label: "llama.cpp / Strata", base_url: "http://127.0.0.1:8080/v1", api_key: "", reasoning_effort: "none" },
  { id: "openai", label: "OpenAI", base_url: "https://api.openai.com/v1", api_key: null, reasoning_effort: null },
  { id: "openrouter", label: "OpenRouter", base_url: "https://openrouter.ai/api/v1", api_key: null, reasoning_effort: null },
  { id: "gemini", label: "Gemini (OpenAI 互換)", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", api_key: null, reasoning_effort: null },
];

const MAX_SAVED_PRESETS = 32;
const MAX_SAVED_PRESET_NAME_CHARS = 64;
const COMFY_SAVED_PRESET_FIELDS = [
  "loader_mode", "checkpoint", "unet_name", "unet_weight_dtype",
  "clip_name", "clip_name2", "clip_type", "vae_name", "latent_type",
  "sampler_name", "scheduler", "default_negative", "style_prefix",
  "prompt_style", "width", "height", "steps", "cfg",
  "free_vram_after", "workflow_json", "loras",
];
const SAVED_PRESET_FIELDS = [
  "base_url", "api_key", "model", "reasoning_effort",
  "temperature", "max_tokens", "timeout_secs", "system_prompt",
  "remote_policy",
];

const PROFILE_FIELDS = ["base_url", "api_key", "model", "reasoning_effort",
  "temperature", "max_tokens", "timeout_secs", "system_prompt"];

function setLlmField(target, key, raw) {
  switch (key) {
    case "remote_policy":
      if (!["local_only", "confirm_remote", "allow_remote"].includes(raw)) return false;
      target.remote_policy = raw;
      return true;
    case "mask_sensitive":
    case "warmup_on_load":
    case "enabled":
      target[key] = !!raw;
      return true;
    case "translate_lang":
      if (!LLM_TRANSLATE_LANGS.some(([code]) => code === raw)) return false;
      target.translate_lang = raw;
      return true;
    case "base_url":
    case "api_key":
    case "model":
    case "system_prompt":
      target[key] = String(raw ?? "");
      return true;
    case "reasoning_effort": {
      const v = raw === "" || raw == null ? null : String(raw);
      if (v !== null && !["none", "low", "medium", "high"].includes(v)) return false;
      target.reasoning_effort = v;
      return true;
    }
    case "temperature": {
      if (raw === "" || raw == null) { target.temperature = null; return true; }
      const n = Number(String(raw).trim());
      if (!Number.isFinite(n) || n < 0 || n > 2) return false;
      target.temperature = n;
      return true;
    }
    case "max_tokens": {
      if (raw === "" || raw == null) { target.max_tokens = null; return true; }
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 1) return false;
      target.max_tokens = n;
      return true;
    }
    case "timeout_secs": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 1 || n > 600) return false;
      target.timeout_secs = n;
      return true;
    }
    default:
      return false;
  }
}

export function showRemoteConfirmDialog({ doc, endpoint, preview, signal }) {
  if (signal?.aborted) return Promise.resolve(false);
  return new Promise((resolve) => {
    const m = openModal(doc, "外部サービスへの送信確認");
    const finish = (allowed) => {
      doc.removeEventListener("keydown", escape, true);
      signal?.removeEventListener("abort", abort);
      m.close();
      resolve(allowed);
    };
    const abort = () => finish(false);
    const escape = (e) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      finish(false);
    };
    doc.addEventListener("keydown", escape, true);
    signal?.addEventListener("abort", abort, { once: true });
    m.box.querySelector(".modal-head button").addEventListener("click", abort);
    m.body.append(
      el(doc, "p", { text: "送信先 " + endpoint }),
      el(doc, "p", { text: "Era のログや警告には個人情報や成人向けの内容が含まれることがあります。送信前に内容を確認してください。" }),
      el(doc, "pre", { class: "ai-result", text: preview }),
    );
    m.foot.append(
      el(doc, "button", { type: "button", text: "キャンセル", onclick: abort }),
      el(doc, "button", { type: "button", text: "今回のみ送信する", onclick: () => finish(true) }),
    );
    m.box.addEventListener("mousedown", (e) => {
      if (e.target.closest("button")) e.preventDefault();
    });
  });
}

function unwrapLlmOutcome(result) {
  if (result?.blocked_remote) throw new Error("ローカル限定設定により外部通信をブロックしました");
  if (result?.needs_confirmation) throw new Error("外部送信の確認が必要です");
  if (result && Object.hasOwn(result, "data")) {
    if (!result.ok) throw new Error(result.error ?? "LLM リクエストが中断されました");
    return result.data;
  }
  return result;
}

export function createLlmModel(invoke, confirmRemote) {
  function connectionRequest(command, args, allowRemote) {
    return callWithRemoteConfirm(
      (payload) => invoke(command, payload),
      (approved, confirm_token) => ({ ...args, ...((approved || allowRemote) && { allow_remote: true }),
        ...(confirm_token && { confirm_token }) }),
      { confirmRemote },
    );
  }

  let original = null;
  let draft = null;
  const model = {
    models: [],
    profileModels: {},
    comfyCheckpoints: [],
    comfyCatalog: null,
    lastTest: null,
    lastProfileTest: null,
    lastComfyTest: null,
    busy: false,
    get config() { return draft; },
    get dirty() { return JSON.stringify(original) !== JSON.stringify(draft); },
    comfyDraft() {
      return { ...DEFAULT_COMFYUI_CONFIG, ...(draft?.comfyui ?? {}) };
    },
    async load() {
      const cfg = await invoke("get_llm_config", {});
      original = JSON.parse(JSON.stringify(cfg));
      draft = JSON.parse(JSON.stringify(cfg));
      model.lastTest = null;
      model.lastProfileTest = null;
      model.lastComfyTest = null;
      return model;
    },
    set(key, raw) {
      if (!draft) return false;
      return setLlmField(draft, key, raw);
    },
    setComfyField(key, raw) {
      if (!draft) return false;
      const next = { ...DEFAULT_COMFYUI_CONFIG, ...(draft.comfyui ?? {}) };
      if (!applyComfyField(next, key, raw)) return false;
      draft.comfyui = next;
      return true;
    },
    setProfileField(profileKey, field, raw) {
      if (!draft || !LLM_PROFILE_KEYS.includes(profileKey) || !PROFILE_FIELDS.includes(field)) return false;
      const profile = { ...draft.profiles?.[profileKey] };
      if (raw == null || String(raw).trim() === "") {
        delete profile[field];
      } else if (field === "base_url" && !isLlmEndpoint(raw)) {
        return false;
      } else if (!setLlmField(profile, field, raw)) {
        return false;
      }
      if (Object.keys(profile).some((key) => profile[key] != null)) {
        (draft.profiles ??= {})[profileKey] = profile;
      } else {
        model.clearProfile(profileKey);
      }
      return true;
    },
    clearProfile(profileKey) {
      if (!draft || !LLM_PROFILE_KEYS.includes(profileKey)) return false;
      if (draft.profiles) {
        delete draft.profiles[profileKey];
        if (!Object.keys(draft.profiles).length && original.profiles == null) {
          if (Object.hasOwn(original, "profiles")) draft.profiles = original.profiles;
          else delete draft.profiles;
        }
      }
      return true;
    },
    applyPreset(id) {
      const preset = LLM_PRESETS.find((p) => p.id === id);
      if (!preset || !draft) return false;
      draft.base_url = preset.base_url;
      if (preset.api_key != null) draft.api_key = preset.api_key;
      draft.reasoning_effort = preset.reasoning_effort;
      return true;
    },
    savedPresets() {
      return Array.isArray(draft?.saved_presets) ? draft.saved_presets : [];
    },
    saveNamedPreset(name) {
      if (!draft) return { ok: false, error: "LLM設定が読み込まれていません" };
      const trimmed = String(name ?? "").trim();
      if (!trimmed || Array.from(trimmed).length > MAX_SAVED_PRESET_NAME_CHARS) {
        return { ok: false, error: "プリセット名を入力してください（1〜64 文字）" };
      }
      const entry = { name: trimmed };
      for (const field of SAVED_PRESET_FIELDS) {
        if (draft[field] !== undefined) entry[field] = draft[field];
      }
      entry.profiles = structuredClone(draft.profiles ?? {});
      const list = model.savedPresets();
      const target = trimmed.toLowerCase();
      const index = list.findIndex((p) => String(p?.name ?? "").trim().toLowerCase() === target);
      if (index === -1 && list.length >= MAX_SAVED_PRESETS) {
        return { ok: false, error: "保存済みプリセットは最大 32 件までです" };
      }
      const next = list.slice();
      if (index >= 0) next[index] = entry;
      else next.push(entry);
      draft.saved_presets = next;
      return { ok: true, name: trimmed };
    },
    applySavedPreset(name) {
      if (!draft) return false;
      const target = String(name ?? "").trim().toLowerCase();
      if (!target) return false;
      const preset = model.savedPresets().find((p) => String(p?.name ?? "").trim().toLowerCase() === target);
      if (!preset) return false;
      for (const field of SAVED_PRESET_FIELDS) {
        if (Object.hasOwn(preset, field)) draft[field] = preset[field];
      }
      draft.profiles = structuredClone(preset.profiles ?? {});
      return true;
    },
    deleteSavedPreset(name) {
      if (!draft) return false;
      const target = String(name ?? "").trim().toLowerCase();
      if (!target) return false;
      const list = model.savedPresets();
      const next = list.filter((p) => String(p?.name ?? "").trim().toLowerCase() !== target);
      if (next.length === list.length) return false;
      if (next.length === 0 && !Object.hasOwn(original ?? {}, "saved_presets")) {
        delete draft.saved_presets;
      } else {
        draft.saved_presets = next;
      }
      return true;
    },
    comfySavedPresets() {
      return Array.isArray(draft?.comfyui?.saved_presets) ? draft.comfyui.saved_presets : [];
    },
    saveComfyNamedPreset(name) {
      if (!draft) return { ok: false, error: "LLM設定が読み込まれていません" };
      const trimmed = String(name ?? "").trim();
      if (!trimmed || Array.from(trimmed).length > MAX_SAVED_PRESET_NAME_CHARS) {
        return { ok: false, error: "プリセット名を入力してください（1〜64 文字）" };
      }
      const cc = model.comfyDraft();
      const entry = { name: trimmed };
      for (const field of COMFY_SAVED_PRESET_FIELDS) {
        if (field === "loras") entry.loras = structuredClone(Array.isArray(cc.loras) ? cc.loras : []);
        else if (cc[field] !== undefined) entry[field] = cc[field];
      }
      const list = model.comfySavedPresets();
      const target = trimmed.toLowerCase();
      const index = list.findIndex((p) => String(p?.name ?? "").trim().toLowerCase() === target);
      if (index === -1 && list.length >= MAX_SAVED_PRESETS) {
        return { ok: false, error: "保存済みプリセットは最大 32 件までです" };
      }
      const next = list.slice();
      if (index >= 0) next[index] = entry;
      else next.push(entry);
      draft.comfyui = { ...cc, saved_presets: next };
      return { ok: true, name: trimmed };
    },
    applyComfySavedPreset(name) {
      if (!draft) return false;
      const target = String(name ?? "").trim().toLowerCase();
      if (!target) return false;
      const preset = model.comfySavedPresets().find((p) => String(p?.name ?? "").trim().toLowerCase() === target);
      if (!preset) return false;
      const cc = model.comfyDraft();
      for (const field of COMFY_SAVED_PRESET_FIELDS) {
        if (!Object.hasOwn(preset, field)) continue;
        cc[field] = field === "loras" ? structuredClone(Array.isArray(preset.loras) ? preset.loras : []) : preset[field];
      }
      draft.comfyui = cc;
      return true;
    },
    deleteComfySavedPreset(name) {
      if (!draft) return false;
      const target = String(name ?? "").trim().toLowerCase();
      if (!target) return false;
      const list = model.comfySavedPresets();
      const next = list.filter((p) => String(p?.name ?? "").trim().toLowerCase() !== target);
      if (next.length === list.length) return false;
      const cc = model.comfyDraft();
      cc.saved_presets = next;
      draft.comfyui = cc;
      return true;
    },
    reset() {
      if (!original) return;
      draft = JSON.parse(JSON.stringify(original));
      model.lastTest = null;
      model.lastProfileTest = null;
      model.lastComfyTest = null;
    },
    async fetchModels(allowRemote = false, profile = null) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      const profileKey = typeof profile === "string" && profile.trim() ? profile.trim() : null;
      model.busy = true;
      try {
        const args = { config: structuredClone(draft), ...(profileKey ? { profile: profileKey } : {}) };
        const list = await connectionRequest("list_llm_models", args, allowRemote);
        if (list === null) return null;
        const data = unwrapLlmOutcome(list);
        const items = Array.isArray(data) ? data : [];
        if (profileKey) model.profileModels[profileKey] = items;
        else model.models = items;
        return items;
      } finally {
        model.busy = false;
      }
    },
    async testConnection(prompt = "", allowRemote = false, profile = null) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      const profileKey = typeof profile === "string" && profile.trim() ? profile.trim() : null;
      model.busy = true;
      try {
        const args = {
          config: structuredClone(draft),
          prompt: String(prompt ?? "").trim() || null,
          ...(profileKey ? { profile: profileKey } : {}),
        };
        const res = await connectionRequest("test_llm_connection", args, allowRemote);
        if (res === null) return null;
        model.lastTest = unwrapLlmOutcome(res);
        if (profileKey) model.lastProfileTest = { profile: profileKey, result: model.lastTest };
        return model.lastTest;
      } finally {
        model.busy = false;
      }
    },
    async fetchComfyCheckpoints(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("list_comfyui_checkpoints", { config: model.comfyDraft() }, allowRemote);
        if (res === null) return null;
        const data = unwrapLlmOutcome(res);
        model.comfyCheckpoints = Array.isArray(data) ? data : [];
        return model.comfyCheckpoints;
      } finally {
        model.busy = false;
      }
    },
    async fetchComfyModels(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("list_comfyui_models", { config: model.comfyDraft() }, allowRemote);
        if (res === null) return null;
        const data = unwrapLlmOutcome(res);
        model.comfyCatalog = data && typeof data === "object" ? data : { ...EMPTY_COMFY_CATALOG };
        model.comfyCheckpoints = Array.isArray(model.comfyCatalog.checkpoints)
          ? model.comfyCatalog.checkpoints
          : [];
        return model.comfyCatalog;
      } finally {
        model.busy = false;
      }
    },
    async suggestComfyPreset(loaderMode, modelName) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      return invoke("suggest_comfyui_preset", {
        loader_mode: loaderMode ?? "checkpoint",
        model_name: String(modelName ?? ""),
        catalog: model.comfyCatalog ?? EMPTY_COMFY_CATALOG,
      });
    },
    applyComfySuggestion(suggestion) {
      if (!draft || !suggestion?.matched) return false;
      let changed = true;
      for (const [key, val] of [
        ["loader_mode", suggestion.loader_mode],
        ["unet_weight_dtype", suggestion.unet_weight_dtype ?? "default"],
        ["clip_name", suggestion.clip_name ?? ""],
        ["clip_name2", suggestion.clip_name2 ?? ""],
        ["clip_type", suggestion.clip_type ?? ""],
        ["vae_name", suggestion.vae_name ?? ""],
        ["latent_type", suggestion.latent_type ?? "standard"],
        ["sampler_name", suggestion.sampler_name ?? "euler"],
        ["scheduler", suggestion.scheduler ?? "normal"],
      ]) {
        if (val != null) changed = model.setComfyField(key, val) && changed;
      }
      if (suggestion.steps != null) changed = model.setComfyField("steps", suggestion.steps) && changed;
      if (suggestion.cfg != null) changed = model.setComfyField("cfg", suggestion.cfg) && changed;
      return changed;
    },
    async testComfyConnection(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("test_comfyui_connection", { config: model.comfyDraft() }, allowRemote);
        if (res === null) return null;
        model.lastComfyTest = unwrapLlmOutcome(res);
        return model.lastComfyTest;
      } finally {
        model.busy = false;
      }
    },
    async save() {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      const saved = await invoke("save_llm_config", { config: draft });
      original = JSON.parse(JSON.stringify(saved));
      draft = JSON.parse(JSON.stringify(saved));
      return saved;
    },
  };
  return model;
}

export async function showLlmDialog({ doc, invoke, onSaved, onError, subscribeDanbooru, subscribeCpuImage, translateNames, section }) {
  const model = createLlmModel(invoke, async ({ endpoint, preview }) => {
    const before = JSON.stringify(model.config);
    const approved = await showRemoteConfirmDialog({ doc, endpoint, preview });
    return approved && m.overlay.isConnected && before === JSON.stringify(model.config);
  });
  await model.load();
  let comfy;
  const m = openModal(doc, "LLM 接続設定（OpenAI 互換）", { wide: true, onClose: () => { comfy?.dispose?.(); } });

  const cfg = () => model.config;
  const enabledIn = el(doc, "input", { type: "checkbox", id: "llm-enabled" });
  const baseUrlIn = el(doc, "input", { type: "text", id: "llm-base-url", placeholder: "http://localhost:1234/v1" });
  const apiKeyIn = el(doc, "input", { type: "password", id: "llm-api-key", autocomplete: "off", placeholder: "ローカル環境では空欄可" });
  const toggleKeyBtn = el(doc, "button", { type: "button", text: "表示" });
  toggleKeyBtn.addEventListener("click", () => {
    const show = apiKeyIn.type === "password";
    apiKeyIn.type = show ? "text" : "password";
    toggleKeyBtn.textContent = show ? "隠す" : "表示";
  });

  const modelList = listPicker(doc, "llm-model-list", () => modelIn);
  const modelIn = el(doc, "input", { type: "text", id: "llm-model", placeholder: "モデル ID (例: gemma4-12b-qat-uncensored-hauhaucs-balanced)" });
  const fetchBtn = el(doc, "button", { type: "button", id: "llm-fetch-models", text: "モデル取得" });
  const effortSel = el(doc, "select", { id: "llm-reasoning" },
    el(doc, "option", { value: "", text: "指定しない（省略）" }),
    el(doc, "option", { value: "none", text: "none" }),
    el(doc, "option", { value: "low", text: "low" }),
    el(doc, "option", { value: "medium", text: "medium" }),
    el(doc, "option", { value: "high", text: "high" }),
  );
  const tempIn = el(doc, "input", { type: "number", id: "llm-temperature", step: "0.1", min: "0", max: "2", placeholder: "0.7" });
  const maxTokIn = el(doc, "input", { type: "number", id: "llm-max-tokens", min: "1", placeholder: "512" });
  const timeoutIn = el(doc, "input", { type: "number", id: "llm-timeout", min: "1", max: "600" });
  const sysPromptIn = el(doc, "textarea", { id: "llm-system-prompt", class: "llm-textarea", rows: "3", placeholder: "任意のシステムプロンプト" });

  const testPromptIn = el(doc, "input", { type: "text", id: "llm-test-prompt", placeholder: "テストメッセージ（空欄時は定型挨拶）" });
  const testBtn = el(doc, "button", { type: "button", id: "llm-test-btn", text: "接続テスト" });
  const resultBox = el(doc, "div", { id: "llm-test-result", class: "llm-test-result hidden" });
  const saveBtn = el(doc, "button", { type: "button", id: "llm-save", class: "primary", text: "保存" });

  const badge = el(doc, "span", { class: "llm-endpoint-badge" });
  const caution = el(doc, "p", { class: "llm-caution", text: "外部サービスに送信されます。送信内容と接続先を確認してください。" });
  const policy = el(doc, "select", { "aria-label": "外部送信ポリシー" },
    el(doc, "option", { value: "local_only", text: "推奨・ローカル限定" }),
    el(doc, "option", { value: "confirm_remote", text: "送信前に確認" }),
    el(doc, "option", { value: "allow_remote", text: "常に許可" }),
  );
  const mask = el(doc, "input", { type: "checkbox" });
  const warmup = el(doc, "input", { type: "checkbox" });
  const translateLang = el(doc, "select", { "aria-label": "翻訳先の言語" },
    ...LLM_TRANSLATE_LANGS.map(([code, label]) => el(doc, "option", { value: code, text: label })),
  );
  const profileSelect = el(doc, "select", { "aria-label": "用途別プロファイル" },
    ...LLM_PROFILE_KEYS.map((key) => el(doc, "option", { value: key, text: LLM_PROFILE_LABELS[key] })),
  );
  const embeddingNote = el(doc, "p", { class: "llm-caution",
    text: "単一 GPU で大規模なローカル LLM と Embedding モデルを同時に使うと、VRAM が不足する場合があります。" });
  let profileModelCtrl;
  const profileModelList = listPicker(doc, "llm-profile-model-list", () => profileModelCtrl);
  const profileFetchBtn = el(doc, "button", { type: "button", id: "llm-profile-fetch-models", text: "モデル取得" });
  const profileTestBtn = el(doc, "button", { type: "button", id: "llm-profile-test-btn", text: "接続テスト" });
  const profileResultBox = el(doc, "div", { id: "llm-profile-test-result", class: "llm-test-result hidden" });
  const profileControls = [
    ["model", "モデル", "text"], ["reasoning_effort", "推論レベル", "select"],
    ["max_tokens", "最大トークン数", "number"], ["temperature", "Temperature", "number"],
    ["base_url", "エンドポイント URL", "text"], ["api_key", "API キー", "password"],
    ["timeout_secs", "タイムアウト（秒）", "number"], ["system_prompt", "システムプロンプト", "text"],
  ].map(([key, label, type]) => {
    const control = type === "select"
      ? el(doc, "select", {}, ...["", "none", "low", "medium", "high"].map((v) =>
        el(doc, "option", { value: v, text: v || "共通設定を使用" })))
      : el(doc, "input", { type, step: key === "temperature" ? "any" : undefined, placeholder: "共通設定を使用" });
    if (key === "model") profileModelCtrl = control;
    control.addEventListener(type === "select" ? "change" : "input", () => {
      control.classList.toggle("invalid", control.validity.badInput
        || !model.setProfileField(profileSelect.value, key, control.value));
    });
    const row = key === "model"
      ? el(doc, "label", { class: "llm-profile-field", text: label }, control, profileModelList)
      : el(doc, "label", { class: "llm-profile-field", text: label }, control);
    return { key, control, row };
  });
  const syncProfile = () => {
    for (const { key, control } of profileControls) {
      control.value = cfg().profiles?.[profileSelect.value]?.[key] ?? "";
      control.classList.remove("invalid");
    }
    embeddingNote.hidden = profileSelect.value !== "embedding";
    fillPicker(doc, profileModelList, (model.profileModels[profileSelect.value] ?? []).map((item) => item.id));
  };
  profileSelect.addEventListener("change", () => {
    profileResultBox.classList.add("hidden");
    syncProfile();
  });
  const profiles = el(doc, "details", { class: "llm-profiles" },
    el(doc, "summary", { text: "用途別プロファイル設定" }), profileSelect,
    ...profileControls.map(({ row }) => row), embeddingNote,
    el(doc, "div", { class: "row llm-profile-actions" },
      profileFetchBtn,
      profileTestBtn,
      el(doc, "button", { type: "button", text: "上書きをクリア", onclick: () => {
        model.clearProfile(profileSelect.value);
        syncProfile();
      } }),
    ),
    profileResultBox,
  );
  const savedPresetSel = el(doc, "select", { id: "llm-saved-preset-select", "aria-label": "保存済みプリセット" });
  const savedPresetApplyBtn = el(doc, "button", { type: "button", id: "llm-saved-preset-apply", text: "適用する" });
  const savedPresetDeleteBtn = el(doc, "button", { type: "button", id: "llm-saved-preset-delete", text: "削除" });
  const savedPresetNameIn = el(doc, "input", { type: "text", id: "llm-saved-preset-name", placeholder: "プリセット名（例: ローカル通常）" });
  const savedPresetSaveBtn = el(doc, "button", { type: "button", id: "llm-saved-preset-save", text: "現在の設定を保存" });
  const savedPresetStatus = el(doc, "div", { id: "llm-saved-preset-status", class: "llm-saved-preset-status" });
  const syncSavedPresets = (selectedName = savedPresetSel.value) => {
    const presets = model.savedPresets();
    if (presets.length === 0) {
      savedPresetSel.replaceChildren(el(doc, "option", { value: "", text: "（なし）", disabled: true }));
      savedPresetSel.value = "";
      savedPresetSel.disabled = true;
      savedPresetApplyBtn.disabled = true;
      savedPresetDeleteBtn.disabled = true;
      return;
    }
    savedPresetSel.replaceChildren(...presets.map((p) => el(doc, "option", { value: p.name, text: p.name })));
    savedPresetSel.disabled = false;
    savedPresetApplyBtn.disabled = false;
    savedPresetDeleteBtn.disabled = false;
    savedPresetSel.value = presets.some((p) => p.name === selectedName) ? selectedName : presets[0].name;
  };
  const syncEndpoint = () => {
    const local = isLoopbackUrl(cfg().base_url);
    badge.textContent = local ? "LOCAL" : "REMOTE";
    badge.dataset.remote = String(!local);
    caution.hidden = local || cfg().remote_policy !== "allow_remote";
  };
  const tracked = [enabledIn, baseUrlIn, apiKeyIn, modelIn, effortSel, tempIn, maxTokIn, timeoutIn, sysPromptIn];

  const setBusy = (on) => {
    fetchBtn.disabled = on;
    testBtn.disabled = on;
    profileFetchBtn.disabled = on;
    profileTestBtn.disabled = on;
    comfy?.setBusy(on);
    saveBtn.disabled = on;
  };
  comfy = createComfyUiSection({ doc, model, invoke, subscribeDanbooru, subscribeCpuImage, onError, translateNames, setBusy });

  const syncFromDraft = () => {
    const c = cfg();
    enabledIn.checked = !!c.enabled;
    baseUrlIn.value = c.base_url ?? "";
    apiKeyIn.value = c.api_key ?? "";
    modelIn.value = c.model ?? "";
    effortSel.value = c.reasoning_effort ?? "";
    tempIn.value = c.temperature ?? "";
    maxTokIn.value = c.max_tokens ?? "";
    timeoutIn.value = c.timeout_secs ?? 60;
    sysPromptIn.value = c.system_prompt ?? "";
    policy.value = c.remote_policy ?? "local_only";
    mask.checked = c.mask_sensitive ?? true;
    warmup.checked = c.warmup_on_load ?? false;
    translateLang.value = c.translate_lang ?? "ja";
    syncEndpoint();
    syncProfile();
    syncSavedPresets();
    comfy.sync();
    tracked.forEach((ctrl) => ctrl.classList.remove("invalid"));
  };
  syncFromDraft();

  const bind = (input, key, read = () => input.value) => {
    const evt = input.type === "checkbox" || input.tagName === "SELECT" ? "change" : "input";
    input.addEventListener(evt, () => {
      input.classList.toggle("invalid", Boolean(input.validity?.badInput) || !model.set(key, read()));
    });
  };
  bind(enabledIn, "enabled", () => enabledIn.checked);
  bind(baseUrlIn, "base_url");
  bind(policy, "remote_policy");
  bind(mask, "mask_sensitive", () => mask.checked);
  bind(warmup, "warmup_on_load", () => warmup.checked);
  bind(translateLang, "translate_lang");
  baseUrlIn.addEventListener("input", syncEndpoint);
  policy.addEventListener("change", syncEndpoint);
  bind(apiKeyIn, "api_key");
  bind(modelIn, "model");
  bind(effortSel, "reasoning_effort");
  bind(tempIn, "temperature");
  bind(maxTokIn, "max_tokens");
  bind(timeoutIn, "timeout_secs");
  bind(sysPromptIn, "system_prompt");

  const renderTestResult = (box, ok, title, lines = []) => {
    box.className = `llm-test-result ${ok ? "ok" : "err"}`;
    box.replaceChildren(el(doc, "div", { class: "llm-meta", text: title }));
    for (const line of lines) {
      if (line) box.appendChild(el(doc, "div", { class: "llm-reply", text: line }));
    }
  };
  const showResult = (ok, title, lines = []) => renderTestResult(resultBox, ok, title, lines);
  const formatConnectionTestOutcome = (res) => {
    if (res.ok) {
      const tok = res.usage ? ` / トークン: ${res.usage.total_tokens} (入力 ${res.usage.prompt_tokens}, 出力 ${res.usage.completion_tokens})` : "";
      const cnt = res.models_count != null ? ` / 公開モデル数: ${res.models_count}` : "";
      const meta = `成功 (${res.elapsed_ms} ms) — モデル: ${res.model}${tok}${cnt}`;
      const lines = [res.reply ? `応答: ${res.reply}` : "応答: (空文字)"];
      if (res.reasoning_content) lines.push(`推論: ${res.reasoning_content}`);
      return { ok: true, title: meta, lines };
    }
    return { ok: false, title: `失敗 (${res.elapsed_ms} ms)`, lines: [res.error ?? "不明なエラー"] };
  };

  const presetRow = el(doc, "div", { class: "llm-presets" }, el(doc, "span", { class: "llm-preset-label", text: "プリセット:" }));
  for (const p of LLM_PRESETS) {
    presetRow.appendChild(el(doc, "button", {
      type: "button",
      text: p.label,
      onclick: () => { model.applyPreset(p.id); syncFromDraft(); },
    }));
  }

  savedPresetSaveBtn.addEventListener("click", () => {
    const res = model.saveNamedPreset(savedPresetNameIn.value);
    if (!res.ok) {
      savedPresetStatus.textContent = res.error;
      return;
    }
    savedPresetNameIn.value = "";
    syncSavedPresets(res.name);
    savedPresetStatus.textContent = `プリセット「${res.name}」を保存候補に追加しました（「保存」で確定）`;
  });
  savedPresetApplyBtn.addEventListener("click", () => {
    const name = savedPresetSel.value;
    if (!name || !model.applySavedPreset(name)) return;
    syncFromDraft();
    savedPresetStatus.textContent = `プリセット「${name}」を適用しました`;
  });
  savedPresetDeleteBtn.addEventListener("click", () => {
    const name = savedPresetSel.value;
    if (!name || !model.deleteSavedPreset(name)) return;
    syncSavedPresets("");
    savedPresetStatus.textContent = `プリセット「${name}」を削除しました`;
  });
  const savedPresetBox = el(doc, "div", { class: "llm-saved-presets" },
    el(doc, "div", { class: "row" },
      el(doc, "span", { class: "llm-preset-label", text: "保存済みプリセット:" }),
      savedPresetSel, savedPresetApplyBtn, savedPresetDeleteBtn),
    el(doc, "div", { class: "row" }, savedPresetNameIn, savedPresetSaveBtn),
    savedPresetStatus,
  );

  fetchBtn.addEventListener("click", async () => {
    setBusy(true);
    try {
      const list = await model.fetchModels();
      if (list === null) return;
      fillPicker(doc, modelList, list.map((item) => item.id));
      if (list.length === 0) {
        showResult(false, "モデルが見つかりません（0 件）", ["LM Studio 等でモデルをロードしてから再度取得してください。"]);
      } else {
        showResult(true, `モデル一覧を取得しました（${list.length} 件）`, [list.map((x) => x.id).join(", ")]);
      }
    } catch (e) {
      showResult(false, "モデル取得に失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  testBtn.addEventListener("click", async () => {
    setBusy(true);
    showResult(true, "接続テスト実行中…");
    try {
      const prompt = testPromptIn.value;
      const res = await model.testConnection(prompt);
      if (res === null) { resultBox.classList.add("hidden"); return; }
      const formatted = formatConnectionTestOutcome(res);
      showResult(formatted.ok, formatted.title, formatted.lines);
    } catch (e) {
      showResult(false, "接続テストに失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  profileFetchBtn.addEventListener("click", async () => {
    const profileKey = profileSelect.value;
    setBusy(true);
    try {
      const list = await model.fetchModels(false, profileKey);
      if (list === null) return;
      fillPicker(doc, profileModelList, list.map((item) => item.id));
      if (list.length === 0) {
        renderTestResult(profileResultBox, false, "モデルが見つかりません（0 件）", ["LM Studio 等でモデルをロードしてから再度取得してください。"]);
      } else {
        renderTestResult(profileResultBox, true, `モデル一覧を取得しました（${list.length} 件）`, [list.map((x) => x.id).join(", ")]);
      }
    } catch (e) {
      renderTestResult(profileResultBox, false, "モデル取得に失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  profileTestBtn.addEventListener("click", async () => {
    const profileKey = profileSelect.value;
    setBusy(true);
    renderTestResult(profileResultBox, true, "接続テスト実行中…");
    try {
      const res = await model.testConnection(testPromptIn.value, false, profileKey);
      if (res === null) { profileResultBox.classList.add("hidden"); return; }
      const formatted = formatConnectionTestOutcome(res);
      renderTestResult(profileResultBox, formatted.ok, formatted.title, formatted.lines);
    } catch (e) {
      renderTestResult(profileResultBox, false, "接続テストに失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  const grid = el(doc, "div", { class: "cfg-grid" },
    el(doc, "div", { class: "cfg-row bool" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-enabled", class: "cfg-label", text: "LLM 接続機能を有効にする" })),
      el(doc, "div", { class: "cfg-control" }, enabledIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-base-url", class: "cfg-label", text: "エンドポイント URL" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "OpenAI 互換の /v1 ベース URL" }))),
      el(doc, "div", { class: "cfg-control" }, baseUrlIn, badge)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-api-key", class: "cfg-label", text: "API キー" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "認証不要なローカル LLM では空欄" }))),
      el(doc, "div", { class: "cfg-control" }, apiKeyIn, toggleKeyBtn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-model", class: "cfg-label", text: "モデル名" })),
      el(doc, "div", { class: "cfg-control" }, modelIn, modelList, fetchBtn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-reasoning", class: "cfg-label", text: "reasoning_effort" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "思考モード制御（LM Studio / ローカル時は none 推奨）" }))),
      el(doc, "div", { class: "cfg-control" }, effortSel)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-temperature", class: "cfg-label", text: "temperature (0.0〜2.0)" })),
      el(doc, "div", { class: "cfg-control" }, tempIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-max-tokens", class: "cfg-label", text: "max_tokens" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "目安: 通常 512〜1024 / 思考オン・診断用途は 2048 以上（診断・構造化出力時は自動で底上げ）" }))),
      el(doc, "div", { class: "cfg-control" }, maxTokIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-timeout", class: "cfg-label", text: "タイムアウト（秒）" })),
      el(doc, "div", { class: "cfg-control" }, timeoutIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-system-prompt", class: "cfg-label", text: "システムプロンプト" })),
      el(doc, "div", { class: "cfg-control" }, sysPromptIn)),
  );

  const testBox = el(doc, "div", { class: "llm-test-box" },
    el(doc, "div", { class: "row" }, testPromptIn, testBtn),
    resultBox);

  m.body.append(presetRow, savedPresetBox, grid,
    el(doc, "label", { class: "llm-profile-field", text: "外部送信ポリシー" }, policy),
    el(doc, "label", { class: "row" }, mask, "プレイヤー名（主人公の名前）・ユーザーパスを送信前にマスク"),
    el(doc, "label", { class: "llm-profile-field", text: "翻訳・字幕の翻訳先" }, translateLang),
    el(doc, "label", { class: "row" }, warmup, "ゲームを開いたらモデルを先読みする（ローカル接続のみ）"),
    caution, profiles, comfy.element, testBox,
  );
  saveBtn.addEventListener("click", async () => {
    if ([...tracked, ...profileControls.map(({ control }) => control), ...comfy.tracked].some((ctrl) => ctrl.classList.contains("invalid"))) {
      onError?.(new Error("入力値にエラーがあります。赤枠の項目を確認してください。"));
      return;
    }
    setBusy(true);
    try {
      const saved = await model.save();
      m.close();
      onSaved?.(saved);
    } catch (e) {
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });
  m.foot.append(
    el(doc, "button", { type: "button", id: "llm-cancel", text: "キャンセル", onclick: m.close }),
    saveBtn,
  );
  baseUrlIn.focus?.();
  // 1-click recovery: jump to the image generation section (opened) or refetch the model list right away.
  if (section === "comfyui") {
    comfy.element.open = true;
    comfy.element.scrollIntoView?.({ block: "start" });
  } else if (section === "models") fetchBtn.click();
  return { model, modal: m };
}

// ------------------------------------------------------------------ Structured LLM error / warning UX

/** Button labels of the 1-click recovery actions (`RecoveryAction` in ui_error.rs). */
export const RECOVERY_LABELS = {
  retry: "再試行",
  open_llm_settings: "LLM 接続設定を開く",
  refresh_models: "モデル一覧を再取得",
  switch_offline: "一時オフライン",
  open_comfy_settings: "画像生成設定を開く",
};

const TRANSIENT_KINDS = new Set(["timeout", "connection_refused", "rate_limited", "server_error", "http"]);

/** Text of a `UiMessage` (Japanese fallback until the 5-language dictionaries land). */
export function uiMessageText(message) {
  if (!message) return "";
  if (typeof message === "string") return message;
  return message.fallback_ja || message.code || "";
}

/** Recovery actions to offer for a `UiErrorDetail`, most relevant first. */
export function recoveryActionsFor(detail) {
  if (!detail) return [];
  const actions = [];
  const add = (action) => { if (action && RECOVERY_LABELS[action] && !actions.includes(action)) actions.push(action); };
  add(detail.recovery);
  if (detail.retryable) add("retry");
  const comfy = String(detail.message?.code ?? "").startsWith("comfy.");
  if (comfy) add("open_comfy_settings");
  else if (detail.kind === "model_not_found") add("open_llm_settings");
  if (!comfy && TRANSIENT_KINDS.has(detail.kind)) add("switch_offline");
  return actions;
}

/** Banner model for a failed `AiCallOutcome` (null when there is nothing structured to show). */
export function errorBannerModel(result) {
  const detail = result?.error_detail;
  if (!detail) return null;
  return {
    kind: detail.kind,
    code: detail.message?.code ?? "",
    text: uiMessageText(detail.message) || result.error || "",
    actions: recoveryActionsFor(detail),
  };
}

function node(doc, tag, className, text) {
  const element = doc.createElement(tag);
  if (className) element.className = className;
  if (text != null) element.textContent = text;
  return element;
}

/**
 * Renders a structured error banner (cause + 1-click recovery buttons) into `host`.
 * `handlers` maps a recovery action to a callback; actions without a handler are omitted.
 */
export function renderErrorBanner(doc, host, result, handlers = {}) {
  const model = errorBannerModel(result);
  host.replaceChildren();
  if (!model) return null;
  const banner = node(doc, "div", "llm-error-banner");
  banner.setAttribute("role", "alert");
  banner.dataset.kind = model.kind;
  banner.dataset.code = model.code;
  banner.appendChild(node(doc, "p", "llm-error-cause", model.text));
  const actions = node(doc, "div", "llm-error-actions");
  for (const action of model.actions) {
    if (!handlers[action]) continue;
    const button = node(doc, "button", "llm-recovery", RECOVERY_LABELS[action]);
    button.type = "button";
    button.dataset.action = action;
    button.addEventListener("click", () => {
      host.replaceChildren();
      return handlers[action]();
    });
    actions.appendChild(button);
  }
  const dismiss = node(doc, "button", "llm-error-dismiss", "閉じる");
  dismiss.type = "button";
  dismiss.addEventListener("click", () => host.replaceChildren());
  actions.appendChild(dismiss);
  banner.appendChild(actions);
  host.appendChild(banner);
  return banner;
}

/** Non-intrusive warning badges for `AiCallOutcome.warnings` (identical warnings are merged). */
export function renderWarningBadges(doc, host, warnings) {
  host.replaceChildren();
  const seen = new Map();
  for (const warning of warnings ?? []) {
    const text = uiMessageText(warning);
    if (!text) continue;
    const key = `${warning.code ?? ""}|${text}`;
    if (seen.has(key)) { seen.get(key).count++; continue; }
    seen.set(key, { warning, text, count: 1 });
  }
  for (const { warning, text, count } of seen.values()) {
    const badge = node(doc, "span", "llm-warning-badge", count > 1 ? `⚠ ${text} ×${count}` : `⚠ ${text}`);
    badge.title = text;
    if (warning.code) badge.dataset.code = warning.code;
    host.appendChild(badge);
  }
  return seen.size;
}

/** Banner shown while the circuit breaker (or the manual offline switch) pauses live subtitles. */
export function renderCircuitBanner(doc, host, { paused, offline, failures } = {}, onResume) {
  host.replaceChildren();
  if (!paused && !offline) return null;
  const banner = node(doc, "div", "llm-circuit-banner");
  banner.setAttribute("role", "status");
  banner.appendChild(node(doc, "p", "", offline
    ? "一時オフライン中です。リアルタイム字幕などの自動送信を止めています。"
    : `LLM への接続に ${failures || 3} 回続けて失敗したため、リアルタイム字幕を一時停止しました。`));
  const resume = node(doc, "button", "llm-circuit-resume", offline ? "オンラインに戻す" : "字幕を再開");
  resume.type = "button";
  resume.addEventListener("click", () => onResume?.());
  banner.appendChild(resume);
  host.appendChild(banner);
  return banner;
}

const SECRET_PATTERNS = [
  [/\b(sk|pk|rk)-[A-Za-z0-9_-]{6,}/g, "<redacted>"],
  [/\b(Bearer)\s+[A-Za-z0-9._~+/=-]{6,}/gi, "$1 <redacted>"],
  [/("?(?:api[_-]?key|authorization|token|secret)"?\s*[:=]\s*"?)[^"\s,}]+/gi, "$1<redacted>"],
];

/** Masks API keys, bearer tokens and the given secrets so a trace can be shared safely. */
export function redactSecrets(text, secrets = []) {
  let out = String(text ?? "");
  for (const secret of secrets) {
    if (secret && String(secret).length >= 4) out = out.split(String(secret)).join("<redacted>");
  }
  for (const [pattern, replacement] of SECRET_PATTERNS) out = out.replace(pattern, replacement);
  return out;
}

/** Trace filter: `all`, `error` (failed requests) or `warning` (warnings or fallback). */
export function filterTraces(traces, filter = "all") {
  const list = Array.isArray(traces) ? traces : [];
  if (filter === "error") return list.filter((t) => t.error || t.error_detail);
  if (filter === "warning") return list.filter((t) => (t.warnings?.length ?? 0) > 0 || t.fallback_reason);
  return list;
}

/** Formats token counts and throughput for a single trace entry. */
export function formatTraceMetrics(trace) {
  const hasPrompt = Number.isFinite(trace?.prompt_tokens);
  const hasCompletion = Number.isFinite(trace?.completion_tokens);
  const hasTokens = hasPrompt || hasCompletion;
  const hasTps = Number.isFinite(trace?.tokens_per_sec) && trace.tokens_per_sec > 0;
  if (hasTokens && hasTps) {
    return `入力 ${trace.prompt_tokens ?? 0} / 出力 ${trace.completion_tokens ?? 0} tok (${Number(trace.tokens_per_sec).toFixed(1)} tok/s)`;
  }
  if (hasTokens) return `入力 ${trace.prompt_tokens ?? 0} / 出力 ${trace.completion_tokens ?? 0} tok`;
  if (hasTps) return `${Number(trace.tokens_per_sec).toFixed(1)} tok/s`;
  return "";
}

/** Aggregates token counts, average tok/s and average latency across trace entries. */
export function summarizeTraces(traces) {
  const list = Array.isArray(traces) ? traces : [];
  let totalPromptTokens = 0;
  let totalCompletionTokens = 0;
  let hasTokens = false;
  let tpsSum = 0;
  let tpsCount = 0;
  let elapsedSum = 0;
  let elapsedCount = 0;
  for (const t of list) {
    if (Number.isFinite(t?.prompt_tokens)) { totalPromptTokens += t.prompt_tokens; hasTokens = true; }
    if (Number.isFinite(t?.completion_tokens)) { totalCompletionTokens += t.completion_tokens; hasTokens = true; }
    if (Number.isFinite(t?.tokens_per_sec) && t.tokens_per_sec > 0) { tpsSum += t.tokens_per_sec; tpsCount++; }
    if (Number.isFinite(t?.elapsed_ms)) { elapsedSum += t.elapsed_ms; elapsedCount++; }
  }
  return {
    count: list.length,
    hasTokens,
    totalPromptTokens,
    totalCompletionTokens,
    avgTokensPerSec: tpsCount > 0 ? tpsSum / tpsCount : null,
    avgElapsedMs: elapsedCount > 0 ? elapsedSum / elapsedCount : null,
  };
}

/** Plain-text, redacted rendering of traces for the clipboard. */
export function tracesToText(traces, secrets = []) {
  return redactSecrets(filterTraces(traces).map((t) => {
    const hasTokens = t.prompt_tokens != null || t.completion_tokens != null;
    const hasTps = Number.isFinite(t.tokens_per_sec) && t.tokens_per_sec > 0;
    const tokenLine = hasTokens || hasTps
      ? `tokens: in=${t.prompt_tokens ?? 0} out=${t.completion_tokens ?? 0}${hasTps ? ` (${Number(t.tokens_per_sec).toFixed(1)} tok/s)` : ""}`
      : null;
    return [
      `[${t.feature ?? ""}] ${[t.profile, t.model].filter(Boolean).join(" / ")} ${t.elapsed_ms ?? 0} ms ${t.is_remote ? "remote" : "local"}`,
      tokenLine,
      t.error_detail && `error_kind: ${t.error_detail.kind}`,
      t.error && `error: ${t.error}`,
      t.fallback_reason && `fallback: ${t.fallback_reason}`,
      ...(t.warnings ?? []).map((w) => `warning: ${uiMessageText(w)}`),
      t.prompt_summary && `prompt: ${t.prompt_summary}`,
      t.raw_snippet && `raw: ${t.raw_snippet}`,
      t.validated_snippet && `validated: ${t.validated_snippet}`,
    ].filter(Boolean).join("\n");
  }).join("\n\n"), secrets);
}
