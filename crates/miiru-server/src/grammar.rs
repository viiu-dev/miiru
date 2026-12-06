use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::OnceLock,
    time::Duration,
};

use anyhow::Result;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use miiru_shared::{
    clean_anime_title,
    grammar::{
        AnimeGrammarExample, GrammarCatalog, GrammarLevel, GrammarPoint, GrammarProgressSummary,
        GrammarStatus, LearningMatcherItem, SavedGrammarTrainer, compute_progress_summary,
        find_grammar_match, trainer_grammar_percentage,
    },
    parse_episode_number,
    shinchoku::{MetricPace, MetricPoint},
    subtitles::SubtitleTrack,
};
use parking_lot::Mutex;
use serde::Deserialize;

use crate::{AppState, db::Database, json_error, shinchoku};

const MAX_AUDIO_CLIP_MS: u64 = 25_000;
const AUDIO_CACHE_LIMIT: usize = 32;

static AUDIO_CLIP_CACHE: OnceLock<Mutex<BTreeMap<String, Vec<u8>>>> = OnceLock::new();
static SEEN_COUNTS_CACHE: OnceLock<Mutex<Option<((i64, String), BTreeMap<String, u32>)>>> =
    OnceLock::new();

fn audio_cache() -> &'static Mutex<BTreeMap<String, Vec<u8>>> {
    AUDIO_CLIP_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn seen_counts_cache() -> &'static Mutex<Option<((i64, String), BTreeMap<String, u32>)>> {
    SEEN_COUNTS_CACHE.get_or_init(|| Mutex::new(None))
}

fn resolve_local_media_file(magnet_or_url: &str) -> Option<PathBuf> {
    let path = crate::stream::parse_local_file_path(magnet_or_url)?;
    path.is_file().then_some(path)
}

pub fn validate_audio_clip_bounds(start_ms: u64, end_ms: u64) -> Option<(u64, u64)> {
    if end_ms <= start_ms {
        return None;
    }
    let dur = end_ms - start_ms;
    if dur > MAX_AUDIO_CLIP_MS {
        return None;
    }
    Some((start_ms, dur))
}

pub static CATALOG_JSON: &str = include_str!("../data/grammar_catalog.json");

static CATALOG: OnceLock<GrammarCatalog> = OnceLock::new();

pub fn catalog() -> &'static GrammarCatalog {
    CATALOG.get_or_init(|| {
        serde_json::from_str(CATALOG_JSON).expect("bundled grammar_catalog.json is valid")
    })
}

pub fn find_point(id: &str) -> Option<&'static GrammarPoint> {
    catalog().grammar_points.iter().find(|p| p.id == id)
}

pub fn progress_summary(db: &Database) -> Result<GrammarProgressSummary> {
    let saved = db.get_grammar_trainer()?;
    Ok(compute_progress_summary(catalog(), &saved.trainer))
}

pub fn learning_matchers(db: &Database) -> Result<Vec<LearningMatcherItem>> {
    let saved = db.get_grammar_trainer()?;
    let learning = saved.trainer.learning_ids();
    if learning.is_empty() {
        return Ok(Vec::new());
    }
    let items = catalog()
        .grammar_points
        .iter()
        .filter(|pt| learning.contains(&pt.id))
        .map(|pt| LearningMatcherItem {
            id: pt.id.clone(),
            pattern: pt.pattern.clone(),
            meaning: pt.meaning.clone(),
            level: pt.level,
            match_patterns: pt.match_patterns.clone(),
        })
        .collect();
    Ok(items)
}

