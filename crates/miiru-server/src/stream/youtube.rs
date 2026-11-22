use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

const YT_DLP_LINUX_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";

#[derive(Debug, Clone)]
pub struct ResolvedYoutubeStream {
    pub video_id: String,
    pub title: String,
    pub stream_url: String,
    pub content_length: Option<u64>,
    pub mime_type: String,
    pub file_ext: String,
    pub http_headers: Vec<(String, String)>,
}

/// Extract the 11-character video ID from a YouTube URL (`watch`, `youtu.be`, `shorts`, `live`, `embed`).
pub fn extract_youtube_video_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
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
        return None;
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

const ANDROID_VR_USER_AGENT: &str =
    "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const ANDROID_USER_AGENT: &str =
    "com.google.android.youtube/19.29.37 (Linux; U; Android 14) gzip";

#[cfg(test)]
fn parse_innertube_response(video_id: &str, body: &Value) -> Option<ResolvedYoutubeStream> {
    parse_innertube_response_with_ua(video_id, body, ANDROID_VR_USER_AGENT)
}

fn parse_innertube_response_with_ua(
    video_id: &str,
    body: &Value,
    user_agent: &str,
) -> Option<ResolvedYoutubeStream> {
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

    // Prefer progressive MP4 with audio+video (highest height/bitrate first).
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
        http_headers: vec![("User-Agent".to_string(), user_agent.to_string())],
    })
}

