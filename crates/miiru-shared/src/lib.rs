pub mod binds;
pub mod conjugation;
pub mod episode;

pub mod mining;
pub mod grammar;
pub mod kana;
pub mod pitch;
pub mod plugins;
pub mod shinchoku;
pub mod subtitles;
pub mod theme;

use serde::{Deserialize, Serialize};
use subtitles::SubtitleTrack;
use theme::ThemeId;

/// Supported torrent tracker provider types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerKind {
    RssIndexer,
    Magnet,
    HtmlIndexer,
    CustomTorznab,
    CustomRss,
}

impl TrackerKind {
    pub fn display_name(&self) -> &'static str {
        match self {
            TrackerKind::RssIndexer => "RSS Indexer",
            TrackerKind::Magnet => "Magnet Links",
            TrackerKind::HtmlIndexer => "HTML Indexer",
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

fn default_true() -> bool {
    true
}

fn default_hide_timeout() -> u32 {
    5
}

fn default_text_color() -> String {
    "#ffffff".to_string()
}

fn default_text_opacity() -> u32 {
    100
}

fn default_bg_color() -> String {
    "#0f0f16".to_string()
}

fn default_bg_opacity() -> u32 {
    78
}

fn default_outline_color() -> String {
    "#000000".to_string()
}

fn default_outline_width() -> u32 {
    2
}

fn default_silence_ff_rate() -> f64 {
    2.0
}

fn default_silence_min_gap_ms() -> u64 {
    3000
}

/// Configuration for FlareSolverr Cloudflare bypass proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlareSolverrConfig {
    pub enabled: bool,
    pub url: String,
    pub max_timeout_ms: u64,
    #[serde(default = "default_true")]
    pub auto_start: bool,
}

impl Default for FlareSolverrConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: "http://localhost:8191/v1".to_string(),
            max_timeout_ms: 45_000,
            auto_start: true,
        }
    }
}

/// Live status of the local FlareSolverr process managed by Miiru.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlareSolverrManageStatus {
    pub installed: bool,
    pub running: bool,
    pub binary_path: String,
    pub message: String,
}

/// Subtitle providers (e.g. Jimaku.cc) and subtitle rendering preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleProviderConfig {
    pub jimaku_enabled: bool,
    pub jimaku_api_key: String,
    pub jimaku_base_url: String,
    pub auto_load_japanese: bool,
    pub strip_ass_tags: bool,
    pub font_size_px: u32,
    pub bottom_offset_px: u32,
    #[serde(default = "default_text_color")]
    pub text_color: String,
    #[serde(default = "default_text_opacity")]
    pub text_opacity: u32,
    #[serde(default = "default_bg_color")]
    pub background_color: String,
    #[serde(default = "default_bg_opacity")]
    pub background_opacity: u32,
    #[serde(default = "default_outline_color")]
    pub outline_color: String,
    #[serde(default = "default_outline_width")]
    pub outline_width_px: u32,
    #[serde(default)]
    pub blur_subtitles: bool,
    #[serde(default)]
    pub highlight_learning_grammar: bool,
    #[serde(default)]
    pub show_pitch_accent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anki_highlights: Option<mining::AnkiHighlights>,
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
            bottom_offset_px: 16,
            text_color: default_text_color(),
            text_opacity: default_text_opacity(),
            background_color: default_bg_color(),
            background_opacity: default_bg_opacity(),
            outline_color: default_outline_color(),
            outline_width_px: default_outline_width(),
            blur_subtitles: false,
            highlight_learning_grammar: false,
            show_pitch_accent: false,
            anki_highlights: None,
        }
    }
}

impl SubtitleProviderConfig {
    /// Generates inline CSS styles for each subtitle line using configured colors, opacity, and outline.
    pub fn line_css(&self) -> String {
        let fg = hex_to_rgba(&self.text_color, self.text_opacity.clamp(10, 100), (255, 255, 255));
        let bg = hex_to_rgba(
            &self.background_color,
            self.background_opacity.clamp(0, 100),
            (15, 15, 22),
        );
        let outline = hex_to_rgba(&self.outline_color, 95, (0, 0, 0));
        let w = self.outline_width_px.min(6);
        let shadow = if w == 0 {
            "none".to_string()
        } else {
            format!(
                "-{w}px -{w}px 2px {outline}, {w}px -{w}px 2px {outline}, -{w}px {w}px 2px {outline}, {w}px {w}px 2px {outline}, 0 2px 6px {outline}"
            )
        };
        format!(
            "color: {fg}; background-color: {bg}; text-shadow: {shadow}; font-size: {}px;",
            self.font_size_px.clamp(12, 80)
        )
    }
}

fn hex_to_rgba(hex: &str, opacity_pct: u32, fallback: (u8, u8, u8)) -> String {
    let clean = hex.trim().trim_start_matches('#');
    let (r, g, b) = if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).unwrap_or(fallback.0);
        let g = u8::from_str_radix(&clean[2..4], 16).unwrap_or(fallback.1);
        let b = u8::from_str_radix(&clean[4..6], 16).unwrap_or(fallback.2);
        (r, g, b)
    } else {
        fallback
    };
    let alpha = (opacity_pct.min(100) as f32) / 100.0;
    format!("rgba({r}, {g}, {b}, {alpha:.2})")
}

/// How automatic speed controls behave inside detected Opening / Ending segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OpEdSpeedMode {
    /// Follow the regular non-dialogue fast-forward setting inside OP/ED gaps.
    #[default]
    MatchSilence,
    /// Never auto-fast-forward openings or endings, even when silence fast-forward is enabled.
    DoNotFastForward,
    /// Use a dedicated playback speed (`op_ed_speed_rate`) during detected openings and endings.
    CustomSpeed,
}

fn default_op_ed_speed_rate() -> f64 {
    3.0
}

/// Persisted placement of player control bar items across bar zones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerBarLayoutConfig {
    pub left: Vec<String>,
    pub right: Vec<String>,
    pub popover: Vec<String>,
    pub hidden: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerKind {
    #[default]
    Aikyatchi,
    Airplane,
}

/// Playback and streaming cache preferences, plus mining media defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralPreferences {
    pub player_kind: PlayerKind,
    pub stream_cache_mb: u64,
    pub default_playback_rate: f64,
    #[serde(default = "default_true")]
    pub audio_normalization: bool,
    #[serde(default = "default_true")]
    pub pause_on_subtitle_hover: bool,
    #[serde(default = "default_true")]
    pub auto_fetch_subtitles: bool,
    #[serde(default)]
    pub show_seek_buttons: bool,
    #[serde(default = "default_true")]
    pub auto_hide_controls: bool,
    #[serde(default = "default_hide_timeout")]
    pub controls_hide_timeout_sec: u32,
    #[serde(default = "default_true")]
    pub transparent_control_bar: bool,
    #[serde(default)]
    pub pitch_black_video_borders: bool,
    #[serde(default = "default_true")]
    pub show_stream_info: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_bar_layout: Option<PlayerBarLayoutConfig>,
    pub step_seconds: f64,
    #[serde(default)]
    pub auto_fast_forward_silence: bool,
    #[serde(default = "default_silence_ff_rate")]
    pub fast_forward_silence_rate: f64,
    #[serde(default = "default_silence_min_gap_ms")]
    pub fast_forward_min_gap_ms: u64,
    #[serde(default)]
    pub op_ed_speed_mode: OpEdSpeedMode,
    #[serde(default = "default_op_ed_speed_rate")]
    pub op_ed_speed_rate: f64,
    #[serde(default)]
    pub auto_pause_at_cue_end: bool,
    #[serde(default = "default_true")]
    pub show_chapters: bool,
    #[serde(default = "default_true")]
    pub highlight_op_ed: bool,
    #[serde(default)]
    pub autoplay_next: bool,
    #[serde(default)]
    pub auto_skip_opening: bool,
    #[serde(default)]
    pub auto_skip_ending: bool,
    pub ankiconnect_url: String,
    pub mining_audio_padding_ms: u64,
    pub mining_screenshot_format: String,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_update_ref: Option<String>,
}