/// Ensures the persistent SQLite `subtitle_grammar_index` is up to date for the
/// most recent `MAX_SESSIONS_TO_SCAN` sessions, indexing only new or changed episodes.
fn ensure_subtitle_grammar_index(
    db: &Database,
    max_sessions: usize,
) -> Result<(
    Vec<(String, usize, String)>,
    std::collections::HashMap<(String, usize), (String, BTreeMap<String, u32>)>,
)> {
    let sessions = db.list_subtitle_session_fingerprints(max_sessions)?;
    let mut index = db.load_subtitle_grammar_index()?;
    let cat = catalog();

    for (info_hash, file_id, fp) in &sessions {
        let key = (info_hash.clone(), *file_id);
        let up_to_date = index.get(&key).is_some_and(|(cached_fp, _)| cached_fp == fp);
        if up_to_date {
            continue;
        }
        let mut ep_counts = BTreeMap::<String, u32>::new();
        if let Some(row) = db.get_subtitle_session_by_key(info_hash, *file_id)?
            && let Some(raw_track) = row.subtitle_track_json.as_deref()
            && let Ok(track) = serde_json::from_str::<SubtitleTrack>(raw_track)
        {
            let cues: Vec<&str> = track
                .cues
                .iter()
                .map(|c| c.text.trim())
                .filter(|t| (4..=120).contains(&t.chars().count()))
                .collect();
            if !cues.is_empty() {
                for point in &cat.grammar_points {
                    if point.match_patterns.is_empty() {
                        continue;
                    }
                    let hits = cues
                        .iter()
                        .filter(|text| find_grammar_match(text, &point.match_patterns).is_some())
                        .count() as u32;
                    if hits > 0 {
                        ep_counts.insert(point.id.clone(), hits);
                    }
                }
            }
        }
        db.upsert_subtitle_grammar_index(info_hash, *file_id, fp, &ep_counts)?;
        index.insert(key, (fp.clone(), ep_counts));
    }

    Ok((sessions, index))
}

pub fn search_watched_subtitles(
    db: &Database,
    point: &GrammarPoint,
    limit: usize,
) -> Result<Vec<AnimeGrammarExample>> {
    const MAX_SESSIONS_TO_SCAN: usize = 60;
    const MAX_PER_EPISODE: usize = 2;

    if point.match_patterns.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }

    // Use the SQLite grammar index to skip episodes that do not contain this grammar point.
    let (session_fps, index) = ensure_subtitle_grammar_index(db, MAX_SESSIONS_TO_SCAN)?;
    let mut results = Vec::new();
    let mut seen_sentences = HashSet::<String>::new();

    for (info_hash, file_id, _) in session_fps {
        if results.len() >= limit {
            break;
        }
        let has_hit = index
            .get(&(info_hash.clone(), file_id))
            .is_some_and(|(_, counts)| counts.get(&point.id).copied().unwrap_or(0) > 0);
        if !has_hit {
            continue;
        }
        let Some(session) = db.get_subtitle_session_by_key(&info_hash, file_id)? else {
            continue;
        };
        let Some(raw_track) = session.subtitle_track_json.as_deref() else {
            continue;
        };
        let Ok(track) = serde_json::from_str::<SubtitleTrack>(raw_track) else {
            continue;
        };
        let anime_title = clean_anime_title(&session.torrent_title);
        let episode_label = parse_episode_number(&session.file_name)
            .map(|n| format!("EP {n}"))
            .unwrap_or_else(|| session.file_name.clone());
        let audio_available = resolve_local_media_file(&session.magnet_or_url).is_some();

        let mut episode_hits = 0_usize;
        for (cue_idx, cue) in track.cues.iter().enumerate() {
            if results.len() >= limit || episode_hits >= MAX_PER_EPISODE {
                break;
            }
            let text = cue.text.trim();
            let char_count = text.chars().count();
            if !(4..=120).contains(&char_count) {
                continue;
            }
            if let Some((start, end)) = find_grammar_match(text, &point.match_patterns) {
                let normalized: String = text.chars().filter(|c| !c.is_whitespace()).collect();
                if !seen_sentences.insert(normalized) {
                    continue;
                }
                let media_ms = cue.start_ms.saturating_add_signed(-session.subtitle_offset_ms);
                let media_end_ms = cue.end_ms.saturating_add_signed(-session.subtitle_offset_ms);
                let prev_sentence = cue_idx
                    .checked_sub(1)
                    .and_then(|p| track.cues.get(p))
                    .map(|c| c.text.trim().to_owned())
                    .filter(|s| !s.is_empty());
                let next_sentence = track
                    .cues
                    .get(cue_idx + 1)
                    .map(|c| c.text.trim().to_owned())
                    .filter(|s| !s.is_empty());
                results.push(AnimeGrammarExample {
                    info_hash: session.info_hash.clone(),
                    torrent_title: session.torrent_title.clone(),
                    anime_title: anime_title.clone(),
                    file_id: session.file_id,
                    file_name: session.file_name.clone(),
                    episode_label: episode_label.clone(),
                    magnet_or_url: session.magnet_or_url.clone(),
                    timestamp_ms: media_ms,
                    end_ms: media_end_ms,
                    subtitle_offset_ms: session.subtitle_offset_ms,
                    sentence: text.to_owned(),
                    prev_sentence,
                    next_sentence,
                    audio_available,
                    match_start: start,
                    match_end: end,
                });
                episode_hits += 1;
            }
        }
    }

    Ok(results)
}

