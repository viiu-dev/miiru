use std::time::Duration;

use anyhow::{Result, bail};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use miiru_shared::{
    AppSettings, WatchTogetherConfig, WatchTogetherRoomSummary, WatchTogetherTestResponse,
    CreateWatchTogetherRoomRequest, JoinWatchTogetherRoomRequest, ShareMinedWordRequest,
    SyncWatchTogetherRoomRequest, clean_anime_title, shinchoku::ShinchokuConfig,
};
use reqwest::{Method, RequestBuilder};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{AppState, json_error, shinchoku::Connection};

fn standalone_url(base: &str, endpoint: &str) -> Result<Url> {
    let base = base.trim();
    let normalized = if base.contains("://") {
        base.to_owned()
    } else {
        format!("http://{base}")
    };
    let mut url =
        Url::parse(&normalized).map_err(|_| anyhow::anyhow!("Enter a valid server URL."))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Enter a server URL without credentials, a query, or a fragment.");
    }
    url.set_path(&format!(
        "{}/api/{endpoint}",
        url.path().trim_end_matches('/')
    ));
    Ok(url)
}

fn room_endpoint(id: &str, action: &str) -> String {
    format!("rooms/{}{action}", urlencoding::encode(id))
}

fn load_settings(state: &AppState) -> Result<AppSettings, Response> {
    state
        .db
        .get_settings(None)
        .map_err(|e| json_error(StatusCode::INTERNAL_SERVER_ERROR, e))
}

async fn request(
    state: &AppState,
    config: &WatchTogetherConfig,
    shinchoku: &ShinchokuConfig,
    method: Method,
    endpoint: &str,
    query: &[(&str, &str)],
) -> Result<RequestBuilder> {
    if !config.is_configured(shinchoku) {
        if config.uses_shinchoku() {
            bail!("Enter the server URL and account in Settings → Shinchoku.");
        }
        bail!("Enter the server URL and API key in Settings → Watch together.");
    }
    if config.uses_shinchoku() {
        let connection = Connection::new(&state.shinchoku_http, shinchoku).await?;
        return Ok(connection.watch_together_request(method, endpoint, query));
    }
    let mut url = standalone_url(&config.url, endpoint)?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query.iter().copied());
    }
    Ok(state
        .http
        .request(method, url)
        .bearer_auth(config.api_key.trim()))
}

async fn forward(
    state: &AppState,
    settings: &AppSettings,
    method: Method,
    endpoint: &str,
    body: Option<impl Serialize>,
    client_id: Option<&str>,
) -> Response {
    let client_query = [("client_id", client_id.unwrap_or_default())];
    let query = if client_id.is_some() {
        &client_query[..]
    } else {
        &[]
    };
    let request = match request(
        state,
        &settings.watch_together,
        &settings.shinchoku,
        method,
        endpoint,
        query,
    )
    .await
    {
        Ok(request) => request,
        Err(error) => return json_error(StatusCode::BAD_REQUEST, error),
    };
    forward_watch_together_json(request, body).await
}

async fn forward_watch_together_json(
    mut request: reqwest::RequestBuilder,
    body: Option<impl Serialize>,
) -> Response {
    request = request.timeout(Duration::from_secs(10));
    if let Some(json_body) = body {
        request = request.json(&json_body);
    }
    let resp = match request.send().await {
        Ok(r) => r,
        Err(e) => {
            return json_error(
                StatusCode::BAD_GATEWAY,
                format!("Could not reach the Watch Together server: {e}"),
            );
        }
    };
    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    if status == StatusCode::UNAUTHORIZED {
        return json_error(
            status,
            "Authentication failed. Check your connection settings.",
        );
    }
    if status == StatusCode::NO_CONTENT {
        return StatusCode::NO_CONTENT.into_response();
    }
    let text = resp.text().await.unwrap_or_default();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
        (status, Json(val)).into_response()
    } else if !status.is_success() {
        json_error(
            status,
            if text.is_empty() {
                "Watch Together request failed".to_string()
            } else {
                text
            },
        )
    } else {
        status.into_response()
    }
}

