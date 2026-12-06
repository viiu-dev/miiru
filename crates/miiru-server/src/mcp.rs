use std::{convert::Infallible, time::Duration};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures::stream;
use miiru_shared::{
    McpAccessMode, PlayerRemoteCommand, clean_anime_title,
    grammar::{GrammarLevel, GrammarStatus},
    parse_episode_number,
    shinchoku::{CreateManualEntryRequest, viiset_weights},
    subtitles::SubtitleTrack,
};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState, grammar, json_error, shinchoku,
    stats_cache::CacheMode,
};

const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

pub fn hash_token(token: &str) -> String {
    let d = digest::digest(&digest::SHA256, token.as_bytes());
    let mut out = String::with_capacity(64);
    for b in d.as_ref() {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn verify_bearer_token(headers: &HeaderMap, expected_hash: Option<&str>) -> bool {
    let Some(expected) = expected_hash.filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(raw) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(token) = raw.strip_prefix("Bearer ").map(str::trim) else {
        return false;
    };
    let actual = hash_token(token);
    constant_time_eq(actual.as_bytes(), expected.as_bytes())
}

#[derive(Serialize)]
pub struct GeneratedTokenResponse {
    pub token: String,
    pub token_prefix: String,
}

pub async fn generate_token(State(state): State<AppState>) -> Response {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 24];
    if rng.fill(&mut bytes).is_err() {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "Could not generate token.");
    }
    let token = format!("miiru_{}", URL_SAFE_NO_PAD.encode(bytes));
    let prefix: String = token.chars().take(12).collect();
    let hashed = hash_token(&token);

    let mut settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    settings.mcp.token_hash = Some(hashed);
    settings.mcp.token_prefix = Some(prefix.clone());
    if let Err(e) = state.db.save_settings(None, settings, None, None) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(GeneratedTokenResponse {
        token,
        token_prefix: prefix,
    })
    .into_response()
}

pub async fn revoke_token(State(state): State<AppState>) -> Response {
    let mut settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    settings.mcp.token_hash = None;
    settings.mcp.token_prefix = None;
    if let Err(e) = state.db.save_settings(None, settings, None, None) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    StatusCode::NO_CONTENT.into_response()
}

pub async fn player_remote_sse(
    State(state): State<AppState>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.player_remote_tx.subscribe();
    let stream = stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(cmd) => {
                    if let Ok(data) = serde_json::to_string(&cmd) {
                        return Some((Ok(Event::default().event("command").data(data)), rx));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(20))
            .text("ping"),
    )
}

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn rpc_ok(id: Value, result: Value) -> Response {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
    .into_response()
}

fn rpc_err(id: Value, code: i64, message: impl Into<String>) -> Response {
    Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        }
    }))
    .into_response()
}

