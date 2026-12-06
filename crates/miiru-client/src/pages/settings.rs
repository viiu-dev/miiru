use aikyatchi::{
    Badge, Button, ButtonSize, ButtonType, ButtonVariant, Checkbox, Divider, Field,
    NavItem, NavList, Notice, PickerItem, PlayerBarCustomizer, Section, SegmentedPicker, Slider,
    SliderOptions, ThemePreview, ThemeSelector, Tone, UnderlineNav,
};
use leptos::{html, prelude::*};
use miiru_shared::{
    AppSettings, DiscordActivityType, DiscordStatusResponse, FlareSolverrManageStatus,
    OpEdSpeedMode, PlayerKind, TrackerConfig, TrackerKind, mining::AnkiHighlights,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, HtmlInputElement, Url};

use crate::{
    api,
    icons::{
        IconBookOpen, IconCaptions, IconCheck, IconDownload, IconEye, IconEyeOff, IconPalette,
        IconPlay, IconPlus, IconRadio, IconRefreshCw, IconSliders, IconSparkles, IconSquare,
        IconTrash2, IconUpload, IconUsers,
    },
    pages::player::controls_config::{
        default_player_bar_layout, player_bar_customizer_items, resolve_player_bar_layout,
        to_layout_config,
    },
};

mod binds;
use binds::BindSettings;
mod mcp;
use mcp::McpSettingsPanel;
mod plugins;
mod mining;
use mining::MiningSettingsPanel;
mod shinchoku;
use shinchoku::ShinchokuSettings;
mod study;
use study::StudySettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Themes,
    Trackers,
    Subtitles,
    Player,
    Plugins,
    General,
    Mining,
    WatchTogether,
    Discord,
    Shinchoku,
    Study,
    Mcp,
    Binds,
    Backup,
}

impl SettingsTab {
    pub const fn slug(self) -> &'static str {
        match self {
            SettingsTab::Themes => "themes",
            SettingsTab::Trackers => "trackers",
            SettingsTab::Subtitles => "subtitles",
            SettingsTab::Player => "player",
            SettingsTab::Plugins => "plugins",
            SettingsTab::General => "general",
            SettingsTab::Mining => "mining",
            SettingsTab::WatchTogether => "watch-together",
            SettingsTab::Discord => "discord",
            SettingsTab::Shinchoku => "shinchoku",
            SettingsTab::Study => "study",
            SettingsTab::Mcp => "mcp",
            SettingsTab::Binds => "binds",
            SettingsTab::Backup => "backup",
        }
    }

    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "themes" => Some(SettingsTab::Themes),
            "trackers" => Some(SettingsTab::Trackers),
            "subtitles" => Some(SettingsTab::Subtitles),
            "player" => Some(SettingsTab::Player),
            "plugins" => Some(SettingsTab::Plugins),
            "general" => Some(SettingsTab::General),
            "mining" => Some(SettingsTab::Mining),
            "watch-together" => Some(SettingsTab::WatchTogether),
            "discord" => Some(SettingsTab::Discord),
            "shinchoku" => Some(SettingsTab::Shinchoku),
            "study" => Some(SettingsTab::Study),
            "mcp" => Some(SettingsTab::Mcp),
            "binds" => Some(SettingsTab::Binds),
            "backup" => Some(SettingsTab::Backup),
            _ => None,
        }
    }
}

fn tab_icon_themes() -> AnyView {
    view! { <IconPalette size=15 /> }.into_any()
}
fn tab_icon_trackers() -> AnyView {
    view! { <IconRadio size=15 /> }.into_any()
}
fn tab_icon_subtitles() -> AnyView {
    view! { <IconCaptions size=15 /> }.into_any()
}
fn tab_icon_player() -> AnyView {
    view! { <IconPlay size=15 /> }.into_any()
}
fn tab_icon_general() -> AnyView {
    view! { <IconSliders size=15 /> }.into_any()
}
fn tab_icon_mining() -> AnyView {
    view! { <IconSparkles size=15 /> }.into_any()
}
fn tab_icon_watch_together() -> AnyView {
    view! { <IconUsers size=15 /> }.into_any()
}
fn tab_icon_discord() -> AnyView {
    view! { <IconUsers size=15 /> }.into_any()
}
fn tab_icon_shinchoku() -> AnyView {
    view! { <IconSliders size=15 /> }.into_any()
}
fn tab_icon_study() -> AnyView {
    view! { <IconBookOpen size=15 /> }.into_any()
}
fn tab_icon_mcp() -> AnyView {
    view! { <IconSparkles size=15 /> }.into_any()
}
fn tab_icon_binds() -> AnyView {
    view! { <IconCheck size=15 /> }.into_any()
}
fn tab_icon_backup() -> AnyView {
    view! { <IconDownload size=15 /> }.into_any()
}

