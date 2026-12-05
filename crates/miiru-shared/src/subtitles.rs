use serde::{Deserialize, Serialize};

/// A single timed subtitle line rendered into the DOM for Yomitan scanning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// Bounds lookups on the same cue slice used at construction. Unsorted tracks use a linear scan.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct CueLookup {
    max_duration: Option<u64>,
}

impl CueLookup {
    pub fn new(cues: &[SubtitleCue]) -> Self {
        let max_duration = cues.is_sorted_by_key(|cue| cue.start_ms).then(|| {
            cues.iter()
                .map(|cue| cue.end_ms.saturating_sub(cue.start_ms))
                .max()
                .unwrap_or(0)
        });
        Self { max_duration }
    }

    pub(crate) fn candidates<'a>(
        &self,
        cues: &'a [SubtitleCue],
        from: u64,
        to: u64,
    ) -> &'a [SubtitleCue] {
        let Some(duration) = self.max_duration else {
            return cues;
        };
        let stop = cues.partition_point(|cue| cue.start_ms <= to);
        let first =
            cues[..stop].partition_point(|cue| cue.start_ms < from.saturating_sub(duration));
        &cues[first..stop]
    }

    pub fn active<'a>(
        &self,
        cues: &'a [SubtitleCue],
        time: u64,
    ) -> impl Iterator<Item = &'a SubtitleCue> {
        self.candidates(cues, time, time)
            .iter()
            .filter(move |cue| cue.start_ms <= time && time <= cue.end_ms)
    }

    pub fn follow(&self, cues: &[SubtitleCue], time: u64) -> Option<usize> {
        self.active(cues, time)
            .next()
            .or_else(|| {
                if self.max_duration.is_some() {
                    cues[..cues.partition_point(|cue| cue.start_ms <= time)].last()
                } else {
                    cues.iter().rev().find(|cue| cue.start_ms <= time)
                }
            })
            .map(|cue| cue.index)
    }
}

/// Supported subtitle file formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
}

/// Automatically detected Opening or Ending segment inside a subtitle track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipKind {
    Opening,
    Ending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkipSegment {
    pub kind: SkipKind,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Parsed subtitle track ready for client playback & cue jumping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub id: String,
    pub label: String,
    pub language: Option<String>,
    pub format: SubtitleFormat,
    pub cues: Vec<SubtitleCue>,
    #[serde(default)]
    pub segments: Vec<SkipSegment>,
}

/// Parse `.srt`, `.vtt`, or `.ass`/`.ssa` subtitle text into normalized cues.
pub fn parse_subtitle_content(
    id: impl Into<String>,
    label: impl Into<String>,
    language: Option<String>,
    filename: &str,
    content: &str,
    strip_ass_tags: bool,
) -> SubtitleTrack {
    let lower = filename.to_ascii_lowercase();
    let trimmed = content.trim_start_matches('\u{feff}').trim();

    let format = if lower.ends_with(".ass") || lower.ends_with(".ssa") || trimmed.contains("[Events]")
    {
        SubtitleFormat::Ass
    } else if lower.ends_with(".vtt") || trimmed.starts_with("WEBVTT") {
        SubtitleFormat::Vtt
    } else {
        SubtitleFormat::Srt
    };

    let (cues, segments) = match format {
        SubtitleFormat::Srt | SubtitleFormat::Vtt => (parse_srt_or_vtt(trimmed, strip_ass_tags), Vec::new()),
        SubtitleFormat::Ass => parse_ass(trimmed, strip_ass_tags),
    };

    SubtitleTrack {
        id: id.into(),
        label: label.into(),
        language,
        format,
        cues,
        segments,
    }
}

