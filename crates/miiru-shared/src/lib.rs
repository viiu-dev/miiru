pub mod mining;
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

/// Configuration for FlareSolverr Cloudflare bypass proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Playback and streaming cache preferences, plus mining media defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneralPreferences {
    pub stream_cache_mb: u64,
    pub default_playback_rate: f64,
    pub pause_on_subtitle_hover: bool,
    #[serde(default = "default_true")]
    pub auto_fetch_subtitles: bool,
    #[serde(default)]
    pub show_seek_buttons: bool,
    #[serde(default = "default_true")]
    pub auto_hide_controls: bool,
    #[serde(default = "default_hide_timeout")]
    pub controls_hide_timeout_sec: u32,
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
            auto_fetch_subtitles: true,
            show_seek_buttons: false,
            auto_hide_controls: true,
            controls_hide_timeout_sec: default_hide_timeout(),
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
    #[serde(default)]
    pub mining: mining::MiningSettings,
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
    #[serde(default)]
    pub subtitle_track_data: Option<SubtitleTrack>,
    #[serde(default)]
    pub subtitle_offset_ms: i64,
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
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ac), Some(bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an = String::new();
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        an.push(c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn = String::new();
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        bn.push(c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                let av = an.parse::<u64>().unwrap_or(0);
                let bv = bn.parse::<u64>().unwrap_or(0);
                let ord = av.cmp(&bv).then_with(|| an.len().cmp(&bn.len()));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(ac), Some(bc)) => {
                ai.next();
                bi.next();
                let ord = ac.to_ascii_lowercase().cmp(&bc.to_ascii_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Selects the starting video file when opening an anime torrent for the first time,
/// preferring Episode 1 (lowest numbered main episode) rather than largest file size.
pub fn select_initial_video_file(files: &[StreamFileEntry]) -> usize {
    let videos: Vec<&StreamFileEntry> = files.iter().filter(|f| f.is_video).collect();
    if videos.is_empty() {
        return files.first().map(|f| f.file_id).unwrap_or(0);
    }

    videos
        .into_iter()
        .min_by(|a, b| {
            let rank = |f: &StreamFileEntry| -> (u8, u32) {
                match parse_episode_number(&f.name) {
                    Some(ep) if ep >= 1 => (0, ep),
                    Some(ep) => (1, ep),
                    None => (2, u32::MAX),
                }
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| natural_cmp(&a.name, &b.name))
        })
        .map(|f| f.file_id)
        .unwrap_or(0)
}

fn is_subtitle_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".ass")
        || lower.ends_with(".ssa")
        || lower.ends_with(".srt")
        || lower.ends_with(".vtt")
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

/// Ranks Jimaku subtitle candidates for an anime release and episode, preferring matching
/// BD/web release codecs and sources while demoting broadcast CC/SDH/AT-X/lyrics tracks.
pub fn rank_jimaku_files(
    files: &[JimakuFile],
    target_ep: Option<u32>,
    context_name: &str,
) -> Vec<JimakuFile> {
    let sub_files: Vec<&JimakuFile> = files
        .iter()
        .filter(|f| {
            let lower = f.name.to_ascii_lowercase();
            is_subtitle_filename(&lower)
                && !lower.contains("lyrics")
                && !lower.contains("op & ed")
        })
        .collect();
    if sub_files.is_empty() {
        return Vec::new();
    }

    let ep_matched: Vec<&JimakuFile> = if let Some(ep) = target_ep {
        let matched: Vec<&JimakuFile> = sub_files
            .iter()
            .copied()
            .filter(|f| parse_episode_number(&f.name) == Some(ep))
            .collect();
        if matched.is_empty() {
            sub_files
        } else {
            matched
        }
    } else {
        sub_files
    };

    let ctx_lower = context_name.to_ascii_lowercase();
    let mut scored: Vec<(i32, &JimakuFile)> = ep_matched
        .into_iter()
        .map(|f| {
            let name_lower = f.name.to_ascii_lowercase();
            let mut score = 0i32;

            for codec in ["opus", "flac", "hevc", "x265", "av1"] {
                if has_token(&ctx_lower, codec) && has_token(&name_lower, codec) {
                    score += 25;
                }
            }
            for source in [
                "bd",
                "bdrip",
                "webrip",
                "subsplease",
                "erai",
                "judas",
                "recluse",
            ] {
                if has_token(&ctx_lower, source) && has_token(&name_lower, source) {
                    score += 15;
                }
            }
            if name_lower.contains("[cc]") || name_lower.contains("[sdh]") {
                score -= 30;
            }
            if has_token(&name_lower, "at-x") && !has_token(&ctx_lower, "at-x") {
                score -= 45;
            }
            if name_lower.contains("jpn, eng") || name_lower.contains("eng, jpn") {
                score -= 25;
            }
            if name_lower.ends_with(".srt") || name_lower.ends_with(".ass") {
                score += 5;
            }

            (score, f)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().map(|(_, f)| f.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_anime_episode_formats() {
        assert_eq!(
            parse_episode_number("[SubsPlease] Bocchi the Rock! - 01 (1080p) [ABCDEF12].mkv"),
            Some(1)
        );
        assert_eq!(
            parse_episode_number("[Erai-raws] Bocchi the Rock! - 03 [1080p][Multiple Subtitle].mkv"),
            Some(3)
        );
        assert_eq!(
            parse_episode_number("Bocchi.the.Rock.S01E12.1080p.WEB.H264.mkv"),
            Some(12)
        );
        assert_eq!(
            parse_episode_number("Bocchi the Rock! 第05話.mkv"),
            Some(5)
        );
        assert_eq!(
            parse_episode_number("[Group] Bocchi the Rock! - NCOP1 [1080p].mkv"),
            None
        );
    }

    #[test]
    fn selects_episode_1_even_when_episode_3_is_largest() {
        let files = vec![
            StreamFileEntry {
                file_id: 0,
                name: "[SubsPlease] Bocchi the Rock! - NCOP (1080p).mkv".into(),
                length: 120_000_000,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 1,
                name: "[SubsPlease] Bocchi the Rock! - 03 (1080p).mkv".into(),
                length: 1_900_000_000,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 2,
                name: "[SubsPlease] Bocchi the Rock! - 02 (1080p).mkv".into(),
                length: 1_400_000_000,
                is_video: true,
                is_subtitle: false,
            },
            StreamFileEntry {
                file_id: 3,
                name: "[SubsPlease] Bocchi the Rock! - 01 (1080p).mkv".into(),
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
            }
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy).unwrap();
        assert!(parsed.flaresolverr.auto_start);
        assert!(parsed.general.auto_hide_controls);
        assert_eq!(parsed.general.controls_hide_timeout_sec, 5);
        assert!(!parsed.general.show_seek_buttons);
        assert!(parsed.general.auto_fetch_subtitles);
        assert_eq!(parsed.subtitles.text_color, "#ffffff");
        assert_eq!(parsed.subtitles.background_opacity, 78);
    }

    #[test]
    fn ranks_bocchi_jimaku_files_without_picking_tv_cc_first() {
        let mk = |name: &str| JimakuFile {
            name: name.to_string(),
            url: format!("https://jimaku.cc/dl/{name}"),
            size: 38_000,
            last_modified: None,
        };
        let files = vec![
            mk("Bocchi the Rock S01E01-[1080p][BDRIP][x265.FLAC].ja[cc].srt"),
            mk("Bocchi the Rock! - S01E01 - Lonely Rolling Bocchi HDTV-1080p.ja.srt"),
            mk("S1 E01 (OP & ED Lyrics).ass"),
            mk("[Recluse] Bocchi the Rock! - S01E01 (BD 1080p HEVC Opus) [66C118C2].srt"),
            mk("[SubsPlease] Bocchi the Rock! - 01 (1080p) [E04F4EFB][JPN].srt"),
            mk("[SubsPlease] Bocchi the Rock! - 01v2 (1080p) [ABDDAE16][JPN, ENG].ass"),
            mk("[VCB-Studio] BOCCHI THE ROCK! [01][Ma10p_1080p][x265_flac].AT-X.ja.ass"),
            mk("ぼっち・ざ・ろっく!_.S01E01.転がるぼっち.WEBRip.Netflix.ja[cc].srt"),
            mk("ぼっち・ざ・ろっく！.S01E01.#1.転がるぼっち.WEBRip.Amazon.ja-jp[sdh].srt"),
        ];
        let ranked = rank_jimaku_files(
            &files,
            Some(1),
            "[Judas] Bocchi the Rock! (Season 01) [BD 1080p][HEVC x265 10bit][Multi-Sub] [Judas] Bocchi the Rock! - 01.mkv",
        );
        let names: Vec<&str> = ranked.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names.first().copied(),
            Some("[Recluse] Bocchi the Rock! - S01E01 (BD 1080p HEVC Opus) [66C118C2].srt")
        );
        assert!(!names.contains(&"S1 E01 (OP & ED Lyrics).ass"));

        let cc_pos = names
            .iter()
            .position(|&n| n == "Bocchi the Rock S01E01-[1080p][BDRIP][x265.FLAC].ja[cc].srt")
            .unwrap();
        let subsplease_pos = names
            .iter()
            .position(|&n| n == "[SubsPlease] Bocchi the Rock! - 01 (1080p) [E04F4EFB][JPN].srt")
            .unwrap();
        let atx_pos = names
            .iter()
            .position(|&n| n == "[VCB-Studio] BOCCHI THE ROCK! [01][Ma10p_1080p][x265_flac].AT-X.ja.ass")
            .unwrap();
        assert!(subsplease_pos < cc_pos);
        assert!(subsplease_pos < atx_pos);
    }
}
