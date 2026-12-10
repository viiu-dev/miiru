use gloo_net::http::Request;
use miiru_shared::mining::{
    LatestAnkiNoteResponse, MiningCaptureRequest, MiningCaptureResponse, MiningCatalog,
    MiningCatalogRequest, MiningStealRequest, MiningStealResponse,
};
use miiru_shared::{
    subtitles::SubtitleTrack, ActiveStreamInfo, AppSettings, WatchTogetherConfig, WatchTogetherRoomSummary,
    WatchTogetherTestResponse, BookmarkedCueRecord, CreateWatchTogetherRoomRequest,
    CreateWatchTogetherRoomResponse, CreateBookmarkRequest,
    EmbeddedSubtitlesResponse, FavouriteRecord, FlareSolverrConfig, FlareSolverrManageStatus,
    FlareSolverrTestResponse, JimakuEntry, JimakuFile, JimakuTestResponse,
    JoinWatchTogetherRoomRequest, JoinWatchTogetherRoomResponse, MinedWordRecord, PlaybackHeartbeatRequest,
    ShareMinedWordRequest, SharedMinedWordEvent, StartStreamRequest, SubtitleArchiveEntry,
    SyncWatchTogetherRoomRequest, SyncWatchTogetherRoomResponse, TorrentSearchResponse,
    UpsertFavouriteRequest, WatchSessionRecord,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Deserialize)]
struct ApiErrorBody {
    error: String,
}

async fn parse_json_response<T: DeserializeOwned>(
    resp: gloo_net::http::Response,
) -> Result<T, String> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading response body: {e}"))?;
    if !(200..300).contains(&status) {
        if let Ok(err) = serde_json::from_str::<ApiErrorBody>(&text) {
            return Err(err.error);
        }
        return Err(format!("HTTP {status}: {text}"));
    }
    serde_json::from_str::<T>(&text).map_err(|e| format!("Failed decoding JSON: {e}"))
}

pub async fn fetch_plugins() -> Result<Vec<miiru_shared::plugins::InstalledPlugin>, String> {
    let response = Request::get("/api/plugins").send().await.map_err(|err| err.to_string())?;
    parse_json_response(response).await
}

pub async fn uninstall_plugin(id: &str) -> Result<(), String> {
    let response = Request::delete(&format!("/api/plugins/{id}"))
        .send()
        .await
        .map_err(|err| err.to_string())?;
    if response.ok() {
        Ok(())
    } else {
        Err(format!("Failed to uninstall plugin (HTTP {})", response.status()))
    }
}

pub async fn install_github_plugin(repository: &str) -> Result<miiru_shared::plugins::InstalledPlugin, String> {
    let response = Request::post("/api/plugins/github")
        .json(&serde_json::json!({ "repository": repository }))
        .map_err(|err| err.to_string())?
        .send().await.map_err(|err| err.to_string())?;
    parse_json_response(response).await
}

