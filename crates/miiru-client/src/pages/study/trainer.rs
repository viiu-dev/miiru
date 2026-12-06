use std::collections::BTreeMap;

use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, EmptyState, Field, LoadingSpinner, Notice,
    PickerItem, Reveal, SegmentedPicker, Tone,
};
use leptos::{html, prelude::*};
use miiru_shared::kana::{Card, Deck, Font, Mode, Preferences, SOUNDS, SavedTrainer, Script};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::api;

use super::{StudySync, picker::CharacterPicker};

#[derive(Default, Clone, Copy)]
struct Session {
    attempts: u64,
    correct: u64,
    streak: u64,
    best: u64,
}

#[derive(Clone, Copy)]
struct Prompt {
    card: Card,
    font: Font,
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

fn font_class(font: Font) -> &'static str {
    match font {
        Font::Sans | Font::Random => "kana-font-sans",
        Font::Mincho => "kana-font-mincho",
        Font::Brush => "kana-font-brush",
    }
}

fn random_index(len: usize) -> usize {
    (js_sys::Math::random() * len as f64) as usize
}

#[component]
pub(super) fn KanaTrainer(active: Signal<bool>) -> impl IntoView {
    let sync = expect_context::<StudySync>();
    let saved = RwSignal::new(SavedTrainer::default());
    let prefs = Memo::new(move |_| saved.with(|s| s.trainer.preferences.clone()));
    let loaded = RwSignal::new(false);
    let show_spinner = RwSignal::new(false);
    let dirty = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let load_request = RwSignal::new(0_u64);
    let load_generation = StoredValue::new(0_u64);
    let last_loaded = StoredValue::new(None::<(u64, u64)>);
    let session = RwSignal::new(Session::default());
    let streaks = StoredValue::new(BTreeMap::<&'static str, u64>::new());
    let deck = StoredValue::new(Deck::default());
    let prompt = RwSignal::new(None::<Prompt>);
    let sequence = StoredValue::new(0_u64);
    let started = StoredValue::new(0.0);
    let hint = RwSignal::new(false);
    let wrong = RwSignal::new(false);
    let answer = NodeRef::<html::Input>::new();
    let show_picker = RwSignal::new(false);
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
            deck.try_update_value(|deck| deck.draw(&s.trainer, random_index))
                .flatten()
        });
        sequence.update_value(|id| *id += 1);
        prompt.set(card.map(|card| {
            let font = match prefs.get_untracked().font {
                Font::Random => [Font::Sans, Font::Mincho, Font::Brush][random_index(3)],
                font => font,
            };
            Prompt {
                card,
                font,
                sequence: sequence.get_value(),
            }
        }));
        started.set_value(now());
        hint.set(false);
        if let Some(input) = answer.get_untracked() {
            input.set_value("");
        }
    };
    let restart = move || {
        prefs.with_untracked(|prefs| deck.set_value(Deck::new(prefs)));
        wrong.set(false);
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
        load_generation.update_value(|generation| *generation += 1);
        let generation = load_generation.get_value();
        if !loaded.get_untracked() {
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
            let result = api::fetch_kana_trainer().await;
            if load_generation.try_get_value() != Some(generation) {
                return;
            }
            show_spinner.try_set(false);
            match result {
                Ok(trainer) => {
                    saved.set(trainer);
                    dirty.set(false);
                    last_loaded.set_value(Some((restored, req)));
                    restart();
                    loaded.set(true);
                }
                Err(problem) => error.set(Some(format!("Could not load Kana trainer. {problem}"))),
            }
        });
    });
    Effect::new(move |_| {
        if active.get() && loaded.get() && answer.get().is_some() {
            started.set_value(now());
            focus();
        }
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
                match api::save_kana_trainer(&saved.get_untracked()).await {
                    Ok(revision) => saved.update(|state| state.revision = revision),
                    Err(problem) => {
                        dirty.set(true);
                        error.set(Some(format!("Kana progress is unsaved. {problem}")));
                        break;
                    }
                }
            }
            sync.saving.set(false);
        });
    };

    let set_prefs = Callback::new(move |change: Preferences| {
        if change.selected.is_empty() || !loaded.get_untracked() || sync.restoring.get_untracked() {
            return;
        }
        let old = prefs.get_untracked();
        if old == change {
            return;
        }
        let reset_deck = old.script != change.script
            || old.mode != change.mode
            || old.selected != change.selected
            || old.adaptive != change.adaptive;
        let font_changed = old.font != change.font;
        let new_font = change.font;
        saved.update(|state| state.trainer.preferences = change);
        if reset_deck {
            restart();
        } else if font_changed {
            prompt.update(|prompt| {
                if let Some(prompt) = prompt {
                    prompt.font = if new_font == Font::Random {
                        [Font::Sans, Font::Mincho, Font::Brush][random_index(3)]
                    } else {
                        new_font
                    };
                }
            });
        }
        save();
    });

    let reveal = move || {
        if prompt.get_untracked().is_some() {
            hint.set(true);
        }
    };
    let judge = move |ok: bool| {
        let Some(prompt) = prompt.get_untracked() else {
            return;
        };
        if !loaded.get_untracked() || sync.restoring.get_untracked() {
            return;
        }
        let hinted = hint.get_untracked();
        let elapsed = (now() - started.get_value()).clamp(0.0, 60_000.0) as u64;
        session.update(|stats| {
            stats.attempts += 1;
            if ok {
                stats.correct += 1;
                if !hinted {
                    stats.streak += 1;
                    stats.best = stats.best.max(stats.streak);
                }
            } else {
                stats.streak = 0;
            }
        });
        let mut personal_streak = 0;
        streaks.update_value(|streaks| {
            let streak = streaks.entry(prompt.card.text).or_default();
            if ok && !hinted {
                *streak += 1;
            } else if !ok {
                *streak = 0;
            }
            personal_streak = *streak;
        });
        saved.update(|state| {
            let stat = state
                .trainer
                .stats
                .entry(prompt.card.text.into())
                .or_default();
            stat.attempts = stat.attempts.saturating_add(1);
            stat.correct = stat.correct.saturating_add(u64::from(ok));
            stat.total_ms = stat.total_ms.saturating_add(elapsed);
            stat.best_streak = stat.best_streak.max(personal_streak);
        });
        if !ok {
            deck.update_value(|deck| deck.retry(prompt.card));
            if let Some(input) = answer.get_untracked() {
                shake(&input);
            }
        }
        wrong.set(!ok);
        next();
        save();
    };

    let check_input = move |input: HtmlInputElement| {
        let mut value = input.value();
        if value.chars().any(char::is_whitespace) {
            value.retain(|ch| !ch.is_whitespace());
            input.set_value(&value);
            reveal();
        }
        if prompt
            .get_untracked()
            .is_some_and(|p| p.card.matches(&value))
        {
            judge(true);
        } else {
            wrong.set(false);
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
                            <Button size=ButtonSize::Small on_press=Callback::new(move |_| load_request.update(|n| *n += 1))>
                                {move || if dirty.get() { "Reload saved data" } else { "Try again" }}
                            </Button>
                        </div>
                    </Notice>
                </Show>
                <Show when=move || !loaded.get() && show_spinner.get() && error.with(Option::is_none)>
                    <LoadingSpinner label="Loading Kana trainer" />
                </Show>
                <Show when=move || loaded.get()>
                    <Show when=move || prompt.with(Option::is_some) fallback=|| view! {
                        <EmptyState title="No similar sounds selected" description="Select more sounds below, or change the practice mode in Options." />
                    }>
                        <div class="ak-stack kana-practice">
                            <div class="kana-prompt" aria-live="polite" aria-atomic="true">
                                <For each=move || prompt.get().into_iter() key=|prompt| prompt.sequence
                                    children=move |shown| view! {
                                        <span lang="ja" class=move || format!("kana-glyph {}", font_class(prompt.get().map_or(shown.font, |p| p.font)))>
                                            {shown.card.text}
                                        </span>
                                    } />
                            </div>
                            <form class="kana-answer" on:submit=move |event| {
                                event.prevent_default();
                                if let Some(input) = answer.get_untracked() {
                                    let value = input.value();
                                    if !value.is_empty() {
                                        judge(prompt.get_untracked().is_some_and(|p| p.card.matches(&value)));
                                    }
                                }
                            }>
                                <input class="ak-input" node_ref=answer type="text" aria-label="Romaji answer"
                                    aria-describedby="kana-answer-feedback" aria-invalid=move || wrong.get().then_some("true")
                                    inputmode="text" enterkeyhint="done" autocomplete="off" autocapitalize="off"
                                    spellcheck="false"
                                    on:input=move |event: web_sys::Event| {
                                        if !event.dyn_ref::<web_sys::InputEvent>().is_some_and(|input| input.is_composing()) { check_input(event_target(&event)); }
                                    }
                                    on:compositionend=move |event| check_input(event_target(&event))
                                    on:keydown=move |event: web_sys::KeyboardEvent| {
                                        if event.is_composing() || event.key_code() == 229 { return; }
                                        match event.key().as_str() {
                                            "Enter" => {
                                                event.prevent_default();
                                                if !event.repeat() && let Some(input) = answer.get_untracked() {
                                                    judge(prompt.get_untracked().is_some_and(|p| p.card.matches(&input.value())));
                                                }
                                            }
                                            " " if !event.ctrl_key() && !event.alt_key() && !event.meta_key() => {
                                                event.prevent_default();
                                                if !event.repeat() { reveal(); }
                                            }
                                            _ => {}
                                        }
                                    } />
                            </form>
                            <p class="kana-feedback" id="kana-answer-feedback" role="status">
                                {move || {
                                    if hint.get() {
                                        prompt.get().map_or("", |p| p.card.romaji)
                                    } else if wrong.get() {
                                        "Try the next one. This card will return."
                                    } else { "" }
                                }}
                            </p>
                            <p class="kana-controls-hint">"Type romaji · Space hint · Enter check"</p>
                        </div>
                    </Show>

                    <div class="ak-cluster kana-stats" aria-label="Session statistics">
                        <span title="Correct / attempts">{move || session.with(|s| format!("{}/{}", s.correct, s.attempts))}</span>
                        <span title="Accuracy">{move || session.with(|s| format!("{}%", (100.0 * s.correct as f64 / s.attempts.max(1) as f64).round() as u64))}</span>
                        <span>{move || format!("Streak {}", session.get().streak)}</span>
                        <span>{move || format!("Best {}", session.get().best)}</span>
                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet kana-reset" accessible_label="Reset session" on_press=Callback::new(move |_| {
                            session.set(Session::default());
                            streaks.update_value(BTreeMap::clear);
                            focus();
                        })>"Reset"</Button>
                    </div>
                    <div class="ak-stack kana-tools">
                        <div class="ak-cluster kana-disclosures">
                            <Button variant=ButtonVariant::Ghost size=ButtonSize::Small class="kana-quiet"
                                pressed=show_options on_press=Callback::new(move |_| {
                                    show_options.update(|open| *open = !*open);
                                    show_picker.set(false);
                                })>"Options"</Button>
                            <Button variant=ButtonVariant::Ghost size=ButtonSize::Small class="kana-quiet"
                                pressed=show_picker on_press=Callback::new(move |_| {
                                    show_picker.update(|open| *open = !*open);
                                    show_options.set(false);
                                })>
                                {move || prefs.with(|p| format!("Characters · {}/{}", p.selected.len(), SOUNDS.len()))}
                            </Button>
                        </div>
                    </div>
                </Show>
            </div>
            <Show when=move || loaded.get()>
                <div class="kana-panel">
                    <Reveal open=show_options>
                        <div class="ak-stack kana-options">
                            <div class="ak-cluster kana-selectors">
                                <SegmentedPicker name="kana-script" label="Script" show_label=true size=ButtonSize::Small
                                    items=vec![PickerItem::new("hiragana", "Hiragana"), PickerItem::new("katakana", "Katakana"), PickerItem::new("all", "All")]
                                    selected=Signal::derive(move || prefs.with(|p| match p.script {
                                        Script::Hiragana => "hiragana", Script::Katakana => "katakana", Script::Both => "all",
                                    }.to_owned()))
                                    on_change=Callback::new(move |value: String| {
                                        let mut p = prefs.get_untracked();
                                        p.script = match value.as_str() { "hiragana" => Script::Hiragana, "katakana" => Script::Katakana, _ => Script::Both };
                                        set_prefs.run(p);
                                    }) />
                                <SegmentedPicker name="kana-mode" label="Practice mode" show_label=true size=ButtonSize::Small
                                    items=vec![PickerItem::new("characters", "Characters"), PickerItem::new("similar", "Similar Pairs"), PickerItem::new("words", "Words")]
                                    selected=Signal::derive(move || prefs.with(|p| match p.mode {
                                        Mode::Characters => "characters", Mode::Similar => "similar", Mode::Words => "words",
                                    }.to_owned()))
                                    on_change=Callback::new(move |value: String| {
                                        let mut p = prefs.get_untracked();
                                        p.mode = match value.as_str() { "similar" => Mode::Similar, "words" => Mode::Words, _ => Mode::Characters };
                                        set_prefs.run(p);
                                    }) />
                            </div>
                            <div class="ak-cluster kana-option-fields">
                                <Field label="Prompt font">
                                    <select class="ak-input" prop:value=move || prefs.with(|p| match p.font {
                                        Font::Sans => "sans", Font::Mincho => "mincho", Font::Brush => "brush", Font::Random => "random",
                                    }) on:change=move |event| {
                                        let mut p = prefs.get_untracked();
                                        p.font = match event_target_value(&event).as_str() {
                                            "mincho" => Font::Mincho, "brush" => Font::Brush, "random" => Font::Random, _ => Font::Sans,
                                        };
                                        set_prefs.run(p);
                                    }>
                                        <option value="sans">"Default Sans"</option>
                                        <option value="mincho">"Mincho / Serif"</option>
                                        <option value="brush">"Handwritten / Brush"</option>
                                        <option value="random">"Random per card"</option>
                                    </select>
                                </Field>
                                <Checkbox label="Adaptive practice" checked=Signal::derive(move || prefs.with(|p| p.adaptive))
                                    on_change=Callback::new(move |checked| { let mut p = prefs.get_untracked(); p.adaptive = checked; set_prefs.run(p); }) />
                            </div>
                        </div>
                    </Reveal>
                    <Reveal open=show_picker>
                        <Show when=move || show_picker.get()>
                            <CharacterPicker saved=saved prefs=prefs change=set_prefs />
                        </Show>
                    </Reveal>
                </div>
            </Show>
        </div>
    }
}
