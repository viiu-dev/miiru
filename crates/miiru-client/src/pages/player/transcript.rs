use std::{collections::BTreeMap, sync::Arc};

use aikyatchi::{ButtonSize, PickerItem, SegmentedPicker, format_player_time};
use leptos::{html, prelude::*};
use miiru_shared::{
    EpisodeReadiness,
    grammar::{
        EpisodeGrammarHit, GrammarCatalog, GrammarStatus, SavedGrammarTrainer,
        extract_episode_grammar,
    },
    subtitles::{SubtitleCue, SubtitleTrack},
};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, FocusOptions, HtmlElement, HtmlInputElement, ResizeObserver};

use crate::{
    api,
    icons::{IconBookmark, IconRefreshCw, IconSparkles},
    pages::study::StudySync,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SidebarTab {
    #[default]
    Transcript,
    Grammar,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum EpisodeGrammarFilter {
    #[default]
    All,
    New,
    Learning,
}

const ROW_HEIGHT: usize = 88;
const OVERSCAN: usize = 5;

#[derive(Clone, Copy)]
pub enum Action {
    Bookmark,
    Sync,
    Mine,
}

fn visible_rows(scroll: usize, height: usize, total: usize, focused: Option<usize>) -> Vec<usize> {
    let first = (scroll / ROW_HEIGHT).saturating_sub(OVERSCAN).min(total);
    let end = ((scroll.saturating_add(height)).div_ceil(ROW_HEIGHT) + OVERSCAN).min(total);
    let mut rows: Vec<_> = (first..end).collect();
    if let Some(focused) = focused.filter(|&i| i < total)
        && let Err(i) = rows.binary_search(&focused)
    {
        rows.insert(i, focused);
    }
    rows
}

fn secondary_matches_at(
    secondary: &[SubtitleCue],
    media_start_ms: u64,
    media_end_ms: u64,
    secondary_offset_ms: i64,
    needle: &str,
) -> bool {
    if secondary.is_empty() {
        return false;
    }
    let idx = secondary.partition_point(|c| {
        super::cue_media_time(c.end_ms, secondary_offset_ms) < media_start_ms
    });
    for c in secondary.iter().skip(idx) {
        let s_start = super::cue_media_time(c.start_ms, secondary_offset_ms);
        if s_start > media_end_ms {
            break;
        }
        if c.text.to_lowercase().contains(needle) {
            return true;
        }
    }
    false
}

pub(crate) fn search_transcript_cues(
    cues: &[SubtitleCue],
    secondary: Option<&[SubtitleCue]>,
    offset_ms: i64,
    secondary_offset_ms: i64,
    query: &str,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (idx, cue) in cues.iter().enumerate() {
        let matched_primary = cue.text.to_lowercase().contains(&needle)
            || cue
                .speaker
                .as_deref()
                .is_some_and(|s| s.to_lowercase().contains(&needle));
        if matched_primary {
            out.push(idx);
            continue;
        }
        let media_start = super::cue_media_time(cue.start_ms, offset_ms);
        let ts = format_player_time(media_start as f64 / 1000.0);
        if ts.contains(&needle) {
            out.push(idx);
            continue;
        }
        if let Some(sec) = secondary {
            let media_end = super::cue_media_time(cue.end_ms, offset_ms);
            if secondary_matches_at(sec, media_start, media_end, secondary_offset_ms, &needle) {
                out.push(idx);
            }
        }
    }
    out
}

fn highlight_query_segments(text: &str, query: &str) -> Vec<(String, bool)> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return vec![(text.to_owned(), false)];
    }
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        // Fallback when Unicode case-folding changes byte length: exact substring only.
        if let Some(pos) = text.find(query.trim()) {
            let end = pos + query.trim().len();
            let mut out = Vec::new();
            if pos > 0 {
                out.push((text[..pos].to_owned(), false));
            }
            out.push((text[pos..end].to_owned(), true));
            if end < text.len() {
                out.push((text[end..].to_owned(), false));
            }
            return out;
        }
        return vec![(text.to_owned(), false)];
    }
    let mut out = Vec::new();
    let mut cursor = 0;
    while cursor < text.len() {
        if let Some(rel) = lower[cursor..].find(&needle) {
            let start = cursor + rel;
            let end = start + needle.len();
            if start > cursor {
                out.push((text[cursor..start].to_owned(), false));
            }
            out.push((text[start..end].to_owned(), true));
            cursor = end;
        } else {
            out.push((text[cursor..].to_owned(), false));
            break;
        }
    }
    out
}