fn parse_srt_or_vtt(content: &str, strip_tags: bool) -> Vec<SubtitleCue> {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();

    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }

        // Skip WEBVTT header, NOTE, or STYLE blocks.
        if lines[0].starts_with("WEBVTT")
            || lines[0].starts_with("NOTE")
            || lines[0].starts_with("STYLE")
        {
            continue;
        }

        let Some(arrow_pos) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };

        let timing_line = lines[arrow_pos];
        let Some((start_raw, rest)) = timing_line.split_once("-->") else {
            continue;
        };
        let end_raw = rest.split_whitespace().next().unwrap_or("");

        let (Some(start_ms), Some(end_ms)) = (
            parse_timestamp_ms(start_raw.trim()),
            parse_timestamp_ms(end_raw.trim()),
        ) else {
            continue;
        };

        let raw_text = lines[arrow_pos + 1..].join("\n");
        let text = clean_cue_text(&raw_text, strip_tags);
        if text.is_empty() {
            continue;
        }

        cues.push(SubtitleCue {
            index: cues.len(),
            start_ms,
            end_ms,
            speaker: raw_text
                .trim_start()
                .strip_prefix("<v ")
                .and_then(|voice| voice.split_once('>'))
                .and_then(|(name, _)| valid_speaker(name))
                .or_else(|| subtitle_speaker(&text)),
            text,
        });
    }

    cues.sort_by_key(|c| (c.start_ms, c.end_ms));

    // Collapse WebVTT rollup duplicates and 10ms transition freeze cues (e.g. YouTube auto-captions).
    let mut deduped: Vec<SubtitleCue> = Vec::with_capacity(cues.len());
    for mut cue in cues {
        if let Some(prev) = deduped.last_mut() {
            let adjacent = cue.start_ms <= prev.end_ms.saturating_add(250);
            if adjacent {
                if cue.text == prev.text {
                    prev.end_ms = prev.end_ms.max(cue.end_ms);
                    continue;
                }
                if cue.text.contains('\n') {
                    let prev_last_line = prev.text.lines().last().unwrap_or(&prev.text).trim();
                    let cue_lines: Vec<&str> = cue.text.lines().collect();
                    let mut drop_count = 0;
                    if cue_lines.first().map(|l| l.trim()) == Some(prev.text.trim()) {
                        drop_count = 1;
                    } else if !prev_last_line.is_empty()
                        && cue_lines.first().map(|l| l.trim()) == Some(prev_last_line)
                    {
                        drop_count = 1;
                    }
                    if drop_count > 0 {
                        let remaining = cue_lines[drop_count..].join("\n").trim().to_string();
                        if remaining.is_empty() {
                            prev.end_ms = prev.end_ms.max(cue.end_ms);
                            continue;
                        }
                        cue.text = remaining;
                        if cue.text == prev.text {
                            prev.end_ms = prev.end_ms.max(cue.end_ms);
                            continue;
                        }
                    }
                }
            }
        }
        deduped.push(cue);
    }

    for (idx, cue) in deduped.iter_mut().enumerate() {
        cue.index = idx;
    }
    deduped
}

pub fn subtitle_speaker(line: &str) -> Option<String> {
    let line = line.trim_start();
    if let Some(rest) = line.strip_prefix('（') {
        let (name, dialogue) = rest.split_once('）')?;
        return (!dialogue.trim().is_empty())
            .then(|| valid_speaker(name))
            .flatten();
    }
    let (name, dialogue) = line.split_once([':', '：'])?;
    (!dialogue.trim().is_empty())
        .then(|| valid_speaker(name.trim_matches(['[', ']'])))
        .flatten()
}

fn valid_speaker(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()
        && name.chars().count() <= 24
        && name.chars().any(char::is_alphabetic)
        && name
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\'' | '・')))
    .then(|| name.to_owned())
}

fn classify_ass_style_skip(style: &str) -> Option<SkipKind> {
    let norm = style
        .to_ascii_lowercase()
        .replace(['_', '-', '.', '(', ')', '[', ']'], " ");
    let tokens: Vec<&str> = norm.split_whitespace().collect();
    if tokens
        .iter()
        .any(|t| matches!(*t, "op" | "opening" | "opjp" | "oprom" | "optl" | "opkanji"))
    {
        return Some(SkipKind::Opening);
    }
    if tokens
        .iter()
        .any(|t| matches!(*t, "ed" | "ending" | "edjp" | "edrom" | "edtl" | "edkanji"))
    {
        return Some(SkipKind::Ending);
    }
    None
}

