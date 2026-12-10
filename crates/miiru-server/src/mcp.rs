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
            | "import_grammar"
            | "import_grammar_book_text"
            | "delete_imported_grammar"
            | "add_log_entry"
            | "open_episode_at_timestamp"
            | "control_playback"
    )
}

fn import_grammar_schema() -> Value {
    let example_item = json!({
        "type": "object",
        "properties": {
            "ja": { "type": "string" },
            "furigana": { "type": "string" },
            "en": { "type": "string" }
        },
        "required": ["ja", "en"]
    });
    let item_props = json!({
        "id": { "type": "string" },
        "pattern": { "type": "string" },
        "meaning": { "type": "string" },
        "level": { "type": "string", "enum": ["N5", "N4", "N3", "N2", "N1"] },
        "reading": { "type": "string" },
        "romaji": { "type": "string" },
        "formation": { "type": "string" },
        "notes": { "type": "string" },
        "chapter": { "type": "string" },
        "page": { "type": "string" },
        "register": { "type": "string", "enum": ["neutral", "spoken", "written", "formal"] },
        "status": { "type": "string", "enum": ["new", "learning", "known"] },
        "tags": { "type": "array", "items": { "type": "string" } },
        "match_patterns": { "type": "array", "items": { "type": "string" } },
        "examples": { "type": "array", "items": example_item }
    });
    json!({
        "source": { "type": "string", "description": "Book or source name (e.g. 'Genki I Ch. 3', 'Tobira Ch. 5', 'DoJG Basic', 'Bunpro')" },
        "default_status": { "type": "string", "enum": ["new", "learning", "known"], "description": "Default status for imported items without an explicit status" },
        "merge_strategy": { "type": "string", "enum": ["match_or_create", "match_only", "create_only"], "description": "How to handle catalog matches (default: match_or_create)" },
        "items": {
            "type": "array",
            "description": "Grammar points to import",
            "items": {
                "type": "object",
                "properties": item_props,
                "required": ["pattern"]
            }
        }
    })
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
            tool("import_grammar", "Import one or more grammar points from books (e.g. Genki, Tobira, DoJG, Quartet, Tae Kim, Bunpro) or other sources. Matches existing JLPT catalog entries or creates custom grammar points, updating status, notes, examples, and source attribution.", false, import_grammar_schema(), &["source", "items"]),
            tool("import_grammar_book_text", "Parse raw textbook, markdown table, bullet list, CSV/TSV, or study notes text and import extracted grammar points into Miiru.", false, json!({
                "source": { "type": "string", "description": "Book or source name (e.g. 'Genki II Ch. 15', 'Shin Kanzen Master N3')" },
                "text": { "type": "string", "description": "Raw text, markdown table, bullet list, or TSV excerpt containing grammar points" },
                "level": { "type": "string", "enum": ["N5", "N4", "N3", "N2", "N1"], "description": "Fallback JLPT level for items without an explicit level" },
                "default_status": { "type": "string", "enum": ["new", "learning", "known"] },
                "merge_strategy": { "type": "string", "enum": ["match_or_create", "match_only", "create_only"] },
                "dry_run": { "type": "boolean", "description": "If true, preview parsed and matched entries without saving" }
            }), &["source", "text"]),
            tool("list_imported_grammar", "List custom grammar points imported via MCP from books and external sources.", true, json!({
                "source": { "type": "string", "description": "Optional source substring filter" },
                "level": { "type": "string", "enum": ["N5", "N4", "N3", "N2", "N1"] }
            }), &[]),
            tool("delete_imported_grammar", "Delete custom imported grammar points by id or source name.", false, json!({
                "id": { "type": "string" },
                "source": { "type": "string" }
            }), &[]),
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
                .chain(saved.trainer.custom_points.iter())
                .filter(|pt| level.is_none_or(|l| pt.level == l))
                .filter(|pt| {
                    query.is_empty()
                        || pt.pattern.to_lowercase().contains(&query)
                        || pt.meaning.to_lowercase().contains(&query)
                        || pt.romaji.to_lowercase().contains(&query)
                        || pt.id.to_lowercase().contains(&query)
                        || pt
                            .source
                            .as_deref()
                            .is_some_and(|s| s.to_lowercase().contains(&query))
                })
                .take(limit)
                .map(|pt| {
                    json!({
                        "id": pt.id,
                        "pattern": pt.pattern,
                        "level": pt.level.as_str(),
                        "meaning": pt.meaning,
                        "source": pt.source,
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
            let saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let pt = grammar::find_point_with_trainer(id, &saved.trainer)
                .ok_or("Grammar point not found.")?;
            let examples =
                grammar::search_watched_subtitles(&state.db, &pt, 5).unwrap_or_default();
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
            let status = match status_str {
                "new" => GrammarStatus::New,
                "learning" => GrammarStatus::Learning,
                "known" => GrammarStatus::Known,
                _ => return Err("Status must be new, learning, or known.".into()),
            };
            let mut saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            if grammar::find_point_with_trainer(id, &saved.trainer).is_none() {
                return Err("Grammar point not found.".into());
            }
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
            let mut saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            if grammar::find_point_with_trainer(id, &saved.trainer).is_none() {
                return Err("Grammar point not found.".into());
            }
            let entry = saved.trainer.points.entry(id.to_owned()).or_default();
            entry.note = note.to_owned();
            state
                .db
                .save_grammar_trainer(saved)
                .map_err(|e| e.to_string())?;
            shinchoku::notify_sync_dirty(state, "study");
            Ok(json!({ "id": id, "note": note }))
        }
        "import_grammar" => {
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Missing source (e.g. book or website name)")?;
            let items = args
                .get("items")
                .and_then(Value::as_array)
                .ok_or("Missing items array")?;
            let default_status = args
                .get("default_status")
                .and_then(Value::as_str)
                .map(GrammarStatus::from_key);
            let merge_strategy = args
                .get("merge_strategy")
                .and_then(Value::as_str)
                .unwrap_or("match_or_create");
            import_grammar_items(
                state,
                settings,
                source,
                items,
                default_status,
                merge_strategy,
                false,
            )
        }
        "import_grammar_book_text" => {
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Missing source (e.g. book or chapter name)")?;
            let text = args
                .get("text")
                .and_then(Value::as_str)
                .ok_or("Missing text")?;
            let fallback_level = args
                .get("level")
                .and_then(Value::as_str)
                .and_then(GrammarLevel::from_key)
                .unwrap_or(GrammarLevel::N3);
            let default_status = args
                .get("default_status")
                .and_then(Value::as_str)
                .map(GrammarStatus::from_key);
            let merge_strategy = args
                .get("merge_strategy")
                .and_then(Value::as_str)
                .unwrap_or("match_or_create");
            let dry_run = args
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let parsed = miiru_shared::grammar::parse_grammar_book_text(text);
            let items: Vec<Value> = parsed
                .into_iter()
                .map(|entry| {
                    json!({
                        "pattern": entry.pattern,
                        "meaning": entry.meaning,
                        "level": entry.level.unwrap_or(fallback_level).as_str(),
                        "notes": entry.notes,
                    })
                })
                .collect();
            import_grammar_items(
                state,
                settings,
                source,
                &items,
                default_status,
                merge_strategy,
                dry_run,
            )
        }
        "list_imported_grammar" => {
            let source_filter = args
                .get("source")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty());
            let level_filter = args
                .get("level")
                .and_then(Value::as_str)
                .and_then(GrammarLevel::from_key);
            let saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let mut sources = std::collections::BTreeSet::new();
            for pt in &saved.trainer.custom_points {
                if let Some(src) = &pt.source {
                    sources.insert(src.clone());
                }
            }
            let points: Vec<Value> = saved
                .trainer
                .custom_points
                .iter()
                .filter(|pt| level_filter.is_none_or(|l| pt.level == l))
                .filter(|pt| {
                    source_filter.as_ref().is_none_or(|f| {
                        pt.source
                            .as_deref()
                            .is_some_and(|s| s.to_lowercase().contains(f))
                    })
                })
                .map(|pt| {
                    json!({
                        "id": pt.id,
                        "pattern": pt.pattern,
                        "meaning": pt.meaning,
                        "level": pt.level.as_str(),
                        "source": pt.source,
                        "status": saved.trainer.point_status(&pt.id).key(),
                        "note": saved.trainer.points.get(&pt.id).map(|p| p.note.as_str()).unwrap_or(""),
                    })
                })
                .collect();
            Ok(json!({
                "total": points.len(),
                "sources": sources,
                "points": points,
            }))
        }
        "delete_imported_grammar" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if id.is_none() && source.is_none() {
                return Err("Provide either id or source to delete imported grammar.".into());
            }
            let mut saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
            let before = saved.trainer.custom_points.len();
            let mut removed_ids = Vec::new();
            saved.trainer.custom_points.retain(|pt| {
                let drop_by_id = id.is_some_and(|target| pt.id == target);
                let drop_by_src = source.is_some_and(|target| {
                    pt.source
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(target))
                });
                if drop_by_id || drop_by_src {
                    removed_ids.push(pt.id.clone());
                    false
                } else {
                    true
                }
            });
            for rid in &removed_ids {
                saved.trainer.points.remove(rid);
            }
            let deleted = before.saturating_sub(saved.trainer.custom_points.len());
            if deleted > 0 {
                grammar::record_today_known_count(&mut saved);
                state
                    .db
                    .save_grammar_trainer(saved)
                    .map_err(|e| e.to_string())?;
                if settings.shinchoku.use_grammar_trainer_stats {
                    shinchoku::invalidate_cache(state, &settings.shinchoku);
                }
                shinchoku::notify_sync_dirty(state, "study");
            }
            Ok(json!({
                "deleted": deleted,
                "removed_ids": removed_ids,
            }))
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

fn parse_register(raw: Option<&str>) -> miiru_shared::grammar::GrammarRegister {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("spoken") => miiru_shared::grammar::GrammarRegister::Spoken,
        Some("written") => miiru_shared::grammar::GrammarRegister::Written,
        Some("formal") => miiru_shared::grammar::GrammarRegister::Formal,
        _ => miiru_shared::grammar::GrammarRegister::Neutral,
    }
}

fn merge_source_note(existing: &str, source_label: &str, incoming_note: &str) -> String {
    let mut parts = Vec::new();
    let existing_trimmed = existing.trim();
    if !existing_trimmed.is_empty() {
        parts.push(existing_trimmed.to_owned());
    }
    let tag = format!("[{source_label}]");
    let incoming_trimmed = incoming_note.trim();
    if !incoming_trimmed.is_empty() {
        let block = if incoming_trimmed.contains(source_label) {
            incoming_trimmed.to_owned()
        } else {
            format!("{tag} {incoming_trimmed}")
        };
        if !existing_trimmed.contains(incoming_trimmed) {
            parts.push(block);
        }
    } else if !existing_trimmed.contains(&tag) {
        parts.push(tag);
    }
    parts.join("\n").chars().take(2000).collect()
}

fn import_grammar_items(
    state: &AppState,
    settings: &miiru_shared::AppSettings,
    source: &str,
    items: &[Value],
    default_status: Option<GrammarStatus>,
    merge_strategy: &str,
    dry_run: bool,
) -> Result<Value, String> {
    if !matches!(
        merge_strategy,
        "match_or_create" | "match_only" | "create_only"
    ) {
        return Err("merge_strategy must be match_or_create, match_only, or create_only.".into());
    }
    if items.is_empty() {
        return Ok(json!({
            "source": source,
            "dry_run": dry_run,
            "created": 0,
            "matched": 0,
            "updated": 0,
            "skipped": 0,
            "points": [],
        }));
    }

    let mut saved = state.db.get_grammar_trainer().map_err(|e| e.to_string())?;
    let mut created = 0_usize;
    let mut matched = 0_usize;
    let mut updated = 0_usize;
    let mut skipped = 0_usize;
    let mut results = Vec::with_capacity(items.len().min(500));

    for item in items.iter().take(500) {
        let Some(pattern) = item
            .get("pattern")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            skipped += 1;
            continue;
        };

        let explicit_id = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let meaning = item
            .get("meaning")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let level = item
            .get("level")
            .and_then(Value::as_str)
            .and_then(GrammarLevel::from_key)
            .unwrap_or(GrammarLevel::N3);
        let chapter = item
            .get("chapter")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let page = item
            .get("page")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let source_label = match (chapter, page) {
            (Some(ch), Some(pg)) => format!("{source} · {ch} (p.{pg})"),
            (Some(ch), None) => format!("{source} · {ch}"),
            (None, Some(pg)) => format!("{source} (p.{pg})"),
            (None, None) => source.to_owned(),
        };
        let notes = item
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let item_status = item
            .get("status")
            .and_then(Value::as_str)
            .map(GrammarStatus::from_key)
            .or(default_status);

        // Try matching existing bundled catalog point unless strategy is create_only.
        let catalog_hit = if merge_strategy != "create_only" {
            explicit_id
                .and_then(grammar::find_point)
                .or_else(|| grammar::match_catalog_point_by_pattern(pattern))
        } else {
            None
        };

        if let Some(pt) = catalog_hit {
            matched += 1;
            let entry = saved.trainer.points.entry(pt.id.clone()).or_default();
            if let Some(st) = item_status {
                entry.status = st;
                entry.synced_from_chapter = None;
            }
            entry.note = merge_source_note(&entry.note, &source_label, notes);
            results.push(json!({
                "action": "matched_catalog",
                "id": pt.id,
                "pattern": pt.pattern,
                "level": pt.level.as_str(),
                "status": entry.status.key(),
                "source": source_label,
            }));
            continue;
        }

        if merge_strategy == "match_only" {
            skipped += 1;
            results.push(json!({
                "action": "skipped_unmatched",
                "pattern": pattern,
                "source": source_label,
            }));
            continue;
        }

        let norm_pat = miiru_shared::grammar::normalize_grammar_pattern(pattern);
        let id = explicit_id
            .map(str::to_owned)
            .unwrap_or_else(|| miiru_shared::grammar::make_custom_grammar_id(source, pattern));
        let reading = item
            .get("reading")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let romaji = item
            .get("romaji")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        let formation = item
            .get("formation")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        let register = parse_register(item.get("register").and_then(Value::as_str));
        let mut tags: Vec<String> = item
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if !tags.iter().any(|t| t.eq_ignore_ascii_case(source)) {
            tags.push(source.to_owned());
        }
        let match_patterns: Vec<String> = item
            .get("match_patterns")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| miiru_shared::grammar::derive_match_patterns(pattern));
        let examples: Vec<miiru_shared::grammar::GrammarExample> = item
            .get("examples")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|ex| {
                        let ja = ex.get("ja").and_then(Value::as_str)?.trim().to_owned();
                        let en = ex.get("en").and_then(Value::as_str)?.trim().to_owned();
                        if ja.is_empty() {
                            return None;
                        }
                        let furigana = ex
                            .get("furigana")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        Some(miiru_shared::grammar::GrammarExample { ja, furigana, en })
                    })
                    .collect()
            })
            .unwrap_or_default();

        // Update existing custom point if same ID or same normalized pattern + source exists.
        if let Some(existing) = saved.trainer.custom_points.iter_mut().find(|p| {
            p.id == id
                || (miiru_shared::grammar::normalize_grammar_pattern(&p.pattern) == norm_pat
                    && p.source
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(&source_label) || s.eq_ignore_ascii_case(source)))
        }) {
            if !meaning.is_empty() {
                existing.meaning = meaning.to_owned();
            }
            if !formation.is_empty() {
                existing.formation = formation;
            }
            if !notes.is_empty() {
                existing.notes = notes.to_owned();
            }
            if !examples.is_empty() {
                existing.examples = examples;
            }
            existing.source = Some(source_label.clone());
            let pid = existing.id.clone();
            let entry = saved.trainer.points.entry(pid.clone()).or_default();
            if let Some(st) = item_status {
                entry.status = st;
            }
            if !notes.is_empty() {
                entry.note = merge_source_note(&entry.note, &source_label, notes);
            }
            updated += 1;
            results.push(json!({
                "action": "updated_custom",
                "id": pid,
                "pattern": existing.pattern,
                "level": existing.level.as_str(),
                "status": entry.status.key(),
                "source": source_label,
            }));
        } else {
            let new_point = miiru_shared::grammar::GrammarPoint {
                id: id.clone(),
                pattern: pattern.to_owned(),
                reading,
                romaji,
                level,
                meaning: if meaning.is_empty() {
                    format!("Imported from {source_label}")
                } else {
                    meaning.to_owned()
                },
                formation,
                examples,
                tags,
                notes: notes.to_owned(),
                register,
                match_patterns,
                related_ids: Vec::new(),
                sakubi_chapter_id: None,
                source: Some(source_label.clone()),
            };
            saved.trainer.custom_points.push(new_point);
            let entry = saved.trainer.points.entry(id.clone()).or_default();
            if let Some(st) = item_status {
                entry.status = st;
            }
            entry.note = merge_source_note(&entry.note, &source_label, notes);
            created += 1;
            results.push(json!({
                "action": "created_custom",
                "id": id,
                "pattern": pattern,
                "level": level.as_str(),
                "status": entry.status.key(),
                "source": source_label,
            }));
        }
    }

    if !dry_run && (created > 0 || matched > 0 || updated > 0) {
        saved.trainer.normalize();
        grammar::record_today_known_count(&mut saved);
        state
            .db
            .save_grammar_trainer(saved)
            .map_err(|e| e.to_string())?;
        if settings.shinchoku.use_grammar_trainer_stats {
            shinchoku::invalidate_cache(state, &settings.shinchoku);
        }
        shinchoku::notify_sync_dirty(state, "study");
    }

    Ok(json!({
        "source": source,
        "dry_run": dry_run,
        "created": created,
        "matched": matched,
        "updated": updated,
        "skipped": skipped,
        "total_processed": created + matched + updated + skipped,
        "points": results,
    }))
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
            data_dir: data_dir.clone(),
            plugin_write: Default::default(),
            mining_job: std::sync::Arc::new(tokio::sync::Mutex::new(())),
            assets_dir: data_dir.clone(),
            releases: Default::default(),
            updater: crate::updater::UpdateManager::new(&data_dir),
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

        // 4. Import grammar from books & custom sources via MCP
        let (st, imported) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "import_grammar",
                    "arguments": {
                        "source": "Genki II",
                        "default_status": "learning",
                        "items": [
                            {
                                "pattern": "〜てみるテスト固有文法",
                                "meaning": "custom book-only grammar pattern",
                                "level": "N4",
                                "chapter": "Ch. 15",
                                "notes": "Expresses trying something out.",
                                "examples": [{ "ja": "食べてみる。", "en": "Try eating it." }]
                            }
                        ]
                    }
                }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(imported["result"]["isError"], false);
        let import_body: Value =
            serde_json::from_str(imported["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(import_body["created"], 1);
        let created_id = import_body["points"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(
            db.get_grammar_trainer().unwrap().trainer.point_status(&created_id),
            GrammarStatus::Learning
        );

        // 5. List imported grammar and parse raw book text with dry_run
        let (st, listed) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": { "name": "list_imported_grammar", "arguments": { "source": "Genki" } }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let listed_body: Value =
            serde_json::from_str(listed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(listed_body["total"], 1);

        let (st, book_dry) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 8,
                "method": "tools/call",
                "params": {
                    "name": "import_grammar_book_text",
                    "arguments": {
                        "source": "Tobira Ch. 1",
                        "text": "- 〜に違いない — must be; no doubt [N3]\n- 〜独自表現テスト: unique book point",
                        "dry_run": true
                    }
                }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(book_dry["result"]["isError"], false);
        let dry_body: Value =
            serde_json::from_str(book_dry["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(dry_body["dry_run"], true);
        assert_eq!(dry_body["total_processed"], 2);

        // 6. Delete imported custom grammar point
        let (st, deleted) = call_mcp(
            http.clone(),
            endpoint.clone(),
            Some(secret),
            json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "tools/call",
                "params": { "name": "delete_imported_grammar", "arguments": { "id": created_id } }
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let del_body: Value =
            serde_json::from_str(deleted["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(del_body["deleted"], 1);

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