struct ViewportObserver {
    observer: ResizeObserver,
    _callback: Closure<dyn FnMut()>,
}

impl Drop for ViewportObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

#[component]
pub fn Transcript(
    open: RwSignal<bool>,
    track: RwSignal<Option<SubtitleTrack>>,
    offset: RwSignal<i64>,
    #[prop(optional)] secondary_track: Option<RwSignal<Option<SubtitleTrack>>>,
    #[prop(optional)] secondary_offset: Option<RwSignal<i64>>,
    #[prop(optional, into)] readiness: Signal<Option<EpisodeReadiness>>,
    active_position: Memo<Option<usize>>,
    seek: Callback<f64>,
    on_open_grammar: Callback<String>,
    act: Callback<(SubtitleCue, Action)>,
) -> impl IntoView {
    let study_sync = expect_context::<StudySync>();
    let sidebar_tab = RwSignal::new(SidebarTab::Transcript);
    let search_query = RwSignal::new(String::new());
    let match_cursor = RwSignal::new(0_usize);
    let search_input = NodeRef::<html::Input>::new();
    let grammar_filter = RwSignal::new(EpisodeGrammarFilter::All);
    let grammar_catalog = RwSignal::new(None::<Arc<GrammarCatalog>>);
    let grammar_saved = RwSignal::new(SavedGrammarTrainer::default());
    let grammar_loading = RwSignal::new(false);
    let grammar_cache = RwSignal::new(None::<((String, usize), Vec<EpisodeGrammarHit>)>);
    let cue_cursor = RwSignal::new(BTreeMap::<String, usize>::new());

    // Lazy load grammar catalog + user state ONLY when Grammar sidebar tab is actually opened.
    Effect::new(move |_| {
        let is_grammar = open.get() && sidebar_tab.get() == SidebarTab::Grammar;
        let _ver = study_sync.grammar_version.get();
        if !is_grammar {
            return;
        }
        let need_cat = grammar_catalog.with_untracked(Option::is_none);
        if need_cat {
            grammar_loading.set(true);
        }
        leptos::task::spawn_local(async move {
            if need_cat && let Ok(cat) = api::fetch_grammar_catalog().await {
                let _ = grammar_catalog.try_set(Some(Arc::new(cat)));
            }
            if let Ok(saved) = api::fetch_grammar_trainer().await {
                let _ = grammar_saved.try_set(saved);
            }
            let _ = grammar_loading.try_set(false);
        });
    });

    // Compute and cache episode grammar matches lazily per (track_id, cue_count).
    Effect::new(move |_| {
        if !open.get() || sidebar_tab.get() != SidebarTab::Grammar {
            return;
        }
        let Some(cat) = grammar_catalog.get() else {
            return;
        };
        let key_and_hits = track.with(|t| {
            let t = t.as_ref()?;
            let key = (t.id.clone(), t.cues.len());
            if grammar_cache.with_untracked(|c| c.as_ref().is_some_and(|(k, _)| *k == key)) {
                return None;
            }
            Some((key, extract_episode_grammar(&t.cues, &cat)))
        });
        if let Some(entry) = key_and_hits {
            cue_cursor.set(BTreeMap::new());
            grammar_cache.set(Some(entry));
        }
    });
    let list = NodeRef::<html::Div>::new();
    let viewport = RwSignal::new((0, ROW_HEIGHT * 6));
    let focused = RwSignal::new(None);
    let count = Memo::new(move |_| track.with(|t| t.as_ref().map_or(0, |t| t.cues.len())));
    let search_matches = Memo::new(move |_| {
        let q = search_query.get();
        if q.trim().is_empty() {
            return Vec::new();
        }
        let off = offset.get();
        let sec_off = secondary_offset.map_or(0, |s| s.get());
        track.with(|t| {
            let Some(t) = t.as_ref() else {
                return Vec::new();
            };
            if let Some(sec_sig) = secondary_track {
                sec_sig.with(|sec| {
                    search_transcript_cues(
                        &t.cues,
                        sec.as_ref().map(|s| s.cues.as_slice()),
                        off,
                        sec_off,
                        &q,
                    )
                })
            } else {
                search_transcript_cues(&t.cues, None, off, sec_off, &q)
            }
        })
    });
    let active_match_row = Memo::new(move |_| {
        let matches = search_matches.get();
        if matches.is_empty() {
            None
        } else {
            Some(matches[match_cursor.get() % matches.len()])
        }
    });
    let update_viewport = move || {
        if let Some(list) = list.get_untracked() {
            let next = (
                list.scroll_top().max(0) as usize,
                list.client_height().max(0) as usize,
            );
            if viewport.get_untracked() != next {
                let active = document()
                    .active_element()
                    .filter(|active| list.contains(Some(active)))
                    .and_then(|active| active.dyn_into::<HtmlElement>().ok());
                if let Some(active) = active {
                    request_animation_frame(move || {
                        if active.is_connected()
                            && document()
                                .active_element()
                                .is_some_and(|current| current.tag_name() == "BODY")
                        {
                            let options = FocusOptions::new();
                            options.set_prevent_scroll(true);
                            let _ = active.focus_with_options(&options);
                        }
                    });
                }
                viewport.set(next);
            }
        }
    };
    Effect::new(move |_: Option<Option<ViewportObserver>>| {
        let list = list.get()?;
        let callback = Closure::<dyn FnMut()>::new(update_viewport);
        let observer = ResizeObserver::new(callback.as_ref().unchecked_ref()).ok()?;
        observer.observe(&list);
        Some(ViewportObserver {
            observer,
            _callback: callback,
        })
    });

    let center = move |position: usize| {
        if let Some(list) = list.get_untracked() {
            let height = list.client_height().max(0) as usize;
            let top = (position * ROW_HEIGHT + ROW_HEIGHT / 2).saturating_sub(height / 2);
            list.set_scroll_top(top.min(i32::MAX as usize) as i32);
            update_viewport();
        }
    };
    Effect::new(move |_| {
        let position = active_position.get();
        if !open.get() || focused.get().is_some() || !search_query.with(|q| q.trim().is_empty()) {
            return;
        }
        if let Some(position) = position {
            request_animation_frame(move || {
                if open.try_get_untracked() == Some(true)
                    && focused.try_get_untracked().flatten().is_none()
                    && search_query.try_with_untracked(|q| q.trim().is_empty()) == Some(true)
                {
                    center(position);
                }
            });
        }
    });

    Effect::new(move |_| {
        let row = active_match_row.get();
        if !open.get() {
            return;
        }
        if let Some(row) = row {
            request_animation_frame(move || {
                if open.try_get_untracked() == Some(true) {
                    center(row);
                }
            });
        }
    });

    let rows = Memo::new(move |_| {
        if !open.get() {
            return Vec::new();
        }
        let (scroll, height) = viewport.get();
        let pinned = focused.get().or_else(|| active_match_row.get());
        visible_rows(scroll, height, count.get(), pinned)
    });
    let step_match = move |delta: isize| {
        let total = search_matches.with_untracked(Vec::len);
        if total == 0 {
            return;
        }
        let cur = match_cursor.get_untracked() % total;
        let next = if delta >= 0 {
            (cur + delta as usize) % total
        } else {
            (cur + total - ((-delta) as usize % total)) % total
        };
        match_cursor.set(next);
        if let Some(row) = search_matches.with_untracked(|m| m.get(next).copied()) {
            center(row);
        }
    };
    let focus_search = move || {
        sidebar_tab.set(SidebarTab::Transcript);
        if let Some(input) = search_input.get_untracked() {
            let _ = input.focus();
            input.select();
        }
    };
    let close = move || {
        open.set(false);
        focused.set(None);
        if let Ok(Some(button)) = document().query_selector("button[aria-label='Transcript']")
            && let Some(button) = button.dyn_ref::<HtmlElement>()
        {
            let _ = button.focus();
        }
    };
    let navigate = move |event: web_sys::KeyboardEvent| {
        let in_search = event
            .target()
            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
            .is_some();
        if (event.ctrl_key() || event.meta_key()) && event.key().eq_ignore_ascii_case("f") {
            event.prevent_default();
            event.stop_propagation();
            focus_search();
            return;
        }
        if !in_search && event.key() == "/" && !event.ctrl_key() && !event.alt_key() && !event.meta_key() {
            event.prevent_default();
            event.stop_propagation();
            focus_search();
            return;
        }
        if event.key() == "Escape" {
            if in_search && !search_query.with_untracked(|q| q.is_empty()) {
                event.prevent_default();
                search_query.set(String::new());
                match_cursor.set(0);
                return;
            }
            event.prevent_default();
            close();
            return;
        }
        if in_search {
            return;
        }
        let Some(button) = event
            .target()
            .and_then(|target| target.dyn_into::<Element>().ok())
        else {
            return;
        };
        let Ok(Some(row)) = button.closest("[data-transcript-position]") else {
            return;
        };
        let Some(position) = row
            .get_attribute("data-transcript-position")
            .and_then(|s| s.parse::<usize>().ok())
        else {
            return;
        };
        let total = count.get_untracked();
        let (target, slot) = match event.key().as_str() {
            "ArrowDown" => (position + 1, 0),
            "ArrowUp" => (position.saturating_sub(1), 0),
            "Home" if event.ctrl_key() => (0, 0),
            "End" if event.ctrl_key() && total > 0 => (total - 1, 0),
            "Tab"
                if event.shift_key()
                    && button.has_attribute("data-transcript-cue")
                    && position > 0 =>
            {
                (position - 1, 3)
            }
            "Tab" if !event.shift_key() && button.has_attribute("data-transcript-last") => {
                (position + 1, 0)
            }
            _ => return,
        };
        if target >= total {
            return;
        }
        event.prevent_default();
        focused.set(Some(target));
        center(target);
        request_animation_frame(move || {
            let selector = if slot == 0 {
                "[data-transcript-cue]"
            } else {
                "[data-transcript-last]"
            };
            if let Some(list) = list.get_untracked()
                && let Ok(Some(button)) = list
                    .query_selector(&format!("[data-transcript-position='{target}'] {selector}"))
                && let Some(button) = button.dyn_ref::<HtmlElement>()
            {
                let _ = button.focus();
            }
        });
    };

    view! {
        <aside class="ak-player-sidebar miiru-transcript" aria-label="Subtitle Cues"
            data-open=move || open.get().then_some("")
            aria-hidden=move || (!open.get()).then_some("true")
            on:keydown=navigate>
            <header class="ak-player-sidebar-header">
                <div class="ak-player-sidebar-heading miiru-transcript-tabs">
                    <SegmentedPicker
                        name="player-sidebar-tab"
                        label="Sidebar view"
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("transcript", "Transcript"),
                            PickerItem::new("grammar", "Grammar"),
                        ]
                        selected=Signal::derive(move || match sidebar_tab.get() {
                            SidebarTab::Transcript => "transcript".to_owned(),
                            SidebarTab::Grammar => "grammar".to_owned(),
                        })
                        on_change=Callback::new(move |key: String| {
                            sidebar_tab.set(if key == "grammar" {
                                SidebarTab::Grammar
                            } else {
                                SidebarTab::Transcript
                            });
                        })
                    />
                    <Show when=move || sidebar_tab.get() == SidebarTab::Transcript>
                        <span class="ak-player-sidebar-count">{move || count.get()}</span>
                    </Show>
                </div>
                <button type="button" class="ak-player-modal-close" aria-label="Close sidebar"
                    tabindex=move || if open.get() { "0" } else { "-1" }
                    on:click=move |_| close()>"×"</button>
            </header>
            {move || readiness.get().and_then(|r| {
                if r.total_words == 0 && r.learning_grammar_count == 0 {
                    return None;
                }
                Some(view! {
                    <div class="miiru-transcript-readiness">
                        <span>{format!("{}% known", r.known_pct)}</span>
                        {(r.learning_grammar_count > 0).then(|| view! {
                            <span>{format!(" · {} learning grammar", r.learning_grammar_count)}</span>
                        })}
                    </div>
                })
            })}
            <Show when=move || sidebar_tab.get() == SidebarTab::Transcript>
                <div class="miiru-transcript-search">
                    <input
                        node_ref=search_input
                        type="search"
                        class="ak-input miiru-transcript-search-input"
                        placeholder="Search transcript…"
                        aria-label="Search transcript"
                        prop:value=move || search_query.get()
                        on:input=move |ev| {
                            search_query.set(event_target_value(&ev));
                            match_cursor.set(0);
                        }
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            if ev.key() == "Enter" {
                                ev.prevent_default();
                                ev.stop_propagation();
                                step_match(if ev.shift_key() { -1 } else { 1 });
                            }
                        }
                    />
                    <Show when=move || !search_query.with(|q| q.trim().is_empty())>
                        <div class="miiru-transcript-search-controls">
                            <span class="miiru-transcript-search-count" aria-live="polite">
                                {move || {
                                    let total = search_matches.with(Vec::len);
                                    if total == 0 {
                                        "0 / 0".to_owned()
                                    } else {
                                        format!("{} / {}", (match_cursor.get() % total) + 1, total)
                                    }
                                }}
                            </span>
                            <button
                                type="button"
                                class="miiru-transcript-search-nav"
                                aria-label="Previous match"
                                on:click=move |_| step_match(-1)
                            >
                                "↑"
                            </button>
                            <button
                                type="button"
                                class="miiru-transcript-search-nav"
                                aria-label="Next match"
                                on:click=move |_| step_match(1)
                            >
                                "↓"
                            </button>
                            <button
                                type="button"
                                class="miiru-transcript-search-nav"
                                aria-label="Clear search"
                                on:click=move |_| {
                                    search_query.set(String::new());
                                    match_cursor.set(0);
                                }
                            >
                                "×"
                            </button>
                        </div>
                    </Show>
                </div>
            </Show>
            <div node_ref=list class="ak-player-sidebar-list miiru-transcript-list"
                style:display=move || if sidebar_tab.get() == SidebarTab::Transcript { "block" } else { "none" }
                on:scroll=move |_| update_viewport()
                on:focusout=move |event: web_sys::FocusEvent| {
                    let remains_inside = event.related_target()
                        .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
                        .is_some_and(|target| list.get_untracked().is_some_and(|list| list.contains(Some(&target))));
                    if !remains_inside {
                        request_animation_frame(move || {
                            let still_inside = list.get_untracked().is_some_and(|list| {
                                list.contains(document().active_element().as_deref().map(|element| element.as_ref()))
                            });
                            if !still_inside { focused.try_set(None); }
                        });
                    }
                }>
                <Show when=move || open.get() && count.get() == 0>
                    <div class="ak-player-sidebar-empty">"No subtitle track loaded yet. Pick one from the Subtitle Manager below."</div>
                </Show>
                <div class="miiru-transcript-canvas" role="list"
                    style:height=move || format!("{}px", count.get() * ROW_HEIGHT)>
                    <For each=move || rows.get() key=|position| *position children=move |position| {
                        let cue = Memo::new(move |_| track.with(|track| track.as_ref()?.cues.get(position).cloned()));
                        let start = move || cue.with(|cue| cue.as_ref().map_or(0.0, |c| {
                            super::cue_media_time(c.start_ms, offset.get()) as f64 / 1000.0
                        }));
                        let run_action = move |action| {
                            if let Some(cue) = cue.get_untracked() {
                                act.run((cue, action));
                            }
                        };
                        view! {
                            <div class="ak-player-cue-row" role="listitem"
                                aria-posinset=position + 1 aria-setsize=move || count.get()
                                data-transcript-position=position
                                data-ak-cue-row=move || cue.with(|c| c.as_ref().map(|c| c.index))
                                data-active=move || (active_position.get() == Some(position)).then_some("")
                                data-search-active=move || (active_match_row.get() == Some(position)).then_some("")
                                style:top=format!("{}px", position * ROW_HEIGHT)
                                style:height=format!("{ROW_HEIGHT}px")
                                on:focusin=move |_| focused.set(Some(position))>
                                <button type="button" class="ak-player-cue-btn" data-transcript-cue=""
                                    title=move || cue.with(|c| c.as_ref().map(|c| c.text.clone()))
                                    on:click=move |_| seek.run(start())>
                                    <span class="ak-player-cue-time">{move || format_player_time(start())}</span>
                                    <span class="ak-player-cue-content">
                                        <span class="ak-player-cue-text">{move || {
                                            let text = cue.with(|c| c.as_ref().map(|c| c.text.clone()).unwrap_or_default());
                                            let q = search_query.get();
                                            if q.trim().is_empty() {
                                                text.into_any()
                                            } else {
                                                highlight_query_segments(&text, &q)
                                                    .into_iter()
                                                    .map(|(part, hit)| {
                                                        if hit {
                                                            view! { <mark class="miiru-transcript-hit">{part}</mark> }.into_any()
                                                        } else {
                                                            part.into_any()
                                                        }
                                                    })
                                                    .collect_view()
                                                    .into_any()
                                            }
                                        }}</span>
                                        {move || cue.with(|c| c.as_ref()?.speaker.as_ref()
                                            .filter(|s| !s.trim().is_empty())
                                            .map(|s| view! { <small class="ak-player-cue-sub">{s.clone()}</small> }))}
                                    </span>
                                </button>
                                <div class="ak-player-cue-actions">
                                    <button type="button" class="ak-player-cue-action" aria-label="Bookmark this cue"
                                        title="Bookmark this cue" on:click=move |_| run_action(Action::Bookmark)>
                                        <IconBookmark size=13 />
                                    </button>
                                    <button type="button" class="ak-player-cue-action" aria-label="Sync subtitle offset to current time"
                                        title="Sync subtitle offset to current time" on:click=move |_| run_action(Action::Sync)>
                                        <IconRefreshCw size=13 />
                                    </button>
                                    <button type="button" class="ak-player-cue-action" aria-label="Update last Anki card from this cue"
                                        data-transcript-last="" title="Update last Anki card from this cue"
                                        on:click=move |_| run_action(Action::Mine)>
                                        <IconSparkles size=13 />
                                    </button>
                                </div>
                            </div>
                        }
                    }/>
                </div>
            </div>
            <Show when=move || open.get() && sidebar_tab.get() == SidebarTab::Grammar>
                <div class="ak-player-sidebar-list miiru-ep-grammar">
                    <div class="miiru-ep-grammar-bar">
                        <SegmentedPicker
                            name="ep-grammar-filter"
                            label="Filter episode grammar"
                            size=ButtonSize::Small
                            items=vec![
                                PickerItem::new("all", "All"),
                                PickerItem::new("new", "New"),
                                PickerItem::new("learning", "Learning"),
                            ]
                            selected=Signal::derive(move || match grammar_filter.get() {
                                EpisodeGrammarFilter::All => "all".to_owned(),
                                EpisodeGrammarFilter::New => "new".to_owned(),
                                EpisodeGrammarFilter::Learning => "learning".to_owned(),
                            })
                            on_change=Callback::new(move |key: String| {
                                grammar_filter.set(match key.as_str() {
                                    "new" => EpisodeGrammarFilter::New,
                                    "learning" => EpisodeGrammarFilter::Learning,
                                    _ => EpisodeGrammarFilter::All,
                                });
                            })
                        />
                    </div>
                    {move || {
                        if count.get() == 0 {
                            return view! {
                                <div class="ak-player-sidebar-empty">"No subtitle track loaded."</div>
                            }.into_any();
                        }
                        if grammar_loading.get() {
                            return view! {
                                <div class="ak-player-sidebar-empty">"Scanning episode…"</div>
                            }.into_any();
                        }
                        let filter = grammar_filter.get();
                        let hits: Vec<EpisodeGrammarHit> = grammar_cache
                            .with(|c| c.as_ref().map(|(_, v)| v.clone()).unwrap_or_default())
                            .into_iter()
                            .filter(|hit| {
                                let st = grammar_saved.with(|s| s.trainer.point_status(&hit.point_id));
                                match filter {
                                    EpisodeGrammarFilter::All => true,
                                    EpisodeGrammarFilter::New => st == GrammarStatus::New,
                                    EpisodeGrammarFilter::Learning => st == GrammarStatus::Learning,
                                }
                            })
                            .collect();
                        if hits.is_empty() {
                            return view! {
                                <div class="ak-player-sidebar-empty">"No matching grammar in this episode."</div>
                            }.into_any();
                        }
                        view! {
                            <ul class="miiru-ep-grammar-list">
                                {hits.into_iter().map(|hit| {
                                    let pid_jump = hit.point_id.clone();
                                    let pid_open = hit.point_id.clone();
                                    let pid_status = hit.point_id.clone();
                                    let positions = hit.cue_positions.clone();
                                    let occ_count = positions.len();
                                    view! {
                                        <li class="miiru-ep-grammar-row">
                                            <button
                                                type="button"
                                                class="miiru-ep-grammar-jump"
                                                on:click=move |_| {
                                                    if positions.is_empty() {
                                                        return;
                                                    }
                                                    let idx = cue_cursor.with_untracked(|m| m.get(&pid_jump).copied().unwrap_or(0)) % positions.len();
                                                    let pos = positions[idx];
                                                    cue_cursor.update(|m| {
                                                        m.insert(pid_jump.clone(), (idx + 1) % positions.len());
                                                    });
                                                    let target_sec = track.with_untracked(|t| {
                                                        t.as_ref()?.cues.get(pos).map(|c| {
                                                            super::cue_media_time(c.start_ms, offset.get_untracked()) as f64 / 1000.0
                                                        })
                                                    });
                                                    if let Some(sec) = target_sec {
                                                        seek.run(sec);
                                                    }
                                                }
                                            >
                                                <span class="miiru-ep-grammar-main">
                                                    <span class="miiru-ep-grammar-pat" lang="ja">{hit.pattern}</span>
                                                    <span class="miiru-ep-grammar-meaning">{hit.meaning}</span>
                                                </span>
                                                <span class="miiru-ep-grammar-meta">
                                                    <span class="grammar-hit-count">{format!("{occ_count}×")}</span>
                                                    <span class="grammar-row-level">{hit.level.as_str()}</span>
                                                    {move || {
                                                        let st = grammar_saved.with(|s| s.trainer.point_status(&pid_status));
                                                        (st != GrammarStatus::New).then(|| view! {
                                                            <span class="grammar-status-dot" data-status=st.key() />
                                                        })
                                                    }}
                                                </span>
                                            </button>
                                            <button
                                                type="button"
                                                class="miiru-ep-grammar-open"
                                                aria-label="Open grammar page"
                                                on:click=move |_| on_open_grammar.run(pid_open.clone())
                                            >
                                                "↗"
                                            </button>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </div>
            </Show>
        </aside>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keeps_visible_rows_and_pins_focus() {
        assert_eq!(
            visible_rows(0, ROW_HEIGHT * 2, 1800, None),
            (0..7).collect::<Vec<_>>()
        );
        assert_eq!(
            visible_rows(ROW_HEIGHT * 1799, ROW_HEIGHT, 1800, Some(2)),
            [2, 1794, 1795, 1796, 1797, 1798, 1799]
        );
        assert!(visible_rows(usize::MAX, ROW_HEIGHT, 0, Some(3)).is_empty());
    }

    #[test]
    fn transcript_search_finds_offscreen_primary_secondary_and_timestamps() {
        let cues: Vec<SubtitleCue> = (0..1200)
            .map(|i| SubtitleCue {
                index: i + 1,
                start_ms: (i as u64) * 2000,
                end_ms: (i as u64) * 2000 + 1800,
                text: if i == 980 {
                    "これは特別なセリフです".into()
                } else {
                    format!("普通の行 {i}")
                },
                speaker: None,
            })
            .collect();
        let sec = vec![SubtitleCue {
            index: 1,
            start_ms: 400 * 2000,
            end_ms: 400 * 2000 + 1800,
            text: "Secret English line".into(),
            speaker: None,
        }];
        assert_eq!(
            search_transcript_cues(&cues, Some(&sec), 0, 0, "特別なセリフ"),
            vec![980]
        );
        assert_eq!(
            search_transcript_cues(&cues, Some(&sec), 0, 0, "secret english"),
            vec![400]
        );
        // Timestamp at cue 600 = 1200s = 20:00
        assert!(search_transcript_cues(&cues, None, 0, 0, "20:00").contains(&600));
    }
}
