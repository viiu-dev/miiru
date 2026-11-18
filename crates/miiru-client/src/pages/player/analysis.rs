use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use leptos::prelude::*;
use miiru_shared::{
    mining::{AnkiHighlights, AnkiWord, CardKind},
    subtitles::{SubtitleCue, SubtitleTrack},
};
use wasm_bindgen::JsCast;

use super::{cue_media_time, format_duration_sec};

pub type HighlightIndex = Arc<BTreeMap<char, Vec<Highlight>>>;

#[derive(Clone, PartialEq, Eq)]
pub struct Highlight {
    word: String,
    label: &'static str,
    color: (u8, u8, u8),
}

pub fn highlight_index(
    cards: &[AnkiWord],
    settings: AnkiHighlights,
    local: Vec<String>,
) -> HighlightIndex {
    let mut index = BTreeMap::<char, Vec<Highlight>>::new();
    if !settings.enabled {
        return Arc::new(index);
    }

    let mut styles = BTreeMap::<&str, (u8, u32, &'static str, (u8, u8, u8))>::new();
    let gradient = settings.young && settings.leech;
    for card in cards {
        let (priority, label, color) = match card.kind {
            CardKind::Young if settings.young => (
                3,
                "Young",
                if gradient {
                    let lapses = card.lapses.min(8) as f32 / 8.0;
                    (
                        (91.0 + 151.0 * lapses) as u8,
                        (218.0 - 137.0 * lapses) as u8,
                        109,
                    )
                } else {
                    (91, 218, 109)
                },
            ),
            CardKind::Mature if settings.mature => (2, "Mature", (52, 157, 89)),
            CardKind::Leech if settings.leech => (4, "Leech", {
                let lapses = card.lapses.min(20) as f32 / 20.0;
                (
                    (212.0 - 80.0 * lapses) as u8,
                    (62.0 - 24.0 * lapses) as u8,
                    (70.0 - 12.0 * lapses) as u8,
                )
            }),
            CardKind::Other if settings.other => (1, "Other", (166, 143, 247)),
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
                    .or_insert((0, 0, "Mined locally", (138, 171, 213)));
            }
        }
    }
    for (word, (_, _, label, color)) in styles {
        if let Some(first) = word.chars().next().filter(|_| word.chars().count() <= 28) {
            index.entry(first).or_default().push(Highlight {
                word: word.to_owned(),
                label,
                color,
            });
        }
    }
    for bucket in index.values_mut() {
        bucket.sort_by_key(|entry| std::cmp::Reverse(entry.word.len()));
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
        let matched = index.get(&ch).and_then(|entries| {
            entries
                .iter()
                .find(|entry| remaining.starts_with(&entry.word))
        });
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

fn normalize_cue(cue: &SubtitleCue) -> &str {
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

fn function_word(word: &str) -> bool {
    matches!(
        word,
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
            | "って"
            | "から"
            | "まで"
            | "だ"
            | "です"
            | "ます"
            | "た"
            | "て"
            | "ない"
            | "ん"
            | "さ"
            | "ば"
    )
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
        <details class="card episode-statistics" on:toggle=move |ev| {
            if let Some(target) = ev.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()) {
                open.set(target.has_attribute("open"));
            }
        }>
            <summary><h2>"Episode statistics"</h2></summary>
            <Show when=move || open.get()>
                <Show when=move || track.with(|track| track.is_some())
                    fallback=|| view! { <p class="text-sub">"Load a subtitle track to see episode statistics."</p> }>
                    <p>{move || summary.with(|(cues, total, unique, _)| format!("{cues} cues · {total} words · {unique} unique words"))}</p>
                    <h3>"Most-used words"</h3>
                    <ul class="word-frequency">
                        <For each=move || summary.with(|(_, _, _, top)| top.clone())
                            key=|(word, count)| (word.clone(), *count)
                            children=move |(word, count)| view! { <li>{word} <span class="text-sub">{count}</span></li> } />
                    </ul>
                    <h3>{move || format!("i+1 sentences ({})", candidates.with(Vec::len))}</h3>
                    <p class="text-sub">{move || deck_words.with(|state| match state {
                        Err(err) => format!("Anki deck unavailable. {err}"),
                        Ok(None) => "Loading Anki deck…".into(),
                        Ok(Some(cards)) if cards.is_empty() => "Choose a populated Anki deck in Settings → Mining & Anki.".into(),
                        Ok(Some(_)) => "Subtitle lines with one distinct word absent from your Anki deck. Common particles are ignored.".into(),
                    })}</p>
                    <ul class="sentence-candidates">
                        <For each=move || candidates.get()
                            key=|(cue, word)| (cue.index, cue.start_ms, cue.text.clone(), word.clone())
                            children=move |(cue, word)| {
                                let start = cue.start_ms;
                                view! { <li>
                                    <button type="button" class="btn btn-ghost btn-sm"
                                        on:click=move |_| seek.run(cue_media_time(start, offset_ms.get_untracked()) as f64 / 1000.0)>
                                        {move || format_duration_sec(cue_media_time(start, offset_ms.get()) as f64 / 1000.0)}
                                    </button>
                                    <span>{cue.text}</span>
                                    <span class="badge badge-surface">{word}</span>
                                </li> }
                            } />
                    </ul>
                </Show>
            </Show>
        </details>
    }
}
