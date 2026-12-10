use std::{collections::BTreeMap, sync::Arc};

use aikyatchi::{
    Badge, Button, ButtonSize, ButtonVariant, Checkbox, EmptyState, Link, LoadingSpinner, Markdown,
    Notice, PickerItem, Reveal, SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::{
    StartStreamRequest,
    grammar::{
        AnimeGrammarExample, AnswerMode, ChapterStatus, FuriganaSegment, GrammarCatalog,
        GrammarLevel, GrammarListOrder, GrammarPath, GrammarPoint, GrammarPreferences,
        GrammarRegister, GrammarSort, GrammarStatus, PracticeMode, SakubiChapter,
        SavedGrammarTrainer, StudySettings, format_display_pattern, order_chapters,
        order_grammar_points, parse_furigana,
    },
};
use wasm_bindgen::{JsCast, closure::Closure};

use crate::{
    api,
    pages::home::{PlayerLaunchState, format_duration_sec},
};

use super::{StudySync, StudyTab, grammar_practice::GrammarPractice};

#[derive(Clone, PartialEq, Eq)]
enum GrammarView {
    List,
    Chapter(String),
    Point(String),
    Practice,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum StatusFilter {
    #[default]
    All,
    New,
    InProgress,
    Done,
}

impl StatusFilter {
    fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::New => "new",
            Self::InProgress => "in_progress",
            Self::Done => "done",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "new" => Self::New,
            "in_progress" => Self::InProgress,
            "done" => Self::Done,
            _ => Self::All,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RegisterFilter {
    #[default]
    All,
    Spoken,
    Written,
    Formal,
}

impl RegisterFilter {
    fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Spoken => "spoken",
            Self::Written => "written",
            Self::Formal => "formal",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "spoken" => Self::Spoken,
            "written" => Self::Written,
            "formal" => Self::Formal,
            _ => Self::All,
        }
    }

    fn matches(self, reg: GrammarRegister) -> bool {
        match self {
            Self::All => true,
            Self::Spoken => reg == GrammarRegister::Spoken,
            Self::Written => reg == GrammarRegister::Written,
            Self::Formal => reg == GrammarRegister::Formal,
        }
    }
}

pub(super) fn render_japanese_text(
    ja: &str,
    furigana: Option<&str>,
    show_furigana: bool,
) -> AnyView {
    if !show_furigana {
        return ja.to_owned().into_any();
    }
    let Some(raw) = furigana.filter(|s| !s.is_empty()) else {
        return ja.to_owned().into_any();
    };
    let segments = parse_furigana(raw);
    segments
        .into_iter()
        .map(|seg| match seg {
            FuriganaSegment::Plain(text) => text.into_any(),
            FuriganaSegment::Ruby { base, reading } => view! {
                <ruby>{base}<rp>"("</rp><rt>{reading}</rt><rp>")"</rp></ruby>
            }
            .into_any(),
        })
        .collect_view()
        .into_any()
}

pub(super) fn render_highlighted_sentence(sentence: &str, start: usize, end: usize) -> AnyView {
    if start < end && end <= sentence.len() && sentence.is_char_boundary(start) && sentence.is_char_boundary(end) {
        let before = sentence[..start].to_owned();
        let hit = sentence[start..end].to_owned();
        let after = sentence[end..].to_owned();
        view! {
            <span>{before}<mark class="grammar-match">{hit}</mark>{after}</span>
        }
        .into_any()
    } else {
        sentence.to_owned().into_any()
    }
}

fn current_scroll_y() -> f64 {
    web_sys::window()
        .and_then(|w| w.scroll_y().ok())
        .unwrap_or(0.0)
}

fn restore_scroll_y(y: f64) {
    let Some(win) = web_sys::window() else {
        return;
    };
    let win_for_raf = win.clone();
    let cb = Closure::once_into_js(move || {
        win_for_raf.scroll_to_with_x_and_y(0.0, y);
    });
    if let Some(f) = cb.dyn_ref::<js_sys::Function>() {
        let _ = win.request_animation_frame(f);
    }
}

fn push_or_replace_grammar_hash(hash: &str, push: bool) {
    let Some(win) = web_sys::window() else {
        return;
    };
    if win.location().hash().ok().as_deref() == Some(hash) {
        return;
    }
    if let Ok(history) = win.history() {
        let path = win.location().pathname().unwrap_or_else(|_| "/".into());
        let search = win.location().search().unwrap_or_default();
        let next_url = format!("{path}{search}{hash}");
        if push {
            let _ = history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&next_url));
        } else {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&next_url));
        }
    }
}

fn parse_grammar_view_hash(raw: &str) -> Option<GrammarView> {
    let trimmed = raw.trim().trim_start_matches('#').trim_start_matches('/');
    if trimmed == "study" || trimmed == "study/grammar" {
        return Some(GrammarView::List);
    }
    if let Some(rest) = trimmed.strip_prefix("study/grammar/") {
        if rest == "practice" {
            return Some(GrammarView::Practice);
        }
        if let Some(id) = rest.strip_prefix("chapter/")
            && !id.is_empty()
        {
            return Some(GrammarView::Chapter(id.to_owned()));
        }
        if let Some(id) = rest.strip_prefix("point/")
            && !id.is_empty()
        {
            return Some(GrammarView::Point(id.to_owned()));
        }
    }
    None
}

