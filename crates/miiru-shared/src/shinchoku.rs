use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    BookmarkedCueRecord, MinedWordRecord,
    conjugation::ConjugationTrainer,
    grammar::{ChapterStatus, GrammarPointState, GrammarStatus, GrammarTrainerState},
    kana,
};

fn default_shinchoku_preset() -> String {
    "viiset".to_string()
}

/// Returns `(vocabulary, immersion, output, grammar)` weights for the `viiset` preset.
/// When Miiru Grammar Trainer stats are enabled, Grammar weight increases to 10% and
/// the remaining weights rebalance cleanly to keep total weight at 100%.
pub const fn viiset_weights(use_grammar_trainer_stats: bool) -> (u8, u8, u8, u8) {
    if use_grammar_trainer_stats {
        (42, 38, 10, 10)
    } else {
        (45, 40, 10, 5)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShinchokuSyncConfig {
    pub enabled: bool,
    pub library: bool,
    pub mining: bool,
    pub study: bool,
}

impl ShinchokuSyncConfig {
    pub fn any_enabled(&self) -> bool {
        self.enabled && (self.library || self.mining || self.study)
    }

    pub fn category_enabled(&self, category: &str) -> bool {
        if !self.enabled {
            return false;
        }
        match category {
            "library" => self.library,
            "mining" => self.mining,
            "study" => self.study,
            _ => false,
        }
    }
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
    #[serde(default)]
    pub sync: ShinchokuSyncConfig,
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
            sync: ShinchokuSyncConfig::default(),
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShinchokuSyncStatus {
    pub enabled: bool,
    pub syncing: bool,
    pub pending_categories: Vec<String>,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
}

/// Compact playback session payload for cross-device sync (excludes raw subtitle blobs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncedWatchSession {
    pub info_hash: String,
    pub torrent_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub magnet_or_url: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub playback_rate: f64,
    pub is_playing: bool,
    pub subtitle_offset_ms: i64,
    pub secondary_subtitle_offset_ms: i64,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedFavourite {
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibrarySyncPayload {
    pub sessions: Vec<SyncedWatchSession>,
    pub favourites: Vec<SyncedFavourite>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiningSyncPayload {
    pub mined_words: Vec<MinedWordRecord>,
    pub bookmarks: Vec<BookmarkedCueRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudySyncPayload {
    pub grammar: GrammarTrainerState,
    pub kana: kana::Trainer,
    #[serde(default)]
    pub conjugation: ConjugationTrainer,
    pub updated_at_ms: i64,
}

pub fn merge_library_sync(
    local: &LibrarySyncPayload,
    remote: &LibrarySyncPayload,
) -> LibrarySyncPayload {
    let mut sessions = BTreeMap::<(String, usize), SyncedWatchSession>::new();
    for s in local.sessions.iter().chain(remote.sessions.iter()) {
        let key = (s.info_hash.clone(), s.file_id);
        match sessions.get(&key) {
            Some(existing) if existing.updated_at >= s.updated_at => {}
            _ => {
                sessions.insert(key, s.clone());
            }
        }
    }
    let mut favourites = BTreeMap::<String, SyncedFavourite>::new();
    for f in local.favourites.iter().chain(remote.favourites.iter()) {
        match favourites.get(&f.anime_key) {
            Some(existing) if existing.created_at >= f.created_at => {}
            _ => {
                favourites.insert(f.anime_key.clone(), f.clone());
            }
        }
    }
    LibrarySyncPayload {
        sessions: sessions.into_values().collect(),
        favourites: favourites.into_values().collect(),
    }
}

pub fn merge_mining_sync(
    local: &MiningSyncPayload,
    remote: &MiningSyncPayload,
) -> MiningSyncPayload {
    let mut words = BTreeMap::<u64, MinedWordRecord>::new();
    for w in local.mined_words.iter().chain(remote.mined_words.iter()) {
        match words.get(&w.note_id) {
            Some(existing) if existing.created_at >= w.created_at => {}
            _ => {
                words.insert(w.note_id, w.clone());
            }
        }
    }
    let mut bookmarks = BTreeMap::<(String, usize, u64, String), BookmarkedCueRecord>::new();
    for b in local.bookmarks.iter().chain(remote.bookmarks.iter()) {
        let key = (
            b.info_hash.clone(),
            b.file_id,
            b.start_ms,
            b.sentence.clone(),
        );
        match bookmarks.get(&key) {
            Some(existing) if existing.created_at >= b.created_at => {}
            _ => {
                bookmarks.insert(key, b.clone());
            }
        }
    }
    MiningSyncPayload {
        mined_words: words.into_values().collect(),
        bookmarks: bookmarks.into_values().collect(),
    }
}

fn grammar_status_rank(status: GrammarStatus) -> u8 {
    match status {
        GrammarStatus::New => 0,
        GrammarStatus::Learning => 1,
        GrammarStatus::Known => 2,
    }
}

fn chapter_status_rank(status: ChapterStatus) -> u8 {
    match status {
        ChapterStatus::New => 0,
        ChapterStatus::Reading => 1,
        ChapterStatus::Done => 2,
    }
}

fn merge_point_state(local: &GrammarPointState, remote: &GrammarPointState) -> GrammarPointState {
    let status = if grammar_status_rank(remote.status) > grammar_status_rank(local.status) {
        remote.status
    } else {
        local.status
    };
    let remote_newer = remote.last_reviewed_ms.unwrap_or(0) > local.last_reviewed_ms.unwrap_or(0);
    let note = match (local.note.trim().is_empty(), remote.note.trim().is_empty()) {
        (false, true) => local.note.clone(),
        (true, false) => remote.note.clone(),
        (false, false) => {
            if remote_newer {
                remote.note.clone()
            } else {
                local.note.clone()
            }
        }
        (true, true) => String::new(),
    };
    let (next_checkin_ms, interval_hours) = if remote_newer {
        (remote.next_checkin_ms, remote.interval_hours)
    } else {
        (local.next_checkin_ms, local.interval_hours)
    };
    let synced_from_chapter = if local.synced_from_chapter.is_none()
        || remote.synced_from_chapter.is_none()
    {
        None
    } else {
        local.synced_from_chapter.clone()
    };
    GrammarPointState {
        status,
        note,
        next_checkin_ms,
        last_reviewed_ms: local.last_reviewed_ms.max(remote.last_reviewed_ms),
        review_count: local.review_count.max(remote.review_count),
        interval_hours,
        synced_from_chapter,
    }
}

pub fn merge_study_sync(local: &StudySyncPayload, remote: &StudySyncPayload) -> StudySyncPayload {
    let remote_newer = remote.updated_at_ms > local.updated_at_ms;
    let mut grammar = GrammarTrainerState {
        preferences: if remote_newer {
            remote.grammar.preferences.clone()
        } else {
            local.grammar.preferences.clone()
        },
        points: local.grammar.points.clone(),
        chapters: local.grammar.chapters.clone(),
        known_history: local.grammar.known_history.clone(),
        shinchoku_manual_baseline_pct: local
            .grammar
            .shinchoku_manual_baseline_pct
            .or(remote.grammar.shinchoku_manual_baseline_pct),
        last_synced_shinchoku_pct: local
            .grammar
            .last_synced_shinchoku_pct
            .or(remote.grammar.last_synced_shinchoku_pct),
        custom_points: local.grammar.custom_points.clone(),
    };
    for r_pt in &remote.grammar.custom_points {
        if !grammar.custom_points.iter().any(|l| l.id == r_pt.id) {
            grammar.custom_points.push(r_pt.clone());
        }
    }
    for (id, r_state) in &remote.grammar.points {
        grammar
            .points
            .entry(id.clone())
            .and_modify(|l_state| *l_state = merge_point_state(l_state, r_state))
            .or_insert_with(|| r_state.clone());
    }
    for (id, &r_status) in &remote.grammar.chapters {
        grammar
            .chapters
            .entry(id.clone())
            .and_modify(|l_status| {
                if chapter_status_rank(r_status) > chapter_status_rank(*l_status) {
                    *l_status = r_status;
                }
            })
            .or_insert(r_status);
    }
    for (date, &r_count) in &remote.grammar.known_history {
        grammar
            .known_history
            .entry(date.clone())
            .and_modify(|l_count| *l_count = (*l_count).max(r_count))
            .or_insert(r_count);
    }
    grammar.normalize();

    let mut kana_stats = local.kana.stats.clone();
    for (key, r_perf) in &remote.kana.stats {
        kana_stats
            .entry(key.clone())
            .and_modify(|l_perf| {
                l_perf.attempts = l_perf.attempts.max(r_perf.attempts);
                l_perf.correct = l_perf.correct.max(r_perf.correct);
                l_perf.total_ms = l_perf.total_ms.max(r_perf.total_ms);
                l_perf.best_streak = l_perf.best_streak.max(r_perf.best_streak);
            })
            .or_insert_with(|| r_perf.clone());
    }
    let mut kana = kana::Trainer {
        preferences: if remote_newer {
            remote.kana.preferences.clone()
        } else {
            local.kana.preferences.clone()
        },
        stats: kana_stats,
    };
    kana.normalize();

    let mut conj_forms = local.conjugation.form_stats.clone();
    for (key, r_perf) in &remote.conjugation.form_stats {
        conj_forms
            .entry(key.clone())
            .and_modify(|l_perf| {
                l_perf.attempts = l_perf.attempts.max(r_perf.attempts);
                l_perf.correct = l_perf.correct.max(r_perf.correct);
                l_perf.total_ms = l_perf.total_ms.max(r_perf.total_ms);
                l_perf.best_streak = l_perf.best_streak.max(r_perf.best_streak);
            })
            .or_insert_with(|| r_perf.clone());
    }
    let mut conj_words = local.conjugation.word_stats.clone();
    for (key, r_perf) in &remote.conjugation.word_stats {
        conj_words
            .entry(key.clone())
            .and_modify(|l_perf| {
                l_perf.attempts = l_perf.attempts.max(r_perf.attempts);
                l_perf.correct = l_perf.correct.max(r_perf.correct);
                l_perf.total_ms = l_perf.total_ms.max(r_perf.total_ms);
                l_perf.best_streak = l_perf.best_streak.max(r_perf.best_streak);
            })
            .or_insert_with(|| r_perf.clone());
    }
    let mut conjugation = ConjugationTrainer {
        preferences: if remote_newer {
            remote.conjugation.preferences.clone()
        } else {
            local.conjugation.preferences.clone()
        },
        form_stats: conj_forms,
        word_stats: conj_words,
    };
    conjugation.normalize();

    StudySyncPayload {
        grammar,
        kana,
        conjugation,
        updated_at_ms: local.updated_at_ms.max(remote.updated_at_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viiset_weights_rebalance_cleanly_to_100_percent() {
        let off = viiset_weights(false);
        assert_eq!(off, (45, 40, 10, 5));
        assert_eq!(off.0 + off.1 + off.2 + off.3, 100);

        let on = viiset_weights(true);
        assert_eq!(on, (42, 38, 10, 10));
        assert_eq!(on.0 + on.1 + on.2 + on.3, 100);
    }

    #[test]
    fn sync_merges_resolve_conflicts_deterministically() {
        let lib_a = LibrarySyncPayload {
            sessions: vec![SyncedWatchSession {
                info_hash: "a".repeat(40),
                torrent_title: "Show".into(),
                file_id: 0,
                file_name: "ep1.mkv".into(),
                magnet_or_url: "magnet:?xt=urn:btih:aaa".into(),
                position_sec: 120.0,
                duration_sec: 1400.0,
                playback_rate: 1.0,
                is_playing: false,
                subtitle_offset_ms: 0,
                secondary_subtitle_offset_ms: 0,
                updated_at: "2026-12-05 10:00:00.000".into(),
            }],
            favourites: vec![],
        };
        let lib_b = LibrarySyncPayload {
            sessions: vec![SyncedWatchSession {
                position_sec: 640.0,
                subtitle_offset_ms: -250,
                updated_at: "2026-12-05 11:00:00.000".into(),
                ..lib_a.sessions[0].clone()
            }],
            favourites: vec![SyncedFavourite {
                anime_key: "frieren".into(),
                anime_title: "Frieren".into(),
                torrent_title: "Frieren".into(),
                magnet_or_url: "magnet:?xt=urn:btih:bbb".into(),
                tracker_id: None,
                page_url: None,
                size_formatted: None,
                cover_url: None,
                created_at: "2026-12-05 11:05:00.000".into(),
            }],
        };
        let merged_lib = merge_library_sync(&lib_a, &lib_b);
        assert_eq!(merged_lib.sessions.len(), 1);
        assert_eq!(merged_lib.sessions[0].position_sec, 640.0);
        assert_eq!(merged_lib.sessions[0].subtitle_offset_ms, -250);
        assert_eq!(merged_lib.favourites.len(), 1);

        let mut study_a = StudySyncPayload {
            updated_at_ms: 1000,
            ..Default::default()
        };
        study_a.grammar.points.insert(
            "desu".into(),
            GrammarPointState {
                status: GrammarStatus::Learning,
                note: "polite copula".into(),
                last_reviewed_ms: Some(1000),
                review_count: 1,
                ..Default::default()
            },
        );
        study_a
            .grammar
            .chapters
            .insert("sakubi-being".into(), ChapterStatus::Reading);
        study_a.kana.stats.insert(
            "あ".into(),
            kana::Performance {
                attempts: 10,
                correct: 8,
                total_ms: 5000,
                best_streak: 4,
            },
        );

        let mut study_b = StudySyncPayload {
            updated_at_ms: 2000,
            ..Default::default()
        };
        study_b.grammar.points.insert(
            "desu".into(),
            GrammarPointState {
                status: GrammarStatus::Known,
                note: "updated note".into(),
                last_reviewed_ms: Some(2000),
                review_count: 3,
                ..Default::default()
            },
        );
        study_b
            .grammar
            .chapters
            .insert("sakubi-being".into(), ChapterStatus::Done);
        study_b.kana.stats.insert(
            "あ".into(),
            kana::Performance {
                attempts: 15,
                correct: 14,
                total_ms: 7200,
                best_streak: 9,
            },
        );

        let merged_study = merge_study_sync(&study_a, &study_b);
        assert_eq!(merged_study.grammar.point_status("desu"), GrammarStatus::Known);
        assert_eq!(merged_study.grammar.points["desu"].note, "updated note");
        assert_eq!(merged_study.grammar.chapter_status("sakubi-being"), ChapterStatus::Done);
        assert_eq!(merged_study.kana.stats["あ"].attempts, 15);
        assert_eq!(merged_study.kana.stats["あ"].best_streak, 9);
    }
}
