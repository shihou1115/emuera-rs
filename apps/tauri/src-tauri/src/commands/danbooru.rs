use std::sync::atomic::Ordering;
use crate::ai::*;
use emuera_llm::{
    LlmConfig, DanbooruCandidate, DanbooruClient, DanbooruTranslation, NAME_TRANSLATION_INSTRUCTION, exact_candidate, translated_candidate,
};
use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};

use crate::session::*;
use super::*;

pub(super) fn current_variant(host: &SessionHost) -> SessionResult<String> {
    let (_, game_dir, title) = host.call(|session| Ok(session.variant_context()))?;
    Ok(variant_folder_name(game_dir.as_deref(), &title))
}

pub(super) fn danbooru_client() -> SessionResult<DanbooruClient> {
    DanbooruClient::new().map_err(|e| e.to_string())
}

/// Searches Danbooru character tags for a name. Sends only `query` to danbooru.donmai.us, and
/// only when the player presses the search button.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_search(query: String) -> SessionResult<Vec<DanbooruCandidate>> {
    danbooru_client()?.search_characters(&query).await.map_err(|e| e.to_string())
}

/// Records `tag` as the Danbooru character for the game name `name` in the current variant and
/// returns its appearance tags, from the local dictionary when cached (`refresh` refetches).
/// An empty `tag` records "no Danbooru character" so bulk prefetch skips the name.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_pick(
    host: State<'_, SessionHost>, hub: State<'_, AiHub>, name: String, tag: String, refresh: Option<bool>,
) -> SessionResult<DanbooruPick> {
    danbooru_pick_with(&host, &hub, &danbooru_client()?, &name, &tag, refresh.unwrap_or(false)).await
}

pub async fn danbooru_pick_with(
    host: &SessionHost, hub: &AiHub, client: &DanbooruClient, name: &str, tag: &str, refresh: bool,
) -> SessionResult<DanbooruPick> {
    let (name, tag) = (name.trim(), tag.trim());
    if name.is_empty() {
        return Err("キャラクター名が空です。".into());
    }
    let variant = current_variant(host)?;
    if tag.is_empty() {
        hub.update_danbooru_dict(|dict| dict.set_mapping(&variant, name, ""))?;
        return Ok(DanbooruPick { name: name.into(), tag: String::new(), post_count: 0, tags: String::new(), cached: true });
    }
    let cached = if refresh { None } else { hub.danbooru_dict().characters.get(tag).cloned() };
    let (appearance, from_cache) = match cached {
        Some(appearance) => (appearance, true),
        None => (client.fetch_appearance(tag).await.map_err(|e| e.to_string())?, false),
    };
    hub.update_danbooru_dict(|dict| {
        dict.set_mapping(&variant, name, &appearance.tag);
        dict.characters.insert(appearance.tag.clone(), appearance.clone());
    })?;
    Ok(DanbooruPick {
        name: name.into(),
        tag: appearance.tag.clone(),
        post_count: appearance.post_count,
        tags: appearance.prompt_tags(),
        cached: from_cache,
    })
}

/// Forgets the Danbooru character chosen for `name` in the current variant.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_forget(host: State<'_, SessionHost>, hub: State<'_, AiHub>, name: String) -> SessionResult<()> {
    let variant = current_variant(&host)?;
    hub.update_danbooru_dict(|dict| dict.forget_mapping(&variant, name.trim()))
}

