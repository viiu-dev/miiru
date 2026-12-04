use crate::{Button, ButtonSize, ButtonVariant, PlayerControlPriority};
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Interaction kind for a consumer-registered [`PlayerCustomControl`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlayerControlKind {
    #[default]
    Action,
    Toggle,
    Stateful,
}

/// Declarative descriptor for consumer-registered custom player controls.
/// Powers [`PlayerBarLayout::from_controls`] and [`PlayerBarCustomizer`] cleanly without
/// hardcoding app-specific features inside `aikyatchi`.
#[derive(Clone)]
pub struct PlayerCustomControl {
    pub id: String,
    pub label: String,
    pub icon: Option<fn() -> AnyView>,
    pub shortcut: Option<String>,
    pub kind: PlayerControlKind,
    pub default_zone: PlayerBarZone,
    pub priority: PlayerControlPriority,
    pub locked: bool,
}

impl PlayerCustomControl {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        default_zone: PlayerBarZone,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            kind: PlayerControlKind::Action,
            default_zone,
            priority: PlayerControlPriority::Secondary,
            locked: false,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: fn() -> AnyView) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    #[must_use]
    pub fn with_kind(mut self, kind: PlayerControlKind) -> Self {
        self.kind = kind;
        self
    }

    #[must_use]
    pub fn with_priority(mut self, priority: PlayerControlPriority) -> Self {
        self.priority = priority;
        self
    }

    #[must_use]
    pub fn with_locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// Converts this descriptor into a [`PlayerBarControlItem`] for [`PlayerBarCustomizer`].
    pub fn to_bar_item(&self) -> PlayerBarControlItem {
        PlayerBarControlItem {
            id: self.id.clone(),
            label: self.label.clone(),
            icon: self.icon,
            locked: self.locked,
        }
    }
}

/// Placement zones available in [`PlayerBarCustomizer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlayerBarZone {
    LeftBar,
    RightBar,
    SettingsPopover,
    Hidden,
}

impl PlayerBarZone {
    pub const ALL: [Self; 4] = [
        Self::LeftBar,
        Self::RightBar,
        Self::SettingsPopover,
        Self::Hidden,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::LeftBar => "left",
            Self::RightBar => "right",
            Self::SettingsPopover => "settings",
            Self::Hidden => "hidden",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::LeftBar => "Left bar",
            Self::RightBar => "Right bar",
            Self::SettingsPopover => "Settings popover",
            Self::Hidden => "Hidden",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::LeftBar => "Primary playback actions on the left side of the dock",
            Self::RightBar => "Secondary tools anchored to the right side",
            Self::SettingsPopover => "Tucked inside the settings menu",
            Self::Hidden => "Available controls not currently shown",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|zone| zone.key() == key)
    }
}

/// A configurable control item managed by [`PlayerBarCustomizer`].
#[derive(Clone)]
pub struct PlayerBarControlItem {
    pub id: String,
    pub label: String,
    pub icon: Option<fn() -> AnyView>,
    pub locked: bool,
}

impl PlayerBarControlItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            locked: false,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: fn() -> AnyView) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
}

/// Ordered placement of control IDs across the four [`PlayerBarZone`]s.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerBarLayout {
    pub left: Vec<String>,
    pub right: Vec<String>,
    pub settings: Vec<String>,
    pub hidden: Vec<String>,
}

impl PlayerBarLayout {
    /// Builds a default layout directly from consumer-registered [`PlayerCustomControl`] descriptors.
    pub fn from_controls(controls: &[PlayerCustomControl]) -> Self {
        let mut layout = Self::default();
        for control in controls {
            layout
                .zone_items_mut(control.default_zone)
                .push(control.id.clone());
        }
        layout
    }

    pub fn zone_items(&self, zone: PlayerBarZone) -> &[String] {
        match zone {
            PlayerBarZone::LeftBar => &self.left,
            PlayerBarZone::RightBar => &self.right,
            PlayerBarZone::SettingsPopover => &self.settings,
            PlayerBarZone::Hidden => &self.hidden,
        }
    }

    fn zone_items_mut(&mut self, zone: PlayerBarZone) -> &mut Vec<String> {
        match zone {
            PlayerBarZone::LeftBar => &mut self.left,
            PlayerBarZone::RightBar => &mut self.right,
            PlayerBarZone::SettingsPopover => &mut self.settings,
            PlayerBarZone::Hidden => &mut self.hidden,
        }
    }

