mod controls;
mod customizer;
mod music;
mod sidebar;
mod timeline;

pub use controls::*;
pub use customizer::*;
pub use music::*;
pub use sidebar::*;
pub use timeline::*;

use leptos::{ev::MouseEvent, prelude::*};

/// Formats a media timestamp in seconds as `M:SS` or `H:MM:SS`.
pub fn format_player_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0:00".into();
    }
    let total = seconds.floor() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

/// Horizontal alignment of the floating action pill slot inside [`MediaPlayer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayerPillAlign {
    #[default]
    Start,
    End,
}

impl PlayerPillAlign {
    const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
        }
    }
}

/// Responsive media player shell with synchronized control dock, transparent subtitle
/// positioning wrapper, action feedback overlay, floating action pill, gesture overlays,
/// and modal slots.
#[component]
pub fn MediaPlayer(
    /// Media surface content (e.g. `<video>`, canvas, or preview frame).
    children: Children,
    #[prop(default = "Media player".into(), into)] label: String,
    /// Controls whether the bottom control dock is visible. Subtitles and floating pills
    /// smoothly shift in sync with this state.
    #[prop(default = true.into(), into)]
    controls_visible: Signal<bool>,
    #[prop(optional, into)] fullscreen: Signal<bool>,
    /// Fires when browser fullscreen changes (for example when exiting via `Escape`).
    #[prop(optional)]
    on_fullscreen_change: Option<Callback<bool>>,
    #[prop(optional, into)] pip: Signal<bool>,
    /// Synchronizes host state when the browser opens or closes Picture-in-Picture.
    #[prop(optional)]
    on_pip_change: Option<Callback<bool>>,
    /// Handles keys pressed inside the player, including in a Document Picture-in-Picture window.
    #[prop(optional)]
    on_key_down: Option<Callback<leptos::ev::KeyboardEvent>>,
    /// Horizontal placement of the floating action pill above the dock. Defaults to bottom-left (`Start`).
    #[prop(optional)]
    pill_align: PlayerPillAlign,
    /// Seconds to seek on left/right surface double-click. Defaults to `5.0`.
    #[prop(default = 5.0)]
    seek_step: f64,
    /// Temporary playback speed multiplier label shown during hold-to-speed gesture. Defaults to `2.0`.
    #[prop(default = 2.0)]
    hold_speed: f64,
    /// Fires on a single click on the media surface (not triggered by hold-to-speed or double-click seek).
    #[prop(optional)]
    on_surface_click: Option<Callback<()>>,
    /// Fires with a signed second delta on double-click (and rapid taps) on the left/right third of the media surface.
    #[prop(optional)]
    on_surface_seek: Option<Callback<f64>>,
    /// Fires with `true` when holding the primary button for ~300ms and `false` on release.
    #[prop(optional)]
    on_hold_speed: Option<Callback<bool>>,
    /// Transparent positioning wrapper for subtitles/captions synced with dock auto-hide.
    #[prop(optional, into)]
    subtitles: Option<ViewFn>,
    /// Bottom control dock slot (typically `PlayerTimeline` + `PlayerControlBar`).
    #[prop(optional, into)]
    controls: Option<ViewFn>,
    /// Center/overlay feedback slot (typically `PlayerFeedback`).
    #[prop(optional, into)]
    feedback: Option<ViewFn>,
    /// Floating action pill slot positioned cleanly above the control dock.
    #[prop(optional, into)]
    action_pill: Option<ViewFn>,
    /// Persistent informational modal slot (typically `PlayerInfoModal`).
    #[prop(optional, into)]
    modal: Option<ViewFn>,
    /// Status slot for existing callers using `PlayerToast`.
    #[prop(optional, into)]
    toast: Option<ViewFn>,
    /// Status notifications, typically a `PlayerNotification`.
    #[prop(optional, into)]
    notification: Option<ViewFn>,
    /// Hide controls after this many milliseconds of inactivity during video playback.
    /// Zero leaves visibility entirely to the host.
    #[prop(optional)]
    auto_hide_ms: u32,
    /// Removes the solid surface fill, border, and shadow behind the control dock while
    /// preserving legibility over light and dark media frames.
    #[prop(default = true.into(), into)]
    frameless_dock: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let safe_step = if seek_step.is_finite() && seek_step > 0.0 {
        seek_step
    } else {
        5.0
    };
    let safe_hold = if hold_speed.is_finite() && hold_speed > 0.0 {
        hold_speed
    } else {
        2.0
    };
    let hold_label = {
        let s = format!("{safe_hold:.2}");
        format!("{}×", s.trim_end_matches('0').trim_end_matches('.'))
    };
    let has_gestures =
        on_surface_click.is_some() || on_surface_seek.is_some() || on_hold_speed.is_some();

    view! {
        <div class=format!("ak-player {class}") role="region" aria-label=label
            data-ak-player=""
            data-pill-align=pill_align.name()
            data-seek-step=safe_step.to_string()
            data-auto-hide-ms=(auto_hide_ms > 0).then(|| auto_hide_ms.to_string())
            data-gestures=has_gestures.then_some("")
            data-controls-visible=move || controls_visible.get().then_some("")
            data-frameless-dock=move || frameless_dock.get().then_some("")
            data-fullscreen=move || fullscreen.get().then_some("")
            data-pip=move || pip.get().then_some("")
            on:keydown:capture=move |event| {
                if let Some(callback) = on_key_down {
                    callback.run(event);
                }
            }>
            <input type="checkbox" class="ak-visually-hidden" tabindex="-1" aria-hidden="true"
                data-ak-player-fs-sync=""
                checked=move || fullscreen.get()
                prop:checked=move || fullscreen.get()
                on:change:capture=move |event| {
                    if let Some(callback) = on_fullscreen_change {
                        callback.run(event_target_checked(&event));
                    }
                } />
            <input type="checkbox" class="ak-visually-hidden" tabindex="-1" aria-hidden="true"
                data-ak-player-pip-sync=""
                checked=move || pip.get()
                prop:checked=move || pip.get()
                on:change:capture=move |event| {
                    if let Some(callback) = on_pip_change {
                        callback.run(event_target_checked(&event));
                    }
                } />
            <input type="hidden" data-ak-player-gesture-input=""
                on:input:capture=move |event| {
                    let raw = event_target_value(&event);
                    if raw == "click" {
                        if let Some(cb) = on_surface_click {
                            cb.run(());
                        }
                    } else if let Some(delta_str) = raw.strip_prefix("seek|") {
                        if let Ok(delta) = delta_str.parse::<f64>()
                            && delta.is_finite()
                            && let Some(cb) = on_surface_seek
                        {
                            cb.run(delta);
                        }
                    } else if let Some(flag) = raw.strip_prefix("hold|") {
                        if let Some(cb) = on_hold_speed {
                            cb.run(flag == "1");
                        }
                    }
                } />
            <div class="ak-player-media" data-ak-player-media="">{children()}</div>
            <div class="ak-player-hold-badge" aria-live="polite" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1"
                    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="m13 6 6 6-6 6M5 6l6 6-6 6" />
                </svg>
                <span>{hold_label}</span>
            </div>
            <div class="ak-player-seek-pulse" data-side="left" data-ak-seek-pulse="left" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
                    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="m11 6-6 6 6 6M19 6l-6 6 6 6" />
                </svg>
                <span class="ak-player-seek-label" data-ak-seek-label=""></span>
            </div>
            <div class="ak-player-seek-pulse" data-side="right" data-ak-seek-pulse="right" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
                    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="m13 6 6 6-6 6M5 6l6 6-6 6" />
                </svg>
                <span class="ak-player-seek-label" data-ak-seek-label=""></span>
            </div>
            {subtitles.map(|slot| view! {
                <div class="ak-player-subtitles">{slot.run()}</div>
            })}
            {feedback.map(|slot| view! {
                <div class="ak-player-feedback-slot">{slot.run()}</div>
            })}
            {action_pill.map(|slot| view! {
                <div class="ak-player-pill-slot">{slot.run()}</div>
            })}
            {controls.map(|slot| view! {
                <div class="ak-player-dock" data-ak-player-dock="">{slot.run()}</div>
            })}
            {notification.or(toast).map(|slot| view! {
                <div class="ak-player-toast-slot">{slot.run()}</div>
            })}
            {modal.map(|slot| view! {
                <div class="ak-player-modal-slot">{slot.run()}</div>
            })}
        </div>
    }
    .into_any()
}

