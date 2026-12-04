use aikyatchi::{
    Button, ButtonSize, ButtonType, ButtonVariant, Field, Notice, PickerItem, Section,
    SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::shinchoku::CreateManualEntryRequest;

use crate::api;
use crate::icons::{IconBookOpen, IconPlay, IconVolume2};

const ENTRY_METRICS: [(&str, &str, &str); 9] = [
    ("watch_time", "Watching", "hours"),
    ("listen_time", "Listening", "hours"),
    ("read_time", "Reading", "hours"),
    ("speak_time", "Speaking", "hours"),
    ("write_time", "Writing", "hours"),
    ("study_time", "Study time", "hours"),
    ("vocabulary", "Vocabulary", "count"),
    ("kanji", "Kanji", "count"),
    ("grammar", "Grammar", "percentage"),
];

fn metric_icon(key: &str) -> AnyView {
    match key {
        "watch_time" => view! { <IconPlay /> }.into_any(),
        "listen_time" => view! { <IconVolume2 /> }.into_any(),
        "read_time" | "vocabulary" => view! { <IconBookOpen /> }.into_any(),
        key => {
            let paths = match key {
                "kanji" => view! { <><path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z" />
  <path d="M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12" />
  <path d="M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17" /></> }.into_any(),
                "grammar" => view! { <><path d="M3 3v16a2 2 0 0 0 2 2h16" />
  <path d="m19 9-5 5-4-4-3 3" /></> }.into_any(),
                "write_time" => view! { <><path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7" />
  <path d="M16 5l3 3m2.5-5.5a2.12 2.12 0 0 0-3 0L9 12l-1 4 4-1 9.5-9.5a2.12 2.12 0 0 0 0-3Z" /></> }.into_any(),
                _ => view! { <><circle cx="12" cy="12" r="10" />
  <path d="M12 6v6l4 2" /></> }.into_any(),
            };
            view! { <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{paths}</svg> }.into_any()
        }
    }
}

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
        <Section title="Log activity">
            <form class="ak-stack miiru-entry-form" on:submit=on_submit>
                <div class="miiru-entry-groups">
                    {[("Immersion", &ENTRY_METRICS[..3]), ("Practice", &ENTRY_METRICS[3..6]), ("Knowledge", &ENTRY_METRICS[6..])].into_iter().map(|(group, items)| view! {
                    <fieldset class="miiru-metric-picker"><legend>{group}</legend>
                    <div>
                        {items.iter().copied().map(|(key, label, _)| view! {
                            <aikyatchi::ChoiceTile name="entry-metric" value=key label=label
                                checked=Signal::derive(move || metric.get()==key) on_select=Callback::new(move |_| metric.set(key.to_owned()))>
                                {metric_icon(key)}
                            </aikyatchi::ChoiceTile>
                        }).collect_view()}
                    </div>
                    </fieldset> }).collect_view()}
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
                    <label class="ak-field-label">
                        <span>{move || match unit_for_metric(&metric.get()) {
                            "hours" => "Hours", "percentage" => "Percentage (0–100)", _ => "Count",
                        }}</span>
                        <input
                            class="ak-input"
                            type="number"
                            min=move || if mode.get() == "checkpoint" || unit_for_metric(&metric.get()) == "percentage" { "0" } else { "0.01" }
                            max=move || if unit_for_metric(&metric.get()) == "percentage" { "100" } else { "1000000000" }
                            step=move || if unit_for_metric(&metric.get()) == "count" { "1" } else { "any" }
                            required
                            prop:value=move || amount.get()
                            on:input=move |ev| amount.set(event_target_value(&ev))
                        />
                    </label>
                    <Field label="When (blank uses now)">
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