#[component]
pub fn SettingsPage(
    settings: RwSignal<AppSettings>,
    saved_settings: RwSignal<AppSettings>,
    #[prop(into)] is_active: Signal<bool>,
    active_tab: RwSignal<SettingsTab>,
    plugins: RwSignal<Vec<miiru_shared::plugins::InstalledPlugin>>,
    airplane_available: Signal<bool>,
) -> impl IntoView {
    let saving = RwSignal::new(false);
    let save_banner = RwSignal::new(Option::<(bool, String)>::None);
    let import_input_ref = NodeRef::<html::Input>::new();

    // Custom tracker draft inputs
    let new_tracker_name = RwSignal::new(String::new());
    let new_tracker_kind = RwSignal::new("custom_rss".to_string());
    let new_tracker_url = RwSignal::new(String::new());
    let new_tracker_apikey = RwSignal::new(String::new());
    let new_tracker_categories = RwSignal::new(String::new());
    let new_tracker_flare = RwSignal::new(false);

    // FlareSolverr, Jimaku, Watch Together & Discord status/test states
    let flare_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let flare_testing = RwSignal::new(false);
    let flare_manage_status = RwSignal::new(Option::<FlareSolverrManageStatus>::None);
    let flare_manage_busy = RwSignal::new(false);
    let flare_manage_err = RwSignal::new(Option::<String>::None);

    let jimaku_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let jimaku_testing = RwSignal::new(false);
    let show_jimaku_key = RwSignal::new(false);

    let watch_together_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let watch_together_testing = RwSignal::new(false);
    let show_watch_together_key = RwSignal::new(false);

    let discord_status = RwSignal::new(Option::<DiscordStatusResponse>::None);
    let discord_testing = RwSignal::new(false);

    let has_unsaved = Memo::new(move |_| settings.get() != saved_settings.get());

    // Refresh local FlareSolverr & Discord status when Settings becomes active or Discord tab opens.
    Effect::new(move |_| {
        if !is_active.get() {
            save_banner.set(None);
            return;
        }
        let tab = active_tab.get();
        leptos::task::spawn_local(async move {
            if let Ok(st) = api::fetch_flaresolverr_status().await {
                flare_manage_status.try_set(Some(st));
            }
            if tab == SettingsTab::Discord {
                if let Ok(ds) = api::fetch_discord_status().await {
                    discord_status.try_set(Some(ds));
                }
            } else if let Ok(ds) = api::fetch_discord_status().await {
                discord_status.try_set(Some(ds));
            }
        });
    });

    let persist_settings = move |updated: AppSettings, msg: &'static str| {
        saving.try_set(true);
        save_banner.try_set(None);
        leptos::task::spawn_local(async move {
            match api::save_settings(&updated).await {
                Ok(saved) => {
                    saved_settings.try_set(saved.clone());
                    settings.try_set(saved);
                    save_banner.try_set(Some((true, msg.to_string())));
                }
                Err(e) => {
                    save_banner.try_set(Some((false, format!("Failed saving settings: {e}"))));
                }
            }
            saving.try_set(false);
        });
    };

    let save_current_click = Callback::new(move |_| {
        persist_settings(settings.get_untracked(), "Settings saved cleanly.");
    });
    let save_current_action = Callback::new(move |()| {
        persist_settings(settings.get_untracked(), "Settings saved cleanly.");
    });

    let study_sync = expect_context::<super::study::StudySync>();
    let export_json = move |_| {
        let current = settings.get_untracked();
        saving.set(true);
        leptos::task::spawn_local(async move {
            match (
                api::fetch_kana_trainer().await,
                api::fetch_grammar_trainer().await,
                api::fetch_conjugation_trainer().await,
            ) {
                (Ok(kana), Ok(grammar), Ok(conjugation)) => {
                    let backup = miiru_shared::SettingsBackup {
                        settings: current,
                        kana_trainer: Some(kana.trainer),
                        grammar_trainer: Some(grammar.trainer),
                        conjugation_trainer: Some(conjugation.trainer),
                    };
                    match serde_json::to_string_pretty(&backup) {
                        Ok(pretty) => download_settings_json(&pretty),
                        Err(error) => save_banner.set(Some((false, format!("Failed serializing settings. {error}")))),
                    }
                }
                (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
                    save_banner.set(Some((false, format!("Could not export Study data. {error}"))));
                }
            }
            saving.set(false);
        });
    };

    fn download_settings_json(pretty: &str) {
        let parts = js_sys::Array::new();
        parts.push(&wasm_bindgen::JsValue::from_str(pretty));
        let opts = BlobPropertyBag::new();
        opts.set_type("application/json");
        let Ok(blob) = Blob::new_with_str_sequence_and_options(&parts, &opts) else {
            return;
        };
        let Ok(url) = Url::create_object_url_with_blob(&blob) else {
            return;
        };
        if let Some(doc) = web_sys::window().and_then(|w| w.document())
            && let Ok(el) = doc.create_element("a")
            && let Ok(anchor) = el.dyn_into::<HtmlAnchorElement>()
        {
            anchor.set_href(&url);
            anchor.set_download("miiru-settings.json");
            anchor.click();
        }
        let _ = Url::revoke_object_url(&url);
    }

    let on_import_file = move |ev: leptos::ev::Event| {
        let target: HtmlInputElement = event_target(&ev);
        let Some(files) = target.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        target.set_value("");
        if saving.get_untracked() || study_sync.saving.get_untracked() {
            return;
        }
        saving.set(true);
        study_sync.restoring.set(true);
        save_banner.set(None);
        leptos::task::spawn_local(async move {
            let result = async {
                let text = JsFuture::from(file.text())
                    .await
                    .ok()
                    .and_then(|value| value.as_string())
                    .ok_or_else(|| "Could not read backup file.".to_owned())?;
                let imported: miiru_shared::SettingsBackup = serde_json::from_str(&text)
                    .map_err(|error| format!("Invalid settings JSON file. {error}"))?;
                let includes_study =
                    imported.kana_trainer.is_some() || imported.grammar_trainer.is_some();
                let restored = api::restore_settings(&imported).await?;
                Ok::<_, String>((restored, includes_study))
            }.await;
            match result {
                Ok((restored, includes_study)) => {
                    saved_settings.set(restored.clone());
                    settings.set(restored);
                    if includes_study {
                        study_sync.restored.update(|n| *n += 1);
                        study_sync.grammar_version.update(|n| *n += 1);
                    }
                    save_banner.set(Some((true, "Imported settings saved to server.".to_owned())));
                }
                Err(error) => save_banner.set(Some((false, format!("Could not restore backup. {error}")))),
            }
            study_sync.restoring.set(false);
            saving.set(false);
        });
    };

    let add_custom_tracker = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let name = new_tracker_name.get_untracked().trim().to_string();
        let url = new_tracker_url.get_untracked().trim().to_string();
        if name.is_empty() || url.is_empty() {
            save_banner.set(Some((
                false,
                "Custom tracker requires both a name and URL.".to_string(),
            )));
            return;
        }
        let kind = match new_tracker_kind.get_untracked().as_str() {
            "custom_torznab" => TrackerKind::CustomTorznab,
            "rss_indexer" => TrackerKind::RssIndexer,
            "html_indexer" => TrackerKind::HtmlIndexer,
            _ => TrackerKind::CustomRss,
        };
        let slug: String = name
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id = format!(
            "custom-{}-{}",
            slug.trim_matches('-'),
            js_sys::Date::now() as u64
        );
        let api_key = new_tracker_apikey.get_untracked().trim().to_string();
        let cats = new_tracker_categories.get_untracked().trim().to_string();
        let tracker = TrackerConfig {
            id,
            name,
            kind,
            base_url: url,
            enabled: true,
            use_flaresolverr: new_tracker_flare.get_untracked(),
            api_key: (!api_key.is_empty()).then_some(api_key),
            categories: (!cats.is_empty()).then_some(cats),
            is_builtin: false,
        };

        settings.update(|s| s.trackers.push(tracker));
        save_banner.set(None);
        new_tracker_name.set(String::new());
        new_tracker_url.set(String::new());
        new_tracker_apikey.set(String::new());
        new_tracker_categories.set(String::new());
        new_tracker_flare.set(false);
    };

    let settings_nav_items = vec![
        NavItem::new("themes", "Themes", "#settings/themes").with_icon(tab_icon_themes),
        NavItem::new("trackers", "Trackers & FlareSolverr", "#settings/trackers")
            .with_icon(tab_icon_trackers),
        NavItem::new("subtitles", "Subtitles", "#settings/subtitles").with_icon(tab_icon_subtitles),
        NavItem::new("player", "Player", "#settings/player").with_icon(tab_icon_player),
        NavItem::new("plugins", "Plugins", "#settings/plugins").with_icon(|| view! { <IconPlus size=15 /> }.into_any()),
        NavItem::new("general", "General", "#settings/general").with_icon(tab_icon_general),
        NavItem::new("mining", "Anki Mining", "#settings/mining").with_icon(tab_icon_mining),
        NavItem::new("watch-together", "Watch together", "#settings/watch-together").with_icon(tab_icon_watch_together),
        NavItem::new("discord", "Discord RPC", "#settings/discord").with_icon(tab_icon_discord),
        NavItem::new("shinchoku", "Shinchoku", "#settings/shinchoku").with_icon(tab_icon_shinchoku),
        NavItem::new("study", "Study", "#settings/study").with_icon(tab_icon_study),
        NavItem::new("mcp", "MCP", "#settings/mcp").with_icon(tab_icon_mcp),
        NavItem::new("binds", "Keybinds", "#settings/binds").with_icon(tab_icon_binds),
        NavItem::new("backup", "Backup & Restore", "#settings/backup").with_icon(tab_icon_backup),
    ];
    let mobile_tab_items = settings_nav_items.clone();
    let current_slug = Signal::derive(move || active_tab.get().slug().to_string());

    fn playback_rate_items() -> Vec<PickerItem> {
        vec![
            PickerItem::new("0.75", "0.75x"),
            PickerItem::new("1.00", "1.0x"),
            PickerItem::new("1.25", "1.25x"),
            PickerItem::new("1.50", "1.5x"),
        ]
    }
    fn oped_mode_items() -> Vec<PickerItem> {
        vec![
            PickerItem::new("match_silence", "Match silence"),
            PickerItem::new("do_not_fast_forward", "Normal speed"),
            PickerItem::new("custom_speed", "Custom speed"),
        ]
    }
    fn discord_type_items() -> Vec<PickerItem> {
        vec![
            PickerItem::new("watching", "Watching"),
            PickerItem::new("playing", "Playing"),
            PickerItem::new("listening", "Listening"),
            PickerItem::new("competing", "Competing"),
        ]
    }

    view! {
        <div class="miiru-page ak-stack">
            <Section>
                <div class="miiru-settings-topbar">
                    <div class="ak-cluster" role="status" aria-live="polite">
                        {move || {
                            let (tone, text) = if saving.get() {
                                (Tone::Info, "Saving settings…".to_string())
                            } else if let Some((false, msg)) = save_banner.get() {
                                (Tone::Danger, msg)
                            } else if has_unsaved.get() {
                                (Tone::Warning, "Unsaved edits".to_string())
                            } else if let Some((true, msg)) = save_banner.get() {
                                (Tone::Success, msg)
                            } else {
                                (Tone::Success, "All changes saved".to_string())
                            };
                            view! {
                                <Badge tone=tone class="miiru-status-badge">
                                    {text}
                                </Badge>
                            }
                        }}
                    </div>
                    <div class="ak-cluster">
                        <Show when=move || has_unsaved.get()>
                            <Button
                                variant=ButtonVariant::Ghost
                                size=ButtonSize::Small
                                disabled=Signal::derive(move || saving.get())
                                on_press=Callback::new(move |_| {
                                    settings.set(saved_settings.get_untracked());
                                    save_banner.set(None);
                                })
                            >
                                "Discard"
                            </Button>
                        </Show>
                        <Button
                            variant=ButtonVariant::Primary
                            size=ButtonSize::Small
                            disabled=Signal::derive(move || saving.get())
                            on_press=save_current_click
                        >
                            <IconCheck size=14 />
                            <span>{move || if saving.get() { "Saving…" } else { "Save Settings" }}</span>
                        </Button>
                    </div>
                </div>
            </Section>

            <div class="miiru-settings-mobile-nav">
                <UnderlineNav
                    items=mobile_tab_items
                    current=current_slug
                    label="Settings sections"
                />
            </div>

            <div class="miiru-settings-layout">
                <aside class="miiru-settings-rail">
                    <NavList
                        items=settings_nav_items
                        current=current_slug
                        label="Settings sections"
                    />
                </aside>

                <div class="miiru-settings-body ak-stack" data-ak-motion=move || active_tab.get().slug()>
                    // 1. Themes
                    <Show when=move || active_tab.get() == SettingsTab::Themes>
                        <Section
                            title="Appearance & Themes"
                        >
                            <ThemeSelector
                                selected=Signal::derive(move || crate::to_ak_theme(settings.get().theme))
                                name="miiru-theme-selector"
                                label="Color Scheme"
                                themes=aikyatchi::ThemeId::ALL.to_vec()
                                preview=ThemePreview::LayoutAndSwatches
                                on_change=Callback::new(move |ak| {
                                    settings.update(|s| s.theme = crate::from_ak_theme(ak));
                                })
                            />
                        </Section>
                    </Show>

                    // 2. Trackers & FlareSolverr
                    <Show when=move || active_tab.get() == SettingsTab::Trackers>
                        <div class="ak-stack">
                            <Section
                                title="Configured Trackers"
                            >
                                <div class="ak-stack">
                                    <For
                                        each=move || settings.get().trackers
                                        key=|t| t.id.clone()
                                        children=move |tracker| {
                                            let tid = StoredValue::new(tracker.id.clone());
                                            let tracker_memo = Memo::new(move |_| {
                                                settings.with(|s| {
                                                    tid.with_value(|id| s.trackers.iter().find(|t| &t.id == id).cloned())
                                                })
                                            });
                                            let is_magnet = tracker.kind == TrackerKind::Magnet;
                                            let is_builtin = tracker.is_builtin;
                                            let is_torznab = Signal::derive(move || {
                                                tracker_memo
                                                    .get()
                                                    .is_some_and(|t| t.kind == TrackerKind::CustomTorznab)
                                            });

                                            view! {
                                                <div class="miiru-tracker-item ak-stack">
                                                    <div class="miiru-section-toolbar">
                                                        <div class="ak-cluster">
                                                            <strong>{tracker.name}</strong>
                                                            <Badge tone=Tone::Neutral>{tracker.kind.display_name()}</Badge>
                                                            {is_builtin.then(|| view! {
                                                                <Badge tone=Tone::Info>"Built-in"</Badge>
                                                            })}
                                                        </div>
                                                        <div class="ak-cluster">
                                                            <Checkbox
                                                                label="Enabled"
                                                                checked=Signal::derive(move || {
                                                                    tracker_memo.get().is_some_and(|t| t.enabled)
                                                                })
                                                                on_change=Callback::new(move |checked| {
                                                                    settings.update(|s| {
                                                                        tid.with_value(|id| {
                                                                            if let Some(t) = s.trackers.iter_mut().find(|t| &t.id == id) {
                                                                                t.enabled = checked;
                                                                            }
                                                                        });
                                                                    });
                                                                })
                                                            />
                                                            {(!is_magnet).then(|| view! {
                                                                <Checkbox
                                                                    label="FlareSolverr"
                                                                    checked=Signal::derive(move || {
                                                                        tracker_memo.get().is_some_and(|t| t.use_flaresolverr)
                                                                    })
                                                                    on_change=Callback::new(move |checked| {
                                                                        settings.update(|s| {
                                                                            tid.with_value(|id| {
                                                                                if let Some(t) = s.trackers.iter_mut().find(|t| &t.id == id) {
                                                                                    t.use_flaresolverr = checked;
                                                                                }
                                                                            });
                                                                        });
                                                                    })
                                                                />
                                                            })}
                                                            {(!is_builtin).then(|| view! {
                                                                <Button
                                                                    variant=ButtonVariant::Danger
                                                                    size=ButtonSize::Small
                                                                    accessible_label="Remove tracker"
                                                                    on_press=Callback::new(move |_| {
                                                                        settings.update(|s| {
                                                                            tid.with_value(|id| s.trackers.retain(|t| &t.id != id));
                                                                        });
                                                                    })
                                                                >
                                                                    <IconTrash2 size=14 />
                                                                </Button>
                                                            })}
                                                        </div>
                                                    </div>

                                                    {(!is_magnet).then(|| view! {
                                                        <div class="miiru-form-grid">
                                                            <Field label="Kind">
                                                                <select
                                                                    class="ak-input"
                                                                    disabled=is_builtin
                                                                    prop:value=move || {
                                                                        match tracker_memo.get().map(|t| t.kind).unwrap_or(TrackerKind::CustomRss) {
                                                                            TrackerKind::RssIndexer => "rss_indexer",
                                                                            TrackerKind::HtmlIndexer => "html_indexer",
                                                                            TrackerKind::CustomTorznab => "custom_torznab",
                                                                            TrackerKind::CustomRss => "custom_rss",
                                                                            TrackerKind::Magnet => "magnet",
                                                                        }
                                                                    }
                                                                    on:change=move |ev| {
                                                                        let next_kind = match event_target_value(&ev).as_str() {
                                                                            "rss_indexer" => TrackerKind::RssIndexer,
                                                                            "html_indexer" => TrackerKind::HtmlIndexer,
                                                                            "custom_torznab" => TrackerKind::CustomTorznab,
                                                                            _ => TrackerKind::CustomRss,
                                                                        };
                                                                        settings.update(|s| {
                                                                            tid.with_value(|id| {
                                                                                if let Some(t) = s.trackers.iter_mut().find(|t| &t.id == id) {
                                                                                    t.kind = next_kind;
                                                                                }
                                                                            });
                                                                        });
                                                                    }
                                                                >
                                                                    <option value="custom_rss">"Custom RSS"</option>
                                                                    <option value="custom_torznab">"Torznab"</option>
                                                                    <option value="rss_indexer">"RSS Indexer"</option>
                                                                    <option value="html_indexer">"HTML Indexer"</option>
                                                                </select>
                                                            </Field>
                                                            <Field label="Base URL">
                                                                <input
                                                                    class="ak-input"
                                                                    type="url"
                                                                    prop:value=move || tracker_memo.get().map(|t| t.base_url).unwrap_or_default()
                                                                    on:input=move |ev| {
                                                                        let v = event_target_value(&ev);
                                                                        settings.update(|s| {
                                                                            tid.with_value(|id| {
                                                                                if let Some(t) = s.trackers.iter_mut().find(|t| &t.id == id) {
                                                                                    t.base_url = v;
                                                                                }
                                                                            });
                                                                        });
                                                                    }
                                                                />
                                                            </Field>
                                                            <Field label="Categories / query params">
                                                                <input
                                                                    class="ak-input"
                                                                    type="text"
                                                                    placeholder="e.g. 5070 or 1_2"
                                                                    prop:value=move || tracker_memo.get().and_then(|t| t.categories).unwrap_or_default()
                                                                    on:input=move |ev| {
                                                                        let v = event_target_value(&ev);
                                                                        settings.update(|s| {
                                                                            tid.with_value(|id| {
                                                                                if let Some(t) = s.trackers.iter_mut().find(|t| &t.id == id) {
                                                                                    t.categories = (!v.trim().is_empty()).then_some(v);
                                                                                }
                                                                            });
                                                                        });
                                                                    }
                                                                />
                                                            </Field>
                                                            <Show when=move || is_torznab.get()>
                                                                <Field label="Torznab API key">
                                                                    <input
                                                                        class="ak-input"
                                                                        type="text"
                                                                        prop:value=move || tracker_memo.get().and_then(|t| t.api_key).unwrap_or_default()
                                                                        on:input=move |ev| {
                                                                            let v = event_target_value(&ev);
                                                                            settings.update(|s| {
                                                                                tid.with_value(|id| {
                                                                                    if let Some(t) = s.trackers.iter_mut().find(|t| &t.id == id) {
                                                                                        t.api_key = (!v.trim().is_empty()).then_some(v);
                                                                                    }
                                                                                });
                                                                            });
                                                                        }
                                                                    />
                                                                </Field>
                                                            </Show>
                                                        </div>
                                                    })}
                                                </div>
                                            }
                                        }
                                    />
                                </div>
                            </Section>

                            <Section
                                title="Add Custom Tracker"
                                description="Add any compatible RSS feed or Torznab indexer endpoint."
                            >
                                <form class="ak-stack" on:submit=add_custom_tracker>
                                    <div class="miiru-form-grid">
                                        <Field label="Display Name">
                                            <input
                                                class="ak-input"
                                                type="text"
                                                placeholder="My Custom Indexer"
                                                prop:value=move || new_tracker_name.get()
                                                on:input=move |ev| new_tracker_name.set(event_target_value(&ev))
                                            />
                                        </Field>
                                        <Field label="Source Type">
                                            <select
                                                class="ak-input"
                                                prop:value=move || new_tracker_kind.get()
                                                on:change=move |ev| new_tracker_kind.set(event_target_value(&ev))
                                            >
                                                <option value="custom_rss">"Custom RSS (Query with {q})"</option>
                                                <option value="custom_torznab">"Torznab API"</option>
                                                <option value="rss_indexer">"RSS Indexer"</option>
                                                <option value="html_indexer">"HTML Indexer"</option>
                                            </select>
                                        </Field>
                                        <Field label="Endpoint URL">
                                            <input
                                                class="ak-input"
                                                type="url"
                                                placeholder="https://indexer.example/torznab"
                                                prop:value=move || new_tracker_url.get()
                                                on:input=move |ev| new_tracker_url.set(event_target_value(&ev))
                                            />
                                        </Field>
                                        <Field label="API Key (optional)">
                                            <input
                                                class="ak-input"
                                                type="text"
                                                placeholder="For Torznab endpoints"
                                                prop:value=move || new_tracker_apikey.get()
                                                on:input=move |ev| new_tracker_apikey.set(event_target_value(&ev))
                                            />
                                        </Field>
                                        <Field label="Categories (optional)">
                                            <input
                                                class="ak-input"
                                                type="text"
                                                placeholder="e.g. 5070"
                                                prop:value=move || new_tracker_categories.get()
                                                on:input=move |ev| new_tracker_categories.set(event_target_value(&ev))
                                            />
                                        </Field>
                                    </div>
                                    <Checkbox
                                        label="Route through FlareSolverr"
                                        checked=Signal::derive(move || new_tracker_flare.get())
                                        on_change=Callback::new(move |checked| new_tracker_flare.set(checked))
                                    />
                                    <div class="ak-cluster">
                                        <Button kind=ButtonType::Submit variant=ButtonVariant::Primary>
                                            <IconPlus size=15 />
                                            <span>"Add Tracker"</span>
                                        </Button>
                                    </div>
                                </form>
                            </Section>

                            <Section
                                title="FlareSolverr (Cloudflare Verification)"
                                description="Install and run FlareSolverr locally alongside Miiru, or connect to an existing FlareSolverr server."
                            >
                                <div class="ak-stack">
                                    <div class="miiru-section-toolbar">
                                        <div class="ak-stack" style="gap: 4px;">
                                            <div class="ak-cluster">
                                                <strong>"Local FlareSolverr Service"</strong>
                                                {move || match flare_manage_status.get() {
                                                    Some(ref st) if st.running => view! { <Badge tone=Tone::Success>"Running"</Badge> }.into_any(),
                                                    Some(ref st) if st.installed => view! { <Badge tone=Tone::Neutral>"Stopped"</Badge> }.into_any(),
                                                    Some(_) => view! { <Badge tone=Tone::Warning>"Not Installed"</Badge> }.into_any(),
                                                    None => view! { <Badge tone=Tone::Neutral>"Checking…"</Badge> }.into_any(),
                                                }}
                                            </div>
                                            <span class="miiru-muted-note">
                                                {move || flare_manage_status.get().map(|s| s.message).unwrap_or_else(|| "Checking local FlareSolverr status...".to_string())}
                                            </span>
                                        </div>

                                        <div class="ak-cluster">
                                            <Show when=move || !flare_manage_status.get().map(|s| s.installed).unwrap_or(false)>
                                                <Button
                                                    variant=ButtonVariant::Primary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || flare_manage_busy.get())
                                                    on_press=Callback::new(move |_| {
                                                        flare_manage_busy.set(true);
                                                        flare_manage_err.set(None);
                                                        leptos::task::spawn_local(async move {
                                                            match api::install_flaresolverr().await {
                                                                Ok(st) => {
                                                                    flare_manage_status.try_set(Some(st));
                                                                    settings.try_update(|s| {
                                                                        s.flaresolverr.enabled = true;
                                                                        s.flaresolverr.auto_start = true;
                                                                    });
                                                                    if let Some(cur) = settings.try_get_untracked() {
                                                                        persist_settings(
                                                                            cur,
                                                                            "FlareSolverr installed, started, and enabled.",
                                                                        );
                                                                    }
                                                                }
                                                                Err(e) => { flare_manage_err.try_set(Some(e)); }
                                                            }
                                                            flare_manage_busy.try_set(false);
                                                        });
                                                    })
                                                >
                                                    <IconDownload size=14 />
                                                    <span>{move || if flare_manage_busy.get() { "Installing…" } else { "Install & Enable" }}</span>
                                                </Button>
                                            </Show>
                                            <Show when=move || flare_manage_status.get().map(|s| s.installed && !s.running).unwrap_or(false)>
                                                <Button
                                                    variant=ButtonVariant::Primary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || flare_manage_busy.get())
                                                    on_press=Callback::new(move |_| {
                                                        flare_manage_busy.set(true);
                                                        flare_manage_err.set(None);
                                                        leptos::task::spawn_local(async move {
                                                            match api::start_flaresolverr().await {
                                                                Ok(st) => { flare_manage_status.try_set(Some(st)); }
                                                                Err(e) => { flare_manage_err.try_set(Some(e)); }
                                                            }
                                                            flare_manage_busy.try_set(false);
                                                        });
                                                    })
                                                >
                                                    <IconPlay size=14 />
                                                    <span>"Start"</span>
                                                </Button>
                                            </Show>
                                            <Show when=move || flare_manage_status.get().map(|s| s.running).unwrap_or(false)>
                                                <Button
                                                    variant=ButtonVariant::Secondary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || flare_manage_busy.get())
                                                    on_press=Callback::new(move |_| {
                                                        flare_manage_busy.set(true);
                                                        flare_manage_err.set(None);
                                                        leptos::task::spawn_local(async move {
                                                            match api::stop_flaresolverr().await {
                                                                Ok(st) => { flare_manage_status.try_set(Some(st)); }
                                                                Err(e) => { flare_manage_err.try_set(Some(e)); }
                                                            }
                                                            flare_manage_busy.try_set(false);
                                                        });
                                                    })
                                                >
                                                    <IconSquare size=14 />
                                                    <span>"Stop"</span>
                                                </Button>
                                            </Show>
                                            <Button
                                                variant=ButtonVariant::Ghost
                                                size=ButtonSize::Small
                                                accessible_label="Refresh FlareSolverr status"
                                                disabled=Signal::derive(move || flare_manage_busy.get())
                                                on_press=Callback::new(move |_| {
                                                    leptos::task::spawn_local(async move {
                                                        if let Ok(st) = api::fetch_flaresolverr_status().await {
                                                            flare_manage_status.try_set(Some(st));
                                                        }
                                                    });
                                                })
                                            >
                                                <IconRefreshCw size=14 />
                                            </Button>
                                        </div>
                                    </div>

                                    <Show when=move || flare_manage_err.get().is_some()>
                                        <Notice tone=Tone::Danger announce=true>
                                            {move || flare_manage_err.get().unwrap_or_default()}
                                        </Notice>
                                    </Show>

                                    <div class="ak-stack" style="gap: 8px;">
                                        <Checkbox
                                            label="Enable FlareSolverr"
                                            checked=Signal::derive(move || settings.get().flaresolverr.enabled)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.flaresolverr.enabled = checked);
                                            })
                                        />
                                        <Checkbox
                                            label="Auto-start local FlareSolverr when Miiru launches"
                                            checked=Signal::derive(move || settings.get().flaresolverr.auto_start)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.flaresolverr.auto_start = checked);
                                            })
                                        />
                                    </div>

                                    <div class="miiru-form-grid">
                                        <Field label="FlareSolverr URL">
                                            <input
                                                class="ak-input"
                                                type="url"
                                                placeholder="http://localhost:8191/v1"
                                                prop:value=move || settings.get().flaresolverr.url
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    settings.update(|s| s.flaresolverr.url = v);
                                                }
                                            />
                                        </Field>
                                        <Field label="Max Timeout (ms)">
                                            <input
                                                class="ak-input"
                                                type="number"
                                                min="5000"
                                                step="1000"
                                                prop:value=move || settings.get().flaresolverr.max_timeout_ms.to_string()
                                                on:input=move |ev| {
                                                    if let Ok(ms) = event_target_value(&ev).parse::<u64>() {
                                                        settings.update(|s| s.flaresolverr.max_timeout_ms = ms);
                                                    }
                                                }
                                            />
                                        </Field>
                                    </div>

                                    <div class="ak-cluster">
                                        <Button
                                            variant=ButtonVariant::Secondary
                                            disabled=Signal::derive(move || flare_testing.get())
                                            on_press=Callback::new(move |_| {
                                                let cfg = settings.get_untracked().flaresolverr;
                                                flare_testing.set(true);
                                                flare_test_status.set(None);
                                                leptos::task::spawn_local(async move {
                                                    match api::test_flaresolverr(&cfg).await {
                                                        Ok(res) => { flare_test_status.try_set(Some((res.ok, res.message))); }
                                                        Err(e) => { flare_test_status.try_set(Some((false, e))); }
                                                    }
                                                    flare_testing.try_set(false);
                                                });
                                            })
                                        >
                                            {move || if flare_testing.get() { "Testing…" } else { "Test Connection" }}
                                        </Button>
                                    </div>

                                    {move || flare_test_status.get().map(|(ok, msg)| {
                                        let tone = if ok { Tone::Success } else { Tone::Danger };
                                        view! { <Notice tone=tone announce=true>{msg}</Notice> }
                                    })}
                                </div>
                            </Section>
                        </div>
                    </Show>

                    // 3. Subtitles
                    <Show when=move || active_tab.get() == SettingsTab::Subtitles>
                        <div class="ak-stack">
                            <Section
                                title="Jimaku.cc Provider"
                                description="Configure your Jimaku.cc API key to search and load Japanese subtitles directly inside the player."
                            >
                                <div class="ak-stack">
                                    <Checkbox
                                        label="Enable Jimaku.cc subtitle provider"
                                        checked=Signal::derive(move || settings.get().subtitles.jimaku_enabled)
                                        on_change=Callback::new(move |checked| {
                                            settings.update(|s| s.subtitles.jimaku_enabled = checked);
                                        })
                                    />

                                    <div class="miiru-form-grid">
                                        <Field label="Jimaku.cc API Key">
                                            <div class="miiru-input-action-row">
                                                <input
                                                    class="ak-input miiru-flex-1"
                                                    type=move || if show_jimaku_key.get() { "text" } else { "password" }
                                                    placeholder="Paste your Jimaku API token"
                                                    prop:value=move || settings.get().subtitles.jimaku_api_key
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.jimaku_api_key = v);
                                                        jimaku_test_status.set(None);
                                                    }
                                                />
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    accessible_label="Toggle API key visibility"
                                                    on_press=Callback::new(move |_| show_jimaku_key.update(|v| *v = !*v))
                                                >
                                                    <Show
                                                        when=move || show_jimaku_key.get()
                                                        fallback=|| view! { <IconEye size=15 /> }
                                                    >
                                                        <IconEyeOff size=15 />
                                                    </Show>
                                                </Button>
                                            </div>
                                        </Field>
                                        <Field label="Jimaku Base URL">
                                            <input
                                                class="ak-input"
                                                type="url"
                                                placeholder="https://jimaku.cc"
                                                prop:value=move || settings.get().subtitles.jimaku_base_url
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    settings.update(|s| s.subtitles.jimaku_base_url = v);
                                                }
                                            />
                                        </Field>
                                    </div>

                                    <div class="ak-cluster">
                                        <Button
                                            variant=ButtonVariant::Secondary
                                            disabled=Signal::derive(move || jimaku_testing.get())
                                            on_press=Callback::new(move |_| {
                                                let sub = settings.get_untracked().subtitles;
                                                jimaku_testing.set(true);
                                                jimaku_test_status.set(None);
                                                leptos::task::spawn_local(async move {
                                                    match api::test_jimaku(&sub.jimaku_base_url, &sub.jimaku_api_key).await {
                                                        Ok(res) => { jimaku_test_status.try_set(Some((res.ok, res.message))); }
                                                        Err(e) => { jimaku_test_status.try_set(Some((false, e))); }
                                                    }
                                                    jimaku_testing.try_set(false);
                                                });
                                            })
                                        >
                                            {move || if jimaku_testing.get() { "Testing…" } else { "Test Jimaku API" }}
                                        </Button>
                                    </div>

                                    {move || jimaku_test_status.get().map(|(ok, msg)| {
                                        let tone = if ok { Tone::Success } else { Tone::Danger };
                                        view! { <Notice tone=tone announce=true>{msg}</Notice> }
                                    })}
                                </div>
                            </Section>

                            <Section
                                title="Subtitle Rendering & Live Preview"
                            >
                                <div class="ak-stack">
                                    <div class="miiru-sub-preview-stage">
                                        <span
                                            class="miiru-subtitle-line"
                                            style=move || settings.get().subtitles.line_css()
                                        >
                                            "日本語の字幕プレビュー · Subtitle Preview"
                                        </span>
                                    </div>

                                    <div class="ak-stack" style="gap: 8px;">
                                        <Checkbox
                                            label="Auto-detect & extract embedded Japanese subtitles from streams"
                                            checked=Signal::derive(move || settings.get().subtitles.auto_load_japanese)
                                            on_change=Callback::new(move |c| settings.update(|s| s.subtitles.auto_load_japanese = c))
                                        />
                                        <Checkbox
                                            label="Strip SSA/ASS formatting tags & animations"
                                            checked=Signal::derive(move || settings.get().subtitles.strip_ass_tags)
                                            on_change=Callback::new(move |c| settings.update(|s| s.subtitles.strip_ass_tags = c))
                                        />
                                        <Checkbox
                                            label="Blur subtitles during playback for audio training (clear when hovered or paused)"
                                            checked=Signal::derive(move || settings.get().subtitles.blur_subtitles)
                                            on_change=Callback::new(move |c| settings.update(|s| s.subtitles.blur_subtitles = c))
                                        />
                                        <Checkbox
                                            label="Highlight learning grammar in subtitles"
                                            checked=Signal::derive(move || settings.get().subtitles.highlight_learning_grammar)
                                            on_change=Callback::new(move |c| settings.update(|s| s.subtitles.highlight_learning_grammar = c))
                                        />
                                    </div>

                                    <div class="miiru-form-grid">
                                        <Field label="Font Size (px)">
                                            <input
                                                class="ak-input"
                                                type="number"
                                                min="14"
                                                max="64"
                                                prop:value=move || settings.get().subtitles.font_size_px.to_string()
                                                on:input=move |ev| {
                                                    if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                        settings.update(|s| s.subtitles.font_size_px = v);
                                                    }
                                                }
                                            />
                                        </Field>
                                        <Field label="Bottom Offset (px)">
                                            <input
                                                class="ak-input"
                                                type="number"
                                                min="8"
                                                max="240"
                                                prop:value=move || settings.get().subtitles.bottom_offset_px.to_string()
                                                on:input=move |ev| {
                                                    if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                        settings.update(|s| s.subtitles.bottom_offset_px = v);
                                                    }
                                                }
                                            />
                                        </Field>
                                        <Field label="Text Color">
                                            <div class="miiru-color-row">
                                                <input
                                                    class="miiru-color-swatch"
                                                    type="color"
                                                    prop:value=move || settings.get().subtitles.text_color
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.text_color = v);
                                                    }
                                                />
                                                <input
                                                    class="ak-input miiru-flex-1"
                                                    type="text"
                                                    prop:value=move || settings.get().subtitles.text_color
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.text_color = v);
                                                    }
                                                />
                                            </div>
                                        </Field>
                                        <Field label="Background Color">
                                            <div class="miiru-color-row">
                                                <input
                                                    class="miiru-color-swatch"
                                                    type="color"
                                                    prop:value=move || settings.get().subtitles.background_color
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.background_color = v);
                                                    }
                                                />
                                                <input
                                                    class="ak-input miiru-flex-1"
                                                    type="text"
                                                    prop:value=move || settings.get().subtitles.background_color
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.background_color = v);
                                                    }
                                                />
                                            </div>
                                        </Field>
                                        <Field label="Outline Color">
                                            <div class="miiru-color-row">
                                                <input
                                                    class="miiru-color-swatch"
                                                    type="color"
                                                    prop:value=move || settings.get().subtitles.outline_color
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.outline_color = v);
                                                    }
                                                />
                                                <input
                                                    class="ak-input miiru-flex-1"
                                                    type="text"
                                                    prop:value=move || settings.get().subtitles.outline_color
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.subtitles.outline_color = v);
                                                    }
                                                />
                                            </div>
                                        </Field>
                                    </div>

                                    <div class="miiru-form-grid">
                                        <div class="ak-stack" style="gap: 4px;">
                                            <Slider
                                                label="Text Opacity"
                                                value=Signal::derive(move || settings.get().subtitles.text_opacity as f64)
                                                options=SliderOptions { min: 0.0, max: 100.0, step: Some(1.0) }
                                                on_input=Callback::new(move |val: f64| {
                                                    settings.update(|s| s.subtitles.text_opacity = val.round().clamp(0.0, 100.0) as u32);
                                                })
                                            />
                                            <small class="miiru-muted-note">
                                                {move || format!("{}%", settings.get().subtitles.text_opacity)}
                                            </small>
                                        </div>
                                        <div class="ak-stack" style="gap: 4px;">
                                            <Slider
                                                label="Background Opacity"
                                                value=Signal::derive(move || settings.get().subtitles.background_opacity as f64)
                                                options=SliderOptions { min: 0.0, max: 100.0, step: Some(1.0) }
                                                on_input=Callback::new(move |val: f64| {
                                                    settings.update(|s| s.subtitles.background_opacity = val.round().clamp(0.0, 100.0) as u32);
                                                })
                                            />
                                            <small class="miiru-muted-note">
                                                {move || format!("{}%", settings.get().subtitles.background_opacity)}
                                            </small>
                                        </div>
                                        <div class="ak-stack" style="gap: 4px;">
                                            <Slider
                                                label="Outline Thickness"
                                                value=Signal::derive(move || settings.get().subtitles.outline_width_px as f64)
                                                options=SliderOptions { min: 0.0, max: 8.0, step: Some(1.0) }
                                                on_input=Callback::new(move |val: f64| {
                                                    settings.update(|s| s.subtitles.outline_width_px = val.round().clamp(0.0, 8.0) as u32);
                                                })
                                            />
                                            <small class="miiru-muted-note">
                                                {move || format!("{} px", settings.get().subtitles.outline_width_px)}
                                            </small>
                                        </div>
                                    </div>

                                    <Divider />

                                    <div class="ak-stack">
                                        <div class="miiru-section-toolbar">
                                            <h3 class="miiru-subsection-title">"Anki Word Highlights"</h3>
                                            <Button
                                                variant=ButtonVariant::Ghost
                                                size=ButtonSize::Small
                                                on_press=Callback::new(move |_| {
                                                    settings.update(|s| {
                                                        let defaults = AnkiHighlights::default();
                                                        let mut h = s.anki_highlights();
                                                        h.young_color = defaults.young_color;
                                                        h.mature_color = defaults.mature_color;
                                                        h.leech_color = defaults.leech_color;
                                                        h.other_color = defaults.other_color;
                                                        s.subtitles.anki_highlights = Some(h);
                                                    });
                                                })
                                            >
                                                "Reset colors"
                                            </Button>
                                        </div>
                                        {[
                                            ("Highlight Anki words in subtitles and the cue list", 0_usize),
                                            ("Young cards", 1),
                                            ("Mature cards", 2),
                                            ("Leeches", 3),
                                            ("Other cards, including new and learning cards", 4),
                                        ].into_iter().map(|(label, index)| view! {
                                            <div class="miiru-highlight-row">
                                                <Checkbox
                                                    label=label
                                                    disabled=Signal::derive(move || {
                                                        index != 0 && !settings.with(|s| s.anki_highlights().enabled)
                                                    })
                                                    checked=Signal::derive(move || settings.with(|s| {
                                                        let h = s.anki_highlights();
                                                        [h.enabled, h.young, h.mature, h.leech, h.other][index]
                                                    }))
                                                    on_change=Callback::new(move |checked| settings.update(|s| {
                                                        let mut h = s.anki_highlights();
                                                        match index {
                                                            0 => h.enabled = checked,
                                                            1 => h.young = checked,
                                                            2 => h.mature = checked,
                                                            3 => h.leech = checked,
                                                            _ => h.other = checked,
                                                        }
                                                        s.subtitles.anki_highlights = Some(h);
                                                        s.mining.highlight_mined_words = false;
                                                    }))
                                                />
                                                {(index > 0).then(|| view! {
                                                    <input
                                                        class="miiru-color-swatch"
                                                        type="color"
                                                        disabled=move || !settings.with(|s| s.anki_highlights().enabled)
                                                        prop:value=move || settings.with(|s| {
                                                            let h = s.anki_highlights();
                                                            match index {
                                                                1 => h.young_color,
                                                                2 => h.mature_color,
                                                                3 => h.leech_color,
                                                                _ => h.other_color,
                                                            }
                                                        })
                                                        on:input=move |ev| {
                                                            let col = event_target_value(&ev);
                                                            settings.update(|s| {
                                                                let mut h = s.anki_highlights();
                                                                match index {
                                                                    1 => h.young_color = col,
                                                                    2 => h.mature_color = col,
                                                                    3 => h.leech_color = col,
                                                                    _ => h.other_color = col,
                                                                }
                                                                s.subtitles.anki_highlights = Some(h);
                                                            });
                                                        }
                                                    />
                                                })}
                                            </div>
                                        }).collect_view()}
                                    </div>
                                </div>
                            </Section>
                        </div>
                    </Show>

                    <Show when=move || active_tab.get() == SettingsTab::Plugins>
                        <plugins::PluginsPanel plugins=plugins />
                    </Show>

                    // 3b. Player
                    <Show when=move || active_tab.get() == SettingsTab::Player>
                        <div class="ak-stack">
                            <Section title="Video player">
                                <Show
                                    when=move || airplane_available.get()
                                    fallback=move || view! {
                                        <p>"Aikyatchi"</p>
                                        <a href="#settings/plugins">"Manage player plugins"</a>
                                    }
                                >
                                    <SegmentedPicker
                                        name="video-player-kind"
                                        label="Player"
                                        show_label=true
                                        size=ButtonSize::Small
                                        items=vec![PickerItem::new("aikyatchi", "Aikyatchi"), PickerItem::new("airplane", "Airplane")]
                                        selected=Signal::derive(move || match settings.get().general.player_kind {
                                            PlayerKind::Aikyatchi => "aikyatchi".to_string(),
                                            PlayerKind::Airplane => "airplane".to_string(),
                                        })
                                        on_change=Callback::new(move |choice: String| {
                                            settings.update(|s| s.general.player_kind = if choice == "airplane" {
                                                PlayerKind::Airplane
                                            } else {
                                                PlayerKind::Aikyatchi
                                            });
                                        })
                                    />
                                </Show>
                            </Section>
                            <Section title="Player appearance">
                                <aikyatchi::PanelGrid min_rem=13>
                                    <aikyatchi::PreferenceGroup label="Video and control bar">
                                        <Checkbox
                                            label="Transparent controls"
                                            checked=Signal::derive(move || settings.get().general.transparent_control_bar)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.general.transparent_control_bar = checked);
                                            })
                                        />
                                        <Checkbox
                                            label="Black video borders"
                                            checked=Signal::derive(move || settings.get().general.pitch_black_video_borders)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.general.pitch_black_video_borders = checked);
                                            })
                                        />
                                    </aikyatchi::PreferenceGroup>
                                    <aikyatchi::PreferenceGroup label="Visibility">
                                        <Checkbox
                                            label="Auto-hide controls and cursor during playback"
                                            checked=Signal::derive(move || settings.get().general.auto_hide_controls)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.general.auto_hide_controls = checked);
                                            })
                                        />
                                        <Field label="Hide after (seconds)">
                                            <input
                                                class="ak-input"
                                                type="number"
                                                disabled=move || !settings.get().general.auto_hide_controls
                                                min="1"
                                                max="30"
                                                step="1"
                                                prop:value=move || settings.get().general.controls_hide_timeout_sec.to_string()
                                                on:input=move |ev| {
                                                    if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                        settings.update(|s| s.general.controls_hide_timeout_sec = v.clamp(1, 30));
                                                    }
                                                }
                                            />
                                        </Field>
                                    </aikyatchi::PreferenceGroup>
                                    <aikyatchi::PreferenceGroup label="Timeline">
                                        <Checkbox
                                            label="Chapter markers"
                                            checked=Signal::derive(move || settings.get().general.show_chapters)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.general.show_chapters = checked);
                                            })
                                        />
                                        <Checkbox
                                            label="Highlight openings and endings"
                                            checked=Signal::derive(move || settings.get().general.highlight_op_ed)
                                            on_change=Callback::new(move |checked| {
                                                settings.update(|s| s.general.highlight_op_ed = checked);
                                            })
                                        />
                                    </aikyatchi::PreferenceGroup>
                                </aikyatchi::PanelGrid>
                            </Section>
                            <Section
                                title="Control Bar Layout"
                                description="Drag controls between Left Bar, Right Bar, Settings Popover, and Hidden zones. Changes sync live with the player."
                            >
                                <div class="ak-stack">
                                    <PlayerBarCustomizer
                                        items=player_bar_customizer_items()
                                        layout=Signal::derive(move || {
                                            settings.with(|s| resolve_player_bar_layout(s.general.player_bar_layout.as_ref()))
                                        })
                                        default_layout=default_player_bar_layout()
                                        on_change=Callback::new(move |next| {
                                            settings.update(|s| {
                                                s.general.player_bar_layout = Some(to_layout_config(&next));
                                            });
                                        })
                                    />
                                    <div class="ak-cluster">
                                        <Button
                                            variant=ButtonVariant::Primary
                                            on_press=Callback::new(move |_| {
                                                persist_settings(
                                                    settings.get_untracked(),
                                                    "Player settings saved.",
                                                );
                                            })
                                        >
                                            <IconCheck size=15 />
                                            <span>"Save Player Settings"</span>
                                        </Button>
                                    </div>
                                </div>
                            </Section>
                        </div>
                    </Show>

                    // 4. General
                    <Show when=move || active_tab.get() == SettingsTab::General>
                        <Section
                            title="General & Player Behavior"
                        >
                            <div class="ak-stack">
                                <div class="miiru-form-grid">
                                    <Field label="Stream Cache (MB)">
                                        <input
                                            class="ak-input"
                                            type="number"
                                            min="32"
                                            max="4096"
                                            step="32"
                                            prop:value=move || settings.get().general.stream_cache_mb.to_string()
                                            on:input=move |ev| {
                                                if let Ok(v) = event_target_value(&ev).parse::<u64>() {
                                                    settings.update(|s| s.general.stream_cache_mb = v);
                                                }
                                            }
                                        />
                                    </Field>
                                    <Field label="Seek Step (seconds)">
                                        <input
                                            class="ak-input"
                                            type="number"
                                            min="1"
                                            max="60"
                                            step="1"
                                            prop:value=move || settings.get().general.step_seconds.to_string()
                                            on:input=move |ev| {
                                                if let Ok(v) = event_target_value(&ev).parse::<f64>() {
                                                    settings.update(|s| s.general.step_seconds = v);
                                                }
                                            }
                                        />
                                    </Field>
                                </div>

                                <div class="miiru-form-grid">
                                    <SegmentedPicker
                                        name="general-default-rate"
                                        label="Default Playback Rate"
                                        show_label=true
                                        size=ButtonSize::Small
                                        items=playback_rate_items()
                                        selected=Signal::derive(move || format!("{:.2}", settings.get().general.default_playback_rate))
                                        on_change=Callback::new(move |val: String| {
                                            if let Ok(v) = val.parse::<f64>() {
                                                settings.update(|s| s.general.default_playback_rate = v);
                                            }
                                        })
                                    />
                                    <SegmentedPicker
                                        name="general-oped-mode"
                                        label="Opening / Ending Fast-Forward Mode"
                                        show_label=true
                                        size=ButtonSize::Small
                                        items=oped_mode_items()
                                        selected=Signal::derive(move || {
                                            match settings.get().general.op_ed_speed_mode {
                                                OpEdSpeedMode::MatchSilence => "match_silence",
                                                OpEdSpeedMode::DoNotFastForward => "do_not_fast_forward",
                                                OpEdSpeedMode::CustomSpeed => "custom_speed",
                                            }.to_string()
                                        })
                                        on_change=Callback::new(move |val: String| {
                                            let mode = match val.as_str() {
                                                "do_not_fast_forward" => OpEdSpeedMode::DoNotFastForward,
                                                "custom_speed" => OpEdSpeedMode::CustomSpeed,
                                                _ => OpEdSpeedMode::MatchSilence,
                                            };
                                            settings.update(|s| s.general.op_ed_speed_mode = mode);
                                        })
                                    />
                                </div>

                                <div class="miiru-form-grid">
                                    <Field label="Non-Dialogue Fast-Forward Speed">
                                        <select
                                            class="ak-input"
                                            prop:value=move || format!("{:.2}", settings.get().general.fast_forward_silence_rate)
                                            on:change=move |ev| {
                                                if let Ok(rate) = event_target_value(&ev).parse::<f64>() {
                                                    settings.update(|s| s.general.fast_forward_silence_rate = rate.clamp(1.1, 8.0));
                                                }
                                            }
                                        >
                                            <option value="1.25">"1.25x"</option>
                                            <option value="1.50">"1.5x"</option>
                                            <option value="1.75">"1.75x"</option>
                                            <option value="2.00">"2.0x"</option>
                                            <option value="2.50">"2.5x"</option>
                                            <option value="3.00">"3.0x"</option>
                                            <option value="4.00">"4.0x"</option>
                                        </select>
                                    </Field>
                                    <Field label="Minimum Silence Gap Before Speed-Up (ms)">
                                        <input
                                            class="ak-input"
                                            type="number"
                                            min="500"
                                            max="30000"
                                            step="250"
                                            prop:value=move || settings.get().general.fast_forward_min_gap_ms.to_string()
                                            on:input=move |ev| {
                                                if let Ok(ms) = event_target_value(&ev).parse::<u64>() {
                                                    settings.update(|s| s.general.fast_forward_min_gap_ms = ms);
                                                }
                                            }
                                        />
                                    </Field>
                                    <Show when=move || settings.get().general.op_ed_speed_mode == OpEdSpeedMode::CustomSpeed>
                                        <Field label="Custom Opening / Ending Speed">
                                            <select
                                                class="ak-input"
                                                prop:value=move || format!("{:.2}", settings.get().general.op_ed_speed_rate)
                                                on:change=move |ev| {
                                                    if let Ok(rate) = event_target_value(&ev).parse::<f64>() {
                                                        settings.update(|s| s.general.op_ed_speed_rate = rate.clamp(1.1, 8.0));
                                                    }
                                                }
                                            >
                                                <option value="1.50">"1.5x"</option>
                                                <option value="2.00">"2.0x"</option>
                                                <option value="2.50">"2.5x"</option>
                                                <option value="3.00">"3.0x"</option>
                                                <option value="3.50">"3.5x"</option>
                                                <option value="4.00">"4.0x"</option>
                                            </select>
                                        </Field>
                                    </Show>
                                </div>

                                <Divider />

                                <aikyatchi::PanelGrid min_rem=13>
                                    <aikyatchi::PreferenceGroup label="Playback">
                                        <Checkbox
                                            label="Normalize audio levels"
                                            checked=Signal::derive(move || settings.get().general.audio_normalization)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.audio_normalization = c))
                                        />
                                        <Checkbox
                                            label="Autoplay next episode when finished"
                                            checked=Signal::derive(move || settings.get().general.autoplay_next)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.autoplay_next = c))
                                        />
                                        <Checkbox
                                            label="Show seek buttons"
                                            checked=Signal::derive(move || settings.get().general.show_seek_buttons)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.show_seek_buttons = c))
                                        />
                                    </aikyatchi::PreferenceGroup>
                                    <aikyatchi::PreferenceGroup label="Automatic skipping">
                                        <Checkbox
                                            label="Auto-skip Opening chapters"
                                            checked=Signal::derive(move || settings.get().general.auto_skip_opening)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.auto_skip_opening = c))
                                        />
                                        <Checkbox
                                            label="Auto-skip Ending chapters"
                                            checked=Signal::derive(move || settings.get().general.auto_skip_ending)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.auto_skip_ending = c))
                                        />
                                        <Checkbox
                                            label="Fast-forward silence"
                                            checked=Signal::derive(move || settings.get().general.auto_fast_forward_silence)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.auto_fast_forward_silence = c))
                                        />
                                    </aikyatchi::PreferenceGroup>
                                    <aikyatchi::PreferenceGroup label="Subtitles">
                                        <Checkbox
                                            label="Fetch subtitles automatically"
                                            checked=Signal::derive(move || settings.get().general.auto_fetch_subtitles)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.auto_fetch_subtitles = c))
                                        />
                                        <Checkbox
                                            label="Pause on subtitle hover"
                                            checked=Signal::derive(move || settings.get().general.pause_on_subtitle_hover)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.pause_on_subtitle_hover = c))
                                        />
                                        <Checkbox
                                            label="Pause after each cue"
                                            checked=Signal::derive(move || settings.get().general.auto_pause_at_cue_end)
                                            on_change=Callback::new(move |c| settings.update(|s| s.general.auto_pause_at_cue_end = c))
                                        />
                                    </aikyatchi::PreferenceGroup>
                                </aikyatchi::PanelGrid>
                            </div>
                        </Section>
                    </Show>

                    // 5. Mining
                    <Show when=move || active_tab.get() == SettingsTab::Mining>
                        <MiningSettingsPanel settings=settings on_save=save_current_action />
                    </Show>

                    // 6. Watch together
                    <Show when=move || active_tab.get() == SettingsTab::WatchTogether>
                        <Section
                            title="Watch together"
                        >
                            <div class="ak-stack">
                                <div class="miiru-watch-connection">
                                    <Checkbox
                                        label="Use a standalone server"
                                        checked=Signal::derive(move || !settings.with(|s| s.watch_together.uses_shinchoku()))
                                        on_change=Callback::new(move |checked: bool| {
                                            settings.update(|s| s.watch_together.use_shinchoku = Some(!checked));
                                            show_watch_together_key.set(false);
                                            watch_together_test_status.set(None);
                                        })
                                    />
                                    <Show
                                        when=move || !settings.with(|s| s.watch_together.uses_shinchoku())
                                        fallback=|| view! {
                                            <p class="miiru-watch-account">"Uses your Shinchoku account. " <a href="#settings/shinchoku">"Account settings"</a></p>
                                        }
                                    >
                                        <Field label="Server URL">
                                            <input
                                                class="ak-input"
                                                type="url"
                                                placeholder="http://127.0.0.1:4242"
                                                prop:value=move || settings.get().watch_together.url
                                                on:input=move |ev| {
                                                    let v = event_target_value(&ev);
                                                    settings.update(|s| s.watch_together.url = v);
                                                    watch_together_test_status.set(None);
                                                }
                                            />
                                        </Field>
                                        <Field label="API Key">
                                            <div class="miiru-input-action-row">
                                                <input
                                                    class="ak-input miiru-flex-1"
                                                    type=move || if show_watch_together_key.get() { "text" } else { "password" }
                                                    prop:value=move || settings.get().watch_together.api_key
                                                    on:input=move |ev| {
                                                        let v = event_target_value(&ev);
                                                        settings.update(|s| s.watch_together.api_key = v);
                                                        watch_together_test_status.set(None);
                                                    }
                                                />
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    accessible_label="Toggle API key visibility"
                                                    on_press=Callback::new(move |_| show_watch_together_key.update(|v| *v = !*v))
                                                >
                                                    <Show
                                                        when=move || show_watch_together_key.get()
                                                        fallback=|| view! { <IconEye size=15 /> }
                                                    >
                                                        <IconEyeOff size=15 />
                                                    </Show>
                                                </Button>
                                            </div>
                                        </Field>
                                    </Show>
                                    <Field label="Display Name">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            placeholder="Learner"
                                            prop:value=move || settings.get().watch_together.display_name
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.watch_together.display_name = v);
                                            }
                                        />
                                    </Field>
                                </div>

                                <div class="ak-cluster">
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        disabled=Signal::derive(move || watch_together_testing.get())
                                        on_press=Callback::new(move |_| {
                                            let cfg = settings.get_untracked().watch_together;
                                            watch_together_testing.set(true);
                                            watch_together_test_status.set(None);
                                            leptos::task::spawn_local(async move {
                                                match api::test_watch_together(&cfg).await {
                                                    Ok(res) => { watch_together_test_status.try_set(Some((res.ok, res.message))); }
                                                    Err(e) => { watch_together_test_status.try_set(Some((false, e))); }
                                                }
                                                watch_together_testing.try_set(false);
                                            });
                                        })
                                    >
                                        {move || if watch_together_testing.get() { "Testing…" } else { "Test Connection" }}
                                    </Button>
                                </div>

                                <Show when=move || watch_together_test_status.get().is_some()>
                                    {move || watch_together_test_status.get().map(|(ok, msg)| {
                                        let tone = if ok { Tone::Success } else { Tone::Danger };
                                        view! { <Notice tone=tone announce=true>{msg}</Notice> }
                                    })}
                                </Show>
                            </div>
                        </Section>
                    </Show>

                    // 7. Discord RPC
                    <Show when=move || active_tab.get() == SettingsTab::Discord>
                        <Section
                            title="Discord Rich Presence"
                            description="Display your active Miiru session, episode progress, mined word count, and latest word on Discord."
                        >
                            <div class="ak-stack">
                                <div class="miiru-section-toolbar">
                                    <div class="ak-cluster">
                                        {move || match discord_status.get() {
                                            Some(st) => {
                                                let (tone, text) = if !st.enabled {
                                                    (Tone::Neutral, "Disabled".to_string())
                                                } else if st.connected {
                                                    (Tone::Success, format!("Connected ({})", st.socket_path.as_deref().unwrap_or("IPC")))
                                                } else {
                                                    (Tone::Danger, "Disconnected".to_string())
                                                };
                                                view! { <Badge tone=tone>{text}</Badge> }.into_any()
                                            }
                                            None => view! { <Badge tone=Tone::Neutral>"Checking status…"</Badge> }.into_any(),
                                        }}
                                    </div>
                                    <div class="ak-cluster">
                                        <Button
                                            variant=ButtonVariant::Ghost
                                            size=ButtonSize::Small
                                            on_press=Callback::new(move |_| {
                                                settings.update(|s| {
                                                    let cur_id = s.discord.client_id.clone();
                                                    s.discord = miiru_shared::DiscordRpcConfig {
                                                        client_id: cur_id,
                                                        ..Default::default()
                                                    };
                                                });
                                            })
                                        >
                                            "Reset defaults"
                                        </Button>
                                    </div>
                                </div>

                                {move || discord_status.get().and_then(|st| {
                                    st.last_error.map(|err| view! {
                                        <Notice tone=Tone::Warning>{err}</Notice>
                                    })
                                })}

                                <Checkbox
                                    label="Enable Discord Rich Presence"
                                    checked=Signal::derive(move || settings.get().discord.enabled)
                                    on_change=Callback::new(move |c| settings.update(|s| s.discord.enabled = c))
                                />

                                <SegmentedPicker
                                    name="discord-activity-type"
                                    label="Activity Type"
                                    show_label=true
                                    size=ButtonSize::Small
                                    items=discord_type_items()
                                    selected=Signal::derive(move || {
                                        match settings.get().discord.activity_type {
                                            DiscordActivityType::Watching => "watching",
                                            DiscordActivityType::Playing => "playing",
                                            DiscordActivityType::Listening => "listening",
                                            DiscordActivityType::Competing => "competing",
                                        }.to_string()
                                    })
                                    on_change=Callback::new(move |val: String| {
                                        let kind = match val.as_str() {
                                            "playing" => DiscordActivityType::Playing,
                                            "listening" => DiscordActivityType::Listening,
                                            "competing" => DiscordActivityType::Competing,
                                            _ => DiscordActivityType::Watching,
                                        };
                                        settings.update(|s| s.discord.activity_type = kind);
                                    })
                                />

                                <Field label="Discord Application Client ID" hint="Leave empty to use Miiru's built-in Application ID.">
                                    <input
                                        class="ak-input"
                                        type="text"
                                        placeholder="Optional custom Discord Application ID"
                                        prop:value=move || settings.get().discord.client_id
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.client_id = v);
                                        }
                                    />
                                </Field>

                                <aikyatchi::PanelGrid min_rem=13>
                                    <aikyatchi::PreferenceGroup label="Episode details">
                                        <Checkbox
                                            label="Show title"
                                            checked=Signal::derive(move || settings.get().discord.show_title)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_title = c))
                                        />
                                        <Checkbox
                                            label="Show episode number"
                                            checked=Signal::derive(move || settings.get().discord.show_episode)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_episode = c))
                                        />
                                        <Checkbox
                                            label="Show elapsed playback timer"
                                            checked=Signal::derive(move || settings.get().discord.show_elapsed_time)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_elapsed_time = c))
                                        />
                                    </aikyatchi::PreferenceGroup>
                                    <aikyatchi::PreferenceGroup label="Mining activity">
                                        <Checkbox
                                            label="Show total mined words count"
                                            checked=Signal::derive(move || settings.get().discord.show_words_mined)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_words_mined = c))
                                        />
                                        <Checkbox
                                            label="Show latest mined word"
                                            checked=Signal::derive(move || settings.get().discord.show_latest_word)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_latest_word = c))
                                        />
                                    </aikyatchi::PreferenceGroup>
                                    <aikyatchi::PreferenceGroup label="Status">
                                        <Checkbox
                                            label="Show paused indicator when video is paused"
                                            checked=Signal::derive(move || settings.get().discord.show_pause_indicator)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_pause_indicator = c))
                                        />
                                        <Checkbox
                                            label="Show presence while browsing library / idle"
                                            checked=Signal::derive(move || settings.get().discord.show_when_idle)
                                            on_change=Callback::new(move |c| settings.update(|s| s.discord.show_when_idle = c))
                                        />
                                    </aikyatchi::PreferenceGroup>
                                </aikyatchi::PanelGrid>

                                <div class="miiru-form-grid">
                                    <Field label="Playing Details Template" hint="Placeholders: {title}, {episode}, {count}, {latest}">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.details_template
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.details_template = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Playing State Template">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.state_template
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.state_template = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Idle Details Text">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.idle_details
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.idle_details = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Idle State Text">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.idle_state
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.idle_state = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Large Image Asset Key (optional)">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.large_image_key
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.large_image_key = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Large Image Tooltip">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.large_image_text
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.large_image_text = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Small Image Asset Key (optional)">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.small_image_key
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.small_image_key = v);
                                            }
                                        />
                                    </Field>
                                    <Field label="Small Image Tooltip">
                                        <input
                                            class="ak-input"
                                            type="text"
                                            prop:value=move || settings.get().discord.small_image_text
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.discord.small_image_text = v);
                                            }
                                        />
                                    </Field>
                                </div>

                                <div class="ak-cluster">
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        disabled=Signal::derive(move || discord_testing.get())
                                        on_press=Callback::new(move |_| {
                                            let current = settings.get_untracked();
                                            discord_testing.set(true);
                                            leptos::task::spawn_local(async move {
                                                if let Ok(saved) = api::save_settings(&current).await {
                                                    saved_settings.try_set(saved.clone());
                                                    settings.try_set(saved);
                                                }
                                                if let Ok(st) = api::test_discord_connection().await {
                                                    discord_status.try_set(Some(st));
                                                }
                                                discord_testing.try_set(false);
                                            });
                                        })
                                    >
                                        {move || if discord_testing.get() { "Testing…" } else { "Save & Test Discord RPC" }}
                                    </Button>
                                </div>
                            </div>
                        </Section>
                    </Show>

                    // 8. Shinchoku
                    <Show when=move || active_tab.get() == SettingsTab::Shinchoku>
                        <ShinchokuSettings settings=settings on_save=save_current_action />
                    </Show>

                    // 9. Study
                    <Show when=move || active_tab.get() == SettingsTab::Study>
                        <StudySettings settings=settings on_save=save_current_action />
                    </Show>

                    // 10. MCP
                    <Show when=move || active_tab.get() == SettingsTab::Mcp>
                        <McpSettingsPanel
                            settings=settings
                            saved_settings=saved_settings
                            on_save=save_current_action
                        />
                    </Show>

                    // 9. Keybinds
                    <Show when=move || active_tab.get() == SettingsTab::Binds>
                        <BindSettings settings=settings />
                    </Show>

                    // 10. Backup
                    <Show when=move || active_tab.get() == SettingsTab::Backup>
                        <Section
                            title="Backup & Restore Settings"
                        >
                            <div class="miiru-card-grid">
                                <Section
                                    title="Export Configuration"
                                    description="Download settings and study progress as miiru-settings.json."
                                >
                                    <Button
                                        variant=ButtonVariant::Primary
                                        disabled=Signal::derive(move || saving.get() || study_sync.saving.get())
                                        on_press=Callback::new(export_json)
                                    >
                                        <IconDownload size=15 />
                                        <span>"Export Settings JSON"</span>
                                    </Button>
                                </Section>

                                <Section
                                    title="Restore Configuration"
                                    description="Upload a previously exported JSON file to overwrite and persist your server configuration."
                                >
                                    <div>
                                        <input
                                            node_ref=import_input_ref
                                            type="file"
                                            accept=".json,application/json"
                                            style="display: none;"
                                            on:change=on_import_file
                                        />
                                        <Button
                                            variant=ButtonVariant::Secondary
                                            disabled=Signal::derive(move || saving.get() || study_sync.saving.get())
                                            on_press=Callback::new(move |_| {
                                                if let Some(el) = import_input_ref.get_untracked() {
                                                    el.click();
                                                }
                                            })
                                        >
                                            <IconUpload size=15 />
                                            <span>"Import Settings JSON"</span>
                                        </Button>
                                    </div>
                                </Section>
                            </div>
                        </Section>
                    </Show>
                </div>
            </div>
        </div>
    }
}