pub(super) async fn test(
    State(state): State<AppState>,
    Json(cfg): Json<WatchTogetherConfig>,
) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    let request = match request(
        &state,
        &cfg,
        &settings.shinchoku,
        Method::GET,
        "health",
        &[],
    )
    .await
    {
        Ok(request) => request,
        Err(error) => {
            return Json(WatchTogetherTestResponse {
                ok: false,
                message: error.to_string(),
                active_rooms: 0,
            })
            .into_response();
        }
    };
    #[derive(Deserialize)]
    struct UpstreamHealth {
        ok: bool,
        active_rooms: Option<usize>,
    }
    match request.timeout(Duration::from_secs(6)).send().await {
        Ok(r) if r.status().is_success() => match r.json::<UpstreamHealth>().await {
            Ok(h) if h.ok => Json(WatchTogetherTestResponse {
                ok: true,
                message: format!(
                    "Connected to {} ({} active rooms).",
                    if cfg.uses_shinchoku() {
                        "Shinchoku"
                    } else {
                        "the server"
                    },
                    h.active_rooms.unwrap_or(0)
                ),
                active_rooms: h.active_rooms.unwrap_or(0),
            })
            .into_response(),
            Ok(_) | Err(_) => Json(WatchTogetherTestResponse {
                ok: false,
                message: "Unexpected response from the Watch Together server.".to_string(),
                active_rooms: 0,
            })
            .into_response(),
        },
        Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED => Json(WatchTogetherTestResponse {
            ok: false,
            message: if cfg.uses_shinchoku() {
                "Authentication failed. Check your account in Settings → Shinchoku."
            } else {
                "Authentication failed. Check the server API key."
            }
            .to_string(),
            active_rooms: 0,
        })
        .into_response(),
        Ok(r) => Json(WatchTogetherTestResponse {
            ok: false,
            message: format!(
                "The Watch Together server returned HTTP {}.",
                r.status().as_u16()
            ),
            active_rooms: 0,
        })
        .into_response(),
        Err(e) => Json(WatchTogetherTestResponse {
            ok: false,
            message: format!("Could not connect to the Watch Together server: {e}"),
            active_rooms: 0,
        })
        .into_response(),
    }
}

pub(super) async fn list_rooms(State(state): State<AppState>) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    if !settings.watch_together_configured() {
        return Json(Vec::<WatchTogetherRoomSummary>::new()).into_response();
    }
    forward(&state, &settings, Method::GET, "rooms", None::<()>, None).await
}

pub(super) async fn create_room(
    State(state): State<AppState>,
    Json(mut req): Json<CreateWatchTogetherRoomRequest>,
) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    let cfg = &settings.watch_together;
    if req.host_client_id.trim().is_empty() {
        req.host_client_id = cfg.client_id.clone();
    }
    if req.host_name.trim().is_empty() {
        req.host_name = cfg.display_name.clone();
    }
    if req.anime_title.is_none() {
        let cleaned = clean_anime_title(&req.torrent_title);
        if !cleaned.is_empty() {
            req.anime_title = Some(cleaned);
        }
    }
    forward(&state, &settings, Method::POST, "rooms", Some(req), None).await
}

pub(super) async fn join_room(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Json(mut req): Json<JoinWatchTogetherRoomRequest>,
) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    let cfg = &settings.watch_together;
    if req.client_id.trim().is_empty() {
        req.client_id = cfg.client_id.clone();
    }
    if req.display_name.trim().is_empty() {
        req.display_name = cfg.display_name.clone();
    }
    forward(
        &state,
        &settings,
        Method::POST,
        &room_endpoint(&room_id, "/join"),
        Some(req),
        None,
    )
    .await
}

pub(super) async fn sync_room(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Json(mut req): Json<SyncWatchTogetherRoomRequest>,
) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    let cfg = &settings.watch_together;
    if req.client_id.trim().is_empty() {
        req.client_id = cfg.client_id.clone();
    }
    if req.display_name.trim().is_empty() {
        req.display_name = cfg.display_name.clone();
    }
    forward(
        &state,
        &settings,
        Method::POST,
        &room_endpoint(&room_id, "/sync"),
        Some(req),
        None,
    )
    .await
}

pub(super) async fn share_mined(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Json(mut req): Json<ShareMinedWordRequest>,
) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    let cfg = &settings.watch_together;
    if req.client_id.trim().is_empty() {
        req.client_id = cfg.client_id.clone();
    }
    if req.miner_name.trim().is_empty() {
        req.miner_name = cfg.display_name.clone();
    }
    forward(
        &state,
        &settings,
        Method::POST,
        &room_endpoint(&room_id, "/mined"),
        Some(req),
        None,
    )
    .await
}

#[derive(Deserialize)]
pub(super) struct LeaveRoomQuery {
    client_id: Option<String>,
}

pub(super) async fn leave_room(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Query(query): Query<LeaveRoomQuery>,
) -> Response {
    let settings = match load_settings(&state) {
        Ok(settings) => settings,
        Err(response) => return response,
    };
    let cfg = &settings.watch_together;
    let cid = query
        .client_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| cfg.client_id.clone());
    forward(
        &state,
        &settings,
        Method::DELETE,
        &room_endpoint(&room_id, ""),
        None::<()>,
        Some(&cid),
    )
    .await
}
