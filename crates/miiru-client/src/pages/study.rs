mod grammar;
mod grammar_practice;
mod picker;
mod trainer;

use aikyatchi::{ButtonSize, PickerItem, SegmentedPicker};
use leptos::prelude::*;
use miiru_shared::grammar::StudySettings;

use super::home::PlayerLaunchState;

#[derive(Clone, Copy)]
pub struct StudySync {
    pub saving: RwSignal<bool>,
    pub restoring: RwSignal<bool>,
    pub restored: RwSignal<u64>,
    pub grammar_version: RwSignal<u64>,
    pub open_grammar_point: RwSignal<Option<String>>,
}

impl StudySync {
    pub fn new() -> Self {
        Self {
            saving: RwSignal::new(false),
            restoring: RwSignal::new(false),
            restored: RwSignal::new(0),
            grammar_version: RwSignal::new(0),
            open_grammar_point: RwSignal::new(None),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum StudyTab {
    #[default]
    Grammar,
    Kana,
}

impl StudyTab {
    fn key(self) -> &'static str {
        match self {
            Self::Grammar => "grammar",
            Self::Kana => "kana",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        match key {
            "grammar" => Some(Self::Grammar),
            "kana" => Some(Self::Kana),
            _ => None,
        }
    }
}

#[component]
pub fn StudyPage(
    active: Signal<bool>,
    study_settings: Signal<StudySettings>,
    on_open_player: Callback<PlayerLaunchState>,
) -> impl IntoView {
    let sync = expect_context::<StudySync>();
    let tab = RwSignal::new(StudyTab::default());

    Effect::new(move |_| {
        if sync.open_grammar_point.with(Option::is_some) {
            tab.set(StudyTab::Grammar);
        }
    });

    Effect::new(move |_| {
        if active.get() {
            window().scroll_to_with_x_and_y(0.0, 0.0);
        }
    });

    let is_kana = Signal::derive(move || active.get() && tab.get() == StudyTab::Kana);
    let is_grammar = Signal::derive(move || active.get() && tab.get() == StudyTab::Grammar);

    view! {
        <div class="miiru-study-page" class:is-grammar-view=move || tab.get() == StudyTab::Grammar>
            <header class="ak-stack miiru-study-heading">
                <h1 class="miiru-page-title">"Study"</h1>
                <SegmentedPicker name="study-tab" label="Study sections" size=ButtonSize::Small
                    items=vec![
                        PickerItem::new("grammar", "Grammar"),
                        PickerItem::new("kana", "Kana"),
                    ]
                    selected=Signal::derive(move || tab.get().key().to_owned())
                    on_change=Callback::new(move |key: String| {
                        if let Some(next) = StudyTab::from_key(&key) { tab.set(next); }
                    }) />
            </header>
            <Show when=move || tab.get() == StudyTab::Grammar>
                <grammar::GrammarTrainer
                    active=is_grammar
                    study_settings=study_settings
                    on_open_player=on_open_player
                />
            </Show>
            <Show when=move || tab.get() == StudyTab::Kana>
                <trainer::KanaTrainer active=is_kana />
            </Show>
        </div>
    }
}
