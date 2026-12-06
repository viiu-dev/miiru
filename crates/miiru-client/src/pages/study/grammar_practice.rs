use std::sync::Arc;

use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, EmptyState, PickerItem, Reveal, SegmentedPicker,
};
use leptos::{html, prelude::*};
use miiru_shared::grammar::{
    AnimeGrammarExample, AnswerMode, FillBlankPrompt, GrammarCatalog, GrammarLevel, GrammarPoint,
    GrammarPreferences, GrammarStatus, PracticeMode, SavedGrammarTrainer, build_fill_blank,
    finalize_romaji_to_hiragana, format_display_pattern, romaji_to_hiragana,
};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::{
    api,
    pages::home::format_duration_sec,
};

use super::grammar::{render_highlighted_sentence, render_japanese_text};

fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

fn random_index(len: usize) -> usize {
    if len == 0 {
        0
    } else {
        (js_sys::Math::random() * len as f64) as usize
    }
}

fn build_practice_queue(
    catalog: &GrammarCatalog,
    saved: &SavedGrammarTrainer,
    prefs: &GrammarPreferences,
) -> Vec<String> {
    let pairs_only = prefs.practice_mode == PracticeMode::ConfusablePairs;
    let eligible = |pt: &GrammarPoint| -> bool {
        if !pairs_only {
            return true;
        }
        !pt.related_ids.is_empty() && pt.examples.iter().any(|ex| build_fill_blank(pt, ex).is_some())
    };
    let now = now_ms();
    let mut due_learning: Vec<(i64, String)> = Vec::new();
    let mut other_learning: Vec<(i64, String)> = Vec::new();

    for pt in &catalog.grammar_points {
        if !eligible(pt) {
            continue;
        }
        if saved.trainer.point_status(&pt.id) == GrammarStatus::Learning {
            let next_at = saved
                .trainer
                .points
                .get(&pt.id)
                .and_then(|s| s.next_checkin_ms)
                .unwrap_or(0);
            if next_at <= now {
                due_learning.push((next_at, pt.id.clone()));
            } else {
                other_learning.push((next_at, pt.id.clone()));
            }
        }
    }
    due_learning.sort_by_key(|(t, _)| *t);
    other_learning.sort_by_key(|(t, _)| *t);

    let mut queue: Vec<String> = due_learning
        .into_iter()
        .chain(other_learning)
        .map(|(_, id)| id)
        .collect();

    if queue.is_empty() {
        let level = prefs.path.level().unwrap_or(GrammarLevel::N5);
        queue = catalog
            .grammar_points
            .iter()
            .filter(|pt| eligible(pt) && pt.level == level && saved.trainer.point_status(&pt.id) != GrammarStatus::Known)
            .map(|pt| pt.id.clone())
            .collect();
    }
    if queue.is_empty() {
        queue = catalog
            .grammar_points
            .iter()
            .filter(|pt| eligible(pt))
            .map(|pt| pt.id.clone())
            .collect();
    }
    queue
}

fn push_choice(options: &mut Vec<String>, target: &GrammarPoint, pt: &GrammarPoint) {
    if pt.id == target.id || options.len() >= 4 {
        return;
    }
    if let Some(pat) = pt.match_patterns.first()
        && !options.iter().any(|o| o == pat)
    {
        options.push(pat.clone());
    }
}

fn build_choices(catalog: &GrammarCatalog, target: &GrammarPoint, correct: &str) -> Vec<String> {
    let mut options = vec![correct.to_owned()];

    for rid in &target.related_ids {
        if let Some(pt) = catalog.grammar_points.iter().find(|p| &p.id == rid) {
            push_choice(&mut options, target, pt);
        }
    }

    let same_level: Vec<&GrammarPoint> = catalog
        .grammar_points
        .iter()
        .filter(|p| p.level == target.level && p.id != target.id)
        .collect();
    let mut attempts = 0;
    while options.len() < 4 && !same_level.is_empty() && attempts < 40 {
        attempts += 1;
        let candidate = same_level[random_index(same_level.len())];
        push_choice(&mut options, target, candidate);
    }

    // Fisher-Yates shuffle
    for i in (1..options.len()).rev() {
        let j = random_index(i + 1);
        options.swap(i, j);
    }
    options
}