fn parse_ass(content: &str, strip_tags: bool) -> (Vec<SubtitleCue>, Vec<SkipSegment>) {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut in_events = false;
    let mut format_fields: Vec<String> = vec![
        "Layer", "Start", "End", "Style", "Name", "MarginL", "MarginR", "MarginV", "Effect",
        "Text",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let mut cues = Vec::new();
    let mut op_ranges: Vec<(u64, u64)> = Vec::new();
    let mut ed_ranges: Vec<(u64, u64)> = Vec::new();

    for line in normalized.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_events = trimmed.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("Format:") {
            format_fields = rest
                .split(',')
                .map(|f| f.trim().to_string())
                .collect();
            continue;
        }

        let Some(payload) = trimmed.strip_prefix("Dialogue:") else {
            continue;
        };

        let field_count = format_fields.len();
        if field_count < 3 {
            continue;
        }

        let parts: Vec<&str> = payload.splitn(field_count, ',').collect();
        if parts.len() < field_count {
            continue;
        }

        let start_idx = format_fields
            .iter()
            .position(|f| f.eq_ignore_ascii_case("Start"))
            .unwrap_or(1);
        let end_idx = format_fields
            .iter()
            .position(|f| f.eq_ignore_ascii_case("End"))
            .unwrap_or(2);
        let style_idx = format_fields
            .iter()
            .position(|f| f.eq_ignore_ascii_case("Style"));
        let text_idx = format_fields
            .iter()
            .position(|f| f.eq_ignore_ascii_case("Text"))
            .unwrap_or(field_count - 1);

        let (Some(start_ms), Some(end_ms)) = (
            parse_timestamp_ms(parts[start_idx].trim()),
            parse_timestamp_ms(parts[end_idx].trim()),
        ) else {
            continue;
        };

        if let Some(kind) = style_idx.and_then(|i| classify_ass_style_skip(parts[i])) {
            if end_ms > start_ms {
                match kind {
                    SkipKind::Opening => op_ranges.push((start_ms, end_ms)),
                    SkipKind::Ending => ed_ranges.push((start_ms, end_ms)),
                }
            }
        }

        let raw_text = parts[text_idx]
            .replace("\\N", "\n")
            .replace("\\n", "\n")
            .replace("\\h", " ");
        let text = clean_cue_text(&raw_text, strip_tags);
        if text.is_empty() {
            continue;
        }

        let speaker = format_fields
            .iter()
            .position(|f| f.eq_ignore_ascii_case("Name") || f.eq_ignore_ascii_case("Actor"))
            .and_then(|idx| valid_speaker(parts[idx]))
            .or_else(|| subtitle_speaker(&text));
        cues.push(SubtitleCue {
            speaker,
            index: cues.len(),
            start_ms,
            end_ms,
            text,
        });
    }

    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    for (idx, cue) in cues.iter_mut().enumerate() {
        cue.index = idx;
    }
    let mut segments = Vec::new();
    for (kind, ranges) in [(SkipKind::Opening, op_ranges), (SkipKind::Ending, ed_ranges)] {
        if let (Some(min_s), Some(max_e)) = (
            ranges.iter().map(|r| r.0).min(),
            ranges.iter().map(|r| r.1).max(),
        ) {
            let span = max_e.saturating_sub(min_s);
            if (40_000..=140_000).contains(&span) {
                segments.push(SkipSegment {
                    kind,
                    start_ms: min_s,
                    end_ms: max_e,
                });
            }
        }
    }
    (cues, segments)
}

