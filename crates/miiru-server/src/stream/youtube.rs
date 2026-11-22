use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

const YT_DLP_LINUX_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct YoutubeSubtitleTrack {
    pub stream_index: usize,
    pub language: String,
    pub title: String,
    pub is_auto: bool,
    pub is_original_auto: bool,
    pub vtt_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedYoutubeMeta {
    pub title: String,
    pub duration_sec: Option<f64>,
    pub subtitles: Vec<YoutubeSubtitleTrack>,
}

#[derive(Debug, Clone)]
pub struct ResolvedYoutubeStream {
    pub video_id: String,
    pub title: String,
    pub stream_url: String,
    pub content_length: Option<u64>,
    pub mime_type: String,
    pub file_ext: String,
    pub http_headers: Vec<(String, String)>,
    pub local_growing_path: Option<PathBuf>,
    pub local_final_path: Option<PathBuf>,
    pub mux_done: Arc<AtomicBool>,
    pub duration_sec: Option<f64>,
    pub subtitles: Vec<YoutubeSubtitleTrack>,
}

/// Extract the 11-character video ID from a YouTube URL (`watch`, `youtu.be`, `shorts`, `live`, `embed`)
/// or an internal `yt-<id>` / `local-hash:yt-<id>` identifier.
pub fn extract_youtube_video_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(id) = trimmed
        .strip_prefix("local-hash:yt-")
        .or_else(|| trimmed.strip_prefix("yt-"))
    {
        let clean = id.trim();
        if is_valid_video_id(clean) {
            return Some(clean.to_string());
        }
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);

    let candidate = if host == "youtu.be" {
        parsed.path_segments()?.next()?.to_string()
    } else if matches!(
        host,
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com"
    ) {
        let mut segments = parsed.path_segments()?;
        match segments.next() {
            Some("watch") => parsed
                .query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())?,
            Some("shorts" | "live" | "embed" | "v") => segments.next()?.to_string(),
            _ => return None,
        }
    } else {
        return None
    };

    let clean = candidate.trim();
    if is_valid_video_id(clean) {
        Some(clean.to_string())
    } else {
        None
    }
}

#[cfg(test)]
pub fn is_youtube_url(raw: &str) -> bool {
    extract_youtube_video_id(raw).is_some()
}

fn is_valid_video_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn cached_local_youtube_path(data_dir: &Path, video_id: &str) -> Option<(PathBuf, String)> {
    let yt_dir = data_dir.join("youtube");
    let cached_mp4 = yt_dir.join(format!("{video_id}.mp4"));
    let title_path = yt_dir.join(format!("{video_id}.title.txt"));
    if cached_mp4.is_file() && cached_mp4.metadata().is_ok_and(|m| m.len() > 0) {
        let title = std::fs::read_to_string(&title_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("YouTube ({video_id})"));
        Some((cached_mp4, title))
    } else {
        None
    }
}

async fn resolve_yt_dlp_binary(http: &reqwest::Client, data_dir: &Path) -> Result<PathBuf> {
    for candidate in ["yt-dlp", "/usr/local/bin/yt-dlp", "/usr/bin/yt-dlp"] {
        if let Ok(out) = tokio::process::Command::new(candidate)
            .arg("--version")
            .output()
            .await
        {
            if out.status.success() {
                return Ok(PathBuf::from(candidate));
            }
        }
    }

    let managed = data_dir.join("yt-dlp");
    if managed.is_file() {
        return Ok(managed);
    }

    tokio::fs::create_dir_all(data_dir)
        .await
        .context("creating data dir for yt-dlp")?;
    let resp = http
        .get(YT_DLP_LINUX_URL)
        .send()
        .await
        .context("downloading yt-dlp release binary")?
        .error_for_status()
        .context("yt-dlp download returned HTTP error")?;
    let bytes = resp.bytes().await.context("reading yt-dlp binary bytes")?;
    let tmp = data_dir.join("yt-dlp.tmp");
    tokio::fs::write(&tmp, &bytes).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&tmp, perms)?;
    }
    tokio::fs::rename(&tmp, &managed).await?;
    Ok(managed)
}

