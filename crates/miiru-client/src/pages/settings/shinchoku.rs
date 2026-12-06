use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, Field, Notice, PickerItem, Section,
    SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::{
    AppSettings,
    shinchoku::{ShinchokuSyncStatus, viiset_weights},
};

use crate::{api, icons::IconCheck};

#[component]
pub(super) fn ShinchokuSettings(
    settings: RwSignal<AppSettings>,
    on_save: Callback<()>,
) -> impl IntoView {
    let testing = RwSignal::new(false);
    let result = RwSignal::new(None::<Result<String, String>>);
    let sync_status = RwSignal::new(ShinchokuSyncStatus::default());
    let syncing_now = RwSignal::new(false);
    let sync_error = RwSignal::new(None::<String>);

    Effect::new(move |_| {
        let enabled = settings.with(|s| s.shinchoku.sync.any_enabled());
        if !enabled {
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(status) = api::fetch_shinchoku_sync_status().await {
                sync_status.try_set(status);
            }
        });
    });

    view! {
        <Section
            title="Shinchoku"
            description="Connect Miiru to your Shinchoku study tracker to sync watch time, vocabulary coverage, and mined card events."
        >
            <div class="ak-stack">
                <div class="miiru-form-grid">
                    <Field label="Server URL">
                        <input
                            class="ak-input"
                            type="url"
                            placeholder="http://localhost:1040"
                            prop:value=move || settings.get().shinchoku.url
                            on:input=move |ev| {
                                settings.update(|s| s.shinchoku.url = event_target_value(&ev));
                                result.set(None);
                            }
                        />
                    </Field>
                    <Field label="Username">
                        <input
                            class="ak-input"
                            type="text"
                            autocomplete="username"
                            prop:value=move || settings.get().shinchoku.username
                            on:input=move |ev| {
                                settings.update(|s| s.shinchoku.username = event_target_value(&ev));
                                result.set(None);
                            }
                        />
                    </Field>
                    <Field label="Password">
                        <input
                            class="ak-input"
                            type="password"
                            autocomplete="current-password"
                            prop:value=move || settings.get().shinchoku.password
                            on:input=move |ev| {
                                settings.update(|s| s.shinchoku.password = event_target_value(&ev));
                                result.set(None);
                            }
                        />
                    </Field>
                </div>

                <div class="ak-stack" style="gap: 8px;">
                    <SegmentedPicker
                        name="shinchoku-preset"
                        label="Progress Preset"
                        show_label=true
                        size=ButtonSize::Small
                        items=vec![
                            PickerItem::new("viiset", "Viiset"),
                            PickerItem::new("tenset", "Tenset"),
                        ]
                        selected=Signal::derive(move || {
                            settings.with(|s| s.shinchoku.normalized_preset().to_string())
                        })
                        on_change=Callback::new(move |value: String| {
                            settings.update(|s| {
                                s.shinchoku.preset = if value == "tenset" {
                                    "tenset".to_string()
                                } else {
                                    "viiset".to_string()
                                };
                            });
                        })
                    />
                    <p class="miiru-muted-note">
                        {move || {
                            if settings.with(|s| s.shinchoku.normalized_preset() == "tenset") {
                                "Tenset: Vocabulary (82%, 15,000), Kanji (11%, 2,136), Grammar (7%, 100%).".to_string()
                            } else {
                                let (v, i, o, g) = viiset_weights(
                                    settings.with(|s| s.shinchoku.use_grammar_trainer_stats),
                                );
                                format!("Viiset: Vocabulary ({v}%, 10,000), Immersion ({i}%, 1,500 h), Output ({o}%, 100 h), Grammar ({g}%, 100%).")
                            }
                        }}
                    </p>
                </div>

                <div class="ak-stack" style="gap: 8px;">
                    <Checkbox
                        label="Send playback and mining telemetry"
                        checked=Signal::derive(move || settings.get().shinchoku.send_telemetry)
                        on_change=Callback::new(move |checked| {
                            settings.update(|s| s.shinchoku.send_telemetry = checked);
                        })
                    />
                    <Checkbox
                        label="Send the watch-time metric"
                        checked=Signal::derive(move || settings.get().shinchoku.send_watch_time)
                        on_change=Callback::new(move |checked| {
                            settings.update(|s| s.shinchoku.send_watch_time = checked);
                        })
                    />
                </div>

                <div class="ak-stack" style="gap: 8px; padding-block-start: 8px; border-block-start: 1px solid var(--ak-border);">
                    <Checkbox
                        label="Enable cross-device sync"
                        checked=Signal::derive(move || settings.get().shinchoku.sync.enabled)
                        on_change=Callback::new(move |checked| {
                            settings.update(|s| {
                                s.shinchoku.sync.enabled = checked;
                                if checked
                                    && !s.shinchoku.sync.library
                                    && !s.shinchoku.sync.mining
                                    && !s.shinchoku.sync.study
                                {
                                    s.shinchoku.sync.library = true;
                                    s.shinchoku.sync.mining = true;
                                    s.shinchoku.sync.study = true;
                                }
                            });
                        })
                    />
                    <Show when=move || settings.get().shinchoku.sync.enabled>
                        <div class="ak-stack" style="gap: 6px; padding-inline-start: 1.4rem;">
                            <Checkbox
                                label="Library & playback"
                                checked=Signal::derive(move || settings.get().shinchoku.sync.library)
                                on_change=Callback::new(move |checked| {
                                    settings.update(|s| s.shinchoku.sync.library = checked);
                                })
                            />
                            <Checkbox
                                label="Mined words & bookmarks"
                                checked=Signal::derive(move || settings.get().shinchoku.sync.mining)
                                on_change=Callback::new(move |checked| {
                                    settings.update(|s| s.shinchoku.sync.mining = checked);
                                })
                            />
                            <Checkbox
                                label="Study progress"
                                checked=Signal::derive(move || settings.get().shinchoku.sync.study)
                                on_change=Callback::new(move |checked| {
                                    settings.update(|s| s.shinchoku.sync.study = checked);
                                })
                            />
                            <div class="ak-cluster" style="gap: 10px; align-items: center; padding-block-start: 4px;">
                                <Button
                                    size=ButtonSize::Small
                                    variant=ButtonVariant::Ghost
                                    disabled=Signal::derive(move || {
                                        syncing_now.get()
                                            || !settings.with(|s| {
                                                s.shinchoku.is_configured()
                                                    && s.shinchoku.sync.any_enabled()
                                            })
                                    })
                                    on_press=Callback::new(move |_| {
                                        syncing_now.set(true);
                                        sync_error.set(None);
                                        leptos::task::spawn_local(async move {
                                            match api::trigger_shinchoku_sync().await {
                                                Ok(st) => {
                                                    sync_status.try_set(st);
                                                }
                                                Err(err) => {
                                                    sync_error.try_set(Some(err));
                                                }
                                            }
                                            syncing_now.try_set(false);
                                        });
                                    })
                                >
                                    {move || if syncing_now.get() { "Syncing…" } else { "Sync now" }}
                                </Button>
                                <span class="miiru-muted-note">
                                    {move || {
                                        if let Some(err) = sync_error.get() {
                                            return err;
                                        }
                                        let st = sync_status.get();
                                        if let Some(err) = st.last_error {
                                            err
                                        } else if let Some(ts) = st.last_synced_at {
                                            format!("Last synced {ts}")
                                        } else if !st.pending_categories.is_empty() {
                                            format!("Pending: {}", st.pending_categories.join(", "))
                                        } else {
                                            "Not synced yet".to_string()
                                        }
                                    }}
                                </span>
                            </div>
                        </div>
                    </Show>
                </div>

                <div class="ak-cluster">
                    <Button
                        variant=ButtonVariant::Secondary
                        disabled=Signal::derive(move || {
                            testing.get() || !settings.get().shinchoku.is_configured()
                        })
                        on_press=Callback::new(move |_| {
                            let config = settings.get_untracked().shinchoku;
                            testing.set(true);
                            result.set(None);
                            leptos::task::spawn_local(async move {
                                let response = api::test_shinchoku(&config).await;
                                if settings.try_get_untracked().is_some_and(|s| s.shinchoku == config) {
                                    result.try_set(Some(response.map(|name| format!("Connected as {name}."))));
                                }
                                testing.try_set(false);
                            });
                        })
                    >
                        {move || if testing.get() { "Testing…" } else { "Test Connection" }}
                    </Button>
                    <Button
                        variant=ButtonVariant::Primary
                        on_press=Callback::new(move |_| on_save.run(()))
                    >
                        <IconCheck size=15 />
                        <span>"Save Shinchoku Settings"</span>
                    </Button>
                </div>

                {move || result.get().map(|status| match status {
                    Ok(msg) => view! { <Notice tone=Tone::Success announce=true>{msg}</Notice> },
                    Err(msg) => view! { <Notice tone=Tone::Danger announce=true>{msg}</Notice> },
                })}
            </div>
        </Section>
    }
}
