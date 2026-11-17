use leptos::prelude::*;
use miiru_shared::{
    theme::ThemeId, AppSettings, TrackerConfig, TrackerKind,
};

use crate::api;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Themes,
    Trackers,
    Subtitles,
    General,
}

#[component]
pub fn SettingsPage(settings: RwSignal<AppSettings>) -> impl IntoView {
    let active_tab = RwSignal::new(SettingsTab::Themes);
    let saving = RwSignal::new(false);
    let save_banner = RwSignal::new(Option::<(bool, String)>::None);

    // Custom tracker form state
    let new_tracker_name = RwSignal::new(String::new());
    let new_tracker_kind = RwSignal::new("custom_rss".to_string());
    let new_tracker_url = RwSignal::new(String::new());
    let new_tracker_apikey = RwSignal::new(String::new());
    let new_tracker_categories = RwSignal::new(String::new());
    let new_tracker_flare = RwSignal::new(false);

    // FlareSolverr & Jimaku test states
    let flare_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let flare_testing = RwSignal::new(false);
    let jimaku_test_status = RwSignal::new(Option::<(bool, String)>::None);
    let jimaku_testing = RwSignal::new(false);
    let show_jimaku_key = RwSignal::new(false);

    let persist_settings = move |updated: AppSettings, msg: &'static str| {
        saving.set(true);
        save_banner.set(None);
        leptos::task::spawn_local(async move {
            match api::save_settings(&updated).await {
                Ok(saved) => {
                    settings.set(saved);
                    save_banner.set(Some((true, msg.to_string())));
                }
                Err(e) => {
                    save_banner.set(Some((false, format!("Failed saving settings: {e}"))));
                }
            }
            saving.set(false);
        });
    };

    let save_current = move |_| {
        persist_settings(settings.get_untracked(), "Settings saved to server.");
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
                    <h2 class="sidebar-title">"Settings"</h2>
                    <nav class="settings-tabs" aria-label="Settings sections">
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Themes { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Themes)
                        >
                            "Themes"
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Trackers { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Trackers)
                        >
                            "Trackers & FlareSolverr"
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::Subtitles { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::Subtitles)
                        >
                            "Subtitles (Jimaku.cc)"
                        </button>
                        <button
                            type="button"
                            class=move || if active_tab.get() == SettingsTab::General { "settings-tab active" } else { "settings-tab" }
                            on:click=move |_| active_tab.set(SettingsTab::General)
                        >
                            "General & Mining"
                        </button>
                    </nav>

                    <div class="sidebar-save-box">
                        <button
                            type="button"
                            class="btn btn-primary btn-full"
                            disabled=move || saving.get()
                            on:click=save_current
                        >
                            {move || if saving.get() { "Saving..." } else { "Save All Settings" }}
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
                                        let is_torznab = tracker_memo.get_untracked().map(|t| t.kind == TrackerKind::CustomTorznab).unwrap_or(false);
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
                                                                "Delete"
                                                            </button>
                                                        </Show>
                                                    </div>
                                                </div>

                                                <Show when=move || !is_magnet>
                                                    <div class="form-grid">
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

                                                        <Show when=move || is_torznab>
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
                                        "+ Add Tracker"
                                    </button>
                                </div>
                            </form>
                        </section>

                        <section class="card">
                            <h2 class="section-title">"FlareSolverr (Cloudflare Verification)"</h2>
                            <p class="page-subtitle">
                                "Run FlareSolverr locally (e.g. Docker port 8191) to bypass Cloudflare challenges automatically when a tracker requires verification."
                            </p>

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
                                                Ok(res) => flare_test_status.set(Some((res.ok, res.message))),
                                                Err(e) => flare_test_status.set(Some((false, e))),
                                            }
                                            flare_testing.set(false);
                                        });
                                    }
                                >
                                    {move || if flare_testing.get() { "Testing..." } else { "Test FlareSolverr" }}
                                </button>
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    "Save Tracker Settings"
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

                    // TAB 3: SUBTITLE PROVIDERS (JIMAKU.CC)
                    <Show when=move || active_tab.get() == SettingsTab::Subtitles>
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
                                            on:click=move |_| show_jimaku_key.update(|v| *v = !*v)
                                        >
                                            {move || if show_jimaku_key.get() { "Hide" } else { "Show" }}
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
                                                Ok(res) => jimaku_test_status.set(Some((res.ok, res.message))),
                                                Err(e) => jimaku_test_status.set(Some((false, e))),
                                            }
                                            jimaku_testing.set(false);
                                        });
                                    }
                                >
                                    {move || if jimaku_testing.get() { "Testing..." } else { "Test Jimaku API Key" }}
                                </button>
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    "Save Subtitle Settings"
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
                            <h2 class="section-title">"Subtitle Display & Yomitan Preferences"</h2>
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

                                <label class="field">
                                    <span class="field-label">"Subtitle Font Size (px)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="14"
                                        max="72"
                                        prop:value=move || settings.get().subtitles.font_size_px.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.font_size_px = v);
                                            }
                                        }
                                    />
                                </label>

                                <label class="field">
                                    <span class="field-label">"Bottom Offset Above Controls (px)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="16"
                                        max="240"
                                        prop:value=move || settings.get().subtitles.bottom_offset_px.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u32>() {
                                                settings.update(|s| s.subtitles.bottom_offset_px = v);
                                            }
                                        }
                                    />
                                </label>
                            </div>
                        </section>
                    </Show>

                    // TAB 4: GENERAL & FUTURE MINING
                    <Show when=move || active_tab.get() == SettingsTab::General>
                        <section class="card">
                            <h2 class="section-title">"General Playback & Streaming Preferences"</h2>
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
                                    <span class="field-label">"Rewind / Forward Step (seconds)"</span>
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
                            </div>
                        </section>

                        <section class="card">
                            <h2 class="section-title">"Built-in Mining & AnkiConnect (Upcoming Milestone 2)"</h2>
                            <p class="page-subtitle">
                                "These preferences are persisted now as part of the asbplayer-style audio/screenshot mining architecture planned for the next milestone."
                            </p>
                            <div class="form-grid">
                                <label class="field">
                                    <span class="field-label">"AnkiConnect URL"</span>
                                    <input
                                        class="input"
                                        type="text"
                                        prop:value=move || settings.get().general.ankiconnect_url
                                        on:input=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.general.ankiconnect_url = v);
                                        }
                                    />
                                </label>
                                <label class="field">
                                    <span class="field-label">"Audio Clip Padding (ms)"</span>
                                    <input
                                        class="input"
                                        type="number"
                                        min="0"
                                        max="2000"
                                        step="50"
                                        prop:value=move || settings.get().general.mining_audio_padding_ms.to_string()
                                        on:input=move |ev| {
                                            if let Ok(v) = event_target_value(&ev).parse::<u64>() {
                                                settings.update(|s| s.general.mining_audio_padding_ms = v);
                                            }
                                        }
                                    />
                                </label>
                                <label class="field">
                                    <span class="field-label">"Screenshot Format"</span>
                                    <select
                                        class="select"
                                        prop:value=move || settings.get().general.mining_screenshot_format
                                        on:change=move |ev| {
                                            let v = event_target_value(&ev);
                                            settings.update(|s| s.general.mining_screenshot_format = v);
                                        }
                                    >
                                        <option value="webp">"WebP"</option>
                                        <option value="jpg">"JPEG"</option>
                                        <option value="png">"PNG"</option>
                                    </select>
                                </label>
                            </div>

                            <div class="action-row">
                                <button type="button" class="btn btn-primary" on:click=save_current>
                                    "Save General Preferences"
                                </button>
                            </div>
                        </section>
                    </Show>
                </main>
            </div>
        </div>
    }
}
