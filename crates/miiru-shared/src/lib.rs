pub mod subtitles;
pub mod theme;

use serde::{Deserialize, Serialize};
use subtitles::SubtitleTrack;
use theme::ThemeId;

/// Supported torrent tracker provider types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerKind {
    Nyaa,
    Magnet,
    X1337,
    CustomTorznab,
    CustomRss,
}

impl TrackerKind {
    pub fn display_name(&self) -> &'static str {
        match self {
            TrackerKind::Nyaa => "Nyaa.si",
            TrackerKind::Magnet => "Magnet Links",
            TrackerKind::X1337 => "1337x",
            TrackerKind::CustomTorznab => "Custom Torznab",
            TrackerKind::CustomRss => "Custom RSS",
        }
    }
}

/// Configuration for a single torrent tracker or source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackerConfig {
    pub id: String,
    pub name: String,
    pub kind: TrackerKind,
    pub base_url: String,
    pub enabled: bool,
    pub use_flaresolverr: bool,
    pub api_key: Option<String>,
    pub categories: Option<String>,
    pub is_builtin: bool,
}

/// Configuration for FlareSolverr Cloudflare bypass proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlareSolverrConfig {
    pub enabled: bool,
    pub url: String,
    pub max_timeout_ms: u64,
}

impl Default for FlareSolverrConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: "http://localhost:8191/v1".to_string(),
            max_timeout_ms: 45_000,
        }
    }
}

/// Subtitle providers (e.g. Jimaku.cc) and subtitle rendering preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleProviderConfig {
    pub jimaku_enabled: bool,
    pub jimaku_api_key: String,
    pub jimaku_base_url: String,
    pub auto_load_japanese: bool,
    pub strip_ass_tags: bool,
    pub font_size_px: u32,
    pub bottom_offset_px: u32,
}

impl Default for SubtitleProviderConfig {
    fn default() -> Self {
        Self {
            jimaku_enabled: true,
            jimaku_api_key: String::new(),
            jimaku_base_url: "https://jimaku.cc/api".to_string(),
            auto_load_japanese: true,
            strip_ass_tags: true,
            font_size_px: 30,
            bottom_offset_px: 72,
        }
    }
}

/// General playback, streaming cache, and future mining preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneralPreferences {
    pub stream_cache_mb: u64,
    pub default_playback_rate: f64,
    pub pause_on_subtitle_hover: bool,
    pub step_seconds: f64,
    pub ankiconnect_url: String,
    pub mining_audio_padding_ms: u64,
    pub mining_screenshot_format: String,
}

impl Default for GeneralPreferences {
    fn default() -> Self {
        Self {
            stream_cache_mb: 256,
            default_playback_rate: 1.0,
            pause_on_subtitle_hover: true,
            step_seconds: 5.0,
            ankiconnect_url: "http://127.0.0.1:8765".to_string(),
            mining_audio_padding_ms: 250,
            mining_screenshot_format: "webp".to_string(),
        }
    }
}

/// Full persisted application settings (scoped per user when accounts are added).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: ThemeId,
    pub trackers: Vec<TrackerConfig>,
    pub flaresolverr: FlareSolverrConfig,
    pub subtitles: SubtitleProviderConfig,
    pub general: GeneralPreferences,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeId::CatppuccinMocha,
            trackers: default_trackers(),
            flaresolverr: FlareSolverrConfig::default(),
            subtitles: SubtitleProviderConfig::default(),
            general: GeneralPreferences::default(),
        }
    }
}

/// Default trackers requested: Nyaa.si, Magnet Links, and 1337x.
pub fn default_trackers() -> Vec<TrackerConfig> {
    vec![
        TrackerConfig {
            id: "nyaa".to_string(),
            name: "Nyaa.si".to_string(),
            kind: TrackerKind::Nyaa,
            base_url: "https://nyaa.si".to_string(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: Some("1_0".to_string()),
            is_builtin: true,
        },
        TrackerConfig {
            id: "magnet".to_string(),
            name: "Magnet Links".to_string(),
            kind: TrackerKind::Magnet,
            base_url: "magnet:".to_string(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: None,
            is_builtin: true,
        },
        TrackerConfig {
            id: "1337x".to_string(),
            name: "1337x".to_string(),
            kind: TrackerKind::X1337,
            base_url: "https://1337x.to".to_string(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: Some("Anime".to_string()),
            is_builtin: true,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentSearchQuery {
    pub query: String,
    pub tracker_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentSearchResult {
    pub id: String,
    pub title: String,
    pub tracker_id: String,
    pub tracker_name: String,
    pub size_bytes: Option<u64>,
    pub size_formatted: String,
    pub seeders: Option<u32>,
    pub leechers: Option<u32>,
    pub published_at: Option<String>,
    pub magnet_or_url: String,
    pub info_hash: Option<String>,
    pub page_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentSearchResponse {
    pub results: Vec<TorrentSearchResult>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartStreamRequest {
    pub magnet_or_url: String,
    pub title: Option<String>,
    pub tracker_id: Option<String>,
    pub page_url: Option<String>,
    pub preferred_file_id: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamFileEntry {
    pub file_id: usize,
    pub name: String,
    pub length: u64,
    pub is_video: bool,
    pub is_subtitle: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveStreamInfo {
    pub torrent_id: usize,
    pub info_hash: String,
    pub name: String,
    pub files: Vec<StreamFileEntry>,
    pub selected_file_id: usize,
    pub download_speed_bps: u64,
    pub uploaded_bytes: u64,
    pub downloaded_bytes: u64,
    pub connected_peers: usize,
    pub stream_ready: bool,
    pub state_label: String,
}

/// Periodic heartbeat sent from browser player to Rust server so the server knows
/// what the client is currently watching/listening to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackHeartbeat {
    pub user_id: Option<String>,
    pub torrent_id: usize,
    pub info_hash: String,
    pub torrent_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub magnet_or_url: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub playback_rate: f64,
    pub is_playing: bool,
    pub subtitle_track: Option<String>,
}

/// Persisted record of a client playback session stored in SQLite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchSessionRecord {
    pub id: i64,
    pub user_id: String,
    pub info_hash: String,
    pub torrent_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub magnet_or_url: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub playback_rate: f64,
    pub is_playing: bool,
    pub subtitle_track: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlareSolverrTestResponse {
    pub ok: bool,
    pub message: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JimakuEntry {
    pub id: u64,
    pub name: String,
    pub english_name: Option<String>,
    pub japanese_name: Option<String>,
    pub anilist_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JimakuFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JimakuTestResponse {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedSubtitleInfo {
    pub stream_index: usize,
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedSubtitlesResponse {
    pub available_tracks: Vec<EmbeddedSubtitleInfo>,
    pub loaded_track: Option<SubtitleTrack>,
}

/// Architecture contract for Milestone 2 built-in asbplayer capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MiningCaptureRequest {
    pub torrent_id: usize,
    pub file_id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub screenshot_ms: u64,
    pub sentence: String,
    pub word: Option<String>,
    pub reading: Option<String>,
    pub definition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningCaptureResponse {
    pub implemented: bool,
    pub message: String,
    pub note: Option<AnkiNotePayload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnkiNotePayload {
    pub deck_name: String,
    pub model_name: String,
    pub sentence: String,
    pub audio_base64: Option<String>,
    pub screenshot_base64: Option<String>,
}

/// Formats byte sizes cleanly for UI tables.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    format!("{val:.2} {}", UNITS[idx])
}