    /// Moves an item by `id` to `to_zone` at `to_index`, preserving every other item's order.
    pub fn move_item(&mut self, id: &str, to_zone: PlayerBarZone, to_index: usize) {
        let mut adjusted = to_index;
        for zone in PlayerBarZone::ALL {
            let list = self.zone_items_mut(zone);
            if let Some(pos) = list.iter().position(|item| item == id) {
                list.remove(pos);
                if zone == to_zone && pos < adjusted {
                    adjusted = adjusted.saturating_sub(1);
                }
            }
        }
        let target = self.zone_items_mut(to_zone);
        let index = adjusted.min(target.len());
        target.insert(index, id.to_owned());
    }

    /// Ensures every known item appears once and drops unknown or duplicate IDs.
    pub fn normalized(&self, items: &[PlayerBarControlItem]) -> Self {
        let known: HashSet<&str> = items.iter().map(|item| item.id.as_str()).collect();
        let mut seen: HashSet<String> = HashSet::with_capacity(items.len());
        let mut next = Self::default();
        for zone in PlayerBarZone::ALL {
            for id in self.zone_items(zone) {
                if known.contains(id.as_str()) && seen.insert(id.clone()) {
                    next.zone_items_mut(zone).push(id.clone());
                }
            }
        }
        for item in items {
            if seen.insert(item.id.clone()) {
                next.hidden.push(item.id.clone());
            }
        }
        next
    }
}