/// Playback action represented by [`PlayerFeedback`].
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerFeedbackEvent {
    Play,
    Pause,
    /// Relative seek delta in seconds (positive for forward, negative for backward).
    Seek(f64),
    /// Volume level (`0.0..=1.0`) and mute flag.
    Volume(f64, bool),
    /// Playback speed multiplier (e.g. `1.25`).
    Speed(f64),
    Custom {
        label: String,
        detail: Option<String>,
    },
}

/// Triggerable feedback payload. Increment `id` to replay the pulse on repeated actions.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerFeedbackState {
    pub id: u64,
    pub event: PlayerFeedbackEvent,
}

impl PlayerFeedbackState {
    pub fn new(id: u64, event: PlayerFeedbackEvent) -> Self {
        Self { id, event }
    }
}

/// Icon-only playback feedback and status notifications for indirect actions.
#[component]
pub fn PlayerFeedback(
    #[prop(into)] state: Signal<Option<PlayerFeedbackState>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let notification = Signal::derive(move || {
        state.with(|state| {
            let item = state.as_ref()?;
            let notice = match &item.event {
                PlayerFeedbackEvent::Speed(rate) => PlayerNotificationState::new(
                    item.id,
                    PlayerNotificationStatus::Info,
                    format!("{rate}×"),
                ),
                PlayerFeedbackEvent::Custom { label, detail } => {
                    let mut notice = PlayerNotificationState::new(
                        item.id,
                        PlayerNotificationStatus::Info,
                        label,
                    );
                    notice.detail.clone_from(detail);
                    notice
                }
                _ => return None,
            };
            Some(notice)
        })
    });

    view! {
        <div class=format!("ak-player-feedback {class}") data-ak-player-feedback=""
            data-ak-feedback-id=move || state.read().as_ref().map(|item| item.id.to_string())
            data-ak-feedback-volume=move || state.with(|item| {
                item.as_ref().is_some_and(|item| matches!(item.event, PlayerFeedbackEvent::Volume(..))).then_some("")
            })>
            {move || state.with(|state| {
                let event = &state.as_ref()?.event;
                let (kind, label, path) = match *event {
                    PlayerFeedbackEvent::Play => ("play", "Play", "M7 5v14l12-7z"),
                    PlayerFeedbackEvent::Pause => ("pause", "Pause", "M6 5h4v14H6zM14 5h4v14h-4z"),
                    PlayerFeedbackEvent::Seek(delta) if delta < 0.0 =>
                        ("left", "Rewind", "M11 5v14l-9-7zM21 5v14l-9-7z"),
                    PlayerFeedbackEvent::Seek(_) =>
                        ("right", "Fast forward", "M3 5v14l9-7zM13 5v14l9-7z"),
                    _ => return None,
                };
                let amount = if let PlayerFeedbackEvent::Seek(delta) = event {
                    let seconds = (delta.abs() * 100.0).round() / 100.0;
                    if !seconds.is_finite() || seconds == 0.0 {
                        return None;
                    }
                    Some(format!("{seconds} {}", if seconds == 1.0 { "second" } else { "seconds" }))
                } else {
                    None
                };
                let accessible_label = amount.as_ref().map_or_else(|| label.to_owned(), |amount| format!("{label} {amount}"));
                Some(view! {
                    <div class="ak-player-feedback-card" data-kind=kind data-ak-feedback-card=""
                        role="img" aria-label=accessible_label>
                        <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                            <path d=path />
                        </svg>
                        {amount.map(|amount| view! { <span class="ak-player-seek-label">{amount}</span> })}
                    </div>
                })
            })}
            <div class="ak-player-toast-slot">
                <PlayerNotification state=notification />
            </div>
        </div>
    }
    .into_any()
}

