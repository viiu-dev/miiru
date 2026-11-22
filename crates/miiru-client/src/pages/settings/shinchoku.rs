use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, Field, Notice, PickerItem, Section,
    SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::AppSettings;

use crate::{api, icons::IconCheck};

#[component]
pub(super) fn ShinchokuSettings(
    settings: RwSignal<AppSettings>,
    on_save: Callback<()>,
) -> impl IntoView {
    let testing = RwSignal::new(false);
    let result = RwSignal::new(None::<Result<String, String>>);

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
                                "Tenset: Vocabulary (82%, 15,000), Kanji (11%, 2,136), Grammar (7%, 100%)."
                            } else {
                                "Viiset: Vocabulary (45%, 10,000), Immersion (40%, 1,500 h), Output (10%, 100 h), Grammar (5%, 100%)."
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
