use std::collections::HashSet;

use aikyatchi::{
    PlayerBarControlItem, PlayerBarLayout, PlayerBarZone, PlayerControlKind, PlayerControlPriority,
    PlayerCustomControl,
};
use leptos::prelude::*;
use miiru_shared::PlayerBarLayoutConfig;

use crate::icons::{
    IconBookmark, IconCaptions, IconChevronLeft, IconChevronRight, IconEye, IconLanguages,
    IconList, IconMaximize, IconPictureInPicture, IconPlay, IconRepeat, IconRotateCcw,
    IconSkipBack, IconSkipForward, IconSparkles, IconStepForward, IconVolume2,
};

fn icon_play() -> AnyView {
    view! { <IconPlay size=15 /> }.into_any()
}
fn icon_prev_ep() -> AnyView {
    view! { <IconSkipBack size=15 /> }.into_any()
}
fn icon_next_ep() -> AnyView {
    view! { <IconSkipForward size=15 /> }.into_any()
}
fn icon_volume() -> AnyView {
    view! { <IconVolume2 size=15 /> }.into_any()
}
fn icon_time() -> AnyView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor"
            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <circle cx="12" cy="12" r="9" />
            <path d="M12 7v5l3 2" />
        </svg>
    }
    .into_any()
}
fn icon_mine() -> AnyView {
    view! { <IconSparkles size=15 /> }.into_any()
}
fn icon_bookmark() -> AnyView {
    view! { <IconBookmark size=15 /> }.into_any()
}
fn icon_subtitles() -> AnyView {
    view! { <IconCaptions size=15 /> }.into_any()
}
fn icon_transcript() -> AnyView {
    view! { <IconList size=15 /> }.into_any()
}
fn icon_pip() -> AnyView {
    view! { <IconPictureInPicture size=15 /> }.into_any()
}
fn icon_fullscreen() -> AnyView {
    view! { <IconMaximize size=15 /> }.into_any()
}
fn icon_replay_cue() -> AnyView {
    view! { <IconRotateCcw size=15 /> }.into_any()
}
fn icon_loop_cue() -> AnyView {
    view! { <IconRepeat size=15 /> }.into_any()
}
fn icon_auto_pause() -> AnyView {
    view! { <IconStepForward size=15 /> }.into_any()
}
fn icon_secondary_sub() -> AnyView {
    view! { <IconLanguages size=15 /> }.into_any()
}
fn icon_blur_sub() -> AnyView {
    view! { <IconEye size=15 /> }.into_any()
}
fn icon_prev_cue() -> AnyView {
    view! { <IconChevronLeft size=15 /> }.into_any()
}
fn icon_next_cue() -> AnyView {
    view! { <IconChevronRight size=15 /> }.into_any()
}
fn icon_pitch_black() -> AnyView {
    view! {
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor"
            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="2" y="4" width="20" height="16" rx="2" />
            <rect x="5" y="7" width="14" height="10" fill="currentColor" stroke="none" />
        </svg>
    }
    .into_any()
}