/// Animated floating action pill positioned above the player control dock (e.g. Skip Intro or Next Item).
#[component]
pub fn PlayerActionPill(
    #[prop(into)] label: Signal<String>,
    #[prop(default = true.into(), into)] visible: Signal<bool>,
    #[prop(optional, into)] detail: Option<Signal<Option<String>>>,
    #[prop(optional, into)] shortcut: Option<String>,
    #[prop(optional, into)] icon: Option<ViewFn>,
    #[prop(optional)] on_press: Option<Callback<MouseEvent>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <button type="button" class=format!("ak-player-pill {class}")
            data-visible=move || visible.get().then_some("")
            aria-hidden=move || (!visible.get()).then_some("true")
            tabindex=move || if visible.get() { "0" } else { "-1" }
            on:click:capture=move |event| {
                if visible.get() && let Some(callback) = on_press {
                    callback.run(event);
                }
            }>
            {icon.map(|slot| view! {
                <span class="ak-player-pill-icon" aria-hidden="true">{move || slot.run()}</span>
            })}
            <span class="ak-player-pill-label">
                <strong>{move || label.get()}</strong>
                {move || detail.and_then(|value| value.get()).map(|text| view! {
                    <small>{text}</small>
                })}
            </span>
            {shortcut.map(|key| view! { <kbd class="ak-player-kbd">{key}</kbd> })}
        </button>
    }
}

