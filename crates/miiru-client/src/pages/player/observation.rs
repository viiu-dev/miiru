use std::collections::{BTreeMap, BTreeSet};

use miiru_shared::{
    mining::{AnkiWord, CardKind},
    shinchoku::EpisodeObservation,
    subtitles::{SubtitleCue, SubtitleTrack},
};

use super::analysis::{WordSegmenter, is_content_word, normalize_cue};

#[derive(Default)]
pub(super) struct Observation {
    data: EpisodeObservation,
    tracks: BTreeMap<String, TrackObservation>,
}

struct TrackObservation {
    track: SubtitleTrack,
    wall_ms: u64,
    spans: Vec<(u64, u64, u32)>,
    interruptions: Vec<(u64, u64)>,
}

impl Observation {
    pub fn played(
        &mut self,
        from: f64,
        to: f64,
        wall_ms: u64,
        speed: f64,
        track: Option<&SubtitleTrack>,
        offset: i64,
    ) {
        self.data.active_ms += wall_ms;
        *self
            .data
            .speeds_ms
            .entry((speed * 20.0).round() as u32 * 5)
            .or_default() += wall_ms;
        if let Some(track) = track {
            let a = position(from, offset);
            let b = position(to, offset);
            if b <= a {
                return;
            }
            let speed = ((speed * 100.0).round() as u32).max(1);
            let observation = self.track(track);
            observation.wall_ms += wall_ms;
            if let Some(last) = observation.spans.last_mut()
                && last.1 == a
                && last.2 == speed
            {
                last.1 = b;
            } else {
                observation.spans.push((a, b, speed));
            }
        }
    }

    pub fn interrupt(&mut self, from: f64, to: f64, track: Option<&SubtitleTrack>, offset: i64) {
        if let Some(track) = track {
            let a = position(from, offset);
            let b = position(to, offset);
            self.track(track).interruptions.push((a.min(b), a.max(b)));
        }
    }

    pub fn pause(&mut self) {
        self.data.pauses += 1;
    }

    pub fn rewind(&mut self) {
        self.data.rewinds += 1;
    }

    fn track(&mut self, track: &SubtitleTrack) -> &mut TrackObservation {
        self.tracks
            .entry(track.id.clone())
            .or_insert_with(|| TrackObservation {
                track: track.clone(),
                wall_ms: 0,
                spans: Vec::new(),
                interruptions: Vec::new(),
            })
    }

