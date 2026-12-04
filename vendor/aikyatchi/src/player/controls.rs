use crate::player::format_player_time;
use leptos::{ev::MouseEvent, prelude::*};

/// Overflow priority for controls inside [`PlayerControlBar`].
/// `Secondary` controls automatically move into [`PlayerSettingsPopover`] when the bar narrows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayerControlPriority {
    Primary,
    #[default]
    Secondary,
}

impl PlayerControlPriority {
    const fn name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
        }
    }
}

/// Single-row grouped player control bar with left and right regions and automatic overflow.
#[component]
pub fn PlayerControlBar(
    #[prop(optional)] children: Option<Children>,
    #[prop(optional, into)] left: Option<ViewFn>,
    #[prop(optional, into)] right: Option<ViewFn>,
    #[prop(default = "Playback controls".into(), into)] label: String,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <div class=format!("ak-player-bar {class}") role="toolbar" aria-label=label data-ak-player-bar="">
            {left.map(|slot| view! {
                <div class="ak-player-bar-region" data-region="left">{slot.run()}</div>
            })}
            {children.map(|content| content())}
            {right.map(|slot| view! {
                <div class="ak-player-bar-region" data-region="right">{slot.run()}</div>
            })}
        </div>
    }
}

/// Groups related controls inside [`PlayerControlBar`].
#[component]
pub fn PlayerControlGroup(
    children: Children,
    #[prop(optional, into)] label: Option<String>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <div class=format!("ak-player-group {class}") role="group" aria-label=label>
            {children()}
        </div>
    }
}

/// Crisp vertical separator between control groups inside [`PlayerControlBar`].
#[component]
pub fn PlayerControlSeparator(#[prop(optional, into)] class: String) -> impl IntoView {
    view! { <span class=format!("ak-player-sep {class}") role="separator" aria-orientation="vertical"></span> }
}

/// Icon or compact label control button for [`PlayerControlBar`] with tactile micro-animations
/// and an optional keyboard-shortcut tooltip.
#[component]
pub fn PlayerControlButton(
    #[prop(into)] label: Signal<String>,
    #[prop(optional, into)] icon: Option<ViewFn>,
    #[prop(optional)] children: Option<Children>,
    #[prop(optional, into)] tooltip: Option<Signal<String>>,
    #[prop(optional, into)] shortcut: Option<String>,
    #[prop(optional, into)] active: Option<Signal<bool>>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional)] settings_trigger: bool,
    #[prop(optional)] priority: PlayerControlPriority,
    #[prop(optional)] on_press: Option<Callback<MouseEvent>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let tip_text = move || tooltip.map(|t| t.get()).unwrap_or_else(|| label.get());
    let overflow_label = move || tooltip.map(|t| t.get()).unwrap_or_else(|| label.get());
    let has_shortcut = shortcut.is_some();
    let show_tip = tooltip.is_some() || has_shortcut || children.is_none();
    let effective_priority = if settings_trigger {
        PlayerControlPriority::Primary
    } else {
        priority
    };
    let overflow_shortcut = shortcut.clone();
    view! {
        <span class="ak-player-btn-wrap"
            data-ak-overflow-item=""
            data-overflow-priority=effective_priority.name()>
            <button type="button" class=format!("ak-player-btn {class}")
                aria-label=move || label.get()
                aria-pressed=move || (!settings_trigger).then_some(active).flatten()
                    .map(|v| if v.get() { "true" } else { "false" })
                aria-expanded=move || settings_trigger.then(|| {
                    if active.is_some_and(|v| v.get()) { "true" } else { "false" }
                })
                aria-haspopup=settings_trigger.then_some("dialog")
                data-active=move || active.and_then(|v| v.get().then_some(""))
                data-ak-player-settings-trigger=settings_trigger.then_some("")
                disabled=move || disabled.get()
                on:click:capture=move |event| {
                    if let Some(callback) = on_press {
                        callback.run(event);
                    }
                }>
                {icon.map(|slot| view! {
                    <span class="ak-player-btn-icon" aria-hidden="true">{move || slot.run()}</span>
                })}
                {children.map(|content| content())}
                <span class="ak-player-overflow-label">{overflow_label}</span>
                {overflow_shortcut.map(|key| view! {
                    <kbd class="ak-player-kbd ak-player-overflow-kbd">{key}</kbd>
                })}
            </button>
            {show_tip.then(|| view! {
                <span class="ak-tooltip ak-player-tooltip" role="tooltip">
                    <span>{tip_text}</span>
                    {shortcut.clone().map(|key| view! { <kbd class="ak-player-kbd">{key}</kbd> })}
                </span>
            })}
        </span>
    }
}

