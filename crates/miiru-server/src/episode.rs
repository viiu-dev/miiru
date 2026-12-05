use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use miiru_shared::episode::DownloadRequest;

use crate::{AppState, json_error, stream::offline::Downloads};

pub async fn list(State(state): State<AppState>) -> impl IntoResponse {
    Json(state.streams.downloads.list())
}

pub async fn releases(State(state): State<AppState>) -> Response {
    {
        let releases = state.releases.read();
        if releases.is_empty() {
            return Json(&*releases).into_response();
        }
    }
    let watched = match state.db.latest_watched_episodes() {
        Ok(watched) => watched,
        Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let notices: std::collections::BTreeMap<_, _> = state
        .releases
        .read()
        .iter()
        .filter(|(title, release)| watched.get(*title).is_some_and(|ep| release.episode > *ep))
        .map(|(title, release)| (title.clone(), *release))
        .collect();
    Json(notices).into_response()
}

pub async fn plan(
    State(state): State<AppState>,
    Path((torrent, file)): Path<(usize, usize)>,
    Json(req): Json<DownloadRequest>,
) -> Response {
    let result = state
        .streams
        .get_status(torrent)
        .and_then(|stream| state.streams.downloads.plan(&stream, file, &req));
    match result {
        Ok(mut plan) => {
            match state.streams.embedded_tracks(torrent, file).await {
                Ok(tracks) => plan.subtitles.extend(tracks.into_iter().map(|track| {
                    format!(
                        "Embedded #{} · {} [{}]",
                        track.stream_index,
                        track.title.as_deref().unwrap_or(&track.codec),
                        track.language.as_deref().unwrap_or("und")
                    )
                })),
                Err(_) => plan
                    .subtitles
                    .push("Embedded tracks, if present (included in video)".into()),
            }
            Json(plan).into_response()
        }
        Err(err) => json_error(StatusCode::BAD_REQUEST, err),
    }
}

pub async fn download(
    State(state): State<AppState>,
    Path((torrent, file)): Path<(usize, usize)>,
    Json(req): Json<DownloadRequest>,
) -> Response {
    match Downloads::start(state.streams, torrent, file, req).await {
        Ok(progress) => Json(progress).into_response(),
        Err(err) => json_error(StatusCode::BAD_REQUEST, format!("{err:#}")),
    }
}

pub async fn progress(
    State(state): State<AppState>,
    Path((torrent, file)): Path<(usize, usize)>,
) -> Response {
    match state.streams.torrent_hash(torrent) {
        Ok(hash) => Json(state.streams.downloads.progress(&hash, file)).into_response(),
        Err(err) => json_error(StatusCode::NOT_FOUND, err),
    }
}

pub async fn subtitles(
    State(state): State<AppState>,
    Path((torrent, file)): Path<(usize, usize)>,
) -> Response {
    match state.streams.torrent_hash(torrent) {
        Ok(hash) => Json(state.streams.downloads.subtitles(&hash, file)).into_response(),
        Err(err) => json_error(StatusCode::NOT_FOUND, err),
    }
}

pub async fn chapters(
    State(state): State<AppState>,
    Path((torrent, file)): Path<(usize, usize)>,
) -> Response {
    match state.streams.chapters(torrent, file).await {
        Ok(chapters) => Json(chapters).into_response(),
        Err(err) => json_error(StatusCode::BAD_GATEWAY, format!("{err:#}")),
    }
}