#[component]
pub(super) fn GrammarTrainer(
    active: Signal<bool>,
    study_settings: Signal<StudySettings>,
    on_open_player: Callback<PlayerLaunchState>,
) -> impl IntoView {
    let list_order = Signal::derive(move || study_settings.with(|s| s.grammar_list_order));
    let sync = expect_context::<StudySync>();
    let catalog = RwSignal::new(None::<Arc<GrammarCatalog>>);
    let saved = RwSignal::new(SavedGrammarTrainer::default());
    let effective_catalog = Memo::new(move |_| {
        let base = catalog.get()?;
        let custom = saved.with(|s| s.trainer.custom_points.clone());
        if custom.is_empty() {
            return Some(base);
        }
        let mut merged = (*base).clone();
        merged.grammar_points.extend(custom);
        Some(Arc::new(merged))
    });
    let loaded = RwSignal::new(false);
    let dirty = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let load_request = RwSignal::new(0_u64);
    let load_generation = StoredValue::new(0_u64);

    let view_mode = RwSignal::new(GrammarView::List);
    let saved_list_scroll_y = StoredValue::new(0.0_f64);
    let pushed_subview = StoredValue::new(false);
    let search_query = RwSignal::new(String::new());
    let status_filter = RwSignal::new(StatusFilter::All);
    let register_filter = RwSignal::new(RegisterFilter::All);
    let seen_only = RwSignal::new(false);
    let seen_counts = RwSignal::new(None::<BTreeMap<String, u32>>);
    let show_options = RwSignal::new(false);
    let launch_error = RwSignal::new(None::<String>);

    let prefs = Memo::new(move |_| saved.with(|s| s.trainer.preferences.clone()));

    let enter_subview = move |next: GrammarView| {
        let was_list = view_mode.get_untracked() == GrammarView::List;
        if was_list {
            saved_list_scroll_y.set_value(current_scroll_y());
        }
        let hash = match &next {
            GrammarView::List => "#study".to_owned(),
            GrammarView::Chapter(id) => format!("#study/grammar/chapter/{id}"),
            GrammarView::Point(id) => format!("#study/grammar/point/{id}"),
            GrammarView::Practice => "#study/grammar/practice".to_owned(),
        };
        let should_push = was_list && !pushed_subview.get_value();
        push_or_replace_grammar_hash(&hash, should_push);
        if should_push {
            pushed_subview.set_value(true);
        }
        view_mode.set(next);
        window().scroll_to_with_x_and_y(0.0, 0.0);
    };

    let return_to_list = move || {
        view_mode.set(GrammarView::List);
        if sync.return_to_conjugation.get_untracked() {
            sync.return_to_conjugation.set(false);
            sync.active_tab.set(StudyTab::Conjugation);
        } else {
            restore_scroll_y(saved_list_scroll_y.get_value());
        }
    };

    let popstate = window_event_listener(leptos::ev::popstate, move |_| {
        if active.try_get_untracked() != Some(true) {
            return;
        }
        let Some(hash) = web_sys::window().and_then(|w| w.location().hash().ok()) else {
            return;
        };
        let Some(target) = parse_grammar_view_hash(&hash) else {
            return;
        };
        let Some(current_view) = view_mode.try_get_untracked() else {
            return;
        };
        if target == GrammarView::List {
            pushed_subview.set_value(false);
            if current_view != GrammarView::List {
                return_to_list();
            } else if let Some(y) = saved_list_scroll_y.try_get_value() {
                restore_scroll_y(y);
            }
        } else {
            if current_view == GrammarView::List {
                saved_list_scroll_y.set_value(current_scroll_y());
            }
            view_mode.set(target);
            window().scroll_to_with_x_and_y(0.0, 0.0);
        }
    });
    on_cleanup(move || popstate.remove());

    Effect::new(move |_| {
        if let Some(point_id) = sync.open_grammar_point.get() {
            sync.open_grammar_point.set(None);
            enter_subview(GrammarView::Point(point_id));
        }
    });

    Effect::new(move |_| {
        if let Some(chapter_id) = sync.open_grammar_chapter.get() {
            sync.open_grammar_chapter.set(None);
            enter_subview(GrammarView::Chapter(chapter_id));
        }
    });

    Effect::new(move |_| {
        let _ = sync.restored.get();
        let _ = load_request.get();
        if !active.get() || sync.restoring.get() || sync.saving.get_untracked() {
            return;
        }
        let has_catalog = catalog.with_untracked(Option::is_some);
        if loaded.get_untracked() && has_catalog && sync.restored.get_untracked() == 0 {
            return;
        }
        error.set(None);
        load_generation.update_value(|g| *g += 1);
        let generation = load_generation.get_value();
        leptos::task::spawn_local(async move {
            let cat_result = if has_catalog {
                Ok(catalog.get_untracked().unwrap())
            } else {
                api::fetch_grammar_catalog().await.map(Arc::new)
            };
            let state_result = api::fetch_grammar_trainer().await;
            if load_generation.get_value() != generation {
                return;
            }
            match (cat_result, state_result) {
                (Ok(cat), Ok(trainer)) => {
                    catalog.set(Some(cat));
                    saved.set(trainer);
                    dirty.set(false);
                    loaded.set(true);
                }
                (Err(e), _) | (_, Err(e)) => {
                    error.set(Some(format!("Could not load grammar data. {e}")));
                }
            }
        });
    });

    let save = Callback::new(move |()| {
        dirty.set(true);
        if sync.saving.get_untracked() {
            return;
        }
        sync.saving.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            while dirty.get_untracked() {
                dirty.set(false);
                match api::save_grammar_trainer(&saved.get_untracked()).await {
                    Ok(revision) => {
                        saved.update(|s| s.revision = revision);
                        sync.grammar_version.update(|n| *n += 1);
                    }
                    Err(problem) => {
                        dirty.set(true);
                        error.set(Some(format!("Grammar progress is unsaved. {problem}")));
                        break;
                    }
                }
            }
            sync.saving.set(false);
        });
    });

    let update_prefs = Callback::new(move |next: GrammarPreferences| {
        if !loaded.get_untracked() || sync.restoring.get_untracked() {
            return;
        }
        if prefs.get_untracked() == next {
            return;
        }
        saved.update(|s| s.trainer.preferences = next);
        save.run(());
    });

    let set_point_status = Callback::new(move |(id, status): (String, GrammarStatus)| {
        saved.update(|s| {
            let entry = s.trainer.points.entry(id).or_default();
            entry.status = status;
            entry.synced_from_chapter = None;
        });
        save.run(());
    });

    let set_point_note = Callback::new(move |(id, note): (String, String)| {
        saved.update(|s| {
            let entry = s.trainer.points.entry(id).or_default();
            entry.note = note;
        });
        save.run(());
    });

    let set_chapter_status = Callback::new(move |(id, status): (String, ChapterStatus)| {
        let linked = catalog.with_untracked(|cat| {
            cat.as_ref()
                .and_then(|c| c.chapters.iter().find(|ch| ch.id == id))
                .map(|ch| ch.related_grammar_ids.clone())
                .unwrap_or_default()
        });
        saved.update(|s| {
            s.trainer.set_chapter_status_synced(&id, status, &linked);
        });
        save.run(());
    });

    let mark_level_known = Callback::new(move |level: GrammarLevel| {
        let Some(cat) = effective_catalog.get_untracked() else {
            return;
        };
        saved.update(|s| {
            for pt in cat.grammar_points.iter().filter(|p| p.level == level) {
                let entry = s.trainer.points.entry(pt.id.clone()).or_default();
                entry.status = GrammarStatus::Known;
                entry.synced_from_chapter = None;
            }
        });
        save.run(());
    });

    Effect::new(move |_| {
        let need_counts = seen_only.get() || prefs.with(|p| p.sort == GrammarSort::MostSeen);
        if need_counts && seen_counts.with_untracked(Option::is_none) {
            leptos::task::spawn_local(async move {
                if let Ok(counts) = api::fetch_seen_grammar_counts().await {
                    let _ = seen_counts.try_set(Some(counts));
                }
            });
        }
    });

    let open_point = Callback::new(move |id: String| {
        enter_subview(GrammarView::Point(id));
    });

    let open_chapter = Callback::new(move |id: String| {
        enter_subview(GrammarView::Chapter(id));
    });

    let back_to_list = Callback::new(move |()| {
        if pushed_subview.get_value() {
            pushed_subview.set_value(false);
            return_to_list();
            if let Some(win) = web_sys::window()
                && let Ok(history) = win.history()
            {
                let _ = history.back();
            }
        } else {
            push_or_replace_grammar_hash("#study", false);
            return_to_list();
        }
    });

    let open_anime_example = Callback::new(move |example: AnimeGrammarExample| {
        launch_error.set(None);
        leptos::task::spawn_local(async move {
            let req = StartStreamRequest {
                magnet_or_url: example.magnet_or_url.clone(),
                title: Some(example.torrent_title.clone()),
                tracker_id: None,
                page_url: None,
                preferred_file_id: Some(example.file_id),
            };
            match api::start_stream(&req).await {
                Ok(stream) => {
                    let saved_ep = api::fetch_episode_session(&example.info_hash, example.file_id)
                        .await
                        .ok()
                        .flatten();
                    let subtitle_track = saved_ep.as_ref().and_then(|s| s.subtitle_track_data.clone());
                    let subtitle_offset_ms = saved_ep
                        .as_ref()
                        .map_or(example.subtitle_offset_ms, |s| s.subtitle_offset_ms);
                    let secondary_subtitle_track = saved_ep
                        .as_ref()
                        .and_then(|s| s.secondary_subtitle_track_data.clone());
                    let secondary_subtitle_offset_ms = saved_ep
                        .as_ref()
                        .map_or(0, |s| s.secondary_subtitle_offset_ms);
                    on_open_player.run(PlayerLaunchState {
                        stream,
                        magnet_or_url: example.magnet_or_url,
                        initial_seek_sec: Some(example.timestamp_ms as f64 / 1000.0),
                        subtitle_track,
                        subtitle_offset_ms,
                        secondary_subtitle_track,
                        secondary_subtitle_offset_ms,
                        watch_together_room_id: None,
                        watch_together_latest_event_id: 0,
                    });
                }
                Err(err) => {
                    launch_error.set(Some(format!("Could not open episode. {err}")));
                }
            }
        });
    });

    view! {
        <div
            class="grammar-trainer ak-stack"
            data-text-size=move || study_settings.with(|s| s.text_size.key())
            data-page-width=move || study_settings.with(|s| s.page_width.key())
        >
            <Show when=move || error.with(Option::is_some)>
                <Notice tone=Tone::Danger announce=true>
                    <div class="ak-cluster">
                        <span>{move || error.get().unwrap_or_default()}</span>
                        <Show when=move || dirty.get()>
                            <Button size=ButtonSize::Small on_press=Callback::new(move |_| save.run(()))>"Retry save"</Button>
                        </Show>
                        <Button size=ButtonSize::Small on_press=Callback::new(move |_| load_request.update(|n| *n += 1))>"Reload"</Button>
                    </div>
                </Notice>
            </Show>
            <Show when=move || launch_error.with(Option::is_some)>
                <Notice tone=Tone::Danger announce=true>
                    {move || launch_error.get().unwrap_or_default()}
                </Notice>
            </Show>

            <Show when=move || !loaded.get() && error.with(Option::is_none)>
                <div class="grammar-loading">
                    <LoadingSpinner label="Loading grammar" />
                </div>
            </Show>

            <Show when=move || loaded.get()>
                {move || {
                    let Some(cat) = effective_catalog.get() else {
                        return ().into_any();
                    };
                    let cat_list = cat.clone();
                    view! {
                        <div>
                            <div style:display=move || if view_mode.get() == GrammarView::List { "block" } else { "none" }>
                                <GrammarListView
                                    catalog=cat_list
                                    saved=saved
                                    prefs=prefs
                                    list_order=list_order
                                    search_query=search_query
                                    status_filter=status_filter
                                    register_filter=register_filter
                                    seen_only=seen_only
                                    seen_counts=seen_counts
                                    show_options=show_options
                                    on_prefs=update_prefs
                                    on_chapter_status=set_chapter_status
                                    on_point_status=set_point_status
                                    on_mark_level_known=mark_level_known
                                    on_open_chapter=open_chapter
                                    on_open_point=open_point
                                    on_practice=Callback::new(move |_| {
                                        enter_subview(GrammarView::Practice);
                                    })
                                />
                            </div>
                            {move || match view_mode.get() {
                                GrammarView::List => ().into_any(),
                                GrammarView::Chapter(chapter_id) => view! {
                                    <ChapterReadingPage
                                        catalog=cat.clone()
                                        chapter_id=chapter_id
                                        saved=saved
                                        on_back=back_to_list
                                        on_status=set_chapter_status
                                        on_point_status=set_point_status
                                        on_open_chapter=open_chapter
                                        on_open_point=open_point
                                    />
                                }.into_any(),
                                GrammarView::Point(point_id) => view! {
                                    <GrammarPointPage
                                        catalog=cat.clone()
                                        point_id=point_id
                                        saved=saved
                                        prefs=prefs
                                        on_back=back_to_list
                                        on_status=set_point_status
                                        on_note=set_point_note
                                        on_open_chapter=open_chapter
                                        on_open_point=open_point
                                        on_open_example=open_anime_example
                                    />
                                }.into_any(),
                                GrammarView::Practice => view! {
                                    <GrammarPractice
                                        catalog=cat.clone()
                                        saved=saved
                                        prefs=prefs
                                        on_prefs=update_prefs
                                        on_save=save
                                        on_back=back_to_list
                                        on_open_point=open_point
                                        on_open_example=open_anime_example
                                    />
                                }.into_any(),
                            }}
                        </div>
                    }.into_any()
                }}
            </Show>
        </div>
    }
}