/// Stateful visual progression for [`PlayerActionButton`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayerActionState {
    #[default]
    Idle,
    Pending,
    Success,
    Error,
}

impl PlayerActionState {
    const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Pending => "pending",
            Self::Success => "success",
            Self::Error => "error",
        }
    }
}

/// Stateful control button for async capture, bookmark, or sync actions inside [`PlayerControlBar`].
/// Smoothly morphs between `Idle`, `Pending` (loading ring), `Success` (check pulse), and `Error`.
#[component]
pub fn PlayerActionButton(
    #[prop(into)] label: Signal<String>,
    #[prop(into)] state: Signal<PlayerActionState>,
    #[prop(optional, into)] icon: Option<ViewFn>,
    #[prop(optional, into)] tooltip: Option<Signal<String>>,
    #[prop(optional, into)] shortcut: Option<String>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional)] priority: PlayerControlPriority,
    #[prop(optional)] on_press: Option<Callback<MouseEvent>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let tip_text = move || tooltip.map(|t| t.get()).unwrap_or_else(|| label.get());
    let overflow_label = move || tooltip.map(|t| t.get()).unwrap_or_else(|| label.get());
    let overflow_shortcut = shortcut.clone();
    view! {
        <span class="ak-player-btn-wrap"
            data-ak-overflow-item=""
            data-overflow-priority=priority.name()>
            <button type="button" class=format!("ak-player-btn ak-player-action-btn {class}")
                aria-label=move || label.get()
                aria-busy=move || (state.get() == PlayerActionState::Pending).then_some("true")
                data-state=move || state.get().name()
                disabled=move || disabled.get() || state.get() == PlayerActionState::Pending
                on:click:capture=move |event| {
                    if let Some(callback) = on_press {
                        callback.run(event);
                    }
                }>
                <span class="ak-player-btn-icon ak-player-action-glyphs" aria-hidden="true">
                    <span class="ak-player-action-idle">
                        {match icon {
                            Some(slot) => view! { {move || slot.run()} }.into_any(),
                            None => view! {
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"
                                    stroke-linecap="round" stroke-linejoin="round">
                                    <path d="M12 5v14M5 12h14" />
                                </svg>
                            }.into_any(),
                        }}
                    </span>
                    <svg class="ak-player-action-spinner" viewBox="0 0 24 24">
                        <circle class="ak-player-action-ring-track" cx="12" cy="12" r="8.5" stroke-width="2.4" />
                        <circle class="ak-player-action-ring-arc" cx="12" cy="12" r="8.5" stroke-width="2.4"
                            pathLength="100" stroke-dasharray="28 72" stroke-linecap="round" />
                    </svg>
                    <svg class="ak-player-action-check" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                        stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round">
                        <path d="m5 12.5 4.5 4.5L19 7.5" />
                    </svg>
                    <svg class="ak-player-action-error" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                        stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
                        <path d="M18 6 6 18M6 6l12 12" />
                    </svg>
                </span>
                <span class="ak-player-overflow-label">{overflow_label}</span>
                {overflow_shortcut.map(|key| view! {
                    <kbd class="ak-player-kbd ak-player-overflow-kbd">{key}</kbd>
                })}
            </button>
            <span class="ak-tooltip ak-player-tooltip" role="tooltip">
                <span>{tip_text}</span>
                {shortcut.map(|key| view! { <kbd class="ak-player-kbd">{key}</kbd> })}
            </span>
        </span>
    }
}

