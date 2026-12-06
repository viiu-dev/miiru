use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use aikyatchi::{Badge, Button, ButtonSize, ButtonVariant, EmptyState, Section, Tone};
use leptos::prelude::*;
use miiru_shared::{
    grammar::GrammarHighlightIndex,
    mining::{AnkiHighlights, AnkiWord, CardKind},
    subtitles::{SubtitleCue, SubtitleTrack},
};
use wasm_bindgen::JsCast;

use super::{cue_media_time, format_duration_sec};

pub type HighlightIndex = Arc<BTreeMap<char, HighlightBucket>>;

#[derive(Default, PartialEq, Eq)]
pub struct HighlightBucket {
    entries: Vec<Highlight>,
    lengths: Vec<(usize, std::ops::Range<usize>)>,
}

impl HighlightBucket {
    fn prepare(&mut self) {
        self.entries.sort_unstable_by(|a, b| {
            b.word.len().cmp(&a.word.len()).then_with(|| a.word.cmp(&b.word))
        });
        if self.entries.len() > 16 {
            let mut start = 0;
            for group in self.entries.chunk_by(|a, b| a.word.len() == b.word.len()) {
                let end = start + group.len();
                self.lengths.push((group[0].word.len(), start..end));
                start = end;
            }
        }
    }