pub fn record_today_known_count(saved: &mut SavedGrammarTrainer) {
    let cat = catalog();
    let known = cat
        .grammar_points
        .iter()
        .filter(|pt| saved.trainer.point_status(&pt.id) == GrammarStatus::Known)
        .count() as u32;
    let today = Utc::now().date_naive().to_string();
    saved.trainer.known_history.insert(today, known);
}

pub fn grammar_percentage_history(db: &Database, today_str: &str, days: u32) -> Vec<MetricPoint> {
    let Ok(saved) = db.get_grammar_trainer() else {
        return Vec::new();
    };
    let cat = catalog();
    let total = cat.grammar_points.len() as u32;
    let current_known = cat
        .grammar_points
        .iter()
        .filter(|pt| saved.trainer.point_status(&pt.id) == GrammarStatus::Known)
        .count() as u32;
    let Ok(today) = today_str.parse::<chrono::NaiveDate>() else {
        return Vec::new();
    };
    let span = i64::from(days.max(1));
    let start = today - chrono::Duration::days(span - 1);
    let mut running = saved
        .trainer
        .known_history
        .range(..start.to_string())
        .next_back()
        .map(|(_, &v)| v);
    let mut out = Vec::with_capacity(span as usize);
    for offset in 0..span {
        let date = start + chrono::Duration::days(offset);
        let key = date.to_string();
        if let Some(&v) = saved.trainer.known_history.get(&key) {
            running = Some(v);
        } else if key == today_str && (running.is_some() || current_known > 0) {
            running = Some(current_known);
        }
        out.push(MetricPoint {
            date: key,
            value: running.map(|k| trainer_grammar_percentage(k, total)),
        });
    }
    out
}

pub fn grammar_forecast_data(db: &Database, today_str: &str) -> (MetricPace, Vec<MetricPoint>) {
    let Ok(saved) = db.get_grammar_trainer() else {
        return (MetricPace::default(), Vec::new());
    };
    let cat = catalog();
    let current_known = cat
        .grammar_points
        .iter()
        .filter(|pt| saved.trainer.point_status(&pt.id) == GrammarStatus::Known)
        .count() as u32;
    let Ok(today) = today_str.parse::<chrono::NaiveDate>() else {
        return (
            MetricPace {
                current: f64::from(current_known),
                per_day: 0.0,
            },
            Vec::new(),
        );
    };
    let start = today - chrono::Duration::days(90);
    let mut running = saved
        .trainer
        .known_history
        .range(..start.to_string())
        .next_back()
        .map(|(_, &v)| v);
    let mut points = Vec::with_capacity(91);
    let mut first_sample: Option<(i64, u32)> = None;
    for offset in 0..=90_i64 {
        let date = start + chrono::Duration::days(offset);
        let key = date.to_string();
        if let Some(&v) = saved.trainer.known_history.get(&key) {
            running = Some(v);
        } else if key == today_str && (running.is_some() || current_known > 0) {
            running = Some(current_known);
        }
        if let Some(val) = running {
            if first_sample.is_none() {
                first_sample = Some((offset, val));
            }
        }
        points.push(MetricPoint {
            date: key,
            value: running.map(f64::from),
        });
    }
    let per_day = match first_sample {
        Some((first_offset, first_val)) if 90 > first_offset && current_known > first_val => {
            let rate = f64::from(current_known - first_val) / (90 - first_offset) as f64;
            if rate.is_finite() && rate > 0.0 {
                (rate * 100.0).round() / 100.0
            } else {
                0.0
            }
        }
        _ => 0.0,
    };
    (
        MetricPace {
            current: f64::from(current_known),
            per_day,
        },
        points,
    )
}

