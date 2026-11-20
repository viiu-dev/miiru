use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, Divider, Field, Notice, PickerItem, Section,
    SegmentedPicker, Tone,
};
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

    let screenshot_items = vec![
        PickerItem::new("webp", "WebP"),
        PickerItem::new("jpg", "JPEG"),
        PickerItem::new("png", "PNG"),
    ];

    view! {
        <Section
            title="Anki Mining"
            description="Connect AnkiConnect, pick your target deck and note type, and map mined sentence/media fields."
        >
            <div class="ak-stack">
                <div class="miiru-form-row">
                    <div class="miiru-flex-1">
                        <Field label="AnkiConnect URL">
                            <input
                                class="ak-input"
                                type="url"
                                disabled=move || busy.get()
                                prop:value=move || settings.with(|s| s.general.ankiconnect_url.clone())
                                on:change=move |ev| {
                                    settings.update(|s| s.general.ankiconnect_url = event_target_value(&ev));
                                }
                            />
                        </Field>
                    </div>
                    <Button
                        variant=ButtonVariant::Secondary
                        disabled=Signal::derive(move || busy.get())
                        on_press=Callback::new(move |_| refresh())
                    >
                        <IconRefreshCw size=15 />
                        <span>{move || if busy.get() { "Loading…" } else { "Load decks & fields" }}</span>
                    </Button>
                </div>

                <Show when=move || error.get().is_some()>
                    <Notice tone=Tone::Danger announce=true>
                        {move || error.get().unwrap_or_default()}
                    </Notice>
                </Show>

                <div class="miiru-form-grid">
                    <Field label="Target Deck">
                        <AnkiPicker
                            options=Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.decks.clone()).unwrap_or_default()))
                            selected=Signal::derive(move || settings.with(|s| s.mining.deck.clone()))
                            on_select=Callback::new(move |deck| settings.update(|s| s.mining.deck = deck))
                            disabled=busy
                            placeholder="Latest card deck"
                        />
                    </Field>
                    <Field label="Note Type">
                        <AnkiPicker
                            options=Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.models.clone()).unwrap_or_default()))
                            selected=Signal::derive(move || settings.with(|s| s.mining.model.clone()))
                            on_select=Callback::new(move |model| {
                                settings.update(|s| {
                                    s.mining.model = model;
                                    s.mining.fields.clear();
                                });
                                refresh();
                            })
                            disabled=busy
                            placeholder="Latest card note type"
                        />
                    </Field>
                </div>

                <div class="miiru-form-grid">
                    <Field label="Audio padding on each side (ms)">
                        <input
                            class="ak-input"
                            type="number"
                            min="0"
                            max="10000"
                            step="50"
                            prop:value=move || settings.with(|s| s.general.mining_audio_padding_ms.to_string())
                            on:input=move |ev| {
                                if let Ok(v) = event_target_value(&ev).parse::<u64>() {
                                    settings.update(|s| s.general.mining_audio_padding_ms = v.min(10_000));
                                }
                            }
                        />
                    </Field>
                    <div class="ak-stack" style="gap: 6px;">
                        <SegmentedPicker
                            name="mining-screenshot-format"
                            label="Screenshot format"
                            show_label=true
                            size=ButtonSize::Small
                            items=screenshot_items
                            selected=Signal::derive(move || settings.with(|s| s.general.mining_screenshot_format.clone()))
                            on_change=Callback::new(move |val: String| {
                                settings.update(|s| s.general.mining_screenshot_format = val);
                            })
                        />
                    </div>
                </div>

                <Checkbox
                    label="Automatically update new Yomitan cards while watching (audio, screenshot, sentence & source link)"
                    checked=Signal::derive(move || settings.with(|s| s.mining.auto_update_new_notes))
                    on_change=Callback::new(move |checked| {
                        settings.update(|s| s.mining.auto_update_new_notes = checked);
                    })
                />

                <Divider />

                <div class="ak-stack">
                    <h3 class="miiru-subsection-title">"Field Mappings"</h3>
                    <div class="miiru-field-map-list">
                        {MiningField::ALL.into_iter().map(|kind| view! {
                            <div class="miiru-field-map-row">
                                <div class="miiru-flex-1">
                                    <Field label=kind.label() hint=kind.description()>
                                        <AnkiPicker
                                            options=Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.fields.clone()).unwrap_or_default()))
                                            selected=Signal::derive(move || settings.with(|s| s.mining.fields.get(&kind).map(|m| m.field.clone()).unwrap_or_default()))
                                            on_select=Callback::new(move |field| settings.update(|s| {
                                                s.mining.fields.entry(kind).or_default().field = field;
                                            }))
                                            disabled=busy
                                            placeholder="Do not fill"
                                        />
                                    </Field>
                                </div>
                                <Checkbox
                                    label="Overwrite"
                                    checked=Signal::derive(move || settings.with(|s| s.mining.fields.get(&kind).is_none_or(|m| m.overwrite)))
                                    on_change=Callback::new(move |checked| settings.update(|s| {
                                        s.mining.fields.entry(kind).or_default().overwrite = checked;
                                    }))
                                />
                            </div>
                        }).collect_view()}
                    </div>
                </div>

                <Divider />

                <div class="ak-stack">
                    <h3 class="miiru-subsection-title">"Reference Decks (Known-Word Coverage)"</h3>
                    <For
                        each=move || {
                            let mut decks = catalog
                                .with(|c| c.as_ref().map(|c| c.decks.clone()).unwrap_or_default());
                            settings.with(|s| {
                                decks.extend(s.mining.reference_decks.keys().cloned());
                                decks.retain(|deck| deck != &s.mining.deck);
                            });
                            decks.sort();
                            decks.dedup();
                            decks
                        }
                        key=|deck| deck.clone()
                        children=move |deck| {
                            let checked_deck = deck.clone();
                            let toggle_deck = deck.clone();
                            let display_deck = deck.clone();
                            let value_deck = deck.clone();
                            let edit_deck = deck.clone();
                            view! {
                                <div class="miiru-field-map-row">
                                    <Checkbox
                                        label=display_deck
                                        checked=Signal::derive(move || settings.with(|s| s.mining.reference_decks.contains_key(&checked_deck)))
                                        on_change=Callback::new(move |checked| settings.update(|s| {
                                            if checked {
                                                s.mining.reference_decks.entry(toggle_deck.clone()).or_default();
                                            } else {
                                                s.mining.reference_decks.remove(&toggle_deck);
                                            }
                                        }))
                                    />
                                    <div class="miiru-flex-1">
                                        <Field label="Headword field">
                                            <input
                                                class="ak-input"
                                                placeholder="Detect automatically"
                                                disabled=move || !settings.with(|s| s.mining.reference_decks.contains_key(&value_deck))
                                                prop:value={
                                                    let deck = deck.clone();
                                                    move || settings.with(|s| s.mining.reference_decks.get(&deck).cloned().unwrap_or_default())
                                                }
                                                on:change=move |ev| settings.update(|s| {
                                                    if let Some(field) = s.mining.reference_decks.get_mut(&edit_deck) {
                                                        *field = event_target_value(&ev);
                                                    }
                                                })
                                            />
                                        </Field>
                                    </div>
                                </div>
                            }
                        }
                    />
                </div>

                <div class="ak-cluster">
                    <Button
                        variant=ButtonVariant::Primary
                        on_press=Callback::new(move |_| on_save.run(()))
                    >
                        <IconCheck size=15 />
                        <span>"Save Mining Settings"</span>
                    </Button>
                </div>
            </div>
        </Section>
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
        <select
            class="ak-input"
            disabled=move || disabled.get()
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
                    let label = name.clone();
                    view! {
                        <option value=name prop:selected=is_selected>{label}</option>
                    }
                }).collect_view()
            }}
        </select>
    }
}
