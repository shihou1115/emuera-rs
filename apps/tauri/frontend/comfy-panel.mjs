// comfy-panel.mjs — ComfyUI illustration tab, gallery, character appearance tags, and Danbooru panel.

import { appendAiText } from "./ai-panel.mjs";
import { usesCpuImage } from "./dialogs-comfyui.mjs";
import { openModal } from "./dialogs-modal.mjs";
import { isLoopbackUrl, isUnsafeForAiAuto } from "./ui.mjs";

const ROLE_LABELS = { target: "相手", companion: "同室", assistant: "助手" };
const STYLE_HINT = { tags: "Danbooru タグ", mixed: "タグ＋短文", natural: "自然文" };
const DEFAULT_AUTO_ILLUSTRATE_COOLDOWN_MS = 15_000;
/** Rest between automatic pictures on the CPU engine, counted from the end of the last one. */
const CPU_AUTO_ILLUSTRATE_COOLDOWN_MS = 60_000;
const AUTO_ILLUSTRATE_MIN_LINES = 3;

export function parseImageSize(value) {
  const m = /^(\d{2,4})x(\d{2,4})$/i.exec(String(value ?? "").trim());
  if (!m) return { width: null, height: null };
  const width = Number(m[1]);
  const height = Number(m[2]);
  if (width < 64 || width > 4096 || height < 64 || height > 4096) return { width: null, height: null };
  return { width, height };
}

export function parseImageSeed(value) {
  const s = String(value ?? "").trim();
  if (!s) return null;
  const n = Number(s);
  if (!Number.isSafeInteger(n) || n < 0) return null;
  return n;
}

function canSendAutoUrl(url, policy) {
  return policy === "allow_remote" || isLoopbackUrl(url);
}

function canSendAutoImage(comfyui) {
  return usesCpuImage(comfyui) || canSendAutoUrl(comfyui.base_url, comfyui.remote_policy);
}

function autoImageEnabled(config) {
  return config?.comfyui?.enabled && (config.comfyui.light_prompt || config.enabled);
}

function autoEndpointsAllowed(config) {
  if (!canSendAutoImage(config.comfyui)) return false;
  if (config.comfyui.light_prompt) return true;
  const profile = config.profiles?.image_prompt ?? config.profiles?.structured_json;
  return canSendAutoUrl(profile?.base_url ?? config.base_url, config.remote_policy);
}

export function canAutoIllustrate(state, config, { paused = false, offline = false } = {}) {
  if (offline || (paused && !config?.comfyui?.light_prompt)) return false;
  if (!state?.snapshot?.loaded || !state.pending || state.busy || state.quit) return false;
  if (isUnsafeForAiAuto(state.pending, state.aiInputSensitive)) return false;
  if (!autoImageEnabled(config)) return false;
  return autoEndpointsAllowed(config);
}

export function sceneChangeSignature(plainText) {
  const meaningful = String(plainText ?? "")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0 && /[\p{L}\p{N}]/u.test(line));
  return {
    meaningfulLines: meaningful.length,
    tailKey: meaningful.slice(-6).join("\n"),
  };
}

export function scenePromptStatus(data) {
  const style = { tags: "Danbooru タグ", mixed: "タグ＋短文", natural: "自然文" }[data.prompt_style];
  const base = data.summary_ja ? `場面: ${data.summary_ja}` : "プロンプトを作成しました";
  return style ? `${base}（形式: ${style}）` : base;
}

/** Short status line for a classified image generation failure (`LlmErrorKind` and message code). */
export function comfyErrorHint(kind, code = "") {
  if (code === "comfy.error.cpu_setup") return "CPU 画像生成の設定を確認してください";
  if (code.startsWith("comfy.error.cpu")) return "CPU での画像生成に失敗しました";
  switch (kind) {
    case "timeout": return "ComfyUI の画像生成がタイムアウトしました";
    case "connection_refused": return "ComfyUI に接続できません（起動しているか確認してください）";
    case "model_not_found": return "ComfyUI のモデルまたはノードが見つかりません";
    default: return "ComfyUI でエラーが発生しました";
  }
}

