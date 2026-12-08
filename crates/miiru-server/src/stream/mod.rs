pub mod offline;
pub mod storage;
pub mod thumbnails;
pub mod youtube;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::SeekFrom,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU16, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

const LOCAL_ID_START: usize = 1 << 29;

#[derive(Clone)]
struct LocalStream {
    info_hash: String,
    name: String,
    path: PathBuf,
    file_name: String,
    length: u64,
    state_label: String,
}

impl LocalStream {
    fn to_stream_info(&self, torrent_id: usize) -> ActiveStreamInfo {
        ActiveStreamInfo {
            torrent_id,
            info_hash: self.info_hash.clone(),
            name: self.name.clone(),
            files: vec![StreamFileEntry {
                file_id: 0,
                name: self.file_name.clone(),
                length: self.length,
                is_video: true,
                is_subtitle: false,
            }],
            selected_file_id: 0,
            download_speed_bps: 0,
            uploaded_bytes: 0,
            downloaded_bytes: self.length,
            connected_peers: 0,
            stream_ready: true,
            state_label: self.state_label.clone(),
            duration_sec: None,
        }
    }
}

#[derive(Clone)]
struct RemoteStream {
    video_id: String,
    info_hash: String,
    source_url: String,
    name: String,
    file_name: String,
    stream_url: String,
    mime_type: String,
    length: u64,
    http_headers: Vec<(String, String)>,
    state_label: String,
    local_growing_path: Option<PathBuf>,
    local_final_path: Option<PathBuf>,
    mux_done: Arc<std::sync::atomic::AtomicBool>,
    duration_sec: Option<f64>,
    subtitles: Vec<youtube::YoutubeSubtitleTrack>,
}

impl RemoteStream {
    fn to_stream_info(&self, torrent_id: usize) -> ActiveStreamInfo {
        let downloaded = self
            .local_final_path
            .as_ref()
            .and_then(|p| p.metadata().ok().map(|m| m.len()))
            .or_else(|| {
                self.local_growing_path
                    .as_ref()
                    .and_then(|p| p.metadata().ok().map(|m| m.len()))
            })
            .unwrap_or(0);
        ActiveStreamInfo {
            torrent_id,
            info_hash: self.info_hash.clone(),
            name: self.name.clone(),
            files: vec![StreamFileEntry {
                file_id: 0,
                name: self.file_name.clone(),
                length: self.length.max(downloaded),
                is_video: true,
                is_subtitle: false,
            }],
            selected_file_id: 0,
            download_speed_bps: 0,
            uploaded_bytes: 0,
            downloaded_bytes: downloaded,
            connected_peers: 0,
            stream_ready: true,
            state_label: self.state_label.clone(),
            duration_sec: self.duration_sec,
        }
    }
}

/// Resolves a user-supplied string to a local file path if it uses `file://`, `/...`, or `~/...`.
pub fn parse_local_file_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let decoded = urlencoding::decode(rest).ok()?;
        let p = PathBuf::from(decoded.as_ref());
        return Some(p);
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return Some(PathBuf::from(home).join(rest));
        }
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() || path.exists() {
        Some(path)
    } else {
        None
    }
}

fn deterministic_local_hash(path: &Path, len: u64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= len;
    h = h.wrapping_mul(0x0100_0000_01b3);
    format!("local-{h:016x}")
}

use anyhow::{bail, Context, Result};
use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use librqbit::{
    api::TorrentIdOrHash,
    storage::StorageFactoryExt,
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ManagedTorrent,
    Session, SessionOptions,
};
use miiru_shared::{
    ActiveStreamInfo, EmbeddedSubtitleInfo, EmbeddedSubtitlesResponse, StreamFileEntry,
    episode::Chapter, subtitles::parse_subtitle_content,
};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use storage::EphemeralStreamStorageFactory;

pub struct StreamManager {
    session: Arc<Session>,
    storage_factory: EphemeralStreamStorageFactory,
    server_port: AtomicU16,
    pub downloads: offline::Downloads,
    local_streams: parking_lot::Mutex<BTreeMap<usize, LocalStream>>,
    remote_streams: parking_lot::Mutex<BTreeMap<usize, RemoteStream>>,
    next_local_id: AtomicUsize,
    media: parking_lot::Mutex<BTreeMap<(String, usize), Arc<tokio::sync::OnceCell<MediaProbe>>>>,
    pending_stop: tokio::sync::Mutex<BTreeSet<usize>>,
    thumbnails: thumbnails::ThumbnailService,
}

