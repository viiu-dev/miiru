use serde::{Deserialize, Serialize};

use crate::{
    StreamFileEntry,
    subtitles::{SkipKind, SubtitleTrack},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub start_ms: u64,
    pub end_ms: u64,
    pub title: String,
}

impl Chapter {
    pub fn skip_kind(&self) -> Option<SkipKind> {
        let name = self.title.to_lowercase();
        let first = name.split(|c: char| !c.is_alphanumeric()).next()?;
        match first {
            "op" | "opening" | "intro" | "オープニング" => Some(SkipKind::Opening),
            "ed" | "ending" | "outro" | "エンディング" => Some(SkipKind::Ending),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeSubtitles {
    pub primary: Option<SubtitleTrack>,
    pub primary_offset_ms: i64,
    pub secondary: Option<SubtitleTrack>,
    pub secondary_offset_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub subtitles: EpisodeSubtitles,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadPlan {
    pub title: String,
    pub episode: String,
    pub location: String,
    pub total_bytes: u64,
    pub subtitles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub written_bytes: u64,
    pub total_bytes: u64,
    pub complete: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineEpisode {
    pub info_hash: String,
    pub torrent_title: String,
    pub file: StreamFileEntry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeRelease {
    pub episode: u32,
    pub aired_at: u64,
}
