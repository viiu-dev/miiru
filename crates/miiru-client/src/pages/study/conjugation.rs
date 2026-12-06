use std::collections::{BTreeMap, HashSet};

use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, EmptyState, LoadingSpinner, Notice, PickerItem,
    Reveal, SegmentedPicker, Tone,
};
use leptos::{html, prelude::*};
use miiru_shared::conjugation::{
    CORE_WORDS, ConjugationCard, ConjugationDeck, ConjugationForm, ConjugationPoolResponse,
    ConjugationPreferences, ConjugationSource, ConjugationWord, CoreEntry, GrammarRef,
    SavedConjugationTrainer, reference_for,
};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::{api, pitch::PitchTag};

use super::StudySync;

#[derive(Default, Clone, Copy)]
struct Session {
    attempts: u64,
    correct: u64,
    streak: u64,
    best: u64,
}

#[derive(Clone)]
struct Prompt {
    card: ConjugationCard,
    sequence: u64,
}

fn now() -> f64 {
    window()
        .performance()
        .map_or_else(js_sys::Date::now, |p| p.now())
}

fn media_matches(query: &str) -> bool {
    window()
        .match_media(query)
        .ok()
        .flatten()
        .is_some_and(|m| m.matches())
}

fn shake(input: &HtmlInputElement) {
    if media_matches("(prefers-reduced-motion: reduce)") {
        return;
    }
    let frames = js_sys::JSON::parse(
        r#"[{"transform":"translateX(0)"},{"transform":"translateX(-6px)"},{"transform":"translateX(6px)"},{"transform":"translateX(-3px)"},{"transform":"translateX(3px)"},{"transform":"translateX(0)"}]"#,
    ).ok();
    if let Some(frames) = frames
        && let Ok(animate) = js_sys::Reflect::get(input.as_ref(), &"animate".into())
        && let Ok(animate) = animate.dyn_into::<js_sys::Function>()
    {
        let _ = animate.call2(input.as_ref(), &frames, &260.into());
    }
}

fn random_index(len: usize) -> usize {
    if len == 0 {
        0
    } else {
        (js_sys::Math::random() * len as f64) as usize
    }
}

fn resolve_active_words(
    source: ConjugationSource,
    pool: &ConjugationPoolResponse,
) -> Vec<ConjugationWord> {
    let core = || CORE_WORDS.iter().map(CoreEntry::to_word).collect::<Vec<_>>();
    match source {
        ConjugationSource::Core => core(),
        ConjugationSource::Mined => {
            if pool.mined_words.is_empty() {
                core()
            } else {
                pool.mined_words.clone()
            }
        }
        ConjugationSource::Anki => {
            if pool.anki_words.is_empty() {
                core()
            } else {
                pool.anki_words.clone()
            }
        }
        ConjugationSource::Combined => {
            let mut out = Vec::new();
            let mut seen = HashSet::<String>::new();
            for w in pool
                .mined_words
                .iter()
                .chain(pool.anki_words.iter())
                .cloned()
                .chain(core())
            {
                if seen.insert(w.kanji.clone()) {
                    out.push(w);
                }
            }
            out
        }
    }
}

