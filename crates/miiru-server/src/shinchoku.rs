use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Datelike, Days, SecondsFormat, Utc};
use miiru_shared::{
    MinedWordRecord,
    shinchoku::{
        ActivityCounts, ActivityResource, JapaneseProgress, MetricPoint, PlaybackActivity,
        PlaybackInterval, ShinchokuConfig, Statistics, VideoActivity,
    },
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::{Host, Url};

use crate::{AppState, db::Database, json_error};

const MAX_DURATION_MS: u64 = 7 * 24 * 60 * 60 * 1000;

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn base_url(raw: &str) -> Result<Url> {
    let url =
        Url::parse(raw.trim()).map_err(|_| anyhow::anyhow!("Enter a valid Shinchoku URL."))?;
    let loopback = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        bail!("Use HTTPS for Shinchoku outside localhost.");
    }
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Enter a Shinchoku base URL without credentials, a query, or a fragment.");
    }
    Ok(url)
}

pub fn validate_settings(config: &ShinchokuConfig) -> Result<()> {
    if !config.url.trim().is_empty() {
        base_url(&config.url)?;
    }
    if config.username.contains(':') || config.username.chars().any(char::is_control) {
        bail!("Enter a valid Shinchoku username.");
    }
    if (config.send_telemetry || config.send_watch_time) && !config.is_configured() {
        bail!("Enter the Shinchoku URL, username, and password before enabling uploads.");
    }
    Ok(())
}

struct Connection<'a> {
    http: &'a reqwest::Client,
    base: Url,
    config: &'a ShinchokuConfig,
}

impl<'a> Connection<'a> {
    fn new(http: &'a reqwest::Client, config: &'a ShinchokuConfig) -> Result<Self> {
        validate_settings(config)?;
        if !config.is_configured() {
            bail!("Connect an account in Settings → Shinchoku to view statistics.");
        }
        Ok(Self {
            http,
            base: base_url(&config.url)?,
            config,
        })
    }