impl StreamManager {
    pub async fn new(cache_mb: u64, offline_index: PathBuf) -> Result<Self> {
        let spill_dir = std::env::temp_dir().join("miiru-stream-cache");
        // Clean up any stale spill files from previous crashed runs
        if spill_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(&spill_dir) {
                for entry in entries.flatten() {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let storage_factory = EphemeralStreamStorageFactory::new(cache_mb, spill_dir.clone());

        let opts = SessionOptions {
            dht: Some(DhtSessionConfig {
                persistence: None,
                ..Default::default()
            }),
            persistence: None,
            fastresume: false,
            default_storage_factory: Some(storage_factory.clone().boxed()),
            ..Default::default()
        };

        let session = Session::new_with_opts(spill_dir, opts)
            .await
            .context("creating librqbit streaming session")?;

        Ok(Self {
            session,
            storage_factory,
            server_port: AtomicU16::new(3000),
            downloads: offline::Downloads::new(offline_index),
            local_streams: parking_lot::Mutex::new(BTreeMap::new()),
            remote_streams: parking_lot::Mutex::new(BTreeMap::new()),
            next_local_id: AtomicUsize::new(LOCAL_ID_START),
            media: Default::default(),
            pending_stop: Default::default(),
            thumbnails: thumbnails::ThumbnailService::new(),
        })
    }

    pub fn register_local_file(
        &self,
        path: PathBuf,
        info_hash: Option<String>,
        display_title: Option<String>,
        state_label: &str,
    ) -> Result<ActiveStreamInfo> {
        let meta = std::fs::metadata(&path)
            .with_context(|| format!("Local video file not found: {}", path.display()))?;
        anyhow::ensure!(meta.is_file(), "Path is not a file: {}", path.display());
        let length = meta.len();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("video.mp4")
            .to_string();
        let name = display_title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| file_name.clone());
        let hash = info_hash.unwrap_or_else(|| deterministic_local_hash(&path, length));

        let mut map = self.local_streams.lock();
        if let Some((&existing_id, existing)) = map.iter_mut().find(|(_, s)| s.info_hash == hash) {
            existing.path = path;
            existing.name = name;
            existing.file_name = file_name;
            existing.length = length;
            existing.state_label = state_label.to_string();
            return Ok(existing.to_stream_info(existing_id));
        }

        let id = self.next_local_id.fetch_add(1, Ordering::Relaxed);
        let entry = LocalStream {
            info_hash: hash,
            name,
            path,
            file_name,
            length,
            state_label: state_label.to_string(),
        };
        let info = entry.to_stream_info(id);
        map.insert(id, entry);
        Ok(info)
    }

    pub fn register_remote_stream(
        &self,
        info_hash: String,
        source_url: String,
        name: String,
        file_name: String,
        resolved: youtube::ResolvedYoutubeStream,
        state_label: &str,
    ) -> ActiveStreamInfo {
        let mut map = self.remote_streams.lock();
        if let Some((&existing_id, existing)) =
            map.iter_mut().find(|(_, s)| s.info_hash == info_hash)
        {
            existing.video_id = resolved.video_id;
            existing.source_url = source_url;
            existing.name = name;
            existing.file_name = file_name;
            existing.stream_url = resolved.stream_url;
            existing.mime_type = resolved.mime_type;
            existing.length = resolved.content_length.unwrap_or(0);
            existing.http_headers = resolved.http_headers;
            existing.state_label = state_label.to_string();
            existing.local_growing_path = resolved.local_growing_path;
            existing.local_final_path = resolved.local_final_path;
            existing.mux_done = resolved.mux_done;
            existing.duration_sec = resolved.duration_sec;
            existing.subtitles = resolved.subtitles;
            return existing.to_stream_info(existing_id);
        }

        let id = self.next_local_id.fetch_add(1, Ordering::Relaxed);
        let entry = RemoteStream {
            video_id: resolved.video_id,
            info_hash,
            source_url,
            name,
            file_name,
            stream_url: resolved.stream_url,
            mime_type: resolved.mime_type,
            length: resolved.content_length.unwrap_or(0),
            http_headers: resolved.http_headers,
            state_label: state_label.to_string(),
            local_growing_path: resolved.local_growing_path,
            local_final_path: resolved.local_final_path,
            mux_done: resolved.mux_done,
            duration_sec: resolved.duration_sec,
            subtitles: resolved.subtitles,
        };
        let info = entry.to_stream_info(id);
        map.insert(id, entry);
        info
    }

    pub fn set_server_port(&self, port: u16) {
        self.server_port.store(port, Ordering::Relaxed);
    }

    pub fn update_cache_mb(&self, cache_mb: u64) {
        self.storage_factory.set_max_ram_mb(cache_mb);
    }

    pub async fn start_stream(
        &self,
        url_or_magnet: &str,
        preferred_file_id: Option<usize>,
    ) -> Result<ActiveStreamInfo> {
        let opts = AddTorrentOptions {
            paused: false,
            // Select NO files for background download so only pieces demanded by
            // active HTTP FileStream reads/seeks are fetched from peers.
            only_files: Some(Vec::new()),
            overwrite: true,
            ..Default::default()
        };

        let resp = self
            .session
            .add_torrent(AddTorrent::from_url(url_or_magnet), Some(opts))
            .await
            .context("adding torrent for streaming")?;

        let handle = match resp {
            AddTorrentResponse::Added(_, h) => h,
            AddTorrentResponse::AlreadyManaged(_, h) => {
                if h.is_paused() {
                    self.session.unpause(&h).await.ok();
                }
                h
            }
            AddTorrentResponse::ListOnly(_) => bail!("unexpected list-only torrent response"),
        };

        handle.wait_until_initialized().await?;
        let mut pending = self.pending_stop.lock().await;
        anyhow::ensure!(
            self.session.get(TorrentIdOrHash::Id(handle.id())).is_some(),
            "The stream stopped while opening. Try opening the torrent again."
        );
        pending.remove(&handle.id());
        build_stream_info(&handle, preferred_file_id)
    }

    pub fn get_status(&self, torrent_id: usize) -> Result<ActiveStreamInfo> {
        if let Some(local) = self.local_streams.lock().get(&torrent_id) {
            return Ok(local.to_stream_info(torrent_id));
        }
        if let Some(remote) = self.remote_streams.lock().get(&torrent_id) {
            return Ok(remote.to_stream_info(torrent_id));
        }
        if let Some(hash) = self.downloads.hash_for_id(torrent_id) {
            return self
                .downloads
                .stream(&hash, None)
                .context("Offline episode unavailable");
        }
        build_stream_info(&self.torrent_handle(torrent_id)?, None)
    }

    /// Forces a stalled torrent session to drop dead peers and immediately re-announce
    /// to trackers & DHT (e.g. after a temporary internet drop).
    pub async fn reconnect_stream(&self, torrent_id: usize) -> Result<ActiveStreamInfo> {
        if self.local_streams.lock().contains_key(&torrent_id)
            || self.remote_streams.lock().contains_key(&torrent_id)
            || self.downloads.hash_for_id(torrent_id).is_some()
        {
            return self.get_status(torrent_id);
        }
        let handle = self.torrent_handle(torrent_id)?;
        let _ = self.session.pause(&handle).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        self.session
            .unpause(&handle)
            .await
            .context("reconnecting torrent stream")?;
        build_stream_info(&handle, None)
    }

    fn torrent_handle(&self, torrent_id: usize) -> Result<Arc<ManagedTorrent>> {
        self.session
            .get(TorrentIdOrHash::Id(torrent_id))
            .context("torrent stream not found")
    }

    pub fn torrent_hash(&self, torrent_id: usize) -> Result<String> {
        if let Some(local) = self.local_streams.lock().get(&torrent_id) {
            return Ok(local.info_hash.clone());
        }
        if let Some(remote) = self.remote_streams.lock().get(&torrent_id) {
            return Ok(remote.info_hash.clone());
        }
        if let Some(hash) = self.downloads.hash_for_id(torrent_id) {
            return Ok(hash);
        }
        Ok(self.torrent_handle(torrent_id)?.info_hash().as_string())
    }

    pub async fn stop_stream(&self, torrent_id: usize) -> Result<()> {
        if let Some(local) = self.local_streams.lock().remove(&torrent_id) {
            self.thumbnails.purge_stream(&local.info_hash);
            return Ok(());
        }
        if let Some(remote) = self.remote_streams.lock().remove(&torrent_id) {
            self.thumbnails.purge_stream(&remote.info_hash);
            return Ok(());
        }
        if self.downloads.hash_for_id(torrent_id).is_some() {
            return Ok(());
        }
        if let Ok(hash) = self.torrent_hash(torrent_id) {
            self.thumbnails.purge_stream(&hash);
        }
        let mut pending = self.pending_stop.lock().await;
        if self.downloads.busy(torrent_id) {
            pending.insert(torrent_id);
            return Ok(());
        }
        pending.remove(&torrent_id);
        self.delete_torrent(torrent_id).await
    }

    async fn finish_download(&self, torrent_id: usize) {
        let mut pending = self.pending_stop.lock().await;
        if !self.downloads.busy(torrent_id) && pending.remove(&torrent_id) {
            if let Err(err) = self.delete_torrent(torrent_id).await {
                tracing::warn!(error = %err, "Could not stop stream after download");
            }
        }
    }

    async fn delete_torrent(&self, torrent_id: usize) -> Result<()> {
        self.session
            .delete(TorrentIdOrHash::Id(torrent_id), false)
            .await
            .context("stopping torrent stream")
    }

    pub async fn serve_http_range(
        &self,
        torrent_id: usize,
        file_id: usize,
        req_headers: &HeaderMap,
        http: &reqwest::Client,
        data_dir: &Path,
    ) -> Result<Response> {
        let local_path = self
            .local_streams
            .lock()
            .get(&torrent_id)
            .map(|l| l.path.clone());
        if let Some(path) = local_path {
            let file = tokio::fs::File::open(&path).await?;
            let length = file.metadata().await?.len();
            return Self::serve_file(file, length, video_mime(&path), req_headers).await;
        }
        let remote = self.remote_streams.lock().get(&torrent_id).cloned();
        if let Some(remote) = remote {
            return self
                .serve_remote_range(torrent_id, remote, req_headers, http, data_dir)
                .await;
        }
        let hash = self.torrent_hash(torrent_id)?;
        if let Some(path) = self.downloads.file(&hash, file_id) {
            let file = tokio::fs::File::open(&path).await?;
            let length = file.metadata().await?.len();
            return Self::serve_file(file, length, video_mime(&path), req_headers).await;
        }
        let handle = self.torrent_handle(torrent_id)?;
        if handle.is_paused() {
            self.session.unpause(&handle).await?;
        }
        let mime = handle
            .with_metadata(|m| {
                m.file_infos
                    .get(file_id)
                    .map(|fi| video_mime(&fi.relative_filename))
            })?
            .unwrap_or("application/octet-stream");
        let stream = handle
            .stream(file_id)
            .await
            .context("opening torrent file stream")?;
        let length = stream.len();
        Self::serve_file(stream, length, mime, req_headers).await
    }

    async fn serve_remote_range(
        &self,
        torrent_id: usize,
        mut remote: RemoteStream,
        req_headers: &HeaderMap,
        http: &reqwest::Client,
        data_dir: &Path,
    ) -> Result<Response> {
        // 1. If final muxed MP4 file is ready on disk, serve with full 206 byte-range support.
        if let Some(ref final_path) = remote.local_final_path {
            if final_path.is_file() {
                if let Ok(meta) = tokio::fs::metadata(final_path).await {
                    if meta.len() > 0 {
                        let file = tokio::fs::File::open(final_path).await?;
                        return Self::serve_file(file, meta.len(), "video/mp4", req_headers).await;
                    }
                }
            }
        }

        // 2. If growing fMP4 file is being muxed by ffmpeg, stream from it as it grows (or serve_file once mux_done).
        if let Some(ref growing_path) = remote.local_growing_path {
            if remote.mux_done.load(Ordering::Acquire) && growing_path.is_file() {
                if let Ok(meta) = tokio::fs::metadata(growing_path).await {
                    if meta.len() > 0 {
                        let file = tokio::fs::File::open(growing_path).await?;
                        return Self::serve_file(file, meta.len(), "video/mp4", req_headers).await;
                    }
                }
            }

            let file = tokio::fs::File::open(growing_path)
                .await
                .with_context(|| format!("opening growing YouTube stream {}", growing_path.display()))?;
            let mux_done = remote.mux_done.clone();
            let stream = futures::stream::unfold((file, mux_done), |(mut f, done)| async move {
                use tokio::io::AsyncReadExt;
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let is_done = done.load(Ordering::Acquire);
                    match f.read(&mut buf).await {
                        Ok(0) if is_done => return None,
                        Ok(0) => {
                            tokio::time::sleep(Duration::from_millis(30)).await;
                        }
                        Ok(n) => {
                            buf.truncate(n);
                            return Some((Ok::<bytes::Bytes, std::io::Error>(bytes::Bytes::from(buf)), (f, done)));
                        }
                        Err(e) => return Some((Err(e), (f, done))),
                    }
                }
            });

            let mut out_headers = HeaderMap::new();
            out_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
            out_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return Ok((StatusCode::OK, out_headers, Body::from_stream(stream)).into_response());
        }

        let range_hdr = req_headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        let mut upstream = None;
        for attempt in 0..2 {
            let mut req = http.get(&remote.stream_url);
            for (k, v) in &remote.http_headers {
                req = req.header(k.as_str(), v.as_str());
            }
            if let Some(ref r) = range_hdr {
                req = req.header(reqwest::header::RANGE, r.as_str());
            }
            let resp = req.send().await.context("fetching remote stream chunk")?;
            let status = resp.status();
            if status.is_success() || status == reqwest::StatusCode::PARTIAL_CONTENT {
                upstream = Some(resp);
                break;
            }
            if attempt == 0
                && matches!(
                    status,
                    reqwest::StatusCode::FORBIDDEN
                        | reqwest::StatusCode::GONE
                        | reqwest::StatusCode::NOT_FOUND
                )
            {
                if let Ok(fresh) =
                    youtube::resolve_youtube_stream(http, data_dir, &remote.source_url).await
                {
                    remote.stream_url = fresh.stream_url.clone();
                    remote.http_headers = fresh.http_headers.clone();
                    remote.mime_type = fresh.mime_type.clone();
                    if let Some(len) = fresh.content_length {
                        remote.length = len;
                    }
                    if let Some(slot) = self.remote_streams.lock().get_mut(&torrent_id) {
                        slot.stream_url = remote.stream_url.clone();
                        slot.http_headers = remote.http_headers.clone();
                        slot.mime_type = remote.mime_type.clone();
                        slot.length = remote.length;
                    }
                    continue;
                }
            }
            anyhow::bail!("Remote video upstream returned HTTP {status}");
        }

        let resp = upstream.context("remote video upstream unavailable")?;
        let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::OK);
        let mut out_headers = HeaderMap::new();
        out_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        out_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or(&remote.mime_type);
        if let Ok(val) = HeaderValue::from_str(content_type) {
            out_headers.insert(header::CONTENT_TYPE, val);
        }
        if let Some(cl) = resp.headers().get(reqwest::header::CONTENT_LENGTH) {
            if let Ok(val) = HeaderValue::from_bytes(cl.as_bytes()) {
                out_headers.insert(header::CONTENT_LENGTH, val);
            }
        }
        if let Some(cr) = resp.headers().get(reqwest::header::CONTENT_RANGE) {
            if let Ok(val) = HeaderValue::from_bytes(cr.as_bytes()) {
                out_headers.insert(header::CONTENT_RANGE, val);
            }
        }