/// Persistent informational modal rendered inside [`MediaPlayer`] until explicitly dismissed
/// via its close button, clicking the backdrop, or pressing `Escape`.
#[component]
pub fn PlayerInfoModal(
    #[prop(into)] open: Signal<bool>,
    #[prop(into)] title: String,
    #[prop(optional, into)] subtitle: Option<String>,
    #[prop(optional)] on_close: Option<Callback<()>>,
    children: Children,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let dialog_label = title.clone();
    view! {
        <div class=format!("ak-player-modal {class}")
            role="dialog"
            aria-modal="true"
            aria-label=dialog_label
            data-ak-player-modal=""
            data-open=move || open.get().then_some("")
            aria-hidden=move || (!open.get()).then_some("true")>
            <div class="ak-player-modal-backdrop" data-ak-player-modal-backdrop=""
                on:click:capture=move |_| {
                    if let Some(callback) = on_close {
                        callback.run(());
                    }
                }></div>
            <div class="ak-player-modal-card">
                <header class="ak-player-modal-header">
                    <div class="ak-player-modal-titles">
                        <strong>{title}</strong>
                        {subtitle.map(|text| view! { <small>{text}</small> })}
                    </div>
                    <button type="button" class="ak-player-modal-close"
                        data-ak-player-modal-close=""
                        aria-label="Close"
                        tabindex=move || if open.get() { "0" } else { "-1" }
                        on:click:capture=move |_| {
                            if let Some(callback) = on_close {
                                callback.run(());
                            }
                        }>
                        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"
                            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="M18 6 6 18M6 6l12 12" />
                        </svg>
                    </button>
                </header>
                <div class="ak-player-modal-body">{children()}</div>
            </div>
        </div>
    }
    .into_any()
}

/// Visual status of [`PlayerToast`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayerToastStatus {
    #[default]
    Pending,
    Success,
    Error,
    Info,
}

impl PlayerToastStatus {
    const fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Success => "success",
            Self::Error => "error",
            Self::Info => "info",
        }
    }
}

/// Optional compact action button rendered inside [`PlayerToast`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerToastAction {
    pub key: String,
    pub label: String,
}

impl PlayerToastAction {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
        }
    }
}

/// Payload for [`PlayerToast`]. Keep `id` stable while transitioning from `Pending` to
/// `Success`/`Error` so the toast morphs seamlessly in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerToastState {
    pub id: u64,
    pub status: PlayerToastStatus,
    pub title: String,
    pub detail: Option<String>,
    pub actions: Vec<PlayerToastAction>,
    /// Auto-dismiss delay in milliseconds once in a non-pending state. `0` disables auto-dismiss.
    pub auto_dismiss_ms: u32,
}

