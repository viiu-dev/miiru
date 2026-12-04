use crate::{ButtonSize, NavMotion};
use leptos::prelude::*;

#[derive(Clone)]
pub struct PickerItem {
    pub value: String,
    pub label: String,
    pub color: Option<String>,
    /// Overrides the selected label color independently of the follower tint.
    pub selected_color: Option<String>,
    pub disabled: bool,
    pub icon: Option<fn() -> AnyView>,
}

impl PickerItem {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            color: None,
            selected_color: None,
            disabled: false,
            icon: None,
        }
    }

    #[must_use]
    pub fn with_color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    #[must_use]
    pub fn with_selected_color(mut self, color: impl Into<String>) -> Self {
        self.selected_color = Some(color.into());
        self
    }
}

/// A segmented radio group for choosing one value from a short list.
/// Each group in the same form needs a distinct name.
#[component]
pub fn SegmentedPicker(
    #[prop(into)] name: String,
    #[prop(into)] label: String,
    items: Vec<PickerItem>,
    #[prop(into)] selected: Signal<String>,
    #[prop(optional)] on_change: Option<Callback<String>>,
    #[prop(optional)] motion: NavMotion,
    #[prop(optional)] size: ButtonSize,
    #[prop(optional)] show_label: bool,
    #[prop(optional)] stretch: bool,
    #[prop(default = true)] drag_select: bool,
    #[prop(optional)] required: bool,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let items = items.into_iter().map(|item| {
        let value = item.value.clone();
        let is_selected = move || selected.read().as_str() == value;
        view! {
            <label class="ak-picker-option" data-ak-nav-item="" style:--ak-picker-color=item.color
                style:--ak-picker-option-selected=item.selected_color>
                <input type="radio" class="ak-visually-hidden" name=name.clone()
                    value=item.value checked=is_selected.clone() prop:checked=is_selected
                    disabled=item.disabled required=required
                    on:change=move |event| {
                        if event_target_checked(&event) && let Some(callback) = on_change {
                            callback.run(event_target_value(&event));
                        }
                    } />
                {item.icon.map(|icon| view! {
                    <span class="ak-picker-icon" aria-hidden="true">{icon()}</span>
                })}
                <span>{item.label}</span>
            </label>
        }
    }).collect_view();
    view! {
        <fieldset class=format!("ak-picker {class}") disabled=move || disabled.get()>
            <legend class=if show_label { "ak-picker-legend" } else { "ak-visually-hidden" }>{label}</legend>
            <div class="ak-nav ak-picker-track" data-ak-nav="picker" data-size=size.name()
                data-stretch=stretch.then_some("")
                data-follow-hover=motion.follow_hover.to_string()
                data-drag-select=drag_select.to_string()
                style:--ak-nav-enter=format!("{}ms", motion.entry_ms)
                style:--ak-nav-duration=format!("{}ms", motion.transition_ms)>
                {items}
            </div>
        </fieldset>
    }.into_any()
}