        let stream = futures::stream::unfold(resp, |mut r| async move {
            match r.chunk().await {
                Ok(Some(chunk)) => Some((Ok::<bytes::Bytes, std::io::Error>(chunk), r)),
                Ok(None) => None,
                Err(e) => Some((Err(std::io::Error::other(e)), r)),
            }
        });

        Ok((status, out_headers, Body::from_stream(stream)).into_response())
    }

    async fn serve_file<T: AsyncRead + tokio::io::AsyncSeek + Send + Unpin + 'static>(
        mut file_stream: T,
        total_len: u64,
        mime: &'static str,
        req_headers: &HeaderMap,
    ) -> Result<Response> {
        let mut out_headers = HeaderMap::new();
        out_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        out_headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        );

        if let Ok(val) = HeaderValue::from_str(mime) {
            out_headers.insert(header::CONTENT_TYPE, val);
        }

        let range = req_headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("bytes="))
            .and_then(|v| v.split_once('-'))
            .and_then(|(start, end)| {
                if start.is_empty() {
                    let suffix = end.parse::<u64>().ok()?;
                    return Some((total_len.saturating_sub(suffix), total_len));
                }
                let start = start.parse::<u64>().ok()?;
                let end_exclusive = if end.is_empty() {
                    total_len
                } else {
                    end.parse::<u64>().ok()?.saturating_add(1).min(total_len)
                };
                Some((start, end_exclusive))
            });

        let (status, reader): (StatusCode, Box<dyn AsyncRead + Send + Unpin>) =
            if let Some((start, end_exclusive)) = range {
                if start >= total_len || end_exclusive <= start {
                    return Ok(Response::builder()
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_RANGE, format!("bytes */{total_len}"))
                        .body(Body::empty())?);
                }
                file_stream.seek(SeekFrom::Start(start)).await?;
                let to_take = end_exclusive - start;
                out_headers.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&to_take.to_string())?,
                );
                out_headers.insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!(
                        "bytes {}-{}/{}",
                        start,
                        end_exclusive - 1,
                        total_len
                    ))?,
                );
                (StatusCode::PARTIAL_CONTENT, Box::new(file_stream.take(to_take)))
            } else {
                out_headers.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&total_len.to_string())?,
                );
                (StatusCode::OK, Box::new(file_stream))
            };

        let stream = ReaderStream::with_capacity(reader, 64 * 1024);
        let mut response = Response::new(Body::from_stream(stream));
        *response.status_mut() = status;
        *response.headers_mut() = out_headers;
        Ok(response)
    }

    pub(crate) fn file_url(&self, torrent_id: usize, file_id: usize) -> String {
        let port = self.server_port.load(Ordering::Relaxed);
        format!("http://127.0.0.1:{port}/api/stream/{torrent_id}/{file_id}")
    }

    pub fn source_link(&self, info_hash: &str, file_id: usize, timestamp_ms: u64) -> String {
        let port = self.server_port.load(Ordering::Relaxed);
        format!("http://127.0.0.1:{port}/?torrent={info_hash}&file={file_id}&t={timestamp_ms}")
    }

    pub async fn chapters(&self, torrent_id: usize, file_id: usize) -> Result<Vec<Chapter>> {
        Ok(self.probe_media(torrent_id, file_id).await?.chapters)
    }

    pub async fn preview_thumbnail(
        &self,
        torrent_id: usize,
        file_id: usize,
        time_sec: f64,
    ) -> Result<bytes::Bytes> {
        let (info_hash, source) = {
            if let Some(local) = self.local_streams.lock().get(&torrent_id).cloned() {
                (
                    local.info_hash,
                    thumbnails::ThumbnailSource::LocalFile(local.path),
                )
            } else if let Some(remote) = self.remote_streams.lock().get(&torrent_id).cloned() {
                let source = if let Some(ref final_path) = remote.local_final_path {
                    if final_path.is_file()
                        && final_path.metadata().map(|m| m.len() > 0).unwrap_or(false)
                    {
                        thumbnails::ThumbnailSource::LocalFile(final_path.clone())
                    } else {
                        thumbnails::ThumbnailSource::HttpUrl(self.file_url(torrent_id, file_id))
                    }
                } else if remote.mux_done.load(Ordering::Acquire) {
                    if let Some(ref growing_path) = remote.local_growing_path {
                        if growing_path.is_file()
                            && growing_path
                                .metadata()
                                .map(|m| m.len() > 0)
                                .unwrap_or(false)
                        {
                            thumbnails::ThumbnailSource::LocalFile(growing_path.clone())
                        } else {
                            thumbnails::ThumbnailSource::HttpUrl(self.file_url(torrent_id, file_id))
                        }
                    } else {
                        thumbnails::ThumbnailSource::HttpUrl(self.file_url(torrent_id, file_id))
                    }
                } else {
                    thumbnails::ThumbnailSource::HttpUrl(self.file_url(torrent_id, file_id))
                };
                (remote.info_hash, source)
            } else {
                let hash = self.torrent_hash(torrent_id)?;
                if let Some(path) = self.downloads.file(&hash, file_id) {
                    (hash, thumbnails::ThumbnailSource::LocalFile(path))
                } else {
                    let _handle = self.torrent_handle(torrent_id)?;
                    (
                        hash,
                        thumbnails::ThumbnailSource::HttpUrl(self.file_url(torrent_id, file_id)),
                    )
                }
            }
        };

        self.thumbnails
            .get_or_extract(info_hash, file_id, source, time_sec)
            .await
    }

    pub async fn embedded_tracks(
        &self,
        torrent_id: usize,
        file_id: usize,
    ) -> Result<Vec<EmbeddedSubtitleInfo>> {
        Ok(self.probe_media(torrent_id, file_id).await?.subtitles)
    }

    async fn probe_media(&self, torrent_id: usize, file_id: usize) -> Result<MediaProbe> {
        if self.remote_streams.lock().contains_key(&torrent_id) {
            return Ok(MediaProbe {
                chapters: Vec::new(),
                subtitles: Vec::new(),
            });
        }
        let key = (self.torrent_hash(torrent_id)?, file_id);
        let slot = {
            let mut cache = self.media.lock();
            if cache.len() >= 256 && !cache.contains_key(&key) {
                cache.clear();
            }
            cache.entry(key).or_default().clone()
        };
        let media = slot
            .get_or_try_init(|| async {
                let url = self.file_url(torrent_id, file_id);
                let output = tokio::time::timeout(
                    Duration::from_secs(18),
                    tokio::process::Command::new("ffprobe")
                        .kill_on_drop(true)
                        .args([
                            "-v",
                            "error",
                            "-of",
                            "json",
                            "-show_chapters",
                            "-show_streams",
                            "-select_streams",
                            "s",
                            &url,
                        ])
                        .output(),
                )
                .await
                .context("Media metadata scan timed out")??;
                anyhow::ensure!(output.status.success(), "Could not read media metadata");
                MediaProbe::parse(&output.stdout)
            })
            .await?;
        Ok(media.clone())
    }

    pub async fn extract_embedded_subtitles(
        &self,
        torrent_id: usize,
        file_id: usize,
        requested_stream_idx: Option<usize>,
        strip_ass_tags: bool,
        http: &reqwest::Client,
        data_dir: &Path,
    ) -> Result<EmbeddedSubtitlesResponse> {
        let maybe_remote = self.remote_streams.lock().get(&torrent_id).cloned();
        if let Some(remote) = maybe_remote {
            let available_tracks: Vec<EmbeddedSubtitleInfo> = remote
                .subtitles
                .iter()
                .map(|s| EmbeddedSubtitleInfo {
                    stream_index: s.stream_index,
                    language: Some(s.language.clone()),
                    title: Some(s.title.clone()),
                    codec: if s.is_original_auto {
                        "youtube-orig".to_string()
                    } else if s.is_auto {
                        "youtube-auto".to_string()
                    } else {
                        "youtube".to_string()
                    },
                })
                .collect();

            let target_track = if let Some(idx) = requested_stream_idx {
                remote.subtitles.iter().find(|t| t.stream_index == idx)
            } else {
                remote.subtitles.first()
            };

            let loaded_track = if let Some(track) = target_track {
                if let Ok(vtt_text) = youtube::fetch_youtube_subtitle_vtt(
                    http,
                    data_dir,
                    &remote.video_id,
                    track,
                )
                .await
                {
                    let label = format!("YouTube: {} [{}]", track.title, track.language);
                    Some(parse_subtitle_content(
                        format!("yt-sub-{}", track.stream_index),
                        label,
                        Some(track.language.clone()),
                        "youtube.vtt",
                        &vtt_text,
                        strip_ass_tags,
                    ))
                } else {
                    None
                }
            } else {
                None
            };

            return Ok(EmbeddedSubtitlesResponse {
                available_tracks,
                loaded_track,
            });
        }

        let stream_url = self.file_url(torrent_id, file_id);
        let available_tracks = self.embedded_tracks(torrent_id, file_id).await?;

        let target_track = if let Some(idx) = requested_stream_idx {
            available_tracks.iter().find(|t| t.stream_index == idx)
        } else {
            available_tracks
                .iter()
                .find(|t| {
                    is_text_sub_codec(&t.codec)
                        && t.language
                            .as_deref()
                            .map(|l| matches!(l.to_ascii_lowercase().as_str(), "jpn" | "ja" | "jp"))
                            .unwrap_or(false)
                })
                .or_else(|| available_tracks.iter().find(|t| is_text_sub_codec(&t.codec)))
        };

        let loaded_track = if let Some(track_info) = target_track {
            let map_arg = format!("0:{}", track_info.stream_index);
            let subtitle_format = if matches!(track_info.codec.as_str(), "ass" | "ssa") {
                "ass"
            } else {
                "srt"
            };
            let extract_out = tokio::time::timeout(
                Duration::from_secs(25),
                tokio::process::Command::new("ffmpeg")
                    .kill_on_drop(true)
                    .args([
                        "-v",
                        "quiet",
                        "-i",
                        &stream_url,
                        "-map",
                        &map_arg,
                        "-f",
                        subtitle_format,
                        "pipe:1",
                    ])
                    .output(),
            )
            .await
            .context("ffmpeg timed out extracting embedded subtitle")?
            .context("failed running ffmpeg")?;

            if extract_out.status.success() {
                let text = String::from_utf8_lossy(&extract_out.stdout);
                let label = format!(
                    "Embedded: {} [{}]",
                    track_info.title.as_deref().unwrap_or("Subtitle"),
                    track_info.language.as_deref().unwrap_or("und")
                );
                Some(parse_subtitle_content(
                    format!("embedded-{}", track_info.stream_index),
                    label,
                    track_info.language.clone(),
                    &format!("embedded.{subtitle_format}"),
                    &text,
                    strip_ass_tags,
                ))
            } else {
                None
            }
        } else {
            None
        };

        Ok(EmbeddedSubtitlesResponse {
            available_tracks,
            loaded_track,
        })
    }
}

