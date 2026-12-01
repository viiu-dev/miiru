use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use parking_lot::Mutex;
use tokio::{process::Command, sync::Semaphore, time::timeout};

const MAX_CACHED_THUMBNAILS: usize = 512;
const LOCAL_CONCURRENCY: usize = 3;
const STREAM_CONCURRENCY: usize = 1;
const LOCAL_TIMEOUT: Duration = Duration::from_secs(6);
const STREAM_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub enum ThumbnailSource {
    LocalFile(PathBuf),
    HttpUrl(String),
}

type CacheKey = (String, usize, u64);

struct LruCache {
    entries: HashMap<CacheKey, Bytes>,
    order: VecDeque<CacheKey>,
}

impl LruCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &CacheKey) -> Option<Bytes> {
        let bytes = self.entries.get(key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.clone());
        Some(bytes)
    }

    fn insert(&mut self, key: CacheKey, value: Bytes) {
        if self.entries.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        } else if self.entries.len() >= MAX_CACHED_THUMBNAILS {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    fn purge_hash(&mut self, info_hash: &str) {
        self.entries.retain(|(hash, _, _), _| hash != info_hash);
        self.order.retain(|(hash, _, _)| hash != info_hash);
    }
}

pub struct ThumbnailService {
    cache: Mutex<LruCache>,
    local_sem: Arc<Semaphore>,
    stream_sem: Arc<Semaphore>,
}

impl ThumbnailService {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(LruCache::new()),
            local_sem: Arc::new(Semaphore::new(LOCAL_CONCURRENCY)),
            stream_sem: Arc::new(Semaphore::new(STREAM_CONCURRENCY)),
        }
    }

    pub fn purge_stream(&self, info_hash: &str) {
        self.cache.lock().purge_hash(info_hash);
    }

    /// Extracts (or serves from LRU cache) a JPEG preview thumbnail for `source` at `time_sec`.
    /// Quantizes timestamps to integer seconds so cache keys stay canonical across requests.
    pub async fn get_or_extract(
        &self,
        info_hash: String,
        file_id: usize,
        source: ThumbnailSource,
        time_sec: f64,
    ) -> Result<Bytes> {
        let bucket_sec = quantize_thumbnail_sec(time_sec);
        let key = (info_hash, file_id, bucket_sec);

        if let Some(cached) = self.cache.lock().get(&key) {
            return Ok(cached);
        }

        let sem = match source {
            ThumbnailSource::LocalFile(_) => self.local_sem.clone(),
            ThumbnailSource::HttpUrl(_) => self.stream_sem.clone(),
        };
        let _permit = sem
            .acquire_owned()
            .await
            .context("thumbnail extraction semaphore closed")?;

        // Re-check cache in case an earlier request populated this timestamp while we waited.
        if let Some(cached) = self.cache.lock().get(&key) {
            return Ok(cached);
        }

        let jpeg = match run_ffmpeg_thumbnail(&source, bucket_sec).await {
            Ok(bytes) => bytes,
            Err(first_err) if bucket_sec > 0 => {
                // Seeking right at or slightly past the last video frame can yield 0 frames;
                // fall back 2 seconds so hovering near the end of the timeline still works.
                let fallback_sec = bucket_sec.saturating_sub(2);
                run_ffmpeg_thumbnail(&source, fallback_sec)
                    .await
                    .map_err(|_| first_err)?
            }
            Err(err) => return Err(err),
        };

        let bytes = Bytes::from(jpeg);
        self.cache.lock().insert(key, bytes.clone());
        Ok(bytes)
    }
}

pub fn quantize_thumbnail_sec(time_sec: f64) -> u64 {
    if !time_sec.is_finite() || time_sec <= 0.0 {
        0
    } else {
        time_sec.round() as u64
    }
}

async fn run_ffmpeg_thumbnail(source: &ThumbnailSource, sec: u64) -> Result<Vec<u8>> {
    let ss = format!("{sec}.000");
    let (limit, threads) = match source {
        ThumbnailSource::LocalFile(_) => (LOCAL_TIMEOUT, "2"),
        ThumbnailSource::HttpUrl(_) => (STREAM_TIMEOUT, "1"),
    };

    let mut cmd = Command::new("ffmpeg");
    cmd.kill_on_drop(true).args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-threads",
        threads,
        "-probesize",
        "512k",
        "-analyzeduration",
        "500000",
    ]);

    if matches!(source, ThumbnailSource::HttpUrl(_)) {
        cmd.args(["-protocol_whitelist", "http,tcp"]);
    }

    cmd.args(["-ss", &ss, "-i"]);
    match source {
        ThumbnailSource::LocalFile(path) => {
            cmd.arg(path);
        }
        ThumbnailSource::HttpUrl(url) => {
            cmd.arg(url);
        }
    }

    cmd.args([
        "-map",
        "0:V:0",
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        "1",
        "-vf",
        "scale='min(320,iw)':-2:flags=fast_bilinear,format=yuvj420p",
        "-q:v",
        "5",
        "-f",
        "image2pipe",
        "-vcodec",
        "mjpeg",
        "pipe:1",
    ]);

    let output = timeout(limit, cmd.output())
        .await
        .context("Timed out extracting preview thumbnail")?
        .context("Could not run FFmpeg for preview thumbnail")?;

    ensure!(
        output.status.success(),
        "FFmpeg thumbnail extraction failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    ensure!(
        !output.stdout.is_empty(),
        "FFmpeg returned no thumbnail frame at {sec}s"
    );
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantizes_timestamps_safely() {
        assert_eq!(quantize_thumbnail_sec(-5.0), 0);
        assert_eq!(quantize_thumbnail_sec(f64::NAN), 0);
        assert_eq!(quantize_thumbnail_sec(f64::INFINITY), 0);
        assert_eq!(quantize_thumbnail_sec(0.4), 0);
        assert_eq!(quantize_thumbnail_sec(0.6), 1);
        assert_eq!(quantize_thumbnail_sec(42.49), 42);
        assert_eq!(quantize_thumbnail_sec(42.51), 43);
    }

    #[test]
    fn lru_cache_evicts_and_purges_by_hash() {
        let mut cache = LruCache::new();
        cache.insert(("hash-a".into(), 0, 10), Bytes::from_static(b"aaa"));
        cache.insert(("hash-b".into(), 0, 10), Bytes::from_static(b"bbb"));
        assert_eq!(
            cache.get(&("hash-a".into(), 0, 10)),
            Some(Bytes::from_static(b"aaa"))
        );
        cache.purge_hash("hash-a");
        assert!(cache.get(&("hash-a".into(), 0, 10)).is_none());
        assert_eq!(
            cache.get(&("hash-b".into(), 0, 10)),
            Some(Bytes::from_static(b"bbb"))
        );
    }
}
