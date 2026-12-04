use leptos::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct SliderOptions {
    pub min: f64,
    pub max: f64,
    /// Use `None` for a continuous range.
    pub step: Option<f64>,
}

impl Default for SliderOptions {
    fn default() -> Self {
        Self {
            min: 0.0,
            max: 100.0,
            step: Some(1.0),
        }
    }
}

/// A native range input with a themed track and thumb.
#[component]
pub fn Slider(
    #[prop(into)] label: String,
    #[prop(into)] value: Signal<f64>,
    #[prop(optional)] options: SliderOptions,
    #[prop(optional, into)] name: Option<String>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional)] on_input: Option<Callback<f64>>,
    #[prop(optional)] on_change: Option<Callback<f64>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let min = if options.min.is_finite() {
        options.min
    } else {
        0.0
    };
    let max = if options.max.is_finite() {
        options.max.max(min)
    } else {
        100.0_f64.max(min)
    };
    let step = match options.step {
        Some(step) if step.is_finite() && step > 0.0 => step.to_string(),
        Some(_) => "1".into(),
        None => "any".into(),
    };
    let current = move || {
        let value = value.get();
        (if value.is_finite() {
            value.clamp(min, max)
        } else {
            min
        })
        .to_string()
    };
    view! {
        <label class=format!("ak-slider {class}")>
            <span>{label}</span>
            <input class="ak-slider-input" type="range" name=name
                min=min.to_string() max=max.to_string() step=step
                value=current prop:value=current disabled=move || disabled.get()
                on:input=move |event| {
                    if let Some(callback) = on_input && let Ok(value) = event_target_value(&event).parse::<f64>() {
                        callback.run(value);
                    }
                }
                on:change=move |event| {
                    if let Some(callback) = on_change && let Ok(value) = event_target_value(&event).parse::<f64>() {
                        callback.run(value);
                    }
                } />
        </label>
    }
}
