use aikyatchi::{
    Button, ButtonSize, ButtonType, ButtonVariant, Field, Notice, PickerItem, Section,
    SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::shinchoku::CreateManualEntryRequest;

use crate::api;

const ENTRY_METRICS: [(&str, &str, &str); 9] = [
    ("watch_time", "Watching time", "hours"),
    ("listen_time", "Listening time", "hours"),
    ("read_time", "Reading time", "hours"),
    ("speak_time", "Speaking time", "hours"),
    ("write_time", "Writing time", "hours"),
    ("vocabulary", "Vocabulary", "count"),
    ("kanji", "Kanji", "count"),
    ("grammar", "Grammar", "percentage"),
    ("study_time", "Study time", "hours"),
];

fn unit_for_metric(key: &str) -> &'static str {
    ENTRY_METRICS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map_or("hours", |(_, _, unit)| *unit)
}

fn local_datetime_to_rfc3339(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(trimmed));
    if date.get_time().is_nan() {
        return None;
    }
    date.to_iso_string().as_string()
}

#[component]
pub(super) fn ManualEntryPanel(revision: RwSignal<u64>) -> impl IntoView {
    let metric = RwSignal::new("watch_time".to_string());
    let mode = RwSignal::new("add".to_string());
    let amount = RwSignal::new(String::new());
    let occurred_at = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let submitting = RwSignal::new(false);
    let feedback = RwSignal::new(None::<(bool, String)>);

    let mode_items = vec![
        PickerItem::new("add", "Add activity"),
        PickerItem::new("checkpoint", "Set total"),
    ];

    let on_submit = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        if submitting.get_untracked() {
            return;
        }
        let metric_key = metric.get_untracked();
        let unit = unit_for_metric(&metric_key);
        let is_checkpoint = unit != "percentage" && mode.get_untracked() == "checkpoint";
        let parsed = match amount.get_untracked().trim().parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => {
                feedback.set(Some((false, "Enter a valid number for amount.".into())));
                return;
            }
        };
        let raw_time = occurred_at.get_untracked();
        let timestamp = if raw_time.trim().is_empty() {
            None
        } else {
            match local_datetime_to_rfc3339(&raw_time) {
                Some(iso) => Some(iso),
                None => {
                    feedback.set(Some((false, "Enter a valid date and time.".into())));
                    return;
                }
            }
        };
        let note_text = note.get_untracked();
        let req = CreateManualEntryRequest {
            metric: metric_key,
            amount: parsed,
            occurred_at: timestamp,
            checkpoint: is_checkpoint,
            note: (!note_text.trim().is_empty()).then_some(note_text.trim().to_string()),
        };

        submitting.set(true);
        feedback.set(None);
        leptos::task::spawn_local(async move {
            let result = api::create_manual_entry(&req).await;
            let _ = submitting.try_set(false);
            match result {
                Ok(saved) => {
                    let _ = amount.try_set(String::new());
                    let _ = note.try_set(String::new());
                    let _ = occurred_at.try_set(String::new());
                    let _ = feedback.try_set(Some((
                        true,
                        format!("Logged {} for {}.", saved.amount, saved.metric.replace('_', " ")),
                    )));
                    let _ = revision.try_update(|n| *n += 1);
                }
                Err(error) => {
                    let _ = feedback.try_set(Some((false, error)));
                }
            }
        });
    };

    view! {
        <Section
            title="Log manual entry"
            description="Record activity or set a metric total directly in Shinchoku without leaving Miiru."
        >
            <form class="ak-stack" on:submit=on_submit>
                <div class="miiru-form-grid">
                    <Field label="Metric">
                        <select
                            class="ak-input"
                            prop:value=move || metric.get()
                            on:change=move |ev| metric.set(event_target_value(&ev))
                        >
                            {ENTRY_METRICS.into_iter().map(|(key, label, unit)| {
                                view! {
                                    <option value=key>{format!("{label} ({unit})")}</option>
                                }
                            }).collect_view()}
                        </select>
                    </Field>

                    <Field label="Amount">
                        <input
                            class="ak-input"
                            type="number"
                            min=move || if mode.get() == "checkpoint" || unit_for_metric(&metric.get()) == "percentage" { "0" } else { "0.01" }
                            max=move || if unit_for_metric(&metric.get()) == "percentage" { "100" } else { "1000000000" }
                            step=move || if unit_for_metric(&metric.get()) == "count" { "1" } else { "any" }
                            required
                            placeholder=move || match unit_for_metric(&metric.get()) {
                                "hours" => "Hours (e.g. 1.5)",
                                "percentage" => "Percentage (0–100)",
                                _ => "Count (e.g. 25)",
                            }
                            prop:value=move || amount.get()
                            on:input=move |ev| amount.set(event_target_value(&ev))
                        />
                    </Field>
                </div>

                <Show when=move || unit_for_metric(&metric.get()) != "percentage">
                    <SegmentedPicker
                        name="manual-entry-mode"
                        label="Entry type"
                        show_label=true
                        size=ButtonSize::Small
                        items=mode_items.clone()
                        selected=Signal::derive(move || mode.get())
                        on_change=Callback::new(move |value: String| mode.set(value))
                    />
                </Show>

                <div class="miiru-form-grid">
                    <Field label="Date & time (optional, defaults to now)">
                        <input
                            class="ak-input"
                            type="datetime-local"
                            prop:value=move || occurred_at.get()
                            on:input=move |ev| occurred_at.set(event_target_value(&ev))
                        />
                    </Field>

                    <Field label="Note (optional)">
                        <input
                            class="ak-input"
                            type="text"
                            maxlength="240"
                            placeholder="Optional context or title"
                            prop:value=move || note.get()
                            on:input=move |ev| note.set(event_target_value(&ev))
                        />
                    </Field>
                </div>

                {move || feedback.get().map(|(ok, message)| {
                    let tone = if ok { Tone::Success } else { Tone::Danger };
                    view! { <Notice tone=tone announce=true>{message}</Notice> }
                })}

                <div class="miiru-form-actions">
                    <Button
                        kind=ButtonType::Submit
                        variant=ButtonVariant::Primary
                        disabled=Signal::derive(move || submitting.get())
                    >
                        {move || if submitting.get() { "Saving…" } else { "Save entry" }}
                    </Button>
                </div>
            </form>
        </Section>
    }
}
