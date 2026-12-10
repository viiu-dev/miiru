mod watch_together;
mod conjugation;
mod db;
mod episode;
mod grammar;
mod jimaku;
mod mcp;
mod mining;
mod paths;
mod pitch;
mod plugins;
mod releases;
mod shinchoku;
mod shinchoku_episode;
mod stats_cache;
mod stream;
mod trackers;
mod updater;

use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Json, Response},
    routing::{delete, get, post},
    Router,
};
use db::Database;
use futures::{future::join_all, StreamExt};
use jimaku::JimakuClient;
use miiru_shared::{
    clean_anime_title, extract_anime_title_candidates, normalize_anime_group_key,
    mining::{MiningCaptureRequest, MiningCatalogRequest, MiningStealRequest},
    AppSettings, CreateBookmarkRequest, FlareSolverrConfig, PlaybackHeartbeatRequest, StartStreamRequest,
    UpsertFavouriteRequest,
};
use serde::{Deserialize, Serialize};
use stream::StreamManager;
use tokio::io::AsyncWriteExt;
use tower_http::{cors::CorsLayer, services::{ServeDir, ServeFile}, trace::TraceLayer};
use trackers::flaresolverr::{FlareSolverrClient, FlareSolverrProcessManager};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Clone)]
struct AppState {
    db: Arc<Database>,
    http: reqwest::Client,
    shinchoku_http: reqwest::Client,
    stats_cache: stats_cache::StatsCache,
    shinchoku_wake: Arc<tokio::sync::Notify>,
    flaresolverr: FlareSolverrClient,
    flaresolverr_mgr: FlareSolverrProcessManager,
    jimaku: JimakuClient,
    streams: Arc<StreamManager>,
    data_dir: PathBuf,
    plugin_write: Arc<tokio::sync::Mutex<()>>,
    mining_job: Arc<tokio::sync::Mutex<()>>,
    assets_dir: PathBuf,
    releases: Arc<
        parking_lot::RwLock<
            std::collections::BTreeMap<String, miiru_shared::episode::EpisodeRelease>,
        >,
    >,
    updater: updater::UpdateManager,
    player_remote_tx: tokio::sync::broadcast::Sender<miiru_shared::PlayerRemoteCommand>,
}

#[derive(Serialize)]
struct ApiError {
    error: String,
}