/// Interactive tabular-numeral elapsed / total time readout for [`PlayerControlBar`].
/// Clicking toggles between elapsed time (`14:28 / 23:44`) and remaining time (`-9:16 / 23:44`).
#[component]
pub fn PlayerTimeDisplay(
    #[prop(into)] current_time: Signal<f64>,
    #[prop(into)] duration: Signal<f64>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let show_remaining = RwSignal::new(false);
    let primary_text = move || {
        let cur = current_time.get();
        let dur = duration.get();
        if show_remaining.get() {
            let rem = if cur.is_finite() && dur.is_finite() {
                (dur - cur).max(0.0)
            } else {
                0.0
            };
            format!("-{}", format_player_time(rem))
        } else {
            format_player_time(cur)
        }
    };
    view! {
        <button type="button" class=format!("ak-player-time {class}")
            data-ak-player-time=""
            aria-label=move || if show_remaining.get() {
                "Remaining playback time; click to show elapsed time"
            } else {
                "Elapsed playback time; click to show remaining time"
            }
            data-ak-tip-text=move || if show_remaining.get() {
                "Click to show elapsed time"
            } else {
                "Click to show remaining time"
            }
            data-remaining=move || show_remaining.get().then_some("")
            on:click:capture=move |_| show_remaining.update(|rem| *rem = !*rem)>
            <span class="ak-player-time-current">{primary_text}</span>
            <span class="ak-player-time-sep" aria-hidden="true">"/"</span>
            <span class="ak-player-time-total">{move || format_player_time(duration.get())}</span>
        </button>
    }
}

/// Collapsible volume control: mute button with a slider that smoothly expands on hover or focus
/// and collapses cleanly when idle.
#[component]
pub fn PlayerVolumeControl(
    /// Volume level from `0.0` to `1.0`.
    #[prop(into)]
    volume: Signal<f64>,
    #[prop(optional, into)] muted: Signal<bool>,
    #[prop(optional)] on_volume_change: Option<Callback<f64>>,
    #[prop(optional)] on_mute_toggle: Option<Callback<()>>,
    #[prop(default = Some("M".into()), into)] shortcut: Option<String>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let effective = Memo::new(move |_| {
        if muted.get() {
            0.0
        } else {
            let v = volume.get();
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        }
    });

    let mute_label = Signal::derive(move || {
        if effective.get() <= 0.001 {
            "Unmute".to_owned()
        } else {
            "Mute".to_owned()
        }
    });

    let speaker_icon = move || {
        let level = effective.get();
        if level <= 0.001 {
            view! {
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85"
                    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M11 5 6 9H3v6h3l5 4zM22 9l-6 6M16 9l6 6" />
                </svg>
            }
            .into_any()
        } else if level < 0.5 {
            view! {
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85"
                    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M11 5 6 9H3v6h3l5 4zM15.5 8.5a5 5 0 0 1 0 7" />
                </svg>
            }
            .into_any()
        } else {
            view! {
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85"
                    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M11 5 6 9H3v6h3l5 4zM15.5 8.5a5 5 0 0 1 0 7M18.8 5.8a9 9 0 0 1 0 12.4" />
                </svg>
            }
            .into_any()
        }
    };

    view! {
        <div class=format!("ak-player-volume {class}") data-ak-player-volume="">
            <span class="ak-player-btn-wrap">
                <button type="button" class="ak-player-btn"
                    aria-label=move || mute_label.get()
                    aria-pressed=move || if muted.get() { "true" } else { "false" }
                    disabled=move || disabled.get()
                    on:click:capture=move |_| {
                        if let Some(callback) = on_mute_toggle {
                            callback.run(());
                        }
                    }>
                    <span class="ak-player-btn-icon" aria-hidden="true">{speaker_icon}</span>
                </button>
                <span class="ak-tooltip ak-player-tooltip" role="tooltip">
                    <span>{move || mute_label.get()}</span>
                    {shortcut.map(|key| view! { <kbd class="ak-player-kbd">{key}</kbd> })}
                </span>
            </span>
            <div class="ak-player-volume-tray">
                <div class="ak-player-volume-inner">
                    <input type="range" class="ak-player-volume-slider"
                        aria-label="Volume"
                        aria-valuetext=move || format!("{}%", (effective.get() * 100.0).round() as u32)
                        min="0" max="1" step="0.01"
                        value=move || format!("{:.2}", effective.get())
                        prop:value=move || format!("{:.2}", effective.get())
                        disabled=move || disabled.get()
                        style:--ak-volume-fill=move || format!("{:.1}%", effective.get() * 100.0)
                        on:input:capture=move |event| {
                            if let Ok(value) = event_target_value(&event).parse::<f64>()
                                && value.is_finite()
                                && let Some(callback) = on_volume_change
                            {
                                callback.run(value.clamp(0.0, 1.0));
                            }
                        } />
                </div>
            </div>
        </div>
    }
}

