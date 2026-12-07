// comfy-panel.mjs — ComfyUI illustration tab, gallery, character appearance tags, and Danbooru panel.

import { appendAiText } from "./ai-panel.mjs";

const ROLE_LABELS = { target: "相手", companion: "同室", assistant: "助手" };
const STYLE_HINT = { tags: "Danbooru タグ", mixed: "タグ＋短文", natural: "自然文" };

export function scenePromptStatus(data) {
  const style = { tags: "Danbooru タグ", mixed: "タグ＋短文", natural: "自然文" }[data.prompt_style];
  const base = data.summary_ja ? `場面: ${data.summary_ja}` : "プロンプトを作成しました";
  return style ? `${base}（形式: ${style}）` : base;
}

/** Short status line for a classified ComfyUI failure (`LlmErrorKind`). */
export function comfyErrorHint(kind) {
  switch (kind) {
    case "timeout": return "ComfyUI の画像生成がタイムアウトしました";
    case "connection_refused": return "ComfyUI に接続できません（起動しているか確認してください）";
    case "model_not_found": return "ComfyUI のモデルまたはノードが見つかりません";
    default: return "ComfyUI でエラーが発生しました";
  }
}

export function createComfyPanel({
  doc, $, invoke, getAssetBaseUrl, isLoaded, runAi, isChannelRequestActive, guarded, toast,
}) {
  let comfyImages = [];
  let selectedComfyId = null;
  let comfyRead = 0;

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
    if (status && detail?.message?.code?.startsWith("comfy.")) status.textContent = comfyErrorHint(detail.kind);
    return true;
  }
  function clearComfyError() { comfyErrorHost?.replaceChildren(); }

  function onComfyProgress(payload) {
    if (!payload) return;
    if (!isChannelRequestActive("image", payload.request_id)) return;
    if (payload.message) $("ai-image-status").textContent = payload.message;
  }

  function renderComfyGallery() {
    const selected = comfyImages.find((item) => item.id === selectedComfyId) ?? comfyImages[0] ?? null;
    selectedComfyId = selected?.id ?? null;
    $("ai-image-save").disabled = !selected;
    $("ai-image-clear").disabled = comfyImages.length === 0;
    const preview = $("ai-image-preview");
    preview.classList.toggle("hidden", !selected);
    const assetBaseUrl = getAssetBaseUrl();
    if (selected) {
      const imgEl = $("ai-image-img");
      imgEl.src = `${assetBaseUrl}${selected.asset_path}`;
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

  // The Japanese summary of the last drafted prompt, attached to the image while the prompt is unchanged.
  let draftedPrompt = null;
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
    return runAi("image", "generate_comfyui_image", "generate_comfyui_image", {
      prompt,
      negative,
      auto_prompt: false,
    }, {
      output: $("ai-image-status"),
      onError: onComfyError,
      onData: (img) => {
        clearComfyError();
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

  function syncLoaded(loaded) {
    $("ai-image-draft").disabled = !loaded;
  }

  syncLoaded(isLoaded());

  return {
    onComfyProgress,
    refreshImages: refreshComfyImages,
    syncLoaded,
  };
}
