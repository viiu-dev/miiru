use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

const YT_DLP_LINUX_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";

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

/// Download and cache a YouTube video locally under `<data_dir>/youtube/<id>.mp4` so it
/// streams with full HTTP Range seeking, subtitles, and FFmpeg mining support.
pub async fn download_youtube_video(
    http: &reqwest::Client,
    data_dir: &Path,
    url: &str,
) -> Result<(String, PathBuf, String)> {
    let video_id = extract_youtube_video_id(url).context("Invalid YouTube link")?;
    let yt_dir = data_dir.join("youtube");
    tokio::fs::create_dir_all(&yt_dir).await?;

    let cached_mp4 = yt_dir.join(format!("{video_id}.mp4"));
    let title_path = yt_dir.join(format!("{video_id}.title.txt"));
    if cached_mp4.is_file()
        && cached_mp4
            .metadata()
            .is_ok_and(|m| m.len() > 0)
    {
        let title = tokio::fs::read_to_string(&title_path)
            .await
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("YouTube ({video_id})"));
        return Ok((video_id, cached_mp4, title));
    }

    let ytdlp = resolve_yt_dlp_binary(http, data_dir).await?;
    let out_template = yt_dir.join(format!("{video_id}.%(ext)s"));
    let canonical_url = format!("https://www.youtube.com/watch?v={video_id}");

    // Fetch title cleanly first/alongside download
    let title_out = tokio::process::Command::new(&ytdlp)
        .args(["--no-playlist", "--no-warnings", "--print", "%(title)s", &canonical_url])
        .output()
        .await;
    let title = title_out
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.lines().next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("YouTube ({video_id})"));

    let status = tokio::process::Command::new(&ytdlp)
        .args([
            "--no-playlist",
            "--no-warnings",
            "-f",
            "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/b",
            "--merge-output-format",
            "mp4",
            "-o",
            &out_template.to_string_lossy(),
            &canonical_url,
        ])
        .output()
        .await
        .context("running yt-dlp to prepare YouTube video")?;

    ensure!(
        status.status.success(),
        "Failed preparing YouTube video: {}",
        String::from_utf8_lossy(&status.stderr).trim()
    );

    let video_path = ["mp4", "webm", "mkv"]
        .into_iter()
        .map(|ext| yt_dir.join(format!("{video_id}.{ext}")))
        .find(|p| p.is_file() && p.metadata().is_ok_and(|m| m.len() > 0))
        .context("yt-dlp completed but no playable video file was produced")?;

    let _ = tokio::fs::write(&title_path, &title).await;
    Ok((video_id, video_path, title))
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
        assert!(!is_youtube_url("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"));
        assert!(!is_youtube_url("https://example.org/video.mp4"));
    }
}