/// A selectable quality/resolution option inside [`PlayerSettingsPopover`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerQualityOption {
    pub key: String,
    pub label: String,
    pub detail: Option<String>,
}

impl PlayerQualityOption {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            detail: None,
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// A boolean toggle switch rendered inside [`PlayerSettingsPopover`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSettingToggle {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub checked: bool,
    pub disabled: bool,
}

impl PlayerSettingToggle {
    pub fn new(key: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: None,
            checked,
            disabled: false,
        }
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// An action button rendered inside [`PlayerSettingsPopover`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSettingAction {
    pub key: String,
    pub label: String,
    pub detail: Option<String>,
    pub shortcut: Option<String>,
}

impl PlayerSettingAction {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            detail: None,
            shortcut: None,
        }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
}

/// Bounds and arrow increment for the editable playback speed control.
#[derive(Clone, Copy, Debug)]
pub struct PlayerSpeedOptions {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Default for PlayerSpeedOptions {
    fn default() -> Self {
        Self {
            min: 0.05,
            max: 10.0,
            step: 0.25,
        }
    }
}

impl PlayerSpeedOptions {
    fn normalized(self) -> Self {
        let defaults = Self::default();
        let positive = |value: f64, default| {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                default
            }
        };
        let min = positive(self.min, defaults.min);
        let max = positive(self.max, defaults.max).max(min);
        let step = positive(self.step, defaults.step);
        Self { min, max, step }
    }

    fn nudge(self, rate: f64, direction: f64) -> f64 {
        let position = rate.clamp(self.min, self.max) / self.step;
        let nearest = position.round();
        let tick = if (position - nearest).abs() <= position.abs() * 4.0 * f64::EPSILON {
            nearest + direction
        } else if direction < 0.0 {
            position.floor()
        } else {
            position.ceil()
        };
        let candidate = tick * self.step;
        let precision = self
            .step
            .to_string()
            .split_once('.')
            .map_or(0, |(_, fractional)| fractional.len());
        let rounded = format!("{candidate:.precision$}")
            .parse::<f64>()
            .unwrap_or(candidate);
        if rounded.is_nan() {
            return if direction < 0.0 { self.min } else { self.max };
        }
        rounded.clamp(self.min, self.max)
    }
}