async fn resolve_via_innertube(
    http: &reqwest::Client,
    video_id: &str,
) -> Option<ResolvedYoutubeStream> {
    let clients = [
        (
            "28",
            "1.60.19",
            ANDROID_VR_USER_AGENT,
            json!({
                "context": {
                    "client": {
                        "clientName": "ANDROID_VR",
                        "clientVersion": "1.60.19",
                        "deviceMake": "Oculus",
                        "deviceModel": "Quest 3",
                        "osName": "Android",
                        "osVersion": "12L",
                        "androidSdkVersion": 32,
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            }),
        ),
        (
            "3",
            "19.29.37",
            ANDROID_USER_AGENT,
            json!({
                "context": {
                    "client": {
                        "clientName": "ANDROID",
                        "clientVersion": "19.29.37",
                        "androidSdkVersion": 34,
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true
            }),
        ),
    ];

    for (client_id, client_version, user_agent, payload) in clients {
        let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_secs(6),
            http.post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
                .header("User-Agent", user_agent)
                .header("X-YouTube-Client-Name", client_id)
                .header("X-YouTube-Client-Version", client_version)
                .json(&payload)
                .send(),
        )
        .await
        else {
            continue;
        };

        if !resp.status().is_success() {
            continue;
        }
        let Ok(body) = resp.json::<Value>().await else {
            continue;
        };
        if let Some(resolved) = parse_innertube_response_with_ua(video_id, &body, user_agent) {
            return Some(resolved);
        }
    }
    None
}

fn is_direct_progressive_format(fmt: &Value) -> bool {
    let Some(url) = fmt.get("url").and_then(|x| x.as_str()).map(str::trim) else {
        return false;
    };
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return false;
    }
    let protocol = fmt.get("protocol").and_then(|x| x.as_str()).unwrap_or("");
    if protocol.contains("m3u8") || protocol.contains("dash") || protocol == "mhtml" {
        return false;
    }
    let vcodec = fmt.get("vcodec").and_then(|x| x.as_str()).unwrap_or("none");
    let acodec = fmt.get("acodec").and_then(|x| x.as_str()).unwrap_or("none");
    vcodec != "none" && acodec != "none"
}

fn parse_yt_dlp_json(video_id: &str, v: &Value) -> Result<ResolvedYoutubeStream> {
    let title = v
        .get("title")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("YouTube ({video_id})"));

    // Prefer top-level `url` if yt-dlp selected a direct progressive format, otherwise search `formats`.
    let selected_fmt: &Value = if v
        .get("url")
        .and_then(|x| x.as_str())
        .is_some_and(|u| !u.trim().is_empty() && !u.contains(".m3u8"))
        && v.get("protocol")
            .and_then(|x| x.as_str())
            .is_none_or(|p| !p.contains("m3u8"))
    {
        v
    } else if let Some(formats) = v.get("formats").and_then(|x| x.as_array()) {
        let mut candidates: Vec<(u64, &Value)> = formats
            .iter()
            .filter(|fmt| is_direct_progressive_format(fmt))
            .map(|fmt| {
                let ext = fmt.get("ext").and_then(|x| x.as_str()).unwrap_or("");
                let height = fmt.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
                let score = (if ext == "mp4" { 10_000 } else { 0 }) + height;
                (score, fmt)
            })
            .collect();
        candidates.sort_by(|a, b| b.0.cmp(&a.0));
        candidates
            .first()
            .map(|(_, fmt)| *fmt)
            .context("yt-dlp did not return any progressive HTTP stream format")?
    } else {
        v
    };

    let stream_url = selected_fmt
        .get("url")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("yt-dlp did not return a direct progressive stream URL")?
        .to_string();

    let file_ext = selected_fmt
        .get("ext")
        .or_else(|| v.get("ext"))
        .and_then(|x| x.as_str())
        .unwrap_or("mp4")
        .to_string();
    let mime_type = match file_ext.as_str() {
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        _ => "video/mp4",
    }
    .to_string();

    let content_length = selected_fmt
        .get("filesize")
        .and_then(|x| x.as_u64())
        .or_else(|| selected_fmt.get("filesize_approx").and_then(|x| x.as_u64()));

    let mut http_headers = Vec::new();
    let headers_obj = selected_fmt
        .get("http_headers")
        .or_else(|| v.get("http_headers"))
        .and_then(|x| x.as_object());
    if let Some(obj) = headers_obj {
        for (k, val) in obj {
            if let Some(s) = val.as_str() {
                http_headers.push((k.clone(), s.to_string()));
            }
        }
    }

    Ok(ResolvedYoutubeStream {
        video_id: video_id.to_string(),
        title,
        stream_url,
        content_length,
        mime_type,
        file_ext,
        http_headers,
    })
}

/// Resolves a direct playable YouTube video stream URL rapidly (without waiting for a full file download).
pub async fn resolve_youtube_stream(
    http: &reqwest::Client,
    data_dir: &Path,
    url: &str,
) -> Result<ResolvedYoutubeStream> {
    let video_id = extract_youtube_video_id(url).context("Invalid YouTube link")?;

    if let Some(fast) = resolve_via_innertube(http, &video_id).await {
        return Ok(fast);
    }

    let ytdlp = resolve_yt_dlp_binary(http, data_dir).await?;
    let canonical_url = format!("https://www.youtube.com/watch?v={video_id}");
    let mut out = tokio::process::Command::new(&ytdlp)
        .args([
            "--no-playlist",
            "--no-warnings",
            "--extractor-args",
            "youtube:player_client=android_vr,default",
            "--dump-single-json",
            "-f",
            "22/18/b[protocol^=http][ext=mp4]/b[protocol^=http]/b",
            &canonical_url,
        ])
        .output()
        .await
        .context("running yt-dlp to resolve YouTube stream")?;

    if !out.status.success() {
        // Fallback: dump full format metadata without strict `-f` filter and let `parse_yt_dlp_json` pick from `formats`.
        out = tokio::process::Command::new(&ytdlp)
            .args([
                "--no-playlist",
                "--no-warnings",
                "--extractor-args",
                "youtube:player_client=android_vr,default",
                "--dump-single-json",
                &canonical_url,
            ])
            .output()
            .await
            .context("running yt-dlp fallback to resolve YouTube stream")?;
    }

    ensure!(
        out.status.success(),
        "Failed resolving YouTube video: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );

    let parsed: Value =
        serde_json::from_slice(&out.stdout).context("parsing yt-dlp stream metadata JSON")?;
    let mut resolved = parse_yt_dlp_json(&video_id, &parsed)?;

    if resolved.content_length.is_none() {
        let mut req = http.head(&resolved.stream_url);
        for (k, v) in &resolved.http_headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Ok(Ok(head)) = tokio::time::timeout(Duration::from_secs(4), req.send()).await {
            if let Some(len) = head.content_length() {
                resolved.content_length = Some(len);
            }
        }
    }

    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!is_youtube_url(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
        ));
        assert!(!is_youtube_url("https://example.org/video.mp4"));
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
        assert_eq!(parsed.content_length, Some(654321));
        assert_eq!(parsed.mime_type, "video/mp4");
    }
}