/// Returns OP/ED skip segments combining explicit ASS style segments with dialogue-gap detection.
pub fn detect_op_ed_segments_for_duration(
    track: &SubtitleTrack,
    duration_ms: u64,
) -> Vec<SkipSegment> {
    let mut out = track.segments.clone();
    let has_op = out.iter().any(|s| s.kind == SkipKind::Opening);
    let has_ed = out.iter().any(|s| s.kind == SkipKind::Ending);

    if duration_ms < 600_000 || track.cues.is_empty() {
        return out;
    }

    let mut gaps: Vec<(u64, u64)> = Vec::new();
    if let Some(first) = track.cues.first() {
        if (70_000..=115_000).contains(&first.start_ms) {
            gaps.push((0, first.start_ms));
        }
    }
    for pair in track.cues.windows(2) {
        let g_start = pair[0].end_ms;
        let g_end = pair[1].start_ms;
        if g_end > g_start {
            let len = g_end - g_start;
            if (70_000..=120_000).contains(&len) {
                gaps.push((g_start, g_end));
            }
        }
    }
    if let Some(last) = track.cues.last() {
        if duration_ms > last.end_ms {
            let len = duration_ms - last.end_ms;
            if (70_000..=125_000).contains(&len) {
                gaps.push((last.end_ms, duration_ms));
            }
        }
    }

    if !has_op {
        if let Some(&(start_ms, end_ms)) = gaps.iter().find(|&&(s, _)| s <= 330_000) {
            out.push(SkipSegment {
                kind: SkipKind::Opening,
                start_ms,
                end_ms,
            });
        }
    }
    if !has_ed {
        let ed_floor = duration_ms.saturating_sub(360_000);
        if let Some(&(start_ms, end_ms)) = gaps.iter().rev().find(|&&(s, _)| s >= ed_floor) {
            out.push(SkipSegment {
                kind: SkipKind::Ending,
                start_ms,
                end_ms,
            });
        }
    }

    out
}

/// Parses `HH:MM:SS,mmm`, `HH:MM:SS.mmm`, `MM:SS.mmm`, or `H:MM:SS.cc` into milliseconds.
pub fn parse_timestamp_ms(raw: &str) -> Option<u64> {
    let cleaned = raw.trim();
    let (hms, frac_str) = match cleaned.split_once(',').or_else(|| cleaned.split_once('.')) {
        Some((left, right)) => (left, right),
        None => (cleaned, "0"),
    };

    let mut parts = hms.split(':').rev();
    let secs: u64 = parts.next()?.trim().parse().ok()?;
    let mins: u64 = parts.next().unwrap_or("0").trim().parse().ok()?;
    let hours: u64 = parts.next().unwrap_or("0").trim().parse().ok()?;

    if parts.next().is_some() {
        return None;
    }
    let mut ms = 0;
    for (digit, place) in frac_str
        .bytes()
        .take_while(u8::is_ascii_digit)
        .zip([100, 10, 1])
    {
        ms += u64::from(digit - b'0') * place;
    }
    hours
        .checked_mul(60)?
        .checked_add(mins)?
        .checked_mul(60)?
        .checked_add(secs)?
        .checked_mul(1000)?
        .checked_add(ms)
}

