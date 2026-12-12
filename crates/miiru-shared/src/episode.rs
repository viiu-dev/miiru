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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct EpisodeLabel {
    season: Option<u32>,
    episode: u32,
}

impl EpisodeLabel {
    pub fn from_file(file: &str, title: &str, episode: Option<u32>) -> Option<Self> {
        let episode = episode.or_else(|| crate::parse_episode_number(file))?;
        let season = crate::parse_season_number(file)
            .or_else(|| crate::is_special_or_extra(file).then_some(0))
            .or_else(|| crate::parse_season_number(title));
        Some(Self { season, episode })
    }
}

impl std::fmt::Display for EpisodeLabel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.season {
            Some(0) => write!(f, "Special {}", self.episode),
            Some(s) => write!(f, "S{s} · Ep {}", self.episode),
            None => write!(f, "Ep {}", self.episode),
        }
    }
}

impl crate::MinedWordRecord {
    pub fn episode_label(&self) -> Option<EpisodeLabel> {
        EpisodeLabel::from_file(&self.file_name, &self.anime_title, self.episode_number)
    }
}

impl crate::BookmarkedCueRecord {
    pub fn episode_label(&self) -> Option<EpisodeLabel> {
        EpisodeLabel::from_file(&self.file_name, &self.torrent_title, self.episode_number)
    }
}

#[cfg(test)]
mod label_tests {
    use super::EpisodeLabel;

    #[test]
    fn separate_seasons_and_preserve_unmarked_episodes() {
        let label = |file, title| EpisodeLabel::from_file(file, title, None).unwrap();
        let first = label("Season 1/Show - 08.mkv", "");
        let second = label("Show S02E08.mkv", "Show S01");
        assert!(first < second);
        assert_eq!(second.to_string(), "S2 · Ep 8");
        assert_eq!(second, label("Show - 08.mkv", "Show Season 2"));
        assert_eq!(label("Show S00E13.mkv", "").to_string(), "Special 13");
        assert_eq!(label("Show - 08.mkv", "").to_string(), "Ep 8");
    }
}