export function createComfyPanel({
  doc, $, invoke, getAssetBaseUrl, isLoaded, runAi, isChannelRequestActive, hasChannelRequest,
  getPlainLog, guarded, toast, now = () => Date.now(), autoIllustrateCooldownMs = DEFAULT_AUTO_ILLUSTRATE_COOLDOWN_MS,
  cpuAutoIllustrateCooldownMs = CPU_AUTO_ILLUSTRATE_COOLDOWN_MS,
}) {
  let comfyImages = [];
  let selectedComfyId = null;
  let comfyRead = 0;
  let autoIllustrate = false;
  let autoBaseline = null;
  let lastAutoAt = 0;
  let cachedConfig = null;

  // ComfyUI の構造化エラー (タイムアウト / 接続拒否 / モデル・ノード未検出) を画像タブ内に表示する。
  let comfyErrorHost = null;
  function comfyErrorArea() {
    if (!comfyErrorHost) {
      comfyErrorHost = doc.createElement("div");
      comfyErrorHost.className = "comfy-error-area";
      ($("ai-image") ?? $("ai-image-status")?.parentNode)?.prepend(comfyErrorHost);
    }
    return comfyErrorHost;
  }
  /** `runAi` error hook: shows the banner with ComfyUI recovery buttons next to the image tools. */
  function onComfyError(detail, result, renderInto) {
    if (!renderInto) return false;
    renderInto(comfyErrorArea());
    const status = $("ai-image-status");
    if (status && detail?.message?.code?.startsWith("comfy.")) status.textContent = comfyErrorHint(detail.kind, detail.message.code);
    return true;
  }
  function clearComfyError() { comfyErrorHost?.replaceChildren(); }

  function setProgressBar(step, maxSteps) {
    const bar = $("ai-image-progress");
    if (!bar) return;
    if (step != null && maxSteps > 0) {
      bar.max = maxSteps;
      bar.value = Math.min(Math.max(step, 0), maxSteps);
      bar.classList?.remove("hidden");
    } else {
      bar.value = 0;
      bar.classList?.add("hidden");
    }
  }

  function clearProgressBar() { setProgressBar(null, null); }

  function onComfyProgress(payload) {
    if (!payload) return;
    if (!isChannelRequestActive("image", payload.request_id)) return;
    const status = $("ai-image-status");
    if (payload.message && status) status.textContent = payload.message;
    if (payload.step != null && payload.max_steps > 0) {
      setProgressBar(payload.step, payload.max_steps);
    }
  }

  function renderComfyGallery() {
    const selected = comfyImages.find((item) => item.id === selectedComfyId) ?? comfyImages[0] ?? null;
    selectedComfyId = selected?.id ?? null;
    const saveBtn = $("ai-image-save");
    const clearBtn = $("ai-image-clear");
    const reuseBtn = $("ai-image-reuse");
    const zoomBtn = $("ai-image-zoom");
    if (saveBtn) saveBtn.disabled = !selected;
    if (clearBtn) clearBtn.disabled = comfyImages.length === 0;
    if (reuseBtn) reuseBtn.disabled = !selected;
    if (zoomBtn) zoomBtn.disabled = !selected;
    const preview = $("ai-image-preview");
    preview.classList.toggle("hidden", !selected);
    const assetBaseUrl = getAssetBaseUrl();
    if (selected) {
      const imgEl = $("ai-image-img");
      imgEl.src = `${assetBaseUrl}${selected.asset_path}`;
      imgEl.alt = selected.summary_ja || selected.prompt || "生成画像";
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
      thumbImg.src = `${assetBaseUrl}${item.asset_path}`;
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

  function currentRequestOptions() {
    const { width, height } = parseImageSize($("ai-image-size")?.value);
    const seed = parseImageSeed($("ai-image-seed")?.value);
    return { width, height, seed };
  }

  function openLightbox() {
    const selected = comfyImages.find((item) => item.id === selectedComfyId) ?? comfyImages[0] ?? null;
    if (!selected) return;
    let onKey;
    const m = openModal(doc, selected.summary_ja || "生成画像プレビュー", {
      wide: true,
      onClose: () => { if (onKey) doc.removeEventListener?.("keydown", onKey, true); },
    });
    const img = doc.createElement("img");
    img.className = "ai-image-lightbox-img";
    img.src = `${getAssetBaseUrl()}${selected.asset_path}`;
    img.alt = selected.summary_ja || selected.prompt || "生成画像";
    m.body.appendChild(img);
    const cap = doc.createElement("p");
    cap.className = "ai-image-status";
    cap.textContent = `${selected.width}×${selected.height} / seed=${selected.seed} / ${selected.elapsed_ms} ms${selected.prompt ? `\n${selected.prompt}` : ""}`;
    m.body.appendChild(cap);
    const closeBtn = doc.createElement("button");
    closeBtn.type = "button";
    closeBtn.textContent = "閉じる";
    onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        m.close();
      }
    };
    doc.addEventListener?.("keydown", onKey, true);
    closeBtn.addEventListener("click", () => m.close());
    m.foot.appendChild(closeBtn);
  }

  function runAutoGenerate({ automatic = false } = {}) {
    const hint = $("ai-image-hint")?.value.trim() || null;
    const { width, height, seed } = currentRequestOptions();
    // Automatic pictures on the CPU stay small and quick, whatever size is picked for manual ones.
    const quick = automatic && usesCpuImage(cachedConfig?.comfyui);
    return runAi("image", "generate_comfyui_image", "generate_comfyui_image", {
      prompt: "",
      negative: null,
      auto_prompt: true,
      instruction: hint,
      width: quick ? null : width,
      height: quick ? null : height,
      ...(quick ? { quality: "fast" } : {}),
      seed: automatic ? null : seed,
    }, {
      automatic,
      output: $("ai-image-status"),
      onError: (detail, result, renderInto) => {
        clearProgressBar();
        return onComfyError(detail, result, renderInto);
      },
      onData: (img) => {
        clearComfyError();
        clearProgressBar();
        if (img.prompt && $("ai-image-prompt")) $("ai-image-prompt").value = img.prompt;
        if (img.negative && $("ai-image-negative")) $("ai-image-negative").value = img.negative;
        upsertComfyImage(img);
        if ($("ai-image-status")) $("ai-image-status").textContent = `生成完了 (${img.width}×${img.height}, ${img.elapsed_ms} ms)`;
      },
    });
  }

  // The Japanese summary of the last drafted prompt, attached to the image while the prompt is unchanged.
  let draftedPrompt = null;
  $("ai-image-auto-generate")?.addEventListener("click", () => runAutoGenerate());
  $("ai-image-save-scene")?.addEventListener("click", () => guarded(async () => {
    const path = await invoke("save_scene_log", {});
    if (path) toast(`場面ログを保存しました: ${path}`, 4000);
  }));
  $("ai-image-seed-random")?.addEventListener("click", () => {
    const seedIn = $("ai-image-seed");
    if (seedIn) seedIn.value = "";
  });
  $("ai-image-reuse")?.addEventListener("click", () => {
    const selected = comfyImages.find((item) => item.id === selectedComfyId) ?? comfyImages[0] ?? null;
    if (!selected) return;
    if ($("ai-image-prompt")) $("ai-image-prompt").value = selected.prompt ?? "";
    if ($("ai-image-negative")) $("ai-image-negative").value = selected.negative ?? "";
    if ($("ai-image-seed")) $("ai-image-seed").value = selected.seed != null ? String(selected.seed) : "";
    const sizeSel = $("ai-image-size");
    if (sizeSel) {
      const candidate = `${selected.width}x${selected.height}`;
      const hasOption = [...(sizeSel.options ?? [])].some((o) => o.value === candidate);
      sizeSel.value = hasOption ? candidate : "";
    }
    if ($("ai-image-status")) $("ai-image-status").textContent = "選択中の画像の設定を入力欄へ復元しました";
  });
  $("ai-image-zoom")?.addEventListener("click", openLightbox);
  $("ai-image-img")?.addEventListener("click", openLightbox);
  $("ai-image-open-temp")?.addEventListener("click", () => guarded(async () => {
    const dir = await invoke("open_comfyui_temp_dir", {});
    if (dir) toast(`一時保存フォルダを開きました: ${dir}`, 4000);
  }));
  $("ai-image-auto-mode")?.addEventListener("change", () => guarded(async () => {
    const box = $("ai-image-auto-mode");
    autoIllustrate = !!box?.checked;
    if (!autoIllustrate) {
      autoBaseline = null;
      if ($("ai-image-status")) $("ai-image-status").textContent = "自動挿絵 OFF";
      return;
    }
    if (!cachedConfig) {
      try { cachedConfig = await invoke("get_llm_config", {}); } catch { /* ignore */ }
    }
    if (!autoImageEnabled(cachedConfig)) {
      toast("画像生成を有効にし、軽量モードを選ぶか LLM を有効にしてください");
    } else if (!autoEndpointsAllowed(cachedConfig)) {
      toast("自動挿絵はローカル接続または「常に許可」設定時のみ動作します");
    }
    autoBaseline = sceneChangeSignature(getPlainLog?.() ?? "");
    if ($("ai-image-status")) $("ai-image-status").textContent = "自動挿絵 ON（次の場面変化で生成します）";
  }));
  $("ai-image-draft").addEventListener("click", () => {
    const hint = $("ai-image-hint").value.trim() || null;
    return runAi("image", "generate_scene_prompt", "generate_scene_prompt", { instruction: hint }, {
      output: $("ai-image-status"),
      onError: onComfyError,
      onData: (data) => {
        clearComfyError();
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
    const { width, height, seed } = currentRequestOptions();
    return runAi("image", "generate_comfyui_image", "generate_comfyui_image", {
      prompt,
      negative,
      width,
      height,
      seed,
      auto_prompt: false,
    }, {
      output: $("ai-image-status"),
      onError: (detail, result, renderInto) => {
        clearProgressBar();
        return onComfyError(detail, result, renderInto);
      },
      onData: (img) => {
        clearComfyError();
        clearProgressBar();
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
    if (chara.danbooru_tag) {
      const refresh = doc.createElement("button");
      refresh.type = "button";
      refresh.textContent = "Danbooru から再取得";
      refresh.addEventListener("click", () => guarded(async () => {
        const tag = chara.danbooru_tag;
        refresh.disabled = forget.disabled = true;
        status.textContent = "外見タグを取得中…";
        try {
          const picked = await invoke("danbooru_pick", { name: chara.name, tag, refresh: true });
          if (chara.danbooru_tag !== tag) return;
          chara.danbooru_tags = picked.tags;
          onChange();
          status.textContent = "辞書を更新しました。手入力・保存済みのタグは変更していません。";
        } catch (e) {
          status.textContent = `取得に失敗しました: ${e?.message ?? e}`;
          throw e;
        } finally {
          refresh.disabled = forget.disabled = false;
        }
      }));
      line.appendChild(refresh);
    }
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
    let searchSeq = 0;
    let pickSeq = 0;
    const pick = (tag) => guarded(async () => {
      const seq = ++pickSeq;
      status.textContent = tag ? "外見タグを取得中…" : "";
      try {
        const picked = await invoke("danbooru_pick", { name: chara.name, tag });
        if (seq !== pickSeq) return;
        onPick(picked);
        status.textContent = tag
          ? `Danbooru: ${picked.tag} を登録しました${picked.cached ? "（辞書から）" : ""}。保存しなくても次のプロンプトから使われます`
          : "該当なしとして記録しました";
        panel.hidden = true;
      } catch (e) {
        if (seq === pickSeq) status.textContent = `取得に失敗しました: ${e?.message ?? e}`;
        throw e;
      }
    });
    // Searches each query in turn and lists the character tags found, without duplicates.
    const searchAll = async (queries, seq) => {
      results.replaceChildren(appendAiText(doc, doc.createElement("div"), "span", "検索中…"));
      const found = [];
      for (const q of queries) {
        if (seq !== searchSeq) return null;
        for (const c of (await invoke("danbooru_search", { query: q })) ?? []) {
          if (seq !== searchSeq) return null;
          if (!found.some((f) => f.tag === c.tag)) found.push(c);
        }
      }
      return found;
    };
    const run = (queries = [query.value]) => guarded(async () => {
      const seq = ++searchSeq;
      try {
        const found = await searchAll(queries, seq);
        if (seq !== searchSeq || found === null) return;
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
      } catch (e) {
        if (seq === searchSeq) {
          results.replaceChildren(appendAiText(doc, doc.createElement("div"), "span",
            `検索に失敗しました: ${e?.message ?? e}`));
        }
        throw e;
      }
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
    if ($("ai-image-chars").open && isLoaded()) loadSceneCharacters();
  });

  function maybeAutoIllustrate({ state, config, paused = false, offline = false, plainText = "" } = {}) {
    if (config) cachedConfig = config;
    if (!autoIllustrate) return false;
    if (!canAutoIllustrate(state, config ?? cachedConfig, { paused, offline })) return false;
    if (hasChannelRequest?.("image")) return false;
    const sig = sceneChangeSignature(plainText);
    if (!autoBaseline || sig.meaningfulLines < autoBaseline.meaningfulLines) {
      autoBaseline = sig;
      return false;
    }
    const ts = now();
    const cpu = usesCpuImage((config ?? cachedConfig)?.comfyui);
    if (ts - lastAutoAt < (cpu ? cpuAutoIllustrateCooldownMs : autoIllustrateCooldownMs)) return false;
    if (sig.meaningfulLines - autoBaseline.meaningfulLines < AUTO_ILLUSTRATE_MIN_LINES || sig.tailKey === autoBaseline.tailKey) {
      return false;
    }
    autoBaseline = sig;
    lastAutoAt = ts;
    const run = runAutoGenerate({ automatic: true });
    if (cpu) Promise.resolve(run).catch(() => {}).then(() => { lastAutoAt = now(); });
    return true;
  }

  function resetAutoScene() {
    autoBaseline = null;
    clearProgressBar();
  }

  function onConfigSaved(config) {
    cachedConfig = config ?? null;
  }

  function syncLoaded(loaded) {
    $("ai-image-draft").disabled = !loaded;
    if ($("ai-image-save-scene")) $("ai-image-save-scene").disabled = !loaded;
    if ($("ai-image-auto-generate")) $("ai-image-auto-generate").disabled = !loaded;
  }

  syncLoaded(isLoaded());

  return {
    onComfyProgress,
    refreshImages: refreshComfyImages,
    syncLoaded,
    maybeAutoIllustrate,
    resetAutoScene,
    onConfigSaved,
  };
}