fn tool_text_result(value: Value, is_error: bool) -> Value {
    let text = match value {
        Value::String(s) => s,
        other => serde_json::to_string_pretty(&other).unwrap_or_else(|_| other.to_string()),
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

fn is_write_tool(name: &str) -> bool {
    matches!(
        name,
        "update_grammar_status"
            | "update_grammar_note"
            | "add_log_entry"
            | "open_episode_at_timestamp"
            | "control_playback"
    )
}

fn tool_definitions() -> Value {
    let tool = |name: &str, desc: &str, read_only: bool, props: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": desc,
            "inputSchema": {
                "type": "object",
                "properties": props,
                "required": required,
            },
            "annotations": {
                "readOnlyHint": read_only
            }
        })
    };
    json!({
        "tools": [
            tool("get_overview_stats", "Get Miiru statistics overview and study summary.", true, json!({}), &[]),
            tool("get_viiset_progress", "Get active viiset weights and progress breakdown.", true, json!({}), &[]),
            tool("get_jlpt_forecasts", "Get JLPT milestone forecasts.", true, json!({}), &[]),
            tool("get_metric_history", "Get metric history series.", true, json!({
                "metric": { "type": "string", "description": "immersion, output, vocabulary, kanji, or grammar" },
                "days": { "type": "integer", "description": "7, 30, 90, or 365" }
            }), &[]),
            tool("get_study_weaknesses", "List weakest Kana, Conjugation forms/words, and active Learning Grammar points.", true, json!({}), &[]),
            tool("search_grammar", "Search JLPT N5-N1 grammar points.", true, json!({
                "query": { "type": "string" },
                "level": { "type": "string", "description": "Optional N5-N1 filter" },
                "limit": { "type": "integer" }
            }), &["query"]),
            tool("get_grammar_point", "Get full grammar point details, status, note, and anime examples.", true, json!({
                "id": { "type": "string" }
            }), &["id"]),
            tool("get_sakubi_chapter", "Get a Sakubi grammar chapter by id or lesson number.", true, json!({
                "chapter": { "type": "string", "description": "Chapter id or lesson number" }
            }), &["chapter"]),
            tool("update_grammar_status", "Update a grammar point status (new, learning, known).", false, json!({
                "id": { "type": "string" },
                "status": { "type": "string", "enum": ["new", "learning", "known"] }
            }), &["id", "status"]),
            tool("update_grammar_note", "Update personal note for a grammar point.", false, json!({
                "id": { "type": "string" },
                "note": { "type": "string" }
            }), &["id", "note"]),
            tool("add_log_entry", "Log a manual Shinchoku study entry.", false, json!({
                "metric": { "type": "string" },
                "amount": { "type": "number" },
                "note": { "type": "string" },
                "checkpoint": { "type": "boolean" }
            }), &["metric", "amount"]),
            tool("list_library", "List Continue Watching sessions and Favourites.", true, json!({}), &[]),
            tool("list_mined_words", "List mined words from SQLite.", true, json!({
                "anime": { "type": "string" },
                "limit": { "type": "integer" }
            }), &[]),
            tool("list_bookmarks", "List bookmarked subtitle cues.", true, json!({
                "anime": { "type": "string" },
                "limit": { "type": "integer" }
            }), &[]),
            tool("search_subtitles", "Search watched subtitles for a phrase with surrounding context.", true, json!({
                "query": { "type": "string" },
                "limit": { "type": "integer" }
            }), &["query"]),
            tool("open_episode_at_timestamp", "Open a library episode at a timestamp in an active Miiru player.", false, json!({
                "info_hash": { "type": "string" },
                "file_id": { "type": "integer" },
                "timestamp_ms": { "type": "integer" }
            }), &["info_hash", "file_id", "timestamp_ms"]),
            tool("control_playback", "Control playback (play, pause, seek) on an active Miiru player.", false, json!({
                "action": { "type": "string", "enum": ["play", "pause", "seek"] },
                "position_sec": { "type": "number" }
            }), &["action"])
        ]
    })
}

pub async fn handle_mcp_http(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    if !settings.mcp.enabled {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !verify_bearer_token(&headers, settings.mcp.token_hash.as_deref()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized" })),
        )
            .into_response();
    }

    let req: JsonRpcRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(err) => return rpc_err(Value::Null, -32700, format!("Parse error: {err}")),
    };
    let id = match req.id {
        Some(id) => id,
        None => return StatusCode::ACCEPTED.into_response(),
    };

    match req.method.as_str() {
        "initialize" => rpc_ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "miiru",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        ),
        "ping" => rpc_ok(id, json!({})),
        "tools/list" => rpc_ok(id, tool_definitions()),
        "tools/call" => {
            let name = req
                .params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if is_write_tool(name) && settings.mcp.access_mode != McpAccessMode::ReadWrite {
                return rpc_ok(
                    id,
                    tool_text_result(
                        Value::String(
                            "Permission denied: MCP access mode is read-only. Enable Read & Write in Settings -> MCP."
                                .to_owned(),
                        ),
                        true,
                    ),
                );
            }
            match execute_tool(&state, &settings, name, &args).await {
                Ok(val) => rpc_ok(id, tool_text_result(val, false)),
                Err(msg) => rpc_ok(id, tool_text_result(Value::String(msg), true)),
            }
        }
        other => rpc_err(id, -32601, format!("Method not found: {other}")),
    }
}