#[cfg(test)]
fn parse_innertube_response(video_id: &str, body: &Value) -> Option<ResolvedYoutubeStream> {
    let status = body
        .pointer("/playabilityStatus/status")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !status.is_empty() && status != "OK" {
        return None;
    }

    let title = body
        .pointer("/videoDetails/title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("YouTube ({video_id})"));

    let formats = body
        .pointer("/streamingData/formats")
        .and_then(|v| v.as_array())?;

    let mut candidates: Vec<(u64, &Value)> = formats
        .iter()
        .filter_map(|fmt| {
            let url = fmt.get("url").and_then(|v| v.as_str())?;
            if url.trim().is_empty() {
                return None;
            }
            let mime = fmt.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
            let is_mp4 = mime.contains("video/mp4");
            let height = fmt.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
            let score = (if is_mp4 { 10_000 } else { 0 }) + height;
            Some((score, fmt))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let best = candidates.first()?.1;

    let stream_url = best.get("url")?.as_str()?.to_string();
    let mime_raw = best
        .get("mimeType")
        .and_then(|v| v.as_str())
        .unwrap_or("video/mp4");
    let mime_type = mime_raw
        .split(';')
        .next()
        .unwrap_or("video/mp4")
        .trim()
        .to_string();
    let file_ext = if mime_type.contains("webm") {
        "webm"
    } else {
        "mp4"
    }
    .to_string();
    let content_length = best
        .get("contentLength")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| best.get("contentLength").and_then(|v| v.as_u64()));

    Some(ResolvedYoutubeStream {
        video_id: video_id.to_string(),
        title,
        stream_url,
        content_length,
        mime_type,
        file_ext,
        http_headers: vec![(
            "User-Agent".to_string(),
            "com.google.android.youtube/19.29.37 (Linux; U; Android 14) gzip".to_string(),
        )],
        local_growing_path: None,
        local_final_path: None,
        mux_done: Arc::new(AtomicBool::new(false)),
        duration_sec: None,
        subtitles: Vec::new(),
    })
}

pub fn extract_youtube_subtitles(root: &Value) -> Vec<YoutubeSubtitleTrack> {
    let mut tracks: Vec<YoutubeSubtitleTrack> = Vec::new();

    // 1. Creator-uploaded manual subtitles
    if let Some(sub_obj) = root.get("subtitles").and_then(|v| v.as_object()) {
        for (lang_key, entries_val) in sub_obj {
            if lang_key.eq_ignore_ascii_case("live_chat") {
                continue;
            }
            let Some(entries) = entries_val.as_array() else {
                continue;
            };
            let Some(vtt_entry) = entries
                .iter()
                .find(|e| e.get("ext").and_then(|x| x.as_str()) == Some("vtt"))
                .or_else(|| {
                    entries
                        .iter()
                        .find(|e| e.get("ext").and_then(|x| x.as_str()) == Some("srt"))
                })
            else {
                continue;
            };
            let Some(url) = vtt_entry
                .get("url")
                .and_then(|u| u.as_str())
                .map(str::trim)
                .filter(|u| u.starts_with("http"))
            else {
                continue;
            };
            let name = vtt_entry
                .get("name")
                .and_then(|n| n.as_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or(lang_key.as_str());
            tracks.push(YoutubeSubtitleTrack {
                stream_index: 0,
                language: lang_key.clone(),
                title: name.to_string(),
                is_auto: false,
                is_original_auto: false,
                vtt_url: url.to_string(),
            });
        }
    }

    // 2. Automatic captions (original ASR + core study/translation languages)
    if let Some(auto_obj) = root.get("automatic_captions").and_then(|v| v.as_object()) {
        for (lang_key, entries_val) in auto_obj {
            if lang_key.eq_ignore_ascii_case("live_chat") {
                continue;
            }
            // If `{lang}-orig` exists in `automatic_captions`, skip the duplicate non-`-orig` key
            // unless `{lang}` is an explicit translation target with `tlang=`.
            let has_orig_sibling = !lang_key.ends_with("-orig")
                && auto_obj.contains_key(&format!("{lang_key}-orig"));

            let Some(entries) = entries_val.as_array() else {
                continue;
            };
            let Some(vtt_entry) = entries
                .iter()
                .find(|e| e.get("ext").and_then(|x| x.as_str()) == Some("vtt"))
            else {
                continue;
            };
            let Some(url) = vtt_entry
                .get("url")
                .and_then(|u| u.as_str())
                .map(str::trim)
                .filter(|u| u.starts_with("http"))
            else {
                continue;
            };

            let is_translated = url.contains("tlang=");
            let is_original_auto = lang_key.ends_with("-orig") || !is_translated;
            if has_orig_sibling && is_original_auto {
                continue;
            }

            let is_core_lang = matches!(
                lang_key.as_str(),
                "ja" | "en" | "ru" | "zh-Hans" | "zh-Hant" | "zh" | "ko" | "es" | "de" | "fr" | "uk"
            );
            if !is_original_auto && !is_core_lang {
                continue;
            }

            let raw_name = vtt_entry
                .get("name")
                .and_then(|n| n.as_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or(lang_key.as_str());
            let title = if is_original_auto {
                if raw_name.contains("Original") {
                    format!("{raw_name} · Auto")
                } else {
                    format!("{raw_name} (Original · Auto)")
                }
            } else {
                format!("{raw_name} (Auto-translated)")
            };
            tracks.push(YoutubeSubtitleTrack {
                stream_index: 0,
                language: lang_key.clone(),
                title,
                is_auto: true,
                is_original_auto,
                vtt_url: url.to_string(),
            });
        }
    }

    let rank = |t: &YoutubeSubtitleTrack| -> (u8, String) {
        let lang_lc = t.language.to_ascii_lowercase();
        let is_ja = lang_lc == "ja" || lang_lc.starts_with("ja-") || lang_lc == "jpn";
        let is_en = lang_lc == "en" || lang_lc.starts_with("en-");
        let is_ru = lang_lc == "ru" || lang_lc.starts_with("ru-");
        let tier = if !t.is_auto && is_ja {
            0
        } else if t.is_original_auto && is_ja {
            1
        } else if !t.is_auto {
            2
        } else if t.is_original_auto {
            3
        } else if is_ja {
            4
        } else if is_en {
            5
        } else if is_ru {
            6
        } else {
            7
        };
        (tier, t.language.clone())
    };

    tracks.sort_by_key(rank);
    for (idx, track) in tracks.iter_mut().enumerate() {
        track.stream_index = idx;
    }
    tracks
}

#[derive(Clone)]
struct DashTrackSource {
    url: String,
    filesize: u64,
    headers: Vec<(String, String)>,
}

fn extract_headers(fmt: &Value, root: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let obj = fmt
        .get("http_headers")
        .or_else(|| root.get("http_headers"))
        .and_then(|x| x.as_object());
    if let Some(obj) = obj {
        for (k, val) in obj {
            if let Some(s) = val.as_str() {
                out.push((k.clone(), s.to_string()));
            }
        }
    }
    out
}

fn format_filesize(fmt: &Value) -> Option<u64> {
    fmt.get("filesize")
        .and_then(|x| x.as_u64())
        .or_else(|| fmt.get("filesize_approx").and_then(|x| x.as_u64()))
        .or_else(|| {
            let url = fmt.get("url")?.as_str()?;
            let parsed = url::Url::parse(url).ok()?;
            parsed
                .query_pairs()
                .find(|(k, _)| k == "clen")
                .and_then(|(_, v)| v.parse::<u64>().ok())
        })
}

fn select_dash_video_and_audio(root: &Value) -> Option<(DashTrackSource, DashTrackSource)> {
    let formats = root.get("formats")?.as_array()?;

    // Pick best H.264 MP4 video stream (`avc1`, `https`, <= 720p preferred so muxing is fast and universal).
    let mut video_candidates: Vec<(i64, &Value)> = formats
        .iter()
        .filter_map(|fmt| {
            let url = fmt.get("url")?.as_str()?.trim();
            if !url.starts_with("http") {
                return None;
            }
            let proto = fmt.get("protocol").and_then(|x| x.as_str()).unwrap_or("");
            if proto.contains("m3u8") || proto == "mhtml" {
                return None;
            }
            let vcodec = fmt.get("vcodec").and_then(|x| x.as_str()).unwrap_or("none");
            if !vcodec.starts_with("avc1") {
                return None;
            }
            let _size = format_filesize(fmt)?;
            let height = fmt.get("height").and_then(|x| x.as_i64()).unwrap_or(0);
            let fps = fmt.get("fps").and_then(|x| x.as_f64()).unwrap_or(30.0);
            // Prefer 720p or 480p (30fps slightly preferred over 60fps for smaller download size).
            let res_score = if height <= 720 {
                height * 100
            } else {
                72000 - (height - 720) * 10
            };
            let fps_bonus = if fps <= 35.0 { 50 } else { 0 };
            Some((res_score + fps_bonus, fmt))
        })
        .collect();
    video_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let best_video = video_candidates.first()?.1;

    // Pick best M4A AAC audio stream (`mp4a`, `https`, preferring original/default language over auto-dubbed).
    let mut audio_candidates: Vec<(i64, &Value)> = formats
        .iter()
        .filter_map(|fmt| {
            let url = fmt.get("url")?.as_str()?.trim();
            if !url.starts_with("http") {
                return None;
            }
            let proto = fmt.get("protocol").and_then(|x| x.as_str()).unwrap_or("");
            if proto.contains("m3u8") || proto == "mhtml" {
                return None;
            }
            let acodec = fmt.get("acodec").and_then(|x| x.as_str()).unwrap_or("none");
            let vcodec = fmt.get("vcodec").and_then(|x| x.as_str()).unwrap_or("none");
            if !acodec.starts_with("mp4a") || vcodec != "none" {
                return None;
            }
            let _size = format_filesize(fmt)?;
            let note = fmt
                .get("format_note")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let lang_pref = fmt
                .get("language_preference")
                .and_then(|x| x.as_i64())
                .unwrap_or(0);
            let abr = fmt.get("abr").and_then(|x| x.as_f64()).unwrap_or(128.0) as i64;
            let orig_bonus = if note.contains("original") {
                50_000
            } else if note.contains("default") {
                25_000
            } else if note.contains("dubbed") {
                -25_000
            } else {
                0
            };
            Some((orig_bonus + lang_pref * 1000 + abr, fmt))
        })
        .collect();
    audio_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let best_audio = audio_candidates.first()?.1;

    Some((
        DashTrackSource {
            url: best_video.get("url")?.as_str()?.to_string(),
            filesize: format_filesize(best_video)?,
            headers: extract_headers(best_video, root),
        },
        DashTrackSource {
            url: best_audio.get("url")?.as_str()?.to_string(),
            filesize: format_filesize(best_audio)?,
            headers: extract_headers(best_audio, root),
        },
    ))
}

async fn pump_dash_track_to_fifo(
    http: reqwest::Client,
    track: DashTrackSource,
    fifo_path: PathBuf,
    cancel: Arc<AtomicBool>,
) -> Result<()> {
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .open(&fifo_path)
        .await
        .with_context(|| format!("opening FIFO {}", fifo_path.display()))?;

    let mut pos: u64 = 0;
    let mut first = true;
    while pos < track.filesize && !cancel.load(Ordering::Relaxed) {
        let chunk_size: u64 = if first {
            1024 * 1024 // 1 MiB first chunk for sub-second startup
        } else {
            4 * 1024 * 1024 // 4 MiB subsequent chunks
        };
        first = false;
        let end = (pos + chunk_size - 1).min(track.filesize - 1);
        let sep = if track.url.contains('?') { '&' } else { '?' };
        let range_url = format!("{}{sep}range={pos}-{end}", track.url);

        let mut bytes_opt = None;
        for _attempt in 0..3 {
            let mut req = http.get(&range_url);
            for (k, v) in &track.headers {
                req = req.header(k.as_str(), v.as_str());
            }
            if let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(12), req.send()).await {
                if resp.status().is_success() {
                    if let Ok(b) = resp.bytes().await {
                        bytes_opt = Some(b);
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }

        let bytes = bytes_opt.context("failed downloading YouTube DASH range chunk")?;
        if bytes.is_empty() {
            break;
        }
        if file.write_all(&bytes).await.is_err() {
            break;
        }
        pos = end + 1;
    }
    let _ = file.flush().await;
    Ok(())
}

fn is_vtt_url_fresh(vtt_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(vtt_url) else {
        return false;
    };
    let Some(exp) = parsed
        .query_pairs()
        .find(|(k, _)| k == "expire")
        .and_then(|(_, v)| v.parse::<u64>().ok())
    else {
        return true;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    exp > now.saturating_add(120)
}

async fn fetch_yt_dlp_json(
    http: &reqwest::Client,
    data_dir: &Path,
    video_id: &str,
) -> Result<(Value, CachedYoutubeMeta)> {
    let ytdlp = resolve_yt_dlp_binary(http, data_dir).await?;
    let canonical_url = format!("https://www.youtube.com/watch?v={video_id}");
    let out = tokio::process::Command::new(&ytdlp)
        .args([
            "--no-playlist",
            "--no-warnings",
            "--dump-single-json",
            &canonical_url,
        ])
        .output()
        .await
        .context("running yt-dlp to resolve YouTube stream")?;

    ensure!(
        out.status.success(),
        "Failed resolving YouTube video: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );

    let parsed: Value =
        serde_json::from_slice(&out.stdout).context("parsing yt-dlp stream metadata JSON")?;

    let title = parsed
        .get("title")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("YouTube ({video_id})"));

    let duration_sec = parsed
        .get("duration")
        .and_then(|x| x.as_f64())
        .filter(|d| d.is_finite() && *d > 0.0);

    let subtitles = extract_youtube_subtitles(&parsed);
    let meta = CachedYoutubeMeta {
        title: title.clone(),
        duration_sec,
        subtitles,
    };

    let yt_dir = data_dir.join("youtube");
    let _ = tokio::fs::create_dir_all(&yt_dir).await;
    let _ = tokio::fs::write(yt_dir.join(format!("{video_id}.title.txt")), &title).await;
    if let Ok(meta_json) = serde_json::to_vec(&meta) {
        let _ = tokio::fs::write(yt_dir.join(format!("{video_id}.meta.json")), meta_json).await;
    }

    Ok((parsed, meta))
}

pub async fn fetch_youtube_subtitle_vtt(
    http: &reqwest::Client,
    data_dir: &Path,
    video_id: &str,
    track: &YoutubeSubtitleTrack,
) -> Result<String> {
    let yt_dir = data_dir.join("youtube");
    let _ = tokio::fs::create_dir_all(&yt_dir).await;
    let safe_lang: String = track
        .language
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let kind_tag = if track.is_auto { "auto" } else { "manual" };
    let cache_path = yt_dir.join(format!("{video_id}.sub_{safe_lang}_{kind_tag}.vtt"));

    if let Ok(cached) = tokio::fs::read_to_string(&cache_path).await {
        if cached.contains("-->") {
            return Ok(cached);
        }
    }

    let mut target_url = track.vtt_url.clone();
    if !is_vtt_url_fresh(&target_url) {
        if let Ok((_, fresh_meta)) = fetch_yt_dlp_json(http, data_dir, video_id).await {
            if let Some(fresh_track) = fresh_meta
                .subtitles
                .iter()
                .find(|t| t.language == track.language && t.is_auto == track.is_auto)
            {
                target_url = fresh_track.vtt_url.clone();
            }
        }
    }

    let resp = http
        .get(&target_url)
        .send()
        .await
        .context("downloading YouTube VTT subtitle track")?;

    let vtt_text = if resp.status().is_success() {
        resp.text().await.context("reading YouTube VTT subtitle text")?
    } else {
        let (_, fresh_meta) = fetch_yt_dlp_json(http, data_dir, video_id).await?;
        let fresh_track = fresh_meta
            .subtitles
            .iter()
            .find(|t| t.language == track.language && t.is_auto == track.is_auto)
            .context("YouTube subtitle track no longer available")?;
        http.get(&fresh_track.vtt_url)
            .send()
            .await
            .context("retrying YouTube VTT subtitle download")?
            .error_for_status()
            .context("YouTube VTT subtitle request returned HTTP error")?
            .text()
            .await
            .context("reading YouTube VTT subtitle text")?
    };

    if vtt_text.contains("-->") {
        let _ = tokio::fs::write(&cache_path, &vtt_text).await;
    }
    Ok(vtt_text)
}

/// Resolves and launches a fast range-unthrottled YouTube stream muxer.
pub async fn resolve_youtube_stream(
    http: &reqwest::Client,
    data_dir: &Path,
    url: &str,
) -> Result<ResolvedYoutubeStream> {
    let video_id = extract_youtube_video_id(url).context("Invalid YouTube link")?;
    let yt_dir = data_dir.join("youtube");
    let meta_path = yt_dir.join(format!("{video_id}.meta.json"));

    if let Some((cached_mp4, fallback_title)) = cached_local_youtube_path(data_dir, &video_id) {
        let len = cached_mp4.metadata().ok().map(|m| m.len());
        let cached_meta = tokio::fs::read(&meta_path)
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CachedYoutubeMeta>(&bytes).ok());

        let meta = match cached_meta {
            Some(m) => m,
            None => match fetch_yt_dlp_json(http, data_dir, &video_id).await {
                Ok((_, m)) => m,
                Err(_) => CachedYoutubeMeta {
                    title: fallback_title,
                    duration_sec: None,
                    subtitles: Vec::new(),
                },
            },
        };

        return Ok(ResolvedYoutubeStream {
            video_id,
            title: meta.title,
            stream_url: String::new(),
            content_length: len,
            mime_type: "video/mp4".to_string(),
            file_ext: "mp4".to_string(),
            http_headers: Vec::new(),
            local_growing_path: Some(cached_mp4.clone()),
            local_final_path: Some(cached_mp4),
            mux_done: Arc::new(AtomicBool::new(true)),
            duration_sec: meta.duration_sec,
            subtitles: meta.subtitles,
        });
    }

    let (parsed, meta) = fetch_yt_dlp_json(http, data_dir, &video_id).await?;
    let title = meta.title;
    let duration_sec = meta.duration_sec;
    let subtitles = meta.subtitles;

    let (video_track, audio_track) = select_dash_video_and_audio(&parsed)
        .context("Could not find compatible H.264/AAC streams for this YouTube video")?;

    tokio::fs::create_dir_all(&yt_dir)
        .await
        .context("creating youtube cache directory")?;

    let growing_path = yt_dir.join(format!("{video_id}.growing.mp4"));
    let final_path = yt_dir.join(format!("{video_id}.mp4"));
    let v_fifo = yt_dir.join(format!("{video_id}_v.fifo"));
    let a_fifo = yt_dir.join(format!("{video_id}_a.fifo"));

    let _ = tokio::fs::remove_file(&growing_path).await;
    let _ = tokio::fs::remove_file(&v_fifo).await;
    let _ = tokio::fs::remove_file(&a_fifo).await;

    let mk1 = tokio::process::Command::new("mkfifo")
        .arg(&v_fifo)
        .status()
        .await
        .context("creating video FIFO")?;
    let mk2 = tokio::process::Command::new("mkfifo")
        .arg(&a_fifo)
        .status()
        .await
        .context("creating audio FIFO")?;
    ensure!(mk1.success() && mk2.success(), "mkfifo failed");

    let mux_done = Arc::new(AtomicBool::new(false));
    let cancel_pump = Arc::new(AtomicBool::new(false));

    let mut ffmpeg_child = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .args([
            "-y",
            "-v",
            "error",
            "-i",
            v_fifo.to_str().unwrap(),
            "-i",
            a_fifo.to_str().unwrap(),
            "-c",
            "copy",
            "-f",
            "mp4",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
            growing_path.to_str().unwrap(),
        ])
        .spawn()
        .context("spawning ffmpeg for YouTube DASH muxing")?;

    let http_v = http.clone();
    let v_fifo_task = v_fifo.clone();
    let cancel_v = cancel_pump.clone();
    tokio::spawn(async move {
        let _ = pump_dash_track_to_fifo(http_v, video_track, v_fifo_task, cancel_v).await;
    });

    let http_a = http.clone();
    let a_fifo_task = a_fifo.clone();
    let cancel_a = cancel_pump.clone();
    tokio::spawn(async move {
        let _ = pump_dash_track_to_fifo(http_a, audio_track, a_fifo_task, cancel_a).await;
    });

    let growing_bg = growing_path.clone();
    let final_bg = final_path.clone();
    let mux_done_bg = mux_done.clone();
    let cancel_bg = cancel_pump.clone();
    tokio::spawn(async move {
        let status = ffmpeg_child.wait().await;
        cancel_bg.store(true, Ordering::Relaxed);
        let _ = tokio::fs::remove_file(&v_fifo).await;
        let _ = tokio::fs::remove_file(&a_fifo).await;
        if status.is_ok_and(|s| s.success())
            && growing_bg.metadata().is_ok_and(|m| m.len() > 65_536)
        {
            let _ = tokio::fs::copy(&growing_bg, &final_bg).await;
        }
        mux_done_bg.store(true, Ordering::Release);
    });

    // Wait until at least 256 KB of muxed fMP4 header + initial keyframes are on disk (~0.8s).
    let start_wait = std::time::Instant::now();
    while start_wait.elapsed() < Duration::from_secs(12) {
        if growing_path.metadata().is_ok_and(|m| m.len() >= 262_144) {
            break;
        }
        if mux_done.load(Ordering::Acquire) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    ensure!(
        growing_path.metadata().is_ok_and(|m| m.len() > 0),
        "Failed initializing YouTube video stream"
    );

    Ok(ResolvedYoutubeStream {
        video_id,
        title,
        stream_url: String::new(),
        content_length: None,
        mime_type: "video/mp4".to_string(),
        file_ext: "mp4".to_string(),
        http_headers: Vec::new(),
        local_growing_path: Some(growing_path),
        local_final_path: Some(final_path),
        mux_done,
        duration_sec,
        subtitles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_youtube_video_ids_and_rejects_other_links() {
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_video_id("https://youtu.be/abcDEF12_34?t=90").as_deref(),
            Some("abcDEF12_34")
        );
        assert_eq!(
            extract_youtube_video_id("https://youtube.com/shorts/xyz12345678").as_deref(),
            Some("xyz12345678")
        );
        assert_eq!(
            extract_youtube_video_id("yt-OJw82ITm7zg").as_deref(),
            Some("OJw82ITm7zg")
        );
        assert!(!is_youtube_url(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
        ));
        assert!(!is_youtube_url("https://example.org/video.mp4"));
    }

    #[test]
    fn extracts_and_prioritizes_youtube_subtitles() {
        let json = json!({
            "subtitles": {
                "en": [
                    { "ext": "vtt", "url": "https://www.youtube.com/api/timedtext?lang=en&fmt=vtt", "name": "English" }
                ]
            },
            "automatic_captions": {
                "ru-orig": [
                    { "ext": "vtt", "url": "https://www.youtube.com/api/timedtext?lang=ru&fmt=vtt", "name": "Russian (Original)" }
                ],
                "ru": [
                    { "ext": "vtt", "url": "https://www.youtube.com/api/timedtext?lang=ru&fmt=vtt", "name": "Russian" }
                ],
                "ja": [
                    { "ext": "vtt", "url": "https://www.youtube.com/api/timedtext?lang=ru&tlang=ja&fmt=vtt", "name": "Japanese" }
                ],
                "af": [
                    { "ext": "vtt", "url": "https://www.youtube.com/api/timedtext?lang=ru&tlang=af&fmt=vtt", "name": "Afrikaans" }
                ]
            }
        });
        let tracks = extract_youtube_subtitles(&json);
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0].language, "en");
        assert!(!tracks[0].is_auto);
        assert_eq!(tracks[1].language, "ru-orig");
        assert!(tracks[1].is_original_auto);
        assert_eq!(tracks[2].language, "ja");
        assert!(tracks[2].is_auto);
    }

    #[test]
    fn parses_innertube_progressive_mp4_format() {
        let json = json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "title": "Sample Learning Video" },
            "streamingData": {
                "formats": [
                    {
                        "itag": 18,
                        "url": "https://cdn.example.invalid/video-360.mp4",
                        "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                        "height": 360,
                        "contentLength": "123456"
                    },
                    {
                        "itag": 22,
                        "url": "https://cdn.example.invalid/video-720.mp4",
                        "mimeType": "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
                        "height": 720,
                        "contentLength": "654321"
                    }
                ]
            }
        });
        let parsed = parse_innertube_response("abc123def45", &json).unwrap();
        assert_eq!(parsed.title, "Sample Learning Video");
        assert_eq!(
            parsed.stream_url,
            "https://cdn.example.invalid/video-720.mp4"
        );
        assert_eq!(parsed.mime_type, "video/mp4");
        assert_eq!(parsed.file_ext, "mp4");
        assert_eq!(parsed.content_length, Some(654321));
    }
}