/// What the settings dialog shows about the dictionary for the loaded game.
#[derive(Debug, Clone, Serialize)]
pub struct DanbooruDictSummary {
    pub loaded: bool,
    pub variant: String,
    /// Names in the game's character CSVs.
    pub names: usize,
    /// Names mapped to a Danbooru character.
    pub resolved: usize,
    /// Names looked up without a match.
    pub unresolved: usize,
    /// Names with an LLM translation.
    pub translated: usize,
    /// Characters cached in the dictionary (all games).
    pub cached_characters: usize,
    pub running: bool,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_dict_summary(host: State<'_, SessionHost>, hub: State<'_, AiHub>) -> SessionResult<DanbooruDictSummary> {
    danbooru_dict_summary_with(&host, &hub)
}

pub fn danbooru_dict_summary_with(host: &SessionHost, hub: &AiHub) -> SessionResult<DanbooruDictSummary> {
    let (loaded, names) = host.call(|session| Ok((session.is_loaded(), session.character_template_names())))?;
    let variant = current_variant(host)?;
    let dict = hub.danbooru_dict();
    let (mut resolved, mut unresolved) = (0, 0);
    let translated = dict.translations.get(&variant).map_or(0, |t| names.iter().filter(|n| t.contains_key(*n)).count());
    for name in &names {
        match dict.mapping(&variant, name) {
            Some("") => unresolved += 1,
            Some(_) => resolved += 1,
            None => {}
        }
    }
    Ok(DanbooruDictSummary {
        loaded,
        variant,
        names: names.len(),
        resolved,
        unresolved,
        translated,
        cached_characters: dict.characters.len(),
        running: hub.danbooru_prefetch_running(),
    })
}

/// Looks up every character CSV name of the loaded game on Danbooru (only when the player starts
/// it from the settings dialog). Names already in the dictionary are skipped; only exact
/// other-name matches are recorded, so ambiguous names stay for manual picking.
#[tauri::command(rename_all = "snake_case")]
pub async fn danbooru_prefetch_start(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, retry_unresolved: Option<bool>,
) -> SessionResult<DanbooruPrefetchProgress> {
    danbooru_prefetch_with(
        &host,
        &hub,
        &danbooru_client()?,
        retry_unresolved.unwrap_or(false),
        std::time::Duration::from_millis(DANBOORU_REQUEST_INTERVAL_MS),
        |progress| { let _ = app.emit("danbooru-progress", progress); },
    )
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub fn danbooru_prefetch_cancel(hub: State<'_, AiHub>) -> bool {
    hub.cancel_danbooru_prefetch()
}

/// Pause between Danbooru requests during bulk prefetch, to stay polite to the public API.
pub(super) const DANBOORU_REQUEST_INTERVAL_MS: u64 = 700;
/// Bulk prefetch stops after this many failed names in a row (offline, blocked, …).
pub(super) const DANBOORU_MAX_CONSECUTIVE_ERRORS: usize = 3;

pub async fn danbooru_prefetch_with(
    host: &SessionHost,
    hub: &AiHub,
    client: &DanbooruClient,
    retry_unresolved: bool,
    interval: std::time::Duration,
    mut on_progress: impl FnMut(&DanbooruPrefetchProgress),
) -> SessionResult<DanbooruPrefetchProgress> {
    let names = host.call_await(|session| Ok(session.character_template_names())).await?;
    if names.is_empty() {
        return Err("ゲームが読み込まれていないか、キャラ CSV に名前がありません。".into());
    }
    let variant = current_variant(host)?;
    let cancel = hub.begin_danbooru_prefetch().ok_or("Danbooru の一括取得はすでに実行中です。")?;
    struct EndGuard<'a>(&'a AiHub);
    impl Drop for EndGuard<'_> {
        fn drop(&mut self) {
            self.0.end_danbooru_prefetch();
        }
    }
    let _end = EndGuard(hub);

    let mut progress = DanbooruPrefetchProgress { total: names.len(), ..Default::default() };
    on_progress(&progress);
    let mut consecutive_errors = 0;
    let mut first_request = true;
    for name in &names {
        if cancel.load(Ordering::Relaxed) {
            progress.cancelled = true;
            break;
        }
        progress.current = name.clone();
        let known = hub.danbooru_dict().mapping(&variant, name).map(str::to_owned);
        if known.as_deref().is_some_and(|tag| !tag.is_empty() || !retry_unresolved) {
            progress.skipped += 1;
            progress.done += 1;
            on_progress(&progress);
            continue;
        }
        if !first_request {
            tokio::time::sleep(interval).await;
        }
        first_request = false;
        match danbooru_resolve_one(hub, client, &variant, name, interval).await {
            Ok(true) => {
                progress.resolved += 1;
                consecutive_errors = 0;
            }
            Ok(false) => {
                progress.unresolved += 1;
                consecutive_errors = 0;
            }
            Err(error) => {
                progress.errors += 1;
                progress.last_error = error;
                consecutive_errors += 1;
            }
        }
        progress.done += 1;
        on_progress(&progress);
        if consecutive_errors >= DANBOORU_MAX_CONSECUTIVE_ERRORS {
            break;
        }
    }
    progress.current.clear();
    progress.finished = true;
    on_progress(&progress);
    Ok(progress)
}

