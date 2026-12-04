use super::{
    BufferedRange, PlayerControlBar, PlayerControlButton, PlayerControlGroup, PlayerTimeDisplay,
    PlayerTimeline, PlayerVolumeControl,
};
use leptos::prelude::*;

fn control_icon(path: &'static str) -> impl IntoView {
    view! {
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"
            stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d=path />
        </svg>
    }
}

/// Track title, seek timeline, and transport controls for a host-owned audio player.
/// Keep this component mounted when changing tracks to animate the timeline back to zero.
#[component]
pub fn MusicPlayerControls(
    #[prop(into)] track_title: Signal<String>,
    #[prop(into)] current_time: Signal<f64>,
    #[prop(into)] duration: Signal<f64>,
    #[prop(into)] playing: Signal<bool>,
    #[prop(into)] volume: Signal<f64>,
    #[prop(optional, into)] muted: Signal<bool>,
    #[prop(optional, into)] buffered: Signal<Vec<BufferedRange>>,
    #[prop(optional, into)] buffering: Signal<bool>,
    #[prop(optional, into)] shuffle: Signal<bool>,
    #[prop(optional, into)] repeat: Signal<bool>,
    on_play_toggle: Callback<()>,
    on_previous: Callback<()>,
    on_next: Callback<()>,
    on_shuffle_toggle: Callback<()>,
    on_repeat_toggle: Callback<()>,
    on_seek: Callback<f64>,
    on_volume_change: Callback<f64>,
    on_mute_toggle: Callback<()>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let play_label =
        Signal::derive(move || if playing.get() { "Pause" } else { "Play" }.to_owned());
    let seek_disabled = Signal::derive(move || {
        let seconds = duration.get();
        !seconds.is_finite() || seconds <= 0.0
    });

    view! {
        <div class=format!("ak-music-controls {class}") role="group" aria-label="Music player">
            <div class="ak-music-track">
                <strong role="status">{move || track_title.get()}</strong>
                <PlayerTimeDisplay current_time=current_time duration=duration />
            </div>
            <span class="ak-visually-hidden" role="status">
                {move || if buffering.get() { "Buffering audio" } else { "" }}
            </span>
            <PlayerTimeline label="Seek track" current_time=current_time duration=duration
                buffered=buffered buffering=buffering disabled=seek_disabled
                show_hover_preview=false on_seek=on_seek />
            <PlayerControlBar label="Music playback controls"
                left=move || view! {
                    <PlayerControlGroup label="Transport">
                        <PlayerControlButton label="Previous track"
                            icon=|| control_icon("M5 5v14M19 5 8 12l11 7z")
                            on_press=Callback::new(move |_| on_previous.run(())) />
                        <PlayerControlButton label=play_label
                            icon=move || control_icon(if playing.get() {
                                "M8 5v14m8-14v14"
                            } else {
                                "m8 5 12 7-12 7z"
                            })
                            on_press=Callback::new(move |_| on_play_toggle.run(())) />
                        <PlayerControlButton label="Next track"
                            icon=|| control_icon("M19 5v14M5 5l11 7-11 7z")
                            on_press=Callback::new(move |_| on_next.run(())) />
                    </PlayerControlGroup>
                }
                right=move || view! {
                    <PlayerControlGroup label="Playback options">
                        <PlayerControlButton label="Shuffle" active=shuffle
                            icon=|| control_icon("M3 6h3c4 0 7 12 11 12h4m-4-4 4 4-4 4M3 18h3c1.2 0 2.3-1.1 3.3-2.6M14.7 8.6C15.7 7.1 16.8 6 18 6h3m-4-4 4 4-4 4")
                            on_press=Callback::new(move |_| on_shuffle_toggle.run(())) />
                        <PlayerControlButton label="Repeat queue" active=repeat
                            icon=|| control_icon("m17 2 4 4-4 4M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4m14-1v2a3 3 0 0 1-3 3H3")
                            on_press=Callback::new(move |_| on_repeat_toggle.run(())) />
                        <PlayerVolumeControl volume=volume muted=muted
                            on_volume_change=on_volume_change on_mute_toggle=on_mute_toggle
                            shortcut={None::<String>} />
                    </PlayerControlGroup>
                } />
        </div>
    }
}
