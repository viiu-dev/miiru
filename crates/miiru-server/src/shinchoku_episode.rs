use std::{collections::BTreeMap, time::Duration};

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Datelike, SecondsFormat, Utc};
use miiru_shared::shinchoku::{EpisodeEvent, VocabularyCoverage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AppState, json_error};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Anime {
    id: u64,
    genres: Vec<String>,
    title: MediaTitle,
    synonyms: Vec<String>,
    characters: Characters,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MediaTitle {
    english: Option<String>,
    romaji: Option<String>,
    native: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Characters {
    edges: Vec<Character>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Character {
    node: Person,
    #[serde(rename = "voiceActors")]
    voice_actors: Vec<Person>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Person {
    id: u64,
    name: Name,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Name {
    full: Option<String>,
    native: Option<String>,
    first: Option<String>,
    last: Option<String>,
}

async fn anime_metadata(state: &AppState, key: &str, title: &str) -> Option<Anime> {
    if let Ok(Some(value)) = state.db.cached_cast(key) {
        return serde_json::from_str(&value).ok();
    }
    let endpoint =
        std::env::var("MIIRU_ANILIST_URL").unwrap_or_else(|_| "https://graphql.anilist.co".into());
    let query = "query ($title: String) { Media(type: ANIME, search: $title) {
        id genres title { english romaji native } synonyms characters(perPage: 50, sort: ROLE) { edges {
            node { id name { full native first last } }
            voiceActors(language: JAPANESE) { id name { full native } }
        } }
    } }";
    let result: Value = state
        .http
        .post(endpoint)
        .timeout(Duration::from_secs(4))
        .json(&json!({ "query": query, "variables": { "title": title } }))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let media = result.pointer("/data/Media")?;
    let anime: Anime = serde_json::from_value(media.clone()).ok()?;
    let exact = [
        &anime.title.english,
        &anime.title.romaji,
        &anime.title.native,
    ]
    .into_iter()
    .flatten()
    .chain(&anime.synonyms)
    .any(|title| miiru_shared::normalize_anime_group_key(title) == key);
    if !exact {
        return None;
    }
    let _ = state.db.cache_cast(key, &media.to_string());
    Some(anime)
}

fn actor_times(anime: &Anime, speakers: BTreeMap<String, u64>) -> Value {
    let mut actors = BTreeMap::<u64, (&str, u64)>::new();
    for (speaker, duration) in speakers {
        let mut candidates = anime.characters.edges.iter().filter(|character| {
            let name = &character.node.name;
            [&name.full, &name.native, &name.first, &name.last]
                .into_iter()
                .flatten()
                .any(|name| name.eq_ignore_ascii_case(&speaker))
        });
        let Some(character) = candidates.next() else {
            continue;
        };
        if candidates.next().is_some() || character.voice_actors.len() != 1 {
            continue;
        }
        let actor = &character.voice_actors[0];
        if let Some(name) = actor.name.full.as_deref().or(actor.name.native.as_deref()) {
            actors.entry(actor.id).or_insert((name, 0)).1 += duration;
        }
    }
    json!(actors.into_iter().map(|(id, (name, dialogue_ms))|
        json!({ "id": id, "name": name, "dialogue_ms": dialogue_ms })
    ).collect::<Vec<_>>())
}

fn count_chunks(
    counts: impl IntoIterator<Item = (String, u32)>,
) -> Vec<serde_json::Map<String, Value>> {
    let mut chunks = Vec::new();
    let mut batch = serde_json::Map::new();
    let mut size = 0;
    for (key, count) in counts {
        let entry_size = serde_json::Value::String(key.clone()).to_string().len() + 12;
        if size + entry_size > 11_000 && !batch.is_empty() {
            chunks.push(std::mem::take(&mut batch));
            size = 0;
        }
        size += entry_size;
        batch.insert(key, json!(count));
    }
    if !batch.is_empty() {
        chunks.push(batch);
    }
    chunks
}

pub fn episode_key(
    anime: &str,
    season: Option<u32>,
    number: Option<u32>,
    fallback: &str,
) -> String {
    number.map_or_else(
        || fallback.to_owned(),
        |number| format!("{anime}:{}:{number}", season.unwrap_or(1)),
    )
}

pub async fn queue_episode(
    State(state): State<AppState>,
    Json(mut event): Json<EpisodeEvent>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let config = &settings.shinchoku;
    let Some(timestamp) = DateTime::<Utc>::from_timestamp_millis(event.occurred_at_ms)
        .filter(|date| (1970..=9999).contains(&date.year()))
    else {
        return json_error(StatusCode::BAD_REQUEST, "Invalid episode timestamp.");
    };
    if event.session_id.len() != 36
        || !event
            .session_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
        || event.local_hour > 23
        || !(0.1..=16.0).contains(&event.playback.speed)
        || event.anime_key.is_empty()
        || event.anime_key.len() > 600
        || event.anime_title.chars().count() > 300
        || event
            .anime_key
            .chars()
            .chain(event.anime_title.chars())
            .any(char::is_control)
        || event.resource.id.is_empty()
        || event.resource.id.len() > 200
        || event.resource.position_ms > 9_007_199_254_740_991
        || event
            .resource
            .id
            .chars()
            .chain(event.resource.title.chars())
            .any(char::is_control)
        || event.resource.title.trim().is_empty()
        || event.resource.title.chars().count() > 300
        || event.completed.as_ref().is_some_and(|data| {
            data.uninterrupted_cues > data.viewed_cues
                || data
                    .known_words
                    .is_some_and(|known| known > data.content_words)
                || data.active_ms > 604_800_000
                || data.terms.len() > 25_000
                || data
                    .terms
                    .keys()
                    .any(|term| term.is_empty() || term.chars().count() > 64)
                || data.style_cues.len() > 8
                || data.kanji.len() > 8_000
                || data.speaker_ms.len() > 2_000
                || data.speeds_ms.len() > 320
                || data.speaker_ms.values().any(|ms| *ms > 604_800_000)
        })
    {
        return json_error(StatusCode::BAD_REQUEST, "Invalid episode observation.");
    }
    let episode_key = episode_key(
        &event.anime_key,
        event.season,
        event.episode,
        &event.resource.id,
    );
    if let Some(data) = event.completed.as_ref()
        && let Some(known) = data.known_words
        && data.content_words > 0
        && let Err(error) = state.db.save_coverage(
            &event.anime_key,
            &episode_key,
            event.occurred_at_ms,
            known,
            data.content_words,
        )
    {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    if !config.is_configured()
        || !config.send_telemetry
        || config.destination() != event.destination
    {
        return StatusCode::NO_CONTENT.into_response();
    }
    event.resource.kind = "video".into();
    let anime = anime_metadata(&state, &event.anime_key, &event.anime_title).await;
    let base = json!({
        "version": 1,
        "session_id": event.session_id,
        "anime_key": event.anime_key,
        "anime_title": event.anime_title,
        "episode": event.episode,
        "season": event.season,
        "episode_key": episode_key,
    });
    let mut metadata = base.clone();
    metadata["local_hour"] = json!(event.local_hour);
    metadata["media_duration_ms"] = json!(event.media_duration_ms);
    metadata["playback"] = json!(event.playback);
    if let Some(anime) = &anime {
        metadata["anilist_id"] = json!(anime.id);
        metadata["genres"] = json!(anime.genres);
    }
    let payload = |id: &str, kind: &str, metadata: Value| {
        json!({
            "client": "miiru", "language": "ja", "kind": kind,
            "occurred_at": timestamp.to_rfc3339_opts(SecondsFormat::Millis, true),
            "resource": event.resource, "external_id": id, "metadata": metadata,
        })
    };
    let mut entries = Vec::new();
    if let Some(mut data) = event.completed {
        let terms = count_chunks(std::mem::take(&mut data.terms));
        let kanji = count_chunks(
            std::mem::take(&mut data.kanji)
                .into_iter()
                .map(|(ch, count)| (ch.to_string(), count)),
        );
        let speakers = std::mem::take(&mut data.speaker_ms);
        metadata["speaker_labelled_ms"] = json!(speakers.values().copied().sum::<u64>());
        metadata["voice_actors"] = anime
            .as_ref()
            .map_or(Value::Null, |anime| actor_times(anime, speakers));
        metadata["observation"] = json!(data);
        // Keep every event comfortably below Shinchoku's metadata limit.
        for (index, chunk) in terms.into_iter().enumerate() {
            let id = format!("episode-{}-terms-{index}", event.session_id);
            let mut metadata = base.clone();
            metadata["counts"] = Value::Object(chunk);
            entries.push((id.clone(), payload(&id, "episode_terms", metadata)));
        }
        for (index, chunk) in kanji.into_iter().enumerate() {
            let id = format!("episode-{}-kanji-{index}", event.session_id);
            let mut metadata = base.clone();
            metadata["counts"] = Value::Object(chunk);
            entries.push((id.clone(), payload(&id, "episode_kanji", metadata)));
        }
        let id = format!("episode-{}-finish", event.session_id);
        entries.insert(0, (id.clone(), payload(&id, "episode_finished", metadata)));
    } else {
        let id = format!("episode-{}-start", event.session_id);
        entries.push((id.clone(), payload(&id, "episode_started", metadata)));
    }
    match state.db.queue_telemetry_batch(config, &entries) {
        Ok(()) => {
            state
                .stats_cache
                .mark_stale(crate::stats_cache::NS_SHINCHOKU, None);
            state.shinchoku_wake.notify_one();
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn coverage(State(state): State<AppState>) -> Response {
    match state.db.vocabulary_coverage() {
        Ok(value) => Json::<Vec<VocabularyCoverage>>(value).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unambiguous_speakers_contribute_actor_time() {
        let anime: Anime = serde_json::from_value(json!({
            "id": 42, "genres": ["Drama"], "title": {"native":"アニメ"}, "synonyms": [],
            "characters": {"edges": [
                {"node":{"id":1,"name":{"native":"花", "first":"Hana"}},"voiceActors":[{"id":100,"name":{"full":"Actor A"}}]},
                {"node":{"id":2,"name":{"native":"春", "first":"Haru"}},"voiceActors":[{"id":200,"name":{"full":"Actor B"}}]},
                {"node":{"id":3,"name":{"native":"晴", "first":"Haru"}},"voiceActors":[{"id":300,"name":{"full":"Actor C"}}]}
            ]}
        })).unwrap();
        let times = actor_times(
            &anime,
            BTreeMap::from([
                ("花".into(), 1_250),
                ("Hana".into(), 450),
                ("Haru".into(), 1_000),
                ("Unknown".into(), 300),
            ]),
        );
        assert_eq!(
            times,
            json!([{"id":100,"name":"Actor A","dialogue_ms":1700}])
        );
    }

    #[test]
    fn batches_large_multibyte_lexicons_below_the_metadata_budget() {
        let counts = (0..1000).map(|i| (format!("{i}{}", "話".repeat(60)), 1));
        let chunks = count_chunks(counts);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.iter().map(serde_json::Map::len).sum::<usize>(), 1000);
        assert!(
            chunks
                .into_iter()
                .all(|chunk| Value::Object(chunk).to_string().len() <= 11_000)
        );
    }
}
