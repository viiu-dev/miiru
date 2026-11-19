use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShinchokuConfig {
    pub url: String,
    pub username: String,
    pub password: String,
    pub send_telemetry: bool,
    pub send_watch_time: bool,
}

impl ShinchokuConfig {
    pub fn is_configured(&self) -> bool {
        !self.url.trim().is_empty() && !self.username.trim().is_empty() && !self.password.is_empty()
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Statistics {
    pub date: String,
    pub today: ActivityCounts,
    pub last_30_days: ActivityCounts,
    pub top_videos: Vec<VideoActivity>,
    pub progress: JapaneseProgress,
    pub history: Vec<MetricPoint>,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JapaneseProgress {
    pub percentage: f64,
    pub preset: String,
    pub stage: ProgressStage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProgressStage {
    pub stage: u32,
    pub title: String,
}
