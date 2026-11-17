pub mod storage;

use std::{
    io::SeekFrom,
    sync::{
        atomic::{AtomicU16, Ordering},
        Arc,
    },
    time::Duration,
};

use anyhow::{bail, Context, Result};
use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
};
use librqbit::{
    api::TorrentIdOrHash,
    storage::StorageFactoryExt,
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ManagedTorrent,
    Session, SessionOptions,
};
use miiru_shared::{
    subtitles::parse_subtitle_content, ActiveStreamInfo, EmbeddedSubtitleInfo,
    EmbeddedSubtitlesResponse, StreamFileEntry,
};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use storage::EphemeralStreamStorageFactory;

pub struct StreamManager {
    session: Arc<Session>,
    storage_factory: EphemeralStreamStorageFactory,
    server_port: AtomicU16,
}

impl StreamManager {
    pub async fn new(cache_mb: u64) -> Result<Self> {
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
        })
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
        build_stream_info(&handle, preferred_file_id)
    }

    pub fn get_status(&self, torrent_id: usize) -> Result<ActiveStreamInfo> {
        let handle = self
            .session
            .get(TorrentIdOrHash::Id(torrent_id))
            .context("torrent stream not found")?;
        build_stream_info(&handle, None)
    }

    pub async fn stop_stream(&self, torrent_id: usize) -> Result<()> {
        self.session
            .delete(TorrentIdOrHash::Id(torrent_id), false)
            .await
            .context("stopping torrent stream")?;
        Ok(())
    }

    pub async fn serve_http_range(
        &self,
        torrent_id: usize,
        file_id: usize,
        req_headers: &HeaderMap,
    ) -> Result<Response> {
        let handle = self
            .session
            .get(TorrentIdOrHash::Id(torrent_id))
            .context("torrent not found")?;

        if handle.is_paused() {
            let _ = self.session.unpause(&handle).await;
        }

        let mut file_stream = handle
            .clone()
            .stream(file_id)
            .await
            .context("opening torrent file stream")?;
        let total_len = file_stream.len();

        let mut out_headers = HeaderMap::new();
        out_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        out_headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        );

        let mime = guess_file_mime(&handle, file_id);
        if let Ok(val) = HeaderValue::from_str(mime) {
            out_headers.insert(header::CONTENT_TYPE, val);
        }

        let range = req_headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("bytes="))
            .and_then(|v| v.split_once('-'))
            .and_then(|(start, end)| {
                let start = if start.is_empty() {
                    return None;
                } else {
                    start.parse::<u64>().ok()?
                };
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

    pub async fn extract_embedded_subtitles(
        &self,
        torrent_id: usize,
        file_id: usize,
        requested_stream_idx: Option<usize>,
        strip_ass_tags: bool,
    ) -> Result<EmbeddedSubtitlesResponse> {
        let stream_url = self.file_url(torrent_id, file_id);

        let probe_out = tokio::time::timeout(
            Duration::from_secs(15),
            tokio::process::Command::new("ffprobe")
                .args([
                    "-v",
                    "quiet",
                    "-print_format",
                    "json",
                    "-show_streams",
                    "-select_streams",
                    "s",
                    &stream_url,
                ])
                .output(),
        )
        .await
        .context("ffprobe timed out probing torrent stream")?
        .context("failed running ffprobe")?;

        if !probe_out.status.success() {
            return Ok(EmbeddedSubtitlesResponse {
                available_tracks: Vec::new(),
                loaded_track: None,
            });
        }

        #[derive(Deserialize)]
        struct ProbeTags {
            language: Option<String>,
            title: Option<String>,
        }
        #[derive(Deserialize)]
        struct ProbeStream {
            index: usize,
            codec_name: Option<String>,
            tags: Option<ProbeTags>,
        }
        #[derive(Deserialize)]
        struct ProbeRoot {
            #[serde(default)]
            streams: Vec<ProbeStream>,
        }

        let parsed: ProbeRoot = serde_json::from_slice(&probe_out.stdout).unwrap_or(ProbeRoot {
            streams: Vec::new(),
        });

        let available_tracks: Vec<EmbeddedSubtitleInfo> = parsed
            .streams
            .into_iter()
            .map(|s| EmbeddedSubtitleInfo {
                stream_index: s.index,
                language: s.tags.as_ref().and_then(|t| t.language.clone()),
                title: s.tags.as_ref().and_then(|t| t.title.clone()),
                codec: s.codec_name.unwrap_or_else(|| "unknown".into()),
            })
            .collect();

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
            let extract_out = tokio::time::timeout(
                Duration::from_secs(25),
                tokio::process::Command::new("ffmpeg")
                    .args([
                        "-v",
                        "quiet",
                        "-i",
                        &stream_url,
                        "-map",
                        &map_arg,
                        "-f",
                        "srt",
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
                    "embedded.srt",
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
    let files: Vec<StreamFileEntry> = handle.with_metadata(|m| {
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

    let selected_file_id = preferred_file_id
        .filter(|fid| files.iter().any(|f| f.file_id == *fid))
        .or_else(|| {
            files
                .iter()
                .filter(|f| f.is_video)
                .max_by_key(|f| f.length)
                .map(|f| f.file_id)
        })
        .or_else(|| files.first().map(|f| f.file_id))
        .unwrap_or(0);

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
    })
}

fn guess_file_mime(handle: &Arc<ManagedTorrent>, file_id: usize) -> &'static str {
    let ext = handle
        .with_metadata(|m| {
            m.file_infos
                .get(file_id)
                .and_then(|fi| fi.relative_filename.extension())
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
        })
        .ok()
        .flatten();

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