#[derive(Clone)]
struct MediaProbe {
    chapters: Vec<Chapter>,
    subtitles: Vec<EmbeddedSubtitleInfo>,
}

impl MediaProbe {
    fn parse(json: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        struct ProbeChapter {
            start_time: String,
            end_time: String,
            #[serde(default)]
            tags: BTreeMap<String, String>,
        }
        #[derive(Deserialize)]
        struct ProbeStream {
            index: usize,
            codec_name: Option<String>,
            #[serde(default)]
            tags: BTreeMap<String, String>,
        }
        #[derive(Deserialize)]
        struct Probe {
            #[serde(default)]
            chapters: Vec<ProbeChapter>,
            #[serde(default)]
            streams: Vec<ProbeStream>,
        }
        let parsed: Probe = serde_json::from_slice(json)?;
        let parse_ms = |raw: &str| {
            raw.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| (v * 1000.0).round() as u64)
        };
        let chapters = parsed
            .chapters
            .into_iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let start_ms = parse_ms(&entry.start_time)?;
                let end_ms = parse_ms(&entry.end_time)?;
                let title = metadata_tag(&entry.tags, "title")
                    .unwrap_or_else(|| format!("Chapter {}", i + 1));
                (start_ms < end_ms).then_some(Chapter {
                    start_ms,
                    end_ms,
                    title,
                })
            })
            .collect();
        let subtitles = parsed
            .streams
            .into_iter()
            .map(|entry| EmbeddedSubtitleInfo {
                stream_index: entry.index,
                language: metadata_tag(&entry.tags, "language"),
                title: metadata_tag(&entry.tags, "title")
                    .or_else(|| metadata_tag(&entry.tags, "name")),
                codec: entry.codec_name.unwrap_or_else(|| "unknown".into()),
            })
            .collect();
        Ok(Self {
            chapters,
            subtitles,
        })
    }
}

