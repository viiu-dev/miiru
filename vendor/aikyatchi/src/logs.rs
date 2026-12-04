use crate::{EmptyState, Tone};
use leptos::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LogEntry {
    pub key: String,
    pub title: String,
    pub detail: Option<String>,
    pub time: Option<String>,
    /// Machine-readable ISO 8601 time. Pair with a display value in `time`.
    pub datetime: Option<String>,
    pub category: Option<String>,
    pub source: Option<String>,
    pub href: Option<String>,
    pub tone: Tone,
}

impl LogEntry {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            detail: None,
            time: None,
            datetime: None,
            category: None,
            source: None,
            href: None,
            tone: Tone::Neutral,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogOptions {
    pub compact: bool,
    pub animate: bool,
    pub animation_ms: u32,
    pub show_time: bool,
    pub show_source: bool,
    pub show_category: bool,
    pub empty_title: String,
    pub empty_description: Option<String>,
}

impl Default for LogOptions {
    fn default() -> Self {
        Self {
            compact: true,
            animate: true,
            animation_ms: 220,
            show_time: true,
            show_source: true,
            show_category: true,
            empty_title: "No events to show".into(),
            empty_description: None,
        }
    }
}

/// A chronological or filtered list in the order supplied by the caller.
#[component]
pub fn LogView(
    #[prop(into)] entries: Signal<Vec<LogEntry>>,
    #[prop(default = "Activity log".into(), into)] label: String,
    #[prop(optional)] options: LogOptions,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let LogOptions {
        compact,
        animate,
        animation_ms,
        show_time,
        show_source,
        show_category,
        empty_title,
        empty_description,
    } = options;
    view! {
        <div class=format!("ak-log {class}") data-compact=compact.then_some("")
            data-ak-log=animate.then_some(animation_ms.to_string())>
            <div data-ak-log-content="">
            <Show when=move || !entries.read().is_empty() fallback=move || match &empty_description {
                Some(description) => view! { <EmptyState title=empty_title.clone() description=description.clone() /> }.into_any(),
                None => view! { <EmptyState title=empty_title.clone() /> }.into_any(),
            }>
                <ul aria-label=label.clone()>
                    <For each=move || entries.get() key=|entry| entry.clone()
                        children=move |entry| {
                            view! {
                                <li class="ak-log-row" data-tone=entry.tone.name()>
                                    <span class="ak-log-marker" aria-hidden="true"></span>
                                    <div class="ak-log-content">
                                        <div class="ak-log-heading">
                                            <strong>{match entry.href {
                                                Some(href) => view! { <a class="ak-link" href=href>{entry.title}</a> }.into_any(),
                                                None => entry.title.into_any(),
                                            }}</strong>
                                            {entry.category.filter(|_| show_category).map(|text| view! {
                                                <span class="ak-badge">{text}</span>
                                            })}
                                        </div>
                                        {entry.detail.map(|text| view! { <p>{text}</p> })}
                                    </div>
                                    <div class="ak-log-meta">
                                        {entry.time.filter(|_| show_time).map(|text| view! {
                                            <time datetime=entry.datetime>{text}</time>
                                        })}
                                        {entry.source.filter(|_| show_source).map(|text| view! { <span>{text}</span> })}
                                    </div>
                                </li>
                            }
                        }
                    />
                </ul>
            </Show>
            </div>
        </div>
    }
}
