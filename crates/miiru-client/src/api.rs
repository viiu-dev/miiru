use gloo_net::http::Request;
use miiru_shared::mining::{
    MiningCaptureRequest, MiningCaptureResponse, MiningCatalog, MiningCatalogRequest,
};
use miiru_shared::{
    subtitles::SubtitleTrack, ActiveStreamInfo, AppSettings, EmbeddedSubtitlesResponse,
    FlareSolverrConfig, FlareSolverrManageStatus, FlareSolverrTestResponse, JimakuEntry,
    JimakuFile, JimakuTestResponse, PlaybackHeartbeat, StartStreamRequest, TorrentSearchResponse,
    WatchSessionRecord,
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

pub async fn send_playback_heartbeat(hb: &PlaybackHeartbeat) -> Result<WatchSessionRecord, String> {
    let resp = Request::post("/api/playback/heartbeat")
        .json(hb)
        .map_err(|e| format!("Serialize error: {e}"))?
        .send()
        .await
        .map_err(|e| format!("Network error: {e}"))?;
    parse_json_response(resp).await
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

pub async fn download_jimaku_subtitle(url: &str, name: &str) -> Result<SubtitleTrack, String> {
    let endpoint = format!(
        "/api/subtitles/jimaku/download?url={}&name={}",
        urlencoding::encode(url),
        urlencoding::encode(name)
    );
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