impl Default for GeneralPreferences {
    fn default() -> Self {
        Self {
            player_kind: PlayerKind::default(),
            stream_cache_mb: 256,
            default_playback_rate: 1.0,
            audio_normalization: true,
            pause_on_subtitle_hover: true,
            auto_fetch_subtitles: true,
            show_seek_buttons: false,
            auto_hide_controls: true,
            controls_hide_timeout_sec: default_hide_timeout(),
            transparent_control_bar: true,
            pitch_black_video_borders: false,
            show_stream_info: true,
            player_bar_layout: None,
            step_seconds: 5.0,
            auto_fast_forward_silence: false,
            fast_forward_silence_rate: default_silence_ff_rate(),
            fast_forward_min_gap_ms: default_silence_min_gap_ms(),
            op_ed_speed_mode: OpEdSpeedMode::MatchSilence,
            op_ed_speed_rate: default_op_ed_speed_rate(),
            auto_pause_at_cue_end: false,
            show_chapters: true,
            highlight_op_ed: true,
            autoplay_next: false,
            auto_skip_opening: false,
            auto_skip_ending: false,
            ankiconnect_url: "http://127.0.0.1:8765".to_string(),
            mining_audio_padding_ms: 250,
            mining_screenshot_format: "webp".to_string(),
            auto_check_updates: true,
            dismissed_update_ref: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Updating,
    RestartRequired,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub current_version: String,
    pub current_commit: String,
    pub current_commit_short: String,
    pub repo: String,
    pub branch: String,
    pub is_installed_client: bool,
    pub can_auto_update: bool,
    pub update_available: bool,
    pub update_kind: Option<String>,
    pub latest_version: Option<String>,
    pub latest_commit: Option<String>,
    pub latest_commit_short: Option<String>,
    pub latest_commit_message: Option<String>,
    pub latest_commit_date: Option<String>,
    pub release_url: Option<String>,
    pub compare_url: Option<String>,
    pub state: UpdateState,
    pub dismissed: bool,
    pub last_checked_at: Option<String>,
    pub last_error: Option<String>,
    pub progress_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissUpdateRequest {
    pub update_ref: String,
}

fn default_watch_together_display_name() -> String {
    "Learner".to_string()
}

/// Configuration for connecting to a centralized Watch Together server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchTogetherConfig {
    pub use_shinchoku: Option<bool>,
    pub url: String,
    pub api_key: String,
    pub client_id: String,
    #[serde(default = "default_watch_together_display_name")]
    pub display_name: String,
}

impl Default for WatchTogetherConfig {
    fn default() -> Self {
        Self {
            use_shinchoku: None,
            url: String::new(),
            api_key: String::new(),
            client_id: String::new(),
            display_name: default_watch_together_display_name(),
        }
    }
}

impl WatchTogetherConfig {
    pub fn uses_shinchoku(&self) -> bool {
        // Older settings stored only a standalone URL and API key.
        self.use_shinchoku
            .unwrap_or_else(|| self.url.trim().is_empty() && self.api_key.trim().is_empty())
    }

    pub fn is_configured(&self, shinchoku: &shinchoku::ShinchokuConfig) -> bool {
        if self.uses_shinchoku() {
            shinchoku.is_configured()
        } else {
            !self.url.trim().is_empty() && !self.api_key.trim().is_empty()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpAccessMode {
    #[default]
    ReadOnly,
    ReadWrite,
}

impl McpAccessMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::ReadWrite => "read_write",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "read_write" => Self::ReadWrite,
            _ => Self::ReadOnly,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpSettings {
    pub enabled: bool,
    pub access_mode: McpAccessMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_prefix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlayerRemoteCommand {
    OpenEpisode {
        magnet_or_url: String,
        torrent_title: String,
        file_id: usize,
        timestamp_ms: u64,
    },
    Play,
    Pause,
    Seek {
        position_sec: f64,
    },
}

/// Full persisted application settings (scoped per user when accounts are added).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavSection {
    #[default]
    Search,
    Library,
    Player,
    Study,
    Statistics,
    Settings,
}

impl NavSection {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Library => "library",
            Self::Player => "player",
            Self::Study => "study",
            Self::Statistics => "statistics",
            Self::Settings => "settings",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "search" => Some(Self::Search),
            "library" => Some(Self::Library),
            "player" => Some(Self::Player),
            "study" => Some(Self::Study),
            "statistics" | "stats" => Some(Self::Statistics),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NavVisibility {
    #[serde(default = "default_true")]
    pub search: bool,
    #[serde(default = "default_true")]
    pub library: bool,
    #[serde(default = "default_true")]
    pub player: bool,
    #[serde(default = "default_true")]
    pub study: bool,
    #[serde(default = "default_true")]
    pub statistics: bool,
}

impl Default for NavVisibility {
    fn default() -> Self {
        Self {
            search: true,
            library: true,
            player: true,
            study: true,
            statistics: true,
        }
    }
}

impl NavVisibility {
    pub fn is_visible(&self, section: NavSection) -> bool {
        match section {
            NavSection::Search => self.search,
            NavSection::Library => self.library,
            NavSection::Player => self.player,
            NavSection::Study => self.study,
            NavSection::Statistics => self.statistics,
            NavSection::Settings => true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    #[default]
    Default,
    Compact,
}

impl UiDensity {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Compact => "compact",
        }
    }

    pub fn from_key(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFontScale {
    Small,
    #[default]
    Default,
    Large,
}

impl UiFontScale {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Default => "default",
            Self::Large => "large",
        }
    }

    pub fn from_key(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "small" => Self::Small,
            "large" => Self::Large,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPreferences {
    pub nav: NavVisibility,
    pub default_landing: NavSection,
    pub density: UiDensity,
    #[serde(default)]
    pub font_scale: UiFontScale,
    #[serde(default = "default_true")]
    pub show_episode_difficulty: bool,
    #[serde(default)]
    pub welcome_completed: bool,
    #[serde(default)]
    pub snow_effect: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            nav: NavVisibility::default(),
            default_landing: NavSection::Search,
            density: UiDensity::Default,
            font_scale: UiFontScale::Default,
            show_episode_difficulty: true,
            welcome_completed: false,
            snow_effect: false,
        }
    }
}

impl UiPreferences {
    pub fn resolved_landing(&self) -> NavSection {
        if self.nav.is_visible(self.default_landing) {
            self.default_landing
        } else {
            for candidate in [
                NavSection::Search,
                NavSection::Library,
                NavSection::Player,
                NavSection::Study,
                NavSection::Statistics,
            ] {
                if self.nav.is_visible(candidate) {
                    return candidate;
                }
            }
            NavSection::Settings
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeReadiness {
    pub info_hash: String,
    pub file_id: usize,
    pub total_words: u32,
    pub known_words: u32,
    pub known_pct: u8,
    pub learning_grammar_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemeId,
    pub trackers: Vec<TrackerConfig>,
    pub flaresolverr: FlareSolverrConfig,
    pub subtitles: SubtitleProviderConfig,
    pub general: GeneralPreferences,
    #[serde(default)]
    pub mining: mining::MiningSettings,
    #[serde(default)]
    pub binds: binds::Bindings,
    #[serde(default, alias = "atsumaru")]
    pub watch_together: WatchTogetherConfig,
    #[serde(default)]
    pub shinchoku: shinchoku::ShinchokuConfig,
    #[serde(default)]
    pub study: grammar::StudySettings,
    #[serde(default)]
    pub mcp: McpSettings,
    #[serde(default)]
    pub ui: UiPreferences,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsBackup {
    #[serde(flatten)]
    pub settings: AppSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kana_trainer: Option<kana::Trainer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grammar_trainer: Option<grammar::GrammarTrainerState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conjugation_trainer: Option<conjugation::ConjugationTrainer>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeId::CatppuccinMocha,
            trackers: default_trackers(),
            flaresolverr: FlareSolverrConfig::default(),
            subtitles: SubtitleProviderConfig::default(),
            general: GeneralPreferences::default(),
            mining: mining::MiningSettings::default(),
            binds: binds::Bindings::new(),
            watch_together: WatchTogetherConfig::default(),
            shinchoku: shinchoku::ShinchokuConfig::default(),
            study: grammar::StudySettings::default(),
            mcp: McpSettings::default(),
            ui: UiPreferences::default(),
        }
    }
}

impl AppSettings {
    pub fn watch_together_configured(&self) -> bool {
        self.watch_together.is_configured(&self.shinchoku)
    }

    pub fn anki_highlights(&self) -> mining::AnkiHighlights {
        self.subtitles
            .anki_highlights
            .clone()
            .unwrap_or_else(|| mining::AnkiHighlights {
                enabled: self.mining.highlight_mined_words,
                ..Default::default()
            })
    }
}

/// Default built-in source: direct magnet links only. External trackers are configured
/// by the user in Settings or loaded from a local gitignored config file.
pub fn default_trackers() -> Vec<TrackerConfig> {
    vec![TrackerConfig {
        id: "magnet".to_string(),
        name: "Magnet Links".to_string(),
        kind: TrackerKind::Magnet,
        base_url: "magnet:".to_string(),
        enabled: true,
        use_flaresolverr: false,
        api_key: None,
        categories: None,
        is_builtin: true,
    }]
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_sec: Option<f64>,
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
    #[serde(default)]
    pub subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub subtitle_offset_ms: i64,
    #[serde(default)]
    pub secondary_subtitle_track: Option<String>,
    #[serde(default)]
    pub secondary_subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub secondary_subtitle_offset_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackHeartbeatRequest {
    #[serde(flatten)]
    pub heartbeat: PlaybackHeartbeat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_sync: Option<PlaybackSubtitleSync>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", content = "revision", rename_all = "snake_case")]
pub enum PlaybackSubtitleSync {
    Full(String),
    Reuse(String),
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
    #[serde(default)]
    pub subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub subtitle_offset_ms: i64,
    #[serde(default)]
    pub secondary_subtitle_track: Option<String>,
    #[serde(default)]
    pub secondary_subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub secondary_subtitle_offset_ms: i64,
    #[serde(default)]
    pub anime_title: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavouriteRecord {
    pub id: i64,
    pub user_id: String,
    pub anime_key: String,
    pub anime_title: String,
    pub torrent_title: String,
    pub magnet_or_url: String,
    pub tracker_id: Option<String>,
    pub page_url: Option<String>,
    pub size_formatted: Option<String>,
    pub cover_url: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertFavouriteRequest {
    pub torrent_title: String,
    pub magnet_or_url: String,
    #[serde(default)]
    pub tracker_id: Option<String>,
    #[serde(default)]
    pub page_url: Option<String>,
    #[serde(default)]
    pub size_formatted: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinedWordRecord {
    pub id: i64,
    pub anime_key: String,
    pub anime_title: String,
    pub info_hash: String,
    pub file_id: usize,
    pub file_name: String,
    pub episode_number: Option<u32>,
    pub note_id: u64,
    pub word: String,
    #[serde(default)]
    pub reading: Option<String>,
    pub sentence: String,
    pub timestamp_ms: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkedCueRecord {
    pub id: i64,
    pub anime_key: String,
    pub anime_title: String,
    pub info_hash: String,
    pub torrent_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub episode_number: Option<u32>,
    pub start_ms: u64,
    pub end_ms: u64,
    pub timestamp_ms: u64,
    pub sentence: String,
    #[serde(default)]
    pub secondary_text: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateBookmarkRequest {
    pub info_hash: String,
    pub torrent_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub episode_number: Option<u32>,
    pub start_ms: u64,
    pub end_ms: u64,
    pub timestamp_ms: u64,
    pub sentence: String,
    #[serde(default)]
    pub secondary_text: Option<String>,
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
pub struct SubtitleArchiveEntry {
    pub path: String,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoSeasonGroup {
    pub key: String,
    pub label: String,
    pub sort_key: (u8, u32, String),
    pub files: Vec<StreamFileEntry>,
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

fn default_playback_rate_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchTogetherTestResponse {
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub active_rooms: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchTogetherRoomSummary {
    pub room_id: String,
    pub host_client_id: String,
    pub host_name: String,
    pub torrent_title: String,
    #[serde(default)]
    pub anime_title: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    pub info_hash: String,
    pub file_id: usize,
    pub file_name: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub is_playing: bool,
    pub has_pin: bool,
    pub participant_count: usize,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateWatchTogetherRoomRequest {
    #[serde(default)]
    pub room_id: Option<String>,
    pub host_client_id: String,
    #[serde(default)]
    pub host_name: String,
    pub torrent_title: String,
    #[serde(default)]
    pub anime_title: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    pub magnet_or_url: String,
    pub info_hash: String,
    pub file_id: usize,
    pub file_name: String,
    #[serde(default)]
    pub position_sec: f64,
    #[serde(default)]
    pub duration_sec: f64,
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default = "default_playback_rate_one")]
    pub playback_rate: f64,
    #[serde(default)]
    pub subtitle_track: Option<String>,
    #[serde(default)]
    pub subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub subtitle_offset_ms: i64,
    #[serde(default)]
    pub secondary_subtitle_track: Option<String>,
    #[serde(default)]
    pub secondary_subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub secondary_subtitle_offset_ms: i64,
    #[serde(default)]
    pub use_pin: bool,
    #[serde(default)]
    pub regenerate_pin: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateWatchTogetherRoomResponse {
    pub room_id: String,
    pub has_pin: bool,
    pub pin_code: Option<String>,
    pub room: WatchTogetherRoomSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinWatchTogetherRoomRequest {
    pub client_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub pin_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JoinWatchTogetherRoomResponse {
    pub room_id: String,
    pub host_name: String,
    pub torrent_title: String,
    #[serde(default)]
    pub anime_title: Option<String>,
    pub magnet_or_url: String,
    pub info_hash: String,
    pub file_id: usize,
    pub file_name: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub is_playing: bool,
    pub playback_rate: f64,
    #[serde(default)]
    pub subtitle_track: Option<String>,
    #[serde(default)]
    pub subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub subtitle_offset_ms: i64,
    #[serde(default)]
    pub secondary_subtitle_track: Option<String>,
    #[serde(default)]
    pub secondary_subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub secondary_subtitle_offset_ms: i64,
    pub latest_event_id: u64,
    pub participant_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncWatchTogetherRoomRequest {
    pub client_id: String,
    #[serde(default)]
    pub display_name: String,
    pub position_sec: f64,
    #[serde(default)]
    pub duration_sec: f64,
    pub is_playing: bool,
    #[serde(default = "default_playback_rate_one")]
    pub playback_rate: f64,
    #[serde(default)]
    pub last_event_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausedPeerInfo {
    pub client_id: String,
    pub display_name: String,
    pub paused_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareMinedWordRequest {
    pub client_id: String,
    #[serde(default)]
    pub miner_name: String,
    pub card: mining::SharedMinedCard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedMinedWordEvent {
    pub event_id: u64,
    pub miner_client_id: String,
    pub miner_name: String,
    pub card: mining::SharedMinedCard,
    pub created_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchTogetherParticipant {
    pub client_id: String,
    pub display_name: String,
    pub position_sec: f64,
    pub is_playing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncWatchTogetherRoomResponse {
    pub room_id: String,
    pub participant_count: usize,
    pub leader_position_sec: f64,
    pub leader_is_playing: bool,
    pub lag_sec: f64,
    pub recommended_playback_rate: Option<f64>,
    pub peers_paused_over_20s: Vec<PausedPeerInfo>,
    pub latest_event_id: u64,
    pub new_mined_events: Vec<SharedMinedWordEvent>,
    #[serde(default)]
    pub participants: Vec<WatchTogetherParticipant>,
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

/// Extracts an anime episode number from common release filenames (e.g. `- 01`, `S01E01`, `EP01`, `[01]`, `第01話`).
pub fn parse_episode_number(filename: &str) -> Option<u32> {
    let base = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    let stem = base
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(base);

    // 1. SxxEyy / Exx / EPxx patterns
    let bytes = stem.as_bytes();
    for i in 0..bytes.len() {
        let ch = bytes[i].to_ascii_lowercase();
        let at_boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if ch == b's' && at_boundary {
            let mut j = i + 1;
            let mut s_digits = 0usize;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                s_digits += 1;
                j += 1;
            }
            if s_digits > 0 && j < bytes.len() && bytes[j].eq_ignore_ascii_case(&b'e') {
                j += 1;
                if let Some(ep) = take_leading_digits(&stem[j..], 1..=3) {
                    return Some(ep);
                }
            }
        }
        if ch == b'e' && at_boundary {
            let mut j = i + 1;
            if j < bytes.len() && bytes[j].eq_ignore_ascii_case(&b'p') {
                j += 1;
            }
            while j < bytes.len() && matches!(bytes[j], b' ' | b'.' | b'_') {
                j += 1;
            }
            if let Some(ep) = take_leading_digits(&stem[j..], 1..=3) {
                return Some(ep);
            }
        }
    }

    // 2. Japanese counter 第01話 or 01話
    if let Some(idx) = stem.find('話') {
        let before = &stem[..idx];
        let digits: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if !digits.is_empty() && digits.len() <= 3 {
            if let Ok(ep) = digits.parse::<u32>() {
                return Some(ep);
            }
        }
    }

    // 3. Dash separator `- 01` or `- 01v2` outside brackets
    let stripped_brackets = strip_non_numeric_brackets(stem);
    let mut dash_candidate = None;
    for (idx, _) in stripped_brackets.match_indices('-') {
        let after = stripped_brackets[idx + 1..].trim_start();
        if let Some(ep) = parse_episode_token(after) {
            dash_candidate = Some(ep);
        }
    }
    if dash_candidate.is_some() {
        return dash_candidate;
    }

    // 4. Fallback: standalone 1-3 digit token (excluding resolutions, codecs, years, audio channels)
    let normalized = stem.replace(['_', '.', '[', ']', '(', ')'], " ");
    let mut tokens = normalized.split_whitespace().peekable();
    while let Some(tok) = tokens.next() {
        let lower = tok.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "op" | "ed" | "ncop" | "nced" | "pv" | "cm" | "ova" | "oav" | "sp" | "special"
        ) {
            continue;
        }
        if let Some(ep) = parse_episode_token(tok) {
            if !(1900..=2100).contains(&ep) {
                return Some(ep);
            }
        }
    }

    None
}

fn take_leading_digits(s: &str, len_range: std::ops::RangeInclusive<usize>) -> Option<u32> {
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !len_range.contains(&digits.len()) {
        return None;
    }
    let rest = &s[digits.len()..];
    // Reject if followed immediately by letters other than v2/v3 version tag
    if let Some(next) = rest.chars().next() {
        if next.is_ascii_alphabetic() && !next.eq_ignore_ascii_case(&'v') {
            return None;
        }
    }
    digits.parse().ok()
}

fn parse_episode_token(s: &str) -> Option<u32> {
    let tok = s.split([' ', '.', '_', '(', '[', '-']).next().unwrap_or(s);
    let digits: String = tok.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = tok[digits.len()..].to_ascii_lowercase();
    if rest.is_empty()
        || (rest.starts_with('v')
            && rest.len() >= 2
            && rest[1..].chars().all(|c| c.is_ascii_digit()))
    {
        digits.parse::<u32>().ok()
    } else {
        None
    }
}

fn strip_non_numeric_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '[' || ch == '(' {
            let close = if ch == '[' { ']' } else { ')' };
            let mut inner = String::new();
            for c in chars.by_ref() {
                if c == close {
                    break;
                }
                inner.push(c);
            }
            let trimmed = inner.trim();
            if !trimmed.is_empty()
                && trimmed.len() <= 3
                && trimmed.chars().all(|c| c.is_ascii_digit())
            {
                out.push(' ');
                out.push_str(trimmed);
                out.push(' ');
            } else {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Natural alphanumeric ordering for filenames so episode 2 comes before episode 10.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn take_digits(bytes: &[u8]) -> (&[u8], &[u8]) {
        let end = bytes.iter().position(|b| !b.is_ascii_digit()).unwrap_or(bytes.len());
        bytes.split_at(end)
    }

    fn significant_digits(digits: &[u8]) -> &[u8] {
        let start = digits.iter().position(|&b| b != b'0').unwrap_or(digits.len());
        &digits[start..]
    }

    let (mut left, mut right) = (a.as_bytes(), b.as_bytes());
    while let (Some(&first), Some(&second)) = (left.first(), right.first()) {
        let order = if first.is_ascii_digit() && second.is_ascii_digit() {
            let (left_digits, left_rest) = take_digits(left);
            let (right_digits, right_rest) = take_digits(right);
            left = left_rest;
            right = right_rest;
            let left_value = significant_digits(left_digits);
            let right_value = significant_digits(right_digits);
            left_value.len().cmp(&right_value.len())
                .then_with(|| left_value.cmp(right_value))
                .then_with(|| left_digits.len().cmp(&right_digits.len()))
        } else {
            left = &left[1..];
            right = &right[1..];
            first.to_ascii_lowercase().cmp(&second.to_ascii_lowercase())
        };
        if !order.is_eq() {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

/// Extracts a season number from folder names, torrent filenames, or subtitle titles
/// (e.g. `S01E01`, `Season 2`, `2nd Season`, `S2`, `第2期`).
pub fn parse_season_number(raw: &str) -> Option<u32> {
    raw.rsplit(['/', '\\']).find_map(season_in_component)
}

fn season_in_component(raw: &str) -> Option<u32> {
    let lower = raw.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    let mut standalone = None;
    for (i, &byte) in bytes.iter().enumerate() {
        if byte != b's' || (i > 0 && bytes[i - 1].is_ascii_alphanumeric()) {
            continue;
        }
        let start = i + 1;
        let end = start + bytes[start..].iter().take_while(|b| b.is_ascii_digit()).count();
        if !(1..=3).contains(&(end - start)) {
            continue;
        }
        let Ok(season @ 0..=30) = lower[start..end].parse::<u32>() else {
            continue;
        };
        if bytes.get(end) == Some(&b'e') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
            return Some(season);
        }
        if !bytes.get(end).is_some_and(u8::is_ascii_alphanumeric) {
            standalone.get_or_insert(season);
        }
    }
    if standalone.is_some() {
        return standalone;
    }

    let mut previous = "";
    let mut words = lower.split(|ch: char| !ch.is_alphanumeric()).filter(|w| !w.is_empty()).peekable();
    while let Some(word) = words.next() {
        if word == "season" {
            if let Some(n @ 0..=30) = words.peek().and_then(|w| w.parse::<u32>().ok()) {
                return Some(n);
            }
            for suffix in ["st", "nd", "rd", "th"] {
                if let Some(n @ 1..=30) = previous.strip_suffix(suffix).and_then(|w| w.parse::<u32>().ok()) {
                    return Some(n);
                }
            }
        }
        previous = word;
    }

    // 3. Japanese `第2期` / `2期`
    if let Some(idx) = raw.find('期') {
        let before = &raw[..idx];
        let digits: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(n) = digits.parse::<u32>() {
            if (1..=30).contains(&n) {
                return Some(n);
            }
        }
    }

    None
}

pub fn is_special_or_extra(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    for tok in ["ncop", "nced", "creditless", "pv", "teaser", "trailer", "menu"] {
        if has_token(&lower, tok) {
            return true;
        }
    }
    for tok in ["special", "specials", "ova", "oad", "ovas", "extra", "extras", "s00"] {
        if has_token(&lower, tok) {
            return true;
        }
    }
    false
}

/// Groups a torrent file path/name into a display section such as `Season 1`, `Specials / OVAs`, etc.
pub fn classify_video_group(path: &str) -> (String, String, (u8, u32, String)) {
    let lower = path.to_ascii_lowercase();
    for tok in ["ncop", "nced", "creditless", "pv", "teaser", "trailer", "menu"] {
        if has_token(&lower, tok) {
            return (
                "extras".to_string(),
                "OP / ED / Extras".to_string(),
                (2, 0, "extras".to_string()),
            );
        }
    }

    let season = parse_season_number(path);
    if season == Some(0) {
        return (
            "specials".to_string(),
            "Specials / OVAs".to_string(),
            (1, 0, "specials".to_string()),
        );
    }

    if let Some(season) = season.filter(|&s| s >= 1) {
        return (
            format!("season-{season}"),
            format!("Season {season}"),
            (0, season, String::new()),
        );
    }

    for tok in ["special", "specials", "ova", "oad", "ovas", "extra", "extras"] {
        if has_token(&lower, tok) {
            return (
                "specials".to_string(),
                "Specials / OVAs".to_string(),
                (1, 0, "specials".to_string()),
            );
        }
    }

    if let Some((folder, _)) = path.rsplit_once(['/', '\\']) {
        let top = folder.split(['/', '\\']).next().unwrap_or(folder).trim();
        if !top.is_empty() {
            let key = format!("dir-{}", top.to_ascii_lowercase());
            return (key.clone(), top.to_string(), (0, 900, key));
        }
    }

    (
        "episodes".to_string(),
        "Episodes".to_string(),
        (0, 1, String::new()),
    )
}

pub fn is_bonus_video(path: &str) -> bool {
    let (key, _, _) = classify_video_group(path);
    matches!(key.as_str(), "specials" | "extras")
}

/// Groups torrent video files by season/specials and sorts episodes within each group.
pub fn group_torrent_videos(files: &[StreamFileEntry]) -> Vec<VideoSeasonGroup> {
    let has_video = files.iter().any(|f| f.is_video);
    let videos: Vec<StreamFileEntry> = files
        .iter()
        .filter(|f| !has_video || f.is_video)
        .cloned()
        .collect();

    let mut groups: Vec<VideoSeasonGroup> = Vec::new();
    for file in videos {
        let (key, label, sort_key) = classify_video_group(&file.name);
        if let Some(existing) = groups.iter_mut().find(|g| g.key == key) {
            existing.files.push(file);
        } else {
            groups.push(VideoSeasonGroup {
                key,
                label,
                sort_key,
                files: vec![file],
            });
        }
    }

    for g in &mut groups {
        g.files.sort_by(|a, b| {
            let ea = parse_episode_number(&a.name).unwrap_or(u32::MAX);
            let eb = parse_episode_number(&b.name).unwrap_or(u32::MAX);
            ea.cmp(&eb).then_with(|| natural_cmp(&a.name, &b.name))
        });
    }
    groups.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    groups
}

/// Sorts torrent files in canonical Season -> Episode order for Next/Previous episode navigation.
pub fn sort_stream_files_for_playback(files: &mut [StreamFileEntry]) {
    files.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    files.sort_by_cached_key(|file| (
        !file.is_video,
        classify_video_group(&file.name).2,
        parse_episode_number(&file.name).unwrap_or(u32::MAX),
    ));
}

/// Selects the starting video file when opening an anime torrent for the first time,
/// preferring Season 1 Episode 1 rather than specials, later seasons, or largest file size.
pub fn select_initial_video_file(files: &[StreamFileEntry]) -> usize {
    let videos: Vec<&StreamFileEntry> = files.iter().filter(|f| f.is_video).collect();
    if videos.is_empty() {
        return files.first().map(|f| f.file_id).unwrap_or(0);
    }

    videos
        .into_iter()
        .min_by(|a, b| {
            let rank = |f: &StreamFileEntry| {
                let (_, _, group_key) = classify_video_group(&f.name);
                let ep_rank = match parse_episode_number(&f.name) {
                    Some(ep) if ep >= 1 => (0u8, ep),
                    Some(ep) => (1u8, ep),
                    None => (2u8, u32::MAX),
                };
                (group_key, ep_rank)
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| natural_cmp(&a.name, &b.name))
        })
        .map(|f| f.file_id)
        .unwrap_or(0)
}

pub fn is_subtitle_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".ass")
        || lower.ends_with(".ssa")
        || lower.ends_with(".srt")
        || lower.ends_with(".vtt")
}

pub fn is_archive_filename(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".zip")
}

fn leading_bracket_tag(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    let rest = trimmed.strip_prefix('[')?;
    let end = rest.find(']')?;
    let tag = rest[..end].trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag)
    }
}

fn has_token(haystack_lower: &str, token: &str) -> bool {
    haystack_lower.match_indices(token).any(|(idx, _)| {
        let bytes = haystack_lower.as_bytes();
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let end = idx + token.len();
        let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        before_ok && after_ok
    })
}

fn entry_season_marker(entry: &JimakuEntry) -> Option<u32> {
    let combined = format!(
        "{} {} {}",
        entry.name,
        entry.english_name.as_deref().unwrap_or(""),
        entry.japanese_name.as_deref().unwrap_or("")
    );
    if let Some(s) = parse_season_number(&combined) {
        return Some(s);
    }
    let check = |raw: &str| -> Option<u32> {
        let trimmed = raw.trim();
        let last = trimmed.split_whitespace().last()?;
        if let Ok(n) = last.parse::<u32>() {
            if (2..=20).contains(&n) {
                return Some(n);
            }
        }
        match last.to_ascii_uppercase().as_str() {
            "II" => Some(2),
            "III" => Some(3),
            "IV" => Some(4),
            "V" => Some(5),
            _ => None,
        }
    };
    check(&entry.name)
        .or_else(|| entry.english_name.as_deref().and_then(check))
        .or_else(|| entry.japanese_name.as_deref().and_then(check))
}

fn is_spinoff_or_special_entry(entry: &JimakuEntry) -> bool {
    let lower = format!(
        "{} {} {}",
        entry.name,
        entry.english_name.as_deref().unwrap_or(""),
        entry.japanese_name.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    for tok in [
        "ova",
        "oad",
        "movie",
        "recap",
        "special",
        "picture drama",
        "short",
    ] {
        if has_token(&lower, tok) {
            return true;
        }
    }
    false
}

/// Ranks Jimaku series entries by matching season number and demoting spin-offs/movies/OVAs
/// unless explicitly present in `context_name`.
pub fn rank_jimaku_entries(
    entries: &[JimakuEntry],
    target_season: Option<u32>,
    context_name: &str,
) -> Vec<JimakuEntry> {
    let want_special = is_special_or_extra(context_name);
    let mut scored: Vec<(i32, usize, &JimakuEntry)> = entries
        .iter()
        .enumerate()
        .map(|(idx, e)| {
            let mut score = 0i32;
            let entry_season = entry_season_marker(e);
            let is_spin = is_spinoff_or_special_entry(e);
            let lower = format!(
                "{} {}",
                e.name,
                e.english_name.as_deref().unwrap_or("")
            )
            .to_ascii_lowercase();

            if is_spin && !want_special {
                score -= 70;
            }

            match target_season {
                None | Some(1) => match entry_season {
                    None | Some(1) => score += 100,
                    Some(_) => score -= 80,
                },
                Some(s) => match entry_season {
                    Some(es) if es == s => score += 120,
                    None | Some(1) => {
                        // Base entry is preferred fallback over wrong seasons because complete-series packs live there
                        if s >= 3 && (lower.contains("final") || lower.contains("kanketsu")) {
                            score += 60;
                        } else {
                            score += 15;
                        }
                    }
                    Some(_) => score -= 80,
                },
            }
            if lower.contains("part 2") || lower.contains("part.2") {
                score -= 10;
            }
            (score, idx, e)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, e)| e.clone()).collect()
}

/// Ranks Jimaku subtitle candidates for an anime release and episode, preferring matching
/// BD/web release codecs and sources while demoting broadcast CC/SDH/AT-X/lyrics tracks.
/// Includes `.zip` subtitle packs at lower priority so episodes packed in `.zip` archives also work.
pub fn rank_jimaku_files(
    files: &[JimakuFile],
    target_ep: Option<u32>,
    context_name: &str,
) -> Vec<JimakuFile> {
    rank_jimaku_files_with_season(files, parse_season_number(context_name), target_ep, context_name)
}

pub fn rank_jimaku_files_with_season(
    files: &[JimakuFile],
    target_season: Option<u32>,
    target_ep: Option<u32>,
    context_name: &str,
) -> Vec<JimakuFile> {
    let valid_files: Vec<&JimakuFile> = files
        .iter()
        .filter(|f| {
            let lower = f.name.to_ascii_lowercase();
            (is_subtitle_filename(&lower) || is_archive_filename(&lower))
                && !lower.contains("lyrics")
                && !lower.contains("op & ed")
        })
        .collect();
    if valid_files.is_empty() {
        return Vec::new();
    }

    let loose: Vec<&JimakuFile> = valid_files
        .iter()
        .copied()
        .filter(|f| is_subtitle_filename(&f.name))
        .collect();
    let archives: Vec<&JimakuFile> = valid_files
        .iter()
        .copied()
        .filter(|f| is_archive_filename(&f.name))
        .collect();

    let filtered_loose: Vec<&JimakuFile> = if let Some(ep) = target_ep {
        let ep_matched: Vec<&JimakuFile> = loose
            .iter()
            .copied()
            .filter(|f| parse_episode_number(&f.name) == Some(ep))
            .collect();
        if ep_matched.is_empty() {
            Vec::new()
        } else {
            ep_matched
        }
    } else {
        loose
    };

    let ctx_lower = context_name.to_ascii_lowercase();
    let score_name = |name_lower: &str, is_zip: bool| -> i32 {
        let mut score = if is_zip { -35 } else { 0 };

        if let Some(ts) = target_season {
            if let Some(fs) = parse_season_number(name_lower) {
                if fs == ts {
                    if ts >= 2 {
                        score += 45;
                    }
                } else if !is_zip {
                    score -= 80;
                }
            }
        }

        if is_zip {
            if name_lower.contains("complete")
                || name_lower.contains("season")
                || name_lower.contains("episode")
                || name_lower.contains("all")
            {
                score += 20;
            }
        }

        for codec in ["opus", "flac", "hevc", "x265", "av1"] {
            if has_token(&ctx_lower, codec) && has_token(name_lower, codec) {
                score += 25;
            }
        }
        for source in [
            "bd",
            "bdrip",
            "bluray",
            "webrip",
            "web-dl",
            "web",
            "hdtv",
            "dvdrip",
            "remux",
        ] {
            if has_token(&ctx_lower, source) && has_token(name_lower, source) {
                score += 15;
            }
        }
        if let Some(tag) = leading_bracket_tag(name_lower) {
            if leading_bracket_tag(&ctx_lower) == Some(tag) || has_token(&ctx_lower, tag) {
                score += 15;
            }
        }
        if name_lower.contains("[cc]") || name_lower.contains("[sdh]") {
            score -= 30;
        }
        if has_token(name_lower, "at-x") && !has_token(&ctx_lower, "at-x") {
            score -= 45;
        }
        if name_lower.contains("jpn, eng") || name_lower.contains("eng, jpn") {
            score -= 25;
        }
        if name_lower.ends_with(".srt") || name_lower.ends_with(".ass") {
            score += 5;
        }

        score
    };

    let mut scored: Vec<(i32, &JimakuFile)> = filtered_loose
        .into_iter()
        .chain(archives)
        .map(|f| (score_name(&f.name.to_ascii_lowercase(), is_archive_filename(&f.name)), f))
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().map(|(_, f)| f.clone()).collect()
}

/// Ranks subtitle files extracted from inside a `.zip` archive pack against `(target_season, target_ep)`.
pub fn rank_subtitle_archive_entries<'a>(
    entries: &'a [SubtitleArchiveEntry],
    target_season: Option<u32>,
    target_ep: Option<u32>,
    context_name: &str,
) -> Vec<&'a SubtitleArchiveEntry> {
    let ctx_lower = context_name.to_ascii_lowercase();
    let mut scored: Vec<(i32, usize, &'a SubtitleArchiveEntry)> = entries
        .iter()
        .enumerate()
        .map(|(idx, e)| {
            let lower = e.path.to_ascii_lowercase();
            let mut score = 0i32;

            if lower.contains("lyrics") || lower.contains("op & ed") || lower.contains("ncop") || lower.contains("nced") {
                score -= 100;
            }

            if let Some(ep) = target_ep {
                if e.episode == Some(ep) {
                    score += 120;
                } else if e.episode.is_some() {
                    score -= 80;
                }
            }

            if let Some(ts) = target_season {
                if e.season == Some(ts) {
                    score += 80;
                } else if let Some(es) = e.season {
                    if es != ts {
                        score -= 90;
                    }
                }
            }

            for codec in ["opus", "flac", "hevc", "x265", "av1"] {
                if has_token(&ctx_lower, codec) && has_token(&lower, codec) {
                    score += 15;
                }
            }
            for source in [
                "bd",
                "bdrip",
                "bluray",
                "webrip",
                "web-dl",
                "web",
                "hdtv",
                "dvdrip",
                "remux",
            ] {
                if has_token(&ctx_lower, source) && has_token(&lower, source) {
                    score += 10;
                }
            }
            if let Some(tag) = leading_bracket_tag(&lower) {
                if leading_bracket_tag(&ctx_lower) == Some(tag) || has_token(&ctx_lower, tag) {
                    score += 10;
                }
            }
            if lower.contains("[cc]") || lower.contains("[sdh]") {
                score -= 25;
            }
            if lower.ends_with(".srt") || lower.ends_with(".ass") {
                score += 5;
            }
            (score, idx, e)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, e)| e).collect()
}

fn is_episode_or_release_suffix(part: &str) -> bool {
    let trimmed = part.trim();
    if trimmed.is_empty() {
        return false;
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    let low = first.to_ascii_lowercase();
    let stripped = low.trim_start_matches(['e', 'p', 's', '#']);
    low.chars().next().is_some_and(|c| c.is_ascii_digit())
        || (!stripped.is_empty()
            && stripped.chars().next().is_some_and(|c| c.is_ascii_digit())
            && (low.starts_with("ep")
                || low.starts_with('e')
                || (low.starts_with('s') && low.contains('e'))
                || low.starts_with('#')))
        || matches!(
            low.as_str(),
            "batch"
                | "season"
                | "part"
                | "ova"
                | "oad"
                | "special"
                | "movie"
                | "1080p"
                | "720p"
                | "480p"
                | "2160p"
                | "bdrip"
                | "bluray"
                | "webrip"
                | "hevc"
        )
}

fn is_trailing_noise_token(token: &str) -> bool {
    let low = token.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "1080p"
            | "720p"
            | "540p"
            | "480p"
            | "2160p"
            | "4k"
            | "uhd"
            | "fhd"
            | "hd"
            | "bd"
            | "bdrip"
            | "bdremux"
            | "bluray"
            | "blu-ray"
            | "webrip"
            | "web-dl"
            | "webdl"
            | "web"
            | "hdtv"
            | "dvd"
            | "dvdrip"
            | "remux"
            | "repack"
            | "uncensored"
            | "hevc"
            | "avc"
            | "x265"
            | "x264"
            | "h264"
            | "h265"
            | "h.264"
            | "h.265"
            | "av1"
            | "xvid"
            | "flac"
            | "opus"
            | "aac"
            | "ac3"
            | "eac3"
            | "ddp"
            | "dts"
            | "truehd"
            | "alac"
            | "10bit"
            | "10-bit"
            | "8bit"
            | "8-bit"
            | "hi10"
            | "hi10p"
            | "hdr"
            | "hdr10"
            | "dv"
            | "multi"
            | "multi-sub"
            | "multisub"
            | "multisubs"
            | "dual"
            | "dual-audio"
            | "dualaudio"
            | "audio"
            | "sub"
            | "subs"
            | "dub"
            | "dubbed"
            | "subbed"
            | "raw"
            | "raws"
            | "complete"
            | "series"
            | "collection"
            | "batch"
            | "season"
            | "part"
            | "cour"
            | "ova"
            | "oad"
            | "ovas"
            | "special"
            | "specials"
            | "end"
            | "final"
            | "fin"
            | "reseed"
    ) {
        return true;
    }
    if (low.starts_with("ep") || (low.starts_with('e') && !low.starts_with("ed")))
        && low.chars().skip(1).any(|c| c.is_ascii_digit())
    {
        return true;
    }
    if low.starts_with('s')
        && low.chars().skip(1).all(|c| c.is_ascii_digit() || c == '-')
        && low.chars().any(|c| c.is_ascii_digit())
        && low.len() <= 7
    {
        return true;
    }
    if low.starts_with('s') && low.contains('e') && low.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    // Plain episode number or versioned episode number like `01` or `02v2`
    let base = low.split('v').next().unwrap_or("");
    !base.is_empty() && base.chars().all(|c| c.is_ascii_digit())
}

fn strip_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '[' | '(' | '【' => depth += 1,
            ']' | ')' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn clean_single_title_segment(segment: &str) -> String {
    let mut working = segment.trim();
    // If segment is a file path (e.g. "Season 1/Show - 01.mkv"), drop the directory prefix.
    if working.contains('\\')
        || (working.contains('/') && !working.contains(" / "))
    {
        let lower_w = working.to_ascii_lowercase();
        let ends_media = [".mkv", ".mp4", ".avi", ".webm", ".m4v", ".ts", ".srt", ".ass", ".ssa", ".vtt"]
            .iter()
            .any(|ext| lower_w.ends_with(ext));
        let starts_folder = ["season", "special", "extra", "ova", "oad", "movie"]
            .iter()
            .any(|p| lower_w.starts_with(p));
        if ends_media || starts_folder {
            working = working.rsplit(['/', '\\']).next().unwrap_or(working).trim();
        }
    }

    let no_brackets = strip_brackets(working);
    let mut trimmed = no_brackets.trim();
    let lower_trimmed = trimmed.to_ascii_lowercase();
    for ext in [".mkv", ".mp4", ".avi", ".webm", ".m4v", ".ts", ".srt", ".ass", ".ssa", ".vtt"] {
        if lower_trimmed.ends_with(ext) && trimmed.len() > ext.len() {
            trimmed = trimmed[..trimmed.len() - ext.len()].trim();
            break;
        }
    }

    let replaced = if trimmed.contains(' ') {
        trimmed.replace('_', " ")
    } else {
        trimmed.replace(['.', '_'], " ")
    };

    // Strip trailing ` - 01` / ` - Episode ...` segments while preserving hyphens in titles.
    let mut title_part = replaced.as_str();
    while let Some((left, right)) = title_part.rsplit_once(" - ") {
        if is_episode_or_release_suffix(right) {
            title_part = left.trim();
        } else {
            break;
        }
    }

    let mut words: Vec<&str> = title_part.split_whitespace().collect();
    while words.len() > 1 && is_trailing_noise_token(words.last().copied().unwrap_or("")) {
        words.pop();
    }
    words
        .join(" ")
        .trim_matches(['-', ':', '|', '/', ' '])
        .to_string()
}

/// Extracts all distinct anime title candidates from a noisy torrent or filename, splitting
/// multi-title aliases (`Title A | Title B`, `Title A / Title B`) and stripping codec/release tags.
pub fn extract_anime_title_candidates(raw: &str) -> Vec<String> {
    let no_brackets = strip_brackets(raw);
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    for pipe_part in no_brackets.split('|') {
        for piece in pipe_part.split(" / ") {
            let cleaned = clean_single_title_segment(piece);
            if cleaned.is_empty() {
                continue;
            }
            let key = cleaned.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                out.push(cleaned);
            }
        }
    }

    // Also try clean_single_title_segment directly on raw in case title aliases were inside brackets or paths
    if out.is_empty() {
        let fallback = clean_single_title_segment(raw);
        if !fallback.is_empty() {
            out.push(fallback);
        }
    }
    out
}

/// Generates clean search queries for Jimaku/AniList from torrent + filename, stripping codecs
/// (`AV1`, `x265`, `10-bit`, `FLAC`, `Complete Series`) and providing secondary aliases as fallbacks.
pub fn suggest_anime_search_queries(torrent_name: &str, file_name: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = Vec::new();

    for source in std::iter::once(torrent_name).chain(file_name) {
        for cand in extract_anime_title_candidates(source) {
            let key = cand.to_ascii_lowercase();
            if !seen.contains(&key) {
                seen.push(key);
                out.push(cand);
            }
        }
    }
    out
}

/// Determines whether playback is currently inside a non-dialogue subtitle gap long enough to
/// fast-forward, returning back to normal speed `lead_in_ms` (e.g. 300ms) before the next cue.
pub fn should_fast_forward_silence(
    cues: &[subtitles::SubtitleCue],
    cur_media_ms: u64,
    offset_ms: i64,
    duration_ms: u64,
    min_gap_ms: u64,
    lead_in_ms: u64,
) -> bool {
    if cues.is_empty() {
        return false;
    }
    let sub_t_i64 = (cur_media_ms as i64).saturating_add(offset_ms);
    if sub_t_i64 < 0 {
        // Before offset-adjusted start; check gap until first cue.
        let first_start = cues[0].start_ms;
        return first_start >= min_gap_ms && cur_media_ms >= 400;
    }
    let sub_t = sub_t_i64 as u64;

    let mut prev_end = 0;
    let mut next_start: Option<u64> = None;
    for cue in cues {
        if cue.end_ms < sub_t {
            prev_end = prev_end.max(cue.end_ms);
        } else if cue.start_ms > sub_t {
            next_start = Some(next_start.map_or(cue.start_ms, |next| next.min(cue.start_ms)));
        } else {
            return false;
        }
    }

    match next_start {
        Some(ns) => {
            let total_gap = ns.saturating_sub(prev_end);
            let remaining = ns.saturating_sub(sub_t);
            total_gap > min_gap_ms && remaining > lead_in_ms
        }
        None => {
            if duration_ms == 0 {
                return false;
            }
            let total_dur_sub = (duration_ms as i64).saturating_add(offset_ms).max(0) as u64;
            let total_gap = total_dur_sub.saturating_sub(prev_end);
            let remaining = total_dur_sub.saturating_sub(sub_t);
            total_gap > min_gap_ms && remaining > lead_in_ms
        }
    }
}

fn ramp_down_rate(target: f64, remaining_ms: Option<u64>, lead_in_ms: u64) -> Option<f64> {
    let target = target.clamp(1.1, 8.0);
    let Some(rem) = remaining_ms else {
        return Some(target);
    };
    if rem <= lead_in_ms {
        return None;
    }
    const RAMP_WINDOW_MS: u64 = 1_200;
    let into_ramp = rem.saturating_sub(lead_in_ms);
    if into_ramp >= RAMP_WINDOW_MS {
        return Some(target);
    }
    let t = (into_ramp as f64 / RAMP_WINDOW_MS as f64).clamp(0.0, 1.0);
    let eased = t * t * (3.0 - 2.0 * t);
    let rate = 1.08 + eased * (target - 1.08);
    Some((rate * 20.0).round() / 20.0)
}

/// Computes an automatic override playback rate (e.g. `Some(2.0)` or `Some(3.0)`) for the
/// current playback timestamp based on OP/ED speed preferences and non-dialogue gap settings.
/// Smoothly tapers speed down before returning to normal playback before the next cue.
/// Returns `None` when normal user playback speed should be used.
pub fn compute_auto_playback_rate(
    track: &subtitles::SubtitleTrack,
    segments: &[subtitles::SkipSegment],
    cur_media_ms: u64,
    offset_ms: i64,
    duration_ms: u64,
    prefs: &GeneralPreferences,
) -> Option<f64> {
    let in_op_ed = segments.iter().find(|seg| {
        let start_m = (seg.start_ms as i64 - offset_ms).max(0) as u64;
        let end_m = (seg.end_ms as i64 - offset_ms).max(0) as u64;
        cur_media_ms >= start_m && cur_media_ms < end_m
    });

    if let Some(seg) = in_op_ed {
        let end_m = (seg.end_ms as i64 - offset_ms).max(0) as u64;
        match prefs.op_ed_speed_mode {
            OpEdSpeedMode::DoNotFastForward => return None,
            OpEdSpeedMode::CustomSpeed => {
                let remaining = end_m.saturating_sub(cur_media_ms);
                return ramp_down_rate(prefs.op_ed_speed_rate, Some(remaining), 300);
            }
            OpEdSpeedMode::MatchSilence => {}
        }
    }

    if prefs.auto_fast_forward_silence
        && should_fast_forward_silence(
            &track.cues,
            cur_media_ms,
            offset_ms,
            duration_ms,
            prefs.fast_forward_min_gap_ms,
            300,
        )
    {
        let sub_t = (cur_media_ms as i64).saturating_add(offset_ms);
        let remaining = if sub_t < 0 {
            track
                .cues
                .first()
                .map(|c| (c.start_ms as i64 - sub_t).max(0) as u64)
        } else {
            let sub_u = sub_t as u64;
            track
                .cues
                .iter()
                .find(|c| c.start_ms > sub_u)
                .map(|c| c.start_ms.saturating_sub(sub_u))
                .or_else(|| {
                    (duration_ms > 0).then(|| duration_ms.saturating_sub(cur_media_ms))
                })
        };
        ramp_down_rate(prefs.fast_forward_silence_rate, remaining, 300)
    } else {
        None
    }
}

/// Tracks state for the "auto-pause at end of each subtitle cue" training mode.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutoPauseCueState {
    pub armed_cue_bounds: Option<(u64, u64)>,
    pub last_paused_end_ms: Option<u64>,
}

/// Advances auto-pause-at-cue-end detection for `cur_media_ms`.
/// When playback reaches the end of an armed subtitle cue (within a 45ms lead window or up to
/// 800ms overshoot on tick), returns `Some(hold_media_ms)` just before `end_ms` so the player
/// can pause with the cue still visible on screen.
pub fn step_auto_pause_at_cue_end(
    cues: &[subtitles::SubtitleCue],
    cur_media_ms: u64,
    offset_ms: i64,
    state: &mut AutoPauseCueState,
) -> Option<u64> {
    if cues.is_empty() {
        state.armed_cue_bounds = None;
        return None;
    }

    if let Some((armed_start, armed_end)) = state.armed_cue_bounds {
        if cur_media_ms + 45 >= armed_end && cur_media_ms <= armed_end.saturating_add(800) {
            state.armed_cue_bounds = None;
            state.last_paused_end_ms = Some(armed_end);
            return Some(armed_end.saturating_sub(15).max(armed_start));
        }
        if cur_media_ms > armed_end.saturating_add(800) || cur_media_ms + 150 < armed_start {
            state.armed_cue_bounds = None;
        }
    }

    let mut candidate: Option<(u64, u64)> = None;
    for cue in cues {
        let start_m = (cue.start_ms as i64 - offset_ms).max(0) as u64;
        let end_m = (cue.end_ms as i64 - offset_ms).max(0) as u64;
        if end_m <= start_m {
            continue;
        }
        if cur_media_ms >= start_m && cur_media_ms <= end_m {
            let already_paused = state
                .last_paused_end_ms
                .is_some_and(|prev| prev.abs_diff(end_m) <= 50);
            if !already_paused && candidate.is_none_or(|(_, best_end)| end_m < best_end) {
                candidate = Some((start_m, end_m));
            }
        }
    }

    if let Some((start_m, end_m)) = candidate {
        if cur_media_ms + 45 >= end_m {
            state.armed_cue_bounds = None;
            state.last_paused_end_ms = Some(end_m);
            return Some(end_m.saturating_sub(15).max(start_m));
        }
        state.armed_cue_bounds = Some((start_m, end_m));
    }

    None
}

/// Resolves active secondary (translation) subtitle cues for `cur_media_ms`.
/// Falls back to secondary cues overlapping the currently displayed primary cue(s) when
/// exact timestamps differ slightly (for example while paused at the end of a primary cue).
pub fn active_secondary_cues_for_time(
    secondary_cues: &[subtitles::SubtitleCue],
    cur_media_ms: u64,
    secondary_offset_ms: i64,
    primary_active: &[subtitles::SubtitleCue],
    primary_offset_ms: i64,
) -> Vec<subtitles::SubtitleCue> {
    secondary_cues_with_lookup(
        secondary_cues,
        Default::default(),
        cur_media_ms,
        secondary_offset_ms,
        primary_active,
        primary_offset_ms,
    )
}

pub fn secondary_cues_with_lookup(
    secondary_cues: &[subtitles::SubtitleCue],
    lookup: subtitles::CueLookup,
    cur_media_ms: u64,
    secondary_offset_ms: i64,
    primary_active: &[subtitles::SubtitleCue],
    primary_offset_ms: i64,
) -> Vec<subtitles::SubtitleCue> {
    let offset = i128::from(secondary_offset_ms);
    if let Ok(t) = u64::try_from(i128::from(cur_media_ms) + offset) {
        let exact: Vec<_> = lookup.active(secondary_cues, t).cloned().collect();
        if !exact.is_empty() {
            return exact;
        }
    }
    let primary_time = |t: u64| (i128::from(t) - i128::from(primary_offset_ms)).max(0);
    let Some(start) = primary_active
        .iter()
        .map(|c| primary_time(c.start_ms))
        .min()
    else {
        return Vec::new();
    };
    let end = primary_active
        .iter()
        .map(|c| primary_time(c.end_ms))
        .max()
        .unwrap();
    let upper = end + offset;
    let lower = if start == 0 {
        0
    } else {
        (start + offset).max(0)
    };
    if upper < 0 || lower > i128::from(u64::MAX) {
        return Vec::new();
    }
    let upper = upper.min(i128::from(u64::MAX)) as u64;
    let lower = lower as u64;
    lookup
        .candidates(secondary_cues, lower, upper)
        .iter()
        .filter(|c| c.start_ms <= upper && c.end_ms >= lower)
        .cloned()
        .collect()
}

/// Extracts a clean human-readable anime title from a torrent or filename.
pub fn clean_anime_title(raw: &str) -> String {
    extract_anime_title_candidates(raw)
        .into_iter()
        .next()
        .unwrap_or_else(|| raw.trim().to_string())
}

/// Normalizes a torrent or episode filename into a consistent lowercase grouping key per anime.
pub fn normalize_anime_group_key(raw: &str) -> String {
    let cleaned = clean_anime_title(raw);
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in cleaned.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    if words.is_empty() {
        raw.trim().to_ascii_lowercase()
    } else {
        words.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_handles_padding_long_numbers_and_non_ascii_names() {
        use std::cmp::Ordering::*;
        assert_eq!(natural_cmp("動画2", "動画02"), Less);
        assert_eq!(natural_cmp("S02E12", "s02e12"), Equal);
        assert_eq!(natural_cmp("99", "18446744073709551616"), Less);
        assert_eq!(natural_cmp("001", "01"), Greater);
        assert_eq!(natural_cmp("動画", "動画1"), Less);
    }

    #[test]
    fn parses_common_anime_episode_formats() {
        assert_eq!(
            parse_episode_number("[GroupA] Sample Series - 01 (1080p) [ABCDEF12].mkv"),
            Some(1)
        );
        assert_eq!(
            parse_episode_number("[GroupB] Sample Series - 03 [1080p][Multiple Subtitle].mkv"),
            Some(3)
        );
        assert_eq!(
            parse_episode_number("Sample.Series.S01E12.1080p.WEB.H264.mkv"),
            Some(12)
        );
        assert_eq!(
            parse_episode_number("Sample Series 第05話.mkv"),
            Some(5)
        );
        assert_eq!(
            parse_episode_number("[Group] Sample Series - NCOP1 [1080p].mkv"),
            None
        );
    }

    #[test]
    fn selects_episode_1_even_when_episode_3_is_largest() {
        let files = vec![
            StreamFileEntry {
                file_id: 0,
                name: "[Studio] Sample Series - NCOP (1080p).mkv".into(),
                length: 120_000_000,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 1,
                name: "[Studio] Sample Series - 03 (1080p).mkv".into(),
                length: 1_900_000_000,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 2,
                name: "[Studio] Sample Series - 02 (1080p).mkv".into(),
                length: 1_400_000_000,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 3,
                name: "[Studio] Sample Series - 01 (1080p).mkv".into(),
                length: 1_300_000_000,
                is_video: true,
                is_subtitle: false,
            },
        ];
        assert_eq!(select_initial_video_file(&files), 3);
    }

    #[test]
    fn subtitle_line_css_renders_colors_and_opacities() {
        let mut cfg = SubtitleProviderConfig::default();
        cfg.text_color = "#cba6f7".to_string();
        cfg.text_opacity = 80;
        cfg.background_color = "#1e1e2e".to_string();
        cfg.background_opacity = 50;
        cfg.outline_width_px = 3;
        cfg.font_size_px = 34;

        let css = cfg.line_css();
        assert!(css.contains("color: rgba(203, 166, 247, 0.80);"));
        assert!(css.contains("background-color: rgba(30, 30, 46, 0.50);"));
        assert!(css.contains("font-size: 34px;"));
        assert!(css.contains("3px 3px 2px"));
    }

    #[test]
    fn watch_together_defaults_to_shinchoku_and_preserves_an_existing_server() {
        let migrated: AppSettings = serde_json::from_str(
            r#"{"atsumaru":{"client_id":"saved-client"}}"#,
        ).unwrap();
        assert_eq!(migrated.watch_together.client_id, "saved-client");
        let saved = serde_json::to_value(migrated).unwrap();
        assert_eq!(saved["watch_together"]["client_id"], "saved-client");
        assert!(WatchTogetherConfig::default().uses_shinchoku());
        let old_empty: WatchTogetherConfig =
            serde_json::from_str(r#"{"url":"","api_key":""}"#).unwrap();
        assert!(old_empty.uses_shinchoku());
        let old_standalone: WatchTogetherConfig =
            serde_json::from_str(r#"{"url":"http://localhost:4000","api_key":"local-test"}"#)
                .unwrap();
        assert!(!old_standalone.uses_shinchoku());
        assert!(old_standalone.is_configured(&shinchoku::ShinchokuConfig::default()));
        let switched = WatchTogetherConfig {
            use_shinchoku: Some(true),
            ..old_standalone
        };
        assert!(switched.uses_shinchoku());
    }

    #[test]
    fn old_settings_json_deserializes_with_new_defaults() {
        let legacy = r#"{
            "theme": "catppuccin-mocha",
            "trackers": [],
            "flaresolverr": { "enabled": false, "url": "http://localhost:8191/v1", "max_timeout_ms": 45000 },
            "subtitles": {
                "jimaku_enabled": true,
                "jimaku_api_key": "",
                "jimaku_base_url": "https://jimaku.cc/api",
                "auto_load_japanese": true,
                "strip_ass_tags": true,
                "font_size_px": 30,
                "bottom_offset_px": 20
            },
            "general": {
                "stream_cache_mb": 256,
                "default_playback_rate": 1.0,
                "pause_on_subtitle_hover": true,
                "step_seconds": 5.0,
                "ankiconnect_url": "http://127.0.0.1:8765",
                "mining_audio_padding_ms": 250,
                "mining_screenshot_format": "webp"
            },
            "mining": { "highlight_mined_words": true }
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.shinchoku, shinchoku::ShinchokuConfig::default());
        assert!(parsed.flaresolverr.auto_start);
        assert!(parsed.general.auto_hide_controls);
        assert_eq!(parsed.general.controls_hide_timeout_sec, 5);
        assert!(!parsed.general.show_seek_buttons);
        assert!(!parsed.general.auto_pause_at_cue_end);
        assert!(parsed.general.auto_fetch_subtitles);
        assert!(!parsed.subtitles.blur_subtitles);
        assert!(parsed.anki_highlights().enabled);
        assert!(parsed.general.show_chapters);
        assert!(!parsed.general.autoplay_next);
        assert_eq!(binds::Action::Play.keys(&parsed.binds), ["Space", "K"]);
        assert_eq!(parsed.subtitles.text_color, "#ffffff");
        assert_eq!(parsed.subtitles.background_opacity, 78);
    }

    #[test]
    fn ranks_jimaku_files_without_picking_tv_cc_first() {
        let mk = |name: &str| JimakuFile {
            name: name.to_string(),
            url: format!("https://jimaku.cc/dl/{name}"),
            size: 38_000,
            last_modified: None,
        };
        let files = vec![
            mk("Sample Series S01E01-[1080p][BDRIP][x265.FLAC].ja[cc].srt"),
            mk("Sample Series - S01E01 - Episode One HDTV-1080p.ja.srt"),
            mk("S1 E01 (OP & ED Lyrics).ass"),
            mk("[ArchiveGroup] Sample Series - S01E01 (BD 1080p HEVC Opus) [66C118C2].srt"),
            mk("[WebGroup] Sample Series - 01 (1080p) [E04F4EFB][JPN].srt"),
            mk("[WebGroup] Sample Series - 01v2 (1080p) [ABDDAE16][JPN, ENG].ass"),
            mk("[RawGroup] SAMPLE SERIES [01][Ma10p_1080p][x265_flac].AT-X.ja.ass"),
            mk("サンプル番組_.S01E01.第一話.WEBRip.StreamA.ja[cc].srt"),
            mk("サンプル番組！.S01E01.#1.第一話.WEBRip.StreamB.ja-jp[sdh].srt"),
        ];
        let ranked = rank_jimaku_files(
            &files,
            Some(1),
            "[EncGroup] Sample Series (Season 01) [BD 1080p][HEVC x265 10bit][Multi-Sub] [EncGroup] Sample Series - 01.mkv",
        );
        let names: Vec<&str> = ranked.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names.first().copied(),
            Some("[ArchiveGroup] Sample Series - S01E01 (BD 1080p HEVC Opus) [66C118C2].srt")
        );
        assert!(!names.contains(&"S1 E01 (OP & ED Lyrics).ass"));

        let cc_pos = names
            .iter()
            .position(|&n| n == "Sample Series S01E01-[1080p][BDRIP][x265.FLAC].ja[cc].srt")
            .unwrap();
        let web_pos = names
            .iter()
            .position(|&n| n == "[WebGroup] Sample Series - 01 (1080p) [E04F4EFB][JPN].srt")
            .unwrap();
        let atx_pos = names
            .iter()
            .position(|&n| n == "[RawGroup] SAMPLE SERIES [01][Ma10p_1080p][x265_flac].AT-X.ja.ass")
            .unwrap();
        assert!(web_pos < cc_pos);
        assert!(web_pos < atx_pos);
    }

    #[test]
    fn cleans_and_groups_anime_titles_across_releases() {
        let ep1 = "[WebGroup] Sample Series! - 01 (1080p) [E04F4EFB].mkv";
        let ep2 = "[WebGroup] Sample Series! - 02v2 (1080p).mkv";
        let batch = "[EncGroup] Sample Series! (Season 01) [BD 1080p][HEVC x265 10bit][Multi-Sub]";
        assert_eq!(clean_anime_title(ep1), "Sample Series!");
        assert_eq!(clean_anime_title(ep2), "Sample Series!");
        assert_eq!(clean_anime_title(batch), "Sample Series!");
        assert_eq!(normalize_anime_group_key(ep1), "sample series");
        assert_eq!(normalize_anime_group_key(ep2), "sample series");
        assert_eq!(normalize_anime_group_key(batch), "sample series");
    }

    #[test]
    fn cleans_japanese_and_multibyte_titles_without_panicking() {
        for sample in [
            "日本語の物語",
            "REPACK Nihongo.no.Monogatari.Chronicle.Movie.2020 日本語の物語 〜クロニクル〜",
            "[GroupX] Nihongo no Monogatari 日本語の物語 The Final Chapter 完結編 2024 [BDRip 1080p x265 OPUS]",
            "日本語の物語.mkv",
        ] {
            let cleaned = clean_anime_title(sample);
            assert!(!cleaned.is_empty());
            let key = normalize_anime_group_key(sample);
            assert!(!key.is_empty());
        }
        assert_eq!(clean_anime_title("日本語の物語.mkv"), "日本語の物語");
    }

    #[test]
    fn season_prefers_the_playing_episode_over_pack_and_folder_markers() {
        for (path, season) in [
            ("Show S01-S04/Season 3/Show - 01.mkv", 3),
            (r"Show S01\Season 3\Show S02E04.mkv", 2),
            ("Show S01-S03 - S03E05.mkv", 3),
            ("Show 12 Season 2/01.mkv", 2),
            ("Show 2nd Season/05.mkv", 2),
            ("Show S02/Show S00E01.mkv", 0),
            ("Show S01/第3期/02.mkv", 3),
        ] {
            assert_eq!(parse_season_number(path), Some(season), "{path}");
        }
        assert_eq!(parse_season_number("Show S2Edition - 03.mkv"), None);
    }

    #[test]
    fn cleans_multi_alias_and_av1_torrents_and_separates_seasons() {
        let tor = "[EncGroup] Nihongo no Monogatari | Japanese Story (Complete Series) [AV1 1080p Dual Audio]";
        assert_eq!(clean_anime_title(tor), "Nihongo no Monogatari");
        assert_eq!(
            extract_anime_title_candidates(tor),
            vec!["Nihongo no Monogatari", "Japanese Story"]
        );
        assert_eq!(
            clean_anime_title("[EncGroup] Nihongo no Monogatari AV1"),
            "Nihongo no Monogatari"
        );
        assert_eq!(
            normalize_anime_group_key(tor),
            normalize_anime_group_key("[EncGroup] Nihongo no Monogatari")
        );

        let files = vec![
            StreamFileEntry {
                file_id: 0,
                name: "Season 2/[EncGroup] Nihongo no Monogatari S02E01.mkv".into(),
                length: 200,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 1,
                name: "Season 1/[EncGroup] Nihongo no Monogatari S01E02.mkv".into(),
                length: 200,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 2,
                name: "Season 1/[EncGroup] Nihongo no Monogatari S01E01.mkv".into(),
                length: 200,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 3,
                name: "Specials/OVA 01.mkv".into(),
                length: 100,
                is_video: true,
                is_subtitle: false,
            },
        ];
        assert_eq!(select_initial_video_file(&files), 2);

        let groups = group_torrent_videos(&files);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].label, "Season 1");
        assert_eq!(groups[0].files[0].file_id, 2);
        assert_eq!(groups[0].files[1].file_id, 1);
        assert_eq!(groups[1].label, "Season 2");
        assert_eq!(groups[2].label, "Specials / OVAs");
    }

    #[test]
    fn ranks_jimaku_entries_by_season_and_includes_zip_packs() {
        let entries = vec![
            JimakuEntry {
                id: 1,
                name: "Nihongo no Monogatari".into(),
                english_name: Some("Japanese Story".into()),
                japanese_name: Some("日本語の物語".into()),
                anilist_id: None,
            },
            JimakuEntry {
                id: 2,
                name: "Nihongo no Monogatari 2".into(),
                english_name: Some("Japanese Story Season 2".into()),
                japanese_name: Some("日本語の物語 2".into()),
                anilist_id: None,
            },
            JimakuEntry {
                id: 3,
                name: "Nihongo no Monogatari 3".into(),
                english_name: Some("Japanese Story Season 3".into()),
                japanese_name: Some("日本語の物語 3".into()),
                anilist_id: None,
            },
        ];
        let s1 = rank_jimaku_entries(&entries, Some(1), "Season 1/S01E01.mkv");
        assert_eq!(s1[0].id, 1);
        let s2 = rank_jimaku_entries(&entries, Some(2), "Season 2/S02E01.mkv");
        assert_eq!(s2[0].id, 2);
        assert_eq!(s2[1].id, 1);

        let zip_only = vec![JimakuFile {
            name: ".JAPANESE Episode 1-87 Season 1-4.zip".into(),
            url: "https://jimaku.cc/dl/pack.zip".into(),
            size: 800_000,
            last_modified: None,
        }];
        let ranked = rank_jimaku_files_with_season(&zip_only, Some(2), Some(1), "S02E01");
        assert_eq!(ranked.len(), 1);
    }

    #[test]
    fn fast_forwards_only_inside_long_gaps_and_stops_300ms_before_cue() {
        let cues = vec![
            subtitles::SubtitleCue {
                speaker: None,
                index: 0,
                start_ms: 1_000,
                end_ms: 2_500,
                text: "one".into(),
            },
            subtitles::SubtitleCue {
                speaker: None,
                index: 1,
                start_ms: 4_000, // 1.5s gap (< 3s)
                end_ms: 5_000,
                text: "two".into(),
            },
            subtitles::SubtitleCue {
                speaker: None,
                index: 2,
                start_ms: 10_000, // 5.0s gap (> 3s)
                end_ms: 12_000,
                text: "three".into(),
            },
        ];

        // During cue
        assert!(!should_fast_forward_silence(&cues, 1_500, 0, 20_000, 3_000, 300));
        // Short 1.5s gap (< 3s threshold)
        assert!(!should_fast_forward_silence(&cues, 3_000, 0, 20_000, 3_000, 300));
        // Inside 5s gap with >300ms lead time remaining
        assert!(should_fast_forward_silence(&cues, 5_500, 0, 20_000, 3_000, 300));
        assert!(should_fast_forward_silence(&cues, 9_699, 0, 20_000, 3_000, 300));
        // Within 300ms before next cue: must restore normal playback speed
        assert!(!should_fast_forward_silence(&cues, 9_700, 0, 20_000, 3_000, 300));
        assert!(!should_fast_forward_silence(&cues, 9_900, 0, 20_000, 3_000, 300));
    }

    #[test]
    fn detects_opening_and_ending_segments_from_gaps_and_styles() {
        let ass = "\
[Script Info]
Title: test
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:05.00,0:00:09.00,Default,,0,0,0,,Cold open line
Dialogue: 0,0:01:40.00,0:01:45.00,Default,,0,0,0,,Post-OP line
Dialogue: 0,0:21:30.00,0:21:35.00,Default,,0,0,0,,Before ED
Dialogue: 0,0:23:05.00,0:23:15.00,Ending,,0,0,0,,ED lyrics
";
        let track = subtitles::parse_subtitle_content(
            "1",
            "ep1.ass",
            Some("ja".into()),
            "ep1.ass",
            ass,
            true,
        );
        let segs = subtitles::detect_op_ed_segments_for_duration(&track, 24 * 60 * 1000);
        assert!(segs.iter().any(|s| s.kind == subtitles::SkipKind::Opening && s.start_ms == 9_000 && s.end_ms == 100_000));
        assert!(segs.iter().any(|s| s.kind == subtitles::SkipKind::Ending));
    }

    #[test]
    fn op_ed_speed_mode_controls_playback_rate_in_opening_and_ending() {
        let ass = "\
[Script Info]
Title: test
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:05.00,0:00:09.00,Default,,0,0,0,,Cold open
Dialogue: 0,0:01:40.00,0:01:45.00,Default,,0,0,0,,Main dialogue
Dialogue: 0,0:01:55.00,0:02:00.00,Default,,0,0,0,,After 10s silence
";
        let track = subtitles::parse_subtitle_content(
            "1",
            "ep1.ass",
            Some("ja".into()),
            "ep1.ass",
            ass,
            true,
        );
        let segs = subtitles::detect_op_ed_segments_for_duration(&track, 24 * 60 * 1000);

        let mut prefs = GeneralPreferences::default();
        prefs.auto_fast_forward_silence = true;
        prefs.fast_forward_silence_rate = 2.0;
        prefs.fast_forward_min_gap_ms = 3_000;

        // Inside Opening gap (9s..100s) -> MatchSilence speeds up to 2.0x
        assert_eq!(
            compute_auto_playback_rate(&track, &segs, 40_000, 0, 24 * 60 * 1000, &prefs),
            Some(2.0)
        );

        // DoNotFastForward skips OP speedup while still speeding up later episode silence (110s)
        prefs.op_ed_speed_mode = OpEdSpeedMode::DoNotFastForward;
        assert_eq!(
            compute_auto_playback_rate(&track, &segs, 40_000, 0, 24 * 60 * 1000, &prefs),
            None
        );
        assert_eq!(
            compute_auto_playback_rate(&track, &segs, 110_000, 0, 24 * 60 * 1000, &prefs),
            Some(2.0)
        );

        // CustomSpeed overrides OP rate (even if silence FF is off) and restores 300ms before OP ends
        prefs.auto_fast_forward_silence = false;
        prefs.op_ed_speed_mode = OpEdSpeedMode::CustomSpeed;
        prefs.op_ed_speed_rate = 3.5;
        assert_eq!(
            compute_auto_playback_rate(&track, &segs, 40_000, 0, 24 * 60 * 1000, &prefs),
            Some(3.5)
        );
        assert_eq!(
            compute_auto_playback_rate(&track, &segs, 99_800, 0, 24 * 60 * 1000, &prefs),
            None
        );
    }

    #[test]
    fn auto_pause_at_cue_end_arms_pauses_and_allows_resume() {
        let cues = vec![
            subtitles::SubtitleCue {
                speaker: None,
                index: 0,
                start_ms: 1_000,
                end_ms: 3_000,
                text: "First line".into(),
            },
            subtitles::SubtitleCue {
                speaker: None,
                index: 1,
                start_ms: 4_000,
                end_ms: 6_000,
                text: "Second line".into(),
            },
        ];
        let mut state = AutoPauseCueState::default();

        // Before first cue
        assert_eq!(step_auto_pause_at_cue_end(&cues, 500, 0, &mut state), None);
        // Inside first cue: arms it without pausing
        assert_eq!(step_auto_pause_at_cue_end(&cues, 1_500, 0, &mut state), None);
        assert_eq!(state.armed_cue_bounds, Some((1_000, 3_000)));
        // Near end of first cue: pauses at 2985ms so cue remains visible
        assert_eq!(
            step_auto_pause_at_cue_end(&cues, 2_965, 0, &mut state),
            Some(2_985)
        );
        // Resuming from 2985ms does not immediately re-pause on the same cue
        assert_eq!(step_auto_pause_at_cue_end(&cues, 2_985, 0, &mut state), None);
        assert_eq!(step_auto_pause_at_cue_end(&cues, 2_995, 0, &mut state), None);
        // Second cue arms and triggers even with small tick overshoot
        assert_eq!(step_auto_pause_at_cue_end(&cues, 4_500, 0, &mut state), None);
        assert_eq!(
            step_auto_pause_at_cue_end(&cues, 6_050, 0, &mut state),
            Some(5_985)
        );
    }

    #[test]
    fn silence_gap_begins_after_all_overlapping_dialogue_ends() {
        let cues: Vec<_> = [(0, 9000), (1000, 2000), (11000, 12000)]
            .into_iter()
            .enumerate()
            .map(|(index, (start_ms, end_ms))| subtitles::SubtitleCue {
                index,
                start_ms,
                end_ms,
                text: String::new(),
                speaker: None,
            })
            .collect();
        assert!(!should_fast_forward_silence(
            &cues, 9500, 0, 15000, 3000, 300
        ));
    }

    #[test]
    fn secondary_lookup_handles_extreme_offsets_and_zero_clamping() {
        let cue = subtitles::SubtitleCue {
            speaker: None,
            index: 0,
            start_ms: 0,
            end_ms: 5,
            text: "Example".into(),
        };
        let cues = [cue];
        let lookup = subtitles::CueLookup::new(&cues);
        assert_eq!(
            secondary_cues_with_lookup(&cues, lookup, 100, 10, &cues, 10),
            cues
        );
        assert!(secondary_cues_with_lookup(&cues, lookup, u64::MAX, i64::MIN, &[], 0).is_empty());
        assert!(secondary_cues_with_lookup(&cues, lookup, 0, i64::MIN, &cues, i64::MAX).is_empty());
    }

    #[test]
    fn secondary_cues_match_exact_time_and_overlap_primary_cue() {
        let primary = vec![subtitles::SubtitleCue {
            speaker: None,
            index: 0,
            start_ms: 10_000,
            end_ms: 13_500,
            text: "行くぞ！".into(),
        }];
        let secondary = vec![subtitles::SubtitleCue {
            speaker: None,
            index: 0,
            start_ms: 9_800,
            end_ms: 13_000,
            text: "Let's go!".into(),
        }];

        // Exact match during shared interval
        let exact = active_secondary_cues_for_time(&secondary, 11_000, 0, &primary, 0);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].text, "Let's go!");

        // Near end of Japanese cue after secondary ended 400ms early: falls back to overlap
        let overlap = active_secondary_cues_for_time(&secondary, 13_400, 0, &primary, 0);
        assert_eq!(overlap.len(), 1);
        assert_eq!(overlap[0].text, "Let's go!");

        // Outside both primary and secondary cues
        let none = active_secondary_cues_for_time(&secondary, 14_000, 0, &[], 0);
        assert!(none.is_empty());
    }
}