#[component]
pub(super) fn ConjugationTrainerView(
    active: Signal<bool>,
    #[prop(into)] show_pitch_accent: Signal<bool>,
) -> impl IntoView {
    let sync = expect_context::<StudySync>();
    let saved = RwSignal::new(SavedConjugationTrainer::default());
    let pitch_cache = RwSignal::new(BTreeMap::<String, Option<miiru_shared::pitch::PitchEntry>>::new());
    let pool = RwSignal::new(ConjugationPoolResponse {
        core_count: CORE_WORDS.len(),
        ..Default::default()
    });
    let prefs = Memo::new(move |_| saved.with(|s| s.trainer.preferences.clone()));
    let loaded = RwSignal::new(false);
    let show_spinner = RwSignal::new(false);
    let dirty = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let anki_syncing = RwSignal::new(false);
    let anki_msg = RwSignal::new(None::<String>);
    let load_request = RwSignal::new(0_u64);
    let load_generation = StoredValue::new(0_u64);
    let last_loaded = StoredValue::new(None::<(u64, u64)>);
    let session = RwSignal::new(Session::default());
    let streaks = StoredValue::new(BTreeMap::<String, u64>::new());
    let deck = StoredValue::new(ConjugationDeck::default());
    let prompt = RwSignal::new(None::<Prompt>);
    let sequence = StoredValue::new(0_u64);
    let started = StoredValue::new(0.0);
    let hint = RwSignal::new(false);
    let missed_current = RwSignal::new(None::<String>);
    let answer = NodeRef::<html::Input>::new();
    let show_options = RwSignal::new(false);

    let focus = move || {
        if active.get_untracked()
            && media_matches("(pointer: fine)")
            && let Some(input) = answer.get_untracked()
        {
            let _ = input.focus();
        }
    };

    let next = move || {
        let card = saved.with_untracked(|s| {
            deck.try_update_value(|d| d.draw(&s.trainer, random_index))
                .flatten()
        });
        sequence.update_value(|id| *id += 1);
        prompt.set(card.map(|card| Prompt {
            card,
            sequence: sequence.get_value(),
        }));
        started.set_value(now());
        hint.set(false);
        missed_current.set(None);
        if let Some(input) = answer.get_untracked() {
            input.set_value("");
        }
    };

    let restart = move || {
        let p = prefs.get_untracked();
        let words = pool.with_untracked(|pl| resolve_active_words(p.source, pl));
        deck.set_value(ConjugationDeck::new(&words, &p));
        missed_current.set(None);
        next();
    };

    Effect::new(move |_| {
        let restored = sync.restored.get();
        let req = load_request.get();
        if !active.get() || sync.restoring.get() || sync.saving.get_untracked() {
            return;
        }
        if loaded.get_untracked() && last_loaded.get_value() == Some((restored, req)) {
            return;
        }
        error.set(None);
        show_spinner.set(false);
        load_generation.update_value(|g| *g += 1);
        let generation = load_generation.get_value();
        let already_loaded = loaded.get_untracked();
        if !already_loaded {
            leptos::task::spawn_local(async move {
                gloo_timers::future::TimeoutFuture::new(180).await;
                if load_generation.try_get_value() == Some(generation)
                    && loaded.try_get_untracked() == Some(false)
                {
                    show_spinner.try_set(true);
                }
            });
        }
        leptos::task::spawn_local(async move {
            let state_res = api::fetch_conjugation_trainer().await;
            let pool_res = api::fetch_conjugation_pool().await;
            if load_generation.try_get_value() != Some(generation) {
                return;
            }
            show_spinner.try_set(false);
            match (state_res, pool_res) {
                (Ok(trainer), Ok(word_pool)) => {
                    saved.set(trainer);
                    pool.set(word_pool);
                    dirty.set(false);
                    last_loaded.set_value(Some((restored, req)));
                    restart();
                    loaded.set(true);
                }
                (Err(e), _) | (_, Err(e)) => {
                    error.set(Some(format!("Could not load conjugation trainer. {e}")));
                }
            }
        });
    });

    Effect::new(move |_| {
        if active.get() && loaded.get() && answer.get().is_some() {
            started.set_value(now());
            focus();
        }
    });

    // Lazy-load Kanjium pitch accent for the current prompt word ONLY when enabled.
    Effect::new(move |_| {
        if !active.get() || !show_pitch_accent.get() {
            return;
        }
        let Some(p) = prompt.get() else {
            return;
        };
        let key = p.card.word.kanji.clone();
        if pitch_cache.with_untracked(|m| m.contains_key(&key)) {
            return;
        }
        let reading = p.card.word.reading.clone();
        leptos::task::spawn_local(async move {
            let mut query = vec![key.clone()];
            if reading != key {
                query.push(reading.clone());
            }
            if let Ok(found) = api::lookup_pitch_accents(query).await {
                let entry = found.get(&key).or_else(|| found.get(&reading)).cloned();
                pitch_cache.try_update(|m| {
                    m.insert(key, entry);
                });
            }
        });
    });

    let save = move || {
        dirty.set(true);
        if sync.saving.get_untracked() {
            return;
        }
        sync.saving.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            while dirty.get_untracked() {
                dirty.set(false);
                match api::save_conjugation_trainer(&saved.get_untracked()).await {
                    Ok(revision) => saved.update(|s| s.revision = revision),
                    Err(problem) => {
                        dirty.set(true);
                        error.set(Some(format!("Conjugation progress is unsaved. {problem}")));
                        break;
                    }
                }
            }
            sync.saving.set(false);
        });
    };

    let set_prefs = Callback::new(move |change: ConjugationPreferences| {
        if change.forms.is_empty() || !loaded.get_untracked() || sync.restoring.get_untracked() {
            return;
        }
        let old = prefs.get_untracked();
        if old == change {
            return;
        }
        let reset_deck = old.source != change.source
            || old.forms != change.forms
            || old.adaptive != change.adaptive;
        saved.update(|s| s.trainer.preferences = change);
        if reset_deck {
            restart();
        }
        save();
    });

    let reveal = move || {
        if prompt.get_untracked().is_some() {
            hint.set(true);
        }
    };

    let judge = move |ok: bool| {
        let Some(current) = prompt.get_untracked() else {
            return;
        };
        if !loaded.get_untracked() || sync.restoring.get_untracked() {
            return;
        }
        let hinted = hint.get_untracked();
        let elapsed = (now() - started.get_value()).clamp(0.0, 60_000.0) as u64;
        session.update(|s| {
            s.attempts += 1;
            if ok {
                s.correct += 1;
                if !hinted {
                    s.streak += 1;
                    s.best = s.best.max(s.streak);
                }
            } else {
                s.streak = 0;
            }
        });
        let form_key = current.card.form.key().to_owned();
        let word_key = current.card.word.kanji.clone();
        let mut personal_streak = 0;
        streaks.update_value(|map| {
            let streak = map.entry(form_key.clone()).or_default();
            if ok && !hinted {
                *streak += 1;
            } else if !ok {
                *streak = 0;
            }
            personal_streak = *streak;
        });
        saved.update(|state| {
            let f_stat = state.trainer.form_stats.entry(form_key).or_default();
            f_stat.attempts = f_stat.attempts.saturating_add(1);
            f_stat.correct = f_stat.correct.saturating_add(u64::from(ok));
            f_stat.total_ms = f_stat.total_ms.saturating_add(elapsed);
            f_stat.best_streak = f_stat.best_streak.max(personal_streak);

            let w_stat = state.trainer.word_stats.entry(word_key).or_default();
            w_stat.attempts = w_stat.attempts.saturating_add(1);
            w_stat.correct = w_stat.correct.saturating_add(u64::from(ok));
            w_stat.total_ms = w_stat.total_ms.saturating_add(elapsed);
            w_stat.best_streak = w_stat.best_streak.max(personal_streak);
        });
        if !ok {
            let ans = if current.card.answer.primary_kanji == current.card.answer.primary_kana {
                current.card.answer.primary_kana.clone()
            } else {
                format!(
                    "{} ({})",
                    current.card.answer.primary_kanji, current.card.answer.primary_kana
                )
            };
            missed_current.set(Some(ans));
            deck.update_value(|d| d.retry(current.card));
            if let Some(input) = answer.get_untracked() {
                shake(&input);
                input.set_value("");
            }
            save();
            return;
        }
        next();
        save();
    };

    let check_input = move |input: HtmlInputElement| {
        let mut value = input.value();
        if value.chars().any(char::is_whitespace) {
            value.retain(|ch| !ch.is_whitespace());
            input.set_value(&value);
            if missed_current.with_untracked(Option::is_some) {
                next();
                return;
            }
            reveal();
        }
        if prompt
            .get_untracked()
            .is_some_and(|p| p.card.answer.matches(&value))
        {
            if missed_current.with_untracked(Option::is_some) {
                // User typed the right answer to practice after a miss -> advance cleanly.
                next();
            } else {
                judge(true);
            }
        }
    };

    view! {
        <div class="kana-trainer">
            <div class="ak-stack kana-stage">
                <Show when=move || error.with(Option::is_some)>
                    <Notice tone=Tone::Danger announce=true>
                        <div class="ak-cluster">
                            <span>{move || error.get().unwrap_or_default()}</span>
                            <Show when=move || dirty.get()>
                                <Button size=ButtonSize::Small on_press=Callback::new(move |_| save())>"Retry save"</Button>
                            </Show>
                            <Button size=ButtonSize::Small on_press=Callback::new(move |_| load_request.update(|n| *n += 1))>"Reload"</Button>
                        </div>
                    </Notice>
                </Show>

                <Show when=move || !loaded.get() && show_spinner.get() && error.with(Option::is_none)>
                    <LoadingSpinner label="Loading conjugation trainer" />
                </Show>

                <Show when=move || loaded.get()>
                    <Show
                        when=move || prompt.with(Option::is_some)
                        fallback=|| view! {
                            <EmptyState title="No matching cards" description="Enable more forms in Options." />
                        }
                    >
                        <div class="ak-stack kana-practice">
                            <div class="ak-stack conj-prompt" aria-live="polite" aria-atomic="true">
                                <For
                                    each=move || prompt.get().into_iter()
                                    key=|p| p.sequence
                                    children=move |shown| {
                                        let word = shown.card.word;
                                        let form = shown.card.form;
                                        let has_kanji = word.kanji != word.reading;
                                        let kanji = word.kanji.clone();
                                        let pitch_key = word.kanji.clone();
                                        let reading = word.reading.clone();
                                        let meaning = word.meaning.clone();
                                        view! {
                                            <div class="conj-word" lang="ja">
                                                {move || {
                                                    if prefs.with(|p| p.show_furigana) && has_kanji {
                                                        view! {
                                                            <ruby>
                                                                {kanji.clone()}
                                                                <rp>"("</rp>
                                                                <rt>{reading.clone()}</rt>
                                                                <rp>")"</rp>
                                                            </ruby>
                                                        }.into_any()
                                                    } else {
                                                        kanji.clone().into_any()
                                                    }
                                                }}
                                            </div>
                                            <div class="conj-target">
                                                {match reference_for(word.class, form) {
                                                    Some(grammar_ref) => view! {
                                                        <button
                                                            type="button"
                                                            class="conj-form-link"
                                                            on:click=move |_| match grammar_ref {
                                                                GrammarRef::Point(id) => sync.open_point(id.to_owned(), true),
                                                                GrammarRef::Chapter(id) => sync.open_chapter(id.to_owned(), true),
                                                            }
                                                        >
                                                            {move || {
                                                                if prefs.with(|p| p.show_form_endings) {
                                                                    form.label_with_ending()
                                                                } else {
                                                                    form.prompt_label()
                                                                }
                                                            }}
                                                        </button>
                                                    }.into_any(),
                                                    None => view! {
                                                        <span class="conj-form-label">
                                                            {move || {
                                                                if prefs.with(|p| p.show_form_endings) {
                                                                    form.label_with_ending()
                                                                } else {
                                                                    form.prompt_label()
                                                                }
                                                            }}
                                                        </span>
                                                    }.into_any(),
                                                }}
                                                {move || (prefs.with(|p| p.show_translation) && !meaning.is_empty()).then(|| view! {
                                                    <span class="conj-meaning">{format!(" · {meaning}")}</span>
                                                })}
                                            </div>
                                            {move || {
                                                if !show_pitch_accent.get() {
                                                    return None;
                                                }
                                                let entry = pitch_cache.with(|m| m.get(&pitch_key).cloned().flatten())?;
                                                Some(view! { <PitchTag entry=entry show_line=true /> })
                                            }}
                                        }
                                    }
                                />
                            </div>

                            <form
                                class="kana-answer"
                                on:submit=move |event| {
                                    event.prevent_default();
                                }
                            >
                                <input
                                    class="ak-input"
                                    node_ref=answer
                                    type="text"
                                    aria-label="Conjugated answer"
                                    aria-describedby="conj-answer-feedback"
                                    aria-invalid=move || missed_current.with(Option::is_some).then_some("true")
                                    inputmode="text"
                                    enterkeyhint="done"
                                    autocomplete="off"
                                    autocapitalize="off"
                                    spellcheck="false"
                                    on:input=move |event: web_sys::Event| {
                                        if !event.dyn_ref::<web_sys::InputEvent>().is_some_and(|i| i.is_composing()) {
                                            check_input(event_target(&event));
                                        }
                                    }
                                    on:compositionend=move |event| check_input(event_target(&event))
                                    on:keydown=move |event: web_sys::KeyboardEvent| {
                                        if event.is_composing() || event.key_code() == 229 {
                                            return;
                                        }
                                        match event.key().as_str() {
                                            "Enter" => {
                                                event.prevent_default();
                                                if !event.repeat() {
                                                    if missed_current.with_untracked(Option::is_some) {
                                                        next();
                                                    } else if let Some(input) = answer.get_untracked() {
                                                        judge(prompt.get_untracked().is_some_and(|p| p.card.answer.matches(&input.value())));
                                                    }
                                                }
                                            }
                                            " " if !event.ctrl_key() && !event.alt_key() && !event.meta_key() => {
                                                event.prevent_default();
                                                if !event.repeat() {
                                                    if missed_current.with_untracked(Option::is_some) {
                                                        next();
                                                    } else {
                                                        reveal();
                                                    }
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                />
                            </form>

                            <p class="kana-feedback" id="conj-answer-feedback" role="status">
                                {move || {
                                    if let Some(ans) = missed_current.get() {
                                        format!("{ans} · Enter for next")
                                    } else if hint.get() {
                                        prompt.get().map(|p| {
                                            if p.card.answer.primary_kanji == p.card.answer.primary_kana {
                                                p.card.answer.primary_kana
                                            } else {
                                                format!("{} ({})", p.card.answer.primary_kanji, p.card.answer.primary_kana)
                                            }
                                        }).unwrap_or_default()
                                    } else {
                                        String::new()
                                    }
                                }}
                            </p>
                            <p class="kana-controls-hint">"Type romaji or kana · Space hint · Enter check"</p>
                        </div>
                    </Show>

                    <div class="ak-cluster kana-stats" aria-label="Session statistics">
                        <span title="Correct / attempts">{move || session.with(|s| format!("{}/{}", s.correct, s.attempts))}</span>
                        <span title="Accuracy">{move || session.with(|s| format!("{}%", (100.0 * s.correct as f64 / s.attempts.max(1) as f64).round() as u64))}</span>
                        <span>{move || format!("Streak {}", session.get().streak)}</span>
                        <span>{move || format!("Best {}", session.get().best)}</span>
                        <Button
                            size=ButtonSize::Small
                            variant=ButtonVariant::Ghost
                            class="kana-quiet kana-reset"
                            accessible_label="Reset session"
                            on_press=Callback::new(move |_| {
                                session.set(Session::default());
                                streaks.update_value(BTreeMap::clear);
                                missed_current.set(None);
                                focus();
                            })
                        >
                            "Reset"
                        </Button>
                    </div>

                    <div class="ak-stack kana-tools">
                        <div class="ak-cluster kana-disclosures">
                            <Button
                                variant=ButtonVariant::Ghost
                                size=ButtonSize::Small
                                class="kana-quiet"
                                pressed=show_options
                                on_press=Callback::new(move |_| show_options.update(|o| *o = !*o))
                            >
                                "Options"
                            </Button>
                        </div>
                    </div>
                </Show>
            </div>

            <Show when=move || loaded.get()>
                <div class="kana-panel">
                    <Reveal open=show_options>
                        <div class="ak-stack kana-options conj-options">
                            <div class="ak-cluster conj-source-row">
                                <SegmentedPicker
                                    name="conj-source"
                                    label="Word source"
                                    show_label=true
                                    size=ButtonSize::Small
                                    items=vec![
                                        PickerItem::new("core", "Core"),
                                        PickerItem::new("mined", "Mined"),
                                        PickerItem::new("anki", "Anki"),
                                        PickerItem::new("combined", "Combined"),
                                    ]
                                    selected=Signal::derive(move || prefs.with(|p| p.source.key().to_owned()))
                                    on_change=Callback::new(move |value: String| {
                                        let mut p = prefs.get_untracked();
                                        p.source = ConjugationSource::from_key(&value);
                                        set_prefs.run(p);
                                    })
                                />
                                <Button
                                    size=ButtonSize::Small
                                    variant=ButtonVariant::Ghost
                                    class="kana-quiet"
                                    disabled=Signal::derive(move || anki_syncing.get())
                                    on_press=Callback::new(move |_| {
                                        anki_syncing.set(true);
                                        anki_msg.set(None);
                                        leptos::task::spawn_local(async move {
                                            match api::sync_anki_conjugation_words().await {
                                                Ok(updated) => {
                                                    let n = updated.anki_count;
                                                    pool.try_set(updated);
                                                    restart();
                                                    anki_msg.try_set(Some(format!("{n} Anki words synced")));
                                                }
                                                Err(e) => {
                                                    anki_msg.try_set(Some(e));
                                                }
                                            }
                                            anki_syncing.try_set(false);
                                        });
                                    })
                                >
                                    {move || if anki_syncing.get() { "Syncing…" } else { "Sync Anki" }}
                                </Button>
                                <span class="miiru-muted-note">
                                    {move || {
                                        let counts = pool.with(|pl| {
                                            format!(
                                                "Core {} · Mined {} · Anki {}",
                                                pl.core_count, pl.mined_count, pl.anki_count
                                            )
                                        });
                                        if let Some(msg) = anki_msg.get() {
                                            format!("{counts} · {msg}")
                                        } else {
                                            counts
                                        }
                                    }}
                                </span>
                            </div>

                            <div class="ak-stack conj-forms-section">
                                <div class="ak-cluster conj-forms-header">
                                    <span class="miiru-muted-note">"Forms"</span>
                                    <div class="ak-cluster" style="gap: 4px;">
                                        <Button
                                            size=ButtonSize::Small
                                            variant=ButtonVariant::Ghost
                                            class="kana-quiet"
                                            on_press=Callback::new(move |_| {
                                                let mut p = prefs.get_untracked();
                                                p.forms = ConjugationForm::DEFAULT_FORMS.into_iter().collect();
                                                set_prefs.run(p);
                                            })
                                        >
                                            "Core"
                                        </Button>
                                        <Button
                                            size=ButtonSize::Small
                                            variant=ButtonVariant::Ghost
                                            class="kana-quiet"
                                            on_press=Callback::new(move |_| {
                                                let mut p = prefs.get_untracked();
                                                p.forms = ConjugationForm::ALL.into_iter().collect();
                                                set_prefs.run(p);
                                            })
                                        >
                                            "All"
                                        </Button>
                                    </div>
                                </div>
                                <div class="conj-forms-grid">
                                    {ConjugationForm::ALL.into_iter().map(|form| {
                                        view! {
                                            <Checkbox
                                                label=form.short_label()
                                                checked=Signal::derive(move || prefs.with(|p| p.forms.contains(&form)))
                                                on_change=Callback::new(move |checked| {
                                                    let mut p = prefs.get_untracked();
                                                    if checked {
                                                        p.forms.insert(form);
                                                    } else if p.forms.len() > 1 {
                                                        p.forms.remove(&form);
                                                    }
                                                    set_prefs.run(p);
                                                })
                                            />
                                        }
                                    }).collect_view()}
                                </div>
                            </div>

                            <div class="ak-cluster kana-option-fields">
                                <Checkbox
                                    label="Show furigana"
                                    checked=Signal::derive(move || prefs.with(|p| p.show_furigana))
                                    on_change=Callback::new(move |checked| {
                                        let mut p = prefs.get_untracked();
                                        p.show_furigana = checked;
                                        set_prefs.run(p);
                                    })
                                />
                                <Checkbox
                                    label="Show form endings"
                                    checked=Signal::derive(move || prefs.with(|p| p.show_form_endings))
                                    on_change=Callback::new(move |checked| {
                                        let mut p = prefs.get_untracked();
                                        p.show_form_endings = checked;
                                        set_prefs.run(p);
                                    })
                                />
                                <Checkbox
                                    label="Show translation"
                                    checked=Signal::derive(move || prefs.with(|p| p.show_translation))
                                    on_change=Callback::new(move |checked| {
                                        let mut p = prefs.get_untracked();
                                        p.show_translation = checked;
                                        set_prefs.run(p);
                                    })
                                />
                                <Checkbox
                                    label="Adaptive practice"
                                    checked=Signal::derive(move || prefs.with(|p| p.adaptive))
                                    on_change=Callback::new(move |checked| {
                                        let mut p = prefs.get_untracked();
                                        p.adaptive = checked;
                                        set_prefs.run(p);
                                    })
                                />
                            </div>
                        </div>
                    </Reveal>
                </div>
            </Show>
        </div>
    }
}
