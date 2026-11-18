use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::{StreamExt, stream};
use miiru_shared::{
    clean_anime_title, episode::EpisodeRelease, extract_anime_title_candidates,
    normalize_anime_group_key,
};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

pub async fn monitor(state: AppState) {
    let endpoint =
        std::env::var("MIIRU_ANILIST_URL").unwrap_or_else(|_| "https://graphql.anilist.co".into());
    let mut timer = tokio::time::interval(Duration::from_secs(6 * 60 * 60));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        let Ok(sessions) = state.db.list_watch_sessions(None) else {
            continue;
        };
        let mut titles = BTreeMap::new();
        for session in sessions {
            titles
                .entry(normalize_anime_group_key(&session.torrent_title))
                .or_insert(session.torrent_title);
        }
        let requests = stream::iter(titles.into_iter().map(|(key, title)| {
            let (http, endpoint) = (&state.http, &endpoint);
            async move { (key, latest_release(http, endpoint, &title).await) }
        }))
        .buffer_unordered(3);
        tokio::pin!(requests);
        while let Some((key, result)) = requests.next().await {
            match result {
                Ok(Some(release)) => {
                    state.releases.write().insert(key, release);
                }
                Ok(None) => {
                    state.releases.write().remove(&key);
                }
                Err(err) => tracing::debug!(error = %err, "Could not check anime airing schedule"),
            }
        }
    }
}

async fn latest_release(
    http: &reqwest::Client,
    endpoint: &str,
    raw: &str,
) -> anyhow::Result<Option<EpisodeRelease>> {
    #[derive(Deserialize)]
    struct Media {
        id: u32,
        status: Option<String>,
    }
    #[derive(Deserialize)]
    struct MediaData {
        #[serde(rename = "Media")]
        media: Option<Media>,
    }
    #[derive(Deserialize)]
    struct Airing {
        episode: u32,
        #[serde(rename = "airingAt")]
        airing_at: u64,
    }
    #[derive(Deserialize)]
    struct Schedule {
        #[serde(rename = "airingSchedules")]
        airing_schedules: Vec<Airing>,
    }
    #[derive(Deserialize)]
    struct ScheduleData {
        #[serde(rename = "Page")]
        page: Schedule,
    }
    #[derive(Deserialize)]
    struct Envelope<T> {
        data: T,
    }

    let query = "query ($title: String) { Media(type: ANIME, search: $title) { id status } }";
    let title = extract_anime_title_candidates(raw)
        .into_iter()
        .next()
        .unwrap_or_else(|| clean_anime_title(raw));
    if title.is_empty() {
        return Ok(None);
    }
    let response = http
        .post(endpoint)
        .timeout(Duration::from_secs(8))
        .json(&json!({ "query": query, "variables": { "title": title } }))
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let body = response
        .error_for_status()?
        .json::<Envelope<MediaData>>()
        .await?;
    let Some(media) = body.data.media else {
        return Ok(None);
    };
    if media.status.as_deref() != Some("RELEASING") {
        return Ok(None);
    }

    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let query = "query ($id: Int, $now: Int) { Page(perPage: 1) { airingSchedules(mediaId: $id, airingAt_lesser: $now, sort: [TIME_DESC]) { episode airingAt } } }";
    let body = http
        .post(endpoint)
        .timeout(Duration::from_secs(8))
        .json(&json!({ "query": query, "variables": { "id": media.id, "now": now } }))
        .send()
        .await?
        .error_for_status()?
        .json::<Envelope<ScheduleData>>()
        .await?;
    Ok(body
        .data
        .page
        .airing_schedules
        .into_iter()
        .next()
        .map(|airing| EpisodeRelease {
            episode: airing.episode,
            aired_at: airing.airing_at,
        }))
}