/// Declarative registry of all player controls available in Miiru's player bar and settings popover.
pub fn miiru_player_controls() -> Vec<PlayerCustomControl> {
    vec![
        // Left bar defaults
        PlayerCustomControl::new("play", "Play / Pause", PlayerBarZone::LeftBar)
            .with_icon(icon_play)
            .with_priority(PlayerControlPriority::Primary)
            .with_locked(true),
        PlayerCustomControl::new("prev-ep", "Previous episode", PlayerBarZone::LeftBar)
            .with_icon(icon_prev_ep)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("next-ep", "Next episode", PlayerBarZone::LeftBar)
            .with_icon(icon_next_ep)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("volume", "Volume", PlayerBarZone::LeftBar)
            .with_icon(icon_volume)
            .with_priority(PlayerControlPriority::Primary),
        PlayerCustomControl::new("time", "Time display", PlayerBarZone::LeftBar)
            .with_icon(icon_time)
            .with_priority(PlayerControlPriority::Primary),
        // Right bar defaults
        PlayerCustomControl::new("mine", "Update last card", PlayerBarZone::RightBar)
            .with_icon(icon_mine)
            .with_kind(PlayerControlKind::Stateful)
            .with_priority(PlayerControlPriority::Primary),
        PlayerCustomControl::new("bookmark", "Bookmark cue", PlayerBarZone::RightBar)
            .with_icon(icon_bookmark)
            .with_kind(PlayerControlKind::Action)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("subtitles", "Subtitles", PlayerBarZone::RightBar)
            .with_icon(icon_subtitles)
            .with_kind(PlayerControlKind::Toggle)
            .with_priority(PlayerControlPriority::Primary),
        PlayerCustomControl::new("transcript", "Transcript", PlayerBarZone::RightBar)
            .with_icon(icon_transcript)
            .with_kind(PlayerControlKind::Toggle)
            .with_priority(PlayerControlPriority::Primary),
        PlayerCustomControl::new("pip", "Picture-in-Picture", PlayerBarZone::RightBar)
            .with_icon(icon_pip)
            .with_kind(PlayerControlKind::Toggle)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("fullscreen", "Fullscreen", PlayerBarZone::RightBar)
            .with_icon(icon_fullscreen)
            .with_priority(PlayerControlPriority::Primary)
            .with_locked(true),
        // Settings popover defaults (rarer toggles and cue navigation)
        PlayerCustomControl::new("replay-cue", "Replay cue", PlayerBarZone::SettingsPopover)
            .with_icon(icon_replay_cue)
            .with_kind(PlayerControlKind::Action)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("loop-cue", "Loop cue", PlayerBarZone::SettingsPopover)
            .with_icon(icon_loop_cue)
            .with_kind(PlayerControlKind::Toggle)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new(
            "auto-pause",
            "Auto-pause at cue end",
            PlayerBarZone::SettingsPopover,
        )
        .with_icon(icon_auto_pause)
        .with_kind(PlayerControlKind::Toggle)
        .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new(
            "secondary-sub",
            "Secondary subtitles",
            PlayerBarZone::SettingsPopover,
        )
        .with_icon(icon_secondary_sub)
        .with_kind(PlayerControlKind::Toggle)
        .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("blur-sub", "Blur subtitles", PlayerBarZone::SettingsPopover)
            .with_icon(icon_blur_sub)
            .with_kind(PlayerControlKind::Toggle)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new(
            "pitch-black-borders",
            "Pitch-black video borders",
            PlayerBarZone::SettingsPopover,
        )
        .with_icon(icon_pitch_black)
        .with_kind(PlayerControlKind::Toggle)
        .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("prev-cue", "Previous cue", PlayerBarZone::SettingsPopover)
            .with_icon(icon_prev_cue)
            .with_kind(PlayerControlKind::Action)
            .with_priority(PlayerControlPriority::Secondary),
        PlayerCustomControl::new("next-cue", "Next cue", PlayerBarZone::SettingsPopover)
            .with_icon(icon_next_cue)
            .with_kind(PlayerControlKind::Action)
            .with_priority(PlayerControlPriority::Secondary),
    ]
}

pub fn default_player_bar_layout() -> PlayerBarLayout {
    PlayerBarLayout::from_controls(&miiru_player_controls())
}

pub fn player_bar_customizer_items() -> Vec<PlayerBarControlItem> {
    miiru_player_controls()
        .iter()
        .map(PlayerCustomControl::to_bar_item)
        .collect()
}

pub fn resolve_player_bar_layout(saved: Option<&PlayerBarLayoutConfig>) -> PlayerBarLayout {
    let controls = miiru_player_controls();
    let defaults = PlayerBarLayout::from_controls(&controls);
    let Some(cfg) = saved else {
        return defaults;
    };

    let valid_ids: HashSet<&str> = controls.iter().map(|c| c.id.as_str()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut filter_zone = |list: &[String]| -> Vec<String> {
        list.iter()
            .filter(|id| valid_ids.contains(id.as_str()) && seen.insert((*id).clone()))
            .cloned()
            .collect()
    };

    let mut layout = PlayerBarLayout {
        left: filter_zone(&cfg.left),
        right: filter_zone(&cfg.right),
        settings: filter_zone(&cfg.popover),
        hidden: filter_zone(&cfg.hidden),
    };

    fn push_to_zone(layout: &mut PlayerBarLayout, zone: PlayerBarZone, id: String) {
        match zone {
            PlayerBarZone::LeftBar => layout.left.push(id),
            PlayerBarZone::RightBar => layout.right.push(id),
            PlayerBarZone::SettingsPopover => layout.settings.push(id),
            PlayerBarZone::Hidden => layout.hidden.push(id),
        }
    }

    // Ensure any newly introduced or locked controls are always present in their default zone.
    for control in &controls {
        if !seen.contains(&control.id) {
            push_to_zone(&mut layout, control.default_zone, control.id.clone());
        }
    }

    // Keep locked controls out of Hidden/SettingsPopover if a stale config tried to move them.
    for control in controls.iter().filter(|c| c.locked) {
        if !layout.left.contains(&control.id) && !layout.right.contains(&control.id) {
            layout.settings.retain(|id| id != &control.id);
            layout.hidden.retain(|id| id != &control.id);
            push_to_zone(&mut layout, control.default_zone, control.id.clone());
        }
    }

    layout
}

pub fn to_layout_config(layout: &PlayerBarLayout) -> PlayerBarLayoutConfig {
    PlayerBarLayoutConfig {
        left: layout.left.clone(),
        right: layout.right.clone(),
        popover: layout.settings.clone(),
        hidden: layout.hidden.clone(),
    }
}