#[derive(Debug, Deserialize)]
pub struct ResetGrammarRequest {
    pub scope: String,
}

pub async fn reset_grammar_trainer(
    State(state): State<AppState>,
    Json(req): Json<ResetGrammarRequest>,
) -> Response {
    let mut saved = match state.db.get_grammar_trainer() {
        Ok(s) => s,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let scope = req.scope.trim().to_ascii_lowercase();
    match scope.as_str() {
        "all" => {
            saved.trainer.reset_all();
        }
        "sakubi" | "yokubi" => {
            saved.trainer.reset_chapters();
        }
        other => {
            let Some(level) = GrammarLevel::from_key(other) else {
                return json_error(StatusCode::BAD_REQUEST, "Unknown reset scope.");
            };
            let ids: Vec<&str> = catalog()
                .grammar_points
                .iter()
                .filter(|p| p.level == level)
                .map(|p| p.id.as_str())
                .collect();
            saved.trainer.reset_points(ids);
            record_today_known_count(&mut saved);
        }
    }
    match state.db.save_grammar_trainer(saved) {
        Ok(Some(revision)) => {
            if let Ok(settings) = state.db.get_settings(None)
                && settings.shinchoku.use_grammar_trainer_stats
            {
                shinchoku::invalidate_cache(&state, &settings.shinchoku);
            }
            shinchoku::notify_sync_dirty(&state, "study");
            Json(revision).into_response()
        }
        Ok(None) => json_error(
            StatusCode::CONFLICT,
            "Grammar data changed. Reload Study and try again.",
        ),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn get_catalog() -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache"),
            ),
        ],
        CATALOG_JSON,
    )
        .into_response()
}

