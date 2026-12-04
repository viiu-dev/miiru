use crate::player::format_player_time;
use leptos::prelude::*;

/// A timestamped cue or transcript row rendered inside [`PlayerCueSidebar`].
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerCueItem {
    pub key: String,
    pub start: f64,
    pub end: Option<f64>,
    pub text: String,
    pub secondary_text: Option<String>,
}

impl PlayerCueItem {
    pub fn new(key: impl Into<String>, start: f64, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            start,
            end: None,
            text: text.into(),
            secondary_text: None,
        }
    }

    #[must_use]
    pub fn with_end(mut self, end: f64) -> Self {
        self.end = Some(end);
        self
    }

    #[must_use]
    pub fn with_secondary_text(mut self, text: impl Into<String>) -> Self {
        self.secondary_text = Some(text.into());
        self
    }
}

/// Compact inline action button rendered on each row of [`PlayerCueSidebar`].
#[derive(Clone)]
pub struct PlayerCueAction {
    pub key: String,
    pub label: String,
    pub icon: Option<fn() -> AnyView>,
}

impl PlayerCueAction {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: None,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: fn() -> AnyView) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Responsive layout shell pairing a [`crate::MediaPlayer`] with a collapsible [`PlayerCueSidebar`].
#[component]
pub fn PlayerLayout(
    children: Children,
    #[prop(optional, into)] sidebar: Option<ViewFn>,
    #[prop(default = false.into(), into)] sidebar_open: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <div class=format!("ak-player-layout {class}")
            data-sidebar-open=move || sidebar_open.get().then_some("")>
            <div class="ak-player-layout-main">{children()}</div>
            {sidebar.map(|slot| view! {
                <div class="ak-player-layout-side">{slot.run()}</div>
            })}
        </div>
    }
    .into_any()
}

/// Collapsible timestamped cue / transcript sidebar with count badge, clickable rows,
/// active-row highlight, smooth auto-scroll, and inline per-row action buttons.
#[component]
pub fn PlayerCueSidebar(
    #[prop(default = "Transcript".into(), into)] title: String,
    #[prop(into)] open: Signal<bool>,
    #[prop(into)] cues: Signal<Vec<PlayerCueItem>>,
    #[prop(optional, into)] active_key: Option<Signal<Option<String>>>,
    #[prop(optional, into)] row_actions: Signal<Vec<PlayerCueAction>>,
    #[prop(optional)] on_select: Option<Callback<PlayerCueItem>>,
    #[prop(optional)] on_row_action: Option<Callback<(String, String)>>,
    #[prop(optional)] on_close: Option<Callback<()>>,
    #[prop(default = "No cues available".into(), into)] empty_message: String,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let label = title.clone();
    view! {
        <aside class=format!("ak-player-sidebar {class}")
            aria-label=label
            data-ak-player-sidebar=""
            data-open=move || open.get().then_some("")
            aria-hidden=move || (!open.get()).then_some("true")>
            <header class="ak-player-sidebar-header">
                <div class="ak-player-sidebar-heading">
                    <strong>{title}</strong>
                    <span class="ak-player-sidebar-count">{move || cues.read().len()}</span>
                </div>
                {on_close.map(|cb| view! {
                    <button type="button" class="ak-player-modal-close"
                        aria-label="Close sidebar"
                        tabindex=move || if open.get() { "0" } else { "-1" }
                        on:click=move |_| cb.run(())>
                        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
                            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="M18 6 6 18M6 6l12 12" />
                        </svg>
                    </button>
                })}
            </header>
            <div class="ak-player-sidebar-list" role="list" data-ak-sidebar-list="">
                {move || {
                    let list = cues.get();
                    let actions = row_actions.get();
                    if list.is_empty() {
                        view! {
                            <div class="ak-player-sidebar-empty">{empty_message.clone()}</div>
                        }
                        .into_any()
                    } else {
                        list.into_iter().map(|cue| {
                            let cue_key_active = cue.key.clone();
                            let cue_key_select = cue.clone();
                            let is_active = move || {
                                active_key.is_some_and(|sig| {
                                    sig.read().as_deref() == Some(cue_key_active.as_str())
                                })
                            };
                            let cue_actions = actions.clone();
                            let cue_key_actions = cue.key.clone();
                            view! {
                                <div class="ak-player-cue-row"
                                    role="listitem"
                                    data-ak-cue-row=cue.key.clone()
                                    data-active=move || is_active().then_some("")>
                                    <button type="button" class="ak-player-cue-btn"
                                        tabindex=move || if open.get() { "0" } else { "-1" }
                                        on:click=move |_| {
                                            if let Some(cb) = on_select {
                                                cb.run(cue_key_select.clone());
                                            }
                                        }>
                                        <span class="ak-player-cue-time">{format_player_time(cue.start)}</span>
                                        <span class="ak-player-cue-content">
                                            <span class="ak-player-cue-text">{cue.text.clone()}</span>
                                            {cue.secondary_text.clone().map(|sub| view! {
                                                <small class="ak-player-cue-sub">{sub}</small>
                                            })}
                                        </span>
                                    </button>
                                    {(!cue_actions.is_empty()).then(|| view! {
                                        <div class="ak-player-cue-actions">
                                            {cue_actions.into_iter().map(|act| {
                                                let act_key = act.key.clone();
                                                let row_key = cue_key_actions.clone();
                                                view! {
                                                    <button type="button" class="ak-player-cue-action"
                                                        aria-label=act.label.clone()
                                                        data-ak-tip-text=act.label.clone()
                                                        tabindex=move || if open.get() { "0" } else { "-1" }
                                                        on:click=move |_| {
                                                            if let Some(cb) = on_row_action {
                                                                cb.run((row_key.clone(), act_key.clone()));
                                                            }
                                                        }>
                                                        {act.icon.map(|f| f())}
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    })}
                                </div>
                            }
                        }).collect_view().into_any()
                    }
                }}
            </div>
        </aside>
    }
    .into_any()
}