/// Searches one name and records the match (true) or "no match" (false): first the Japanese name
/// against Danbooru's other names, then the LLM translation's queries, if the name was translated.
pub(super) async fn danbooru_resolve_one(
    hub: &AiHub, client: &DanbooruClient, variant: &str, name: &str, interval: std::time::Duration,
) -> Result<bool, String> {
    let translation = hub.danbooru_dict().translations.get(variant).and_then(|t| t.get(name)).cloned().unwrap_or_default();
    let candidates = client.search_characters(name).await.map_err(|e| e.to_string())?;
    let mut best = exact_candidate(name, translation.effective_copyright(), &candidates).map(|c| c.tag.clone());
    if best.is_none() {
        for (query, exact) in translation.queries() {
            tokio::time::sleep(interval).await;
            let found = client.search_characters(&query).await.map_err(|e| e.to_string())?;
            if let Some(hit) = translated_candidate(&query, exact, translation.claimed(), translation.effective_copyright(), &found) {
                best = Some(hit.tag.clone());
                break;
            }
        }
    }
    let Some(best) = best else {
        hub.update_danbooru_dict(|dict| dict.set_mapping(variant, name, ""))?;
        return Ok(false);
    };
    let cached = hub.danbooru_dict().characters.get(&best).cloned();
    let appearance = match cached {
        Some(appearance) => appearance,
        None => {
            tokio::time::sleep(interval).await;
            client.fetch_appearance(&best).await.map_err(|e| e.to_string())?
        }
    };
    hub.update_danbooru_dict(|dict| {
        dict.set_mapping(variant, name, &appearance.tag);
        dict.characters.insert(appearance.tag.clone(), appearance);
    })?;
    Ok(true)
}

/// Names translated per LLM request in bulk mode.
pub(super) const DANBOORU_TRANSLATE_BATCH: usize = 30;

/// Translates game names to Danbooru search terms with the LLM and stores them in the dictionary.
/// With `names`, translates those (again when `retranslate`); without, the next batch of the
/// game's character CSV names that have neither a translation nor a Danbooru character yet.
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn danbooru_translate_names(
    app: AppHandle, host: State<'_, SessionHost>, hub: State<'_, AiHub>, request_id: String,
    names: Option<Vec<String>>, retranslate: Option<bool>, allow_remote: Option<bool>, confirm_token: Option<String>,
) -> SessionResult<AiCallOutcome<DanbooruTranslateResult>> {
    danbooru_translate_names_with_config(
        &host,
        &hub,
        get_llm_config(app),
        request_id,
        names,
        retranslate.unwrap_or(false),
        RemoteApproval { allow_remote: allow_remote.unwrap_or_default(), confirm_token: confirm_token.as_deref() },
    )
    .await
}