#[component]
fn GrammarListView(
    catalog: Arc<GrammarCatalog>,
    saved: RwSignal<SavedGrammarTrainer>,
    prefs: Memo<GrammarPreferences>,
    list_order: Signal<GrammarListOrder>,
    search_query: RwSignal<String>,
    status_filter: RwSignal<StatusFilter>,
    register_filter: RwSignal<RegisterFilter>,
    seen_only: RwSignal<bool>,
    seen_counts: RwSignal<Option<BTreeMap<String, u32>>>,
    show_options: RwSignal<bool>,
    on_prefs: Callback<GrammarPreferences>,
    on_chapter_status: Callback<(String, ChapterStatus)>,
    on_point_status: Callback<(String, GrammarStatus)>,
    on_mark_level_known: Callback<GrammarLevel>,
    on_open_chapter: Callback<String>,
    on_open_point: Callback<String>,
    on_practice: Callback<()>,
) -> impl IntoView {
    let cat_for_list = catalog.clone();
    let cat_for_footer = catalog.clone();

    // Pre-compute lowercased search haystacks and formatted display patterns once per catalog load
    // so typing in search or switching tabs avoids redundant per-item String allocations.
    let chapter_haystacks: Arc<BTreeMap<String, String>> = Arc::new(
        catalog
            .chapters
            .iter()
            .map(|ch| {
                let haystack = format!(
                    "lesson {} {} {} {}",
                    ch.number, ch.title, ch.part, ch.summary
                )
                .to_lowercase();
                (ch.id.clone(), haystack)
            })
            .collect(),
    );
    let point_index: Arc<BTreeMap<String, (String, String, Option<String>)>> = Arc::new(
        catalog
            .grammar_points
            .iter()
            .map(|pt| {
                let (clean_pat, qual) = format_display_pattern(&pt.pattern);
                let haystack = format!(
                    "{} {} {} {} {} {}",
                    clean_pat,
                    qual.as_deref().unwrap_or(""),
                    pt.pattern,
                    pt.meaning,
                    pt.romaji,
                    pt.reading.as_deref().unwrap_or(""),
                )
                .to_lowercase();
                (pt.id.clone(), (haystack, clean_pat, qual))
            })
            .collect(),
    );

    let path_items = vec![
        PickerItem::new("sakubi", "Sakubi"),
        PickerItem::new("n5", "N5"),
        PickerItem::new("n4", "N4"),
        PickerItem::new("n3", "N3"),
        PickerItem::new("n2", "N2"),
        PickerItem::new("n1", "N1"),
    ];

    let is_sakubi = Signal::derive(move || prefs.with(|p| p.path == GrammarPath::Sakubi));

    view! {
        <div class="ak-stack grammar-list-view">
            <div class="grammar-toolbar">
                <SegmentedPicker
                    name="grammar-path"
                    label="Grammar path"
                    size=ButtonSize::Small
                    items=path_items
                    selected=Signal::derive(move || prefs.with(|p| p.path.key().to_owned()))
                    on_change=Callback::new(move |key: String| {
                        let mut next = prefs.get_untracked();
                        next.path = GrammarPath::from_key(&key);
                        status_filter.set(StatusFilter::All);
                        on_prefs.run(next);
                    })
                />
                <div class="ak-cluster grammar-toolbar-actions">
                    <Button
                        size=ButtonSize::Small
                        variant=ButtonVariant::Ghost
                        class="kana-quiet"
                        on_press=Callback::new(move |_| on_practice.run(()))
                    >
                        "Practice"
                    </Button>
                    <Button
                        size=ButtonSize::Small
                        variant=ButtonVariant::Ghost
                        class="kana-quiet"
                        pressed=show_options
                        on_press=Callback::new(move |_| show_options.update(|o| *o = !*o))
                    >
                        "Options"
                    </Button>
                </div>
            </div>

            <div class="grammar-filter-bar">
                <input
                    class="ak-input grammar-search"
                    type="search"
                    aria-label="Search grammar"
                    placeholder="Filter"
                    prop:value=move || search_query.get()
                    on:input=move |ev| search_query.set(event_target_value(&ev))
                />
                <div class="ak-cluster grammar-filter-controls">
                    <Show when=move || !is_sakubi.get()>
                        <Checkbox
                            label="Seen in anime"
                            checked=seen_only
                            on_change=Callback::new(move |checked| seen_only.set(checked))
                        />
                    </Show>
                    {move || {
                        let items = if is_sakubi.get() {
                            vec![
                                PickerItem::new("all", "All"),
                                PickerItem::new("new", "New"),
                                PickerItem::new("in_progress", "Reading"),
                                PickerItem::new("done", "Done"),
                            ]
                        } else {
                            vec![
                                PickerItem::new("all", "All"),
                                PickerItem::new("new", "New"),
                                PickerItem::new("in_progress", "Learning"),
                                PickerItem::new("done", "Known"),
                            ]
                        };
                        view! {
                            <SegmentedPicker
                                name="grammar-status-filter"
                                label="Status filter"
                                size=ButtonSize::Small
                                items=items
                                selected=Signal::derive(move || status_filter.get().key().to_owned())
                                on_change=Callback::new(move |key: String| {
                                    status_filter.set(StatusFilter::from_key(&key));
                                })
                            />
                        }
                    }}
                </div>
            </div>

            <Reveal open=show_options>
                <div class="ak-cluster grammar-options-bar">
                    <SegmentedPicker
                        name="grammar-practice-mode"
                        label="Practice"
                        show_label=true
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("immersion", "Reading"),
                            PickerItem::new("fill", "Fill"),
                            PickerItem::new("pairs", "Pairs"),
                        ]
                        selected=Signal::derive(move || prefs.with(|p| p.practice_mode.key().to_owned()))
                        on_change=Callback::new(move |key: String| {
                            let mut next = prefs.get_untracked();
                            next.practice_mode = PracticeMode::from_key(&key);
                            on_prefs.run(next);
                        })
                    />
                    <SegmentedPicker
                        name="grammar-answer-mode"
                        label="Fill input"
                        show_label=true
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("typing", "Typing"),
                            PickerItem::new("choice", "Choice"),
                        ]
                        selected=Signal::derive(move || prefs.with(|p| p.answer_mode.key().to_owned()))
                        on_change=Callback::new(move |key: String| {
                            let mut next = prefs.get_untracked();
                            next.answer_mode = AnswerMode::from_key(&key);
                            on_prefs.run(next);
                        })
                    />
                    <Show when=move || !is_sakubi.get()>
                        <SegmentedPicker
                            name="grammar-sort"
                            label="Sort"
                            show_label=true
                            size=ButtonSize::Small
                            items=vec![
                                PickerItem::new("default", "Default"),
                                PickerItem::new("most_seen", "Most seen"),
                            ]
                            selected=Signal::derive(move || prefs.with(|p| p.sort.key().to_owned()))
                            on_change=Callback::new(move |key: String| {
                                let mut next = prefs.get_untracked();
                                next.sort = GrammarSort::from_key(&key);
                                on_prefs.run(next);
                            })
                        />
                        <SegmentedPicker
                            name="grammar-register"
                            label="Register"
                            show_label=true
                            size=ButtonSize::Small
                            items=vec![
                                PickerItem::new("all", "All"),
                                PickerItem::new("spoken", "Spoken"),
                                PickerItem::new("written", "Written"),
                                PickerItem::new("formal", "Formal"),
                            ]
                            selected=Signal::derive(move || register_filter.get().key().to_owned())
                            on_change=Callback::new(move |key: String| {
                                register_filter.set(RegisterFilter::from_key(&key));
                            })
                        />
                    </Show>
                    <Checkbox
                        label="Show furigana"
                        checked=Signal::derive(move || prefs.with(|p| p.show_furigana))
                        on_change=Callback::new(move |checked| {
                            let mut next = prefs.get_untracked();
                            next.show_furigana = checked;
                            on_prefs.run(next);
                        })
                    />
                    <Show when=move || !is_sakubi.get()>
                        <Button
                            size=ButtonSize::Small
                            variant=ButtonVariant::Ghost
                            class="kana-quiet"
                            on_press=Callback::new(move |_| {
                                if let Some(level) = prefs.with_untracked(|p| p.path.level()) {
                                    on_mark_level_known.run(level);
                                }
                            })
                        >
                            "Mark level known"
                        </Button>
                    </Show>
                </div>
            </Reveal>

            {move || {
                let path = prefs.with(|p| p.path);
                let query = search_query.get().trim().to_lowercase();
                let filter = status_filter.get();
                let order = list_order.get();

                if path == GrammarPath::Sakubi {
                    let mut chapters: Vec<&SakubiChapter> = cat_for_list
                        .chapters
                        .iter()
                        .filter(|ch| {
                            let st = saved.with(|s| s.trainer.chapter_status(&ch.id));
                            let status_ok = match filter {
                                StatusFilter::All => true,
                                StatusFilter::New => st == ChapterStatus::New,
                                StatusFilter::InProgress => st == ChapterStatus::Reading,
                                StatusFilter::Done => st == ChapterStatus::Done,
                            };
                            if !status_ok {
                                return false;
                            }
                            if query.is_empty() {
                                return true;
                            }
                            chapter_haystacks
                                .get(&ch.id)
                                .is_some_and(|hay| hay.contains(&query))
                        })
                        .collect();

                    saved.with(|s| order_chapters(&mut chapters, &s.trainer, order));

                    if chapters.is_empty() {
                        return view! { <EmptyState title="No matching chapters" /> }.into_any();
                    }

                    let divider_idx = if order != GrammarListOrder::Original
                        && filter == StatusFilter::All
                    {
                        saved.with(|s| {
                            let first_done = chapters
                                .iter()
                                .position(|ch| s.trainer.chapter_status(&ch.id) == ChapterStatus::Done);
                            first_done.filter(|&i| i > 0)
                        })
                    } else {
                        None
                    };

                    let rows = chapters
                        .into_iter()
                        .enumerate()
                        .map(|(idx, ch)| {
                            let id = ch.id.clone();
                            let cid = id.clone();
                            let number = ch.number;
                            let title = ch.title.clone();
                            let summary = ch.summary.clone();
                            let show_divider = divider_idx == Some(idx);
                            let st = saved.with(|s| s.trainer.chapter_status(&ch.id));
                            let is_done = st == ChapterStatus::Done;
                            view! {
                                {show_divider.then(|| view! {
                                    <li class="grammar-list-divider" role="presentation" aria-hidden="true">
                                        <span>"Done"</span>
                                    </li>
                                })}
                                <li
                                    class="grammar-row"
                                    class:is-completed=is_done
                                >
                                    <button
                                        type="button"
                                        class="grammar-row-button"
                                        on:click=move |_| on_open_chapter.run(id.clone())
                                    >
                                        <span class="grammar-row-index">{format!("{number:02}")}</span>
                                        <span class="grammar-row-main">
                                            <span class="grammar-row-title">{title}</span>
                                            <span class="grammar-row-meaning">{summary}</span>
                                        </span>
                                    </button>
                                    <button
                                        type="button"
                                        class="grammar-status-btn"
                                        data-status=st.key()
                                        aria-label=format!("Cycle status (currently {})", st.label())
                                        on:click=move |ev: web_sys::MouseEvent| {
                                            ev.stop_propagation();
                                            let y = current_scroll_y();
                                            on_chapter_status.run((cid.clone(), st.next()));
                                            restore_scroll_y(y);
                                        }
                                    >
                                        {st.label()}
                                    </button>
                                </li>
                            }
                        })
                        .collect_view();

                    view! { <ol class="grammar-list">{rows}</ol> }.into_any()
                } else {
                    let level = path.level().unwrap_or(GrammarLevel::N5);
                    let only_seen = seen_only.get();
                    let sort_mode = prefs.with(|p| p.sort);
                    let reg_filter = register_filter.get();
                    let counts_map = seen_counts.get();
                    let show_level_tag = !query.is_empty();
                    let show_hit_counts = only_seen || sort_mode == GrammarSort::MostSeen;

                    if (only_seen || sort_mode == GrammarSort::MostSeen) && counts_map.is_none() {
                        return view! { <p class="grammar-muted">"Checking watched subtitles…"</p> }.into_any();
                    }

                    let mut points: Vec<&GrammarPoint> = cat_for_list
                        .grammar_points
                        .iter()
                        .filter(|pt| {
                            if query.is_empty() && pt.level != level {
                                return false;
                            }
                            if !reg_filter.matches(pt.register) {
                                return false;
                            }
                            if only_seen {
                                let count = counts_map
                                    .as_ref()
                                    .and_then(|m| m.get(&pt.id))
                                    .copied()
                                    .unwrap_or(0);
                                if count == 0 {
                                    return false;
                                }
                            }
                            let st = saved.with(|s| s.trainer.point_status(&pt.id));
                            let status_ok = match filter {
                                StatusFilter::All => true,
                                StatusFilter::New => st == GrammarStatus::New,
                                StatusFilter::InProgress => st == GrammarStatus::Learning,
                                StatusFilter::Done => st == GrammarStatus::Known,
                            };
                            if !status_ok {
                                return false;
                            }
                            if query.is_empty() {
                                return true;
                            }
                            point_index
                                .get(&pt.id)
                                .is_some_and(|(hay, _, _)| hay.contains(&query))
                        })
                        .collect();

                    saved.with(|s| {
                        order_grammar_points(
                            &mut points,
                            &s.trainer,
                            sort_mode,
                            counts_map.as_ref(),
                            order,
                        )
                    });

                    if points.is_empty() {
                        return view! { <EmptyState title="No matching grammar" /> }.into_any();
                    }

                    let divider_idx = if order != GrammarListOrder::Original
                        && filter == StatusFilter::All
                    {
                        saved.with(|s| {
                            let first_known = points
                                .iter()
                                .position(|pt| s.trainer.point_status(&pt.id) == GrammarStatus::Known);
                            first_known.filter(|&i| i > 0)
                        })
                    } else {
                        None
                    };

                    let rows = points
                        .into_iter()
                        .enumerate()
                        .map(|(idx, pt)| {
                            let id = pt.id.clone();
                            let pid = id.clone();
                            let (display_pat, qualifier) = point_index
                                .get(&pt.id)
                                .map(|(_, p, q)| (p.clone(), q.clone()))
                                .unwrap_or_else(|| format_display_pattern(&pt.pattern));
                            let meaning = pt.meaning.clone();
                            let level_str = pt.level.as_str();
                            let hit_count = counts_map
                                .as_ref()
                                .and_then(|m| m.get(&pt.id))
                                .copied()
                                .unwrap_or(0);
                            let show_divider = divider_idx == Some(idx);
                            let st = saved.with(|s| s.trainer.point_status(&pt.id));
                            let is_known = st == GrammarStatus::Known;
                            view! {
                                {show_divider.then(|| view! {
                                    <li class="grammar-list-divider" role="presentation" aria-hidden="true">
                                        <span>"Known"</span>
                                    </li>
                                })}
                                <li
                                    class="grammar-row"
                                    class:is-completed=is_known
                                >
                                    <button
                                        type="button"
                                        class="grammar-row-button"
                                        on:click=move |_| on_open_point.run(id.clone())
                                    >
                                        <span class="grammar-row-pattern">
                                            <span lang="ja">{display_pat}</span>
                                            {qualifier.map(|q| view! {
                                                <span class="grammar-pattern-qualifier">{q}</span>
                                            })}
                                        </span>
                                        <span class="grammar-row-meaning">{meaning}</span>
                                    </button>
                                    <span class="grammar-row-meta">
                                        {(show_hit_counts && hit_count > 0).then(|| view! {
                                            <span class="grammar-hit-count">{format!("{hit_count}×")}</span>
                                        })}
                                        {show_level_tag.then(|| view! {
                                            <span class="grammar-row-level">{level_str}</span>
                                        })}
                                        <button
                                            type="button"
                                            class="grammar-status-btn"
                                            data-status=st.key()
                                            aria-label=format!("Cycle status (currently {})", st.label())
                                            on:click=move |ev: web_sys::MouseEvent| {
                                                ev.stop_propagation();
                                                let y = current_scroll_y();
                                                on_point_status.run((pid.clone(), st.next()));
                                                restore_scroll_y(y);
                                            }
                                        >
                                            {st.label()}
                                        </button>
                                    </span>
                                </li>
                            }
                        })
                        .collect_view();

                    view! { <ol class="grammar-list">{rows}</ol> }.into_any()
                }
            }}

            <footer class="grammar-attribution">
                <Link href=cat_for_footer.sources.sakubi.url.clone()>"Sakubi"</Link>
                <span>" (CC0 1.0) · "</span>
                <Link href=cat_for_footer.sources.openjlpt.url.clone()>"OpenJLPT"</Link>
                <span>" (CC BY-SA 4.0)"</span>
            </footer>
        </div>
    }
}