pub async fn upload_plugin(file: web_sys::File, model: bool) -> Result<miiru_shared::plugins::InstalledPlugin, String> {
    let (request, content_type) = if model {
        (Request::put("/api/plugins/airplane-player/model"), "model/gltf-binary")
    } else {
        (Request::post("/api/plugins/package"), "application/zip")
    };
    let response = request.header("Content-Type", content_type)
        .body(wasm_bindgen::JsValue::from(file)).map_err(|err| err.to_string())?
        .send().await.map_err(|err| err.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_settings() -> Result<AppSettings, String> {
    let resp = Request::get("/api/settings")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn save_settings(settings: &AppSettings) -> Result<AppSettings, String> {
    let resp = Request::put("/api/settings")
        .json(settings)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn search_torrents(
    query: &str,
    tracker_id: Option<&str>,
) -> Result<TorrentSearchResponse, String> {
    let mut url = format!("/api/search?q={}", urlencoding::encode(query));
    if let Some(tid) = tracker_id.filter(|t| !t.is_empty() && *t != "all") {
        url.push_str(&format!("&tracker={}", urlencoding::encode(tid)));
    }
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn start_stream(req: &StartStreamRequest) -> Result<ActiveStreamInfo, String> {
    let resp = Request::post("/api/stream/start")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_stream_status(torrent_id: usize) -> Result<ActiveStreamInfo, String> {
    let resp = Request::get(&format!("/api/stream/{torrent_id}/status"))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn reconnect_stream(torrent_id: usize) -> Result<ActiveStreamInfo, String> {
    let resp = Request::post(&format!("/api/stream/{torrent_id}/reconnect"))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_kana_trainer() -> Result<miiru_shared::kana::SavedTrainer, String> {
    let response = Request::get("/api/study/kana").send().await.map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn save_kana_trainer(saved: &miiru_shared::kana::SavedTrainer) -> Result<u64, String> {
    let response = Request::put("/api/study/kana").json(saved).map_err(|e| e.to_string())?
        .send().await.map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_grammar_catalog() -> Result<miiru_shared::grammar::GrammarCatalog, String> {
    let response = Request::get("/api/study/grammar/catalog?v=sakubi4")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_grammar_trainer() -> Result<miiru_shared::grammar::SavedGrammarTrainer, String> {
    let response = Request::get("/api/study/grammar")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn save_grammar_trainer(
    saved: &miiru_shared::grammar::SavedGrammarTrainer,
) -> Result<u64, String> {
    let response = Request::put("/api/study/grammar")
        .json(saved)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_grammar_progress() -> Result<miiru_shared::grammar::GrammarProgressSummary, String>
{
    let response = Request::get("/api/study/grammar/progress")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_learning_matchers()
-> Result<Vec<miiru_shared::grammar::LearningMatcherItem>, String> {
    let response = Request::get("/api/study/grammar/learning-matchers")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_seen_grammar_ids() -> Result<Vec<String>, String> {
    let response = Request::get("/api/study/grammar/seen-ids")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_seen_grammar_counts()
-> Result<std::collections::BTreeMap<String, u32>, String> {
    let response = Request::get("/api/study/grammar/seen-counts")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn reset_grammar_trainer(scope: &str) -> Result<u64, String> {
    let response = Request::post("/api/study/grammar/reset")
        .json(&serde_json::json!({ "scope": scope }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn reset_kana_stats() -> Result<u64, String> {
    let response = Request::post("/api/study/kana/reset")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_grammar_examples(
    id: &str,
) -> Result<Vec<miiru_shared::grammar::AnimeGrammarExample>, String> {
    let url = format!("/api/study/grammar/examples/{}", urlencoding::encode(id));
    let response = Request::get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn restore_settings(backup: &miiru_shared::SettingsBackup) -> Result<AppSettings, String> {
    let response = Request::put("/api/settings").json(backup).map_err(|e| e.to_string())?
        .send().await.map_err(|e| e.to_string())?;
    parse_json_response(response).await
}

pub async fn stop_stream(torrent_id: usize) -> Result<(), String> {
    let resp = Request::delete(&format!("/api/stream/{torrent_id}"))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn send_playback_heartbeat(
    hb: &PlaybackHeartbeatRequest,
) -> Result<Option<WatchSessionRecord>, String> {
    let resp = Request::post("/api/playback/heartbeat")
        .json(hb)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if resp.status() == 409 {
        return Ok(None);
    }
    parse_json_response(resp).await.map(Some)
}

pub async fn fetch_watch_sessions() -> Result<Vec<WatchSessionRecord>, String> {
    let resp = Request::get("/api/playback/sessions")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_episode_session(
    info_hash: &str,
    file_id: usize,
) -> Result<Option<WatchSessionRecord>, String> {
    let url = format!(
        "/api/playback/episode?info_hash={}&file_id={file_id}",
        urlencoding::encode(info_hash)
    );
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn delete_watch_session(id: i64) -> Result<(), String> {
    let resp = Request::delete(&format!("/api/playback/sessions/{id}"))
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn test_flaresolverr(
    cfg: &FlareSolverrConfig,
) -> Result<FlareSolverrTestResponse, String> {
    let resp = Request::post("/api/flaresolverr/test")
        .json(cfg)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_flaresolverr_status() -> Result<FlareSolverrManageStatus, String> {
    let resp = Request::get("/api/flaresolverr/manage/status")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn install_flaresolverr() -> Result<FlareSolverrManageStatus, String> {
    let resp = Request::post("/api/flaresolverr/manage/install")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn start_flaresolverr() -> Result<FlareSolverrManageStatus, String> {
    let resp = Request::post("/api/flaresolverr/manage/start")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn stop_flaresolverr() -> Result<FlareSolverrManageStatus, String> {
    let resp = Request::post("/api/flaresolverr/manage/stop")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

#[derive(Serialize)]
struct JimakuTestPayload<'a> {
    base_url: &'a str,
    api_key: &'a str,
}

pub async fn test_jimaku(base_url: &str, api_key: &str) -> Result<JimakuTestResponse, String> {
    let resp = Request::post("/api/subtitles/jimaku/test")
        .json(&JimakuTestPayload { base_url, api_key })
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn search_jimaku(query: &str) -> Result<Vec<JimakuEntry>, String> {
    let url = format!(
        "/api/subtitles/jimaku/search?q={}",
        urlencoding::encode(query)
    );
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_jimaku_files(
    entry_id: u64,
    episode: Option<u32>,
) -> Result<Vec<JimakuFile>, String> {
    let mut url = format!("/api/subtitles/jimaku/entries/{entry_id}/files");
    if let Some(ep) = episode {
        url.push_str(&format!("?episode={ep}"));
    }
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_jimaku_archive_files(
    url: &str,
    name: &str,
) -> Result<Vec<SubtitleArchiveEntry>, String> {
    let endpoint = format!(
        "/api/subtitles/jimaku/archive-files?url={}&name={}",
        urlencoding::encode(url),
        urlencoding::encode(name)
    );
    let resp = Request::get(&endpoint)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn download_jimaku_subtitle_with_opts(
    url: &str,
    name: &str,
    archive_path: Option<&str>,
    episode: Option<u32>,
    season: Option<u32>,
    context: Option<&str>,
) -> Result<SubtitleTrack, String> {
    let mut endpoint = format!(
        "/api/subtitles/jimaku/download?url={}&name={}",
        urlencoding::encode(url),
        urlencoding::encode(name)
    );
    if let Some(p) = archive_path.filter(|s| !s.is_empty()) {
        endpoint.push_str(&format!("&archive_path={}", urlencoding::encode(p)));
    }
    if let Some(ep) = episode {
        endpoint.push_str(&format!("&episode={ep}"));
    }
    if let Some(s) = season {
        endpoint.push_str(&format!("&season={s}"));
    }
    if let Some(ctx) = context.filter(|s| !s.is_empty()) {
        endpoint.push_str(&format!("&context={}", urlencoding::encode(ctx)));
    }
    let resp = Request::get(&endpoint)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_embedded_subtitles(
    torrent_id: usize,
    file_id: usize,
    stream_index: Option<usize>,
) -> Result<EmbeddedSubtitlesResponse, String> {
    let mut url = format!("/api/stream/{torrent_id}/{file_id}/embedded-subs");
    if let Some(idx) = stream_index {
        url.push_str(&format!("?stream_index={idx}"));
    }
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn request_mining_capture(
    req: &MiningCaptureRequest,
) -> Result<MiningCaptureResponse, String> {
    let resp = Request::post("/api/mining/capture")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_mining_catalog(req: &MiningCatalogRequest) -> Result<MiningCatalog, String> {
    let resp = Request::post("/api/mining/catalog")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_latest_anki_note(after: Option<u64>) -> Result<LatestAnkiNoteResponse, String> {
    let url = match after {
        Some(id) => format!("/api/mining/latest?after={id}"),
        None => "/api/mining/latest".to_string(),
    };
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_favourites() -> Result<Vec<FavouriteRecord>, String> {
    let resp = Request::get("/api/favourites")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn save_favourite(req: &UpsertFavouriteRequest) -> Result<FavouriteRecord, String> {
    let resp = Request::post("/api/favourites")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn delete_favourite(id: i64) -> Result<(), String> {
    let url = format!("/api/favourites/{id}");
    let resp = Request::delete(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn fetch_mined_words(
    anime_key: Option<&str>,
    info_hash: Option<&str>,
    file_id: Option<usize>,
) -> Result<Vec<MinedWordRecord>, String> {
    let mut params = Vec::new();
    if let Some(k) = anime_key.filter(|s| !s.is_empty()) {
        params.push(format!("anime_key={}", urlencoding::encode(k)));
    }
    if let Some(h) = info_hash.filter(|s| !s.is_empty()) {
        params.push(format!("info_hash={}", urlencoding::encode(h)));
    }
    if let Some(fid) = file_id {
        params.push(format!("file_id={fid}"));
    }
    let url = if params.is_empty() {
        "/api/mining/words".to_string()
    } else {
        format!("/api/mining/words?{}", params.join("&"))
    };
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn delete_mined_word(id: i64) -> Result<(), String> {
    let url = format!("/api/mining/words/{id}");
    let resp = Request::delete(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn fetch_known_anki_words(
    wait_refresh: bool,
) -> Result<Vec<miiru_shared::mining::AnkiWord>, String> {
    let url = if wait_refresh {
        "/api/mining/known-words?wait_refresh=1"
    } else {
        "/api/mining/known-words"
    };
    let resp = Request::get(url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_bookmarks(
    anime_key: Option<&str>,
    info_hash: Option<&str>,
    file_id: Option<usize>,
) -> Result<Vec<BookmarkedCueRecord>, String> {
    let mut params = Vec::new();
    if let Some(k) = anime_key.filter(|s| !s.is_empty()) {
        params.push(format!("anime_key={}", urlencoding::encode(k)));
    }
    if let Some(h) = info_hash.filter(|s| !s.is_empty()) {
        params.push(format!("info_hash={}", urlencoding::encode(h)));
    }
    if let Some(fid) = file_id {
        params.push(format!("file_id={fid}"));
    }
    let url = if params.is_empty() {
        "/api/bookmarks".to_string()
    } else {
        format!("/api/bookmarks?{}", params.join("&"))
    };
    let resp = Request::get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn save_bookmark(req: &CreateBookmarkRequest) -> Result<BookmarkedCueRecord, String> {
    let resp = Request::post("/api/bookmarks")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn delete_bookmark(id: i64) -> Result<(), String> {
    let url = format!("/api/bookmarks/{id}");
    let resp = Request::delete(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    Ok(())
}

pub async fn episode_get<T: DeserializeOwned>(
    torrent: usize,
    file: usize,
    resource: &str,
) -> Result<T, String> {
    get_json(&format!("/api/stream/{torrent}/{file}/{resource}")).await
}

pub async fn get_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let resp = Request::get(url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn get_json_cached<T: DeserializeOwned>(url: &str) -> Result<(T, bool), String> {
    let resp = Request::get(url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    let is_stale = resp
        .headers()
        .get("x-miiru-stats-cache")
        .is_some_and(|v| v.eq_ignore_ascii_case("stale"));
    let parsed = parse_json_response(resp).await?;
    Ok((parsed, is_stale))
}

pub async fn download_post<T: DeserializeOwned>(
    torrent: usize,
    file: usize,
    plan: bool,
    req: &miiru_shared::episode::DownloadRequest,
) -> Result<T, String> {
    let suffix = if plan { "/plan" } else { "" };
    let resp = Request::post(&format!("/api/stream/{torrent}/{file}/download{suffix}"))
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn launch_episode(
    stream: ActiveStreamInfo,
    magnet_or_url: String,
    seek: Option<f64>,
    mut subtitles: miiru_shared::episode::EpisodeSubtitles,
) -> crate::pages::home::PlayerLaunchState {
    use miiru_shared::episode::EpisodeSubtitles;
    let mut initial_seek_sec = seek;
    if let Ok(Some(saved)) = fetch_episode_session(&stream.info_hash, stream.selected_file_id).await
    {
        if initial_seek_sec.is_none() && saved.position_sec > 0.0 {
            initial_seek_sec = Some(saved.position_sec);
        }
        if subtitles.primary.is_none() {
            subtitles.primary = saved.subtitle_track_data;
            subtitles.primary_offset_ms = saved.subtitle_offset_ms;
        }
        if subtitles.secondary.is_none() {
            subtitles.secondary = saved.secondary_subtitle_track_data;
            subtitles.secondary_offset_ms = saved.secondary_subtitle_offset_ms;
        }
    }
    if (subtitles.primary.is_none() || subtitles.secondary.is_none())
        && let Ok(Some(offline)) = episode_get::<Option<EpisodeSubtitles>>(
            stream.torrent_id,
            stream.selected_file_id,
            "offline-subs",
        )
        .await
    {
        if subtitles.primary.is_none() {
            subtitles.primary = offline.primary;
            subtitles.primary_offset_ms = offline.primary_offset_ms;
        }
        if subtitles.secondary.is_none() {
            subtitles.secondary = offline.secondary;
            subtitles.secondary_offset_ms = offline.secondary_offset_ms;
        }
    }
    crate::pages::home::PlayerLaunchState {
        stream,
        magnet_or_url,
        initial_seek_sec,
        subtitle_track: subtitles.primary,
        subtitle_offset_ms: subtitles.primary_offset_ms,
        secondary_subtitle_track: subtitles.secondary,
        secondary_subtitle_offset_ms: subtitles.secondary_offset_ms,
        watch_together_room_id: None,
        watch_together_latest_event_id: 0,
    }
}

pub async fn start_linked_episode(
    info_hash: &str,
    file: usize,
    time_ms: u64,
) -> Result<crate::pages::home::PlayerLaunchState, String> {
    use miiru_shared::episode::OfflineEpisode;
    let magnet = format!("magnet:?xt=urn:btih:{info_hash}");
    let is_downloaded = get_json::<Vec<OfflineEpisode>>("/api/downloads")
        .await
        .is_ok_and(|items| {
            items
                .iter()
                .any(|item| item.info_hash == info_hash && item.file.file_id == file)
        });
    let mut locators = Vec::new();
    if !is_downloaded {
        if let Ok(Some(saved)) = fetch_episode_session(info_hash, file).await {
            if !saved.magnet_or_url.is_empty() && saved.magnet_or_url != magnet {
                locators.push(saved.magnet_or_url);
            }
        }
    }
    locators.push(magnet);
    let mut error = String::new();
    for locator in locators {
        let req = StartStreamRequest {
            magnet_or_url: locator.clone(),
            title: None,
            tracker_id: None,
            page_url: None,
            preferred_file_id: Some(file),
        };
        match start_stream(&req).await {
            Ok(stream)
                if stream.info_hash == info_hash
                    && stream.selected_file_id == file
                    && stream
                        .files
                        .iter()
                        .any(|entry| entry.file_id == file && entry.is_video) =>
            {
                return Ok(launch_episode(
                    stream,
                    locator,
                    Some(time_ms as f64 / 1000.0),
                    Default::default(),
                )
                .await);
            }
            Ok(_) => error = "The exact episode linked from Anki is unavailable.".into(),
            Err(err) => error = err,
        }
    }
    Err(error)
}

pub async fn upload_local_video_file(file: &web_sys::File) -> Result<ActiveStreamInfo, String> {
    let url = format!(
        "/api/stream/local-upload?name={}",
        urlencoding::encode(&file.name())
    );
    let resp = Request::post(&url)
        .body(wasm_bindgen::JsValue::from(file))
        .map_err(|e| format!("Failed preparing file upload: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn steal_mined_card(req: &MiningStealRequest) -> Result<MiningStealResponse, String> {
    let resp = Request::post("/api/mining/steal")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn test_watch_together(cfg: &WatchTogetherConfig) -> Result<WatchTogetherTestResponse, String> {
    let resp = Request::post("/api/watch-together/test")
        .json(cfg)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_watch_together_rooms() -> Result<Vec<WatchTogetherRoomSummary>, String> {
    let resp = Request::get("/api/watch-together/rooms")
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn create_watch_together_room(
    req: &CreateWatchTogetherRoomRequest,
) -> Result<CreateWatchTogetherRoomResponse, String> {
    let resp = Request::post("/api/watch-together/rooms")
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn join_watch_together_room(
    room_id: &str,
    req: &JoinWatchTogetherRoomRequest,
) -> Result<JoinWatchTogetherRoomResponse, String> {
    let url = format!("/api/watch-together/rooms/{}/join", urlencoding::encode(room_id));
    let resp = Request::post(&url)
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn sync_watch_together_room(
    room_id: &str,
    req: &SyncWatchTogetherRoomRequest,
) -> Result<SyncWatchTogetherRoomResponse, String> {
    let url = format!("/api/watch-together/rooms/{}/sync", urlencoding::encode(room_id));
    let resp = Request::post(&url)
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn share_watch_together_mined_word(
    room_id: &str,
    req: &ShareMinedWordRequest,
) -> Result<SharedMinedWordEvent, String> {
    let url = format!("/api/watch-together/rooms/{}/mined", urlencoding::encode(room_id));
    let resp = Request::post(&url)
        .json(req)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn leave_watch_together_room(room_id: &str, client_id: Option<&str>) -> Result<(), String> {
    let mut url = format!("/api/watch-together/rooms/{}", urlencoding::encode(room_id));
    if let Some(cid) = client_id.filter(|s| !s.trim().is_empty()) {
        url.push_str(&format!("?client_id={}", urlencoding::encode(cid)));
    }
    let resp = Request::delete(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    Ok(())
}

pub fn effective_watch_together_client_id(configured: &str) -> String {
    let base = configured.trim();
    if !base.is_empty() {
        return base.to_string();
    }
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|storage| {
            if let Ok(Some(existing)) = storage.get_item("miiru_wt_client_id") {
                if !existing.trim().is_empty() {
                    return Some(existing);
                }
            }
            let r1 = (js_sys::Math::random() * (u32::MAX as f64)) as u32;
            let r2 = (js_sys::Math::random() * (u32::MAX as f64)) as u32;
            let generated = format!("miiru-{r1:08x}{r2:08x}");
            let _ = storage.set_item("miiru_wt_client_id", &generated);
            Some(generated)
        })
        .unwrap_or_else(|| "miiru-client".to_string())
}

pub async fn test_shinchoku(config: &miiru_shared::shinchoku::ShinchokuConfig) -> Result<String, String> {
    #[derive(Deserialize)]
    struct ConnectedAccount {
        username: String,
    }

    let response = Request::post("/api/shinchoku/test")
        .json(config)
        .map_err(|error| error.to_string())?
        .send()
        .await
        .map_err(|error| error.to_string())?;
    Ok(parse_json_response::<ConnectedAccount>(response).await?.username)
}

pub async fn fetch_shinchoku_sync_status() -> Result<miiru_shared::shinchoku::ShinchokuSyncStatus, String> {
    let response = Request::get("/api/shinchoku/sync/status")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn trigger_shinchoku_sync() -> Result<miiru_shared::shinchoku::ShinchokuSyncStatus, String> {
    let response = Request::post("/api/shinchoku/sync")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_episode_readiness() -> Result<Vec<miiru_shared::EpisodeReadiness>, String> {
    get_json("/api/episodes/readiness").await
}

pub async fn lookup_pitch_accents(
    words: Vec<String>,
) -> Result<std::collections::BTreeMap<String, miiru_shared::pitch::PitchEntry>, String> {
    let req = miiru_shared::pitch::PitchLookupRequest { words };
    let resp = Request::post("/api/pitch/lookup")
        .json(&req)
        .map_err(|e| format!("Failed to encode pitch lookup: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
}

pub async fn fetch_conjugation_trainer() -> Result<miiru_shared::conjugation::SavedConjugationTrainer, String> {
    let response = Request::get("/api/study/conjugation")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn save_conjugation_trainer(
    saved: &miiru_shared::conjugation::SavedConjugationTrainer,
) -> Result<u64, String> {
    let response = Request::put("/api/study/conjugation")
        .json(saved)
        .map_err(|error| error.to_string())?
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn reset_conjugation_stats() -> Result<u64, String> {
    let response = Request::post("/api/study/conjugation/reset")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn fetch_conjugation_pool() -> Result<miiru_shared::conjugation::ConjugationPoolResponse, String> {
    let response = Request::get("/api/study/conjugation/pool")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn sync_anki_conjugation_words() -> Result<miiru_shared::conjugation::ConjugationPoolResponse, String> {
    let response = Request::post("/api/study/conjugation/sync-anki")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    parse_json_response(response).await
}

pub async fn generate_mcp_token() -> Result<(String, String), String> {
    #[derive(Deserialize)]
    struct TokenResp {
        token: String,
        token_prefix: String,
    }
    let response = Request::post("/api/mcp/token/generate")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let resp: TokenResp = parse_json_response(response).await?;
    Ok((resp.token, resp.token_prefix))
}

pub async fn revoke_mcp_token() -> Result<(), String> {
    let response = Request::post("/api/mcp/token/revoke")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !(200..300).contains(&response.status()) {
        return Err(format!("Failed revoking token (HTTP {})", response.status()));
    }
    Ok(())
}

pub async fn sync_mining_statistics(action: &str) -> Result<usize, String> {
    #[derive(serde::Deserialize)]
    struct SyncResult {
        queued: usize,
    }
    let response = Request::post(&format!("/api/shinchoku/mined/{action}"))
        .send()
        .await
        .map_err(|error| format!("Network error: {error}"))?;
    Ok(parse_json_response::<SyncResult>(response).await?.queued)
}

pub async fn create_manual_entry(
    req: &miiru_shared::shinchoku::CreateManualEntryRequest,
) -> Result<miiru_shared::shinchoku::ManualEntryResponse, String> {
    let response = Request::post("/api/shinchoku/entries")
        .json(req)
        .map_err(|error| format!("Serialize error: {error}"))?
        .send()
        .await
        .map_err(|error| format!("Network error: {error}"))?;
    parse_json_response(response).await
}

pub async fn fetch_update_status() -> Result<miiru_shared::UpdateStatus, String> {
    let response = Request::get("/api/updates/status")
        .send()
        .await
        .map_err(|error| format!("Network error: {error}"))?;
    parse_json_response(response).await
}

pub async fn check_updates_now() -> Result<miiru_shared::UpdateStatus, String> {
    let response = Request::post("/api/updates/check")
        .send()
        .await
        .map_err(|error| format!("Network error: {error}"))?;
    parse_json_response(response).await
}

pub async fn install_update() -> Result<miiru_shared::UpdateStatus, String> {
    let response = Request::post("/api/updates/install")
        .send()
        .await
        .map_err(|error| format!("Network error: {error}"))?;
    parse_json_response(response).await
}

pub async fn dismiss_update(update_ref: &str) -> Result<miiru_shared::UpdateStatus, String> {
    let req = miiru_shared::DismissUpdateRequest {
        update_ref: update_ref.to_string(),
    };
    let response = Request::post("/api/updates/dismiss")
        .json(&req)
        .map_err(|error| format!("Serialize error: {error}"))?
        .send()
        .await
        .map_err(|error| format!("Network error: {error}"))?;
    parse_json_response(response).await
}