fn json_error(status: StatusCode, err: impl std::fmt::Display) -> Response {
    (
        status,
        Json(ApiError {
            error: err.to_string(),
        }),
    )
        .into_response()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "miiru_server=info,librqbit=warn,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let port: u16 = std::env::var("MIIRU_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3000);
    let db_path = paths::resolve_db_path();
    let assets_dir = paths::resolve_assets_dir();
    let data_dir = paths::resolve_data_dir(&db_path);
    std::fs::create_dir_all(&data_dir)?;
    tracing::info!(
        "Miiru paths: db={}, data={}, assets={}",
        db_path.display(),
        data_dir.display(),
        assets_dir.display()
    );

    let db = Arc::new(Database::open(&db_path)?);
    let initial_settings = db.get_settings(None)?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    let streams = Arc::new(
        StreamManager::new(
            initial_settings.general.stream_cache_mb,
            data_dir.join("downloads"),
        )
        .await?,
    );
    streams.set_server_port(port);

    let flaresolverr_mgr = FlareSolverrProcessManager::new(data_dir.clone());
    let flaresolverr_shutdown = flaresolverr_mgr.clone();
    // Reap chrome/chromedriver processes leaked by earlier runs before anything new starts.
    if flaresolverr_mgr.binary_path().exists() {
        flaresolverr_mgr.terminate_all().await;
    }

    if initial_settings.flaresolverr.enabled
        && initial_settings.flaresolverr.auto_start
        && flaresolverr_mgr.binary_path().exists()
    {
        let mgr_bg = flaresolverr_mgr.clone();
        let cfg_bg = initial_settings.flaresolverr.clone();
        tokio::spawn(async move {
            if let Err(e) = mgr_bg.start(&cfg_bg).await {
                tracing::warn!("Failed auto-starting FlareSolverr: {e:#}");
            }
        });
    }

    let stats_cache = stats_cache::StatsCache::new(db.clone());
    let shinchoku_wake = Arc::new(tokio::sync::Notify::new());
    let updater = updater::UpdateManager::new(&data_dir);
    let state = AppState {
        db,
        http: http.clone(),
        shinchoku_http: shinchoku::client()?,
        stats_cache,
        shinchoku_wake,
        flaresolverr: FlareSolverrClient::with_data_dir(http.clone(), data_dir.clone()),
        flaresolverr_mgr,
        jimaku: JimakuClient::new(http),
        streams,
        data_dir,
        plugin_write: Default::default(),
        mining_job: Arc::new(tokio::sync::Mutex::new(())),
        assets_dir: assets_dir.clone(),
        releases: Default::default(),
        updater,
        player_remote_tx: tokio::sync::broadcast::channel(32).0,
    };

    tokio::spawn(releases::monitor(state.clone()));
    tokio::spawn(updater::monitor(state.clone()));
    tokio::spawn(shinchoku::deliver(
        state.db.clone(),
        state.shinchoku_http.clone(),
        state.stats_cache.clone(),
        state.shinchoku_wake.clone(),
    ));

    let pkg_dir = assets_dir.join("pkg");

    let app = Router::new()
        .route("/", get(serve_index))
        .route("/api/health", get(health_check))
        .route("/favicon.svg", get(serve_favicon))
        .route("/favicon.ico", get(serve_favicon))
        .route("/style.css", get(serve_css))
        .route("/assets/aikyatchi.css", get(serve_aikyatchi_css))
        .route("/assets/aikyatchi.js", get(serve_aikyatchi_js))
        .nest_service("/assets/fonts", ServeDir::new(assets_dir.join("fonts")))
        .nest_service("/pkg", ServeDir::new(pkg_dir))
        .route_service("/assets/airplane/bridge.js", ServeFile::new(assets_dir.join("airplane/bridge.js")))
        // Tracker search & FlareSolverr
        .route("/api/search", get(search_torrents))
        .route("/api/flaresolverr/test", post(test_flaresolverr))
        .route("/api/flaresolverr/manage/status", get(manage_flaresolverr_status))
        .route("/api/flaresolverr/manage/install", post(manage_flaresolverr_install))
        .route("/api/flaresolverr/manage/start", post(manage_flaresolverr_start))
        .route("/api/flaresolverr/manage/stop", post(manage_flaresolverr_stop))
        // Torrent, YouTube & local video streaming
        .route("/api/stream/start", post(start_stream))
        .route(
            "/api/stream/local-upload",
            post(upload_local_stream).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/stream/{torrent_id}/status", get(stream_status))
        .route("/api/stream/{torrent_id}/reconnect", post(reconnect_stream))
        .route("/api/stream/{torrent_id}", delete(stop_stream))
        .route("/api/stream/{torrent_id}/{file_id}", get(stream_video))
        .route(
            "/api/stream/{torrent_id}/{file_id}/thumbnail",
            get(stream_thumbnail),
        )
        .route(
            "/api/stream/{torrent_id}/{file_id}/embedded-subs",
            get(stream_embedded_subs),
        )
        // Server-side playback tracking
        .route(
            "/api/playback/heartbeat",
            post(post_playback_heartbeat),
        )
        .route("/api/playback/sessions", get(list_watch_sessions))
        .route("/api/playback/episode", get(get_watch_episode))
        .route(
            "/api/playback/sessions/{session_id}",
            delete(delete_watch_session),
        )
        // Favourites & Save for Later
        .route("/api/favourites", get(list_favourites).post(post_favourite))
        .route("/api/favourites/{id}", delete(delete_favourite))
        // Subtitle providers (Jimaku.cc)
        .route("/api/subtitles/jimaku/test", post(test_jimaku))
        .route("/api/subtitles/jimaku/search", get(search_jimaku))
        .route(
            "/api/subtitles/jimaku/entries/{entry_id}/files",
            get(list_jimaku_files),
        )
        .route(
            "/api/subtitles/jimaku/archive-files",
            get(list_jimaku_archive_files),
        )
        .route("/api/subtitles/jimaku/download", get(download_jimaku))
        .fallback(get(serve_index))
        .layer(CorsLayer::permissive())
        // Local settings and Anki operations are used by the same-origin UI.
        .merge(
            Router::new()
                .route("/api/downloads", get(episode::list))
                .route("/api/releases", get(episode::releases))
                .route(
                    "/api/stream/{torrent}/{file}/download/plan",
                    post(episode::plan),
                )
                .route(
                    "/api/stream/{torrent}/{file}/download",
                    get(episode::progress).post(episode::download),
                )
                .route(
                    "/api/stream/{torrent}/{file}/offline-subs",
                    get(episode::subtitles),
                )
                .route(
                    "/api/stream/{torrent}/{file}/chapters",
                    get(episode::chapters),
                )
                .route("/api/settings", get(get_settings).put(put_settings))
                .route("/api/updates/status", get(updater::get_status))
                .route("/api/updates/check", post(updater::check_updates))
                .route("/api/updates/install", post(updater::install_update))
                .route("/api/updates/dismiss", post(updater::dismiss_update))
                .route("/api/study/kana", get(get_kana_trainer).put(put_kana_trainer))
                .route("/api/study/kana/reset", post(reset_kana_stats))
                .route("/api/study/grammar/catalog", get(grammar::get_catalog))
                .route(
                    "/api/study/grammar",
                    get(grammar::get_grammar_trainer).put(grammar::put_grammar_trainer),
                )
                .route("/api/study/grammar/progress", get(grammar::get_grammar_progress))
                .route(
                    "/api/study/grammar/learning-matchers",
                    get(grammar::get_learning_matchers),
                )
                .route(
                    "/api/study/grammar/seen-ids",
                    get(grammar::get_seen_grammar_ids),
                )
                .route(
                    "/api/study/grammar/seen-counts",
                    get(grammar::get_seen_grammar_counts),
                )
                .route(
                    "/api/study/grammar/audio",
                    get(grammar::get_grammar_audio_clip),
                )
                .route(
                    "/api/study/grammar/reset",
                    post(grammar::reset_grammar_trainer),
                )
                .route(
                    "/api/study/grammar/examples/{id}",
                    get(grammar::get_grammar_examples),
                )
                .route(
                    "/api/study/conjugation",
                    get(conjugation::get_conjugation_trainer)
                        .put(conjugation::put_conjugation_trainer),
                )
                .route(
                    "/api/study/conjugation/reset",
                    post(conjugation::reset_conjugation_stats),
                )
                .route(
                    "/api/study/conjugation/pool",
                    get(conjugation::get_conjugation_pool),
                )
                .route(
                    "/api/study/conjugation/sync-anki",
                    post(conjugation::sync_anki_conjugation_words),
                )
                .route("/api/episodes/readiness", get(get_episode_readiness))
                .route("/api/pitch/lookup", post(lookup_pitch_accents))
                .route("/mcp", post(mcp::handle_mcp_http))
                .route("/api/mcp/token/generate", post(mcp::generate_token))
                .route("/api/mcp/token/revoke", post(mcp::revoke_token))
                .route("/api/player/remote", get(mcp::player_remote_sse))
                .route("/api/shinchoku/test", post(shinchoku::test_connection))
                .route("/api/shinchoku/playback", post(shinchoku::queue_playback))
                .route(
                    "/api/shinchoku/playback/batch",
                    post(shinchoku::queue_playback_batch),
                )
                .route(
                    "/api/shinchoku/episode",
                    post(shinchoku_episode::queue_episode),
                )
                .route("/api/vocabulary-coverage", get(shinchoku_episode::coverage))
                .route("/api/shinchoku/statistics", get(shinchoku::statistics))
                .route("/api/shinchoku/forecasts", get(shinchoku::forecasts))
                .route("/api/shinchoku/entries", post(shinchoku::create_manual_entry))
                .route("/api/shinchoku/reports/{report}", get(shinchoku::report))
                .route("/api/shinchoku/mined", get(shinchoku::mined_terms))
                .route(
                    "/api/shinchoku/mined/{action}",
                    post(shinchoku::sync_mining),
                )
                .route("/api/shinchoku/sync/status", get(shinchoku::get_sync_status))
                .route("/api/shinchoku/sync", post(shinchoku::trigger_sync_now))
                .route("/api/mining/catalog", post(mining_catalog))
                .route("/api/mining/latest", get(mining_latest_note))
                .route("/api/mining/capture", post(mining_capture))
                .route(
                    "/api/mining/steal",
                    post(mining_steal).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
                )
                .route("/api/mining/words", get(get_mined_words))
                .route("/api/mining/words/{id}", delete(delete_mined_word))
                .route("/api/mining/known-words", get(get_known_anki_words))
                .route("/api/bookmarks", get(get_bookmarks).post(post_bookmark))
                .route("/api/bookmarks/{id}", delete(delete_bookmark))
                .route("/api/watch-together/test", post(watch_together::test))
                .route(
                    "/api/watch-together/rooms",
                    get(watch_together::list_rooms).post(watch_together::create_room),
                )
                .route("/api/watch-together/rooms/{room_id}/join", post(watch_together::join_room))
                .route("/api/watch-together/rooms/{room_id}/sync", post(watch_together::sync_room))
                .route(
                    "/api/watch-together/rooms/{room_id}/mined",
                    post(watch_together::share_mined).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
                )
                .route("/api/watch-together/rooms/{room_id}", delete(watch_together::leave_room))
                .route_layer(middleware::from_fn(local_origin)),
        )
        .merge(plugins::routes())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    tracing::info!("Miiru server listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    // Closing Miiru must not leave FlareSolverr's chrome processes behind.
    flaresolverr_shutdown.terminate_all().await;
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).ok();
        let mut hup = signal(SignalKind::hangup()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async { match term.as_mut() { Some(s) => { s.recv().await; } None => std::future::pending::<()>().await } } => {}
            _ = async { match hup.as_mut() { Some(s) => { s.recv().await; } None => std::future::pending::<()>().await } } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn health_check() -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "app": "miiru",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn serve_index(State(state): State<AppState>) -> Response {
    let path = state.assets_dir.join("index.html");
    match tokio::fs::read_to_string(&path).await {
        Ok(html) => Html(html).into_response(),
        Err(e) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("missing index.html at {}: {e}", path.display()),
        ),
    }
}

async fn serve_favicon(State(state): State<AppState>) -> Response {
    let path = state.assets_dir.join("favicon.svg");
    match tokio::fs::read_to_string(&path).await {
        Ok(svg) => (
            [
                (header::CONTENT_TYPE, "image/svg+xml; charset=utf-8"),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            svg,
        )
            .into_response(),
        Err(e) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("missing favicon.svg at {}: {e}", path.display()),
        ),
    }
}

async fn serve_css(State(state): State<AppState>) -> Response {
    let path = state.assets_dir.join("style.css");
    match tokio::fs::read_to_string(&path).await {
        Ok(css) => ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], css).into_response(),
        Err(e) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("missing style.css at {}: {e}", path.display()),
        ),
    }
}