#[component]
fn ChapterReadingPage(
    catalog: Arc<GrammarCatalog>,
    chapter_id: String,
    saved: RwSignal<SavedGrammarTrainer>,
    on_back: Callback<()>,
    on_status: Callback<(String, ChapterStatus)>,
    on_point_status: Callback<(String, GrammarStatus)>,
    on_open_chapter: Callback<String>,
    on_open_point: Callback<String>,
) -> impl IntoView {
    let idx = catalog.chapters.iter().position(|c| c.id == chapter_id);
    let Some(index) = idx else {
        return view! {
            <div class="ak-stack grammar-reading">
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_back.run(()))>"← Back"</Button>
                <EmptyState title="Chapter not found" />
            </div>
        }.into_any();
    };

    let chapter = catalog.chapters[index].clone();
    let prev_id = index.checked_sub(1).map(|i| catalog.chapters[i].id.clone());
    let next_id = catalog.chapters.get(index + 1).map(|c| c.id.clone());
    let related_points: Vec<GrammarPoint> = chapter
        .related_grammar_ids
        .iter()
        .filter_map(|rid| catalog.grammar_points.iter().find(|p| &p.id == rid).cloned())
        .collect();

    let id_for_status = chapter.id.clone();
    let id_for_change = chapter.id.clone();

    view! {
        <article class="ak-stack grammar-reading">
            <div class="grammar-page-bar">
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_back.run(()))>
                    "← Back"
                </Button>
                <SegmentedPicker
                    name="chapter-status"
                    label="Chapter status"
                    size=ButtonSize::Small
                    items=vec![
                        PickerItem::new("new", "New"),
                        PickerItem::new("reading", "Reading"),
                        PickerItem::new("done", "Done"),
                    ]
                    selected=Signal::derive(move || {
                        saved.with(|s| s.trainer.chapter_status(&id_for_status).key().to_owned())
                    })
                    on_change=Callback::new(move |key: String| {
                        on_status.run((id_for_change.clone(), ChapterStatus::from_key(&key)));
                    })
                />
            </div>

            <header class="ak-stack grammar-page-header">
                <span class="grammar-kicker">{format!("Lesson {} · {}", chapter.number, chapter.part)}</span>
                <h2 class="grammar-page-title">{chapter.title}</h2>
            </header>

            <div class="grammar-prose" lang="en">
                <Markdown source=chapter.body_markdown />
            </div>

            {(!related_points.is_empty()).then(|| view! {
                <div class="ak-stack grammar-section">
                    <h3 class="grammar-section-title">"Related grammar"</h3>
                    <ul class="grammar-compare-list">
                        {related_points.into_iter().map(|pt| {
                            let id = pt.id.clone();
                            let id_status = id.clone();
                            let id_cycle = id.clone();
                            let (pat, qual) = format_display_pattern(&pt.pattern);
                            let level_str = pt.level.as_str();
                            view! {
                                <li class="grammar-row">
                                    <button
                                        type="button"
                                        class="grammar-compare-button"
                                        on:click=move |_| on_open_point.run(id.clone())
                                    >
                                        <span class="grammar-compare-pattern">
                                            <span lang="ja">{pat}</span>
                                            {qual.map(|q| view! { <span class="grammar-pattern-qualifier">{q}</span> })}
                                        </span>
                                        <span class="grammar-compare-meaning">{pt.meaning}</span>
                                        <span class="grammar-row-level">{level_str}</span>
                                    </button>
                                    {move || {
                                        let st = saved.with(|s| s.trainer.point_status(&id_status));
                                        let pid = id_cycle.clone();
                                        view! {
                                            <button
                                                type="button"
                                                class="grammar-status-btn"
                                                data-status=st.key()
                                                aria-label=format!("Cycle status (currently {})", st.label())
                                                on:click=move |ev: web_sys::MouseEvent| {
                                                    ev.stop_propagation();
                                                    on_point_status.run((pid.clone(), st.next()));
                                                }
                                            >
                                                {st.label()}
                                            </button>
                                        }
                                    }}
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </div>
            })}

            <nav class="grammar-pager" aria-label="Chapter navigation">
                {match prev_id {
                    Some(pid) => view! {
                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_open_chapter.run(pid.clone()))>
                            "← Previous"
                        </Button>
                    }.into_any(),
                    None => view! { <span /> }.into_any(),
                }}
                {match next_id {
                    Some(nid) => view! {
                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_open_chapter.run(nid.clone()))>
                            "Next →"
                        </Button>
                    }.into_any(),
                    None => view! { <span /> }.into_any(),
                }}
            </nav>
        </article>
    }
    .into_any()
}