    pub fn finish(mut self, deck: Option<&[AnkiWord]>) -> EpisodeObservation {
        let Some(observation) = self.tracks.into_values().max_by_key(|track| track.wall_ms) else {
            return self.data;
        };
        if observation.wall_ms == 0 {
            return self.data;
        }
        use miiru_shared::shinchoku::SubtitleSelection;
        let track = observation.track;
        self.data.analysis_track = Some(SubtitleSelection::from_track(&track));
        let segmenter = WordSegmenter::new();
        let known = deck.filter(|cards| !cards.is_empty()).map(|cards| {
            cards
                .iter()
                .filter(|card| matches!(card.kind, CardKind::Young | CardKind::Mature))
                .map(|card| card.word.to_lowercase())
                .collect::<BTreeSet<_>>()
        });
        self.data.known_words = known.as_ref().map(|_| 0);
        let spans = union(
            observation
                .spans
                .iter()
                .map(|&(start, end, _)| (start, end))
                .collect(),
        );
        let interruptions = union(observation.interruptions);
        for cue in &track.cues {
            let words = segmenter.words(normalize_cue(cue));
            self.data.subtitle_words += words.len() as u32;
            let covered = coverage(cue, &spans);
            if covered == 0 || words.is_empty() {
                continue;
            }
            self.data.viewed_cues += 1;
            if covered == cue.end_ms.saturating_sub(cue.start_ms)
                && !interrupted(cue, &interruptions)
            {
                self.data.uninterrupted_cues += 1;
            }
            let text = normalize_cue(cue);
            if !text
                .chars()
                .any(|ch| matches!(ch, '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'))
            {
                continue;
            }
            if let Some(speaker) = cue.speaker.as_ref() {
                let speaker: String = speaker
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(80)
                    .collect();
                let listened_ms: u64 = observation
                    .spans
                    .iter()
                    .map(|&(start, end, rate)| {
                        end.min(cue.end_ms).saturating_sub(start.max(cue.start_ms)) * 100
                            / u64::from(rate)
                    })
                    .sum();
                *self.data.speaker_ms.entry(speaker).or_default() += listened_ms;
            }
            if let Some(style) = style(normalize_cue(cue)) {
                *self.data.style_cues.entry(style.into()).or_default() += 1;
            }
            for ch in normalize_cue(cue).chars().filter(|ch| matches!(ch, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{20000}'..='\u{323af}')) {
                *self.data.kanji.entry(ch).or_default() += 1;
            }
            for word in words
                .into_iter()
                .filter(|word| is_content_word(word) && word.chars().count() <= 64)
            {
                *self.data.terms.entry(word.clone()).or_default() += 1;
                self.data.content_words += 1;
                if let (Some(known), Some(count)) = (&known, &mut self.data.known_words) {
                    *count += u32::from(known.contains(&word));
                }
            }
        }
        self.data
    }
}

fn position(seconds: f64, offset: i64) -> u64 {
    ((seconds * 1000.0).round() as u64).saturating_add_signed(offset)
}

fn union(mut spans: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    spans.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in spans {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
}

fn coverage(cue: &SubtitleCue, spans: &[(u64, u64)]) -> u64 {
    let start = spans.partition_point(|span| span.1 <= cue.start_ms);
    spans[start..]
        .iter()
        .take_while(|span| span.0 < cue.end_ms)
        .map(|span| span.1.min(cue.end_ms) - span.0.max(cue.start_ms))
        .sum()
}

fn interrupted(cue: &SubtitleCue, spans: &[(u64, u64)]) -> bool {
    let first = spans.partition_point(|span| span.1 < cue.start_ms);
    spans.get(first).is_some_and(|span| span.0 <= cue.end_ms)
}

fn style(text: &str) -> Option<&'static str> {
    let ending =
        text.trim_end_matches(|c: char| c.is_whitespace() || "。！？!?…」』）".contains(c));
    const MARKERS: &[(&str, &[&str])] = &[
        ("kansai", &["やねん", "やで", "やろ", "やんか", "せえへん"]),
        (
            "polite",
            &[
                "です",
                "ます",
                "ました",
                "ません",
                "でした",
                "でしょう",
                "ですね",
                "ですよ",
            ],
        ),
        ("rough", &["だぞ", "だぜ", "じゃねえ", "しやがれ"]),
        ("feminine_marker", &["ですわ", "だわよ", "かしら", "わよ"]),
    ];
    MARKERS
        .iter()
        .find(|(_, suffixes)| suffixes.iter().any(|suffix| ending.ends_with(suffix)))
        .map(|(label, _)| *label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewing_ranges_keep_skips_out_and_rewinds_do_not_double_count() {
        let spans = union(vec![(0, 200), (100, 250), (300, 350)]);
        let cue = SubtitleCue {
            index: 0,
            start_ms: 50,
            end_ms: 350,
            text: String::new(),
            speaker: None,
        };
        assert_eq!(coverage(&cue, &spans), 250);
        assert!(interrupted(&cue, &[(200, 200)]));
        assert!(!interrupted(&cue, &[(351, 400)]));
    }

    #[test]
    fn style_uses_specific_endings() {
        assert_eq!(style("そうなんやねん！"), Some("kansai"));
        assert_eq!(style("そうですか"), None);
        assert_eq!(style("そうですよ。"), Some("polite"));
        assert_eq!(style("これは庭"), None);
    }
}