    fn longest_prefix(&self, text: &str) -> Option<&Highlight> {
        if self.lengths.is_empty() {
            return self.entries.iter().find(|entry| text.starts_with(&entry.word));
        }
        self.lengths.iter().find_map(|(len, range)| {
            let prefix = text.get(..*len)?;
            let group = &self.entries[range.clone()];
            let i = group.binary_search_by(|entry| entry.word.as_str().cmp(prefix)).ok()?;
            Some(&group[i])
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Highlight {
    word: String,
    label: &'static str,
    color: (u8, u8, u8),
}

fn parse_hex_rgb(hex: &str, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    let raw = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if raw.len() != 6 || !raw.is_ascii() {
        return fallback;
    }
    let Ok(r) = u8::from_str_radix(&raw[0..2], 16) else {
        return fallback;
    };
    let Ok(g) = u8::from_str_radix(&raw[2..4], 16) else {
        return fallback;
    };
    let Ok(b) = u8::from_str_radix(&raw[4..6], 16) else {
        return fallback;
    };
    (r, g, b)
}

pub fn highlight_index(
    cards: &[AnkiWord],
    settings: AnkiHighlights,
    local: Vec<String>,
) -> HighlightIndex {
    let mut index = BTreeMap::<char, HighlightBucket>::new();
    if !settings.enabled {
        return Arc::new(index);
    }

    let young_rgb = parse_hex_rgb(&settings.young_color, (137, 180, 250));
    let mature_rgb = parse_hex_rgb(&settings.mature_color, (116, 199, 236));
    let leech_rgb = parse_hex_rgb(&settings.leech_color, (243, 139, 168));
    let other_rgb = parse_hex_rgb(&settings.other_color, (249, 226, 175));

    let mut styles = BTreeMap::<&str, (u8, u32, &'static str, (u8, u8, u8))>::new();
    for card in cards {
        let (priority, label, color) = match card.kind {
            CardKind::Young if settings.young => (3, "Young", young_rgb),
            CardKind::Mature if settings.mature => (2, "Mature", mature_rgb),
            CardKind::Leech if settings.leech => (4, "Leech", leech_rgb),
            CardKind::Other if settings.other => (1, "Other", other_rgb),
            _ => continue,
        };
        let entry = styles
            .entry(&card.word)
            .or_insert((priority, card.lapses, label, color));
        if (priority, card.lapses) > (entry.0, entry.1) {
            *entry = (priority, card.lapses, label, color);
        }
    }
    if settings.other {
        let deck_words: BTreeSet<&str> = cards.iter().map(|card| card.word.as_str()).collect();
        for word in &local {
            if !deck_words.contains(word.as_str()) {
                styles
                    .entry(word)
                    .or_insert((0, 0, "Mined locally", other_rgb));
            }
        }
    }
    for (word, (_, _, label, color)) in styles {
        if let Some(first) = word.chars().next().filter(|_| word.chars().count() <= 28) {
            index.entry(first).or_default().entries.push(Highlight {
                word: word.to_owned(),
                label,
                color,
            });
        }
    }
    for bucket in index.values_mut() {
        bucket.prepare();
    }
    Arc::new(index)
}

pub fn render_highlighted_text(text: &str, index: &HighlightIndex) -> AnyView {
    if index.is_empty() {
        return text.to_owned().into_any();
    }
    let mut segments = Vec::new();
    let mut remaining = text;
    let mut untouched = 0;
    while let Some(ch) = remaining.chars().next() {
        let matched = index.get(&ch).and_then(|bucket| bucket.longest_prefix(remaining));
        if let Some(entry) = matched {
            let start = text.len() - remaining.len();
            if untouched < start {
                segments.push(text[untouched..start].to_owned().into_any());
            }
            let (r, g, b) = entry.color;
            let word = entry.word.clone();
            let label = entry.label;
            segments.push(view! {
                <span class="sub-known-word" title=label style=format!("--word-color: rgb({r} {g} {b});")>{word}</span>
            }.into_any());
            remaining = &remaining[entry.word.len()..];
            untouched = text.len() - remaining.len();
        } else {
            remaining = &remaining[ch.len_utf8()..];
        }
    }
    segments.push(text[untouched..].to_owned().into_any());
    segments.collect_view().into_any()
}

pub fn render_subtitle_text(
    text: &str,
    word_index: &HighlightIndex,
    grammar_index: &GrammarHighlightIndex,
    on_grammar_select: Callback<(String, String, String, String)>,
) -> AnyView {
    if grammar_index.is_empty() {
        return render_highlighted_text(text, word_index);
    }
    let spans = grammar_index.find_spans(text);
    if spans.is_empty() {
        return render_highlighted_text(text, word_index);
    }

    let mut out = Vec::with_capacity(spans.len() * 2 + 1);
    let mut cursor = 0;
    for span in spans {
        if span.start > cursor {
            out.push(render_highlighted_text(&text[cursor..span.start], word_index));
        }
        let inner = render_highlighted_text(&text[span.start..span.end], word_index);
        let payload_click = (
            span.point_id.clone(),
            miiru_shared::grammar::format_display_pattern(&span.pattern).0,
            span.level.as_str().to_owned(),
            span.meaning.clone(),
        );
        let payload_hover = payload_click.clone();
        out.push(
            view! {
                <span
                    class="sub-learning-grammar"
                    on:click=move |ev: web_sys::MouseEvent| {
                        ev.stop_propagation();
                        on_grammar_select.run(payload_click.clone());
                    }
                    on:mouseenter=move |ev: web_sys::MouseEvent| {
                        if ev.alt_key() {
                            on_grammar_select.run(payload_hover.clone());
                        }
                    }
                >
                    {inner}
                </span>
            }
            .into_any(),
        );
        cursor = span.end;
    }
    if cursor < text.len() {
        out.push(render_highlighted_text(&text[cursor..], word_index));
    }
    out.collect_view().into_any()
}

pub struct WordSegmenter(Option<js_sys::Intl::Segmenter>);

impl WordSegmenter {
    pub fn new() -> Self {
        use js_sys::{
            Intl::{Segmenter, SegmenterGranularity, SegmenterOptions},
            Reflect,
        };
        let intl = Reflect::get(&js_sys::global(), &"Intl".into()).ok();
        let segmenter = intl
            .and_then(|intl| Reflect::get(&intl, &"Segmenter".into()).ok())
            .filter(|value| value.is_function())
            .map(|_| {
                let options = SegmenterOptions::new();
                options.set_granularity(SegmenterGranularity::Word);
                Segmenter::new(&js_sys::Array::of1(&"ja".into()), options.as_ref())
            });
        Self(segmenter)
    }

    pub fn words(&self, text: &str) -> Vec<String> {
        if let Some(segmenter) = &self.0 {
            let segments = segmenter.segment(text);
            if let Ok(Some(iter)) = js_sys::try_iter(segments.as_ref()) {
                return iter
                    .filter_map(Result::ok)
                    .map(|item| item.unchecked_into::<js_sys::Intl::SegmentData>())
                    .filter(|item| item.is_word_like() == Some(true))
                    .filter_map(|item| item.segment().as_string())
                    .map(|word| word.to_lowercase())
                    .collect();
            }
        }
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    }
}

pub(super) fn count_track_words(track: &SubtitleTrack) -> u32 {
    let segmenter = WordSegmenter::new();
    track
        .cues
        .iter()
        .map(|cue| segmenter.words(normalize_cue(cue)).len() as u32)
        .sum()
}

pub(super) fn normalize_cue(cue: &SubtitleCue) -> &str {
    let text = cue.text.trim();
    if cue.speaker.is_some() {
        if let Some(rest) = text
            .strip_prefix('（')
            .and_then(|t| t.split_once('）'))
            .map(|(_, rest)| rest)
        {
            return rest.trim_start();
        }
        if let Some((name, rest)) = text.split_once([':', '：']) {
            if cue.speaker.as_deref() == Some(name.trim_matches(['[', ']', ' '])) {
                return rest.trim_start();
            }
        }
    }
    text
}

fn is_kana_char(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30FF}' | '\u{FF65}'..='\u{FF9F}')
}

fn function_word(word: &str) -> bool {
    matches!(
        word,
        // Japanese particles, copulas, auxiliaries & grammar suffixes
        "は" | "が"
            | "を"
            | "に"
            | "へ"
            | "の"
            | "で"
            | "と"
            | "も"
            | "や"
            | "か"
            | "な"
            | "ね"
            | "よ"
            | "ぞ"
            | "ぜ"
            | "わ"
            | "さ"
            | "ば"
            | "け"
            | "っ"
            | "ん"
            | "って"
            | "て"
            | "た"
            | "だ"
            | "です"
            | "ます"
            | "ません"
            | "ました"
            | "でした"
            | "ない"
            | "なく"
            | "なかっ"
            | "ず"
            | "ぬ"
            | "たい"
            | "たく"
            | "たかっ"
            | "れる"
            | "られる"
            | "せる"
            | "させる"
            | "てる"
            | "てた"
            | "てて"
            | "ている"
            | "ていた"
            | "でいる"
            | "でいた"
            | "ちゃう"
            | "ちゃっ"
            | "じゃ"
            | "じゃあ"
            | "じゃな"
            | "じゃない"
            | "では"
            | "には"
            | "とは"
            | "でも"
            | "ても"
            | "のに"
            | "ので"
            | "から"
            | "まで"
            | "より"
            | "ほど"
            | "だけ"
            | "しか"
            | "ばかり"
            | "こそ"
            | "さえ"
            | "すら"
            | "など"
            | "とか"
            | "かも"
            | "かな"
            | "かしら"
            | "よね"
            | "だな"
            | "だね"
            | "だよ"
            | "だろ"
            | "だろう"
            | "でしょ"
            | "でしょう"
            | "なら"
            | "たら"
            | "けど"
            | "けれど"
            | "けれども"
            | "しかし"
            | "そして"
            | "それ"
            | "これ"
            | "あれ"
            | "どれ"
            | "この"
            | "その"
            | "あの"
            | "どの"
            | "ここ"
            | "そこ"
            | "あそこ"
            | "どこ"
            | "こう"
            | "そう"
            | "どう"
            | "よう"
            | "みたい"
            | "らしい"
            | "はず"
            | "わけ"
            | "こと"
            | "もの"
            | "もん"
            | "ため"
            | "とき"
            | "ところ"
            | "する"
            | "した"
            | "して"
            | "し"
            | "いる"
            | "いた"
            | "い"
            | "ある"
            | "あっ"
            | "あり"
            | "なる"
            | "なっ"
            | "なり"
            | "くる"
            | "きた"
            | "き"
            | "いく"
            | "いっ"
            | "おく"
            | "おい"
            | "みる"
            | "み"
            | "しまう"
            | "しまっ"
            | "くれる"
            | "くれ"
            | "もらう"
            | "もらっ"
            | "あげる"
            | "あげ"
            | "できる"
            | "でき"
            // Honorifics, pronouns and common conversational fillers
            | "さん" | "ちゃん" | "くん" | "君" | "様" | "さま"
            | "私" | "わたし" | "あたし" | "僕" | "ぼく" | "俺" | "おれ"
            | "あなた" | "あんた" | "お前" | "おまえ" | "自分"
            | "いい" | "良い" | "よい" | "うん" | "はい" | "ええ" | "えっ"
            | "いや" | "まあ" | "ほら" | "あのね" | "なんか" | "ちょっと"
            | "san" | "chan" | "sama" | "kun" | "watashi" | "boku" | "ore" | "ii"
            // English common grammar/stop words
            | "a"
            | "an"
            | "the"
            | "and"
            | "or"
            | "but"
            | "if"
            | "in"
            | "on"
            | "at"
            | "to"
            | "of"
            | "for"
            | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "been"
            | "it"
            | "this"
            | "that"
            | "i"
            | "you"
            | "he"
            | "she"
            | "we"
            | "they"
            | "my"
            | "your"
            | "s"
            | "t"
            | "m"
            | "re"
            | "ve"
            | "ll"
            | "d"
    )
}

pub fn is_content_word(word: &str) -> bool {
    let trimmed = word.trim();
    if trimmed.is_empty()
        || function_word(trimmed)
        || trimmed.chars().all(char::is_numeric)
        || trimmed.chars().all(|c| !c.is_alphanumeric())
    {
        return false;
    }
    let count = trimmed.chars().count();
    if count == 1 {
        let ch = trimmed.chars().next().unwrap();
        if is_kana_char(ch) || ch.is_ascii_alphabetic() {
            return false;
        }
    }
    true
}

#[component]
pub fn EpisodeStatistics(
    track: RwSignal<Option<SubtitleTrack>>,
    offset_ms: RwSignal<i64>,
    deck_words: RwSignal<Result<Option<Vec<AnkiWord>>, String>>,
    seek: Callback<f64>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let words = Memo::new(move |_| {
        if !open.get() {
            return Vec::new();
        }
        let segmenter = WordSegmenter::new();
        track.with(|track| {
            track
                .as_ref()
                .map(|track| {
                    track
                        .cues
                        .iter()
                        .map(|cue| (cue.clone(), segmenter.words(normalize_cue(cue))))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let summary = Memo::new(move |_| {
        words.with(|cues| {
            let mut counts = BTreeMap::<String, usize>::new();
            let mut total = 0;
            for (_, words) in cues {
                for word in words {
                    if !is_content_word(word) {
                        continue;
                    }
                    total += 1;
                    *counts.entry(word.clone()).or_default() += 1;
                }
            }
            let unique = counts.len();
            let mut top: Vec<_> = counts.into_iter().collect();
            top.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
            top.truncate(12);
            (cues.len(), total, unique, top)
        })
    });
    let candidates = Memo::new(move |_| {
        let known = deck_words.with(|state| match state {
            Ok(Some(cards)) => cards
                .iter()
                .map(|card| card.word.to_lowercase())
                .collect::<BTreeSet<_>>(),
            _ => BTreeSet::new(),
        });
        if known.is_empty() {
            return Vec::new();
        }
        words.with(|cues| {
            cues.iter()
                .filter_map(|(cue, words)| {
                    let unknown: BTreeSet<&String> = words
                        .iter()
                        .filter(|word| {
                            !function_word(word)
                                && !known.contains(*word)
                                && !word.chars().all(char::is_numeric)
                        })
                        .collect();
                    if unknown.len() != 1 || !words.iter().any(|word| known.contains(word)) {
                        return None;
                    }
                    Some((cue.clone(), (*unknown.first()?).clone()))
                })
                .collect::<Vec<_>>()
        })
    });
    view! {
        <Section class="episode-statistics">
            <details
                class="miiru-stats-details"
                on:toggle=move |ev| {
                    if let Some(target) = ev.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()) {
                        open.set(target.has_attribute("open"));
                    }
                }
            >
                <summary class="miiru-stats-summary">
                    <span class="episode-stats-label"><span aria-hidden="true"><crate::icons::IconChevronRight size=16 /></span>"Episode statistics"</span>
                    <Show when=move || track.with(Option::is_some)>
                        <Badge tone=Tone::Info>
                            {move || format!("i+1: {}", candidates.with(Vec::len))}
                        </Badge>
                    </Show>
                </summary>
                <Show when=move || open.get()>
                    <Show
                        when=move || track.with(|track| track.is_some())
                        fallback=|| view! {
                            <EmptyState
                                title="No subtitle track loaded"
                                description="Load a subtitle track to analyze vocabulary frequency and i+1 sentences."
                            />
                        }
                    >
                        <div class="ak-stack" style="margin-top: 12px;">
                            <div class="ak-cluster">
                                <Badge tone=Tone::Neutral>
                                    {move || summary.with(|(cues, _, _, _)| format!("{cues} cues"))}
                                </Badge>
                                <Badge tone=Tone::Neutral>
                                    {move || summary.with(|(_, total, _, _)| format!("{total} words"))}
                                </Badge>
                                <Badge tone=Tone::Neutral>
                                    {move || summary.with(|(_, _, unique, _)| format!("{unique} unique"))}
                                </Badge>
                            </div>
                            <h3 class="miiru-subsection-title">"Most-used words"</h3>
                            <ul class="word-frequency">
                                <For
                                    each=move || summary.with(|(_, _, _, top)| top.clone())
                                    key=|(word, count)| (word.clone(), *count)
                                    children=move |(word, count)| view! {
                                        <li class="miiru-word-chip">
                                            <span>{word}</span>
                                            <Badge tone=Tone::Neutral>{count}</Badge>
                                        </li>
                                    }
                                />
                            </ul>
                            <h3 class="miiru-subsection-title">
                                {move || format!("i+1 sentences ({})", candidates.with(Vec::len))}
                            </h3>
                            <p class="miiru-muted-note">
                                {move || deck_words.with(|state| match state {
                                    Err(err) => format!("Anki deck unavailable. {err}"),
                                    Ok(None) => "Loading Anki deck…".into(),
                                    Ok(Some(cards)) if cards.is_empty() => "Choose a populated Anki deck in Settings → Anki Mining.".into(),
                                    Ok(Some(_)) => "Subtitle lines with one distinct word absent from your Anki deck. Common particles are ignored.".into(),
                                })}
                            </p>
                            <ul class="sentence-candidates">
                                <For
                                    each=move || candidates.get()
                                    key=|(cue, word)| (cue.index, cue.start_ms, cue.text.clone(), word.clone())
                                    children=move |(cue, word)| {
                                        let start = cue.start_ms;
                                        view! {
                                            <li class="miiru-candidate-row">
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    on_press=Callback::new(move |_| {
                                                        seek.run(cue_media_time(start, offset_ms.get_untracked()) as f64 / 1000.0);
                                                    })
                                                >
                                                    {move || format_duration_sec(cue_media_time(start, offset_ms.get()) as f64 / 1000.0)}
                                                </Button>
                                                <span class="miiru-flex-1" lang="ja">{cue.text}</span>
                                                <Badge tone=Tone::Info>{word}</Badge>
                                            </li>
                                        }
                                    }
                                />
                            </ul>
                        </div>
                    </Show>
                </Show>
            </details>
        </Section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_grammar_and_particles_from_most_used_words() {
        for grammar in [
            "の",
            "に",
            "が",
            "を",
            "だ",
            "な",
            "は",
            "て",
            "と",
            "って",
            "っ",
            "ない",
            "です",
            "ます",
            "the",
            "a",
            "さん",
            "ちゃん",
            "いい",
            "わたし",
            "watashi",
        ] {
            assert!(
                !is_content_word(grammar),
                "expected grammar token `{grammar}` to be excluded"
            );
        }
        for content in ["覚悟", "学校", "先生", "ゲーム", "友達", "practice"] {
            assert!(
                is_content_word(content),
                "expected content word `{content}` to be included"
            );
        }
    }

    #[test]
    fn parses_custom_anki_highlight_hex_colors() {
        assert_eq!(parse_hex_rgb("#ff5500", (0, 0, 0)), (255, 85, 0));
        assert_eq!(parse_hex_rgb("aé123", (1, 2, 3)), (1, 2, 3));
        assert_eq!(parse_hex_rgb("invalid", (1, 2, 3)), (1, 2, 3));
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;

    #[test]
    fn indexed_prefixes_match_longest_first_scan() {
        for size in [4, 128] {
            let mut bucket = HighlightBucket::default();
            for word in (0..size).map(|n| format!("学{n:03}")).chain(
                ["学", "学生", "学生会", "学ぶ", "学é"].into_iter().map(String::from)
            ) {
                bucket.entries.push(Highlight { word, label: "Other", color: (0, 0, 0) });
            }
            bucket.prepare();
            for input in ["", "学生会長", "学", "学éぶ", "学ぶ", "学009!", "学?", "学校", "山"] {
                let expected = bucket.entries.iter().filter(|e| input.starts_with(&e.word)).max_by_key(|e| e.word.len());
                assert_eq!(bucket.longest_prefix(input).map(|e| &e.word), expected.map(|e| &e.word));
            }
        }
    }
}
