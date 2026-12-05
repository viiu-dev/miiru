use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use miiru_shared::{
    ActiveStreamInfo, StreamFileEntry, clean_anime_title,
    episode::{DownloadPlan, DownloadProgress, DownloadRequest, EpisodeSubtitles, OfflineEpisode},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::StreamManager;

const OFFLINE_ID_START: usize = 1 << 30;
const STALLED_TIMEOUT: Duration = Duration::from_secs(120);
type EpisodeKey = (String, usize);

#[derive(Clone, Serialize, Deserialize)]
struct SavedEpisode {
    episode: OfflineEpisode,
    video_path: PathBuf,
    subtitles: EpisodeSubtitles,
}

#[derive(Default)]
struct Catalog {
    episodes: BTreeMap<EpisodeKey, SavedEpisode>,
    torrents: Vec<String>,
    jobs: BTreeMap<EpisodeKey, Job>,
}

struct Job {
    torrent_id: usize,
    progress: DownloadProgress,
}

pub struct Downloads {
    index: PathBuf,
    catalog: Mutex<Catalog>,
}

impl Downloads {
    pub fn new(index: PathBuf) -> Self {
        let mut catalog = Catalog::default();
        if let Ok(entries) = std::fs::read_dir(&index) {
            for entry in entries.flatten() {
                if entry.path().extension().is_none_or(|ext| ext != "json") {
                    continue;
                }
                let saved = std::fs::read(entry.path())
                    .ok()
                    .and_then(|json| serde_json::from_slice::<SavedEpisode>(&json).ok());
                if let Some(saved) = saved {
                    catalog.insert(saved);
                }
            }
        }
        Self {
            index,
            catalog: Mutex::new(catalog),
        }
    }

    pub fn list(&self) -> Vec<OfflineEpisode> {
        self.catalog
            .lock()
            .episodes
            .values()
            .filter(|saved| saved.available())
            .map(|saved| saved.episode.clone())
            .collect()
    }

    pub fn stream(&self, hash: &str, preferred: Option<usize>) -> Option<ActiveStreamInfo> {
        let catalog = self.catalog.lock();
        let id = catalog.torrents.iter().position(|entry| entry == hash)?;
        let mut episodes = catalog
            .episodes
            .values()
            .filter(|saved| saved.episode.info_hash == hash && saved.available())
            .peekable();
        let name = episodes.peek()?.episode.torrent_title.clone();
        let mut files: Vec<_> = episodes.map(|saved| saved.episode.file.clone()).collect();
        miiru_shared::sort_stream_files_for_playback(&mut files);
        let selected_file_id = match preferred {
            Some(id) => files.iter().find(|file| file.file_id == id)?.file_id,
            None => files.first()?.file_id,
        };
        Some(ActiveStreamInfo {
            torrent_id: OFFLINE_ID_START + id,
            info_hash: hash.to_owned(),
            name,
            files,
            selected_file_id,
            download_speed_bps: 0,
            uploaded_bytes: 0,
            downloaded_bytes: 0,
            connected_peers: 0,
            stream_ready: true,
            state_label: "Offline".into(),
            duration_sec: None,
        })
    }

    pub fn hash_for_id(&self, id: usize) -> Option<String> {
        let index = id.checked_sub(OFFLINE_ID_START)?;
        self.catalog.lock().torrents.get(index).cloned()
    }

    pub fn file(&self, hash: &str, id: usize) -> Option<PathBuf> {
        self.with_saved(hash, id, |saved| saved.video_path.clone())
    }

    pub fn subtitles(&self, hash: &str, id: usize) -> Option<EpisodeSubtitles> {
        self.with_saved(hash, id, |saved| saved.subtitles.clone())
    }

    fn with_saved<T>(
        &self,
        hash: &str,
        id: usize,
        select: impl FnOnce(&SavedEpisode) -> T,
    ) -> Option<T> {
        self.catalog
            .lock()
            .episodes
            .get(&(hash.to_owned(), id))
            .filter(|saved| saved.available())
            .map(select)
    }

    pub fn busy(&self, torrent_id: usize) -> bool {
        self.catalog.lock().jobs.values().any(|job| {
            job.torrent_id == torrent_id && !job.progress.complete && job.progress.error.is_none()
        })
    }

    pub fn progress(&self, hash: &str, id: usize) -> Option<DownloadProgress> {
        let catalog = self.catalog.lock();
        let key = (hash.to_owned(), id);
        if let Some(job) = catalog.jobs.get(&key) {
            if !job.progress.complete {
                return Some(job.progress.clone());
            }
        }
        catalog
            .episodes
            .get(&key)
            .filter(|saved| saved.available())
            .map(|saved| {
                let total = catalog
                    .jobs
                    .get(&key)
                    .map_or(saved.episode.file.length, |job| job.progress.total_bytes);
                DownloadProgress {
                    written_bytes: total,
                    total_bytes: total,
                    complete: true,
                    error: None,
                }
            })
    }

    pub fn plan(
        &self,
        stream: &ActiveStreamInfo,
        id: usize,
        req: &DownloadRequest,
    ) -> Result<DownloadPlan> {
        let file = video_file(stream, id)?;
        let location = bundle_location(req.location.as_deref(), &stream.info_hash, id)?;
        let tracks = subtitle_files(&req.subtitles);
        let sidecars = matching_sidecars(stream, file);
        let total_bytes = file.length
            + tracks
                .iter()
                .map(|(_, _, contents)| contents.len() as u64)
                .sum::<u64>()
            + sidecars.iter().map(|entry| entry.length).sum::<u64>();
        let mut subtitles: Vec<_> = tracks.into_iter().map(|(_, label, _)| label).collect();
        subtitles.extend(
            sidecars
                .iter()
                .map(|entry| display_name(&entry.name).to_owned()),
        );
        Ok(DownloadPlan {
            title: clean_anime_title(&stream.name),
            episode: display_name(&file.name).into(),
            location: location.to_string_lossy().into_owned(),
            total_bytes,
            subtitles,
        })
    }

    pub async fn start(
        streams: Arc<StreamManager>,
        torrent_id: usize,
        file_id: usize,
        req: DownloadRequest,
    ) -> Result<DownloadProgress> {
        let pending = streams.pending_stop.lock().await;
        ensure!(
            !pending.contains(&torrent_id),
            "The torrent stream is stopping."
        );
        let stream = streams.get_status(torrent_id)?;
        let file = video_file(&stream, file_id)?.clone();
        let plan = streams.downloads.plan(&stream, file_id, &req)?;
        let key = (stream.info_hash.clone(), file_id);
        let progress = DownloadProgress {
            written_bytes: 0,
            total_bytes: plan.total_bytes,
            complete: false,
            error: None,
        };
        {
            let mut catalog = streams.downloads.catalog.lock();
            ensure!(
                !catalog
                    .episodes
                    .get(&key)
                    .is_some_and(SavedEpisode::available),
                "This episode is already downloaded."
            );
            if let Some(job) = catalog.jobs.get(&key) {
                if !job.progress.complete && job.progress.error.is_none() {
                    return Ok(job.progress.clone());
                }
            }
            catalog.jobs.insert(
                key.clone(),
                Job {
                    progress: progress.clone(),
                    torrent_id,
                },
            );
        }
        drop(pending);
        tokio::spawn(async move {
            let result = streams
                .save_episode(&stream, file, Path::new(&plan.location), req, &key)
                .await;
            {
                let mut catalog = streams.downloads.catalog.lock();
                let job = catalog.jobs.get_mut(&key).expect("registered download");
                match result {
                    Ok(saved) => {
                        job.progress.complete = true;
                        catalog.insert(saved);
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "Episode download failed");
                        job.progress.error = Some(format!("{err:#}"));
                    }
                }
            }
            streams.finish_download(torrent_id).await;
        });
        Ok(progress)
    }
}