pub async fn get_grammar_trainer(State(state): State<AppState>) -> Response {
    match state.db.get_grammar_trainer() {
        Ok(saved) => Json(saved).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn put_grammar_trainer(
    State(state): State<AppState>,
    Json(mut saved): Json<SavedGrammarTrainer>,
) -> Response {
    if let Ok(existing) = state.db.get_grammar_trainer() {
        if saved.trainer.known_history.is_empty() && !existing.trainer.known_history.is_empty() {
            saved.trainer.known_history = existing.trainer.known_history;
        }
    }
    record_today_known_count(&mut saved);

    match state.db.save_grammar_trainer(saved) {
        Ok(Some(revision)) => {
            if let Ok(settings) = state.db.get_settings(None)
                && settings.shinchoku.use_grammar_trainer_stats
            {
                shinchoku::invalidate_cache(&state, &settings.shinchoku);
            }
            shinchoku::notify_sync_dirty(&state, "study");
            Json(revision).into_response()
        }
        Ok(None) => json_error(
            StatusCode::CONFLICT,
            "Grammar data changed. Reopen Study to load the saved version.",
        ),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn get_grammar_progress(State(state): State<AppState>) -> Response {
    match progress_summary(&state.db) {
        Ok(summary) => Json(summary).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn get_learning_matchers(State(state): State<AppState>) -> Response {
    match learning_matchers(&state.db) {
        Ok(items) => Json(items).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub fn seen_grammar_counts(db: &Database) -> Result<BTreeMap<String, u32>> {
    const MAX_SESSIONS_TO_SCAN: usize = 60;
    let fp = db.subtitle_sessions_fingerprint()?;
    {
        let guard = seen_counts_cache().lock();
        if let Some((cached_fp, counts)) = guard.as_ref()
            && *cached_fp == fp
        {
            return Ok(counts.clone());
        }
    }

    let (sessions, index) = ensure_subtitle_grammar_index(db, MAX_SESSIONS_TO_SCAN)?;
    let mut counts = BTreeMap::<String, u32>::new();
    for (info_hash, file_id, _) in sessions {
        if let Some((_, ep_counts)) = index.get(&(info_hash, file_id)) {
            for (point_id, &hits) in ep_counts {
                *counts.entry(point_id.clone()).or_insert(0) += hits;
            }
        }
    }

    *seen_counts_cache().lock() = Some((fp, counts.clone()));
    Ok(counts)
}

pub fn seen_grammar_ids(db: &Database) -> Result<Vec<String>> {
    Ok(seen_grammar_counts(db)?.into_keys().collect())
}

pub async fn get_seen_grammar_ids(State(state): State<AppState>) -> Response {
    match seen_grammar_ids(&state.db) {
        Ok(ids) => Json(ids).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn get_seen_grammar_counts(State(state): State<AppState>) -> Response {
    match seen_grammar_counts(&state.db) {
        Ok(counts) => Json(counts).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

#[derive(Debug, Deserialize)]
pub struct AudioClipQuery {
    pub info_hash: String,
    pub file_id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
}

pub async fn get_grammar_audio_clip(
    State(state): State<AppState>,
    Query(query): Query<AudioClipQuery>,
) -> Response {
    let Some((start_ms, dur_ms)) = validate_audio_clip_bounds(query.start_ms, query.end_ms) else {
        return json_error(StatusCode::BAD_REQUEST, "Invalid audio clip bounds.");
    };
    let session = match state
        .db
        .get_watch_session(None, &query.info_hash, query.file_id)
    {
        Ok(Some(s)) => s,
        Ok(None) => return json_error(StatusCode::NOT_FOUND, "Episode not found."),
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let Some(path) = resolve_local_media_file(&session.magnet_or_url) else {
        return json_error(StatusCode::NOT_FOUND, "Local media unavailable.");
    };

    let cache_key = format!(
        "{}:{}:{}:{}",
        query.info_hash, query.file_id, start_ms, dur_ms
    );
    if let Some(bytes) = audio_cache().lock().get(&cache_key).cloned() {
        return (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("audio/mpeg")),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, max-age=300"),
                ),
            ],
            bytes,
        )
            .into_response();
    }

    let pad_ms = 150_u64;
    let clipped_start = start_ms.saturating_sub(pad_ms);
    let clipped_dur = (dur_ms + pad_ms * 2).min(MAX_AUDIO_CLIP_MS + pad_ms * 2);
    let ss = format!("{}.{:03}", clipped_start / 1000, clipped_start % 1000);
    let t = format!("{}.{:03}", clipped_dur / 1000, clipped_dur % 1000);

    let output = tokio::time::timeout(
        Duration::from_secs(20),
        tokio::process::Command::new("ffmpeg")
            .kill_on_drop(true)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                &ss,
                "-i",
            ])
            .arg(&path)
            .args([
                "-map",
                "0:a:0",
                "-vn",
                "-t",
                &t,
                "-ac",
                "1",
                "-c:a",
                "libmp3lame",
                "-b:a",
                "96k",
                "-f",
                "mp3",
                "pipe:1",
            ])
            .output(),
    )
    .await;

    let bytes = match output {
        Ok(Ok(out)) if out.status.success() && !out.stdout.is_empty() => out.stdout,
        Ok(Ok(_)) => return json_error(StatusCode::BAD_GATEWAY, "Could not extract audio clip."),
        Ok(Err(err)) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
        Err(_) => return json_error(StatusCode::GATEWAY_TIMEOUT, "Audio extraction timed out."),
    };

    {
        let mut cache = audio_cache().lock();
        if cache.len() >= AUDIO_CACHE_LIMIT
            && let Some(oldest) = cache.keys().next().cloned()
        {
            cache.remove(&oldest);
        }
        cache.insert(cache_key, bytes.clone());
    }

    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("audio/mpeg")),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=300"),
            ),
        ],
        bytes,
    )
        .into_response()
}

pub async fn get_grammar_examples(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let Some(point) = find_point(&id) else {
        return json_error(StatusCode::NOT_FOUND, "Grammar point not found.");
    };
    match search_watched_subtitles(&state.db, point, 8) {
        Ok(examples) => Json(examples).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miiru_shared::{
        PlaybackHeartbeat,
        grammar::{GrammarLevel, GrammarPointState},
        subtitles::{SubtitleCue, SubtitleFormat},
    };

    #[test]
    fn bundled_sakubi_chapters_have_valid_tables_and_clean_formatting() {
        let cat = catalog();
        let mut total_tables = 0usize;

        for ch in &cat.chapters {
            let md = &ch.body_markdown;
            assert!(
                !md.contains("|  |") && !md.contains("| |"),
                "Empty table cell in chapter {}",
                ch.id
            );
            for bad in [
                "PhraseContraction",
                "KataKa-ta",
                "DesuDe-s",
                "見る見ない",
                "殺す殺さない",
                "切る殺す",
            ] {
                assert!(
                    !md.contains(bad),
                    "Concatenated table blob `{bad}` in chapter {}",
                    ch.id
                );
            }

            let lines: Vec<&str> = md.lines().collect();
            let mut i = 0;
            while i < lines.len() {
                if lines[i].starts_with("| ---") {
                    total_tables += 1;
                    assert!(
                        i > 0 && lines[i - 1].starts_with("| "),
                        "Missing table header row in chapter {}",
                        ch.id
                    );
                    fn parse_row(line: &str) -> Vec<&str> {
                        line.trim()
                            .trim_start_matches('|')
                            .trim_end_matches('|')
                            .split('|')
                            .map(str::trim)
                            .collect()
                    }
                    let header = parse_row(lines[i - 1]);
                    let sep = parse_row(lines[i]);
                    assert!(
                        header.len() >= 2,
                        "Expected at least 2 columns in chapter {}",
                        ch.id
                    );
                    assert_eq!(
                        header.len(),
                        sep.len(),
                        "Header/separator column mismatch in chapter {}",
                        ch.id
                    );
                    assert!(
                        header.iter().all(|cell| !cell.is_empty()),
                        "Empty table header cell in chapter {}",
                        ch.id
                    );

                    let mut body_rows = 0usize;
                    let mut j = i + 1;
                    while j < lines.len() && lines[j].starts_with('|') {
                        let cells = parse_row(lines[j]);
                        assert_eq!(
                            cells.len(),
                            header.len(),
                            "Row column mismatch in chapter {}",
                            ch.id
                        );
                        assert!(
                            cells.iter().all(|cell| !cell.is_empty()),
                            "Empty body cell in chapter {}",
                            ch.id
                        );
                        body_rows += 1;
                        j += 1;
                    }
                    assert!(
                        body_rows >= 1,
                        "Table has no body rows in chapter {}",
                        ch.id
                    );
                    i = j;
                } else {
                    i += 1;
                }
            }
        }

        assert_eq!(total_tables, 7, "Expected all 7 Sakubi tables to be present");
    }

    #[test]
    fn bundled_dataset_has_all_upstream_chapters_and_points() {
        let cat = catalog();
        assert_eq!(cat.chapters.len(), 81);
        assert_eq!(cat.grammar_points.len(), 526);
        assert_eq!(
            cat.grammar_points
                .iter()
                .filter(|p| p.level == GrammarLevel::N5)
                .count(),
            81
        );
        assert_eq!(
            cat.grammar_points
                .iter()
                .filter(|p| p.level == GrammarLevel::N4)
                .count(),
            98
        );
        assert_eq!(
            cat.grammar_points
                .iter()
                .filter(|p| p.level == GrammarLevel::N3)
                .count(),
            101
        );
        assert_eq!(
            cat.grammar_points
                .iter()
                .filter(|p| p.level == GrammarLevel::N2)
                .count(),
            123
        );
        assert_eq!(
            cat.grammar_points
                .iter()
                .filter(|p| p.level == GrammarLevel::N1)
                .count(),
            123
        );
        assert!(cat.grammar_points.iter().all(|p| !p.match_patterns.is_empty()));
    }

    #[test]
    fn searches_watched_subtitles_for_grammar_matches() {
        let db = Database::open_in_memory().unwrap();
        let track = SubtitleTrack {
            id: "sub-0".into(),
            label: "Japanese".into(),
            language: Some("ja".into()),
            format: SubtitleFormat::Srt,
            cues: vec![
                SubtitleCue {
                    index: 0,
                    start_ms: 12_000,
                    end_ms: 15_000,
                    text: "明日は雨が降るかもしれない。".into(),
                    speaker: None,
                },
                SubtitleCue {
                    index: 1,
                    start_ms: 20_000,
                    end_ms: 23_000,
                    text: "今日はいい天気だ。".into(),
                    speaker: None,
                },
            ],
            segments: Vec::new(),
        };
        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 0,
            info_hash: "abc123".into(),
            torrent_title: "[SubsPlease] Frieren - 01 (1080p)".into(),
            file_id: 0,
            file_name: "[SubsPlease] Frieren - 01.mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:abc123".into(),
            position_sec: 12.0,
            duration_sec: 1440.0,
            playback_rate: 1.0,
            is_playing: false,
            subtitle_track: Some("Japanese".into()),
            subtitle_track_data: Some(track),
            subtitle_offset_ms: 0,
            secondary_subtitle_track: None,
            secondary_subtitle_track_data: None,
            secondary_subtitle_offset_ms: 0,
        })
        .unwrap();

        let point = catalog()
            .grammar_points
            .iter()
            .find(|p| p.match_patterns.iter().any(|m| m == "かもしれない"))
            .expect("kamoshirenai point exists");
        let hits = search_watched_subtitles(&db, point, 8).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].sentence, "明日は雨が降るかもしれない。");
        assert_eq!(hits[0].prev_sentence, None);
        assert_eq!(hits[0].next_sentence.as_deref(), Some("今日はいい天気だ。"));
        assert!(!hits[0].audio_available);
        assert_eq!(hits[0].timestamp_ms, 12_000);
        assert_eq!(hits[0].end_ms, 15_000);
        assert_eq!(hits[0].episode_label, "EP 1");

        let counts = seen_grammar_counts(&db).unwrap();
        assert_eq!(counts.get(&point.id).copied(), Some(1));

        assert_eq!(validate_audio_clip_bounds(1000, 4000), Some((1000, 3000)));
        assert_eq!(validate_audio_clip_bounds(4000, 4000), None);
        assert_eq!(validate_audio_clip_bounds(0, 30_000), None);
    }

    #[test]
    fn progress_summary_computes_openjlpt_only_and_reset_isolates_state() {
        let db = Database::open_in_memory().unwrap();
        let mut saved = db.get_grammar_trainer().unwrap();
        saved.trainer.points.insert(
            "wa".into(),
            GrammarPointState {
                status: GrammarStatus::Known,
                ..Default::default()
            },
        );
        saved
            .trainer
            .chapters
            .insert("sakubi-being".into(), miiru_shared::grammar::ChapterStatus::Done);
        record_today_known_count(&mut saved);
        db.save_grammar_trainer(saved).unwrap();

        let summary = progress_summary(&db).unwrap();
        assert_eq!(summary.known_points, 1);
        assert_eq!(summary.total_points, 526);
        assert_eq!(summary.known_percentage, trainer_grammar_percentage(1, 526));
        assert_eq!(summary.chapters_done, 1);
        assert_eq!(summary.levels[0].level, GrammarLevel::N5);
        assert_eq!(summary.levels[0].known, 1);
        assert_eq!(summary.levels[0].total, 81);

        // Reset N5 only -> keeps Yokubi chapter intact.
        let mut s = db.get_grammar_trainer().unwrap();
        let n5_ids: Vec<&str> = catalog()
            .grammar_points
            .iter()
            .filter(|p| p.level == GrammarLevel::N5)
            .map(|p| p.id.as_str())
            .collect();
        s.trainer.reset_points(n5_ids);
        db.save_grammar_trainer(s).unwrap();
        let after_n5 = progress_summary(&db).unwrap();
        assert_eq!(after_n5.known_points, 0);
        assert_eq!(after_n5.chapters_done, 1);

        // Reset all -> clears both points and chapters.
        let mut s = db.get_grammar_trainer().unwrap();
        s.trainer.reset_all();
        db.save_grammar_trainer(s).unwrap();
        let after_all = progress_summary(&db).unwrap();
        assert_eq!(after_all.known_points, 0);
        assert_eq!(after_all.chapters_done, 0);
    }

    #[test]
    fn subtitle_grammar_index_caches_across_restarts_and_speeds_up_queries() {
        let db = Database::open_in_memory().unwrap();
        for ep in 0..15 {
            let cues: Vec<miiru_shared::subtitles::SubtitleCue> = (0..120)
                .map(|i| miiru_shared::subtitles::SubtitleCue {
                    index: i,
                    start_ms: (i as u64) * 2000,
                    end_ms: (i as u64) * 2000 + 1800,
                    text: if ep < 3 && i % 20 == 0 {
                        format!("明日は雨が降るかもしれない。({ep}-{i})")
                    } else {
                        format!("普通の会話のセリフです。({ep}-{i})")
                    },
                    speaker: None,
                })
                .collect();
            let track = SubtitleTrack {
                id: format!("sub-{ep}"),
                label: "Japanese".into(),
                language: Some("ja".into()),
                format: SubtitleFormat::Srt,
                cues,
                segments: Vec::new(),
            };
            db.upsert_playback_heartbeat(&PlaybackHeartbeat {
                user_id: None,
                torrent_id: 0,
                info_hash: format!("{ep:040x}"),
                torrent_title: format!("[Sub] BenchShow - {:02}.mkv", ep + 1),
                file_id: 0,
                file_name: format!("BenchShow - {:02}.mkv", ep + 1),
                magnet_or_url: format!("magnet:?xt=urn:btih:{ep:040x}"),
                position_sec: 100.0,
                duration_sec: 1400.0,
                playback_rate: 1.0,
                is_playing: false,
                subtitle_track: Some(format!("ep{ep}.srt")),
                subtitle_track_data: Some(track),
                subtitle_offset_ms: 0,
                secondary_subtitle_track: None,
                secondary_subtitle_track_data: None,
                secondary_subtitle_offset_ms: 0,
            })
            .unwrap();
        }

        let pt = catalog()
            .grammar_points
            .iter()
            .find(|p| p.match_patterns.iter().any(|m| m.contains("かもしれない")))
            .expect("kamoshirenai point exists");

        // Cold build populates SQLite subtitle_grammar_index.
        *seen_counts_cache().lock() = None;
        let t_cold = std::time::Instant::now();
        let cold_counts = seen_grammar_counts(&db).unwrap();
        let cold_elapsed = t_cold.elapsed();
        assert!(cold_counts.get(&pt.id).copied().unwrap_or(0) >= 18);

        // Simulate server restart by clearing in-memory cache: SQLite index serves counts without re-parsing subtitles.
        *seen_counts_cache().lock() = None;
        let t_warm = std::time::Instant::now();
        let warm_counts = seen_grammar_counts(&db).unwrap();
        let warm_elapsed = t_warm.elapsed();
        assert_eq!(cold_counts, warm_counts);

        // Detail search uses SQLite index to skip all 12 non-matching episodes.
        let t_search = std::time::Instant::now();
        let examples = search_watched_subtitles(&db, pt, 6).unwrap();
        let search_elapsed = t_search.elapsed();
        assert_eq!(examples.len(), 6);
        eprintln!(
            "BENCH subtitle_grammar_index: cold={:?} warm_sqlite={:?} indexed_search={:?}",
            cold_elapsed, warm_elapsed, search_elapsed
        );
    }

    #[test]
    fn every_conjugation_form_maps_to_valid_catalog_reference() {
        use miiru_shared::conjugation::{ConjugationForm, GrammarRef, WordClass, reference_for};
        let cat = catalog();
        for class in WordClass::ALL {
            for form in ConjugationForm::ALL {
                let got = reference_for(class, form);
                if form.applies_to(class) {
                    let target = got.unwrap_or_else(|| {
                        panic!("missing GrammarRef for ({class:?}, {form:?})")
                    });
                    match target {
                        GrammarRef::Chapter(id) => assert!(
                            cat.chapters.iter().any(|c| c.id == id),
                            "unknown Sakubi chapter '{id}' for ({class:?}, {form:?})"
                        ),
                        GrammarRef::Point(id) => assert!(
                            cat.grammar_points.iter().any(|p| p.id == id),
                            "unknown Grammar point '{id}' for ({class:?}, {form:?})"
                        ),
                    }
                } else {
                    assert!(
                        got.is_none(),
                        "unexpected GrammarRef for non-applicable ({class:?}, {form:?})"
                    );
                }
            }
        }
    }
}