/// Animated settings popover anchored to [`PlayerControlBar`].
///
/// Supports playback speed selection, toggle switches, action items, and an optional
/// quality/resolution selector that only renders when 2 or more quality options are provided.
#[component]
pub fn PlayerSettingsPopover(
    #[prop(into)] open: Signal<bool>,
    #[prop(default = "Player settings".into(), into)] label: String,
    #[prop(optional)] on_close: Option<Callback<()>>,
    #[prop(default = 1.0.into(), into)] speed: Signal<f64>,
    /// An empty list hides the playback speed control.
    #[prop(default = vec![0.5, 0.75, 1.0, 1.25, 1.5, 2.0])]
    speeds: Vec<f64>,
    #[prop(optional)] speed_options: PlayerSpeedOptions,
    #[prop(optional)] on_speed_change: Option<Callback<f64>>,
    /// Quality/resolution options. This section is omitted when fewer than 2 options are given.
    #[prop(optional, into)]
    qualities: Signal<Vec<PlayerQualityOption>>,
    #[prop(optional, into)] quality: Option<Signal<String>>,
    #[prop(optional)] on_quality_change: Option<Callback<String>>,
    #[prop(optional, into)] toggles: Signal<Vec<PlayerSettingToggle>>,
    #[prop(optional)] on_toggle: Option<Callback<(String, bool)>>,
    #[prop(optional, into)] actions: Signal<Vec<PlayerSettingAction>>,
    #[prop(optional)] on_action: Option<Callback<String>>,
    #[prop(optional)] children: Option<Children>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let has_speeds = !speeds.is_empty();
    let speed_options = speed_options.normalized();
    let apply_speed = move |rate: f64| {
        if rate.is_finite()
            && let Some(callback) = on_speed_change
        {
            let next = rate.clamp(speed_options.min, speed_options.max);
            if next != speed.get_untracked() {
                callback.run(next);
            }
        }
    };
    let speed_nudge =
        move |direction| apply_speed(speed_options.nudge(speed.get_untracked(), direction));
    let commit_speed = move |event: &leptos::web_sys::Event| {
        use leptos::wasm_bindgen::JsCast;
        let Some(input) = event
            .target()
            .and_then(|target| target.dyn_into::<leptos::web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let rate = input.value_as_number();
        if rate != speed.get_untracked() {
            apply_speed(rate);
        }
        input.set_value(&speed.get_untracked().to_string());
    };
    let motion = crate::NavMotion::default();

    view! {
        <div class=format!("ak-player-settings {class}")
            role="dialog"
            aria-label=label
            data-ak-player-settings=""
            data-open=move || open.get().then_some("")
            aria-hidden=move || (!open.get()).then_some("true")
            inert=move || !open.get()>
            <div class="ak-player-settings-content">
                <button type="button" class="ak-visually-hidden" data-ak-player-settings-close=""
                    tabindex="-1"
                    on:click:capture=move |_| {
                        if let Some(callback) = on_close {
                            callback.run(());
                        }
                    }>"Close settings"</button>

                {has_speeds.then(|| view! {
                    <div class="ak-player-settings-section">
                        <div class="ak-player-speed-row">
                            <span class="ak-player-settings-heading">"Playback speed"</span>
                            <span class="ak-player-speed-stepper">
                                <button type="button" class="ak-player-speed-btn" aria-label="Decrease playback speed"
                                    disabled=move || on_speed_change.is_none() || speed.get() <= speed_options.min
                                    on:click:capture=move |_| speed_nudge(-1.0)>
                                    <span aria-hidden="true">"‹"</span>
                                </button>
                                <span class="ak-player-speed-value">
                                    <input type="number" step="any" inputmode="decimal" enterkeyhint="done"
                                        min=speed_options.min.to_string() max=speed_options.max.to_string()
                                        aria-label="Playback speed"
                                        disabled=on_speed_change.is_none()
                                        value=move || speed.get().to_string()
                                        prop:value=move || speed.get().to_string()
                                        on:change:capture=move |event| commit_speed(&event)
                                        on:keydown:capture=move |event| {
                                            if event.is_composing() || event.key_code() == 229 {
                                                return;
                                            }
                                            match event.key().as_str() {
                                                "Enter" => {
                                                    event.prevent_default();
                                                    commit_speed(&event);
                                                }
                                                "ArrowDown" | "ArrowUp" => {
                                                    event.prevent_default();
                                                    speed_nudge(if event.key() == "ArrowDown" { -1.0 } else { 1.0 });
                                                }
                                                _ => {}
                                            }
                                        } />
                                    <span aria-hidden="true">"×"</span>
                                </span>
                                <button type="button" class="ak-player-speed-btn" aria-label="Increase playback speed"
                                    disabled=move || on_speed_change.is_none() || (speed.get() >= speed_options.max)
                                    on:click:capture=move |_| speed_nudge(1.0)>
                                    <span aria-hidden="true">"›"</span>
                                </button>
                            </span>
                        </div>
                    </div>
                })}

                {move || {
                    let list = qualities.get();
                    (list.len() >= 2).then(|| {
                        view! {
                            <div class="ak-player-settings-section" data-ak-quality-section="">
                                <div class="ak-player-settings-heading">"Quality"</div>
                                <div class="ak-nav ak-player-quality-list" role="group" aria-label="Video quality"
                                    data-ak-nav="pill" data-no-persistent-highlight="" data-follow-hover="true"
                                    style:--ak-nav-enter=format!("{}ms", motion.entry_ms)
                                    style:--ak-nav-duration=format!("{}ms", motion.transition_ms)>
                                <ul>
                                    {list.into_iter().map(|opt| {
                                        let key_for_aria = opt.key.clone();
                                        let key_for_click = opt.key.clone();
                                        view! {
                                            <li><button type="button" class="ak-player-quality-btn" data-ak-nav-item=""
                                                aria-pressed=move || if quality.is_some_and(|q| q.read().as_str() == key_for_aria) { "true" } else { "false" }
                                                on:click:capture=move |_| {
                                                    if let Some(callback) = on_quality_change {
                                                        callback.run(key_for_click.clone());
                                                    }
                                                }>
                                                <span class="ak-player-quality-main">
                                                    <span class="ak-player-quality-check" aria-hidden="true">
                                                        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor"
                                                            stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
                                                            <path d="m3.5 8.5 3 3 6-6.5" />
                                                        </svg>
                                                    </span>
                                                    <span>{opt.label}</span>
                                                </span>
                                                {opt.detail.map(|detail| view! {
                                                    <small class="ak-player-quality-detail">{detail}</small>
                                                })}
                                            </button></li>
                                        }
                                    }).collect_view()}
                                </ul>
                                </div>
                            </div>
                        }
                    })
                }}

                <div class="ak-player-settings-section ak-player-overflow-section"
                    data-ak-overflow-section="" hidden>
                    <div class="ak-player-settings-heading">
                        <span>"More controls"</span>
                    </div>
                    <div class="ak-player-overflow-list" data-ak-overflow-host=""></div>
                </div>

                {move || {
                    let list = toggles.get();
                    (!list.is_empty()).then(|| view! {
                        <div class="ak-player-settings-section">
                            <div class="ak-player-settings-list">
                                {list.into_iter().map(|item| {
                                    let key = item.key.clone();
                                    let checked = item.checked;
                                    view! {
                                        <button type="button" class="ak-player-toggle-row"
                                            role="switch"
                                            aria-checked=if checked { "true" } else { "false" }
                                            disabled=item.disabled
                                            on:click:capture=move |_| {
                                                if let Some(callback) = on_toggle {
                                                    callback.run((key.clone(), !checked));
                                                }
                                            }>
                                            <span class="ak-player-row-text">
                                                <span>{item.label}</span>
                                                {item.description.map(|desc| view! { <small>{desc}</small> })}
                                            </span>
                                            <span class="ak-player-switch" data-checked=checked.then_some("") aria-hidden="true">
                                                <span class="ak-player-switch-thumb"></span>
                                            </span>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                    })
                }}

                {move || {
                    let list = actions.get();
                    (!list.is_empty()).then(|| view! {
                        <div class="ak-player-settings-section">
                            <div class="ak-player-settings-list">
                                {list.into_iter().map(|item| {
                                    let key = item.key.clone();
                                    view! {
                                        <button type="button" class="ak-player-action-row"
                                            on:click:capture=move |_| {
                                                if let Some(callback) = on_action {
                                                    callback.run(key.clone());
                                                }
                                            }>
                                            <span class="ak-player-row-text">
                                                <span>{item.label}</span>
                                                {item.detail.map(|detail| view! { <small>{detail}</small> })}
                                            </span>
                                            {item.shortcut.map(|key| view! {
                                                <kbd class="ak-player-kbd">{key}</kbd>
                                            })}
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                    })
                }}

                {children.map(|content| view! {
                    <div class="ak-player-settings-section">{content()}</div>
                })}
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::PlayerSpeedOptions;

    #[test]
    fn speed_arrows_snap_in_the_requested_direction_and_clamp() {
        let speed = PlayerSpeedOptions::default();
        assert_eq!(speed.nudge(2.2, -1.0), 2.0);
        assert_eq!(speed.nudge(2.2, 1.0), 2.25);
        assert_eq!(speed.nudge(2.25, -1.0), 2.0);
        assert_eq!(speed.nudge(0.25, -1.0), 0.05);
        assert_eq!(speed.nudge(0.05, 1.0), 0.25);
        assert_eq!(speed.nudge(9.75, 1.0), 10.0);
        assert_eq!(speed.nudge(10.0, 1.0), 10.0);
        let speed = PlayerSpeedOptions {
            min: 0.4,
            max: 1.1,
            step: 0.3,
        };
        assert_eq!(speed.nudge(0.6, 1.0), 0.9);
        assert_eq!(speed.nudge(0.9, 1.0), 1.1);
        assert_eq!(speed.nudge(0.6, -1.0), 0.4);
    }
}