async fn serve_aikyatchi_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        aikyatchi::STYLESHEET,
    )
}

async fn serve_aikyatchi_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        aikyatchi::BROWSER_MODULE,
    )
}

async fn get_settings(State(state): State<AppState>) -> Response {
    match state.db.get_settings(None) {
        Ok(settings) => Json(settings).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn put_settings(
    State(state): State<AppState>,
    Json(miiru_shared::SettingsBackup {
        settings: payload,
        kana_trainer,
        grammar_trainer,
        conjugation_trainer,
    }): Json<miiru_shared::SettingsBackup>,
) -> Response {
    if let Err(error) = shinchoku::validate_settings(&payload.shinchoku) {
        return json_error(StatusCode::BAD_REQUEST, error);
    }
    if let Some(conj) = conjugation_trainer {
        if let Err(e) = state.db.restore_conjugation_trainer(conj) {
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
        }
    }
    let old_settings = state.db.get_settings(None).ok();
    state
        .streams
        .update_cache_mb(payload.general.stream_cache_mb);
    match state
        .db
        .save_settings(None, payload, kana_trainer, grammar_trainer)
    {
        Ok(saved) => {
            if old_settings
                .as_ref()
                .is_none_or(|old| old.shinchoku != saved.shinchoku)
            {
                state
                    .stats_cache
                    .clear_namespace(stats_cache::NS_SHINCHOKU);
                let was_grammar = old_settings
                    .as_ref()
                    .is_some_and(|old| old.shinchoku.use_grammar_trainer_stats);
                let is_grammar = saved.shinchoku.use_grammar_trainer_stats;
                if saved.shinchoku.is_configured() && (is_grammar || was_grammar != is_grammar) {
                    let pct = if is_grammar {
                        grammar::progress_summary(&state.db)
                            .map(|s| s.known_percentage)
                            .unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    shinchoku::enqueue_grammar_progress(&state, &saved.shinchoku, pct, is_grammar, 0);
                }
            }
            if old_settings.as_ref().is_none_or(|old| {
                old.mining != saved.mining
                    || old.general.ankiconnect_url != saved.general.ankiconnect_url
            }) {
                state
                    .stats_cache
                    .clear_namespace(stats_cache::NS_ANKI_KNOWN_WORDS);
                state.stats_cache.mark_stale(stats_cache::NS_SHINCHOKU, None);
            }
            Json(saved).into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn lookup_pitch_accents(
    State(state): State<AppState>,
    Json(req): Json<miiru_shared::pitch::PitchLookupRequest>,
) -> Response {
    let enabled = state
        .db
        .get_settings(None)
        .map(|s| s.subtitles.show_pitch_accent)
        .unwrap_or(false);
    if !enabled {
        return Json(std::collections::BTreeMap::<String, miiru_shared::pitch::PitchEntry>::new())
            .into_response();
    }
    let words = req.words;
    match tokio::task::spawn_blocking(move || pitch::lookup_words(&words, true)).await {
        Ok(map) => Json(map).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e}")),
    }
}

async fn get_episode_readiness(State(state): State<AppState>) -> Response {
    let anki_url = state
        .db
        .get_settings(None)
        .map(|s| s.general.ankiconnect_url)
        .unwrap_or_default();
    let known_words: Vec<String> = state
        .db
        .get_stats_cache(stats_cache::NS_ANKI_KNOWN_WORDS, "", &anki_url)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<miiru_shared::mining::AnkiWord>>(&raw.payload).ok())
        .map(|words| words.into_iter().map(|w| w.word).collect())
        .unwrap_or_default();
    let db = state.db.clone();
    match tokio::task::spawn_blocking(move || grammar::episode_readiness(&db, &known_words)).await {
        Ok(Ok(items)) => Json(items).into_response(),
        Ok(Err(e)) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e}")),
    }
}

async fn get_kana_trainer(State(state): State<AppState>) -> Response {
    match state.db.get_kana_trainer() {
        Ok(saved) => Json(saved).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

async fn put_kana_trainer(
    State(state): State<AppState>,
    Json(saved): Json<miiru_shared::kana::SavedTrainer>,
) -> Response {
    match state.db.save_kana_trainer(saved) {
        Ok(Some(revision)) => {
            shinchoku::notify_sync_dirty(&state, "study");
            Json(revision).into_response()
        }
        Ok(None) => json_error(StatusCode::CONFLICT, "Kana data changed. Reopen Study to load the saved version."),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

async fn reset_kana_stats(State(state): State<AppState>) -> Response {
    let mut saved = match state.db.get_kana_trainer() {
        Ok(s) => s,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    saved.trainer.stats.clear();
    match state.db.save_kana_trainer(saved) {
        Ok(Some(revision)) => {
            shinchoku::notify_sync_dirty(&state, "study");
            Json(revision).into_response()
        }
        Ok(None) => json_error(
            StatusCode::CONFLICT,
            "Kana data changed. Reopen Study and try again.",
        ),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

#[derive(Deserialize)]
struct SearchParams {
    q: String,
    tracker: Option<String>,
}

async fn search_torrents(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let resp = trackers::search_across_trackers(
        &state.http,
        &state.flaresolverr,
        &settings,
        &params.q,
        params.tracker.as_deref(),
    )
    .await;
    Json(resp).into_response()
}

async fn test_flaresolverr(
    State(state): State<AppState>,
    Json(cfg): Json<FlareSolverrConfig>,
) -> Response {
    let res = state.flaresolverr.test_connection(&cfg).await;
    Json(res).into_response()
}

async fn manage_flaresolverr_status(State(state): State<AppState>) -> Response {
    let cfg = state
        .db
        .get_settings(None)
        .map(|s| s.flaresolverr)
        .unwrap_or_default();
    let res = state.flaresolverr_mgr.status(&cfg).await;
    Json(res).into_response()
}

async fn manage_flaresolverr_install(State(state): State<AppState>) -> Response {
    let cfg = state
        .db
        .get_settings(None)
        .map(|s| s.flaresolverr)
        .unwrap_or_default();
    match state.flaresolverr_mgr.install_and_start(&cfg).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn manage_flaresolverr_start(State(state): State<AppState>) -> Response {
    let cfg = state
        .db
        .get_settings(None)
        .map(|s| s.flaresolverr)
        .unwrap_or_default();
    match state.flaresolverr_mgr.start(&cfg).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn manage_flaresolverr_stop(State(state): State<AppState>) -> Response {
    let cfg = state
        .db
        .get_settings(None)
        .map(|s| s.flaresolverr)
        .unwrap_or_default();
    match state.flaresolverr_mgr.stop(&cfg).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn start_stream(
    State(state): State<AppState>,
    Json(req): Json<StartStreamRequest>,
) -> Response {
    if req.preferred_file_id.is_some()
        && let Some(hash) = trackers::magnet::extract_info_hash(&req.magnet_or_url)
    {
        if let Some(info) = state.streams.downloads.stream(&hash, req.preferred_file_id) {
            return Json(info).into_response();
        }
    }

    let raw = req.magnet_or_url.trim();
    if let Some(hash) = raw.strip_prefix("local-hash:") {
        let dir = state.data_dir.join("local-files");
        let prefix = format!("{hash}--");
        let found = std::fs::read_dir(&dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&prefix)
            })
            .map(|e| e.path());
        if let Some(path) = found {
            return match state.streams.register_local_file(
                path,
                Some(hash.to_string()),
                req.title.clone(),
                "Local File",
            ) {
                Ok(info) => Json(info).into_response(),
                Err(e) => json_error(StatusCode::NOT_FOUND, format!("{e:#}")),
            };
        }
    }

    if let Some(video_id) = stream::youtube::extract_youtube_video_id(raw) {
        match stream::youtube::resolve_youtube_stream(&state.http, &state.data_dir, raw).await {
            Ok(resolved) => {
                let title = req
                    .title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| resolved.title.clone());
                let file_name = format!("{}.{}", resolved.video_id, resolved.file_ext);
                let canonical_url = format!("https://www.youtube.com/watch?v={video_id}");
                let info = state.streams.register_remote_stream(
                    format!("yt-{video_id}"),
                    canonical_url,
                    title,
                    file_name,
                    resolved,
                    "YouTube",
                );
                return Json(info).into_response();
            }
            Err(e) => return json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
        }
    }

    if let Some(local_path) = stream::parse_local_file_path(raw) {
        return match state
            .streams
            .register_local_file(local_path, None, req.title.clone(), "Local File")
        {
            Ok(info) => Json(info).into_response(),
            Err(e) => json_error(StatusCode::BAD_REQUEST, format!("{e:#}")),
        };
    }

    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let playable_url =
        match trackers::resolve_playable_url(&state.http, &state.flaresolverr, &settings, &req)
            .await
        {
            Ok(u) => u,
            Err(e) => return json_error(StatusCode::BAD_REQUEST, format!("{e:#}")),
        };

    match state
        .streams
        .start_stream(&playable_url, req.preferred_file_id)
        .await
    {
        Ok(mut info) => {
            if let Some(title) = req.title.filter(|t| !t.trim().is_empty()) {
                if info.name == info.info_hash {
                    info.name = title;
                }
            }
            Json(info).into_response()
        }
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct LocalUploadQuery {
    name: Option<String>,
}

async fn upload_local_stream(
    State(state): State<AppState>,
    Query(query): Query<LocalUploadQuery>,
    body: Body,
) -> Response {
    let raw_name = query
        .name
        .as_deref()
        .unwrap_or("local-video.mp4")
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("local-video.mp4")
        .trim();
    let sanitized: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_control() || matches!(c, '/' | '\\' | ':' | '\0') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean_name = if sanitized.is_empty() {
        "local-video.mp4".to_string()
    } else {
        sanitized
    };

    let now_nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let hash = format!("local-{now_nanos:016x}");
    let dir = state.data_dir.join("local-files");
    if let Err(e) = tokio::fs::create_dir_all(&dir).await {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    let dest_path = dir.join(format!("{hash}--{clean_name}"));
    let mut file = match tokio::fs::File::create(&dest_path).await {
        Ok(f) => f,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let mut data_stream = body.into_data_stream();
    while let Some(chunk) = data_stream.next().await {
        match chunk {
            Ok(bytes) => {
                if let Err(e) = file.write_all(&bytes).await {
                    let _ = tokio::fs::remove_file(&dest_path).await;
                    return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
                }
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&dest_path).await;
                return json_error(StatusCode::BAD_REQUEST, e);
            }
        }
    }
    if let Err(e) = file.flush().await {
        let _ = tokio::fs::remove_file(&dest_path).await;
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    drop(file);

    match state.streams.register_local_file(
        dest_path,
        Some(hash),
        Some(clean_name),
        "Local File",
    ) {
        Ok(info) => Json(info).into_response(),
        Err(e) => json_error(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn stream_status(
    State(state): State<AppState>,
    Path(torrent_id): Path<usize>,
) -> Response {
    match state.streams.get_status(torrent_id) {
        Ok(info) => Json(info).into_response(),
        Err(e) => json_error(StatusCode::NOT_FOUND, format!("{e:#}")),
    }
}

async fn reconnect_stream(
    State(state): State<AppState>,
    Path(torrent_id): Path<usize>,
) -> Response {
    match state.streams.reconnect_stream(torrent_id).await {
        Ok(info) => Json(info).into_response(),
        Err(e) => json_error(StatusCode::NOT_FOUND, format!("{e:#}")),
    }
}

async fn stop_stream(
    State(state): State<AppState>,
    Path(torrent_id): Path<usize>,
) -> Response {
    match state.streams.stop_stream(torrent_id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn stream_video(
    State(state): State<AppState>,
    Path((torrent_id, file_id)): Path<(usize, usize)>,
    headers: HeaderMap,
) -> Response {
    match state
        .streams
        .serve_http_range(torrent_id, file_id, &headers, &state.http, &state.data_dir)
        .await
    {
        Ok(resp) => resp,
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct ThumbnailQuery {
    t: f64,
}

async fn stream_thumbnail(
    State(state): State<AppState>,
    Path((torrent_id, file_id)): Path<(usize, usize)>,
    Query(query): Query<ThumbnailQuery>,
) -> Response {
    if !query.t.is_finite() || query.t < 0.0 {
        return json_error(StatusCode::BAD_REQUEST, "Invalid thumbnail timestamp");
    }
    match state
        .streams
        .preview_thumbnail(torrent_id, file_id, query.t)
        .await
    {
        Ok(jpeg) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("image/jpeg"),
            );
            headers.insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("public, max-age=3600, immutable"),
            );
            (StatusCode::OK, headers, Body::from(jpeg)).into_response()
        }
        Err(e) => {
            tracing::debug!(torrent_id, file_id, t = query.t, error = %e, "Preview thumbnail unavailable");
            json_error(StatusCode::SERVICE_UNAVAILABLE, format!("{e:#}"))
        }
    }
}

#[derive(Deserialize)]
struct EmbeddedSubQuery {
    stream_index: Option<usize>,
}

async fn stream_embedded_subs(
    State(state): State<AppState>,
    Path((torrent_id, file_id)): Path<(usize, usize)>,
    Query(query): Query<EmbeddedSubQuery>,
) -> Response {
    let strip_ass = state
        .db
        .get_settings(None)
        .map(|s| s.subtitles.strip_ass_tags)
        .unwrap_or(true);
    match state
        .streams
        .extract_embedded_subtitles(
            torrent_id,
            file_id,
            query.stream_index,
            strip_ass,
            &state.http,
            &state.data_dir,
        )
        .await
    {
        Ok(res) => Json(res).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn post_playback_heartbeat(
    State(state): State<AppState>,
    Json(PlaybackHeartbeatRequest { heartbeat: hb, subtitle_sync }): Json<PlaybackHeartbeatRequest>,
) -> Response {
    match state.db.save_playback_heartbeat(&hb, subtitle_sync.as_ref()) {
        Ok(Some(rec)) => {
            state
                .stats_cache
                .mark_stale_if_fresh(stats_cache::NS_SHINCHOKU, None);
            shinchoku::notify_sync_dirty(&state, "library");
            Json(rec).into_response()
        }
        Ok(None) => json_error(StatusCode::CONFLICT, "Subtitle sync required"),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn resolve_anime_cover(
    http: &reqwest::Client,
    db: &Database,
    raw_title: &str,
) -> (String, Option<String>) {
    let key = normalize_anime_group_key(raw_title);
    let fallback_title = clean_anime_title(raw_title);

    if let Ok(Some((cached_title, cached_cover))) = db.get_cached_anime_metadata(&key) {
        if cached_cover.is_some() {
            return (cached_title, cached_cover);
        }
    }

    #[derive(Deserialize)]
    struct AniListEnvelope {
        data: Option<AniListData>,
    }
    #[derive(Deserialize)]
    struct AniListData {
        #[serde(rename = "Media")]
        media: Option<AniListMedia>,
    }
    #[derive(Deserialize)]
    struct AniListMedia {
        title: Option<AniListTitle>,
        #[serde(rename = "coverImage")]
        cover_image: Option<AniListCover>,
    }
    #[derive(Deserialize)]
    struct AniListTitle {
        english: Option<String>,
        romaji: Option<String>,
    }
    #[derive(Deserialize)]
    struct AniListCover {
        large: Option<String>,
        #[serde(rename = "extraLarge")]
        extra_large: Option<String>,
    }

    let endpoint = std::env::var("MIIRU_ANILIST_URL")
        .unwrap_or_else(|_| "https://graphql.anilist.co".to_string());
    let query = "query ($s: String) { Media(search: $s, type: ANIME) { title { english romaji } coverImage { large extraLarge } } }";

    let mut search_candidates = extract_anime_title_candidates(raw_title);
    if search_candidates.is_empty() && !fallback_title.is_empty() {
        search_candidates.push(fallback_title.clone());
    }

    for candidate in search_candidates.into_iter().take(4) {
        let resp = http
            .post(&endpoint)
            .timeout(std::time::Duration::from_secs(3))
            .json(&serde_json::json!({
                "query": query,
                "variables": { "s": candidate },
            }))
            .send()
            .await;

        if let Ok(r) = resp {
            if r.status().is_success() {
                if let Ok(parsed) = r.json::<AniListEnvelope>().await {
                    if let Some(media) = parsed.data.and_then(|d| d.media) {
                        let title = media
                            .title
                            .and_then(|t| t.english.or(t.romaji))
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| fallback_title.clone());
                        let cover = media
                            .cover_image
                            .and_then(|c| c.large.or(c.extra_large));
                        let _ = db.save_cached_anime_metadata(&key, &title, cover.as_deref());
                        return (title, cover);
                    }
                }
            }
        }
    }

    (fallback_title, None)
}

async fn list_watch_sessions(State(state): State<AppState>) -> Response {
    let mut list = match state.db.list_watch_sessions(None) {
        Ok(list) => list,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let futs: Vec<_> = list
        .iter()
        .enumerate()
        .filter(|(_, s)| s.cover_url.is_none())
        .map(|(idx, s)| {
            let http = state.http.clone();
            let db = state.db.clone();
            let raw = s.torrent_title.clone();
            async move { (idx, resolve_anime_cover(&http, &db, &raw).await) }
        })
        .collect();

    for (idx, (title, cover)) in join_all(futs).await {
        if let Some(rec) = list.get_mut(idx) {
            rec.anime_title = Some(title);
            rec.cover_url = cover;
        }
    }

    Json(list).into_response()
}

async fn list_favourites(State(state): State<AppState>) -> Response {
    let mut list = match state.db.list_favourites(None) {
        Ok(list) => list,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let futs: Vec<_> = list
        .iter()
        .enumerate()
        .filter(|(_, f)| f.cover_url.is_none())
        .map(|(idx, f)| {
            let http = state.http.clone();
            let db = state.db.clone();
            let raw = f.torrent_title.clone();
            async move { (idx, resolve_anime_cover(&http, &db, &raw).await) }
        })
        .collect();

    for (idx, (title, cover)) in join_all(futs).await {
        if let Some(rec) = list.get_mut(idx) {
            if !title.is_empty() {
                rec.anime_title = title.clone();
            }
            if cover.is_some() {
                let _ = state
                    .db
                    .update_favourite_metadata(rec.id, &rec.anime_title, cover.as_deref());
            }
            rec.cover_url = cover;
        }
    }

    Json(list).into_response()
}

async fn post_favourite(
    State(state): State<AppState>,
    Json(req): Json<UpsertFavouriteRequest>,
) -> Response {
    let (anime_title, cover_url) =
        resolve_anime_cover(&state.http, &state.db, &req.torrent_title).await;
    match state
        .db
        .upsert_favourite(None, &req, &anime_title, cover_url.as_deref())
    {
        Ok(rec) => {
            shinchoku::notify_sync_dirty(&state, "library");
            (StatusCode::OK, Json(rec)).into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_favourite(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Response {
    match state.db.delete_favourite(None, id) {
        Ok(()) => {
            shinchoku::notify_sync_dirty(&state, "library");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct EpisodeSessionQuery {
    info_hash: String,
    file_id: usize,
}

async fn get_watch_episode(
    State(state): State<AppState>,
    Query(query): Query<EpisodeSessionQuery>,
) -> Response {
    match state
        .db
        .get_watch_session(None, &query.info_hash, query.file_id)
    {
        Ok(rec) => Json(rec).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_watch_session(
    State(state): State<AppState>,
    Path(session_id): Path<i64>,
) -> Response {
    match state.db.delete_watch_session(None, session_id) {
        Ok(()) => {
            state.stats_cache.mark_stale(stats_cache::NS_SHINCHOKU, None);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize)]
struct JimakuTestBody {
    base_url: String,
    api_key: String,
}

async fn test_jimaku(
    State(state): State<AppState>,
    Json(body): Json<JimakuTestBody>,
) -> Response {
    let res = state
        .jimaku
        .test_connection(&body.base_url, &body.api_key)
        .await;
    Json(res).into_response()
}

#[derive(Deserialize)]
struct JimakuSearchQuery {
    q: String,
}

async fn search_jimaku(
    State(state): State<AppState>,
    Query(params): Query<JimakuSearchQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match state
        .jimaku
        .search_entries(&settings.subtitles, &params.q)
        .await
    {
        Ok(entries) => Json(entries).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct JimakuFilesQuery {
    episode: Option<u32>,
}

async fn list_jimaku_files(
    State(state): State<AppState>,
    Path(entry_id): Path<u64>,
    Query(params): Query<JimakuFilesQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match state
        .jimaku
        .list_files(&settings.subtitles, entry_id, params.episode)
        .await
    {
        Ok(files) => Json(files).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct JimakuArchiveQuery {
    url: String,
    name: String,
}

async fn list_jimaku_archive_files(
    State(state): State<AppState>,
    Query(params): Query<JimakuArchiveQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match state
        .jimaku
        .list_archive_entries(&settings.subtitles, &params.url, &params.name)
        .await
    {
        Ok(entries) => Json(entries).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct JimakuDownloadQuery {
    url: String,
    name: String,
    archive_path: Option<String>,
    episode: Option<u32>,
    season: Option<u32>,
    context: Option<String>,
}

async fn download_jimaku(
    State(state): State<AppState>,
    Query(params): Query<JimakuDownloadQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match state
        .jimaku
        .download_subtitle(
            &settings.subtitles,
            &params.url,
            &params.name,
            params.archive_path.as_deref(),
            params.episode,
            params.season,
            params.context.as_deref(),
        )
        .await
    {
        Ok(track) => Json(track).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn local_origin(req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|value| value.to_str().ok());
    let local = host
        .and_then(|host| host.parse::<axum::http::uri::Authority>().ok())
        .is_some_and(|host| matches!(host.host(), "127.0.0.1" | "localhost" | "[::1]"));
    let same_origin = req.headers().get(header::ORIGIN).is_none_or(|origin| {
        host.is_some_and(|host| origin == format!("http://{host}").as_str())
    });
    if !local || !same_origin {
        return json_error(StatusCode::FORBIDDEN, "Open Miiru on localhost to use settings and mining.");
    }
    next.run(req).await
}

async fn mining_catalog(
    State(state): State<AppState>,
    Json(req): Json<MiningCatalogRequest>,
) -> Response {
    match mining::catalog(&state.http, req).await {
        Ok(catalog) => Json(catalog).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

#[derive(Deserialize, Default)]
struct LatestNoteQuery {
    after: Option<u64>,
}

async fn mining_latest_note(
    State(state): State<AppState>,
    Query(query): Query<LatestNoteQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match mining::latest_note(&state.http, &settings, query.after).await {
        Ok(note) => Json(note).into_response(),
        Err(e) => {
            tracing::debug!("AnkiConnect unavailable during latest-note poll: {e:#}");
            Json(miiru_shared::mining::LatestAnkiNoteResponse {
                anki_reachable: false,
                ..Default::default()
            })
            .into_response()
        }
    }
}

async fn mining_capture(
    State(state): State<AppState>,
    Json(mut req): Json<MiningCaptureRequest>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    // Pin any un-addressed manual capture to the note currently at the head of the deck before waiting on the queue.
    if req.note_id.is_none()
        && let Ok(Some(id)) = mining::resolve_latest_note_id(&state.http, &settings).await
    {
        req.note_id = Some(id);
    }
    let _job = state.mining_job.lock().await;
    match mining::update_latest(&state.db, &state.http, &state.streams, &settings, req).await {
        Ok(result) => {
            invalidate_and_refresh_anki_words(&state, &settings);
            if result.mined_word.is_some() {
                state.stats_cache.mark_stale(stats_cache::NS_SHINCHOKU, None);
                shinchoku::notify_sync_dirty(&state, "mining");
                state.shinchoku_wake.notify_one();
            }
            Json(result).into_response()
        }
        Err(e) => json_error(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn mining_steal(
    State(state): State<AppState>,
    Json(req): Json<MiningStealRequest>,
) -> Response {
    let _job = state.mining_job.lock().await;
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match mining::steal_card(&state.db, &state.http, &settings, req.card).await {
        Ok(result) => {
            invalidate_and_refresh_anki_words(&state, &settings);
            state.stats_cache.mark_stale(stats_cache::NS_SHINCHOKU, None);
            shinchoku::notify_sync_dirty(&state, "mining");
            state.shinchoku_wake.notify_one();
            Json(result).into_response()
        }
        Err(e) => json_error(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct MinedWordsQuery {
    anime_key: Option<String>,
    info_hash: Option<String>,
    file_id: Option<usize>,
}

async fn get_mined_words(
    State(state): State<AppState>,
    Query(query): Query<MinedWordsQuery>,
) -> Response {
    match state.db.list_mined_words(
        None,
        query.anime_key.as_deref(),
        query.info_hash.as_deref(),
        query.file_id,
    ) {
        Ok(list) => Json(list).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_mined_word(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    match state.db.delete_mined_word(None, id) {
        Ok(deleted) => {
            if deleted {
                state.stats_cache.mark_stale(stats_cache::NS_SHINCHOKU, None);
                state
                    .stats_cache
                    .mark_stale(stats_cache::NS_ANKI_KNOWN_WORDS, None);
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Deserialize, Default)]
struct KnownWordsQuery {
    refresh: Option<String>,
    wait_refresh: Option<String>,
}

fn anki_known_words_scope(settings: &AppSettings) -> String {
    let encoded = serde_json::to_string(&(
        settings.general.ankiconnect_url.trim(),
        &settings.mining.deck,
        &settings.mining.reference_decks,
        &settings.mining.fields,
    ))
    .unwrap_or_default();
    stats_cache::sha256_hex(&encoded)
}

async fn load_known_anki_words(
    http: &reqwest::Client,
    cache: &stats_cache::StatsCache,
    settings: &AppSettings,
    mode: stats_cache::CacheMode,
) -> anyhow::Result<
    (
        Vec<miiru_shared::mining::AnkiWord>,
        stats_cache::CacheStatus,
    ),
    stats_cache::FetchError,
> {
    let key = stats_cache::CacheKey::new(
        stats_cache::NS_ANKI_KNOWN_WORDS,
        anki_known_words_scope(settings),
        "known_words",
    );
    let http = http.clone();
    let settings = settings.clone();
    cache
        .get_or_fetch(key, mode, move || async move {
            mining::deck_words(&http, &settings)
                .await
                .map_err(stats_cache::FetchError::internal)
        })
        .await
}

fn invalidate_and_refresh_anki_words(state: &AppState, settings: &AppSettings) {
    state
        .stats_cache
        .mark_stale(stats_cache::NS_ANKI_KNOWN_WORDS, None);
    let key = stats_cache::CacheKey::new(
        stats_cache::NS_ANKI_KNOWN_WORDS,
        anki_known_words_scope(settings),
        "known_words",
    );
    if state.stats_cache.has_cached_key(&key) {
        let http = state.http.clone();
        let settings = settings.clone();
        state.stats_cache.trigger_refresh(key, move || async move {
            mining::deck_words(&http, &settings)
                .await
                .map_err(stats_cache::FetchError::internal)
        });
    }
}

async fn get_known_anki_words(
    State(state): State<AppState>,
    Query(query): Query<KnownWordsQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    if settings.mining.deck.trim().is_empty() && settings.mining.reference_decks.is_empty() {
        return (
            [(
                axum::http::header::HeaderName::from_static("x-anki-available"),
                "0",
            )],
            Json(Vec::<miiru_shared::mining::AnkiWord>::new()),
        )
            .into_response();
    }
    let mode = stats_cache::cache_mode(query.refresh.as_deref(), query.wait_refresh.as_deref());
    match load_known_anki_words(&state.http, &state.stats_cache, &settings, mode).await {
        Ok((words, status)) => (
            [
                (
                    axum::http::header::HeaderName::from_static(stats_cache::CACHE_STATUS_HEADER),
                    status.as_header_value(),
                ),
                (
                    axum::http::header::HeaderName::from_static("x-anki-available"),
                    "1",
                ),
            ],
            Json(words),
        )
            .into_response(),
        Err(e) => {
            tracing::debug!("AnkiConnect unavailable during known-words poll: {}", e.message);
            (
                [(
                    axum::http::header::HeaderName::from_static("x-anki-available"),
                    "0",
                )],
                Json(Vec::<miiru_shared::mining::AnkiWord>::new()),
            )
                .into_response()
        }
    }
}

async fn get_bookmarks(
    State(state): State<AppState>,
    Query(query): Query<MinedWordsQuery>,
) -> Response {
    match state.db.list_bookmarked_cues(
        None,
        query.anime_key.as_deref(),
        query.info_hash.as_deref(),
        query.file_id,
    ) {
        Ok(list) => Json(list).into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn post_bookmark(
    State(state): State<AppState>,
    Json(req): Json<CreateBookmarkRequest>,
) -> Response {
    if req.sentence.trim().is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "Cannot bookmark an empty cue.");
    }
    match state.db.upsert_bookmarked_cue(None, &req) {
        Ok(rec) => {
            shinchoku::notify_sync_dirty(&state, "mining");
            (StatusCode::OK, Json(rec)).into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn delete_bookmark(State(state): State<AppState>, Path(id): Path<i64>) -> Response {
    match state.db.delete_bookmarked_cue(None, id) {
        Ok(_) => {
            shinchoku::notify_sync_dirty(&state, "mining");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use super::*;

    struct MockAnkiState {
        find_hits: AtomicUsize,
        words: parking_lot::RwLock<Vec<&'static str>>,
        delay: Duration,
    }

    async fn spawn_mock_anki(delay: Duration) -> (SocketAddr, Arc<MockAnkiState>) {
        let state = Arc::new(MockAnkiState {
            find_hits: AtomicUsize::new(0),
            words: parking_lot::RwLock::new(vec!["覚悟"]),
            delay,
        });

        let app = Router::new()
            .route(
                "/",
                post(
                    |State(st): State<Arc<MockAnkiState>>, Json(req): Json<Value>| async move {
                        let action = req["action"].as_str().unwrap_or_default();
                        if !st.delay.is_zero() {
                            tokio::time::sleep(st.delay).await;
                        }
                        let result = match action {
                            "findNotes" => {
                                st.find_hits.fetch_add(1, Ordering::SeqCst);
                                let count = st.words.read().len() as u64;
                                json!((1..=count).map(|i| 100 + i).collect::<Vec<_>>())
                            }
                            "notesInfo" => {
                                let words = st.words.read().clone();
                                let notes: Vec<_> = words
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, word)| {
                                        let id = 101 + idx as u64;
                                        json!({
                                            "noteId": id,
                                            "modelName": "Lapis",
                                            "cards": [200 + id],
                                            "tags": [],
                                            "fields": {
                                                "Word": { "value": word }
                                            }
                                        })
                                    })
                                    .collect();
                                json!(notes)
                            }
                            "cardsInfo" => {
                                let words = st.words.read().len();
                                let cards: Vec<_> = (0..words)
                                    .map(|idx| {
                                        let note_id = 101 + idx as u64;
                                        json!({
                                            "note": note_id,
                                            "deckName": "Japanese",
                                            "type": 2,
                                            "interval": 30,
                                            "lapses": 0,
                                        })
                                    })
                                    .collect();
                                json!(cards)
                            }
                            _ => json!(null),
                        };
                        Json(json!({ "result": result, "error": null }))
                    },
                ),
            )
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, state)
    }

    #[tokio::test]
    async fn known_anki_words_caches_coalesces_persists_and_invalidates_after_mining() {
        use miiru_shared::mining::{FieldMapping, MiningField};

        let (addr, mock) = spawn_mock_anki(Duration::from_millis(50)).await;
        let http = reqwest::Client::new();
        let mut settings = AppSettings::default();
        settings.general.ankiconnect_url = format!("http://{addr}");
        settings.mining.deck = "Japanese".into();
        settings.mining.model = "Lapis".into();
        settings.mining.fields.insert(
            MiningField::Word,
            FieldMapping {
                field: "Word".into(),
                overwrite: true,
            },
        );

        let temp_dir = std::env::temp_dir().join(format!(
            "miiru-anki-cache-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let db_path = temp_dir.join("miiru.db");
        let db = Arc::new(Database::open(&db_path).unwrap());

        {
            let cache = stats_cache::StatsCache::new(db.clone());
            // 1. Concurrent cold requests coalesce into a single AnkiConnect round-trip sequence.
            let tasks: Vec<_> = (0..6)
                .map(|_| {
                    let http = http.clone();
                    let cache = cache.clone();
                    let settings = settings.clone();
                    tokio::spawn(async move {
                        load_known_anki_words(
                            &http,
                            &cache,
                            &settings,
                            stats_cache::CacheMode::Standard,
                        )
                        .await
                    })
                })
                .collect();
            for task in tasks {
                let (words, _) = task.await.unwrap().unwrap();
                assert_eq!(words.len(), 1);
                assert_eq!(words[0].word, "覚悟");
            }
            assert_eq!(mock.find_hits.load(Ordering::SeqCst), 1);

            // 2. Subsequent load hits memory instantaneously.
            let started = Instant::now();
            let (cached, status) = load_known_anki_words(
                &http,
                &cache,
                &settings,
                stats_cache::CacheMode::Standard,
            )
            .await
            .unwrap();
            assert_eq!(status, stats_cache::CacheStatus::Hit);
            assert!(started.elapsed() < Duration::from_millis(20));
            assert_eq!(cached.len(), 1);
            assert_eq!(mock.find_hits.load(Ordering::SeqCst), 1);
        }

        // 3. Simulated restart hydrates from SQLite near-instantly.
        drop(db);
        let reopened_db = Arc::new(Database::open(&db_path).unwrap());
        let restarted_cache = stats_cache::StatsCache::new(reopened_db.clone());
        let restart_start = Instant::now();
        let (reloaded, status) = load_known_anki_words(
            &http,
            &restarted_cache,
            &settings,
            stats_cache::CacheMode::Standard,
        )
        .await
        .unwrap();
        assert_eq!(status, stats_cache::CacheStatus::Hit);
        assert!(restart_start.elapsed() < Duration::from_millis(20));
        assert_eq!(reloaded.len(), 1);
        assert_eq!(mock.find_hits.load(Ordering::SeqCst), 1);

        // 4. Mining invalidates and warms background refresh; WaitRefresh observes new word once.
        mock.words.write().push("単語");
        restarted_cache.mark_stale(stats_cache::NS_ANKI_KNOWN_WORDS, None);
        let key = stats_cache::CacheKey::new(
            stats_cache::NS_ANKI_KNOWN_WORDS,
            anki_known_words_scope(&settings),
            "known_words",
        );
        let bg_http = http.clone();
        let bg_settings = settings.clone();
        restarted_cache.trigger_refresh(key.clone(), move || async move {
            mining::deck_words(&bg_http, &bg_settings)
                .await
                .map_err(stats_cache::FetchError::internal)
        });

        let (updated, updated_status) = load_known_anki_words(
            &http,
            &restarted_cache,
            &settings,
            stats_cache::CacheMode::WaitRefresh,
        )
        .await
        .unwrap();
        assert_eq!(updated_status, stats_cache::CacheStatus::Refresh);
        assert_eq!(updated.len(), 2);
        assert_eq!(mock.find_hits.load(Ordering::SeqCst), 2);

        // 5. Mining settings change clears namespace cleanly.
        restarted_cache.clear_namespace(stats_cache::NS_ANKI_KNOWN_WORDS);
        assert!(!restarted_cache.has_cached_key(&key));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
