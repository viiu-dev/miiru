use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, Notice, PickerItem, Section, SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::{
    AppSettings,
    grammar::{GrammarListOrder, StudyPageWidth, StudyTextSize},
};

use crate::{api, icons::IconCheck, pages::study::StudySync};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingReset {
    Sakubi,
    AllGrammar,
    KanaStats,
    ConjugationStats,
}

#[component]
pub(super) fn StudySettings(
    settings: RwSignal<AppSettings>,
    on_save: Callback<()>,
) -> impl IntoView {
    let study_sync = expect_context::<StudySync>();
    let pending = RwSignal::new(None::<PendingReset>);
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<Result<String, String>>);

    let confirm_reset = move |kind: PendingReset| {
        busy.set(true);
        notice.set(None);
        leptos::task::spawn_local(async move {
            let outcome = match kind {
                PendingReset::Sakubi => api::reset_grammar_trainer("sakubi")
                    .await
                    .map(|_| "Sakubi chapters reset.".to_owned()),
                PendingReset::AllGrammar => api::reset_grammar_trainer("all")
                    .await
                    .map(|_| "Grammar progress reset.".to_owned()),
                PendingReset::KanaStats => api::reset_kana_stats()
                    .await
                    .map(|_| "Kana stats reset.".to_owned()),
                PendingReset::ConjugationStats => api::reset_conjugation_stats()
                    .await
                    .map(|_| "Conjugation stats reset.".to_owned()),
            };
            if outcome.is_ok() {
                study_sync.restored.update(|n| *n += 1);
                study_sync.grammar_version.update(|n| *n += 1);
            }
            notice.try_set(Some(outcome));
            pending.try_set(None);
            busy.try_set(false);
        });
    };

    view! {
        <div class="ak-stack">
            <Section title="Study">
                <div class="ak-stack">
                    <div class="ak-stack" style="gap: 8px;">
                        <div class="ak-cluster" style="gap: 10px; align-items: center;">
                            <Checkbox
                                label="Use Grammar Trainer for Grammar %"
                                checked=Signal::derive(move || settings.get().shinchoku.use_grammar_trainer_stats)
                                on_change=Callback::new(move |checked| {
                                    settings.update(|s| {
                                        s.shinchoku.use_grammar_trainer_stats = checked;
                                        if !checked {
                                            s.shinchoku.include_grammar_in_forecasts = false;
                                        }
                                    });
                                })
                            />
                            <span class="miiru-muted-note">"Sets viiset Grammar weight to 10%"</span>
                        </div>
                        <Checkbox
                            label="Highlight learning grammar in subtitles"
                            checked=Signal::derive(move || settings.get().subtitles.highlight_learning_grammar)
                            on_change=Callback::new(move |checked| {
                                settings.update(|s| s.subtitles.highlight_learning_grammar = checked);
                            })
                        />
                        <Checkbox
                            label="Show pitch accent (Kanjium)"
                            checked=Signal::derive(move || settings.get().subtitles.show_pitch_accent)
                            on_change=Callback::new(move |checked| {
                                settings.update(|s| s.subtitles.show_pitch_accent = checked);
                            })
                        />
                    </div>
                    <SegmentedPicker
                        name="study-grammar-list-order"
                        label="Grammar list order"
                        show_label=true
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("completed_at_bottom", "Completed at bottom"),
                            PickerItem::new("learning_first", "Learning first"),
                            PickerItem::new("original", "Original order"),
                        ]
                        selected=Signal::derive(move || {
                            settings.get().study.grammar_list_order.key().to_owned()
                        })
                        on_change=Callback::new(move |key: String| {
                            settings.update(|s| {
                                s.study.grammar_list_order = GrammarListOrder::from_key(&key);
                            });
                        })
                    />
                    <SegmentedPicker
                        name="study-text-size"
                        label="Text size"
                        show_label=true
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("small", "Small"),
                            PickerItem::new("default", "Default"),
                            PickerItem::new("large", "Large"),
                            PickerItem::new("extra_large", "Extra Large"),
                        ]
                        selected=Signal::derive(move || {
                            settings.get().study.text_size.key().to_owned()
                        })
                        on_change=Callback::new(move |key: String| {
                            settings.update(|s| {
                                s.study.text_size = StudyTextSize::from_key(&key);
                            });
                        })
                    />
                    <SegmentedPicker
                        name="study-page-width"
                        label="Page width"
                        show_label=true
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("compact", "Compact"),
                            PickerItem::new("default", "Default"),
                            PickerItem::new("wide", "Wide"),
                            PickerItem::new("full", "Full"),
                        ]
                        selected=Signal::derive(move || {
                            settings.get().study.page_width.key().to_owned()
                        })
                        on_change=Callback::new(move |key: String| {
                            settings.update(|s| {
                                s.study.page_width = StudyPageWidth::from_key(&key);
                            });
                        })
                    />
                    <div class="ak-cluster">
                        <Button
                            variant=ButtonVariant::Primary
                            on_press=Callback::new(move |_| on_save.run(()))
                        >
                            <IconCheck size=15 />
                            <span>"Save Study Settings"</span>
                        </Button>
                    </div>
                </div>
            </Section>

            <Section title="Reset progress">
                <div class="ak-stack">
                    {move || match pending.get() {
                        None => view! {
                            <div class="ak-cluster">
                                <Button
                                    size=ButtonSize::Small
                                    variant=ButtonVariant::Secondary
                                    on_press=Callback::new(move |_| pending.set(Some(PendingReset::Sakubi)))
                                >
                                    "Reset Sakubi chapters"
                                </Button>
                                <Button
                                    size=ButtonSize::Small
                                    variant=ButtonVariant::Secondary
                                    on_press=Callback::new(move |_| pending.set(Some(PendingReset::AllGrammar)))
                                >
                                    "Reset all Grammar progress"
                                </Button>
                                <Button
                                    size=ButtonSize::Small
                                    variant=ButtonVariant::Secondary
                                    on_press=Callback::new(move |_| pending.set(Some(PendingReset::KanaStats)))
                                >
                                    "Reset Kana lifetime stats"
                                </Button>
                                <Button
                                    size=ButtonSize::Small
                                    variant=ButtonVariant::Secondary
                                    on_press=Callback::new(move |_| pending.set(Some(PendingReset::ConjugationStats)))
                                >
                                    "Reset conjugation stats"
                                </Button>
                            </div>
                        }.into_any(),
                        Some(kind) => {
                            let prompt = match kind {
                                PendingReset::Sakubi => "Reset Sakubi chapter progress?",
                                PendingReset::AllGrammar => "Reset all Grammar progress?",
                                PendingReset::KanaStats => "Reset Kana lifetime stats?",
                                PendingReset::ConjugationStats => "Reset conjugation stats?",
                            };
                            view! {
                                <div class="ak-cluster">
                                    <span class="grammar-muted">{prompt}</span>
                                    <Button
                                        size=ButtonSize::Small
                                        variant=ButtonVariant::Danger
                                        disabled=Signal::derive(move || busy.get())
                                        on_press=Callback::new(move |_| confirm_reset(kind))
                                    >
                                        "Confirm"
                                    </Button>
                                    <Button
                                        size=ButtonSize::Small
                                        variant=ButtonVariant::Ghost
                                        on_press=Callback::new(move |_| pending.set(None))
                                    >
                                        "Cancel"
                                    </Button>
                                </div>
                            }.into_any()
                        }
                    }}

                    {move || notice.get().map(|status| match status {
                        Ok(msg) => view! { <Notice tone=Tone::Success announce=true>{msg}</Notice> },
                        Err(msg) => view! { <Notice tone=Tone::Danger announce=true>{msg}</Notice> },
                    })}
                </div>
            </Section>
        </div>
    }
}