    fn request(
        &self,
        method: reqwest::Method,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> reqwest::RequestBuilder {
        let mut url = self.base.clone();
        let path = format!("{}/api/v1/{endpoint}", url.path().trim_end_matches('/'));
        url.set_path(&path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        self.http
            .request(method, url)
            .basic_auth(self.config.username.trim(), Some(&self.config.password))
    }

    async fn get<T: DeserializeOwned>(&self, endpoint: &str, query: &[(&str, &str)]) -> Result<T> {
        let response = self
            .request(reqwest::Method::GET, endpoint, query)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Could not reach Shinchoku. Check the server URL."))?;
        match response.status() {
            StatusCode::UNAUTHORIZED => bail!("Shinchoku rejected the username or password."),
            StatusCode::FORBIDDEN => {
                bail!("Check Shinchoku account permissions and finish account setup.")
            }
            StatusCode::NOT_FOUND => bail!("The Shinchoku API was not found at this URL."),
            StatusCode::TOO_MANY_REQUESTS => {
                bail!("Shinchoku is rate limiting requests. Try again later.")
            }
            status if !status.is_success() => bail!("Shinchoku returned HTTP {}.", status.as_u16()),
            _ => {}
        }
        response
            .json()
            .await
            .context("Shinchoku returned an unexpected response")
    }
}

#[derive(Deserialize)]
struct Profile {
    username: String,
    must_change_password: bool,
}

pub async fn test_connection(
    State(state): State<AppState>,
    Json(config): Json<ShinchokuConfig>,
) -> Response {
    let connection = match Connection::new(&state.shinchoku_http, &config) {
        Ok(connection) => connection,
        Err(error) => return json_error(StatusCode::BAD_REQUEST, error),
    };
    match connection.get::<Profile>("me", &[]).await {
        Ok(profile) if profile.must_change_password => json_error(
            StatusCode::FORBIDDEN,
            "Finish setting up the account in Shinchoku first.",
        ),
        Ok(profile) => match connection
            .get::<Summary>("telemetry/summary", &[("client", "miiru")])
            .await
        {
            Ok(_) => Json(json!({ "username": profile.username })).into_response(),
            Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
        },
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

#[derive(Deserialize)]
struct Summary {
    totals: ActivityCounts,
    resources: Vec<VideoActivity>,
}

#[derive(Deserialize)]
struct History {
    points: Vec<MetricPoint>,
}

#[derive(Deserialize)]
pub struct StatisticsQuery {
    metric: Option<String>,
    days: Option<u32>,
}

pub async fn statistics(
    State(state): State<AppState>,
    Query(query): Query<StatisticsQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let config = &settings.shinchoku;
    let connection = match Connection::new(&state.shinchoku_http, config) {
        Ok(connection) => connection,
        Err(error) => return json_error(StatusCode::BAD_REQUEST, error),
    };
    let metric = query.metric.as_deref().unwrap_or("vocabulary");
    if !matches!(metric, "vocabulary" | "kanji" | "grammar" | "watch_time") {
        return json_error(StatusCode::BAD_REQUEST, "Unknown learning metric.");
    }
    let days = query.days.unwrap_or(30);
    if !matches!(days, 30 | 90 | 365) {
        return json_error(StatusCode::BAD_REQUEST, "Choose a supported date range.");
    }

    let today = Utc::now().date_naive();
    let date = today.to_string();
    let tomorrow = (today + Days::new(1)).to_string();
    let month_start = (today - Days::new(29)).to_string();
    let history_start = (today - Days::new(u64::from(days) - 1)).to_string();
    let daily_query = [
        ("client", "miiru"),
        ("from", date.as_str()),
        ("to", &tomorrow),
    ];
    let month_query = [
        ("client", "miiru"),
        ("from", month_start.as_str()),
        ("to", &tomorrow),
    ];
    let history_query = [
        ("metric", metric),
        ("language", "ja"),
        ("from", &history_start),
        ("to", &tomorrow),
    ];
    // Authenticate with one request before loading the remaining sections.
    let daily = match connection
        .get::<Summary>("telemetry/summary", &daily_query)
        .await
    {
        Ok(daily) => daily,
        Err(error) => return json_error(StatusCode::BAD_GATEWAY, error),
    };
    let response = tokio::try_join!(
        connection.get::<Summary>("telemetry/summary", &month_query),
        connection.get::<JapaneseProgress>("progress/japanese", &[]),
        connection.get::<History>("metrics/history", &history_query),
    );
    let (monthly, progress, history) = match response {
        Ok(values) => values,
        Err(error) => return json_error(StatusCode::BAD_GATEWAY, error),
    };
    let pending = match state.db.pending_shinchoku(config) {
        Ok(count) => count,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    Json(Statistics {
        date,
        today: daily.totals,
        last_30_days: monthly.totals,
        top_videos: monthly.resources.into_iter().take(8).collect(),
        progress,
        history: history.points,
        pending,
    })
    .into_response()
}

#[derive(Deserialize)]
pub struct MiningQuery {
    q: Option<String>,
    offset: Option<u64>,
}

pub async fn mined_terms(
    State(state): State<AppState>,
    Query(query): Query<MiningQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(value) => value,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let connection = match Connection::new(&state.shinchoku_http, &settings.shinchoku) {
        Ok(value) => value,
        Err(error) => return json_error(StatusCode::BAD_REQUEST, error),
    };
    let offset = query.offset.unwrap_or_default().to_string();
    match connection
        .get::<miiru_shared::shinchoku::MiningPage>(
            "telemetry/mined",
            &[
                ("q", query.q.as_deref().unwrap_or_default()),
                ("max", "30"),
                ("offset", &offset),
            ],
        )
        .await
    {
        Ok(page) => Json(page).into_response(),
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

pub async fn sync_mining(
    State(state): State<AppState>,
    axum::extract::Path(action): axum::extract::Path<String>,
) -> Response {
    async fn sync(state: &AppState, action: &str) -> Result<usize> {
        let settings = state.db.get_settings(None)?;
        let config = &settings.shinchoku;
        if !config.send_telemetry || !config.is_configured() {
            bail!("Enable Shinchoku telemetry before syncing mining statistics.");
        }
        let records: Vec<_> = state
            .db
            .list_mined_words(None, None, None, None)?
            .into_iter()
            .filter(|record| !record.word.starts_with("Note #"))
            .collect();
        match action {
            "history" => {
                let records = records
                    .into_iter()
                    .map(|record| {
                        let link = state.streams.source_link(
                            &record.info_hash,
                            record.file_id,
                            record.timestamp_ms,
                        );
                        (record, link)
                    })
                    .collect::<Vec<_>>();
                state.db.backfill_mined(config, &records)
            }
            "retention" => {
                let groups = crate::mining::retention(&state.http, &settings, &records).await?;
                let now = Utc::now();
                let events = groups.into_iter().enumerate().map(|(i, (key, (index, remembered, reviews)))| {
                    let id = format!("retention-{}-{i}", now.timestamp_micros());
                    let record = &records[index];
                    let event = json!({
                        "client": "miiru", "language": "ja", "kind": "anki_retention",
                        "occurred_at": now.to_rfc3339(), "external_id": id,
                        "resource": ActivityResource::video(&record.info_hash, record.file_id, &record.file_name, record.timestamp_ms),
                        "metadata": {
                            "version": 1, "anime_key": record.anime_key, "anime_title": record.anime_title,
                            "episode": record.episode_number, "episode_key": key,
                            "remembered": remembered, "reviews": reviews,
                        },
                    });
                    (id, event)
                }).collect::<Vec<_>>();
                state.db.queue_telemetry_batch(config, &events)?;
                Ok(events.len())
            }
            _ => bail!("Unknown mining sync action."),
        }
    }
    let Ok(_job) = state.mining_job.try_lock() else {
        return json_error(StatusCode::CONFLICT, "An Anki update is already running.");
    };
    match sync(&state, &action).await {
        Ok(queued) => Json(json!({ "queued": queued })).into_response(),
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

pub async fn queue_playback(
    State(state): State<AppState>,
    Json(mut interval): Json<PlaybackInterval>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let config = &settings.shinchoku;
    if !config.is_configured() || config.destination() != interval.destination {
        return StatusCode::NO_CONTENT.into_response();
    }

    let Some(start) = DateTime::<Utc>::from_timestamp_millis(interval.started_at_ms)
        .filter(|date| (1970..=9999).contains(&date.year()))
    else {
        return json_error(StatusCode::BAD_REQUEST, "Invalid playback timestamp.");
    };
    if interval.duration_ms > MAX_DURATION_MS
        || (interval.duration_ms == 0 && interval.kind == PlaybackActivity::Activity)
        || interval.external_id.is_empty()
        || interval.external_id.len() > 64
        || !interval
            .external_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
        || interval.resource.id.is_empty()
        || interval.resource.id.len() > 200
        || interval.resource.title.trim().is_empty()
        || interval.resource.title.chars().count() > 300
        || interval.resource.title.chars().any(char::is_control)
        || interval.resource.id.chars().any(char::is_control)
        || interval.resource.position_ms > 9_007_199_254_740_991
    {
        return json_error(StatusCode::BAD_REQUEST, "Invalid playback interval.");
    }

    interval.resource.kind = "video".into();
    let occurred_at = start.to_rfc3339_opts(SecondsFormat::Millis, true);
    let external_id = format!("playback-{}", interval.external_id);
    let mut entries = Vec::new();
    if config.send_telemetry && interval.uploads.telemetry {
        entries.push((
            false,
            json!({
                "client": "miiru",
                "kind": interval.kind,
                "language": "ja",
                "occurred_at": occurred_at,
                "duration_ms": interval.duration_ms,
                "resource": interval.resource,
                "external_id": external_id,
                "metadata": {
                    "anime_key": interval.anime_key.as_ref().filter(|key| key.len() <= 600),
                    "local_hour": interval.local_hour.filter(|hour| *hour < 24),
                },
            }),
        ));
    }
    if config.send_watch_time
        && interval.uploads.watch_time
        && interval.kind == PlaybackActivity::Activity
    {
        // Shinchoku accepts decimal hours at up to six decimal places.
        let millionths = (interval.duration_ms * 1_000_000 + 1_800_000) / 3_600_000;
        if millionths != 0 {
            entries.push((
                true,
                json!({
                    "source": "miiru",
                    "metric": "watch_time",
                    "language": "ja",
                    "amount": millionths as f64 / 1_000_000.0,
                    "occurred_at": occurred_at,
                    "external_id": external_id,
                }),
            ));
        }
    }
    match state.db.queue_shinchoku(config, &external_id, &entries) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub fn mined_payload(
    record: &MinedWordRecord,
    source_url: Option<&str>,
    local_hour: Option<u32>,
) -> Option<Value> {
    let term: String = record
        .word
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(200)
        .collect();
    if term.is_empty() {
        return None;
    }
    Some(json!({
        "client": "miiru",
        "kind": "term_mined",
        "language": "ja",
        "occurred_at": record.created_at,
        "resource": ActivityResource::video(
            &record.info_hash, record.file_id, &record.file_name, record.timestamp_ms
        ),
        "term": term,
        "metadata": {
            "version": 1,
            "anime_key": record.anime_key,
            "anime_title": record.anime_title.chars().take(300).collect::<String>(),
            "episode": record.episode_number,
            "sentence": record.sentence.chars().filter(|ch| *ch != '\0').take(1200).collect::<String>(),
            "source_url": source_url.filter(|url| url.len() <= 1200 && (url.starts_with("http://") || url.starts_with("https://"))),
            "local_hour": local_hour.filter(|hour| *hour < 24),
        }
    }))
}

pub async fn deliver(db: Arc<Database>, http: reqwest::Client) {
    let mut blocked_credentials = None;
    loop {
        let wait = match deliver_next(&db, &http, &mut blocked_credentials).await {
            Ok(wait) => wait,
            Err(error) => {
                tracing::warn!("Shinchoku queue error: {error}");
                POLL_INTERVAL
            }
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

const POLL_INTERVAL: Duration = Duration::from_secs(2);

async fn deliver_next(
    db: &Database,
    http: &reqwest::Client,
    blocked_credentials: &mut Option<ShinchokuConfig>,
) -> Result<Duration> {
    let config = db.get_settings(None)?.shinchoku;
    if !config.is_configured()
        || !(config.send_telemetry || config.send_watch_time)
        || blocked_credentials.as_ref().is_some_and(|blocked| {
            blocked.destination() == config.destination() && blocked.password == config.password
        })
    {
        return Ok(POLL_INTERVAL);
    }
    let Some(entry) = db.next_shinchoku(&config)? else {
        return Ok(POLL_INTERVAL);
    };
    let connection = Connection::new(http, &config)?;
    let endpoint = if entry.is_metric { "logs" } else { "telemetry" };
    let response = connection
        .request(reqwest::Method::POST, endpoint, &[])
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(entry.payload)
        .send()
        .await;
    if let Ok(response) = response {
        if response.status().is_success() {
            db.finish_shinchoku(entry.id)?;
            return Ok(Duration::ZERO);
        }
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            *blocked_credentials = Some(config.clone());
            tracing::warn!(
                "Shinchoku upload refused; check the saved credentials and account setup"
            );
            // Rechecking the same credentials can lock the account out.
            return Ok(POLL_INTERVAL);
        }
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.parse::<i64>().ok())
            .unwrap_or_default();
        tracing::warn!(status = %response.status(), "Shinchoku upload failed; queued for retry");
        db.retry_shinchoku(entry.id, entry.attempts, retry_after)?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            return Ok(Duration::from_secs(retry_after.clamp(2, 86_400) as u64));
        }
        return Ok(POLL_INTERVAL);
    }
    db.retry_shinchoku(entry.id, entry.attempts, 0)?;
    Ok(POLL_INTERVAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ShinchokuConfig {
        ShinchokuConfig {
            url: "http://127.0.0.1:1040".into(),
            username: "learner".into(),
            password: "example".into(),
            send_telemetry: true,
            send_watch_time: true,
        }
    }

    #[test]
    fn accepts_remote_https_and_loopback_http_only() {
        for url in [
            "https://study.example.org/",
            "http://[::1]:1040",
            "http://localhost",
        ] {
            assert!(base_url(url).is_ok(), "{url}");
        }
        for url in [
            "http://study.example.org",
            "file:///tmp/example",
            "https://user:pass@study.example.org",
            "https://study.example.org/?secret=value",
        ] {
            assert!(base_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn outbox_deduplicates_retries_and_keeps_destinations_and_upload_types_separate() {
        let db = Database::open_in_memory().unwrap();
        let mut config = config();
        let entries = [
            (false, json!({"kind": "activity"})),
            (true, json!({"metric": "watch_time"})),
        ];
        db.queue_shinchoku(&config, "event-1", &entries).unwrap();
        db.queue_shinchoku(&config, "event-1", &entries).unwrap();
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 2);
        let first = db.next_shinchoku(&config).unwrap().unwrap();
        db.retry_shinchoku(first.id, first.attempts, 60).unwrap();
        let second = db.next_shinchoku(&config).unwrap().unwrap();
        assert_ne!(second.id, first.id);
        assert!(second.is_metric);
        config.send_watch_time = false;
        assert!(db.next_shinchoku(&config).unwrap().is_none());
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 1);
        config.username = "another-account".into();
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 0);
    }

    #[test]
    fn mining_enqueues_only_the_first_successful_capture() {
        let db = Database::open_in_memory().unwrap();
        let config = config();
        let mine = |word: &str| {
            db.record_mined_word(
                None,
                "series",
                "Series",
                "hash",
                1,
                "/home/learner/episode.mkv",
                Some(1),
                42,
                word,
                None,
                "private sentence",
                3100,
                Some((&config, None, None)),
            )
            .unwrap()
        };
        mine("言葉");
        let updated = mine("単語");
        assert_eq!(updated.word, "単語");
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 1);
        let entry = db.next_shinchoku(&config).unwrap().unwrap();
        let payload: Value = serde_json::from_str(&entry.payload).unwrap();
        assert_eq!(payload["term"], "言葉");
        assert_eq!(payload["kind"], "term_mined");
        assert_eq!(payload["occurred_at"], updated.created_at);
        assert_eq!(payload["resource"]["title"], "episode.mkv");
        assert_eq!(payload["metadata"]["sentence"], "private sentence");
        assert_eq!(payload["metadata"]["anime_key"], "series");
        assert!(
            payload["external_id"]
                .as_str()
                .unwrap()
                .starts_with("mine-")
        );
        db.finish_shinchoku(entry.id).unwrap();
        mine("再確認");
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 0);
    }
}