fn metadata_tag(tags: &BTreeMap<String, String>, name: &str) -> Option<String> {
    tags.iter()
        .find(|(key, value)| key.eq_ignore_ascii_case(name) && !value.is_empty())
        .map(|(_, value)| value.clone())
}

fn is_text_sub_codec(codec: &str) -> bool {
    !matches!(
        codec.to_ascii_lowercase().as_str(),
        "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub"
    )
}

fn build_stream_info(
    handle: &Arc<ManagedTorrent>,
    preferred_file_id: Option<usize>,
) -> Result<ActiveStreamInfo> {
    let mut files: Vec<StreamFileEntry> = handle.with_metadata(|m| {
        m.file_infos
            .iter()
            .enumerate()
            .filter(|(_, fi)| !fi.attrs.padding)
            .map(|(idx, fi)| {
                let name = fi.relative_filename.to_string_lossy().to_string();
                let lower = name.to_ascii_lowercase();
                let is_video = [
                    ".mkv", ".mp4", ".webm", ".m4v", ".avi", ".mov", ".ts",
                ]
                .iter()
                .any(|ext| lower.ends_with(ext));
                let is_subtitle = [".srt", ".ass", ".ssa", ".vtt"]
                    .iter()
                    .any(|ext| lower.ends_with(ext));
                StreamFileEntry {
                    file_id: idx,
                    name,
                    length: fi.len,
                    is_video,
                    is_subtitle,
                }
            })
            .collect()
    })?;

    miiru_shared::sort_stream_files_for_playback(&mut files);

    let selected_file_id = preferred_file_id
        .filter(|fid| files.iter().any(|f| f.file_id == *fid))
        .unwrap_or_else(|| miiru_shared::select_initial_video_file(&files));

    let stats = handle.stats();
    let download_speed_bps = stats
        .live
        .as_ref()
        .map(|l| l.download_speed.as_bytes())
        .unwrap_or(0);
    let connected_peers = stats
        .live
        .as_ref()
        .map(|l| l.snapshot.peer_stats.live as usize)
        .unwrap_or(0);

    Ok(ActiveStreamInfo {
        torrent_id: handle.id(),
        info_hash: handle.info_hash().as_string(),
        name: handle
            .name()
            .unwrap_or_else(|| handle.info_hash().as_string()),
        files,
        selected_file_id,
        download_speed_bps,
        uploaded_bytes: stats.uploaded_bytes,
        downloaded_bytes: stats.progress_bytes,
        connected_peers,
        stream_ready: true,
        state_label: stats.state.to_string(),
        duration_sec: None,
    })
}

fn video_mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("avi") => "video/x-msvideo",
        Some("mov") => "video/quicktime",
        Some("ts") => "video/mp2t",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_uri_and_local_paths() {
        let p1 = parse_local_file_path("file:///tmp/my%20video.mkv").unwrap();
        assert_eq!(p1, PathBuf::from("/tmp/my video.mkv"));

        let p2 = parse_local_file_path("/var/media/clip.mp4").unwrap();
        assert_eq!(p2, PathBuf::from("/var/media/clip.mp4"));

        assert_eq!(parse_local_file_path("magnet:?xt=urn:btih:1234"), None);
    }

    #[tokio::test]
    async fn serve_file_handles_range_requests() {
        let data = b"0123456789abcdef".to_vec();
        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=4-9"));
        let resp = StreamManager::serve_file(
            std::io::Cursor::new(data),
            16,
            "video/mp4",
            &headers,
        )
        .await
        .unwrap();
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(resp.headers().get(header::CONTENT_RANGE).unwrap(), "bytes 4-9/16");
    }
}