impl PlayerToastState {
    pub fn new(id: u64, status: PlayerToastStatus, title: impl Into<String>) -> Self {
        Self {
            id,
            status,
            title: title.into(),
            detail: None,
            actions: Vec::new(),
            auto_dismiss_ms: 1000,
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn with_action(mut self, key: impl Into<String>, label: impl Into<String>) -> Self {
        self.actions.push(PlayerToastAction::new(key, label));
        self
    }

    #[must_use]
    pub fn with_auto_dismiss_ms(mut self, ms: u32) -> Self {
        self.auto_dismiss_ms = ms;
        self
    }
}

pub type PlayerNotificationState = PlayerToastState;
pub type PlayerNotificationStatus = PlayerToastStatus;
pub type PlayerNotificationAction = PlayerToastAction;

/// Status notification with an optional countdown, actions, and pending state.
#[component]
pub fn PlayerNotification(
    #[prop(into)] state: Signal<Option<PlayerNotificationState>>,
    #[prop(optional)] on_dismiss: Option<Callback<()>>,
    #[prop(optional)] on_action: Option<Callback<String>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let status_name = move || {
        state
            .read()
            .as_ref()
            .map(|s| s.status.name())
            .unwrap_or("idle")
    };
    let dismiss_ms = move || {
        state
            .read()
            .as_ref()
            .map(|s| {
                if s.status == PlayerToastStatus::Pending {
                    0
                } else {
                    s.auto_dismiss_ms
                }
            })
            .unwrap_or(0)
            .to_string()
    };
    let toast_key = move || {
        state
            .read()
            .as_ref()
            .map(|s| format!("{}:{}", s.id, s.status.name()))
            .unwrap_or_default()
    };

    view! {
        <div class=format!("ak-player-toast {class}")
            role="status"
            aria-live="polite"
            aria-atomic="true"
            data-ak-player-toast=""
            data-visible=move || state.read().is_some().then_some("")
            data-status=status_name
            data-toast-key=toast_key
            data-auto-dismiss-ms=dismiss_ms>
            <button type="button" class="ak-visually-hidden" tabindex="-1"
                data-ak-player-toast-dismiss=""
                on:click:capture=move |_| {
                    if let Some(callback) = on_dismiss {
                        callback.run(());
                    }
                }>"Dismiss status"</button>
            <div class="ak-player-toast-card">
                <span class="ak-player-toast-glyphs" aria-hidden="true">
                    <svg class="ak-player-toast-spinner" viewBox="0 0 24 24">
                        <circle class="ak-player-toast-ring-track" cx="12" cy="12" r="8.5" stroke-width="2.4" />
                        <circle class="ak-player-toast-ring-arc" cx="12" cy="12" r="8.5" stroke-width="2.4"
                            pathLength="100" stroke-dasharray="28 72" stroke-linecap="round" />
                    </svg>
                    <svg class="ak-player-toast-check" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                        stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round">
                        <path d="m5 12.5 4.5 4.5L19 7.5" />
                    </svg>
                    <svg class="ak-player-toast-error" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                        stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
                        <path d="M12 8v4.5m0 3.5h.01" />
                        <circle cx="12" cy="12" r="9" />
                    </svg>
                    <svg class="ak-player-toast-info" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                        stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
                        <circle cx="12" cy="12" r="9" />
                        <path d="M12 11v5m0-8h.01" />
                    </svg>
                </span>
                <div class="ak-player-toast-body">
                    <strong class="ak-player-toast-title">
                        {move || state.read().as_ref().map(|s| s.title.clone()).unwrap_or_default()}
                    </strong>
                    {move || state.read().as_ref().and_then(|s| s.detail.clone()).map(|text| view! {
                        <span class="ak-player-toast-sep" aria-hidden="true">"·"</span>
                        <small class="ak-player-toast-detail">{text}</small>
                    })}
                </div>
                {move || {
                    let actions = state.read().as_ref().map(|s| s.actions.clone()).unwrap_or_default();
                    (!actions.is_empty()).then(|| view! {
                        <div class="ak-player-toast-actions">
                            {actions.into_iter().map(|act| {
                                let key = act.key.clone();
                                view! {
                                    <button type="button" class="ak-player-toast-action"
                                        on:click:capture=move |_| {
                                            if let Some(callback) = on_action {
                                                callback.run(key.clone());
                                            }
                                        }>{act.label}</button>
                                }
                            }).collect_view()}
                        </div>
                    })
                }}
                <span class="ak-player-notification-countdown" aria-hidden="true"></span>
            </div>
        </div>
    }
    .into_any()
}

pub use PlayerNotification as PlayerToast;
pub use PlayerNotificationProps as PlayerToastProps;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_player_timestamps_cleanly() {
        assert_eq!(format_player_time(-4.0), "0:00");
        assert_eq!(format_player_time(f64::NAN), "0:00");
        assert_eq!(format_player_time(0.0), "0:00");
        assert_eq!(format_player_time(5.9), "0:05");
        assert_eq!(format_player_time(125.0), "2:05");
        assert_eq!(format_player_time(3661.0), "1:01:01");
    }
}
