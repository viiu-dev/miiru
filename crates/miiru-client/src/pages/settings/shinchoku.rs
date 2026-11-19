use leptos::prelude::*;
use miiru_shared::AppSettings;

use crate::api;

#[component]
pub(super) fn ShinchokuSettings(
    settings: RwSignal<AppSettings>,
    save: Callback<()>,
    saving: RwSignal<bool>,
) -> impl IntoView {
    let testing = RwSignal::new(false);
    let result = RwSignal::new(None::<Result<String, String>>);

    view! {
        <section class="card">
            <h2 class="section-title">"Shinchoku"</h2>
            <p class="page-subtitle">"Connect your account to view learning statistics and choose the activity Miiru uploads."</p>

            <div class="form-grid">
                <label class="field field-wide">
                    <span class="field-label">"Server URL"</span>
                    <input
                        class="input" type="url" placeholder="http://localhost:1040"
                        prop:value=move || settings.get().shinchoku.url
                        on:input=move |ev| {
                            settings.update(|s| s.shinchoku.url = event_target_value(&ev));
                            result.set(None);
                        }
                    />
                </label>
                <label class="field">
                    <span class="field-label">"Username"</span>
                    <input
                        class="input" type="text" autocomplete="username"
                        prop:value=move || settings.get().shinchoku.username
                        on:input=move |ev| {
                            settings.update(|s| s.shinchoku.username = event_target_value(&ev));
                            result.set(None);
                        }
                    />
                </label>
                <label class="field">
                    <span class="field-label">"Password"</span>
                    <input
                        class="input" type="password" autocomplete="current-password"
                        prop:value=move || settings.get().shinchoku.password
                        on:input=move |ev| {
                            settings.update(|s| s.shinchoku.password = event_target_value(&ev));
                            result.set(None);
                        }
                    />
                </label>
                <label class="field field-wide">
                    <span class="checkbox-label">
                        <input
                            type="checkbox"
                            prop:checked=move || settings.get().shinchoku.send_telemetry
                            on:change=move |ev| settings.update(|s| s.shinchoku.send_telemetry = event_target_checked(&ev))
                        />
                        "Send playback and mining telemetry"
                    </span>
                    <span class="page-subtitle">"Includes playback settings, subtitle word and kanji counts, pauses, and mined terms with example sentences and source links."</span>
                </label>
                <label class="field field-wide">
                    <span class="checkbox-label">
                        <input
                            type="checkbox"
                            prop:checked=move || settings.get().shinchoku.send_watch_time
                            on:change=move |ev| settings.update(|s| s.shinchoku.send_watch_time = event_target_checked(&ev))
                        />
                        "Send the watch-time metric"
                    </span>
                    <span class="page-subtitle">"Adds Miiru watching hours to Japanese learning progress. Enable this if Miiru is your only tracker for those hours."</span>
                </label>
            </div>
            <div class="action-row">
                <button
                    type="button" class="btn btn-secondary"
                    disabled=move || testing.get()
                    on:click=move |_| {
                        let config = settings.get_untracked().shinchoku;
                        testing.set(true);
                        result.set(None);
                        leptos::task::spawn_local(async move {
                            let response = api::test_shinchoku(&config).await;
                            if settings.try_get_untracked().is_some_and(|saved| saved.shinchoku == config) {
                                result.try_set(Some(response.map(|name| format!("Connected as {name}."))));
                            }
                            testing.try_set(false);
                        });
                    }
                >
                    {move || if testing.get() { "Testing…" } else { "Test Connection" }}
                </button>
                <button
                    type="button" class="btn btn-primary"
                    disabled=move || saving.get()
                    on:click=move |_| save.run(())
                >
                    "Save Shinchoku Settings"
                </button>
            </div>
            {move || result.get().map(|response| {
                let (class, message) = match response {
                    Ok(message) => ("alert alert-success", message),
                    Err(message) => ("alert alert-danger", message),
                };
                view! { <p class=class role="status">{message}</p> }
            })}
        </section>
    }
}