pub async fn danbooru_translate_names_with_config(
    host: &SessionHost,
    hub: &AiHub,
    config: impl std::future::Future<Output = SessionResult<LlmConfig>>,
    request_id: String,
    names: Option<Vec<String>>,
    retranslate: bool,
    approval: RemoteApproval<'_>,
) -> SessionResult<AiCallOutcome<DanbooruTranslateResult>> {
    let (epoch, game_dir, title) = host.call_await(|session| Ok(session.variant_context())).await?;
    let variant = variant_folder_name(game_dir.as_deref(), &title);
    let dict = hub.danbooru_dict();
    let pending: Vec<String> = match names {
        Some(names) => names.into_iter().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
            .filter(|n| retranslate || !dict.translations.get(&variant).is_some_and(|t| t.contains_key(n)))
            .collect(),
        None => host.call_await(|session| Ok(session.character_template_names())).await?
            .into_iter()
            .filter(|n| !dict.translations.get(&variant).is_some_and(|t| t.contains_key(n)))
            .filter(|n| dict.mapping(&variant, n).is_none_or(str::is_empty))
            .collect(),
    };
    let batch: Vec<String> = pending.iter().take(DANBOORU_TRANSLATE_BATCH).cloned().collect();
    let remaining = pending.len() - batch.len();
    if batch.is_empty() {
        let done = DanbooruTranslateResult { translated: Vec::new(), remaining: 0, model: String::new() };
        return Ok(AiCallOutcome::success(epoch, done));
    }
    let config = config.await?;
    let path = game_dir.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
    let context = json!({ "title": title, "names": batch }).to_string();
    let string = json!({"type": "string"});
    let entry = object_schema(&[
        ("name", string.clone()),
        ("romaji", string.clone()),
        ("english", string.clone()),
        ("tags", json!({"type": "array", "items": {"type": "string"}, "maxItems": 3})),
        ("copyright", string),
    ]);
    let schema = object_schema(&[
        ("work", json!({"type": "string"})),
        ("characters", json!({"type": "array", "items": entry, "maxItems": DANBOORU_TRANSLATE_BATCH})),
    ]);
    let outcome = hub
        .structured(
            &AiRequest {
                config: &config, id: &request_id, feature: "danbooru_translate_names", epoch,
                allow_remote: approval.allow_remote, confirm_token: approval.confirm_token, context: &context,
                redact: &[path.as_ref()], priority: emuera_llm::LlmPriority::High, preemptible: false,
            },
            NAME_TRANSLATION_INSTRUCTION,
            schema,
            || None,
        )
        .await;
    let mapped = outcome.map(|data| {
        let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().trim().to_owned();
        let ascii_tag = |value: &serde_json::Value| {
            let tag = emuera_llm::normalize_tag(&text(value));
            if tag.is_ascii() { tag } else { String::new() }
        };
        let work = Some(ascii_tag(&data["work"])).filter(|w| !w.is_empty())
            .unwrap_or_else(|| emuera_llm::title_copyright(&title).to_owned());
        let mut found: Vec<(String, DanbooruTranslation)> = Vec::new();
        for item in data["characters"].as_array().into_iter().flatten() {
            let name = text(&item["name"]);
            if !batch.contains(&name) {
                continue;
            }
            // Small models may echo the Japanese name as the reading: use our own kana reading then.
            let romaji = Some(ascii_tag(&item["romaji"])).filter(|r| !r.is_empty())
                .or_else(|| emuera_llm::kana_to_romaji(&name))
                .unwrap_or_default();
            let english = text(&item["english"]);
            let translation = DanbooruTranslation {
                romaji,
                english: if english.is_ascii() { english } else { String::new() },
                tags: item["tags"].as_array().into_iter().flatten().map(ascii_tag)
                    .filter(|t| !t.is_empty()).take(3).collect(),
                copyright: ascii_tag(&item["copyright"]),
                work: work.clone(),
            };
            found.push((name, translation));
        }
        // Names the model skipped are stored empty so bulk mode does not ask for them forever.
        let translated: Vec<DanbooruNameTranslation> = batch.iter().map(|name| {
            let translation = found.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone()).unwrap_or_else(|| DanbooruTranslation {
                romaji: emuera_llm::kana_to_romaji(name).unwrap_or_default(),
                work: work.clone(),
                ..Default::default()
            });
            DanbooruNameTranslation {
                name: name.clone(),
                queries: translation.queries().into_iter().map(|(q, _)| q).collect(),
                translation,
            }
        }).collect();
        DanbooruTranslateResult { translated, remaining, model: data["model"].as_str().unwrap_or_default().to_owned() }
    });
    if let Some(data) = &mapped.data {
        let save = hub.update_danbooru_dict(|dict| {
            let names = dict.translations.entry(variant.clone()).or_default();
            for item in &data.translated {
                names.insert(item.name.clone(), item.translation.clone());
            }
        });
        if let Err(error) = save {
            return reconcile_ai_outcome(host, mapped.fail(error)).await;
        }
    }
    reconcile_ai_outcome(host, mapped).await
}
