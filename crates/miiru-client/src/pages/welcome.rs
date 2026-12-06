use aikyatchi::{
    Badge, Button, ButtonSize, ButtonVariant, Checkbox, Field, PickerItem, SegmentedPicker,
    ThemePreview, ThemeSelector, Tone,
};
use leptos::prelude::*;
use miiru_shared::{AppSettings, NavSection, NavVisibility, mining::MiningCatalogRequest};

use crate::{api, from_ak_theme, to_ak_theme};

#[component]
pub fn WelcomeGuideModal(
    open: RwSignal<bool>,
    settings: RwSignal<AppSettings>,
    saved_settings: RwSignal<AppSettings>,
    on_open_shinchoku: Callback<()>,
) -> impl IntoView {
    let step = RwSignal::new(0_u8);
    let anki_testing = RwSignal::new(false);
    let anki_status = RwSignal::new(None::<(bool, String)>);
    let saving = RwSignal::new(false);

    Effect::new(move |_| {
        if open.get() {
            step.set(0);
            anki_status.set(None);
        }
    });

    let finish = move || {
        saving.set(true);
        let mut next = settings.get_untracked();
        next.ui.welcome_completed = true;
        settings.set(next.clone());
        open.set(false);
        leptos::task::spawn_local(async move {
            if let Ok(saved) = api::save_settings(&next).await {
                saved_settings.try_set(saved.clone());
                settings.try_set(saved);
            }
            saving.try_set(false);
        });
    };

    let preset = Memo::new(move |_| {
        let nav = settings.with(|s| s.ui.nav.clone());
        if nav.search && nav.library && nav.player && !nav.study && !nav.statistics {
            "player_mining".to_owned()
        } else if nav.search && nav.library && nav.player && nav.study && nav.statistics {
            "full".to_owned()
        } else {
            "custom".to_owned()
        }
    });

    view! {
        <Show when=move || open.get()>
            <div
                class="miiru-modal-backdrop"
                role="presentation"
                on:click=move |_| finish()
            >
                <div
                    class="miiru-modal-card miiru-welcome-modal"
                    role="dialog"
                    aria-modal="true"
                    aria-labelledby="welcome-guide-title"
                    on:click=move |ev| ev.stop_propagation()
                    on:keydown=move |ev: web_sys::KeyboardEvent| {
                        if ev.key() == "Escape" {
                            ev.prevent_default();
                            finish();
                        }
                    }
                >
                    <header class="miiru-welcome-head">
                        <div class="ak-cluster">
                            <h2 id="welcome-guide-title" class="miiru-welcome-title">"Welcome to Miiru"</h2>
                            <span class="miiru-muted-note">{move || format!("Step {} / 3", step.get() + 1)}</span>
                        </div>
                        <Button
                            variant=ButtonVariant::Ghost
                            size=ButtonSize::Small
                            on_press=Callback::new(move |_| finish())
                        >
                            "Skip"
                        </Button>
                    </header>

                    <div class="miiru-welcome-body ak-stack">
                        <Show when=move || step.get() == 0>
                            <div class="ak-stack miiru-welcome-step">
                                <div class="miiru-welcome-theme-scroll">
                                    <ThemeSelector
                                        selected=Signal::derive(move || to_ak_theme(settings.with(|s| s.theme)))
                                        name="welcome-theme-selector"
                                        label="Theme"
                                        themes=aikyatchi::ThemeId::ALL.to_vec()
                                        preview=ThemePreview::Swatches
                                        on_change=Callback::new(move |t| {
                                            settings.update(|s| s.theme = from_ak_theme(t));
                                        })
                                    />
                                </div>
                                <div class="ak-stack">
                                <SegmentedPicker
                                    name="welcome-preset"
                                    label="Workspace preset"
                                    show_label=true
                                    size=ButtonSize::Small
                                    items=vec![
                                        PickerItem::new("full", "Full Immersion + Study"),
                                        PickerItem::new("player_mining", "Player + Mining"),
                                    ]
                                    selected=Signal::derive(move || preset.get())
                                    on_change=Callback::new(move |val: String| {
                                        settings.update(|s| {
                                            if val == "player_mining" {
                                                s.ui.nav = NavVisibility {
                                                    search: true,
                                                    library: true,
                                                    player: true,
                                                    study: false,
                                                    statistics: false,
                                                };
                                                s.ui.default_landing = NavSection::Search;
                                            } else {
                                                s.ui.nav = NavVisibility::default();
                                            }
                                        });
                                    })
                                />
                                <div class="ak-cluster miiru-welcome-nav-checks">
                                    <Checkbox
                                        label="Search"
                                        checked=Signal::derive(move || settings.with(|s| s.ui.nav.search))
                                        on_change=Callback::new(move |c| settings.update(|s| s.ui.nav.search = c))
                                    />
                                    <Checkbox
                                        label="Library"
                                        checked=Signal::derive(move || settings.with(|s| s.ui.nav.library))
                                        on_change=Callback::new(move |c| settings.update(|s| s.ui.nav.library = c))
                                    />
                                    <Checkbox
                                        label="Player"
                                        checked=Signal::derive(move || settings.with(|s| s.ui.nav.player))
                                        on_change=Callback::new(move |c| settings.update(|s| s.ui.nav.player = c))
                                    />
                                    <Checkbox
                                        label="Study"
                                        checked=Signal::derive(move || settings.with(|s| s.ui.nav.study))
                                        on_change=Callback::new(move |c| settings.update(|s| s.ui.nav.study = c))
                                    />
                                    <Checkbox
                                        label="Statistics"
                                        checked=Signal::derive(move || settings.with(|s| s.ui.nav.statistics))
                                        on_change=Callback::new(move |c| settings.update(|s| s.ui.nav.statistics = c))
                                    />
                                </div>
                                </div>
                            </div>
                        </Show>

                        <Show when=move || step.get() == 1>
                            <div class="ak-stack miiru-welcome-step">
                                <Field label="AnkiConnect URL (optional)">
                                    <div class="ak-cluster">
                                        <input
                                            class="ak-input"
                                            type="url"
                                            prop:value=move || settings.with(|s| s.general.ankiconnect_url.clone())
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.general.ankiconnect_url = v);
                                            }
                                        />
                                        <Button
                                            variant=ButtonVariant::Secondary
                                            size=ButtonSize::Small
                                            disabled=Signal::derive(move || anki_testing.get())
                                            on_press=Callback::new(move |_| {
                                                let url = settings.with_untracked(|s| s.general.ankiconnect_url.clone());
                                                anki_testing.set(true);
                                                anki_status.set(None);
                                                leptos::task::spawn_local(async move {
                                                    let req = MiningCatalogRequest {
                                                        url,
                                                        model: String::new(),
                                                    };
                                                    match api::fetch_mining_catalog(&req).await {
                                                        Ok(cat) => {
                                                            let _ = anki_status.try_set(Some((
                                                                true,
                                                                format!("Connected ({} decks)", cat.decks.len()),
                                                            )));
                                                        }
                                                        Err(err) => {
                                                            let _ = anki_status.try_set(Some((false, err)));
                                                        }
                                                    }
                                                    anki_testing.try_set(false);
                                                });
                                            })
                                        >
                                            {move || if anki_testing.get() { "Testing…" } else { "Test Anki" }}
                                        </Button>
                                    </div>
                                </Field>
                                {move || anki_status.get().map(|(ok, msg)| view! {
                                    <div>
                                        <Badge tone=if ok { Tone::Success } else { Tone::Warning }>{msg}</Badge>
                                    </div>
                                })}
                                <div class="ak-cluster miiru-welcome-row">
                                    <span class="miiru-muted-note">"Shinchoku sync is off by default."</span>
                                    <Button
                                        variant=ButtonVariant::Ghost
                                        size=ButtonSize::Small
                                        on_press=Callback::new(move |_| {
                                            finish();
                                            on_open_shinchoku.run(());
                                        })
                                    >
                                        "Configure Shinchoku"
                                    </Button>
                                </div>
                            </div>
                        </Show>

                        <Show when=move || step.get() == 2>
                            <div class="miiru-welcome-keys miiru-welcome-step">
                                <div class="ak-stack">
                                    <span class="miiru-welcome-label">"Player"</span>
                                    <dl class="miiru-key-list">
                                        <div><dt><kbd>"Space"</kbd></dt><dd>"Play / pause"</dd></div>
                                        <div><dt><kbd>"← / →"</kbd></dt><dd>"Seek"</dd></div>
                                        <div><dt><kbd>"A / D"</kbd></dt><dd>"Prev / next cue"</dd></div>
                                        <div><dt><kbd>"T"</kbd></dt><dd>"Transcript"</dd></div>
                                        <div><dt><kbd>"Ctrl+F"</kbd></dt><dd>"Search transcript"</dd></div>
                                    </dl>
                                </div>
                                <div class="ak-stack">
                                    <span class="miiru-welcome-label">"Study"</span>
                                    <dl class="miiru-key-list">
                                        <div><dt><kbd>"Space"</kbd></dt><dd>"Show hint"</dd></div>
                                        <div><dt><kbd>"Enter"</kbd></dt><dd>"Check / next"</dd></div>
                                        <div><dt><kbd>"Click form"</kbd></dt><dd>"Open Grammar reference"</dd></div>
                                    </dl>
                                </div>
                            </div>
                        </Show>
                    </div>

                    <footer class="miiru-welcome-foot">
                        <div>
                            <Show when=move || step.get() != 0>
                                <Button
                                    variant=ButtonVariant::Ghost
                                    size=ButtonSize::Small
                                    on_press=Callback::new(move |_| step.update(|s| *s = s.saturating_sub(1)))
                                >
                                    "Back"
                                </Button>
                            </Show>
                        </div>
                        <div class="ak-cluster">
                            <Show
                                when=move || step.get() < 2
                                fallback=move || view! {
                                    <Button
                                        variant=ButtonVariant::Primary
                                        size=ButtonSize::Small
                                        disabled=Signal::derive(move || saving.get())
                                        on_press=Callback::new(move |_| finish())
                                    >
                                        "Done"
                                    </Button>
                                }
                            >
                                <Button
                                    variant=ButtonVariant::Primary
                                    size=ButtonSize::Small
                                    on_press=Callback::new(move |_| step.update(|s| *s = (*s + 1).min(2)))
                                >
                                    "Next"
                                </Button>
                            </Show>
                        </div>
                    </footer>
                </div>
            </div>
        </Show>
    }
}
