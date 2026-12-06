mod conjugation;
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
    pub open_grammar_chapter: RwSignal<Option<String>>,
    pub return_to_conjugation: RwSignal<bool>,
    pub active_tab: RwSignal<StudyTab>,
}

impl StudySync {
    pub fn new() -> Self {
        Self {
            saving: RwSignal::new(false),
            restoring: RwSignal::new(false),
            restored: RwSignal::new(0),
            grammar_version: RwSignal::new(0),
            open_grammar_point: RwSignal::new(None),
            open_grammar_chapter: RwSignal::new(None),
            return_to_conjugation: RwSignal::new(false),
            active_tab: RwSignal::new(StudyTab::default()),
        }
    }

    pub fn open_point(&self, id: String, from_conjugation: bool) {
        self.return_to_conjugation.set(from_conjugation);
        self.active_tab.set(StudyTab::Grammar);
        self.open_grammar_point.set(Some(id));
    }

    pub fn open_chapter(&self, id: String, from_conjugation: bool) {
        self.return_to_conjugation.set(from_conjugation);
        self.active_tab.set(StudyTab::Grammar);
        self.open_grammar_chapter.set(Some(id));
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum StudyTab {
    #[default]
    Grammar,
    Kana,
    Conjugation,
}

impl StudyTab {
    fn key(self) -> &'static str {
        match self {
            Self::Grammar => "grammar",
            Self::Kana => "kana",
            Self::Conjugation => "conjugation",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        match key {
            "grammar" => Some(Self::Grammar),
            "kana" => Some(Self::Kana),
            "conjugation" => Some(Self::Conjugation),
            _ => None,
        }
    }
}

#[component]
pub fn StudyPage(
    active: Signal<bool>,
    study_settings: Signal<StudySettings>,
    #[prop(into)] show_pitch_accent: Signal<bool>,
    on_open_player: Callback<PlayerLaunchState>,
) -> impl IntoView {
    let sync = expect_context::<StudySync>();
    let tab = sync.active_tab;
    let kana_visited = RwSignal::new(false);
    let conjugation_visited = RwSignal::new(false);

    Effect::new(move |_| match tab.get() {
        StudyTab::Kana => kana_visited.set(true),
        StudyTab::Conjugation => conjugation_visited.set(true),
        StudyTab::Grammar => {}
    });

    Effect::new(move |_| {
        if sync.open_grammar_point.with(Option::is_some)
            || sync.open_grammar_chapter.with(Option::is_some)
        {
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
    let is_conjugation = Signal::derive(move || active.get() && tab.get() == StudyTab::Conjugation);

    view! {
        <div class="miiru-study-page" class:is-grammar-view=move || tab.get() == StudyTab::Grammar>
            <header class="ak-stack miiru-study-heading">
                <h1 class="miiru-page-title">"Study"</h1>
                <SegmentedPicker name="study-tab" label="Study sections" size=ButtonSize::Small
                    items=vec![
                        PickerItem::new("grammar", "Grammar"),
                        PickerItem::new("kana", "Kana"),
                        PickerItem::new("conjugation", "Conjugation"),
                    ]
                    selected=Signal::derive(move || tab.get().key().to_owned())
                    on_change=Callback::new(move |key: String| {
                        if let Some(next) = StudyTab::from_key(&key) {
                            sync.return_to_conjugation.set(false);
                            tab.set(next);
                        }
                    }) />
            </header>
            <div class="miiru-study-tab-panel" hidden=move || tab.get() != StudyTab::Grammar>
                <grammar::GrammarTrainer
                    active=is_grammar
                    study_settings=study_settings
                    on_open_player=on_open_player
                />
            </div>
            <Show when=move || kana_visited.get()>
                <div class="miiru-study-tab-panel" hidden=move || tab.get() != StudyTab::Kana>
                    <trainer::KanaTrainer active=is_kana />
                </div>
            </Show>
            <Show when=move || conjugation_visited.get()>
                <div class="miiru-study-tab-panel" hidden=move || tab.get() != StudyTab::Conjugation>
                    <conjugation::ConjugationTrainerView
                        active=is_conjugation
                        show_pitch_accent=show_pitch_accent
                    />
                </div>
            </Show>
        </div>
    }
}