impl Catalog {
    fn insert(&mut self, saved: SavedEpisode) {
        let hash = saved.episode.info_hash.clone();
        if !self.torrents.contains(&hash) {
            self.torrents.push(hash.clone());
        }
        self.episodes
            .insert((hash, saved.episode.file.file_id), saved);
    }
}

impl SavedEpisode {
    fn available(&self) -> bool {
        self.video_path
            .metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == self.episode.file.length)
    }
}

impl StreamManager {
    async fn save_episode(
        &self,
        stream: &ActiveStreamInfo,
        file: StreamFileEntry,
        dir: &Path,
        req: DownloadRequest,
        key: &EpisodeKey,
    ) -> Result<SavedEpisode> {
        let parent = dir.parent().context("Invalid download destination")?;
        tokio::fs::create_dir_all(parent)
            .await
            .context("Creating download location")?;
        tokio::fs::create_dir(dir)
            .await
            .context("Creating episode folder")?;
        let result = async {
            let video_name = format!("video-{}", display_name(&file.name));
            self.copy_torrent_file(stream.torrent_id, &file, &dir.join(&video_name), key)
                .await?;
            let mut subtitles = req.subtitles;
            for (name, _, text) in subtitle_files(&subtitles) {
                tokio::fs::write(dir.join(name), &text).await?;
                self.add_progress(key, text.len() as u64);
            }
            for sidecar in matching_sidecars(stream, &file) {
                let name = display_name(&sidecar.name);
                let path = dir.join(format!("torrent-{}-{name}", sidecar.file_id));
                self.copy_torrent_file(stream.torrent_id, sidecar, &path, key)
                    .await?;
                if subtitles.primary.is_none() && sidecar.length <= 4 * 1024 * 1024 {
                    let data = tokio::fs::read(path).await?;
                    let (text, _, _) = encoding_rs::UTF_8.decode(&data);
                    let parsed = miiru_shared::subtitles::parse_subtitle_content(
                        format!("torrent-{}", sidecar.file_id),
                        name,
                        None,
                        name,
                        &text,
                        true,
                    );
                    if !parsed.cues.is_empty() {
                        subtitles.primary = Some(parsed);
                    }
                }
            }
            let saved = SavedEpisode {
                episode: OfflineEpisode {
                    info_hash: stream.info_hash.clone(),
                    torrent_title: stream.name.clone(),
                    file,
                },
                video_path: dir.join(video_name),
                subtitles,
            };
            tokio::fs::create_dir_all(&self.downloads.index).await?;
            let manifest = self
                .downloads
                .index
                .join(format!("{}-{}.json", key.0, key.1));
            let temporary = manifest.with_extension("part");
            tokio::fs::write(&temporary, serde_json::to_vec(&saved)?).await?;
            if let Err(err) = tokio::fs::rename(&temporary, &manifest).await {
                let _ = tokio::fs::remove_file(&temporary).await;
                return Err(err).context("Indexing finished download");
            }
            Ok(saved)
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
        result
    }

    async fn copy_torrent_file(
        &self,
        torrent_id: usize,
        file: &StreamFileEntry,
        path: &Path,
        key: &EpisodeKey,
    ) -> Result<()> {
        let handle = self.torrent_handle(torrent_id)?;
        let mut reader = handle.stream(file.file_id).await?.take(file.length);
        let mut target = tokio::fs::File::create(path).await?;
        let mut buffer = vec![0; 256 * 1024];
        let mut written = 0;
        loop {
            let read = tokio::time::timeout(STALLED_TIMEOUT, reader.read(&mut buffer))
                .await
                .context("Download stalled waiting for torrent peers")??;
            if read == 0 {
                break;
            }
            target.write_all(&buffer[..read]).await?;
            written += read as u64;
            self.add_progress(key, read as u64);
        }
        ensure!(
            written == file.length,
            "Torrent file ended before the download finished"
        );
        target.sync_all().await?;
        Ok(())
    }

    fn add_progress(&self, key: &EpisodeKey, bytes: u64) {
        if let Some(job) = self.downloads.catalog.lock().jobs.get_mut(key) {
            job.progress.written_bytes += bytes;
        }
    }
}

fn video_file(stream: &ActiveStreamInfo, id: usize) -> Result<&StreamFileEntry> {
    stream
        .files
        .iter()
        .find(|f| f.file_id == id && f.is_video)
        .context("Episode not found")
}

fn display_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn matching_sidecars<'a>(
    stream: &'a ActiveStreamInfo,
    video: &StreamFileEntry,
) -> Vec<&'a StreamFileEntry> {
    let stem = |name: &str| {
        display_name(name)
            .rsplit_once('.')
            .map_or("", |(stem, _)| stem)
            .to_lowercase()
    };
    let video_stem = stem(&video.name);
    stream
        .files
        .iter()
        .filter(|entry| {
            if !entry.is_subtitle {
                return false;
            }
            let subtitle_stem = stem(&entry.name);
            subtitle_stem == video_stem
                || subtitle_stem
                    .strip_prefix(&video_stem)
                    .is_some_and(|suffix| suffix.starts_with('.'))
        })
        .collect()
}