fn clean_cue_text(input: &str, strip_tags: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_ass_brace = false;
    let mut in_html_tag = false;

    for ch in input.chars() {
        if strip_tags {
            if ch == '{' {
                in_ass_brace = true;
                continue;
            }
            if ch == '}' && in_ass_brace {
                in_ass_brace = false;
                continue;
            }
        }
        if ch == '<' {
            in_html_tag = true;
            continue;
        }
        if ch == '>' && in_html_tag {
            in_html_tag = false;
            continue;
        }
        if !in_ass_brace && !in_html_tag {
            out.push(ch);
        }
    }

    if out.contains('&') {
        out = out
            .replace("&gt;", ">")
            .replace("&lt;", "<")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&apos;", "'")
            .replace("&nbsp;", " ")
            .replace("&amp;", "&");
    }

    out.lines()
        .map(|l| {
            let trimmed = l.trim();
            trimmed.strip_prefix(">>").map(str::trim_start).unwrap_or(trimmed)
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_lookup_matches_scan_for_overlaps_gaps_and_unordered_tracks() {
        let mut cues: Vec<_> = [(2, 19), (4, 4), (4, 8), (12, 10), (23, 28)]
            .into_iter()
            .enumerate()
            .map(|(index, (start_ms, end_ms))| SubtitleCue {
                index,
                start_ms,
                end_ms,
                text: index.to_string(),
                speaker: None,
            })
            .collect();
        for _ in 0..2 {
            let lookup = CueLookup::new(&cues);
            for t in (0..32).rev().chain([u64::MAX]) {
                let expected: Vec<_> = cues
                    .iter()
                    .filter(|c| c.start_ms <= t && t <= c.end_ms)
                    .collect();
                assert_eq!(lookup.active(&cues, t).collect::<Vec<_>>(), expected);
                let follow = expected
                    .first()
                    .copied()
                    .or_else(|| cues.iter().rev().find(|c| c.start_ms <= t));
                assert_eq!(lookup.follow(&cues, t), follow.map(|c| c.index));
            }
            cues.reverse();
        }
        assert_eq!(CueLookup::new(&[]).follow(&[], 10), None);
    }

    #[test]
    fn timestamps_handle_fractional_precision_and_overflow() {
        assert_eq!(parse_timestamp_ms("1:02:03.4567"), Some(3723456));
        assert_eq!(parse_timestamp_ms("18446744073709551615:00:00"), None);
        assert_eq!(parse_timestamp_ms("1:2:3:4"), None);
    }

    #[test]
    fn parses_srt_cues() {
        let srt = "\
1
00:00:01,500 --> 00:00:04,250
今日はいい天気ですね。

2
00:00:05,000 --> 00:00:08,100
<i>本当だね！</i>
";
        let track = parse_subtitle_content("1", "Test SRT", Some("ja".into()), "ep1.srt", srt, true);
        assert_eq!(track.format, SubtitleFormat::Srt);
        assert_eq!(track.cues.len(), 2);
        assert_eq!(track.cues[0].start_ms, 1500);
        assert_eq!(track.cues[0].end_ms, 4250);
        assert_eq!(track.cues[0].text, "今日はいい天気ですね。");
        assert_eq!(track.cues[1].text, "本当だね！");
    }

    #[test]
    fn parses_vtt_cues() {
        let vtt = "\
WEBVTT

00:10.500 --> 00:13.000 align:start
<v 花>言葉を探す</v>
";
        let track = parse_subtitle_content("2", "Test VTT", None, "ep1.vtt", vtt, true);
        assert_eq!(track.format, SubtitleFormat::Vtt);
        assert_eq!(track.cues.len(), 1);
        assert_eq!(track.cues[0].start_ms, 10_500);
        assert_eq!(track.cues[0].end_ms, 13_000);
        assert_eq!(track.cues[0].text, "言葉を探す");
        assert_eq!(track.cues[0].speaker.as_deref(), Some("花"));
    }

    #[test]
    fn deduplicates_youtube_rollup_vtt_cues() {
        let vtt = "\
WEBVTT
Kind: captions
Language: ja

00:00:07.000 --> 00:00:08.790 align:start position:0%
 
&gt;&gt; 最初の行です。<00:00:07.480><c> テスト</c>

00:00:08.790 --> 00:00:08.800 align:start position:0%
&gt;&gt; 最初の行です。 テスト
 

00:00:08.800 --> 00:00:11.310 align:start position:0%
&gt;&gt; 最初の行です。 テスト
二番目の行です。<00:00:09.760><c> 続き</c>

00:00:11.310 --> 00:00:11.320 align:start position:0%
二番目の行です。 続き
";
        let track = parse_subtitle_content("yt", "YouTube VTT", Some("ja".into()), "yt.vtt", vtt, false);
        assert_eq!(track.cues.len(), 2);
        assert_eq!(track.cues[0].start_ms, 7000);
        assert_eq!(track.cues[0].end_ms, 8800);
        assert_eq!(track.cues[0].text, "最初の行です。 テスト");
        assert_eq!(track.cues[1].start_ms, 8800);
        assert_eq!(track.cues[1].end_ms, 11320);
        assert_eq!(track.cues[1].text, "二番目の行です。 続き");
    }

    #[test]
    fn parses_ass_cues_and_strips_override_tags() {
        let ass = "\
[Script Info]
Title: Test

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:01:02.34,0:01:05.78,Default,花,0,0,0,,{\\pos(320,240)\\fad(100,100)}こんにちは\\N世界
";
        let track = parse_subtitle_content("3", "Test ASS", Some("ja".into()), "ep1.ass", ass, true);
        assert_eq!(track.format, SubtitleFormat::Ass);
        assert_eq!(track.cues.len(), 1);
        assert_eq!(track.cues[0].start_ms, 62_340);
        assert_eq!(track.cues[0].end_ms, 65_780);
        assert_eq!(track.cues[0].text, "こんにちは\n世界");
        assert_eq!(track.cues[0].speaker.as_deref(), Some("花"));
    }
}
