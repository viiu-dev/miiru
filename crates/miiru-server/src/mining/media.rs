use std::time::Duration;

use anyhow::{Context, Result, ensure};
use tokio::{process::Command, time::timeout};

pub(super) const MAX_PADDING_MS: u64 = 10_000;

pub(super) async fn audio(
    url: &str,
    start_ms: u64,
    end_ms: u64,
    padding_ms: u64,
) -> Result<Vec<u8>> {
    let start = start_ms.saturating_sub(padding_ms);
    let duration = end_ms.saturating_add(padding_ms) - start;
    extract(
        url,
        start,
        &[
            "-map",
            "0:a:0",
            "-vn",
            "-t",
            &seconds(duration),
            "-ac",
            "1",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "96k",
            "-f",
            "mp3",
        ],
        "sentence audio",
    )
    .await
}

pub(super) async fn screenshot(url: &str, at_ms: u64, format: &str) -> Result<Vec<u8>> {
    let encoder = match format {
        "png" => "png",
        "jpg" => "mjpeg",
        "webp" => "libwebp",
        _ => anyhow::bail!("Select PNG, JPG, or WebP for the screenshot in Mining settings."),
    };
    extract(
        url,
        at_ms,
        &[
            "-map",
            "0:V:0",
            "-an",
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-c:v",
            encoder,
            "-f",
            "image2pipe",
        ],
        "screenshot",
    )
    .await
}

fn seconds(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

// Each extraction gets an independent HTTP range reader on the active torrent.
async fn extract(url: &str, start_ms: u64, args: &[&str], label: &str) -> Result<Vec<u8>> {
    let output = timeout(
        Duration::from_secs(45),
        Command::new("ffmpeg")
            .kill_on_drop(true)
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-threads",
                "2",
                "-protocol_whitelist",
                "http,tcp",
                "-ss",
                &seconds(start_ms),
                "-i",
                url,
            ])
            .args(args)
            .arg("pipe:1")
            .output(),
    )
    .await
    .with_context(|| format!("Timed out extracting {label} from the torrent"))?
    .context("Could not run FFmpeg. Install ffmpeg on the Miiru server.")?;

    ensure!(
        output.status.success(),
        "FFmpeg could not extract {label}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    ensure!(
        !output.stdout.is_empty(),
        "FFmpeg returned no {label} at that timestamp"
    );
    Ok(output.stdout)
}