#[component]
pub(super) fn GrammarPractice(
    catalog: Arc<GrammarCatalog>,
    saved: RwSignal<SavedGrammarTrainer>,
    prefs: Memo<GrammarPreferences>,
    on_prefs: Callback<GrammarPreferences>,
    on_save: Callback<()>,
    on_back: Callback<()>,
    on_open_point: Callback<String>,
    on_open_example: Callback<AnimeGrammarExample>,
) -> impl IntoView {
    let queue = RwSignal::new(build_practice_queue(
        &catalog,
        &saved.get_untracked(),
        &prefs.get_untracked(),
    ));
    let index = RwSignal::new(0_usize);
    let revealed = RwSignal::new(false);
    let hint = RwSignal::new(false);
    let wrong = RwSignal::new(false);
    let feedback = RwSignal::new(String::new());
    let show_options = RwSignal::new(false);
    let anime_example = RwSignal::new(None::<AnimeGrammarExample>);
    let input_ref = NodeRef::<html::Input>::new();
    let choices = RwSignal::new(Vec::<String>::new());

    let cat_queue = catalog.clone();
    Effect::new(move |_| {
        let mode_prefs = prefs.get();
        let next_q = build_practice_queue(&cat_queue, &saved.get_untracked(), &mode_prefs);
        queue.set(next_q);
        index.set(0);
    });

    let cat_current = catalog.clone();
    let current_point = Memo::new(move |_| {
        let q = queue.get();
        let i = index.get();
        let id = q.get(i)?;
        cat_current
            .grammar_points
            .iter()
            .find(|p| &p.id == id)
            .cloned()
    });

    let current_blank = Memo::new(move |_| {
        let pt = current_point.get()?;
        pt.examples.iter().find_map(|ex| build_fill_blank(&pt, ex))
    });

    let cat_choices = catalog.clone();
    Effect::new(move |_| {
        let pt = current_point.get();
        let blank = current_blank.get();
        revealed.set(false);
        hint.set(false);
        wrong.set(false);
        feedback.set(String::new());
        anime_example.set(None);
        if let Some(input) = input_ref.get_untracked() {
            input.set_value("");
        }
        if let (Some(pt), Some(blank)) = (pt.as_ref(), blank.as_ref()) {
            choices.set(build_choices(&cat_choices, pt, &blank.answer));
        } else {
            choices.set(Vec::new());
        }
        if let Some(pt) = pt {
            let id = pt.id.clone();
            leptos::task::spawn_local(async move {
                if let Ok(mut hits) = api::fetch_grammar_examples(&id).await
                    && !hits.is_empty()
                {
                    let pick = hits.swap_remove(random_index(hits.len()));
                    let _ = anime_example.try_set(Some(pick));
                }
            });
        }
    });

    let advance = Callback::new(move |()| {
        let len = queue.with_untracked(Vec::len);
        if len == 0 {
            return;
        }
        index.update(|i| *i = (*i + 1) % len);
    });

    let record_result = Callback::new(move |(natural, mark_known): (bool, bool)| {
        let Some(pt) = current_point.get_untracked() else {
            return;
        };
        let now = now_ms();
        saved.update(|s| {
            let entry = s.trainer.points.entry(pt.id.clone()).or_default();
            if mark_known {
                entry.status = GrammarStatus::Known;
                entry.synced_from_chapter = None;
            } else if entry.status == GrammarStatus::New {
                entry.status = GrammarStatus::Learning;
                entry.synced_from_chapter = None;
            }
            entry.record_checkin(natural, now);
        });
        on_save.run(());
        advance.run(());
    });

    let check_fill_answer = Callback::new(move |raw: String| {
        let Some(blank) = current_blank.get_untracked() else {
            return;
        };
        let candidate = finalize_romaji_to_hiragana(raw.trim());
        let ok = !candidate.is_empty()
            && blank
                .accepted
                .iter()
                .any(|acc| acc == &candidate || acc == raw.trim());
        if ok {
            wrong.set(false);
            feedback.set(String::new());
            record_result.run((!hint.get_untracked(), false));
        } else {
            wrong.set(true);
            feedback.set(blank.answer.clone());
        }
    });

    let key_listener = window_event_listener(leptos::ev::keydown, move |ev: web_sys::KeyboardEvent| {
        if ev.is_composing() || ev.key_code() == 229 || ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
            return;
        }
        let target_is_input = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
            .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));

        let mode = prefs.with_untracked(|p| p.practice_mode);
        let ans_mode = prefs.with_untracked(|p| p.answer_mode);

        let is_choice_mode = (mode == PracticeMode::FillNuance && ans_mode == AnswerMode::Choice)
            || mode == PracticeMode::ConfusablePairs;
        if mode == PracticeMode::ImmersionCheck && !target_is_input {
            match ev.key().as_str() {
                " " => {
                    ev.prevent_default();
                    if !revealed.get_untracked() {
                        revealed.set(true);
                    }
                }
                "1" if revealed.get_untracked() => {
                    ev.prevent_default();
                    record_result.run((false, false));
                }
                "2" if revealed.get_untracked() => {
                    ev.prevent_default();
                    record_result.run((true, false));
                }
                "3" if revealed.get_untracked() => {
                    ev.prevent_default();
                    record_result.run((true, true));
                }
                _ => {}
            }
        } else if is_choice_mode && !target_is_input {
            match ev.key().as_str() {
                " " => {
                    ev.prevent_default();
                    hint.set(true);
                }
                "1" | "2" | "3" | "4" => {
                    ev.prevent_default();
                    let idx = (ev.key().as_bytes()[0] - b'1') as usize;
                    if let Some(choice) = choices.with_untracked(|c| c.get(idx).cloned()) {
                        check_fill_answer.run(choice);
                    }
                }
                _ => {}
            }
        }
    });
    on_cleanup(move || key_listener.remove());

    view! {
        <div class="ak-stack grammar-practice">
            <div class="grammar-page-bar">
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| on_back.run(()))>
                    "← Back"
                </Button>
                <div class="ak-cluster">
                    <span class="grammar-muted grammar-tabular">
                        {move || {
                            let len = queue.with(Vec::len);
                            if len == 0 { String::new() } else { format!("{} / {}", index.get() + 1, len) }
                        }}
                    </span>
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

            <Reveal open=show_options>
                <div class="ak-cluster grammar-options-bar">
                    <SegmentedPicker
                        name="practice-mode"
                        label="Mode"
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
                    <Show when=move || prefs.with(|p| p.practice_mode == PracticeMode::FillNuance)>
                        <SegmentedPicker
                            name="practice-answer"
                            label="Input"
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
                </div>
            </Reveal>

            {move || {
                let Some(pt) = current_point.get() else {
                    return view! { <EmptyState title="No items to practice" /> }.into_any();
                };
                let mode = prefs.with(|p| p.practice_mode);
                let ans_mode = prefs.with(|p| p.answer_mode);
                let show_furi = prefs.with(|p| p.show_furigana);

                if mode == PracticeMode::ImmersionCheck {
                    let pt_sv = StoredValue::new(pt);
                    view! {
                        <div class="ak-stack grammar-stage">
                            <div class="grammar-stage-sentence" lang="ja">
                                {move || {
                                    if let Some(hit) = anime_example.get() {
                                        if revealed.get() {
                                            render_highlighted_sentence(&hit.sentence, hit.match_start, hit.match_end)
                                        } else {
                                            hit.sentence.into_any()
                                        }
                                    } else {
                                        pt_sv.with_value(|pt| {
                                            if let Some(ex) = pt.examples.first() {
                                                render_japanese_text(&ex.ja, ex.furigana.as_deref(), show_furi)
                                            } else {
                                                pt.pattern.clone().into_any()
                                            }
                                        })
                                    }
                                }}
                            </div>

                            <Show
                                when=move || revealed.get()
                                fallback=move || view! {
                                    <div class="ak-cluster grammar-stage-actions">
                                        <Button
                                            size=ButtonSize::Small
                                            variant=ButtonVariant::Ghost
                                            class="kana-quiet"
                                            on_press=Callback::new(move |_| revealed.set(true))
                                        >
                                            "Space · Reveal"
                                        </Button>
                                    </div>
                                }
                            >
                                <div class="ak-stack grammar-reveal">
                                    <div class="ak-cluster grammar-reveal-head">
                                        <Button
                                            size=ButtonSize::Small
                                            variant=ButtonVariant::Ghost
                                            class="kana-quiet grammar-reveal-pattern"
                                            on_press=Callback::new(move |_| {
                                                on_open_point.run(pt_sv.with_value(|p| p.id.clone()));
                                            })
                                        >
                                            <span lang="ja">{pt_sv.with_value(|p| format_display_pattern(&p.pattern).0)}</span>
                                        </Button>
                                        <span class="grammar-row-level">{pt_sv.with_value(|p| p.level.as_str())}</span>
                                        <span class="grammar-reveal-meaning">{pt_sv.with_value(|p| p.meaning.clone())}</span>
                                    </div>
                                    {move || {
                                        if let Some(hit) = anime_example.get() {
                                            let click_hit = hit.clone();
                                            let ts = format_duration_sec(hit.timestamp_ms as f64 / 1000.0);
                                            view! {
                                                <button
                                                    type="button"
                                                    class="grammar-episode-link"
                                                    on:click=move |_| on_open_example.run(click_hit.clone())
                                                >
                                                    <span>{hit.anime_title}</span>
                                                    <span>" · "</span>
                                                    <span>{hit.episode_label}</span>
                                                    <span>" · "</span>
                                                    <span class="grammar-tabular">{ts}</span>
                                                    <span class="grammar-episode-arrow" aria-hidden="true">" ↗"</span>
                                                </button>
                                            }.into_any()
                                        } else {
                                            pt_sv.with_value(|pt| {
                                                pt.examples.first().map(|ex| {
                                                    view! { <p class="grammar-example-en">{ex.en.clone()}</p> }.into_any()
                                                }).unwrap_or_else(|| ().into_any())
                                            })
                                        }
                                    }}
                                    {pt_sv.with_value(|pt| (!pt.notes.is_empty()).then(|| view! {
                                        <p class="grammar-muted">{pt.notes.clone()}</p>
                                    }))}
                                    <div class="ak-cluster grammar-stage-actions">
                                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| record_result.run((false, false)))>
                                            "1 · Review again"
                                        </Button>
                                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| record_result.run((true, false)))>
                                            "2 · Feels natural"
                                        </Button>
                                        <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| record_result.run((true, true)))>
                                            "3 · Known"
                                        </Button>
                                    </div>
                                </div>
                            </Show>
                        </div>
                    }.into_any()
                } else {
                    let Some(blank) = current_blank.get() else {
                        return view! {
                            <div class="ak-stack grammar-stage">
                                <p class="grammar-muted">"No fill prompt for this point."</p>
                                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| advance.run(()))>"Next"</Button>
                            </div>
                        }.into_any();
                    };
                    let FillBlankPrompt { before, after, translation, .. } = blank;
                    view! {
                        <div class="ak-stack grammar-stage">
                            <div class="grammar-stage-sentence" lang="ja">
                                <span>{before}</span>
                                <span class="grammar-blank">"＿＿"</span>
                                <span>{after}</span>
                            </div>
                            <p class="grammar-example-en">{translation}</p>

                            {if mode == PracticeMode::FillNuance && ans_mode == AnswerMode::Typing {
                                view! {
                                    <form
                                        class="kana-answer grammar-fill-form"
                                        on:submit=move |ev| {
                                            ev.prevent_default();
                                            if let Some(el) = input_ref.get_untracked() {
                                                check_fill_answer.run(el.value());
                                            }
                                        }
                                    >
                                        <input
                                            class="ak-input"
                                            node_ref=input_ref
                                            type="text"
                                            lang="ja"
                                            aria-label="Grammar answer"
                                            aria-invalid=move || wrong.get().then_some("true")
                                            autocomplete="off"
                                            autocapitalize="off"
                                            spellcheck="false"
                                            on:input=move |ev: web_sys::Event| {
                                                if ev.dyn_ref::<web_sys::InputEvent>().is_some_and(|e| e.is_composing()) {
                                                    return;
                                                }
                                                let el: HtmlInputElement = event_target(&ev);
                                                let raw = el.value();
                                                if raw.contains(' ') {
                                                    let stripped: String = raw.chars().filter(|c| *c != ' ').collect();
                                                    el.set_value(&romaji_to_hiragana(&stripped));
                                                    hint.set(true);
                                                    return;
                                                }
                                                let converted = romaji_to_hiragana(&raw);
                                                if converted != raw {
                                                    el.set_value(&converted);
                                                }
                                                wrong.set(false);
                                            }
                                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                                if ev.is_composing() || ev.key_code() == 229 {
                                                    return;
                                                }
                                                if ev.key() == " " && !ev.ctrl_key() && !ev.alt_key() && !ev.meta_key() {
                                                    ev.prevent_default();
                                                    hint.set(true);
                                                }
                                            }
                                        />
                                    </form>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="grammar-choices">
                                        {move || choices.get().into_iter().enumerate().map(|(i, opt)| {
                                            let pick = opt.clone();
                                            view! {
                                                <Button
                                                    size=ButtonSize::Small
                                                    variant=ButtonVariant::Ghost
                                                    class="kana-quiet grammar-choice"
                                                    on_press=Callback::new(move |_| check_fill_answer.run(pick.clone()))
                                                >
                                                    <span class="grammar-choice-key">{format!("{}", i + 1)}</span>
                                                    <span lang="ja">{opt}</span>
                                                </Button>
                                            }
                                        }).collect_view()}
                                    </div>
                                }.into_any()
                            }}

                            <p class="kana-feedback" role="status">
                                {move || {
                                    let fb = feedback.get();
                                    if !fb.is_empty() {
                                        fb
                                    } else if hint.get() {
                                        format!("{} — {}", format_display_pattern(&pt.pattern).0, pt.meaning)
                                    } else {
                                        String::new()
                                    }
                                }}
                            </p>
                        </div>
                    }.into_any()
                }
            }}
        </div>
    }
}
