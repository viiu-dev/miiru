use leptos::prelude::*;
use miiru_shared::{
    AppSettings,
    mining::{MiningCatalog, MiningCatalogRequest, MiningField},
};

use crate::{
    api,
    icons::{IconCheck, IconRefreshCw},
};

#[component]
pub(super) fn MiningSettingsPanel(
    settings: RwSignal<AppSettings>,
    on_save: Callback<()>,
) -> impl IntoView {
    let catalog = RwSignal::new(Option::<MiningCatalog>::None);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(Option::<String>::None);
    let refresh = move || {
        let req = settings.with_untracked(|s| MiningCatalogRequest {
            url: s.general.ankiconnect_url.clone(),
            model: s.mining.model.clone(),
        });
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let result = api::fetch_mining_catalog(&req).await;
            if busy.is_disposed() {
                return;
            }
            match result {
                Ok(response) => {
                    catalog.try_set(Some(response));
                }
                Err(message) => {
                    error.try_set(Some(message));
                }
            }
            busy.try_set(false);
        });
    };
    refresh();

    view! {
        <section class="card">
            <h2 class="section-title">"Mining"</h2>
            <p class="page-subtitle">
                "Use the same deck and note type as Yomitan. After adding a card there, use Update Anki in the player to attach the current subtitle and media."
            </p>
            <div class="form-grid">
                <label class="field">
                    <span class="field-label">"AnkiConnect URL"</span>
                    <input
                        class="input"
                        type="url"
                        disabled=move || busy.get()
                        prop:value=move || settings.with(|s| s.general.ankiconnect_url.clone())
                        on:input=move |ev| {
                            settings.update(|s| s.general.ankiconnect_url = event_target_value(&ev));
                            catalog.set(None);
                            error.set(None);
                        }
                    />
                </label>
                <div class="action-row">
                    <button type="button" class="btn btn-ghost" disabled=move || busy.get()
                        on:click=move |_| refresh()
                    >
                        <IconRefreshCw size=15 />
                        <span>{move || if busy.get() { "Connecting…" } else { "Refresh from Anki" }}</span>
                    </button>
                </div>
                <Show when=move || error.get().is_some()>
                    <div class="alert alert-danger field-wide" role="alert">
                        {move || error.get().unwrap_or_default()}
                    </div>
                </Show>
                <label class="field">
                    <span class="field-label">"Deck"</span>
                    <AnkiPicker
                        options=Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.decks.clone()).unwrap_or_default()))
                        selected=Signal::derive(move || settings.with(|s| s.mining.deck.clone()))
                        on_select=Callback::new(move |deck| settings.update(|s| s.mining.deck = deck))
                        disabled=busy
                        placeholder="Choose a deck"
                    />
                </label>
                <label class="field">
                    <span class="field-label">"Note type"</span>
                    <AnkiPicker
                        options=Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.models.clone()).unwrap_or_default()))
                        selected=Signal::derive(move || settings.with(|s| s.mining.model.clone()))
                        on_select=Callback::new(move |model| {
                            settings.update(|s| {
                                s.mining.model = model;
                                s.mining.fields.clear();
                            });
                            catalog.update(|c| {
                                if let Some(c) = c {
                                    c.fields.clear();
                                }
                            });
                            refresh();
                        })
                        disabled=busy
                        placeholder="Choose a note type"
                    />
                </label>
                <fieldset class="field field-wide">
                    <legend>"Reference decks"</legend>
                    <p class="text-sub">"Include decks such as Kaishi in vocabulary analysis. A renewed leech moves to your mining deck when its note type has the mapped media fields."</p>
                    <For each=move || {
                        let mut decks = catalog.with(|catalog| catalog.as_ref().map(|c| c.decks.clone()).unwrap_or_default());
                        settings.with(|s| {
                            decks.extend(s.mining.reference_decks.keys().cloned());
                            decks.retain(|deck| deck != &s.mining.deck);
                        });
                        decks.sort();
                        decks.dedup();
                        decks
                    } key=|deck| deck.clone() children=move |deck| {
                        let checked_deck = deck.clone();
                        let toggle_deck = deck.clone();
                        let display_deck = deck.clone();
                        let value_deck = deck.clone();
                        view! {
                            <label class="field">
                                <span class="field-label">{display_deck}</span>
                                <input type="checkbox"
                                    prop:checked=move || settings.with(|s| s.mining.reference_decks.contains_key(&checked_deck))
                                    on:change=move |ev| settings.update(|s| {
                                        if event_target_checked(&ev) {
                                            s.mining.reference_decks.entry(toggle_deck.clone()).or_default();
                                        } else {
                                            s.mining.reference_decks.remove(&toggle_deck);
                                        }
                                    })
                                />
                            </label>
                            <label class="field">
                                <span class="field-label">"Headword field"</span>
                                <input class="input" placeholder="Detect automatically"
                                    disabled=move || !settings.with(|s| s.mining.reference_decks.contains_key(&value_deck))
                                    prop:value={let deck = deck.clone(); move || settings.with(|s| s.mining.reference_decks.get(&deck).cloned().unwrap_or_default())}
                                    on:change=move |ev| settings.update(|s| {
                                        if let Some(field) = s.mining.reference_decks.get_mut(&deck) {
                                            *field = event_target_value(&ev);
                                        }
                                    })
                                />
                            </label>
                        }
                    } />
                </fieldset>
                <label class="field">
                    <span class="field-label">"Audio padding on each side (ms)"</span>
                    <input
                        class="input"
                        type="number"
                        min="0"
                        max="10000"
                        prop:value=move || settings.with(|s| s.general.mining_audio_padding_ms.to_string())
                        on:change=move |ev| {
                            if let Ok(ms) = event_target_value(&ev).parse::<u64>() {
                                settings.update(|s| s.general.mining_audio_padding_ms = ms.min(10_000));
                            }
                        }
                    />
                </label>
                <label class="field">
                    <span class="field-label">"Screenshot format"</span>
                    <select
                        class="select"
                        prop:value=move || settings.with(|s| s.general.mining_screenshot_format.clone())
                        on:change=move |ev| settings.update(|s| s.general.mining_screenshot_format = event_target_value(&ev))
                    >
                        <option value="webp">"WebP"</option>
                        <option value="jpg">"JPEG"</option>
                        <option value="png">"PNG"</option>
                    </select>
                </label>
                <label class="checkbox-label field-wide">
                    <input
                        type="checkbox"
                        prop:checked=move || settings.with(|s| s.mining.auto_update_new_notes)
                        on:change=move |ev| {
                            let checked = event_target_checked(&ev);
                            settings.update(|s| s.mining.auto_update_new_notes = checked);
                        }
                    />
                    <span>"Automatically enrich new Yomitan cards in Anki while watching"</span>
                </label>
            </div>

            <h3 class="section-title">"Anki fields"</h3>
            <p class="page-subtitle">"Map each value to a separate field. Leave the Word field unmapped to keep Yomitan’s headword, or select subtitle text when you want Miiru to supply the word."</p>
            <div class="form-grid">
                {MiningField::ALL.into_iter().map(|kind| view! {
                    <label class="field">
                        <span class="field-label">{kind.label()}</span>
                        <AnkiPicker
                            options=Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.fields.clone()).unwrap_or_default()))
                            selected=Signal::derive(move || settings.with(|s| s.mining.fields.get(&kind).map(|m| m.field.clone()).unwrap_or_default()))
                            on_select=Callback::new(move |field| settings.update(|s| {
                                s.mining.fields.entry(kind).or_default().field = field;
                            }))
                            disabled=busy
                            placeholder="Leave unmapped"
                        />
                    </label>
                    <label class="checkbox-label">
                        <input
                            type="checkbox"
                            aria-label=format!("Overwrite existing {} field", kind.label())
                            prop:checked=move || settings.with(|s| s.mining.fields.get(&kind).is_none_or(|m| m.overwrite))
                            on:change=move |ev| settings.update(|s| {
                                s.mining.fields.entry(kind).or_default().overwrite = event_target_checked(&ev);
                            })
                        />
                        "Overwrite existing value"
                    </label>
                }).collect_view()}
            </div>

            <div class="action-row">
                <button type="button" class="btn btn-primary" on:click=move |_| on_save.run(())>
                    <IconCheck size=15 />
                    <span>"Save Mining Settings"</span>
                </button>
            </div>
        </section>
    }
}

#[component]
fn AnkiPicker(
    options: Signal<Vec<String>>,
    selected: Signal<String>,
    on_select: Callback<String>,
    disabled: RwSignal<bool>,
    placeholder: &'static str,
) -> impl IntoView {
    view! {
        <select class="select" disabled=move || disabled.get()
            on:change=move |ev| on_select.run(event_target_value(&ev))
        >
            <option value="" prop:selected=move || selected.with(String::is_empty)>{placeholder}</option>
            {move || {
                let current = selected.get();
                let mut choices = options.get();
                if !current.is_empty() && !choices.contains(&current) {
                    choices.insert(0, current.clone());
                }
                choices.into_iter().map(|name| {
                    let is_selected = name == current;
                    let value = name.clone();
                    view! { <option value=value selected=is_selected>{name}</option> }
                }).collect_view()
            }}
        </select>
    }
}