async fn execute_tool(
    state: &AppState,
    settings: &miiru_shared::AppSettings,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "get_overview_stats" => {
            let grammar_summary = grammar::progress_summary(&state.db).map_err(|e| e.to_string())?;
            let shinchoku_stats = if settings.shinchoku.is_configured() {
                shinchoku::load_statistics(
                    &state.db,
                    &state.shinchoku_http,
                    &state.stats_cache,
                    &settings.shinchoku,
                    "immersion",
                    30,
                    CacheMode::Standard,
                )
                .await
                .ok()
                .map(|(s, _)| serde_json::to_value(s).unwrap_or(Value::Null))
            } else {
                None
            };
            Ok(json!({
                "shinchoku_configured": settings.shinchoku.is_configured(),
                "statistics": shinchoku_stats,
                "grammar_progress": grammar_summary,
            }))
        }
        "get_viiset_progress" => {
            let (v, i, o, g) = viiset_weights(settings.shinchoku.use_grammar_trainer_stats);
            let progress = if settings.shinchoku.is_configured() {
                shinchoku::load_statistics(
                    &state.db,
                    &state.shinchoku_http,
                    &state.stats_cache,
                    &settings.shinchoku,
                    "immersion",
                    30,
                    CacheMode::Standard,
                )
                .await
                .ok()
                .map(|(s, _)| serde_json::to_value(s.progress).unwrap_or(Value::Null))
            } else {
                None
            };
            Ok(json!({
                "use_grammar_trainer_stats": settings.shinchoku.use_grammar_trainer_stats,
                "weights": {
                    "vocabulary": v,
                    "immersion": i,
                    "output": o,
                    "grammar": g,
                },
                "progress": progress,
            }))
        }
        "get_jlpt_forecasts" => {
            if !settings.shinchoku.is_configured() {
                return Err("Shinchoku is not configured.".into());
            }
            let (stats, _) = shinchoku::load_statistics(
                &state.db,
                &state.shinchoku_http,
                &state.stats_cache,
                &settings.shinchoku,
                "immersion",
                90,
                CacheMode::Standard,
            )
            .await
            .map_err(|e| e.message)?;
            Ok(json!({
                "date": stats.date,
                "preset": stats.progress.preset,
                "percentage": stats.progress.percentage,
                "include_grammar_in_forecasts": settings.shinchoku.include_grammar_in_forecasts,
                "grammar_forecast": if settings.shinchoku.use_grammar_trainer_stats {
                    Some(grammar::grammar_forecast_data(&state.db, &stats.date).0)
                } else {
                    None
                },
            }))
        }
        "get_metric_history" => {
            if !settings.shinchoku.is_configured() {
                return Err("Shinchoku is not configured.".into());
            }
            let metric = args
                .get("metric")
                .and_then(Value::as_str)
                .unwrap_or("immersion");
            let days = args.get("days").and_then(Value::as_u64).unwrap_or(30) as u32;
            let (stats, _) = shinchoku::load_statistics(
                &state.db,
                &state.shinchoku_http,
                &state.stats_cache,
                &settings.shinchoku,
                metric,
                days,
                CacheMode::Standard,
            )
            .await
            .map_err(|e| e.message)?;
            Ok(json!({
                "metric": metric,
                "days": days,
                "history": stats.history,
            }))
        }
        "get_study_weaknesses" => {
            let kana_saved = state.db.get_kana_trainer().map_err(|e| e.to_string())?;
            let mut weak_kana: Vec<(String, f64, u64)> = kana_saved
                .trainer
                .stats
                .iter()
                .filter(|(_, p)| p.attempts > 0)
                .map(|(k, p)| (k.clone(), p.correct as f64 / p.attempts as f64, p.attempts))
                .collect();
            weak_kana.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.cmp(&a.2)));
            weak_kana.truncate(10);

            let conj_saved = state
                .db
                .get_conjugation_trainer()
                .map_err(|e| e.to_string())?;
            let mut weak_forms: Vec<(String, f64, u64)> = conj_saved
                .trainer
                .form_stats
                .iter()
                .filter(|(_, p)| p.attempts > 0)
                .map(|(k, p)| (k.clone(), p.correct as f64 / p.attempts as f64, p.attempts))
                .collect();
            weak_forms.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.cmp(&a.2)));
            weak_forms.truncate(8);

            let gram_saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let cat = grammar::catalog();
            let learning_grammar: Vec<Value> = cat
                .grammar_points
                .iter()
                .filter(|p| gram_saved.trainer.point_status(&p.id) == GrammarStatus::Learning)
                .take(25)
                .map(|p| {
                    json!({
                        "id": p.id,
                        "pattern": p.pattern,
                        "level": p.level.as_str(),
                        "meaning": p.meaning,
                    })
                })
                .collect();

            Ok(json!({
                "weak_kana": weak_kana.into_iter().map(|(k, acc, n)| json!({ "kana": k, "accuracy": (acc * 100.0).round(), "attempts": n })).collect::<Vec<_>>(),
                "weak_conjugation_forms": weak_forms.into_iter().map(|(k, acc, n)| json!({ "form": k, "accuracy": (acc * 100.0).round(), "attempts": n })).collect::<Vec<_>>(),
                "learning_grammar": learning_grammar,
            }))
        }
        "search_grammar" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_lowercase();
            let level = args
                .get("level")
                .and_then(Value::as_str)
                .and_then(GrammarLevel::from_key);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).min(50) as usize;
            let saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let hits: Vec<Value> = grammar::catalog()
                .grammar_points
                .iter()
                .filter(|pt| level.is_none_or(|l| pt.level == l))
                .filter(|pt| {
                    query.is_empty()
                        || pt.pattern.to_lowercase().contains(&query)
                        || pt.meaning.to_lowercase().contains(&query)
                        || pt.romaji.to_lowercase().contains(&query)
                        || pt.id.to_lowercase().contains(&query)
                })
                .take(limit)
                .map(|pt| {
                    json!({
                        "id": pt.id,
                        "pattern": pt.pattern,
                        "level": pt.level.as_str(),
                        "meaning": pt.meaning,
                        "status": saved.trainer.point_status(&pt.id).key(),
                    })
                })
                .collect();
            Ok(json!({ "results": hits }))
        }
        "get_grammar_point" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or("Missing id")?;
            let pt = grammar::find_point(id).ok_or("Grammar point not found.")?;
            let saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let examples =
                grammar::search_watched_subtitles(&state.db, pt, 5).unwrap_or_default();
            Ok(json!({
                "point": pt,
                "status": saved.trainer.point_status(&pt.id).key(),
                "note": saved.trainer.points.get(&pt.id).map(|p| p.note.as_str()).unwrap_or(""),
                "seen_in_anime": examples,
            }))
        }
        "get_sakubi_chapter" => {
            let key = args
                .get("chapter")
                .and_then(Value::as_str)
                .ok_or("Missing chapter")?
                .trim();
            let num_parse = key.parse::<u32>().ok();
            let ch = grammar::catalog()
                .chapters
                .iter()
                .find(|c| c.id == key || num_parse == Some(c.number))
                .ok_or("Sakubi chapter not found.")?;
            let saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            Ok(json!({
                "chapter": ch,
                "status": saved.trainer.chapter_status(&ch.id).key(),
            }))
        }
        "update_grammar_status" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("Missing id")?;
            let status_str = args
                .get("status")
                .and_then(Value::as_str)
                .ok_or("Missing status")?;
            if grammar::find_point(id).is_none() {
                return Err("Grammar point not found.".into());
            }
            let status = match status_str {
                "new" => GrammarStatus::New,
                "learning" => GrammarStatus::Learning,
                "known" => GrammarStatus::Known,
                _ => return Err("Status must be new, learning, or known.".into()),
            };
            let mut saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let entry = saved.trainer.points.entry(id.to_owned()).or_default();
            entry.status = status;
            entry.synced_from_chapter = None;
            grammar::record_today_known_count(&mut saved);
            state
                .db
                .save_grammar_trainer(saved)
                .map_err(|e| e.to_string())?;
            if settings.shinchoku.use_grammar_trainer_stats {
                shinchoku::invalidate_cache(state, &settings.shinchoku);
            }
            shinchoku::notify_sync_dirty(state, "study");
            Ok(json!({ "id": id, "status": status.key() }))
        }
        "update_grammar_note" => {
            let id = args.get("id").and_then(Value::as_str).ok_or("Missing id")?;
            let note = args
                .get("note")
                .and_then(Value::as_str)
                .ok_or("Missing note")?;
            if grammar::find_point(id).is_none() {
                return Err("Grammar point not found.".into());
            }
            let mut saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let entry = saved.trainer.points.entry(id.to_owned()).or_default();
            entry.note = note.to_owned();
            state
                .db
                .save_grammar_trainer(saved)
                .map_err(|e| e.to_string())?;
            shinchoku::notify_sync_dirty(state, "study");
            Ok(json!({ "id": id, "note": note }))
        }
        "add_log_entry" => {
            let metric = args
                .get("metric")
                .and_then(Value::as_str)
                .ok_or("Missing metric")?
                .to_owned();
            let amount = args
                .get("amount")
                .and_then(Value::as_f64)
                .ok_or("Missing amount")?;
            let note = args.get("note").and_then(Value::as_str).map(str::to_owned);
            let checkpoint = args
                .get("checkpoint")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let req = CreateManualEntryRequest {
                metric,
                amount,
                occurred_at: None,
                checkpoint,
                note,
            };
            let entry = shinchoku::post_manual_entry_direct(
                &state.shinchoku_http,
                &settings.shinchoku,
                req,
            )
            .await
            .map_err(|e| e.to_string())?;
            shinchoku::invalidate_cache(state, &settings.shinchoku);
            Ok(serde_json::to_value(entry).unwrap_or(Value::Null))
        }
        "list_library" => {
            let lib = state.db.export_library_sync().map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(lib).unwrap_or(Value::Null))
        }
        "list_mined_words" => {
            let anime = args.get("anime").and_then(Value::as_str);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50).min(200) as usize;
            let words = state
                .db
                .list_mined_words(None, anime, None, Some(limit))
                .map_err(|e| e.to_string())?;
            Ok(json!({ "words": words }))
        }
        "list_bookmarks" => {
            let anime = args.get("anime").and_then(Value::as_str);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50).min(200) as usize;
            let bms = state
                .db
                .list_bookmarked_cues(None, anime, None, Some(limit))
                .map_err(|e| e.to_string())?;
            Ok(json!({ "bookmarks": bms }))
        }
        "search_subtitles" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or("Missing query")?
                .trim();
            if query.is_empty() {
                return Err("Query cannot be empty.".into());
            }
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(15).min(50) as usize;
            let fps = state
                .db
                .list_subtitle_session_fingerprints(60)
                .map_err(|e| e.to_string())?;
            let mut hits = Vec::new();
            for (info_hash, file_id, _) in fps {
                if hits.len() >= limit {
                    break;
                }
                let Some(session) = state
                    .db
                    .get_subtitle_session_by_key(&info_hash, file_id)
                    .map_err(|e| e.to_string())?
                else {
                    continue;
                };
                let Some(raw) = session.subtitle_track_json.as_deref() else {
                    continue;
                };
                let Ok(track) = serde_json::from_str::<SubtitleTrack>(raw) else {
                    continue;
                };
                let anime_title = clean_anime_title(&session.torrent_title);
                let episode = parse_episode_number(&session.file_name);
                for (idx, cue) in track.cues.iter().enumerate() {
                    if hits.len() >= limit {
                        break;
                    }
                    if cue.text.contains(query) {
                        let prev = idx
                            .checked_sub(1)
                            .and_then(|p| track.cues.get(p))
                            .map(|c| c.text.trim().to_owned());
                        let next = track.cues.get(idx + 1).map(|c| c.text.trim().to_owned());
                        let ts_ms = cue.start_ms.saturating_add_signed(-session.subtitle_offset_ms);
                        hits.push(json!({
                            "info_hash": session.info_hash,
                            "file_id": session.file_id,
                            "anime_title": anime_title,
                            "episode": episode,
                            "timestamp_ms": ts_ms,
                            "sentence": cue.text.trim(),
                            "prev": prev,
                            "next": next,
                        }));
                    }
                }
            }
            Ok(json!({ "matches": hits }))
        }
        "open_episode_at_timestamp" => {
            if state.player_remote_tx.receiver_count() == 0 {
                return Ok(json!({
                    "delivered": false,
                    "message": "No active Miiru client is connected."
                }));
            }
            let info_hash = args
                .get("info_hash")
                .and_then(Value::as_str)
                .ok_or("Missing info_hash")?;
            let file_id = args
                .get("file_id")
                .and_then(Value::as_u64)
                .ok_or("Missing file_id")? as usize;
            let timestamp_ms = args
                .get("timestamp_ms")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let session = state
                .db
                .get_watch_session(None, info_hash, file_id)
                .map_err(|e| e.to_string())?
                .ok_or("Episode not found in library.")?;
            let _ = state
                .player_remote_tx
                .send(PlayerRemoteCommand::OpenEpisode {
                    magnet_or_url: session.magnet_or_url,
                    torrent_title: session.torrent_title,
                    file_id,
                    timestamp_ms,
                });
            Ok(json!({ "delivered": true, "info_hash": info_hash, "file_id": file_id, "timestamp_ms": timestamp_ms }))
        }
        "control_playback" => {
            if state.player_remote_tx.receiver_count() == 0 {
                return Ok(json!({
                    "delivered": false,
                    "message": "No active Miiru player client is connected."
                }));
            }
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .ok_or("Missing action")?;
            let cmd = match action {
                "play" => PlayerRemoteCommand::Play,
                "pause" => PlayerRemoteCommand::Pause,
                "seek" => {
                    let position_sec = args
                        .get("position_sec")
                        .and_then(Value::as_f64)
                        .ok_or("Missing position_sec for seek")?;
                    PlayerRemoteCommand::Seek { position_sec }
                }
                _ => return Err("Action must be play, pause, or seek.".into()),
            };
            let _ = state.player_remote_tx.send(cmd);
            Ok(json!({ "delivered": true, "action": action }))
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::header::{AUTHORIZATION, HeaderValue};

    #[test]
    fn bearer_token_hash_and_verification() {
        let token = "miiru_test_secret_token_123";
        let hashed = hash_token(token);
        assert_eq!(hashed.len(), 64);

        // No token configured -> open
        let empty_headers = HeaderMap::new();
        assert!(verify_bearer_token(&empty_headers, None));

        // Token configured -> missing header rejected
        assert!(!verify_bearer_token(&empty_headers, Some(&hashed)));

        // Wrong token rejected
        let mut bad_headers = HeaderMap::new();
        bad_headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer wrong"));
        assert!(!verify_bearer_token(&bad_headers, Some(&hashed)));

        // Valid token accepted
        let mut good_headers = HeaderMap::new();
        good_headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
        assert!(verify_bearer_token(&good_headers, Some(&hashed)));
    }

    #[tokio::test]
    async fn mcp_enforces_disabled_default_bearer_auth_and_read_write_permissions() {
        use axum::routing::post;

        let db = std::sync::Arc::new(crate::db::Database::open_in_memory().unwrap());
        let http = reqwest::Client::new();
        let data_dir = std::env::temp_dir().join("miiru-mcp-test");
        let _ = std::fs::create_dir_all(&data_dir);
        let state = AppState {
            db: db.clone(),
            http: http.clone(),
            shinchoku_http: http.clone(),
            stats_cache: crate::stats_cache::StatsCache::new(db.clone()),
            shinchoku_wake: std::sync::Arc::new(tokio::sync::Notify::new()),
            flaresolverr: crate::trackers::flaresolverr::FlareSolverrClient::with_data_dir(
                http.clone(),
                data_dir.clone(),
            ),
            flaresolverr_mgr:
                crate::trackers::flaresolverr::FlareSolverrProcessManager::new(data_dir.clone()),
            jimaku: crate::jimaku::JimakuClient::new(http.clone()),
            streams: std::sync::Arc::new(
                crate::stream::StreamManager::new(64, data_dir.join("offline.json"))
                    .await
                    .unwrap(),
            ),
            discord: crate::discord::DiscordRpc::start(Default::default(), 0, None),
            data_dir: data_dir.clone(),
            plugin_write: Default::default(),
            mining_job: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            assets_dir: data_dir.clone(),
            releases: Default::default(),
            player_remote_tx: tokio::sync::broadcast::channel(8).0,
        };
        let app = axum::Router::new()
            .route("/mcp", post(handle_mcp_http))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let endpoint = format!("http://{addr}/mcp");

        let call_mcp = |http: reqwest::Client, url: String, auth: Option<&str>, body: Value| {
            let auth = auth.map(str::to_owned);
            async move {
                let mut req = http.post(&url).json(&body);
                if let Some(tok) = auth {
                    req = req.bearer_auth(tok);
                }
                let resp = req.send().await.unwrap();
                let status = resp.status();
                let json: Value = resp.json().await.unwrap_or(Value::Null);
                (status, json)
            }
        };

        // 1. Disabled by default -> 404 Not Found
        let (st, _) = call_mcp(
            http.clone(),
            endpoint.clone(),
            None,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        // 2. Enable MCP (ReadOnly + Bearer token)
        let secret = "miiru_unit_test_secret";
        let mut settings = db.get_settings(None).unwrap();
        settings.mcp.enabled = true;
        settings.mcp.access_mode = McpAccessMode::ReadOnly;
        settings.mcp.token_hash = Some(hash_token(secret));
        settings.mcp.token_prefix = Some("miiru_unit_t".into());
        db.save_settings(None, settings.clone(), None, None).unwrap();

        // Missing token -> 401
        let (st, _) = call_mcp(
            http.clone(),
            endpoint.clone(),
            None,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);

        // Valid token -> initialize succeeds
        let (st, init) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(init["result"]["serverInfo"]["name"], "miiru");

        // Read tool works in ReadOnly mode
        let (st, search) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "search_grammar", "arguments": { "query": "from", "level": "N5" } }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(search["result"]["isError"], false);

        // Write tool blocked in ReadOnly mode
        let (st, denied) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "update_grammar_status", "arguments": { "id": "wa", "status": "known" } }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(denied["result"]["isError"], true);
        assert_eq!(db.get_grammar_trainer().unwrap().trainer.point_status("wa"), GrammarStatus::New);

        // 3. Switch to ReadWrite -> write tool succeeds and persists
        settings.mcp.access_mode = McpAccessMode::ReadWrite;
        db.save_settings(None, settings, None, None).unwrap();

        let (st, updated) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "update_grammar_status", "arguments": { "id": "wa", "status": "known" } }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(updated["result"]["isError"], false);
        assert_eq!(db.get_grammar_trainer().unwrap().trainer.point_status("wa"), GrammarStatus::Known);

        // Player control returns clean status when no client is connected
        let (st, ctrl) = call_mcp(
            http,
            endpoint,
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "control_playback", "arguments": { "action": "pause" } }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ctrl["result"]["isError"], false);
        assert!(ctrl["result"]["content"][0]["text"].as_str().unwrap().contains("No active Miiru player"));

        let _ = std::fs::remove_dir_all(&data_dir);
    }
}