/// Visual drag-and-drop layout editor for a media player control bar, with a live mock
/// preview, four placement zones, smooth reorder animations, and reset-to-defaults.
#[component]
pub fn PlayerBarCustomizer(
    items: Vec<PlayerBarControlItem>,
    #[prop(into)] layout: Signal<PlayerBarLayout>,
    #[prop(optional)] default_layout: Option<PlayerBarLayout>,
    #[prop(optional)] on_change: Option<Callback<PlayerBarLayout>>,
    #[prop(default = "Player bar layout".into(), into)] label: String,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let items_store = StoredValue::new(items);
    let item_lookup = StoredValue::new(items_store.with_value(|list| {
        list.iter()
            .map(|item| (item.id.clone(), item.clone()))
            .collect::<HashMap<_, _>>()
    }));

    let normalized =
        Memo::new(move |_| items_store.with_value(|list| layout.read().normalized(list)));

    let default_for_reset = StoredValue::new(
        default_layout.map(|def| items_store.with_value(|list| def.normalized(list))),
    );

    let is_default = Memo::new(move |_| {
        default_for_reset.with_value(|def| {
            def.as_ref()
                .is_some_and(|expected| *expected == normalized.get())
        })
    });

    let region_label = label.clone();

    let render_chip_icon = |icon: Option<fn() -> AnyView>| {
        icon.map(|f| view! { <span class="ak-customizer-icon" aria-hidden="true">{f()}</span> })
    };

    view! {
        <div class=format!("ak-customizer {class}") role="region" aria-label=region_label
            data-ak-player-customizer="">
            <input type="hidden" data-ak-customizer-input=""
                on:input=move |event| {
                    let raw = event_target_value(&event);
                    let mut parts = raw.split('|');
                    if let (Some(id), Some(zone_key), Some(index_str)) =
                        (parts.next(), parts.next(), parts.next())
                        && let Some(zone) = PlayerBarZone::from_key(zone_key)
                        && let Ok(index) = index_str.parse::<usize>()
                    {
                        let locked = item_lookup.with_value(|map| {
                            map.get(id).is_none_or(|item| item.locked)
                        });
                        if !locked {
                            let mut next = normalized.get_untracked();
                            next.move_item(id, zone, index);
                            if let Some(callback) = on_change {
                                callback.run(next);
                            }
                        }
                    }
                } />

            <div class="ak-customizer-header">
                <div>
                    <h3 class="ak-customizer-title">{label}</h3>
                    <p class="ak-customizer-subtitle">
                        "Drag controls between zones or reorder them to customize the player dock."
                    </p>
                </div>
                {default_for_reset.with_value(|def| def.is_some()).then(|| view! {
                    <Button variant=ButtonVariant::Secondary size=ButtonSize::Small
                        disabled=is_default
                        on_press=Callback::new(move |_| {
                            if let Some(def) = default_for_reset.with_value(|d| d.clone())
                                && let Some(callback) = on_change
                            {
                                callback.run(def);
                            }
                        })>
                        "Reset to defaults"
                    </Button>
                })}
            </div>

            <div class="ak-customizer-preview" aria-label="Live control bar preview">
                <div class="ak-customizer-preview-caption">
                    <span>"Live preview"</span>
                    <span class="ak-customizer-preview-meta">
                        {move || {
                            let count = normalized.read().settings.len();
                            if count == 1 {
                                "1 item in Settings".to_owned()
                            } else {
                                format!("{count} items in Settings")
                            }
                        }}
                    </span>
                </div>
                <div class="ak-customizer-mock-dock">
                    <div class="ak-customizer-mock-track" aria-hidden="true">
                        <span class="ak-customizer-mock-fill"></span>
                        <span class="ak-customizer-mock-thumb"></span>
                    </div>
                    <div class="ak-customizer-mock-bar">
                        <div class="ak-customizer-mock-region">
                            {move || {
                                let ids = normalized.read().left.clone();
                                if ids.is_empty() {
                                    view! { <span class="ak-customizer-mock-empty">"Empty"</span> }.into_any()
                                } else {
                                    ids.into_iter().filter_map(|id| {
                                        item_lookup.with_value(|map| map.get(&id).cloned())
                                    }).map(|item| {
                                        let title = item.label.clone();
                                        view! {
                                            <span class="ak-customizer-mock-btn" data-ak-tip-text=title>
                                                {render_chip_icon(item.icon)}
                                                <span class="ak-customizer-mock-label">{item.label}</span>
                                            </span>
                                        }
                                    }).collect_view().into_any()
                                }
                            }}
                        </div>
                        <div class="ak-customizer-mock-region" data-align="end">
                            {move || {
                                let ids = normalized.read().right.clone();
                                let settings_count = normalized.read().settings.len();
                                view! {
                                    {ids.into_iter().filter_map(|id| {
                                        item_lookup.with_value(|map| map.get(&id).cloned())
                                    }).map(|item| {
                                        let title = item.label.clone();
                                        view! {
                                            <span class="ak-customizer-mock-btn" data-ak-tip-text=title>
                                                {render_chip_icon(item.icon)}
                                                <span class="ak-customizer-mock-label">{item.label}</span>
                                            </span>
                                        }
                                    }).collect_view()}
                                    {(settings_count > 0).then(|| view! {
                                        <span class="ak-customizer-mock-btn" data-settings-badge="">
                                            <span class="ak-customizer-mock-label">"Settings"</span>
                                            <span class="ak-customizer-mock-count">{settings_count}</span>
                                        </span>
                                    })}
                                }
                            }}
                        </div>
                    </div>
                </div>
            </div>

            <div class="ak-customizer-zones">
                {PlayerBarZone::ALL.into_iter().map(|zone| {
                    view! {
                        <section class="ak-customizer-zone" data-zone=zone.key()>
                            <header class="ak-customizer-zone-header">
                                <strong>{zone.label()}</strong>
                                <span class="ak-customizer-zone-count">
                                    {move || normalized.read().zone_items(zone).len()}
                                </span>
                            </header>
                            <p class="ak-customizer-zone-desc">{zone.description()}</p>
                            <div class="ak-customizer-dropzone"
                                role="list"
                                aria-label=zone.label()
                                data-ak-drop-zone=zone.key()>
                                {move || {
                                    let ids = normalized.read().zone_items(zone).to_vec();
                                    if ids.is_empty() {
                                        view! {
                                            <div class="ak-customizer-empty" data-ak-drop-empty="">
                                                "Drop controls here"
                                            </div>
                                        }.into_any()
                                    } else {
                                        let len = ids.len();
                                        ids.into_iter().enumerate().filter_map(|(index, id)| {
                                            item_lookup.with_value(|map| map.get(&id).cloned()).map(|item| (index, item))
                                        }).map(|(index, item)| {
                                            let locked = item.locked;
                                            let is_last = index + 1 >= len;
                                            let id_attr = item.id.clone();
                                            let id_left = item.id.clone();
                                            let id_right = item.id.clone();
                                            let next_zone = match zone {
                                                PlayerBarZone::LeftBar => PlayerBarZone::RightBar,
                                                PlayerBarZone::RightBar => PlayerBarZone::SettingsPopover,
                                                PlayerBarZone::SettingsPopover => PlayerBarZone::Hidden,
                                                PlayerBarZone::Hidden => PlayerBarZone::LeftBar,
                                            };
                                            let id_cycle = item.id.clone();
                                            view! {
                                                <div class="ak-customizer-chip"
                                                    role="listitem"
                                                    draggable=if locked { "false" } else { "true" }
                                                    tabindex="0"
                                                    data-ak-drag-item=id_attr
                                                    data-ak-drag-zone=zone.key()
                                                    data-ak-drag-index=index.to_string()
                                                    data-locked=locked.then_some("")>
                                                    <span class="ak-customizer-grip" aria-hidden="true">
                                                        <svg viewBox="0 0 12 16" fill="currentColor">
                                                            <circle cx="3.5" cy="4" r="1.2" />
                                                            <circle cx="8.5" cy="4" r="1.2" />
                                                            <circle cx="3.5" cy="8" r="1.2" />
                                                            <circle cx="8.5" cy="8" r="1.2" />
                                                            <circle cx="3.5" cy="12" r="1.2" />
                                                            <circle cx="8.5" cy="12" r="1.2" />
                                                        </svg>
                                                    </span>
                                                    {render_chip_icon(item.icon)}
                                                    <span class="ak-customizer-chip-label">{item.label.clone()}</span>
                                                    {(!locked).then(|| view! {
                                                        <span class="ak-customizer-chip-actions">
                                                            <button type="button" class="ak-customizer-mini-btn"
                                                                aria-label=format!("Move {} earlier", item.label)
                                                                disabled=index == 0
                                                                on:click=move |_| {
                                                                    if index > 0 && let Some(cb) = on_change {
                                                                        let mut next = normalized.get_untracked();
                                                                        next.move_item(&id_left, zone, index - 1);
                                                                        cb.run(next);
                                                                    }
                                                                }>"‹"</button>
                                                            <button type="button" class="ak-customizer-mini-btn"
                                                                aria-label=format!("Move {} later", item.label)
                                                                disabled=is_last
                                                                on:click=move |_| {
                                                                    if let Some(cb) = on_change {
                                                                        let mut next = normalized.get_untracked();
                                                                        let len = next.zone_items(zone).len();
                                                                        if index + 1 < len {
                                                                            next.move_item(&id_right, zone, index + 2);
                                                                            cb.run(next);
                                                                        }
                                                                    }
                                                                }>"›"</button>
                                                            <button type="button" class="ak-customizer-mini-btn"
                                                                aria-label=format!("Move {} to {}", item.label, next_zone.label())
                                                                data-ak-tip-text=format!("Move to {}", next_zone.label())
                                                                on:click=move |_| {
                                                                    if let Some(cb) = on_change {
                                                                        let mut next = normalized.get_untracked();
                                                                        let end = next.zone_items(next_zone).len();
                                                                        next.move_item(&id_cycle, next_zone, end);
                                                                        cb.run(next);
                                                                    }
                                                                }>"↗"</button>
                                                        </span>
                                                    })}
                                                </div>
                                            }
                                        }).collect_view().into_any()
                                    }
                                }}
                            </div>
                        </section>
                    }
                }).collect_view()}
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_item_reorders_within_zone_and_between_zones() {
        let mut layout = PlayerBarLayout {
            left: vec!["play".into(), "volume".into(), "time".into()],
            right: vec!["captions".into(), "fullscreen".into()],
            settings: vec!["speed".into()],
            hidden: vec!["pip".into()],
        };

        // Reorder within left bar: move "play" to end (index 3)
        layout.move_item("play", PlayerBarZone::LeftBar, 3);
        assert_eq!(layout.left, vec!["volume", "time", "play"]);

        // Move "captions" from right bar to settings at index 0
        layout.move_item("captions", PlayerBarZone::SettingsPopover, 0);
        assert_eq!(layout.right, vec!["fullscreen"]);
        assert_eq!(layout.settings, vec!["captions", "speed"]);
    }

    #[test]
    fn normalized_deduplicates_and_places_missing_items_in_hidden() {
        let items = vec![
            PlayerBarControlItem::new("play", "Play"),
            PlayerBarControlItem::new("volume", "Volume"),
            PlayerBarControlItem::new("pip", "Picture in picture"),
        ];
        let raw = PlayerBarLayout {
            left: vec!["play".into(), "unknown".into(), "play".into()],
            right: vec!["volume".into()],
            settings: vec![],
            hidden: vec![],
        };
        let norm = raw.normalized(&items);
        assert_eq!(norm.left, vec!["play"]);
        assert_eq!(norm.right, vec!["volume"]);
        assert_eq!(norm.hidden, vec!["pip"]);
    }
}