#[component]
fn GrammarPointPage(
    catalog: Arc<GrammarCatalog>,
    point_id: String,
    saved: RwSignal<SavedGrammarTrainer>,
    prefs: Memo<GrammarPreferences>,
    on_back: Callback<()>,
    on_status: Callback<(String, GrammarStatus)>,
    on_note: Callback<(String, String)>,
    on_open_chapter: Callback<String>,
    on_open_point: Callback<String>,
    on_open_example: Callback<AnimeGrammarExample>,
) -> impl IntoView {
    let Some(point) = catalog
        .grammar_points
        .iter()
        .find(|p| p.id == point_id)
        .cloned()
    else {
        return view! {
            <div class="ak-stack grammar-reading">
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_back.run(()))>"← Back"</Button>
                <EmptyState title="Grammar point not found" />
            </div>
        }.into_any();
    };

    let same_level: Vec<&GrammarPoint> = catalog
        .grammar_points
        .iter()
        .filter(|p| p.level == point.level)
        .collect();
    let pos = same_level.iter().position(|p| p.id == point.id).unwrap_or(0);
    let prev_id = pos.checked_sub(1).map(|i| same_level[i].id.clone());
    let next_id = same_level.get(pos + 1).map(|p| p.id.clone());

    let related: Vec<GrammarPoint> = point
        .related_ids
        .iter()
        .filter_map(|rid| catalog.grammar_points.iter().find(|p| &p.id == rid).cloned())
        .collect();

    let sakubi_link = point.sakubi_chapter_id.as_deref().and_then(|cid| {
        catalog
            .chapters
            .iter()
            .find(|c| c.id == cid)
            .map(|c| (c.id.clone(), c.title.clone()))
    });
    let lookup_term = format_display_pattern(&point.pattern)
        .0
        .split('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    let encoded_term = urlencoding::encode(&lookup_term).into_owned();
    let bunpro_url = format!("https://bunpro.jp/search?query={encoded_term}");
    let massif_url = format!("https://massif.la/ja/search?q={encoded_term}");
    let jisho_url = format!("https://jisho.org/search/{encoded_term}");

    let anime_examples = RwSignal::new(None::<Result<Vec<AnimeGrammarExample>, String>>);
    let fetch_id = point.id.clone();
    Effect::new(move |_| {
        let id = fetch_id.clone();
        anime_examples.set(None);
        leptos::task::spawn_local(async move {
            let result = api::fetch_grammar_examples(&id).await;
            let _ = anime_examples.try_set(Some(result));
        });
    });

    let id_for_status = point.id.clone();
    let id_for_change = point.id.clone();
    let id_for_note = point.id.clone();
    let initial_note = saved.with_untracked(|s| {
        s.trainer
            .points
            .get(&point.id)
            .map(|st| st.note.clone())
            .unwrap_or_default()
    });
    let note_draft = RwSignal::new(initial_note);

    view! {
        <article class="ak-stack grammar-reading">
            <div class="grammar-page-bar">
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_back.run(()))>
                    "← Back"
                </Button>
                <div class="ak-cluster">
                    <Badge tone=Tone::Neutral>{point.level.as_str()}</Badge>
                    {(point.register != GrammarRegister::Neutral).then(|| view! {
                        <span class="grammar-register-tag">{point.register.label()}</span>
                    })}
                    <SegmentedPicker
                        name="point-status"
                        label="Grammar status"
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("new", "New"),
                            PickerItem::new("learning", "Learning"),
                            PickerItem::new("known", "Known"),
                        ]
                        selected=Signal::derive(move || {
                            saved.with(|s| s.trainer.point_status(&id_for_status).key().to_owned())
                        })
                        on_change=Callback::new(move |key: String| {
                            on_status.run((id_for_change.clone(), GrammarStatus::from_key(&key)));
                        })
                    />
                </div>
            </div>

            <header class="ak-stack grammar-page-header">
                <div class="ak-cluster grammar-heading-row">
                    {
                        let (display_pat, qualifier) = format_display_pattern(&point.pattern);
                        view! {
                            <h2 class="grammar-page-title">
                                <span lang="ja">{display_pat}</span>
                                {qualifier.map(|q| view! {
                                    <span class="grammar-pattern-qualifier grammar-pattern-qualifier-lg">{q}</span>
                                })}
                            </h2>
                        }
                    }
                    {point.reading.clone().map(|r| view! {
                        <span class="grammar-reading-sub" lang="ja">{format_display_pattern(&r).0}</span>
                    })}
                </div>
                <p class="grammar-meaning-lead">{point.meaning.clone()}</p>
            </header>

            {(!point.formation.is_empty()).then(|| view! {
                <div class="ak-stack grammar-section">
                    <h3 class="grammar-section-title">"Formation"</h3>
                    <div class="grammar-formation">{point.formation.clone()}</div>
                </div>
            })}

            {(!point.notes.is_empty()).then(|| view! {
                <div class="ak-stack grammar-section">
                    <h3 class="grammar-section-title">"Notes"</h3>
                    <p class="grammar-notes-text">{point.notes.clone()}</p>
                </div>
            })}

            {(!related.is_empty()).then(|| view! {
                <div class="ak-stack grammar-section">
                    <h3 class="grammar-section-title">"Compare"</h3>
                    <ul class="grammar-compare-list">
                        {related.into_iter().map(|rel| {
                            let id = rel.id.clone();
                            let (pat, qual) = format_display_pattern(&rel.pattern);
                            view! {
                                <li class="grammar-compare-item">
                                    <button
                                        type="button"
                                        class="grammar-compare-button"
                                        on:click=move |_| on_open_point.run(id.clone())
                                    >
                                        <span class="grammar-compare-pattern">
                                            <span lang="ja">{pat}</span>
                                            {qual.map(|q| view! { <span class="grammar-pattern-qualifier">{q}</span> })}
                                        </span>
                                        <span class="grammar-compare-meaning">{rel.meaning}</span>
                                        <span class="grammar-row-level">{rel.level.as_str()}</span>
                                    </button>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </div>
            })}

            {(!point.examples.is_empty()).then(|| view! {
                <div class="ak-stack grammar-section">
                    <h3 class="grammar-section-title">"Examples"</h3>
                    <ul class="grammar-examples">
                        {point.examples.into_iter().map(|ex| {
                            let ja = ex.ja;
                            let furi = ex.furigana;
                            let en = ex.en;
                            view! {
                                <li class="grammar-example-item">
                                    <p class="grammar-example-ja" lang="ja">
                                        {move || render_japanese_text(&ja, furi.as_deref(), prefs.with(|p| p.show_furigana))}
                                    </p>
                                    <p class="grammar-example-en">{en}</p>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </div>
            })}

            <div class="ak-stack grammar-section">
                <h3 class="grammar-section-title">"Seen in your anime"</h3>
                {move || match anime_examples.get() {
                    None => view! { <p class="grammar-muted">"Searching subtitles…"</p> }.into_any(),
                    Some(Err(_)) => view! { <p class="grammar-muted">"Could not search subtitles."</p> }.into_any(),
                    Some(Ok(items)) if items.is_empty() => view! {
                        <p class="grammar-muted">"No watched subtitle matches yet."</p>
                    }.into_any(),
                    Some(Ok(items)) => {
                        let playing_key = RwSignal::new(None::<String>);
                        let audio_el = StoredValue::new_local(None::<web_sys::HtmlAudioElement>);
                        view! {
                            <ul class="grammar-anime-list">
                                {items.into_iter().enumerate().map(|(idx, ex)| {
                                    let click_ex = ex.clone();
                                    let time_str = format_duration_sec(ex.timestamp_ms as f64 / 1000.0);
                                    let expanded = RwSignal::new(false);
                                    let has_context = ex.prev_sentence.is_some() || ex.next_sentence.is_some();
                                    let prev_line = ex.prev_sentence.clone();
                                    let next_line = ex.next_sentence.clone();
                                    let audio_available = ex.audio_available;
                                    let audio_url = format!(
                                        "/api/study/grammar/audio?info_hash={}&file_id={}&start_ms={}&end_ms={}",
                                        urlencoding::encode(&ex.info_hash),
                                        ex.file_id,
                                        ex.timestamp_ms,
                                        ex.end_ms.max(ex.timestamp_ms + 500)
                                    );
                                    let row_key = format!("ex-{idx}");
                                    let row_key_play = row_key.clone();
                                    let row_key_state = row_key.clone();
                                    view! {
                                        <li class="grammar-anime-item">
                                            <div class="grammar-anime-row">
                                                <div class="grammar-anime-body">
                                                    <Show when=move || expanded.get()>
                                                        {prev_line.clone().map(|line| view! {
                                                            <p class="grammar-anime-context" lang="ja">{line}</p>
                                                        })}
                                                    </Show>
                                                    <p class="grammar-anime-sentence" lang="ja">
                                                        {render_highlighted_sentence(&ex.sentence, ex.match_start, ex.match_end)}
                                                    </p>
                                                    <Show when=move || expanded.get()>
                                                        {next_line.clone().map(|line| view! {
                                                            <p class="grammar-anime-context" lang="ja">{line}</p>
                                                        })}
                                                    </Show>
                                                    <div class="ak-cluster grammar-anime-footer">
                                                        <button
                                                            type="button"
                                                            class="grammar-episode-link grammar-anime-jump"
                                                            on:click=move |_| on_open_example.run(click_ex.clone())
                                                        >
                                                            <span>{ex.anime_title}</span>
                                                            <span>" · "</span>
                                                            <span>{ex.episode_label}</span>
                                                            <span>" · "</span>
                                                            <span class="grammar-tabular">{time_str}</span>
                                                            <span class="grammar-episode-arrow" aria-hidden="true">" ↗"</span>
                                                        </button>
                                                        {has_context.then(|| view! {
                                                            <button
                                                                type="button"
                                                                class="grammar-context-btn"
                                                                aria-expanded=move || if expanded.get() { "true" } else { "false" }
                                                                on:click=move |_| expanded.update(|v| *v = !*v)
                                                            >
                                                                {move || if expanded.get() { "Hide context" } else { "Context" }}
                                                            </button>
                                                        })}
                                                    </div>
                                                </div>
                                                {audio_available.then(|| {
                                                    let url = audio_url.clone();
                                                    let key_click = row_key_play.clone();
                                                    let key_label = row_key_state.clone();
                                                    view! {
                                                        <button
                                                            type="button"
                                                            class="grammar-audio-btn"
                                                            aria-label="Play clip"
                                                            on:click=move |_| {
                                                                let is_same = playing_key.with_untracked(|k| k.as_deref() == Some(key_click.as_str()));
                                                                audio_el.update_value(|slot| {
                                                                    if let Some(prev) = slot.take() {
                                                                        let _ = prev.pause();
                                                                    }
                                                                });
                                                                if is_same {
                                                                    playing_key.set(None);
                                                                    return;
                                                                }
                                                                if let Ok(audio) = web_sys::HtmlAudioElement::new_with_src(&url) {
                                                                    let done_key = key_click.clone();
                                                                    let on_end = Closure::<dyn FnMut()>::new(move || {
                                                                        if playing_key.try_with_untracked(|k| k.as_deref() == Some(done_key.as_str())) == Some(true) {
                                                                            let _ = playing_key.try_set(None);
                                                                        }
                                                                    });
                                                                    audio.set_onended(Some(on_end.as_ref().unchecked_ref()));
                                                                    audio.set_onerror(Some(on_end.as_ref().unchecked_ref()));
                                                                    on_end.forget();
                                                                    let _ = audio.play();
                                                                    audio_el.set_value(Some(audio));
                                                                    playing_key.set(Some(key_click.clone()));
                                                                }
                                                            }
                                                        >
                                                            {move || if playing_key.with(|k| k.as_deref() == Some(key_label.as_str())) { "■" } else { "▶" }}
                                                        </button>
                                                    }
                                                })}
                                            </div>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }
                }}
            </div>

            <div class="ak-stack grammar-section">
                <h3 class="grammar-section-title">"Read more"</h3>
                <div class="grammar-read-more">
                    {sakubi_link.map(|(cid, title)| view! {
                        <button
                            type="button"
                            class="grammar-inline-link"
                            on:click=move |_| on_open_chapter.run(cid.clone())
                        >
                            {format!("Sakubi: {title}")}
                        </button>
                        <span class="grammar-read-sep" aria-hidden="true">"·"</span>
                    })}
                    <a class="grammar-inline-link" href=bunpro_url target="_blank" rel="noopener noreferrer">"Bunpro ↗"</a>
                    <span class="grammar-read-sep" aria-hidden="true">"·"</span>
                    <a class="grammar-inline-link" href=massif_url target="_blank" rel="noopener noreferrer">"Massif ↗"</a>
                    <span class="grammar-read-sep" aria-hidden="true">"·"</span>
                    <a class="grammar-inline-link" href=jisho_url target="_blank" rel="noopener noreferrer">"Jisho ↗"</a>
                </div>
            </div>

            <div class="ak-stack grammar-section">
                <label class="grammar-section-title" for="grammar-personal-note">"Your note"</label>
                <textarea
                    id="grammar-personal-note"
                    class="ak-input grammar-note-input"
                    rows="1"
                    prop:value=move || note_draft.get()
                    on:input=move |ev| note_draft.set(event_target_value(&ev))
                    on:blur=move |_| on_note.run((id_for_note.clone(), note_draft.get_untracked()))
                />
            </div>

            <nav class="grammar-pager" aria-label="Grammar navigation">
                {match prev_id {
                    Some(pid) => view! {
                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_open_point.run(pid.clone()))>
                            "← Previous"
                        </Button>
                    }.into_any(),
                    None => view! { <span /> }.into_any(),
                }}
                {match next_id {
                    Some(nid) => view! {
                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_open_point.run(nid.clone()))>
                            "Next →"
                        </Button>
                    }.into_any(),
                    None => view! { <span /> }.into_any(),
                }}
            </nav>
        </article>
    }
    .into_any()
}
