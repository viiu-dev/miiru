use serde::{Deserialize, Serialize};

fn default_shinchoku_preset() -> String {
    "viiset".to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShinchokuConfig {
    pub url: String,
    pub username: String,
    pub password: String,
    pub send_telemetry: bool,
    pub send_watch_time: bool,
    #[serde(default)]
    pub use_grammar_trainer_stats: bool,
    #[serde(default)]
    pub include_grammar_in_forecasts: bool,
    #[serde(default = "default_shinchoku_preset")]
    pub preset: String,
}

impl Default for ShinchokuConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            password: String::new(),
            send_telemetry: false,
            send_watch_time: false,
            use_grammar_trainer_stats: false,
            include_grammar_in_forecasts: false,
            preset: default_shinchoku_preset(),
        }
    }
}

impl ShinchokuConfig {
    pub fn is_configured(&self) -> bool {
        !self.url.trim().is_empty() && !self.username.trim().is_empty() && !self.password.is_empty()
    }

    pub fn normalized_preset(&self) -> &'static str {
        if self.preset.trim().eq_ignore_ascii_case("tenset") {
            "tenset"
        } else {
            "viiset"
        }
    }

    pub fn destination(&self) -> String {
        serde_json::to_string(&(self.url.trim().trim_end_matches('/'), self.username.trim()))
            .expect("serializing two strings")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityResource {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub position_ms: u64,
}

impl ActivityResource {
    pub fn video(info_hash: &str, file_id: usize, name: &str, position_ms: u64) -> Self {
        let name: String = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .trim()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(300)
            .collect();
        Self {
            id: format!("{info_hash}:{file_id}"),
            kind: "video".into(),
            title: if name.trim().is_empty() {
                "Video".into()
            } else {
                name
            },
            position_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackActivity {
    Activity,
    Pause,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PlaybackUploads {
    pub telemetry: bool,
    pub watch_time: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlaybackInterval {
    pub destination: String,
    pub uploads: PlaybackUploads,
    pub external_id: String,
    pub kind: PlaybackActivity,
    pub started_at_ms: i64,
    pub duration_ms: u64,
    pub resource: ActivityResource,
    #[serde(default)]
    pub anime_key: Option<String>,
    #[serde(default)]
    pub local_hour: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Statistics {
    pub date: String,
    pub today: ActivityCounts,
    pub last_30_days: ActivityCounts,
    pub top_videos: Vec<VideoActivity>,
    pub progress: JapaneseProgress,
    pub history: Vec<MetricPoint>,
    #[serde(default)]
    pub histories: std::collections::BTreeMap<String, Vec<MetricPoint>>,
    pub pending: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityCounts {
    pub active_ms: u64,
    pub pause_count: u64,
    pub paused_ms: u64,
    pub terms_mined: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoActivity {
    pub title: String,
    #[serde(flatten)]
    pub counts: ActivityCounts,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MetricPoint {
    pub date: String,
    pub value: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressMetric {
    pub current: f64,
    pub target: u32,
    pub weight: u8,
    #[serde(rename = "type")]
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JapaneseProgress {
    pub percentage: f64,
    pub preset: String,
    pub stage: ProgressStage,
    #[serde(default)]
    pub metrics: std::collections::BTreeMap<String, ProgressMetric>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProgressStage {
    pub stage: u32,
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EpisodeEvent {
    pub destination: String,
    pub session_id: String,
    pub occurred_at_ms: i64,
    pub resource: ActivityResource,
    pub anime_key: String,
    pub anime_title: String,
    pub episode: Option<u32>,
    pub season: Option<u32>,
    pub media_duration_ms: u64,
    pub playback: PlaybackSettings,
    pub local_hour: u32,
    pub completed: Option<EpisodeObservation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlaybackSettings {
    pub speed: f64,
    pub primary: Option<SubtitleSelection>,
    pub secondary: Option<SubtitleSelection>,
    pub audio_normalization: bool,
    pub primary_offset_ms: i64,
    pub secondary_offset_ms: i64,
    pub blur_subtitles: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubtitleSelection {
    pub label: String,
    pub language: Option<String>,
}

impl SubtitleSelection {
    pub fn from_track(track: &crate::subtitles::SubtitleTrack) -> Self {
        Self {
            label: track
                .label
                .chars()
                .filter(|c| !c.is_control())
                .take(160)
                .collect(),
            language: track
                .language
                .as_ref()
                .map(|language| language.chars().take(35).collect()),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EpisodeObservation {
    pub active_ms: u64,
    pub speeds_ms: std::collections::BTreeMap<u32, u64>,
    pub pauses: u32,
    pub rewinds: u32,
    pub viewed_cues: u32,
    pub uninterrupted_cues: u32,
    pub subtitle_words: u32,
    pub analysis_track: Option<SubtitleSelection>,
    pub content_words: u32,
    pub known_words: Option<u32>,
    pub style_cues: std::collections::BTreeMap<String, u32>,
    pub kanji: std::collections::BTreeMap<char, u32>,
    pub speaker_ms: std::collections::BTreeMap<String, u64>,
    pub terms: std::collections::BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MiningPage {
    pub events: Vec<MinedTerm>,
    pub next_offset: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MinedTerm {
    pub id: String,
    pub term: String,
    pub occurred_at: String,
    pub resource: Option<MinedTermResource>,
    pub metadata: MinedTermMetadata,
    pub later_encounters: u64,
    pub later_titles: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MinedTermMetadata {
    pub anime_title: Option<String>,
    pub sentence: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VocabularyCoverage {
    pub anime_key: String,
    pub known: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MinedTermResource {
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LearningRecap {
    pub since: String,
    pub through: String,
    pub mined: u64,
    pub completed: u64,
    pub active_ms: u64,
    pub top_title: Option<String>,
    pub metrics: Vec<RecapMetric>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecapMetric {
    pub label: String,
    pub key: String,
    pub unit: String,
    pub amount: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Leaderboard {
    pub since: String,
    pub through: String,
    pub metric: String,
    pub metrics: Vec<BoardMetric>,
    pub rows: Vec<Ranking>,
    pub participating: bool,
    #[serde(default)]
    pub unavailable_reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoardMetric {
    pub key: String,
    pub label: String,
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ranking {
    pub place: u64,
    pub name: String,
    pub amount: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MetricPace {
    pub current: f64,
    pub per_day: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ForecastSnapshot {
    pub histories: std::collections::BTreeMap<String, Vec<MetricPoint>>,
    pub preset: String,
    pub today: String,
    pub metrics: std::collections::BTreeMap<String, MetricPace>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateManualEntryRequest {
    pub metric: String,
    pub amount: f64,
    pub occurred_at: Option<String>,
    pub checkpoint: bool,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManualEntryResponse {
    pub id: String,
    pub metric: String,
    pub amount: f64,
    pub occurred_at: String,
}
