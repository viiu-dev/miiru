mod binds;
mod mining;
mod shinchoku;

use leptos::{html, prelude::*};
use miiru_shared::{
    theme::ThemeId, AppSettings, DiscordActivityType, DiscordStatusResponse,
    FlareSolverrManageStatus, OpEdSpeedMode, TrackerConfig, TrackerKind,
};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{Blob, BlobPropertyBag, FileReader, HtmlAnchorElement, HtmlInputElement, Url};

use crate::{
    api,
    icons::{
        IconCaptions, IconCheck, IconDownload, IconEye, IconEyeOff, IconPalette, IconPlay,
        IconPlus, IconRadio, IconRefreshCw, IconSliders, IconSparkles, IconSquare, IconTrash2,
        IconUpload, IconUsers,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Themes,
    Trackers,
    Subtitles,
    General,
    Mining,
    Atsumaru,
    Discord,
    Shinchoku,
    Binds,
    Backup,
}

#[component]
pub fn SettingsPage(
    settings: RwSignal<AppSettings>,
    saved_settings: RwSignal<AppSettings>,
    #[prop(into)] is_active: Signal<bool>,
    active_tab: RwSignal<SettingsTab>,
) -> impl IntoView {
    let saving = RwSignal::new(false);
    let save_banner = RwSignal::new(Option::<(bool, String)>::None);
    let import_input_ref = NodeRef::<html::Input>::new();

    // Custom tracker form state
    let new_tracker_name = RwSignal::new(String::new());
    let new_tracker_kind = RwSignal::new("custom_rss".to_string());
    let new_tracker_url = RwSignal::new(String::new());
    let new_tracker_apikey = RwSignal::new(String::new());
    let new_tracker_categories = RwSignal::new(String::new());
    let new_tracker_flare = RwSignal::new(false);

    // FlareSolverr & Jimaku test / manage states
    let flare_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let flare_testing = RwSignal::new(false);
    let flare_manage_status = RwSignal::new(Option::<FlareSolverrManageStatus>::None);
    let flare_manage_busy = RwSignal::new(false);
    let flare_manage_err = RwSignal::new(Option::<String>::None);

    let jimaku_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let jimaku_testing = RwSignal::new(false);
    let show_jimaku_key = RwSignal::new(false);

    let atsumaru_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let atsumaru_testing = RwSignal::new(false);
    let show_atsumaru_key = RwSignal::new(false);

    let discord_status = RwSignal::new(Option::<DiscordStatusResponse>::None);
    let discord_testing = RwSignal::new(false);

    let has_unsaved = Memo::new(move |_| settings.get() != saved_settings.get());

    // Refresh local FlareSolverr & Discord RPC status when entering Settings
    Effect::new(move |_| {
        if !is_active.get() {
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(st) = api::fetch_flaresolverr_status().await {
                flare_manage_status.try_set(Some(st));
            }
            if let Ok(ds) = api::fetch_discord_status().await {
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

    let save_current = move |_| {
        persist_settings(settings.get_untracked(), "Settings saved to server.");
    };

    let export_json = move |_| {
        let current = settings.get_untracked();
        let Ok(pretty) = serde_json::to_string_pretty(&current) else {
            save_banner.set(Some((false, "Failed serializing settings.".to_string())));
            return;
        };
        let parts = js_sys::Array::new();
        parts.push(&wasm_bindgen::JsValue::from_str(&pretty));
        let opts = BlobPropertyBag::new();
        opts.set_type("application/json");
        let Ok(blob) = Blob::new_with_str_sequence_and_options(&parts, &opts) else {
            return;
        };
        let Ok(url) = Url::create_object_url_with_blob(&blob) else {
            return;
        };
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Ok(el) = doc.create_element("a") {
                if let Ok(anchor) = el.dyn_into::<HtmlAnchorElement>() {
                    anchor.set_href(&url);
                    anchor.set_download("miiru-settings.json");
                    anchor.click();
                }
            }
        }
        let _ = Url::revoke_object_url(&url);
    };

    let on_import_file = move |ev: leptos::ev::Event| {
        let target: HtmlInputElement = event_target(&ev);
        let Some(files) = target.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        let Ok(reader) = FileReader::new() else {
            return;
        };
        let reader_clone = reader.clone();
        let onload = Closure::wrap(Box::new(move |_e: web_sys::Event| {
            if let Ok(result) = reader_clone.result() {
                if let Some(text) = result.as_string() {
                    match serde_json::from_str::<AppSettings>(&text) {
                        Ok(imported) => {
                            settings.set(imported.clone());
                            persist_settings(imported, "Imported settings saved to server.");
                        }
                        Err(e) => {
                            save_banner.set(Some((
                                false,
                                format!("Invalid settings JSON file: {e}"),
                            )));
                        }
                    }
                }
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        reader.set_onload(Some(onload.as_ref().unchecked_ref()));
        onload.forget();
        let _ = reader.read_as_text(&file);
        target.set_value("");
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
            api_key: if api_key.is_empty() {
                None
            } else {
                Some(api_key)
            },
            categories: if cats.is_empty() { None } else { Some(cats) },
            is_builtin: false,
        };

        settings.update(|s| s.trackers.push(tracker));
        new_tracker_name.set(String::new());
        new_tracker_url.set(String::new());
        new_tracker_apikey.set(String::new());
        new_tracker_categories.set(String::new());
        new_tracker_flare.set(false);

        persist_settings(settings.get_untracked(), "Custom tracker added & saved.");
    };

    view! {
        <div class="page-container">
            <div class="settings-shell">
                <aside class="settings-sidebar card">
                    <div class="sidebar-title-row">
                        <h2 class="sidebar-title">"Settings"</h2>
                        <Show when=move || has_unsaved.get()>
                            <span class="badge badge-warning">"Unsaved"</span>
                        </Show>
                    </div>
                    <nav class="settings-tabs" aria-label="Settings sections">
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Themes { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Themes)
                        >
                            <IconPalette size=15 />
                            <span>"Themes"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Trackers { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Trackers)
                        >
                            <IconRadio size=15 />
                            <span>"Trackers & FlareSolverr"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Subtitles { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Subtitles)
                        >
                            <IconCaptions size=15 />
                            <span>"Subtitles"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::General { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::General)
                        >
                            <IconSliders size=15 />
                            <span>"Player"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Mining { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Mining)
                        >
                            <IconSparkles size=15 />
                            <span>"Mining & Anki"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Atsumaru { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Atsumaru)
                        >
                            <IconUsers size=15 />
                            <span>"Atsumaru"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Shinchoku { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Shinchoku)
                        >
                            <IconRadio size=17 />
                            <span>"Shinchoku"</span>
                        </button>

                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Discord { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| {
                                active_tab.set(SettingsTab::Discord);
                                leptos::task::spawn_local(async move {
                                    if let Ok(ds) = api::fetch_discord_status().await {
                                        discord_status.try_set(Some(ds));
                                    }
                                });
                            }
                        >
                            <IconRadio size=15 />
                            <span>"Discord"</span>
                        </button>
                        <button type="button"
                            class=move || if active_tab.get() == SettingsTab::Binds { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Binds)>
                            <IconSliders size=15 />
                            <span>"Binds"</span>
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Backup { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Backup)
                        >
                            <IconDownload size=15 />
                            <span>"Backup & Restore"</span>
                        </button>
                    </nav>

                    <div class="sidebar-save-box">
                        <button
                            type="button"
                            class="btn btn-primary btn-full"
                            disabled=move || saving.get()
                            on:click=save_current
                        >
                            <IconCheck size=15 />
                            <span>{move || if saving.get() { "Saving..." } else { "Save All Settings" }}</span>
                        </button>
                    </div>
                </aside>

                <main class="settings-content">
                    <Show when=move || save_banner.get().is_some()>
                        {move || {
                            save_banner.get().map(|(ok, text)| {
                                let cls = if ok { "alert alert-success" } else { "alert alert-danger" };
                                view! { <div class=cls>{text}</div> }
                            })
                        }}
                    </Show>

                    // TAB 1: THEMES
                    <Show when=move || active_tab.get() == SettingsTab::Themes>
                        <section class="card">
                            <h2 class="section-title">"Appearance & Color Themes"</h2>
                            <p class="page-subtitle">
                                "Choose a Catppuccin or Rosé Pine theme. Changes apply immediately and are persisted on your local server."
                            </p>

                            <div class="theme-grid">
                                <For
                                    each=|| ThemeId::all().iter().copied()
                                    key=|t| format!("{t:?}")
                                    children=move |theme_id| {
                                        let p = theme_id.palette();
                                        let is_selected = move || settings.get().theme == theme_id;
                                        view! {
                                            <button
                                                type="button"
                                                class=move || if is_selected() { "theme-card active" } else { "theme-card" }
                                                style=format!(
                                                    "background: {}; color: {}; border-color: {};",
                                                    p.mantle,
                                                    p.text,
                                                    p.surface1
                                                )
                                                on:click=move |_| {
                                                    settings.update(|s| s.theme = theme_id);
                                                    persist_settings(settings.get_untracked(), "Theme updated.");
                                                }
                                            >
                                                <div class="theme-card-head">
                                                    <div>
                                                        <div class="theme-family" style=format!("color: {};", p.subtext0)>
                                                            {theme_id.family()}
                                                        </div>
                                                        <div class="theme-name">
                                                            {theme_id.display_name()}
                                                        </div>
                                                    </div>
                                                    <span
                                                        class="theme-mode-pill"
                                                        style=format!("background: {}; color: {};", p.surface0, p.text)
                                                    >
                                                        {if theme_id.is_light() { "Light" } else { "Dark" }}
                                                    </span>
                                                </div>

                                                <div class="swatch-row">
                                                    <span class="swatch" title=format!("Base {}", p.base) style=format!("background: {};", p.base)></span>
                                                    <span class="swatch" title=format!("Surface {}", p.surface0) style=format!("background: {};", p.surface0)></span>
                                                    <span class="swatch" title=format!("Accent {}", p.accent) style=format!("background: {};", p.accent)></span>
                                                    <span class="swatch" title=format!("Secondary {}", p.accent_secondary) style=format!("background: {};", p.accent_secondary)></span>
                                                    <span class="swatch" title=format!("Success {}", p.success) style=format!("background: {};", p.success)></span>
                                                    <span class="swatch" title=format!("Warning {}", p.warning) style=format!("background: {};", p.warning)></span>
                                                    <span class="swatch" title=format!("Danger {}", p.danger) style=format!("background: {};", p.danger)></span>
                                                </div>
                                            </button>
                                        }
                                    }
                                />
                            </div>
                        </section>
                    </Show>

                    // TAB 2: TRACKERS & FLARESOLVERR
                    <Show when=move || active_tab.get() == SettingsTab::Trackers>
                        <section class="card">
                            <h2 class="section-title">"Configured Trackers"</h2>
                            <p class="page-subtitle">
                                "Direct magnet link support is enabled out of the box. Configure your own RSS, Torznab, or HTML indexers below (or via a local .miiru-trackers.json file). Enable FlareSolverr per source if it is protected by Cloudflare."
                            </p>

                            <div class="tracker-list">
                                <For
                                    each=move || {
                                        settings
                                            .get()
                                            .trackers
                                            .into_iter()
                                            .enumerate()
                                            .collect::<Vec<_>>()
                                    }
                                    key=|(_, t)| t.id.clone()
                                    children=move |(idx, _)| {
                                        let tracker_memo = Memo::new(move |_| {
                                            settings.get().trackers.get(idx).cloned()
                                        });
                                        let is_magnet = tracker_memo.get_untracked().map(|t| t.kind == TrackerKind::Magnet).unwrap_or(false);
                                        let is_torznab = Signal::derive(move || tracker_memo.get().map(|t| t.kind == TrackerKind::CustomTorznab).unwrap_or(false));
                                        let is_builtin = tracker_memo.get_untracked().map(|t| t.is_builtin).unwrap_or(true);

                                        view! {
                                            <div class="tracker-item">
                                                <div class="tracker-item-head">
                                                    <label class="checkbox-label">
                                                        <input
                                                            type="checkbox"
                                                            prop:checked=move || tracker_memo.get().map(|t| t.enabled).unwrap_or(false)
                                                            on:change=move |ev| {
                                                                let checked = event_target_checked(&ev);
                                                                settings.update(|s| {
                                                                    if let Some(t) = s.trackers.get_mut(idx) {
                                                                        t.enabled = checked;
                                                                    }
                                                                });
                                                            }
                                                        />
                                                        <strong>
                                                            {move || tracker_memo.get().map(|t| t.name).unwrap_or_default()}
                                                        </strong>
                                                        <span class="badge badge-surface">
                                                            {move || tracker_memo.get().map(|t| t.kind.display_name()).unwrap_or_default()}
                                                        </span>
                                                    </label>

                                                    <div class="tracker-head-actions">
                                                        <Show when=move || !is_magnet>
                                                            <label class="checkbox-label">
                                                                <input
                                                                    type="checkbox"
                                                                    prop:checked=move || tracker_memo.get().map(|t| t.use_flaresolverr).unwrap_or(false)
                                                                    on:change=move |ev| {
                                                                        let checked = event_target_checked(&ev);
                                                                        settings.update(|s| {
                                                                            if let Some(t) = s.trackers.get_mut(idx) {
                                                                                t.use_flaresolverr = checked;
                                                                            }
                                                                        });
                                                                    }
                                                                />
                                                                <span>"Use FlareSolverr"</span>
                                                            </label>
                                                        </Show>

                                                        <Show when=move || !is_builtin>
                                                            <button
                                                                type="button"
                                                                class="btn btn-danger btn-sm"
                                                                on:click=move |_| {
                                                                    if let Some(del_id) = tracker_memo.get_untracked().map(|t| t.id) {
                                                                        settings.update(|s| s.trackers.retain(|t| t.id != del_id));
                                                                        persist_settings(settings.get_untracked(), "Tracker removed.");
                                                                    }
                                                                }
                                                            >
                                                                <IconTrash2 size=13 />
                                                                <span>"Delete"</span>
                                                            </button>
                                                        </Show>
                                                    </div>
                                                </div>

                                                <Show when=move || !is_magnet>
                                                    <div class="form-grid">
                                                        <label class="field">
                                                            <span class="field-label">"Tracker Type"</span>
                                                            <select
                                                                class="select"
                                                                prop:value=move || {
                                                                    tracker_memo
                                                                        .get()
                                                                        .map(|t| match t.kind {
                                                                            TrackerKind::RssIndexer => "rss_indexer",
                                                                            TrackerKind::HtmlIndexer => "html_indexer",
                                                                            TrackerKind::CustomTorznab => "custom_torznab",
                                                                            TrackerKind::CustomRss => "custom_rss",
                                                                            TrackerKind::Magnet => "magnet",
                                                                        })
                                                                        .unwrap_or("custom_rss")
                                                                }
                                                                on:change=move |ev| {
                                                                    let next_kind = match event_target_value(&ev).as_str() {
                                                                        "rss_indexer" => TrackerKind::RssIndexer,
                                                                        "html_indexer" => TrackerKind::HtmlIndexer,
                                                                        "custom_torznab" => TrackerKind::CustomTorznab,
                                                                        _ => TrackerKind::CustomRss,
                                                                    };
                                                                    settings.update(|s| {
                                                                        if let Some(t) = s.trackers.get_mut(idx) {
                                                                            t.kind = next_kind;
                                                                        }
                                                                    });
                                                                }
                                                            >
                                                                <option value="custom_rss">"Custom RSS Feed"</option>
                                                                <option value="rss_indexer">"RSS Indexer"</option>
                                                                <option value="html_indexer">"HTML Indexer"</option>
                                                                <option value="custom_torznab">"Custom Torznab API"</option>
                                                            </select>
                                                        </label>

                                                        <label class="field">
                                                            <span class="field-label">"Base URL"</span>
                                                            <input
                                                                class="input"
                                                                type="text"
                                                                prop:value=move || tracker_memo.get().map(|t| t.base_url).unwrap_or_default()
                                                                on:input=move |ev| {
                                                                    let val = event_target_value(&ev);
                                                                    settings.update(|s| {
                                                                        if let Some(t) = s.trackers.get_mut(idx) {
                                                                            t.base_url = val;
                                                                        }
                                                                    });
                                                                }
                                                            />
                                                        </label>

                                                        <label class="field">
                                                            <span class="field-label">"Category Filter"</span>
                                                            <input
                                                                class="input"
                                                                type="text"
                                                                placeholder="e.g. 1_0 or Video"
                                                                prop:value=move || tracker_memo.get().and_then(|t| t.categories).unwrap_or_default()
                                                                on:input=move |ev| {
                                                                    let val = event_target_value(&ev);
                                                                    settings.update(|s| {
                                                                        if let Some(t) = s.trackers.get_mut(idx) {
                                                                            t.categories = if val.trim().is_empty() { None } else { Some(val) };
                                                                        }
                                                                    });
                                                                }
                                                            />
                                                        </label>

                                                        <Show when=move || is_torznab.get()>
                                                            <label class="field">
                                                                <span class="field-label">"API Key (Torznab)"</span>
                                                                <input
                                                                    class="input"
                                                                    type="password"
                                                                    prop:value=move || tracker_memo.get().and_then(|t| t.api_key).unwrap_or_default()
                                                                    on:input=move |ev| {
                                                                        let val = event_target_value(&ev);
                                                                        settings.update(|s| {
                                                                            if let Some(t) = s.trackers.get_mut(idx) {
                                                                                t.api_key = if val.trim().is_empty() { None } else { Some(val) };
                                                                            }
                                                                        });
                                                                    }
                                                                />
                                                            </label>
                                                        </Show>
                                                    </div>
                                                </Show>
                                            </div>
                                        }
                                    }
                                />
                            </div>
                        </section>

                        <section class="card">
                            <h2 class="section-title">"Add Custom Tracker"</h2>
                            <p class="page-subtitle">
                                "For Custom RSS feeds, include {query} in the URL (e.g. https://tracker.example.org/rss?q={query}). For Standard RSS or HTML indexers, enter the base URL. For Torznab, enter the Torznab API endpoint and optional API key."
                            </p>
                            <form class="form-grid" on:submit=add_custom_tracker>
                                <label class="field">
                                    <span class="field-label">"Tracker Name"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="e.g. My RSS Feed or Local Torznab"
                                        prop:value=move || new_tracker_name.get()
                                        on:input=move |ev| new_tracker_name.set(event_target_value(&ev))
                                    />
                                </label>
                                <label class="field">
                                    <span class="field-label">"Tracker Type"</span>
                                    <select
                                        class="select"
                                        prop:value=move || new_tracker_kind.get()
                                        on:change=move |ev| new_tracker_kind.set(event_target_value(&ev))
                                    >
                                        <option value="custom_rss">"Custom RSS Feed"</option>
                                        <option value="rss_indexer">"RSS Indexer"</option>
                                        <option value="html_indexer">"HTML Indexer"</option>
                                        <option value="custom_torznab">"Custom Torznab API"</option>
                                    </select>
                                </label>
                                <label class="field field-wide">
                                    <span class="field-label">"Endpoint / Feed URL"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="https://example.org/rss?q={query}"
                                        prop:value=move || new_tracker_url.get()
                                        on:input=move |ev| new_tracker_url.set(event_target_value(&ev))
                                    />
                                </label>
                                <label class="field">
                                    <span class="field-label">"API Key (optional)"</span>
                                    <input
                                        class="input"
                                        type="password"
                                        prop:value=move || new_tracker_apikey.get()
                                        on:input=move |ev| new_tracker_apikey.set(event_target_value(&ev))
                                    />
                                </label>
                                <label class="field">
                                    <span class="field-label">"Categories (optional)"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="5070"
                                        prop:value=move || new_tracker_categories.get()
                                        on:input=move |ev| new_tracker_categories.set(event_target_value(&ev))
                                    />
                                </label>
                                <div class="field field-inline">
                                    <label class="checkbox-label">
                                        <input
                                            type="checkbox"
                                            prop:checked=move || new_tracker_flare.get()
                                            on:change=move |ev| new_tracker_flare.set(event_target_checked(&ev))
                                        />
                                        <span>"Route through FlareSolverr"</span>
                                    </label>
                                    <button class="btn btn-primary" type="submit">
                                        <IconPlus size=15 />
                                        <span>"Add Tracker"</span>
                                    </button>
                                </div>
                            </form>
                        </section>

                        <section class="card">
                            <h2 class="section-title">"FlareSolverr (Cloudflare Verification)"</h2>
                            <p class="page-subtitle">
                                "Install and run FlareSolverr automatically alongside Miiru, or point to an existing FlareSolverr instance."
                            </p>

                            <div class="service-box">
                                <div class="service-status-row">
                                    <div>
                                        <strong>"Local FlareSolverr Service"</strong>
                                        <div class="text-sub service-msg">
                                            {move || {
                                                flare_manage_status
                                                    .get()
                                                    .map(|s| s.message)
                                                    .unwrap_or_else(|| "Checking local FlareSolverr status...".to_string())
                                            }}
                                        </div>
                                    </div>
                                    <div class="service-badges">
                                        {move || {
                                            flare_manage_status.get().map(|st| {
                                                let run_cls = if st.running { "badge badge-accent" } else { "badge badge-surface" };
                                                let run_txt = if st.running { "Running" } else { "Stopped" };
                                                let inst_txt = if st.installed { "Installed" } else { "Not Installed" };
                                                view! {
                                                    <span class="badge badge-surface">{inst_txt}</span>
                                                    <span class=run_cls>{run_txt}</span>
                                                }
                                            })
                                        }}
                                    </div>
                                </div>

                                <div class="action-row">
                                    <Show when=move || {
                                        !flare_manage_status.get().map(|s| s.installed).unwrap_or(false)
                                    }>
                                        <button
                                            type="button"
                                            class="btn btn-primary btn-sm"
                                            disabled=move || flare_manage_busy.get()
                                            on:click=move |_| {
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
                                                        Err(e) => {
                                                            flare_manage_err.try_set(Some(e));
                                                        }
                                                    }
                                                    flare_manage_busy.try_set(false);
                                                });
                                            }
                                        >
                                            <IconDownload size=14 />
                                            <span>
                                                {move || if flare_manage_busy.get() { "Installing & Starting..." } else { "Install & Run FlareSolverr" }}
                                            </span>
                                        </button>
                                    </Show>

                                    <Show when=move || {
                                        flare_manage_status.get().map(|s| s.installed && !s.running).unwrap_or(false)
                                    }>
                                        <button
                                            type="button"
                                            class="btn btn-primary btn-sm"
                                            disabled=move || flare_manage_busy.get()
                                            on:click=move |_| {
                                                flare_manage_busy.set(true);
                                                flare_manage_err.set(None);
                                                leptos::task::spawn_local(async move {
                                                    match api::start_flaresolverr().await {
                                                        Ok(st) => {
                                                            flare_manage_status.try_set(Some(st));
                                                        }
                                                        Err(e) => {
                                                            flare_manage_err.try_set(Some(e));
                                                        }
                                                    }
                                                    flare_manage_busy.try_set(false);
                                                });
                                            }
                                        >
                                            <IconPlay size=14 />
                                            <span>{move || if flare_manage_busy.get() { "Starting..." } else { "Start FlareSolverr" }}</span>
                                        </button>
                                    </Show>

                                    <Show when=move || {
                                        flare_manage_status.get().map(|s| s.running).unwrap_or(false)
                                    }>
                                        <button
                                            type="button"
                                            class="btn btn-danger btn-sm"
                                            disabled=move || flare_manage_busy.get()
                                            on:click=move |_| {
                                                flare_manage_busy.set(true);
                                                flare_manage_err.set(None);
                                                leptos::task::spawn_local(async move {
                                                    match api::stop_flaresolverr().await {
                                                        Ok(st) => {
                                                            flare_manage_status.try_set(Some(st));
                                                        }
                                                        Err(e) => {
                                                            flare_manage_err.try_set(Some(e));
                                                        }
                                                    }
                                                    flare_manage_busy.try_set(false);
                                                });
                                            }
                                        >
                                            <IconSquare size=14 />
                                            <span>{move || if flare_manage_busy.get() { "Stopping..." } else { "Stop FlareSolverr" }}</span>
                                        </button>
                                    </Show>

                                    <button
                                        type="button"
                                        class="btn btn-ghost btn-sm"
                                        disabled=move || flare_manage_busy.get()
                                        on:click=move |_| {
                                            leptos::task::spawn_local(async move {
                                                if let Ok(st) = api::fetch_flaresolverr_status().await {
                                                    flare_manage_status.try_set(Some(st));
                                                }
                                            });
                                        }
                                    >
                                        <IconRefreshCw size=14 />
                                        <span>"Refresh Status"</span>
                                    </button>
                                </div>

                                <Show when=move || flare_manage_err.get().is_some()>
                                    <div class="alert alert-danger">
                                        {move || flare_manage_err.get().unwrap_or_default()}
                                    </div>
                                </Show>
                            </div>

                            <div class="form-grid">
                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().flaresolverr.enabled
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.flaresolverr.enabled = c);
                                        }
                                    />
                                    <span>"Enable FlareSolverr integration"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().flaresolverr.auto_start
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.flaresolverr.auto_start = c);
                                        }
                                    />
                                    <span>"Auto-start installed FlareSolverr alongside Miiru server"</span>
                                </label>

                                <label class="field">
                                    <span class="field-label">"FlareSolverr Endpoint URL"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        prop:value=move || settings.get().flaresolverr.url
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.flaresolverr.url = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Max Timeout (ms)"</span>
                                    <input
                                        class="input"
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
                                </label>
                            </div>

                            <div class="action-row">
                                <button
                                    type="button"
                                    class="btn btn-secondary"
                                    disabled=move || flare_testing.get()
                                    on:click=move |_| {
                                        let cfg = settings.get_untracked().flaresolverr;
                                        flare_testing.set(true);
                                        flare_test_status.set(None);
                                        leptos::task::spawn_local(async move {
                                            match api::test_flaresolverr(&cfg).await {
                                                Ok(res) => {
                                                    flare_test_status.try_set(Some((res.ok, res.message)));
                                                }
                                                Err(e) => {
                                                    flare_test_status.try_set(Some((false, e)));
                                                }
                                            }
                                            flare_testing.try_set(false);
                                        });
                                    }
                                >
                                    {move || if flare_testing.get() { "Testing..." } else { "Test FlareSolverr" }}
                                </button>
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    <IconCheck size=15 />
                                    <span>"Save Tracker Settings"</span>
                                </button>
                            </div>

                            <Show when=move || flare_test_status.get().is_some()>
                                {move || {
                                    flare_test_status.get().map(|(ok, msg)| {
                                        let cls = if ok { "alert alert-success" } else { "alert alert-danger" };
                                        view! { <div class=cls>{msg}</div> }
                                    })
                                }}
                            </Show>
                        </section>
                    </Show>

                    // TAB 3: SUBTITLE PROVIDERS & STYLING
                    <Show when=move || active_tab.get() == SettingsTab::Subtitles>
                        <section class="card">
                            <div class="section-header-row">
                                <h2 class="section-title">"Anki highlights"</h2>
                                <button
                                    type="button"
                                    class="btn btn-ghost btn-sm"
                                    on:click=move |_| {
                                        let defaults = miiru_shared::mining::AnkiHighlights::default();
                                        settings.update(|s| {
                                            let mut h = s.anki_highlights();
                                            h.young_color = defaults.young_color;
                                            h.mature_color = defaults.mature_color;
                                            h.leech_color = defaults.leech_color;
                                            h.other_color = defaults.other_color;
                                            s.subtitles.anki_highlights = Some(h);
                                        });
                                    }
                                >
                                    "Reset colors"
                                </button>
                            </div>
                            <div class="form-grid">
                                {[
                                    ("Highlight Anki words in subtitles and the cue list", 0),
                                    ("Young cards", 1),
                                    ("Mature cards", 2),
                                    ("Leeches", 3),
                                    ("Other cards, including new and learning cards", 4),
                                ].into_iter().map(|(label, index)| view! {
                                    <div class="highlight-setting-row field-wide">
                                        <label class="checkbox-label">
                                            <input type="checkbox"
                                                disabled=move || index != 0 && !settings.with(|s| s.anki_highlights().enabled)
                                                prop:checked=move || settings.with(|s| {
                                                    let h = s.anki_highlights();
                                                    [h.enabled, h.young, h.mature, h.leech, h.other][index]
                                                })
                                                on:change=move |ev| settings.update(|s| {
                                                    let mut h = s.anki_highlights();
                                                    let checked = event_target_checked(&ev);
                                                    match index {
                                                        0 => h.enabled = checked,
                                                        1 => h.young = checked,
                                                        2 => h.mature = checked,
                                                        3 => h.leech = checked,
                                                        _ => h.other = checked,
                                                    }
                                                    s.subtitles.anki_highlights = Some(h);
                                                    s.mining.highlight_mined_words = false;
                                                })
                                            />
                                            <span>{label}</span>
                                        </label>
                                        {(index > 0).then(|| view! {
                                            <label class="highlight-color-picker">
                                                <input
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
                                            </label>
                                        })}
                                    </div>
                                }).collect_view()}
                            </div>
                        </section>
                        <section class="card">
                            <h2 class="section-title">"Subtitle Providers — Jimaku.cc"</h2>
                            <p class="page-subtitle">
                                "Configure your Jimaku.cc API key (from your jimaku.cc account page) to search and load Japanese subtitles directly inside the player."
                            </p>

                            <div class="form-grid">
                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().subtitles.jimaku_enabled
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.subtitles.jimaku_enabled = c);
                                        }
                                    />
                                    <span>"Enable Jimaku.cc subtitle provider"</span>
                                </label>

                                <label class="field field-wide">
                                    <span class="field-label">"Jimaku.cc API Key"</span>
                                    <div class="input-with-btn">
                                        <input
                                            class="input"
                                            type=move || if show_jimaku_key.get() { "text" } else { "password" }
                                            placeholder="Paste your Jimaku.cc API key"
                                            prop:value=move || settings.get().subtitles.jimaku_api_key
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.jimaku_api_key = v);
                                            }
                                        />
                                        <button
                                            type="button"
                                            class="btn btn-ghost btn-sm"
                                            title="Toggle API key visibility"
                                            on:click=move |_| show_jimaku_key.update(|v| *v = !*v)
                                        >
                                            <Show
                                                when=move || show_jimaku_key.get()
                                                fallback=move || view! { <IconEye size=15 /> }
                                            >
                                                <IconEyeOff size=15 />
                                            </Show>
                                        </button>
                                    </div>
                                </label>

                                <label class="field field-wide">
                                    <span class="field-label">"Jimaku API Base URL"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        prop:value=move || settings.get().subtitles.jimaku_base_url
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.subtitles.jimaku_base_url = v);
                                        }
                                    />
                                </label>
                            </div>

                            <div class="action-row">
                                <button
                                    type="button"
                                    class="btn btn-secondary"
                                    disabled=move || jimaku_testing.get()
                                    on:click=move |_| {
                                        let sub = settings.get_untracked().subtitles;
                                        jimaku_testing.set(true);
                                        jimaku_test_status.set(None);
                                        leptos::task::spawn_local(async move {
                                            match api::test_jimaku(&sub.jimaku_base_url, &sub.jimaku_api_key).await {
                                                Ok(res) => {
                                                    jimaku_test_status.try_set(Some((res.ok, res.message)));
                                                }
                                                Err(e) => {
                                                    jimaku_test_status.try_set(Some((false, e)));
                                                }
                                            }
                                            jimaku_testing.try_set(false);
                                        });
                                    }
                                >
                                    {move || if jimaku_testing.get() { "Testing..." } else { "Test Jimaku API Key" }}
                                </button>
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    <IconCheck size=15 />
                                    <span>"Save Subtitle Settings"</span>
                                </button>
                            </div>

                            <Show when=move || jimaku_test_status.get().is_some()>
                                {move || {
                                    jimaku_test_status.get().map(|(ok, msg)| {
                                        let cls = if ok { "alert alert-success" } else { "alert alert-danger" };
                                        view! { <div class=cls>{msg}</div> }
                                    })
                                }}
                            </Show>
                        </section>

                        <section class="card">
                            <h2 class="section-title">"Subtitle Appearance & Yomitan Preferences"</h2>

                            <div class="sub-preview-stage">
                                <div
                                    class="miiru-subtitle-line"
                                    style=move || settings.get().subtitles.line_css()
                                >
                                    "日本語の字幕で新しい言葉を学ぼう！"
                                </div>
                            </div>

                            <div class="form-grid">
                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().subtitles.auto_load_japanese
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.subtitles.auto_load_japanese = c);
                                        }
                                    />
                                    <span>"Auto-detect & extract embedded Japanese subtitles from streams"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().subtitles.strip_ass_tags
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.subtitles.strip_ass_tags = c);
                                        }
                                    />
                                    <span>"Strip ASS override tags (recommended for clean Yomitan lookups)"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().subtitles.blur_subtitles
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.subtitles.blur_subtitles = c);
                                        }
                                    />
                                    <span>"Blur subtitles during playback for audio training (clear when hovered or paused)"</span>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Font Size (px)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="12"
                                        max="80"
                                        prop:value=move || settings.get().subtitles.font_size_px.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.font_size_px = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Extra Bottom Margin Above Controls (px)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="0"
                                        max="200"
                                        prop:value=move || settings.get().subtitles.bottom_offset_px.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.bottom_offset_px = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Text Color"</span>
                                    <div class="color-field-row">
                                        <input
                                            class="color-picker"
                                            type="color"
                                            prop:value=move || settings.get().subtitles.text_color
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.text_color = v);
                                            }
                                        />
                                        <input
                                            class="input"
                                            type="text"
                                            prop:value=move || settings.get().subtitles.text_color
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.text_color = v);
                                            }
                                        />
                                    </div>
                                </label>

                                <label class="field">
                                    <span class="field-label">
                                        {move || format!("Text Transparency / Opacity ({}%)", settings.get().subtitles.text_opacity)}
                                    </span>
                                    <input
                                        class="miiru-range"
                                        type="range"
                                        min="10"
                                        max="100"
                                        step="5"
                                        prop:value=move || settings.get().subtitles.text_opacity.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.text_opacity = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Background Color"</span>
                                    <div class="color-field-row">
                                        <input
                                            class="color-picker"
                                            type="color"
                                            prop:value=move || settings.get().subtitles.background_color
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.background_color = v);
                                            }
                                        />
                                        <input
                                            class="input"
                                            type="text"
                                            prop:value=move || settings.get().subtitles.background_color
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.background_color = v);
                                            }
                                        />
                                    </div>
                                </label>

                                <label class="field">
                                    <span class="field-label">
                                        {move || format!("Background Opacity ({}%)", settings.get().subtitles.background_opacity)}
                                    </span>
                                    <input
                                        class="miiru-range"
                                        type="range"
                                        min="0"
                                        max="100"
                                        step="5"
                                        prop:value=move || settings.get().subtitles.background_opacity.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.background_opacity = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Text Outline Color"</span>
                                    <div class="color-field-row">
                                        <input
                                            class="color-picker"
                                            type="color"
                                            prop:value=move || settings.get().subtitles.outline_color
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.outline_color = v);
                                            }
                                        />
                                        <input
                                            class="input"
                                            type="text"
                                            prop:value=move || settings.get().subtitles.outline_color
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.subtitles.outline_color = v);
                                            }
                                        />
                                    </div>
                                </label>

                                <label class="field">
                                    <span class="field-label">
                                        {move || format!("Outline Thickness ({} px)", settings.get().subtitles.outline_width_px)}
                                    </span>
                                    <input
                                        class="miiru-range"
                                        type="range"
                                        min="0"
                                        max="6"
                                        step="1"
                                        prop:value=move || settings.get().subtitles.outline_width_px.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.outline_width_px = v);
                                            }
                                        }
                                    />
                                </label>
                            </div>

                            <div class="action-row">
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    <IconCheck size=15 />
                                    <span>"Save Subtitle Appearance"</span>
                                </button>
                            </div>
                        </section>
                    </Show>

                    // TAB 4: GENERAL & PLAYER
                    <Show when=move || active_tab.get() == SettingsTab::General>
                        <section class="card">
                            <h2 class="section-title">"General Playback & Player Controls"</h2>
                            <div class="form-grid">
                                <label class="field">
                                    <span class="field-label">"In-Memory Torrent Stream Cache (MB)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="64"
                                        max="4096"
                                        step="64"
                                        prop:value=move || settings.get().general.stream_cache_mb.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u64>() {
                                                settings.update(|s| s.general.stream_cache_mb = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Default Playback Speed"</span>
                                    <select
                                        class="select"
                                        prop:value=move || format!("{:.2}", settings.get().general.default_playback_rate)
                                        on:change=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<f64>() {
                                                settings.update(|s| s.general.default_playback_rate = v);
                                            }
                                        }
                                    >
                                        <option value="0.75">"0.75x"</option>
                                        <option value="1.00">"1.0x"</option>
                                        <option value="1.25">"1.25x"</option>
                                        <option value="1.50">"1.5x"</option>
                                    </select>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Normalize playback audio"</span>
                                    {(!super::player::audio::supported()).then(|| view! {
                                        <small class="text-sub">"This browser uses native audio to avoid playback stalls."</small>
                                    })}
                                    <input type="checkbox"
                                        disabled=!super::player::audio::supported()
                                        prop:checked=move || super::player::audio::supported() && settings.with(|s| s.general.audio_normalization)
                                        on:change=move |ev| settings.update(|s| s.general.audio_normalization = event_target_checked(&ev))
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Rewind / Forward Keyboard Step (seconds)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="1"
                                        max="60"
                                        prop:value=move || settings.get().general.step_seconds.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<f64>() {
                                                settings.update(|s| s.general.step_seconds = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Hide Player Controls After (seconds)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="1"
                                        max="60"
                                        prop:value=move || settings.get().general.controls_hide_timeout_sec.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.general.controls_hide_timeout_sec = v.max(1));
                                            }
                                        }
                                    />
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input type="checkbox"
                                        prop:checked=move || settings.with(|s| s.general.show_chapters)
                                        on:change=move |ev| settings.update(|s| s.general.show_chapters = event_target_checked(&ev))
                                    />
                                    <span>"Show chapters on the video timeline"</span>
                                </label>
                                <label class="checkbox-label field-wide">
                                    <input type="checkbox"
                                        prop:checked=move || settings.with(|s| s.general.highlight_op_ed)
                                        on:change=move |ev| settings.update(|s| s.general.highlight_op_ed = event_target_checked(&ev))
                                    />
                                    <span>"Highlight openings and endings on the video timeline"</span>
                                </label>
                                <label class="checkbox-label field-wide">
                                    <input type="checkbox"
                                        prop:checked=move || settings.with(|s| s.general.autoplay_next)
                                        on:change=move |ev| settings.update(|s| s.general.autoplay_next = event_target_checked(&ev))
                                    />
                                    <span>"Play the next episode 5 seconds after this episode ends"</span>
                                </label>
                                <label class="checkbox-label field-wide">
                                    <input type="checkbox"
                                        prop:checked=move || settings.with(|s| s.general.auto_skip_opening)
                                        on:change=move |ev| settings.update(|s| s.general.auto_skip_opening = event_target_checked(&ev))
                                    />
                                    <span>"Automatically skip detected openings"</span>
                                </label>
                                <label class="checkbox-label field-wide">
                                    <input type="checkbox"
                                        prop:checked=move || settings.with(|s| s.general.auto_skip_ending)
                                        on:change=move |ev| settings.update(|s| s.general.auto_skip_ending = event_target_checked(&ev))
                                    />
                                    <span>"Automatically skip detected endings"</span>
                                </label>
                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().general.auto_hide_controls
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.general.auto_hide_controls = c);
                                        }
                                    />
                                    <span>"Automatically hide player controls after inactivity (moves subtitles down like YouTube)"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().general.show_seek_buttons
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.general.show_seek_buttons = c);
                                        }
                                    />
                                    <span>"Show rewind / forward (-10s, -5s, +5s, +10s) buttons in player controls"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().general.auto_fetch_subtitles
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.general.auto_fetch_subtitles = c);
                                        }
                                    />
                                    <span>"Automatically fetch subtitles for the current episode (Jimaku.cc / embedded MKV)"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().general.pause_on_subtitle_hover
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.general.pause_on_subtitle_hover = c);
                                        }
                                    />
                                    <span>"Auto-pause video when hovering over subtitle text (for Yomitan scanning)"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().subtitles.blur_subtitles
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.subtitles.blur_subtitles = c);
                                        }
                                    />
                                    <span>"Blur subtitles during playback for audio training (clear when hovered or paused)"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().general.auto_pause_at_cue_end
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.general.auto_pause_at_cue_end = c);
                                        }
                                    />
                                    <span>"Automatically pause playback at the end of each subtitle cue"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().general.auto_fast_forward_silence
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.general.auto_fast_forward_silence = c);
                                        }
                                    />
                                    <span>"Fast-forward non-dialogue gaps (returns to normal speed 300ms before next subtitle cue)"</span>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Non-Dialogue Fast-Forward Speed"</span>
                                    <select
                                        class="select"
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
                                        <option value="3.50">"3.5x"</option>
                                        <option value="4.00">"4.0x"</option>
                                    </select>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Minimum Gap Before Fast-Forward (seconds)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="1.0"
                                        max="30.0"
                                        step="0.5"
                                        prop:value=move || {
                                            format!("{:.1}", settings.get().general.fast_forward_min_gap_ms as f64 / 1000.0)
                                        }
                                        on:change=move |ev| {
                                            if let Ok(secs) = event_target_value(&ev).parse::<f64>() {
                                                let ms = (secs.clamp(1.0, 30.0) * 1000.0).round() as u64;
                                                settings.update(|s| s.general.fast_forward_min_gap_ms = ms);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Opening / Ending Speed"</span>
                                    <select
                                        class="select"
                                        prop:value=move || match settings.get().general.op_ed_speed_mode {
                                            OpEdSpeedMode::MatchSilence => "match_silence",
                                            OpEdSpeedMode::DoNotFastForward => "do_not_fast_forward",
                                            OpEdSpeedMode::CustomSpeed => "custom_speed",
                                        }
                                        on:change=move |ev| {
                                            let mode = match event_target_value(&ev).as_str() {
                                                "do_not_fast_forward" => OpEdSpeedMode::DoNotFastForward,
                                                "custom_speed" => OpEdSpeedMode::CustomSpeed,
                                                _ => OpEdSpeedMode::MatchSilence,
                                            };
                                            settings.update(|s| s.general.op_ed_speed_mode = mode);
                                        }
                                    >
                                        <option value="match_silence">"Follow non-dialogue setting"</option>
                                        <option value="do_not_fast_forward">"Do not fast-forward OP / ED (normal speed)"</option>
                                        <option value="custom_speed">"Custom speed for OP / ED"</option>
                                    </select>
                                </label>

                                <Show when=move || settings.get().general.op_ed_speed_mode == OpEdSpeedMode::CustomSpeed>
                                    <label class="field">
                                        <span class="field-label">"Custom Opening / Ending Speed"</span>
                                        <select
                                            class="select"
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
                                            <option value="5.00">"5.0x"</option>
                                        </select>
                                    </label>
                                </Show>
                            </div>

                            <div class="action-row">
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    <IconCheck size=15 />
                                    <span>"Save General Preferences"</span>
                                </button>
                            </div>
                        </section>
                    </Show>

                    // TAB 5: MINING & ANKI
                    <Show when=move || active_tab.get() == SettingsTab::Mining>
                        <mining::MiningSettingsPanel
                            settings=settings
                            on_save=Callback::new(move |_| {
                                persist_settings(settings.get_untracked(), "Settings saved to server.");
                            })
                        />
                    </Show>

                    <Show when=move || active_tab.get() == SettingsTab::Atsumaru>
                        <section class="card">
                            <h2 class="section-title">"Atsumaru — Watch Together"</h2>
                            <p class="page-subtitle">
                                "Connect to a centralized Atsumaru server for Watch Together matchmaking, synchronized playback, and shared card stealing. Leave fields empty to disable."
                            </p>

                            <div class="form-grid">
                                <label class="field field-wide">
                                    <span class="field-label">"Atsumaru Server URL"</span>
                                    <input
                                        class="input"
                                        type="url"
                                        placeholder="http://localhost:4000"
                                        prop:value=move || settings.get().atsumaru.url
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.atsumaru.url = v);
                                            atsumaru_test_status.set(None);
                                        }
                                    />
                                </label>

                                <label class="field field-wide">
                                    <span class="field-label">"API Key (from atsumaru config.toml)"</span>
                                    <div class="input-with-btn">
                                        <input
                                            class="input"
                                            type=move || if show_atsumaru_key.get() { "text" } else { "password" }
                                            placeholder="Paste api_key from config.toml"
                                            prop:value=move || settings.get().atsumaru.api_key
                                            on:input=move |ev| {
                                                let v = event_target_value(&ev);
                                                settings.update(|s| s.atsumaru.api_key = v);
                                                atsumaru_test_status.set(None);
                                            }
                                        />
                                        <button
                                            type="button"
                                            class="btn btn-ghost btn-sm"
                                            title="Toggle API key visibility"
                                            on:click=move |_| show_atsumaru_key.update(|v| *v = !*v)
                                        >
                                            <Show
                                                when=move || show_atsumaru_key.get()
                                                fallback=move || view! { <IconEye size=15 /> }
                                            >
                                                <IconEyeOff size=15 />
                                            </Show>
                                        </button>
                                    </div>
                                </label>

                                <label class="field field-wide">
                                    <span class="field-label">"Display Name (shown in Watch Together)"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Learner"
                                        prop:value=move || settings.get().atsumaru.display_name
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.atsumaru.display_name = v);
                                        }
                                    />
                                </label>
                            </div>

                            <div class="action-row">
                                <button
                                    type="button"
                                    class="btn btn-secondary"
                                    disabled=move || atsumaru_testing.get()
                                    on:click=move |_| {
                                        let cfg = settings.get_untracked().atsumaru;
                                        atsumaru_testing.set(true);
                                        atsumaru_test_status.set(None);
                                        leptos::task::spawn_local(async move {
                                            match api::test_atsumaru(&cfg).await {
                                                Ok(res) => {
                                                    atsumaru_test_status.try_set(Some((res.ok, res.message)));
                                                }
                                                Err(e) => {
                                                    atsumaru_test_status.try_set(Some((false, e)));
                                                }
                                            }
                                            atsumaru_testing.try_set(false);
                                        });
                                    }
                                >
                                    <span>{move || if atsumaru_testing.get() { "Testing..." } else { "Test Connection" }}</span>
                                </button>
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    <IconCheck size=15 />
                                    <span>"Save Atsumaru Settings"</span>
                                </button>
                            </div>

                            <Show when=move || atsumaru_test_status.get().is_some()>
                                {move || atsumaru_test_status.get().map(|(ok, msg)| view! {
                                    <div class=if ok { "alert alert-success" } else { "alert alert-danger" }>
                                        {msg}
                                    </div>
                                })}
                            </Show>
                        </section>
                    </Show>

                    <Show when=move || active_tab.get() == SettingsTab::Shinchoku>
                        <shinchoku::ShinchokuSettings
                            settings=settings
                            saving=saving
                            save=Callback::new(move |()| {
                                persist_settings(settings.get_untracked(), "Shinchoku settings saved.");
                            })
                        />
                    </Show>

                    <Show when=move || active_tab.get() == SettingsTab::Discord>
                        <section class="card">
                            <div class="section-header-row">
                                <div>
                                    <h2 class="section-title">"Discord Rich Presence"</h2>
                                    <p class="page-subtitle">
                                        "Broadcast your current study media, episode progress, mined word count, and latest mined word to Discord over local IPC (Linux/Flatpak/Vesktop/Snap supported)."
                                    </p>
                                </div>
                                <button
                                    type="button"
                                    class="btn btn-ghost btn-sm"
                                    on:click=move |_| {
                                        settings.update(|s| {
                                            s.discord = miiru_shared::DiscordRpcConfig::default();
                                        });
                                    }
                                >
                                    "Reset defaults"
                                </button>
                            </div>

                            {move || discord_status.get().map(|st| {
                                let badge_cls = if !st.enabled {
                                    "badge badge-surface"
                                } else if st.connected {
                                    "badge badge-success"
                                } else {
                                    "badge badge-danger"
                                };
                                let badge_label = if !st.enabled {
                                    "Disabled"
                                } else if st.connected {
                                    "Connected"
                                } else {
                                    "Disconnected"
                                };
                                view! {
                                    <div class="card card-muted" style="margin-bottom: 1rem;">
                                        <div class="wt-status-row">
                                            <span class=badge_cls>{badge_label}</span>
                                            <span class="text-sub">{format!("App ID: {}", st.client_id)}</span>
                                            {st.socket_path.clone().map(|p| view! {
                                                <span class="text-sub">{format!("Socket: {p}")}</span>
                                            })}
                                        </div>
                                        {st.last_error.clone().map(|err| view! {
                                            <div class="alert alert-danger" style="margin-top: 0.5rem;">
                                                {err}
                                            </div>
                                        })}
                                        {(st.current_details.is_some() || st.current_state.is_some()).then(|| view! {
                                            <div class="text-sub" style="margin-top: 0.45rem; font-size: 0.85rem;">
                                                <strong>"Preview: "</strong>
                                                {st.current_details.clone().unwrap_or_default()}
                                                {" · "}
                                                {st.current_state.clone().unwrap_or_default()}
                                            </div>
                                        })}
                                    </div>
                                }
                            })}

                            <div class="form-grid">
                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.enabled
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.enabled = c);
                                        }
                                    />
                                    <span>"Enable Discord Rich Presence"</span>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Activity Type"</span>
                                    <select
                                        class="input"
                                        prop:value=move || match settings.get().discord.activity_type {
                                            DiscordActivityType::Watching => "watching",
                                            DiscordActivityType::Playing => "playing",
                                            DiscordActivityType::Listening => "listening",
                                            DiscordActivityType::Competing => "competing",
                                        }
                                        on:change=move |ev| {
                                            let v = event_target_value(&ev);
                                            let kind = match v.as_str() {
                                                "playing" => DiscordActivityType::Playing,
                                                "listening" => DiscordActivityType::Listening,
                                                "competing" => DiscordActivityType::Competing,
                                                _ => DiscordActivityType::Watching,
                                            };
                                            settings.update(|s| s.discord.activity_type = kind);
                                        }
                                    >
                                        <option value="watching">"Watching"</option>
                                        <option value="playing">"Playing"</option>
                                        <option value="listening">"Listening"</option>
                                        <option value="competing">"Competing"</option>
                                    </select>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Discord Application Client ID (optional override)"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Leave blank for built-in default (or paste your Discord App ID)"
                                        prop:value=move || settings.get().discord.client_id
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.client_id = v);
                                        }
                                    />
                                </label>

                                <label class="checkbox-label">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_title
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_title = c);
                                        }
                                    />
                                    <span>"Show media title"</span>
                                </label>

                                <label class="checkbox-label">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_episode
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_episode = c);
                                        }
                                    />
                                    <span>"Show episode number"</span>
                                </label>

                                <label class="checkbox-label">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_words_mined
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_words_mined = c);
                                        }
                                    />
                                    <span>"Show total words mined"</span>
                                </label>

                                <label class="checkbox-label">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_latest_word
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_latest_word = c);
                                        }
                                    />
                                    <span>"Show latest mined word"</span>
                                </label>

                                <label class="checkbox-label">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_elapsed_time
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_elapsed_time = c);
                                        }
                                    />
                                    <span>"Show elapsed timer"</span>
                                </label>

                                <label class="checkbox-label">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_pause_indicator
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_pause_indicator = c);
                                        }
                                    />
                                    <span>"Show (Paused) when paused"</span>
                                </label>

                                <label class="checkbox-label field-wide">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || settings.get().discord.show_when_idle
                                        on:change=move |ev| {
                                            let c = event_target_checked(&ev);
                                            settings.update(|s| s.discord.show_when_idle = c);
                                        }
                                    />
                                    <span>"Show Rich Presence while idle in library"</span>
                                </label>

                                <label class="field">
                                    <span class="field-label">"Details Template ({title}, {episode}, {paused})"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="{title}{episode}"
                                        prop:value=move || settings.get().discord.details_template
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.details_template = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"State Template ({count}, {latest})"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Words mined: {count} · Latest: {latest}"
                                        prop:value=move || settings.get().discord.state_template
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.state_template = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Idle Details Text"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Idle in library"
                                        prop:value=move || settings.get().discord.idle_details
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.idle_details = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Idle State Text"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Words mined: {count} · Latest: {latest}"
                                        prop:value=move || settings.get().discord.idle_state
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.idle_state = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Large Image Asset Key (optional)"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="e.g. miiru_logo"
                                        prop:value=move || settings.get().discord.large_image_key
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.large_image_key = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Large Image Tooltip"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Miiru"
                                        prop:value=move || settings.get().discord.large_image_text
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.large_image_text = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Small Image Asset Key (optional)"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="e.g. play_icon"
                                        prop:value=move || settings.get().discord.small_image_key
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.small_image_key = v);
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Small Image Tooltip"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        placeholder="Language Learning"
                                        prop:value=move || settings.get().discord.small_image_text
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.discord.small_image_text = v);
                                        }
                                    />
                                </label>
                            </div>

                            <div class="action-row">
                                <button
                                    type="button"
                                    class="btn btn-secondary"
                                    disabled=move || discord_testing.get()
                                    on:click=move |_| {
                                        discord_testing.set(true);
                                        let current = settings.get_untracked();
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
                                    }
                                >
                                    <span>{move || if discord_testing.get() { "Testing IPC..." } else { "Save & Test Discord IPC" }}</span>
                                </button>
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    <IconCheck size=15 />
                                    <span>"Save Discord Settings"</span>
                                </button>
                            </div>
                        </section>
                    </Show>

                    <Show when=move || active_tab.get() == SettingsTab::Binds>
                        <binds::BindSettings settings=settings />
                    </Show>

                    // TAB 6: BACKUP & RESTORE
                    <Show when=move || active_tab.get() == SettingsTab::Backup>
                        <section class="card">
                            <h2 class="section-title">"Backup & Restore Settings"</h2>
                            <p class="page-subtitle">
                                "Export all Miiru settings (theme, trackers, FlareSolverr, Jimaku.cc API key, subtitle styling, and player preferences) to a .json file, or restore them from a previous backup."
                            </p>

                            <div class="backup-actions">
                                <div class="backup-card">
                                    <h3>"Export Configuration"</h3>
                                    <p class="text-sub">
                                        "Downloads your current settings as miiru-settings.json."
                                    </p>
                                    <button
                                        type="button"
                                        class="btn btn-primary"
                                        on:click=export_json
                                    >
                                        <IconDownload size=15 />
                                        <span>"Export Settings (.json)"</span>
                                    </button>
                                </div>

                                <div class="backup-card">
                                    <h3>"Import Configuration"</h3>
                                    <p class="text-sub">
                                        "Select a miiru-settings.json file to apply and save immediately."
                                    </p>
                                    <button
                                        type="button"
                                        class="btn btn-secondary"
                                        on:click=move |_| {
                                            if let Some(inp) = import_input_ref.get_untracked() {
                                                inp.click();
                                            }
                                        }
                                    >
                                        <IconUpload size=15 />
                                        <span>"Import Settings (.json)"</span>
                                    </button>
                                    <input
                                        node_ref=import_input_ref
                                        type="file"
                                        accept=".json,application/json"
                                        style="display: none;"
                                        on:change=on_import_file
                                    />
                                </div>
                            </div>
                        </section>
                    </Show>
                </main>
            </div>
        </div>
    }
}
