use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GrammarLevel {
    N5,
    N4,
    N3,
    N2,
    N1,
}

impl GrammarLevel {
    pub const ALL: [Self; 5] = [Self::N5, Self::N4, Self::N3, Self::N2, Self::N1];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::N5 => "N5",
            Self::N4 => "N4",
            Self::N3 => "N3",
            Self::N2 => "N2",
            Self::N1 => "N1",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_uppercase().as_str() {
            "N5" => Some(Self::N5),
            "N4" => Some(Self::N4),
            "N3" => Some(Self::N3),
            "N2" => Some(Self::N2),
            "N1" => Some(Self::N1),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetSource {
    pub name: String,
    pub url: String,
    pub license: String,
    pub license_url: String,
    pub revision: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarSources {
    #[serde(alias = "yokubi")]
    pub sakubi: DatasetSource,
    pub openjlpt: DatasetSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SakubiChapter {
    pub id: String,
    pub number: u32,
    pub title: String,
    pub section: String,
    pub part: String,
    pub summary: String,
    pub body_markdown: String,
    #[serde(default)]
    pub related_grammar_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarExample {
    pub ja: String,
    #[serde(default)]
    pub furigana: Option<String>,
    pub en: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarRegister {
    #[default]
    Neutral,
    Spoken,
    Written,
    Formal,
}

impl GrammarRegister {
    pub fn key(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Spoken => "spoken",
            Self::Written => "written",
            Self::Formal => "formal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Neutral => "Neutral",
            Self::Spoken => "Spoken",
            Self::Written => "Written",
            Self::Formal => "Formal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarPoint {
    pub id: String,
    pub pattern: String,
    #[serde(default)]
    pub reading: Option<String>,
    #[serde(default)]
    pub romaji: String,
    pub level: GrammarLevel,
    pub meaning: String,
    #[serde(default)]
    pub formation: String,
    #[serde(default)]
    pub examples: Vec<GrammarExample>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub register: GrammarRegister,
    #[serde(default)]
    pub match_patterns: Vec<String>,
    #[serde(default)]
    pub related_ids: Vec<String>,
    #[serde(default)]
    pub sakubi_chapter_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarCatalog {
    pub sources: GrammarSources,
    pub chapters: Vec<SakubiChapter>,
    pub grammar_points: Vec<GrammarPoint>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarStatus {
    #[default]
    New,
    Learning,
    Known,
}

impl GrammarStatus {
    pub fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Learning => "learning",
            Self::Known => "known",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Learning => "Learning",
            Self::Known => "Known",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "learning" => Self::Learning,
            "known" => Self::Known,
            _ => Self::New,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::New => Self::Learning,
            Self::Learning => Self::Known,
            Self::Known => Self::New,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChapterStatus {
    #[default]
    New,
    Reading,
    Done,
}

impl ChapterStatus {
    pub fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Reading => "reading",
            Self::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Reading => "Reading",
            Self::Done => "Done",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "reading" => Self::Reading,
            "done" => Self::Done,
            _ => Self::New,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::New => Self::Reading,
            Self::Reading => Self::Done,
            Self::Done => Self::New,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarPath {
    #[default]
    #[serde(alias = "yokubi")]
    Sakubi,
    N5,
    N4,
    N3,
    N2,
    N1,
}

impl GrammarPath {
    pub fn key(self) -> &'static str {
        match self {
            Self::Sakubi => "sakubi",
            Self::N5 => "n5",
            Self::N4 => "n4",
            Self::N3 => "n3",
            Self::N2 => "n2",
            Self::N1 => "n1",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "n5" => Self::N5,
            "n4" => Self::N4,
            "n3" => Self::N3,
            "n2" => Self::N2,
            "n1" => Self::N1,
            _ => Self::Sakubi,
        }
    }

    pub fn level(self) -> Option<GrammarLevel> {
        match self {
            Self::Sakubi => None,
            Self::N5 => Some(GrammarLevel::N5),
            Self::N4 => Some(GrammarLevel::N4),
            Self::N3 => Some(GrammarLevel::N3),
            Self::N2 => Some(GrammarLevel::N2),
            Self::N1 => Some(GrammarLevel::N1),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeMode {
    #[default]
    ImmersionCheck,
    FillNuance,
    ConfusablePairs,
}

impl PracticeMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::ImmersionCheck => "immersion",
            Self::FillNuance => "fill",
            Self::ConfusablePairs => "pairs",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "fill" => Self::FillNuance,
            "pairs" => Self::ConfusablePairs,
            _ => Self::ImmersionCheck,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarSort {
    #[default]
    Default,
    MostSeen,
}

impl GrammarSort {
    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::MostSeen => "most_seen",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "most_seen" => Self::MostSeen,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerMode {
    #[default]
    Typing,
    Choice,
}

impl AnswerMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Typing => "typing",
            Self::Choice => "choice",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "choice" => Self::Choice,
            _ => Self::Typing,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarListOrder {
    #[default]
    CompletedAtBottom,
    LearningFirst,
    Original,
}

impl GrammarListOrder {
    pub fn key(self) -> &'static str {
        match self {
            Self::CompletedAtBottom => "completed_at_bottom",
            Self::LearningFirst => "learning_first",
            Self::Original => "original",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "learning_first" => Self::LearningFirst,
            "original" => Self::Original,
            _ => Self::CompletedAtBottom,
        }
    }

    pub fn point_rank(self, status: GrammarStatus) -> u8 {
        match self {
            Self::CompletedAtBottom => match status {
                GrammarStatus::New | GrammarStatus::Learning => 0,
                GrammarStatus::Known => 1,
            },
            Self::LearningFirst => match status {
                GrammarStatus::Learning => 0,
                GrammarStatus::New => 1,
                GrammarStatus::Known => 2,
            },
            Self::Original => 0,
        }
    }

    pub fn chapter_rank(self, status: ChapterStatus) -> u8 {
        match self {
            Self::CompletedAtBottom => match status {
                ChapterStatus::New | ChapterStatus::Reading => 0,
                ChapterStatus::Done => 1,
            },
            Self::LearningFirst => match status {
                ChapterStatus::Reading => 0,
                ChapterStatus::New => 1,
                ChapterStatus::Done => 2,
            },
            Self::Original => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyTextSize {
    Small,
    #[default]
    Default,
    Large,
    ExtraLarge,
}

impl StudyTextSize {
    pub fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Default => "default",
            Self::Large => "large",
            Self::ExtraLarge => "extra_large",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "small" => Self::Small,
            "large" => Self::Large,
            "extra_large" => Self::ExtraLarge,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyPageWidth {
    Compact,
    #[default]
    Default,
    Wide,
    Full,
}

impl StudyPageWidth {
    pub fn key(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Default => "default",
            Self::Wide => "wide",
            Self::Full => "full",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "compact" => Self::Compact,
            "wide" => Self::Wide,
            "full" => Self::Full,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudySettings {
    pub grammar_list_order: GrammarListOrder,
    pub text_size: StudyTextSize,
    pub page_width: StudyPageWidth,
}

pub fn order_chapters<'a>(
    chapters: &mut [&'a SakubiChapter],
    state: &GrammarTrainerState,
    order: GrammarListOrder,
) {
    if order == GrammarListOrder::Original {
        return;
    }
    chapters.sort_by_key(|ch| order.chapter_rank(state.chapter_status(&ch.id)));
}

pub fn order_grammar_points<'a>(
    points: &mut [&'a GrammarPoint],
    state: &GrammarTrainerState,
    sort: GrammarSort,
    seen_counts: Option<&BTreeMap<String, u32>>,
    order: GrammarListOrder,
) {
    if sort == GrammarSort::MostSeen
        && let Some(map) = seen_counts
    {
        points.sort_by(|a, b| {
            let ca = map.get(&a.id).copied().unwrap_or(0);
            let cb = map.get(&b.id).copied().unwrap_or(0);
            cb.cmp(&ca)
        });
    }
    if order != GrammarListOrder::Original {
        points.sort_by_key(|pt| order.point_rank(state.point_status(&pt.id)));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarPreferences {
    #[serde(default)]
    pub path: GrammarPath,
    #[serde(default)]
    pub practice_mode: PracticeMode,
    #[serde(default)]
    pub answer_mode: AnswerMode,
    #[serde(default)]
    pub show_furigana: bool,
    #[serde(default)]
    pub sort: GrammarSort,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarPointState {
    #[serde(default)]
    pub status: GrammarStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_checkin_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reviewed_ms: Option<i64>,
    #[serde(default)]
    pub review_count: u32,
    #[serde(default)]
    pub interval_hours: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from_chapter: Option<String>,
}

impl GrammarPointState {
    pub fn is_empty(&self) -> bool {
        self.status == GrammarStatus::New
            && self.note.trim().is_empty()
            && self.next_checkin_ms.is_none()
            && self.last_reviewed_ms.is_none()
            && self.review_count == 0
    }

    pub fn record_checkin(&mut self, natural: bool, now_ms: i64) {
        self.last_reviewed_ms = Some(now_ms);
        self.review_count = self.review_count.saturating_add(1);
        let next_hours = if natural {
            match self.interval_hours {
                0 => 24,
                1..=24 => 72,
                25..=72 => 168,
                73..=168 => 336,
                _ => 720,
            }
        } else {
            12
        };
        self.interval_hours = next_hours;
        self.next_checkin_ms = Some(now_ms.saturating_add(i64::from(next_hours) * 3_600_000));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GrammarTrainerState {
    #[serde(default)]
    pub preferences: GrammarPreferences,
    #[serde(default)]
    pub points: BTreeMap<String, GrammarPointState>,
    #[serde(default)]
    pub chapters: BTreeMap<String, ChapterStatus>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub known_history: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shinchoku_manual_baseline_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_shinchoku_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_points: Vec<GrammarPoint>,
}

impl GrammarTrainerState {
    pub fn normalize(&mut self) {
        for state in self.points.values_mut() {
            let trimmed = state.note.trim();
            if trimmed.len() != state.note.len() {
                state.note = trimmed.to_owned();
            }
            if state.note.chars().count() > 2000 {
                state.note = state.note.chars().take(2000).collect();
            }
        }
        self.points.retain(|id, state| !id.trim().is_empty() && !state.is_empty());
        self.chapters
            .retain(|id, status| !id.trim().is_empty() && *status != ChapterStatus::New);
        self.known_history.retain(|date, _| !date.trim().is_empty());
        while self.known_history.len() > 366 {
            if let Some(oldest) = self.known_history.keys().next().cloned() {
                self.known_history.remove(&oldest);
            } else {
                break;
            }
        }
        if let Some(pct) = self.shinchoku_manual_baseline_pct {
            if !pct.is_finite() || pct <= 0.0 {
                self.shinchoku_manual_baseline_pct = None;
            } else {
                self.shinchoku_manual_baseline_pct = Some(round_pct(pct.clamp(0.0, 100.0)));
            }
        }
        if let Some(pct) = self.last_synced_shinchoku_pct {
            if !pct.is_finite() {
                self.last_synced_shinchoku_pct = None;
            } else {
                self.last_synced_shinchoku_pct = Some(round_pct(pct.clamp(0.0, 100.0)));
            }
        }
        let mut seen_custom = BTreeSet::new();
        let mut cleaned_custom = Vec::with_capacity(self.custom_points.len().min(2000));
        for mut pt in std::mem::take(&mut self.custom_points) {
            pt.id = pt.id.trim().to_owned();
            pt.pattern = pt.pattern.trim().to_owned();
            pt.meaning = pt.meaning.trim().to_owned();
            pt.formation = pt.formation.trim().to_owned();
            pt.notes = pt.notes.trim().chars().take(2000).collect();
            pt.source = pt
                .source
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if pt.pattern.is_empty() {
                continue;
            }
            if pt.id.is_empty() {
                pt.id = make_custom_grammar_id(pt.source.as_deref().unwrap_or("custom"), &pt.pattern);
            }
            if pt.match_patterns.is_empty() {
                pt.match_patterns = derive_match_patterns(&pt.pattern);
            }
            if seen_custom.insert(pt.id.clone()) {
                cleaned_custom.push(pt);
                if cleaned_custom.len() >= 2000 {
                    break;
                }
            }
        }
        self.custom_points = cleaned_custom;
    }

    pub fn reset_points<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>) {
        for id in ids {
            self.points.remove(id);
        }
    }

    pub fn reset_chapters(&mut self) {
        self.chapters.clear();
    }

    pub fn set_chapter_status_synced(
        &mut self,
        chapter_id: &str,
        status: ChapterStatus,
        linked_point_ids: &[String],
    ) {
        if status == ChapterStatus::New {
            self.chapters.remove(chapter_id);
        } else {
            self.chapters.insert(chapter_id.to_owned(), status);
        }

        match status {
            ChapterStatus::Reading => {
                for pid in linked_point_ids {
                    let current = self.point_status(pid);
                    if current == GrammarStatus::New {
                        let entry = self.points.entry(pid.clone()).or_default();
                        entry.status = GrammarStatus::Learning;
                        entry.synced_from_chapter = Some(chapter_id.to_owned());
                    }
                }
            }
            ChapterStatus::Done => {
                for pid in linked_point_ids {
                    let current = self.point_status(pid);
                    if matches!(current, GrammarStatus::New | GrammarStatus::Learning) {
                        let entry = self.points.entry(pid.clone()).or_default();
                        let was_new_or_this_chapter = current == GrammarStatus::New
                            || entry.synced_from_chapter.as_deref() == Some(chapter_id);
                        entry.status = GrammarStatus::Known;
                        if was_new_or_this_chapter {
                            entry.synced_from_chapter = Some(chapter_id.to_owned());
                        }
                    }
                }
            }
            ChapterStatus::New => {
                for pid in linked_point_ids {
                    if let Some(entry) = self.points.get_mut(pid)
                        && entry.synced_from_chapter.as_deref() == Some(chapter_id)
                    {
                        entry.status = GrammarStatus::New;
                        entry.synced_from_chapter = None;
                    }
                }
            }
        }
    }

    pub fn reset_all(&mut self) {
        self.points.clear();
        self.chapters.clear();
        self.known_history.clear();
        self.last_synced_shinchoku_pct = None;
    }

    pub fn point_status(&self, id: &str) -> GrammarStatus {
        self.points
            .get(id)
            .map_or(GrammarStatus::New, |s| s.status)
    }

    pub fn chapter_status(&self, id: &str) -> ChapterStatus {
        self.chapters
            .get(id)
            .copied()
            .unwrap_or(ChapterStatus::New)
    }

    pub fn learning_ids(&self) -> BTreeSet<String> {
        self.points
            .iter()
            .filter(|(_, state)| state.status == GrammarStatus::Learning)
            .map(|(id, _)| id.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedGrammarTrainer {
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub trainer: GrammarTrainerState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnimeGrammarExample {
    pub info_hash: String,
    pub torrent_title: String,
    pub anime_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub episode_label: String,
    pub magnet_or_url: String,
    pub timestamp_ms: u64,
    #[serde(default)]
    pub end_ms: u64,
    pub subtitle_offset_ms: i64,
    pub sentence: String,
    #[serde(default)]
    pub prev_sentence: Option<String>,
    #[serde(default)]
    pub next_sentence: Option<String>,
    #[serde(default)]
    pub audio_available: bool,
    pub match_start: usize,
    pub match_end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeGrammarHit {
    pub point_id: String,
    pub pattern: String,
    pub level: GrammarLevel,
    pub meaning: String,
    pub cue_positions: Vec<usize>,
}

pub fn extract_episode_grammar(
    cues: &[crate::subtitles::SubtitleCue],
    catalog: &GrammarCatalog,
) -> Vec<EpisodeGrammarHit> {
    if cues.is_empty() || catalog.grammar_points.is_empty() {
        return Vec::new();
    }
    let items: Vec<LearningMatcherItem> = catalog
        .grammar_points
        .iter()
        .map(|pt| LearningMatcherItem {
            id: pt.id.clone(),
            pattern: pt.pattern.clone(),
            meaning: pt.meaning.clone(),
            level: pt.level,
            match_patterns: pt.match_patterns.clone(),
        })
        .collect();
    let index = GrammarHighlightIndex::compile(&items);
    let mut hits_by_id: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (pos, cue) in cues.iter().enumerate() {
        let text = cue.text.trim();
        if text.is_empty() {
            continue;
        }
        let mut seen_in_cue = BTreeSet::new();
        for span in index.find_spans(text) {
            if seen_in_cue.insert(span.point_id.clone()) {
                hits_by_id.entry(span.point_id).or_default().push(pos);
            }
        }
    }
    let mut results: Vec<EpisodeGrammarHit> = catalog
        .grammar_points
        .iter()
        .filter_map(|pt| {
            let cue_positions = hits_by_id.remove(&pt.id)?;
            Some(EpisodeGrammarHit {
                point_id: pt.id.clone(),
                pattern: format_display_pattern(&pt.pattern).0,
                level: pt.level,
                meaning: pt.meaning.clone(),
                cue_positions,
            })
        })
        .collect();
    results.sort_by(|a, b| {
        b.cue_positions
            .len()
            .cmp(&a.cue_positions.len())
            .then_with(|| a.level.cmp(&b.level))
            .then_with(|| a.pattern.cmp(&b.pattern))
    });
    results
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelGrammarProgress {
    pub level: GrammarLevel,
    pub known: u32,
    pub learning: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrammarProgressSummary {
    pub total_points: u32,
    pub known_points: u32,
    pub learning_points: u32,
    pub known_percentage: f64,
    pub levels: Vec<LevelGrammarProgress>,
    pub chapters_done: u32,
    pub chapters_reading: u32,
    pub chapters_total: u32,
}

pub fn round_pct(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

pub fn trainer_grammar_percentage(known: u32, total: u32) -> f64 {
    if total == 0 {
        return 0.0;
    }
    round_pct((f64::from(known) * 100.0 / f64::from(total)).clamp(0.0, 100.0))
}

pub fn reconcile_grammar_percentage(
    known: u32,
    total: u32,
    manual_baseline_pct: Option<f64>,
) -> f64 {
    let trainer_pct = trainer_grammar_percentage(known, total);
    let baseline = manual_baseline_pct
        .filter(|v| v.is_finite())
        .map_or(0.0, |v| round_pct(v.clamp(0.0, 100.0)));
    round_pct(trainer_pct.max(baseline))
}

pub fn compute_progress_summary(
    catalog: &GrammarCatalog,
    state: &GrammarTrainerState,
) -> GrammarProgressSummary {
    let mut levels = Vec::with_capacity(5);
    let mut known_points = 0_u32;
    let mut learning_points = 0_u32;

    for level in GrammarLevel::ALL {
        let mut total = 0_u32;
        let mut known = 0_u32;
        let mut learning = 0_u32;
        for pt in catalog
            .grammar_points
            .iter()
            .chain(state.custom_points.iter())
            .filter(|p| p.level == level)
        {
            total += 1;
            match state.point_status(&pt.id) {
                GrammarStatus::Known => known += 1,
                GrammarStatus::Learning => learning += 1,
                GrammarStatus::New => {}
            }
        }
        known_points += known;
        learning_points += learning;
        levels.push(LevelGrammarProgress {
            level,
            known,
            learning,
            total,
        });
    }

    let total_points = (catalog.grammar_points.len() + state.custom_points.len()) as u32;
    let mut chapters_done = 0_u32;
    let mut chapters_reading = 0_u32;
    for ch in &catalog.chapters {
        match state.chapter_status(&ch.id) {
            ChapterStatus::Done => chapters_done += 1,
            ChapterStatus::Reading => chapters_reading += 1,
            ChapterStatus::New => {}
        }
    }

    GrammarProgressSummary {
        total_points,
        known_points,
        learning_points,
        known_percentage: trainer_grammar_percentage(known_points, total_points),
        levels,
        chapters_done,
        chapters_reading,
        chapters_total: catalog.chapters.len() as u32,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FuriganaSegment {
    Plain(String),
    Ruby { base: String, reading: String },
}

pub fn format_display_pattern(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    let (base, qualifier) = split_trailing_qualifier(trimmed);
    let cleaned = base
        .split('/')
        .map(|part| {
            part.trim()
                .trim_start_matches(['〜', '～', '~'])
                .trim_start()
        })
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let pattern = if cleaned.is_empty() {
        base.trim().to_owned()
    } else {
        cleaned
    };
    (pattern, qualifier)
}

fn split_trailing_qualifier(s: &str) -> (&str, Option<String>) {
    for (open, close) in [('（', '）'), ('(', ')')] {
        if let Some(without_close) = s.strip_suffix(close)
            && let Some(open_idx) = without_close.rfind(open)
        {
            let inside = without_close[open_idx + open.len_utf8()..].trim();
            // Treat trailing parentheticals containing ASCII letters as English disambiguations.
            if !inside.is_empty() && inside.chars().any(|c| c.is_ascii_alphabetic()) {
                let prefix = without_close[..open_idx].trim();
                if !prefix.is_empty() {
                    return (prefix, Some(format!("({inside})")));
                }
            }
        }
    }
    (s, None)
}

pub fn parse_furigana(input: &str) -> Vec<FuriganaSegment> {
    let mut out = Vec::new();
    let mut rest = input;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            out.push(FuriganaSegment::Plain(rest[..open].to_owned()));
        }
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            out.push(FuriganaSegment::Plain(rest[open..].to_owned()));
            return out;
        };
        let inside = &after_open[..close];
        if let Some((base, reading)) = inside.split_once('|') {
            out.push(FuriganaSegment::Ruby {
                base: base.to_owned(),
                reading: reading.to_owned(),
            });
        } else {
            out.push(FuriganaSegment::Plain(format!("{{{inside}}}")));
        }
        rest = &after_open[close + 1..];
    }
    if !rest.is_empty() {
        out.push(FuriganaSegment::Plain(rest.to_owned()));
    }
    out
}

pub fn find_grammar_match(sentence: &str, patterns: &[String]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for pat in patterns {
        let pat = pat.trim();
        if pat.is_empty() {
            continue;
        }
        let mut search_from = 0;
        while let Some(rel) = sentence[search_from..].find(pat) {
            let start = search_from + rel;
            let end = start + pat.len();
            if is_plausible_boundary(sentence, start, end, pat) {
                let better = match best {
                    None => true,
                    Some((b_start, b_end)) => {
                        let cur_len = end - start;
                        let best_len = b_end - b_start;
                        cur_len > best_len || (cur_len == best_len && start < b_start)
                    }
                };
                if better {
                    best = Some((start, end));
                }
                break;
            }
            search_from = start + pat.chars().next().map_or(1, char::len_utf8);
            if search_from >= sentence.len() {
                break;
            }
        }
    }
    best
}

fn is_kanji(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

fn is_katakana(c: char) -> bool {
    matches!(c as u32, 0x30A0..=0x30FF)
}

fn is_hiragana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x309F)
}

fn is_plausible_boundary(sentence: &str, start: usize, end: usize, pat: &str) -> bool {
    let char_len = pat.chars().count();
    let prev = sentence[..start].chars().next_back();
    let next = sentence[end..].chars().next();

    if char_len == 1 {
        let ch = pat.chars().next().unwrap_or(' ');
        if is_hiragana(ch) {
            // Single-character particles should not match inside a pure katakana/ascii word
            // and should have a plausible Japanese left context.
            let left_ok = prev.is_some_and(|p| is_kanji(p) || is_katakana(p) || is_hiragana(p));
            let right_ok = next.is_none()
                || next.is_some_and(|n| !matches!(n, 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ー'));
            return left_ok && right_ok;
        }
    }

    // Avoid matching a pure-katakana pattern in the middle of a longer katakana word.
    if pat.chars().all(is_katakana)
        && (prev.is_some_and(is_katakana) || next.is_some_and(is_katakana))
    {
        return false;
    }

    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearningMatcherItem {
    pub id: String,
    pub pattern: String,
    pub meaning: String,
    pub level: GrammarLevel,
    pub match_patterns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrammarHighlightSpan {
    pub start: usize,
    pub end: usize,
    pub point_id: String,
    pub pattern: String,
    pub meaning: String,
    pub level: GrammarLevel,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrammarHighlightIndex {
    buckets: BTreeMap<char, Vec<CompiledMatcher>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CompiledMatcher {
    literal: String,
    point_id: String,
    pattern: String,
    meaning: String,
    level: GrammarLevel,
}

impl GrammarHighlightIndex {
    pub fn compile(items: &[LearningMatcherItem]) -> Self {
        let mut buckets: BTreeMap<char, Vec<CompiledMatcher>> = BTreeMap::new();
        for item in items {
            for literal in &item.match_patterns {
                let literal = literal.trim();
                let chars = literal.chars().count();
                // Skip 1-character pure hiragana particles in live subtitle highlighting
                // to avoid noisy false positives on basic particles.
                if chars == 0 || (chars == 1 && literal.chars().all(is_hiragana)) {
                    continue;
                }
                if let Some(first) = literal.chars().next() {
                    buckets.entry(first).or_default().push(CompiledMatcher {
                        literal: literal.to_owned(),
                        point_id: item.id.clone(),
                        pattern: item.pattern.clone(),
                        meaning: item.meaning.clone(),
                        level: item.level,
                    });
                }
            }
        }
        for list in buckets.values_mut() {
            list.sort_unstable_by(|a, b| {
                b.literal
                    .len()
                    .cmp(&a.literal.len())
                    .then_with(|| a.literal.cmp(&b.literal))
            });
            list.dedup_by(|a, b| a.literal == b.literal && a.point_id == b.point_id);
        }
        Self { buckets }
    }

    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    pub fn find_spans(&self, text: &str) -> Vec<GrammarHighlightSpan> {
        if self.buckets.is_empty() || text.is_empty() {
            return Vec::new();
        }
        let mut spans = Vec::new();
        let mut offset = 0;
        while offset < text.len() {
            let remaining = &text[offset..];
            let Some(ch) = remaining.chars().next() else {
                break;
            };
            let matched = self.buckets.get(&ch).and_then(|list| {
                list.iter().find(|entry| {
                    remaining.starts_with(&entry.literal)
                        && is_plausible_boundary(
                            text,
                            offset,
                            offset + entry.literal.len(),
                            &entry.literal,
                        )
                })
            });
            if let Some(entry) = matched {
                let end = offset + entry.literal.len();
                spans.push(GrammarHighlightSpan {
                    start: offset,
                    end,
                    point_id: entry.point_id.clone(),
                    pattern: entry.pattern.clone(),
                    meaning: entry.meaning.clone(),
                    level: entry.level,
                });
                offset = end;
            } else {
                offset += ch.len_utf8();
            }
        }
        spans
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillBlankPrompt {
    pub before: String,
    pub answer: String,
    pub after: String,
    pub accepted: Vec<String>,
    pub translation: String,
}

pub fn build_fill_blank(point: &GrammarPoint, example: &GrammarExample) -> Option<FillBlankPrompt> {
    let (start, end) = find_grammar_match(&example.ja, &point.match_patterns)?;
    let answer = example.ja[start..end].to_owned();
    let mut accepted = vec![answer.clone()];
    for pat in &point.match_patterns {
        let trimmed = pat.trim();
        if !trimmed.is_empty() && !accepted.iter().any(|a| a == trimmed) {
            accepted.push(trimmed.to_owned());
        }
    }
    Some(FillBlankPrompt {
        before: example.ja[..start].to_owned(),
        answer,
        after: example.ja[end..].to_owned(),
        accepted,
        translation: example.en.clone(),
    })
}

pub fn romaji_to_hiragana(input: &str) -> String {
    convert_romaji(input, false)
}

pub fn finalize_romaji_to_hiragana(input: &str) -> String {
    convert_romaji(input, true)
}

fn convert_romaji(input: &str, finalize: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if !ch.is_ascii_alphabetic() && ch != '-' && ch != '\'' {
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '-' {
            out.push('ー');
            i += 1;
            continue;
        }
        if ch == '\'' {
            i += 1;
            continue;
        }

        let remaining: String = chars[i..]
            .iter()
            .take(4)
            .map(|c| c.to_ascii_lowercase())
            .collect();

        // Handle double consonants -> っ (except nn)
        if remaining.len() >= 2 {
            let b = remaining.as_bytes();
            let c0 = b[0];
            let c1 = b[1];
            if c0 == c1 && is_geminate_consonant(c0) {
                out.push('っ');
                i += 1;
                continue;
            }
            if c0 == b't' && c1 == b'c' && remaining.starts_with("tch") {
                out.push('っ');
                i += 1;
                continue;
            }
        }

        // Handle n / nn / n'
        if remaining.starts_with("nn") {
            out.push('ん');
            i += 2;
            continue;
        }
        if remaining.starts_with("n'") {
            out.push('ん');
            i += 2;
            continue;
        }
        if remaining.starts_with('n') {
            if remaining.len() == 1 {
                if finalize {
                    out.push('ん');
                } else {
                    out.push(chars[i]);
                }
                i += 1;
                continue;
            }
            let next = remaining.as_bytes()[1];
            if !matches!(next, b'a' | b'i' | b'u' | b'e' | b'o' | b'y' | b'n') {
                out.push('ん');
                i += 1;
                continue;
            }
        }

        if let Some((kana, consumed)) = match_romaji_prefix(&remaining) {
            out.push_str(kana);
            i += consumed;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }

    out
}

fn is_geminate_consonant(b: u8) -> bool {
    matches!(
        b,
        b'b' | b'c'
            | b'd'
            | b'f'
            | b'g'
            | b'h'
            | b'j'
            | b'k'
            | b'm'
            | b'p'
            | b'r'
            | b's'
            | b't'
            | b'v'
            | b'w'
            | b'y'
            | b'z'
    )
}

fn match_romaji_prefix(s: &str) -> Option<(&'static str, usize)> {
    const TABLE: &[(&str, &str)] = &[
        // 4-char
        ("ltsu", "っ"),
        ("xtsu", "っ"),
        // 3-char
        ("sha", "しゃ"),
        ("shi", "し"),
        ("shu", "しゅ"),
        ("she", "しぇ"),
        ("sho", "しょ"),
        ("cha", "ちゃ"),
        ("chi", "ち"),
        ("chu", "ちゅ"),
        ("che", "ちぇ"),
        ("cho", "ちょ"),
        ("tsu", "つ"),
        ("kya", "きゃ"),
        ("kyu", "きゅ"),
        ("kyo", "きょ"),
        ("gya", "ぎゃ"),
        ("gyu", "ぎゅ"),
        ("gyo", "ぎょ"),
        ("sya", "しゃ"),
        ("syu", "しゅ"),
        ("syo", "しょ"),
        ("zya", "じゃ"),
        ("zyu", "じゅ"),
        ("zyo", "じょ"),
        ("jya", "じゃ"),
        ("jyu", "じゅ"),
        ("jyo", "じょ"),
        ("tya", "ちゃ"),
        ("tyu", "ちゅ"),
        ("tyo", "ちょ"),
        ("cya", "ちゃ"),
        ("cyu", "ちゅ"),
        ("cyo", "ちょ"),
        ("dya", "ぢゃ"),
        ("dyu", "ぢゅ"),
        ("dyo", "ぢょ"),
        ("nya", "にゃ"),
        ("nyu", "にゅ"),
        ("nyo", "にょ"),
        ("hya", "ひゃ"),
        ("hyu", "ひゅ"),
        ("hyo", "ひょ"),
        ("bya", "びゃ"),
        ("byu", "びゅ"),
        ("byo", "びょ"),
        ("pya", "ぴゃ"),
        ("pyu", "ぴゅ"),
        ("pyo", "ぴょ"),
        ("mya", "みゃ"),
        ("myu", "みゅ"),
        ("myo", "みょ"),
        ("rya", "りゃ"),
        ("ryu", "りゅ"),
        ("ryo", "りょ"),
        ("lya", "ゃ"),
        ("lyu", "ゅ"),
        ("lyo", "ょ"),
        ("xya", "ゃ"),
        ("xyu", "ゅ"),
        ("xyo", "ょ"),
        ("ltu", "っ"),
        ("xtu", "っ"),
        ("dzu", "づ"),
        ("dji", "ぢ"),
        // 2-char
        ("ka", "か"),
        ("ki", "き"),
        ("ku", "く"),
        ("ke", "け"),
        ("ko", "こ"),
        ("ga", "が"),
        ("gi", "ぎ"),
        ("gu", "ぐ"),
        ("ge", "げ"),
        ("go", "ご"),
        ("sa", "さ"),
        ("si", "し"),
        ("su", "す"),
        ("se", "せ"),
        ("so", "そ"),
        ("za", "ざ"),
        ("zi", "じ"),
        ("zu", "ず"),
        ("ze", "ぜ"),
        ("zo", "ぞ"),
        ("ja", "じゃ"),
        ("ji", "じ"),
        ("ju", "じゅ"),
        ("je", "じぇ"),
        ("jo", "じょ"),
        ("ta", "た"),
        ("ti", "ち"),
        ("tu", "つ"),
        ("te", "て"),
        ("to", "と"),
        ("da", "だ"),
        ("di", "ぢ"),
        ("du", "づ"),
        ("de", "で"),
        ("do", "ど"),
        ("na", "な"),
        ("ni", "に"),
        ("nu", "ぬ"),
        ("ne", "ね"),
        ("no", "の"),
        ("ha", "は"),
        ("hi", "ひ"),
        ("hu", "ふ"),
        ("fu", "ふ"),
        ("he", "へ"),
        ("ho", "ほ"),
        ("fa", "ふぁ"),
        ("fi", "ふぃ"),
        ("fe", "ふぇ"),
        ("fo", "ふぉ"),
        ("ba", "ば"),
        ("bi", "び"),
        ("bu", "ぶ"),
        ("be", "べ"),
        ("bo", "ぼ"),
        ("pa", "ぱ"),
        ("pi", "ぴ"),
        ("pu", "ぷ"),
        ("pe", "ぺ"),
        ("po", "ぽ"),
        ("ma", "ま"),
        ("mi", "み"),
        ("mu", "む"),
        ("me", "め"),
        ("mo", "も"),
        ("ya", "や"),
        ("yu", "ゆ"),
        ("yo", "よ"),
        ("ra", "ら"),
        ("ri", "り"),
        ("ru", "る"),
        ("re", "れ"),
        ("ro", "ろ"),
        ("wa", "わ"),
        ("wi", "ゐ"),
        ("we", "ゑ"),
        ("wo", "を"),
        ("la", "ぁ"),
        ("li", "ぃ"),
        ("lu", "ぅ"),
        ("le", "ぇ"),
        ("lo", "ぉ"),
        ("xa", "ぁ"),
        ("xi", "ぃ"),
        ("xu", "ぅ"),
        ("xe", "ぇ"),
        ("xo", "ぉ"),
        ("va", "ゔぁ"),
        ("vi", "ゔぃ"),
        ("vu", "ゔ"),
        ("ve", "ゔぇ"),
        ("vo", "ゔぉ"),
        // 1-char vowels
        ("a", "あ"),
        ("i", "い"),
        ("u", "う"),
        ("e", "え"),
        ("o", "お"),
    ];

    for &(romaji, kana) in TABLE {
        if s.starts_with(romaji) {
            return Some((kana, romaji.len()));
        }
    }
    None
}

/// Normalizes a Japanese grammar pattern for fuzzy matching across books and catalogs.
/// Strips wave dashes (`〜`, `～`, `~`), whitespace, and optional parenthetical hints.
pub fn normalize_grammar_pattern(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren_depth: u32 = 0;
    for ch in raw.chars() {
        match ch {
            '(' | '（' | '[' | '［' => paren_depth = paren_depth.saturating_add(1),
            ')' | '）' | ']' | '］' => paren_depth = paren_depth.saturating_sub(1),
            _ if paren_depth > 0 => {}
            '〜' | '～' | '~' | '・' | '　' | ' ' | '\t' | '。' | '、' | '.' | ',' | '!' | '?'
            | '！' | '？' | '「' | '」' | '『' | '』' => {}
            _ => {
                for lower in ch.to_lowercase() {
                    out.push(lower);
                }
            }
        }
    }
    out
}

/// Derives default subtitle match patterns from a grammar pattern string.
pub fn derive_match_patterns(pattern: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in pattern.split(['/', '／', '・', '、']) {
        let cleaned = normalize_grammar_pattern(part);
        if cleaned.chars().count() >= 2 && !out.contains(&cleaned) {
            out.push(cleaned);
        }
    }
    if out.is_empty() {
        let fallback = normalize_grammar_pattern(pattern);
        if !fallback.is_empty() {
            out.push(fallback);
        }
    }
    out
}

/// Generates a deterministic, URL-safe custom grammar ID from source + pattern.
pub fn make_custom_grammar_id(source: &str, pattern: &str) -> String {
    let norm_src = source.trim().to_ascii_lowercase();
    let norm_pat = normalize_grammar_pattern(pattern);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in norm_src.as_bytes().iter().chain(b"|").chain(norm_pat.as_bytes()) {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let slug: String = norm_src
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        format!("custom-{hash:012x}")
    } else {
        format!("custom-{slug}-{hash:012x}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedBookGrammarEntry {
    pub pattern: String,
    pub meaning: String,
    pub level: Option<GrammarLevel>,
    pub notes: String,
}

/// Parses grammar entries from raw textbook / book / markdown / CSV / TSV / bullet text.
pub fn parse_grammar_book_text(text: &str) -> Vec<ParsedBookGrammarEntry> {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();

    for raw_line in text.lines() {
        let mut line = raw_line.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("```")
            || line.chars().all(|c| matches!(c, '|' | '-' | ':' | '=' | ' '))
        {
            continue;
        }
        // Strip bullet/numbered list prefix.
        if let Some(rest) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("• "))
            .or_else(|| line.strip_prefix("・"))
        {
            line = rest.trim();
        } else {
            let bytes = line.as_bytes();
            let mut i = 0;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i > 0 && i < bytes.len() && matches!(bytes[i], b'.' | b')') {
                line = line[i + 1..].trim();
            }
        }
        if line.is_empty() {
            continue;
        }

        // Markdown table row: `| pattern | meaning | level | notes |`
        let (pattern_raw, meaning_raw, level_hint, notes_raw) = if line.contains('|') {
            let cols: Vec<&str> = line
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            if cols.len() >= 2 {
                let first_lower = cols[0].to_ascii_lowercase();
                if matches!(first_lower.as_str(), "grammar" | "pattern" | "point" | "expression") {
                    continue;
                }
                let lvl = cols.get(2).and_then(|c| GrammarLevel::from_key(c));
                let note = if lvl.is_some() {
                    cols.get(3).copied().unwrap_or("")
                } else {
                    cols.get(2).copied().unwrap_or("")
                };
                (cols[0], cols[1], lvl, note)
            } else {
                (line, "", None, "")
            }
        } else if let Some((left, right)) = line.split_once('\t') {
            let parts: Vec<&str> = right.split('\t').map(str::trim).collect();
            let lvl = parts.get(1).and_then(|c| GrammarLevel::from_key(c));
            let note = if lvl.is_some() {
                parts.get(2).copied().unwrap_or("")
            } else {
                parts.get(1).copied().unwrap_or("")
            };
            (left.trim(), parts.first().copied().unwrap_or(""), lvl, note)
        } else if let Some((left, right)) = line
            .split_once(" — ")
            .or_else(|| line.split_once(" – "))
            .or_else(|| line.split_once(" - "))
            .or_else(|| line.split_once("："))
            .or_else(|| line.split_once(": "))
        {
            (left.trim(), right.trim(), None, "")
        } else {
            (line, "", None, "")
        };

        let pattern = pattern_raw
            .trim_matches(|c| matches!(c, '`' | '*' | '_' | '"' | '\''))
            .trim()
            .to_owned();
        if pattern.is_empty() || pattern.chars().count() > 64 {
            continue;
        }
        let norm = normalize_grammar_pattern(&pattern);
        if norm.is_empty() || !seen.insert(norm) {
            continue;
        }

        let mut level = level_hint;
        let mut meaning = meaning_raw.trim().to_owned();
        if level.is_none() {
            for tag in ["[N5]", "(N5)", "[N4]", "(N4)", "[N3]", "(N3)", "[N2]", "(N2)", "[N1]", "(N1)"] {
                if meaning.contains(tag) {
                    level = GrammarLevel::from_key(&tag[1..3]);
                    meaning = meaning.replace(tag, "").trim().to_owned();
                    break;
                }
            }
        }

        entries.push(ParsedBookGrammarEntry {
            pattern,
            meaning,
            level,
            notes: notes_raw.trim().to_owned(),
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn romaji_to_hiragana_handles_common_patterns() {
        assert_eq!(romaji_to_hiragana("teiru"), "ている");
        assert_eq!(romaji_to_hiragana("nakerebanaranai"), "なければならない");
        assert_eq!(romaji_to_hiragana("kamoshirenai"), "かもしれない");
        assert_eq!(romaji_to_hiragana("yotte"), "よって");
        assert_eq!(romaji_to_hiragana("kankei"), "かんけい");
        assert_eq!(romaji_to_hiragana("n"), "n");
        assert_eq!(finalize_romaji_to_hiragana("kantan"), "かんたん");
        assert_eq!(romaji_to_hiragana("n'a"), "んあ");
        assert_eq!(romaji_to_hiragana("nn"), "ん");
        assert_eq!(romaji_to_hiragana("chotto"), "ちょっと");
        assert_eq!(romaji_to_hiragana("shita"), "した");
        assert_eq!(romaji_to_hiragana("tsumori"), "つもり");
        assert_eq!(romaji_to_hiragana("に際して"), "に際して");
    }

    #[test]
    fn parse_furigana_splits_ruby_segments() {
        let segs = parse_furigana("{散歩|さんぽ}がてら、{駅前|えきまえ}へ。");
        assert_eq!(
            segs,
            vec![
                FuriganaSegment::Ruby {
                    base: "散歩".into(),
                    reading: "さんぽ".into(),
                },
                FuriganaSegment::Plain("がてら、".into()),
                FuriganaSegment::Ruby {
                    base: "駅前".into(),
                    reading: "えきまえ".into(),
                },
                FuriganaSegment::Plain("へ。".into()),
            ]
        );
    }

    #[test]
    fn grammar_highlight_index_skips_single_kana_and_matches_learning_points() {
        let index = GrammarHighlightIndex::compile(&[
            LearningMatcherItem {
                id: "wa".into(),
                pattern: "〜は".into(),
                meaning: "topic marker".into(),
                level: GrammarLevel::N5,
                match_patterns: vec!["は".into()],
            },
            LearningMatcherItem {
                id: "kamoshirenai".into(),
                pattern: "〜かもしれない".into(),
                meaning: "might; maybe".into(),
                level: GrammarLevel::N4,
                match_patterns: vec!["かもしれない".into()],
            },
        ]);
        let spans = index.find_spans("明日は雨が降るかもしれない。");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].point_id, "kamoshirenai");
        assert_eq!(&"明日は雨が降るかもしれない。"[spans[0].start..spans[0].end], "かもしれない");
    }

    #[test]
    fn format_display_pattern_strips_leading_tildes_and_splits_qualifiers() {
        assert_eq!(
            format_display_pattern("〜が（subject）"),
            ("が".into(), Some("(subject)".into()))
        );
        assert_eq!(
            format_display_pattern("〜くらい / 〜ぐらい（approximately）"),
            ("くらい / ぐらい".into(), Some("(approximately)".into()))
        );
        assert_eq!(
            format_display_pattern("〜の方が〜より"),
            ("の方が〜より".into(), None)
        );
        assert_eq!(
            format_display_pattern("〜ではありません / 〜じゃない"),
            ("ではありません / じゃない".into(), None)
        );
        assert_eq!(
            format_display_pattern("〜たり〜たりする"),
            ("たり〜たりする".into(), None)
        );
        assert_eq!(
            format_display_pattern("何も〜ない / 誰も〜ない"),
            ("何も〜ない / 誰も〜ない".into(), None)
        );
    }

    #[test]
    fn extract_episode_grammar_counts_occurrences_and_orders_by_frequency() {
        let cat = GrammarCatalog {
            sources: GrammarSources {
                sakubi: DatasetSource {
                    name: "Sakubi".into(),
                    url: "https://sakubi.neocities.org/".into(),
                    license: "CC0 1.0".into(),
                    license_url: "https://creativecommons.org/publicdomain/zero/1.0/".into(),
                    revision: "test".into(),
                    note: String::new(),
                },
                openjlpt: DatasetSource {
                    name: "OpenJLPT".into(),
                    url: "https://github.com/evanclan/OpenJLPT".into(),
                    license: "CC BY-SA 4.0".into(),
                    license_url: "https://creativecommons.org/licenses/by-sa/4.0/".into(),
                    revision: "test".into(),
                    note: String::new(),
                },
            },
            chapters: Vec::new(),
            grammar_points: vec![
                GrammarPoint {
                    id: "kamoshirenai".into(),
                    pattern: "〜かもしれない".into(),
                    reading: None,
                    romaji: "kamoshirenai".into(),
                    level: GrammarLevel::N4,
                    meaning: "might".into(),
                    formation: String::new(),
                    examples: Vec::new(),
                    tags: Vec::new(),
                    notes: String::new(),
                    register: GrammarRegister::Neutral,
                    match_patterns: vec!["かもしれない".into()],
                    related_ids: Vec::new(),
                    sakubi_chapter_id: None,
                    source: None,
                },
                GrammarPoint {
                    id: "tsumori".into(),
                    pattern: "〜つもり".into(),
                    reading: None,
                    romaji: "tsumori".into(),
                    level: GrammarLevel::N4,
                    meaning: "intend to".into(),
                    formation: String::new(),
                    examples: Vec::new(),
                    tags: Vec::new(),
                    notes: String::new(),
                    register: GrammarRegister::Neutral,
                    match_patterns: vec!["つもり".into()],
                    related_ids: Vec::new(),
                    sakubi_chapter_id: None,
                    source: None,
                },
            ],
        };
        let cues = vec![
            crate::subtitles::SubtitleCue {
                index: 0,
                start_ms: 1000,
                end_ms: 3000,
                text: "雨が降るかもしれない。".into(),
                speaker: None,
            },
            crate::subtitles::SubtitleCue {
                index: 1,
                start_ms: 4000,
                end_ms: 6000,
                text: "行くつもりだ。".into(),
                speaker: None,
            },
            crate::subtitles::SubtitleCue {
                index: 2,
                start_ms: 7000,
                end_ms: 9000,
                text: "明日も雨かもしれない。".into(),
                speaker: None,
            },
        ];
        let hits = extract_episode_grammar(&cues, &cat);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].point_id, "kamoshirenai");
        assert_eq!(hits[0].cue_positions, vec![0, 2]);
        assert_eq!(hits[1].point_id, "tsumori");
        assert_eq!(hits[1].cue_positions, vec![1]);
    }

    #[test]
    fn sakubi_chapter_sync_promotes_and_safely_reverts_only_auto_synced_points() {
        let mut state = GrammarTrainerState::default();
        let linked = vec!["desu".into(), "da".into(), "deshita".into()];

        // User already manually marked `da` as Known.
        state.points.insert(
            "da".into(),
            GrammarPointState {
                status: GrammarStatus::Known,
                ..Default::default()
            },
        );

        // Chapter -> Reading: promotes New -> Learning, never downgrades Known.
        state.set_chapter_status_synced("sakubi-being", ChapterStatus::Reading, &linked);
        assert_eq!(state.chapter_status("sakubi-being"), ChapterStatus::Reading);
        assert_eq!(state.point_status("desu"), GrammarStatus::Learning);
        assert_eq!(state.point_status("da"), GrammarStatus::Known);
        assert_eq!(state.point_status("deshita"), GrammarStatus::Learning);

        // Chapter -> Done: promotes New/Learning -> Known.
        state.set_chapter_status_synced("sakubi-being", ChapterStatus::Done, &linked);
        assert_eq!(state.point_status("desu"), GrammarStatus::Known);
        assert_eq!(state.point_status("da"), GrammarStatus::Known);
        assert_eq!(state.point_status("deshita"), GrammarStatus::Known);

        // User explicitly adjusts `deshita` manually (clears synced_from_chapter).
        if let Some(entry) = state.points.get_mut("deshita") {
            entry.status = GrammarStatus::Learning;
            entry.synced_from_chapter = None;
        }

        // Chapter -> New: reverts only exclusively auto-synced `desu`, preserving manual `da` and `deshita`.
        state.set_chapter_status_synced("sakubi-being", ChapterStatus::New, &linked);
        assert_eq!(state.point_status("desu"), GrammarStatus::New);
        assert_eq!(state.point_status("da"), GrammarStatus::Known);
        assert_eq!(state.point_status("deshita"), GrammarStatus::Learning);
    }

    #[test]
    fn reconcile_grammar_percentage_preserves_manual_baseline_without_double_counting() {
        assert_eq!(reconcile_grammar_percentage(0, 526, Some(35.0)), 35.0);
        assert_eq!(reconcile_grammar_percentage(53, 526, Some(35.0)), 35.0);
        assert_eq!(reconcile_grammar_percentage(263, 526, Some(35.0)), 50.0);
        assert_eq!(reconcile_grammar_percentage(263, 526, None), 50.0);
    }

    #[test]
    fn grammar_list_ordering_modes_apply_cleanly_to_chapters_and_points() {
        let mk_chapter = |id: &str, number: u32| SakubiChapter {
            id: id.into(),
            number,
            title: id.into(),
            section: String::new(),
            part: String::new(),
            summary: String::new(),
            body_markdown: String::new(),
            related_grammar_ids: Vec::new(),
        };
        let chapters = vec![
            mk_chapter("ch1", 1),
            mk_chapter("ch2", 2),
            mk_chapter("ch3", 3),
            mk_chapter("ch4", 4),
        ];

        let mk_point = |id: &str| GrammarPoint {
            id: id.into(),
            pattern: id.into(),
            reading: None,
            romaji: id.into(),
            level: GrammarLevel::N5,
            meaning: id.into(),
            formation: String::new(),
            examples: Vec::new(),
            tags: Vec::new(),
            notes: String::new(),
            register: GrammarRegister::Neutral,
            match_patterns: Vec::new(),
            related_ids: Vec::new(),
            sakubi_chapter_id: None,
            source: None,
        };
        let points = vec![
            mk_point("p1"),
            mk_point("p2"),
            mk_point("p3"),
            mk_point("p4"),
        ];

        let mut state = GrammarTrainerState::default();
        state.chapters.insert("ch1".into(), ChapterStatus::Done);
        state.chapters.insert("ch3".into(), ChapterStatus::Reading);
        state.points.insert(
            "p1".into(),
            GrammarPointState {
                status: GrammarStatus::Known,
                ..Default::default()
            },
        );
        state.points.insert(
            "p3".into(),
            GrammarPointState {
                status: GrammarStatus::Learning,
                ..Default::default()
            },
        );

        let mut ch_bottom: Vec<&SakubiChapter> = chapters.iter().collect();
        order_chapters(&mut ch_bottom, &state, GrammarListOrder::CompletedAtBottom);
        assert_eq!(
            ch_bottom.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["ch2", "ch3", "ch4", "ch1"]
        );

        let mut ch_learning: Vec<&SakubiChapter> = chapters.iter().collect();
        order_chapters(&mut ch_learning, &state, GrammarListOrder::LearningFirst);
        assert_eq!(
            ch_learning.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["ch3", "ch2", "ch4", "ch1"]
        );

        let mut ch_orig: Vec<&SakubiChapter> = chapters.iter().collect();
        order_chapters(&mut ch_orig, &state, GrammarListOrder::Original);
        assert_eq!(
            ch_orig.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["ch1", "ch2", "ch3", "ch4"]
        );

        let mut counts = BTreeMap::new();
        counts.insert("p1".into(), 50);
        counts.insert("p4".into(), 30);
        counts.insert("p2".into(), 10);
        counts.insert("p3".into(), 5);

        let mut pt_bottom: Vec<&GrammarPoint> = points.iter().collect();
        order_grammar_points(
            &mut pt_bottom,
            &state,
            GrammarSort::MostSeen,
            Some(&counts),
            GrammarListOrder::CompletedAtBottom,
        );
        assert_eq!(
            pt_bottom.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["p4", "p2", "p3", "p1"]
        );

        let mut pt_learning: Vec<&GrammarPoint> = points.iter().collect();
        order_grammar_points(
            &mut pt_learning,
            &state,
            GrammarSort::Default,
            None,
            GrammarListOrder::LearningFirst,
        );
        assert_eq!(
            pt_learning.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["p3", "p2", "p4", "p1"]
        );

        let mut pt_orig: Vec<&GrammarPoint> = points.iter().collect();
        order_grammar_points(
            &mut pt_orig,
            &state,
            GrammarSort::MostSeen,
            Some(&counts),
            GrammarListOrder::Original,
        );
        assert_eq!(
            pt_orig.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["p1", "p4", "p2", "p3"]
        );
    }

    #[test]
    fn parses_grammar_book_text_formats_and_normalizes_patterns() {
        assert_eq!(normalize_grammar_pattern("〜てはいけない (te-form)"), "てはいけない");
        assert_eq!(
            derive_match_patterns("〜ばかり / 〜ばっかり"),
            vec!["ばかり".to_string(), "ばっかり".to_string()]
        );

        let sample = r#"
# Genki II Chapter 15
| Pattern | Meaning | Level | Notes |
| --- | --- | --- | --- |
| 〜ておく | to do something in advance | N4 | Lesson 15 |
- 〜ようにする — to try to; to make sure that [N4]
1. 〜ことにする: to decide to (N4)
〜てみる	to try doing
"#;
        let parsed = parse_grammar_book_text(sample);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].pattern, "〜ておく");
        assert_eq!(parsed[0].meaning, "to do something in advance");
        assert_eq!(parsed[0].level, Some(GrammarLevel::N4));
        assert_eq!(parsed[0].notes, "Lesson 15");
        assert_eq!(parsed[1].pattern, "〜ようにする");
        assert_eq!(parsed[1].level, Some(GrammarLevel::N4));
        assert_eq!(parsed[2].pattern, "〜ことにする");
        assert_eq!(parsed[3].pattern, "〜てみる");
    }
}