fn bundle_location(base: Option<&str>, hash: &str, id: usize) -> Result<PathBuf> {
    let path = match base.map(str::trim).filter(|path| !path.is_empty()) {
        Some(path) if !path.starts_with("~/") => PathBuf::from(path),
        path => {
            let home = std::env::home_dir().context("Cannot find your home directory")?;
            home.join(
                path.and_then(|p| p.strip_prefix("~/"))
                    .unwrap_or("Documents/miiru"),
            )
        }
    };
    ensure!(
        path.is_absolute(),
        "Enter an absolute download folder or a path starting with ~/."
    );
    let name = format!("{hash}-episode-{id}");
    let first = path.join(&name);
    if !first.exists() {
        return Ok(first);
    }
    for suffix in 2..1000 {
        let candidate = path.join(format!("{name}-{suffix}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    anyhow::bail!("Too many existing folders for this episode. Choose another download location.")
}

fn subtitle_files(subtitles: &EpisodeSubtitles) -> Vec<(&'static str, String, String)> {
    fn timestamp(ms: u64) -> String {
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    }
    [
        (
            "primary.srt",
            subtitles.primary.as_ref(),
            subtitles.primary_offset_ms,
        ),
        (
            "secondary.srt",
            subtitles.secondary.as_ref(),
            subtitles.secondary_offset_ms,
        ),
    ]
    .into_iter()
    .filter_map(|(name, track, offset)| {
        let track = track?;
        let mut text = String::new();
        use std::fmt::Write;
        for (index, cue) in track.cues.iter().enumerate() {
            let start = cue.start_ms.saturating_add_signed(offset.saturating_neg());
            let end = cue.end_ms.saturating_add_signed(offset.saturating_neg());
            if start < end {
                let _ = writeln!(
                    text,
                    "{}\n{} --> {}\n{}\n",
                    index + 1,
                    timestamp(start),
                    timestamp(end),
                    cue.text
                );
            }
        }
        Some((name, format!("{name} · {}", track.label), text))
    })
    .collect()
}
