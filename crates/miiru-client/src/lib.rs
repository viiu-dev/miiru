use aikyatchi::{
    Button, ButtonVariant, EmptyState, Notice, PickerItem, Section, SegmentedPicker,
    ThemeId as AkThemeId, ThemeScope, Tone,
};
use leptos::prelude::*;
use miiru_shared::theme::ThemeId;
use miiru_shared::{
    AppSettings, BookmarkedCueRecord, FavouriteRecord, MinedWordRecord, WatchSessionRecord,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

pub mod api;
pub mod binds;
pub mod icons;
pub mod pages;

use icons::{IconFolder, IconPlay, IconSearch, IconSettings, IconSliders};
use pages::{
    home::{HomePage, HomeViewMode, PlayerLaunchState},
    player::PlayerPage,
    settings::{SettingsPage, SettingsTab},
    statistics::StatisticsPage,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveRoute {
    Search,
    Library,
    Player,
    Statistics,
    Settings,
}

impl ActiveRoute {
    const fn nav_key(self) -> &'static str {
        match self {
            ActiveRoute::Search => "search",
            ActiveRoute::Library => "library",
            ActiveRoute::Player => "player",
            ActiveRoute::Statistics => "statistics",
            ActiveRoute::Settings => "settings",
        }
    }

    fn from_nav_key(key: &str) -> Self {
        match key {
            "library" => ActiveRoute::Library,
            "player" => ActiveRoute::Player,
            "statistics" => ActiveRoute::Statistics,
            "settings" => ActiveRoute::Settings,
            _ => ActiveRoute::Search,
        }
    }
}

pub(crate) fn to_ak_theme(theme: ThemeId) -> AkThemeId {
    match theme {
        ThemeId::Dark => AkThemeId::Dark,
        ThemeId::Light => AkThemeId::Light,
        ThemeId::System => AkThemeId::System,
        ThemeId::CatppuccinMocha => AkThemeId::CatppuccinMocha,
        ThemeId::CatppuccinMacchiato => AkThemeId::CatppuccinMacchiato,
        ThemeId::CatppuccinFrappe => AkThemeId::CatppuccinFrappe,
        ThemeId::CatppuccinLatte => AkThemeId::CatppuccinLatte,
        ThemeId::RosePineMain => AkThemeId::RosePineMain,
        ThemeId::RosePineMoon => AkThemeId::RosePineMoon,
        ThemeId::RosePineDawn => AkThemeId::RosePineDawn,
        ThemeId::Github => AkThemeId::Github,
        ThemeId::TokyoNight => AkThemeId::TokyoNight,
        ThemeId::Gruvbox => AkThemeId::Gruvbox,
    }
}

pub(crate) fn from_ak_theme(theme: AkThemeId) -> ThemeId {
    match theme {
        AkThemeId::Dark => ThemeId::Dark,
        AkThemeId::Light => ThemeId::Light,
        AkThemeId::System => ThemeId::System,
        AkThemeId::CatppuccinMocha => ThemeId::CatppuccinMocha,
        AkThemeId::CatppuccinMacchiato => ThemeId::CatppuccinMacchiato,
        AkThemeId::CatppuccinFrappe => ThemeId::CatppuccinFrappe,
        AkThemeId::CatppuccinLatte => ThemeId::CatppuccinLatte,
        AkThemeId::RosePineMain => ThemeId::RosePineMain,
        AkThemeId::RosePineMoon => ThemeId::RosePineMoon,
        AkThemeId::RosePineDawn => ThemeId::RosePineDawn,
        AkThemeId::Github => ThemeId::Github,
        AkThemeId::TokyoNight => ThemeId::TokyoNight,
        AkThemeId::Gruvbox => ThemeId::Gruvbox,
    }
}

fn parse_hash(raw: &str) -> (ActiveRoute, Option<SettingsTab>) {
    let trimmed = raw.trim().trim_start_matches('#').trim_start_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("settings") {
        let tab = rest
            .trim_start_matches('/')
            .split('/')
            .next()
            .and_then(SettingsTab::from_slug);
        return (ActiveRoute::Settings, tab);
    }
    match lower.as_str() {
        "library" => (ActiveRoute::Library, None),
        "player" => (ActiveRoute::Player, None),
        "statistics" | "stats" => (ActiveRoute::Statistics, None),
        _ => (ActiveRoute::Search, None),
    }
}

fn route_hash(route: ActiveRoute, settings_tab: SettingsTab) -> String {
    match route {
        ActiveRoute::Search => "#search".to_string(),
        ActiveRoute::Library => "#library".to_string(),
        ActiveRoute::Player => "#player".to_string(),
        ActiveRoute::Statistics => "#statistics".to_string(),
        ActiveRoute::Settings => format!("#settings/{}", settings_tab.slug()),
    }
}

fn replace_url_hash(hash: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if window.location().hash().ok().as_deref() == Some(hash) {
        return;
    }
    if let Ok(history) = window.history() {
        let path = window.location().pathname().unwrap_or_else(|_| "/".into());
        let search = window.location().search().unwrap_or_default();
        let next_url = format!("{path}{search}{hash}");
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&next_url));
    }
}

fn apply_document_theme(theme: ThemeId) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let key = theme.key();
    if let Some(root) = doc.document_element() {
        let _ = root.set_attribute("data-ak-theme", key);
    }
    if let Some(body) = doc.body() {
        let _ = body.set_attribute("data-ak-theme", key);
    }
}

fn sync_primary_nav_radio(active_key: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    for key in ["search", "library", "player", "statistics", "settings"] {
        let selector = format!(r#"input[name="miiru-primary-nav"][value="{key}"]"#);
        if let Ok(Some(el)) = doc.query_selector(&selector)
            && let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>()
        {
            let is_active = key == active_key;
            input.set_checked(is_active);
            if is_active {
                let _ = input.set_attribute("checked", "");
            } else {
                let _ = input.remove_attribute("checked");
            }
        }
    }
}

fn make_nav_item(value: &str, label: &str, icon: fn() -> AnyView) -> PickerItem {
    let mut item = PickerItem::new(value, label);
    item.icon = Some(icon);
    item
}

fn nav_icon_search() -> AnyView {
    view! { <IconSearch size=15 /> }.into_any()
}

fn nav_icon_library() -> AnyView {
    view! { <IconFolder size=15 /> }.into_any()
}

fn nav_icon_player() -> AnyView {
    view! { <IconPlay size=15 /> }.into_any()
}

fn nav_icon_statistics() -> AnyView {
    view! { <IconSliders size=15 /> }.into_any()
}

fn nav_icon_settings() -> AnyView {
    view! { <IconSettings size=15 /> }.into_any()
}

#[component]
fn App() -> impl IntoView {
    let initial_hash = web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default();
    let (initial_route, initial_tab) = parse_hash(&initial_hash);

    let route = RwSignal::new(initial_route);
    let last_home_route = RwSignal::new(if initial_route == ActiveRoute::Library {
        ActiveRoute::Library
    } else {
        ActiveRoute::Search
    });
    let settings = RwSignal::new(AppSettings::default());
    let saved_settings = RwSignal::new(AppSettings::default());
    let sessions = RwSignal::new(Vec::<WatchSessionRecord>::new());
    let favourites = RwSignal::new(Vec::<FavouriteRecord>::new());
    let mined_words = RwSignal::new(Vec::<MinedWordRecord>::new());
    let bookmarks = RwSignal::new(Vec::<BookmarkedCueRecord>::new());
    let launch_state = RwSignal::new(Option::<PlayerLaunchState>::None);
    let launch_nonce = RwSignal::new(0u64);
    let pending_route = RwSignal::new(Option::<ActiveRoute>::None);
    let settings_tab = RwSignal::new(initial_tab.unwrap_or(SettingsTab::Themes));
    let modal_saving = RwSignal::new(false);
    let modal_error = RwSignal::new(Option::<String>::None);
    let source_error = RwSignal::new(None::<String>);

    let refresh_library = move || {
        leptos::task::spawn_local(async move {
            if let Ok(history) = api::fetch_watch_sessions().await {
                sessions.set(history);
            }
            if let Ok(favs) = api::fetch_favourites().await {
                favourites.set(favs);
            }
            if let Ok(words) = api::fetch_mined_words(None, None, None).await {
                mined_words.set(words);
            }
            if let Ok(bms) = api::fetch_bookmarks(None, None, None).await {
                bookmarks.set(bms);
            }
        });
    };

    // Deep-link episode playback (`?torrent=<40 hex>&file=<id>&t=<ms>`).
    if let Some(window) = web_sys::window() {
        let query = window.location().search().unwrap_or_default();
        if let Ok(params) = web_sys::UrlSearchParams::new_with_str(&query)
            && let (Some(torrent), Some(file), Some(time)) =
                (params.get("torrent"), params.get("file"), params.get("t"))
        {
            let valid = torrent.len() == 40 && torrent.bytes().all(|b| b.is_ascii_hexdigit());
            if let (true, Ok(file), Ok(time)) =
                (valid, file.parse::<usize>(), time.parse::<u64>())
            {
                leptos::task::spawn_local(async move {
                    match api::start_linked_episode(&torrent.to_ascii_lowercase(), file, time).await
                    {
                        Ok(state) => {
                            if route.get_untracked() == initial_route
                                && launch_state.get_untracked().is_none()
                            {
                                launch_nonce.update(|n| *n += 1);
                                launch_state.set(Some(state));
                                route.set(ActiveRoute::Player);
                                replace_url_hash("#player");
                            }
                        }
                        Err(e) => {
                            source_error.set(Some(format!("Could not open Anki source: {e}")))
                        }
                    }
                });
            }
        }
    }

    // Load initial settings, playback sessions, favourites, mined vocabulary, and bookmarks.
    leptos::task::spawn_local(async move {
        if let Ok(loaded) = api::fetch_settings().await {
            saved_settings.set(loaded.clone());
            settings.set(loaded);
        }
        refresh_library();
    });

    // Keep document root & body synchronized with active aikyatchi theme key.
    Effect::new(move |_| {
        apply_document_theme(settings.get().theme);
    });

    // Keep URL hash synchronized when active Settings tab changes on Settings page.
    Effect::new(move |_| {
        let tab = settings_tab.get();
        if route.get() == ActiveRoute::Settings {
            replace_url_hash(&route_hash(ActiveRoute::Settings, tab));
        }
    });

    let commit_route = move |target: ActiveRoute, maybe_tab: Option<SettingsTab>| {
        if matches!(target, ActiveRoute::Search | ActiveRoute::Library) {
            last_home_route.set(target);
            refresh_library();
        }
        if let Some(tab) = maybe_tab {
            settings_tab.set(tab);
        }
        route.set(target);
        replace_url_hash(&route_hash(target, settings_tab.get_untracked()));
    };

    let navigate_to = move |target: ActiveRoute| {
        if route.get_untracked() == ActiveRoute::Settings
            && target != ActiveRoute::Settings
            && settings.get_untracked() != saved_settings.get_untracked()
        {
            modal_error.set(None);
            pending_route.set(Some(target));
            sync_primary_nav_radio("settings");
            replace_url_hash(&route_hash(
                ActiveRoute::Settings,
                settings_tab.get_untracked(),
            ));
            return;
        }
        commit_route(target, None);
    };

    // React to hash navigation (bookmarks, browser Back/Forward, direct hash changes).
    let _hash_listener = window_event_listener(leptos::ev::hashchange, move |_| {
        let Some(hash) = web_sys::window().and_then(|w| w.location().hash().ok()) else {
            return;
        };
        let (target, maybe_tab) = parse_hash(&hash);
        if route.get_untracked() == ActiveRoute::Settings
            && target != ActiveRoute::Settings
            && settings.get_untracked() != saved_settings.get_untracked()
        {
            modal_error.set(None);
            pending_route.set(Some(target));
            sync_primary_nav_radio("settings");
            replace_url_hash(&route_hash(
                ActiveRoute::Settings,
                settings_tab.get_untracked(),
            ));
            return;
        }
        if let Some(tab) = maybe_tab {
            settings_tab.set(tab);
        }
        if matches!(target, ActiveRoute::Search | ActiveRoute::Library) {
            last_home_route.set(target);
            refresh_library();
        }
        route.set(target);
    });

    let on_open_player = Callback::new(move |next: PlayerLaunchState| {
        launch_nonce.update(|n| *n += 1);
        launch_state.set(Some(next));
        route.set(ActiveRoute::Player);
        replace_url_hash("#player");
    });

    let on_back_home = Callback::new(move |_| {
        let dest = last_home_route.get_untracked();
        commit_route(dest, None);
    });

    let ak_theme = Signal::derive(move || to_ak_theme(settings.get().theme));
    let nav_current = Signal::derive(move || route.get().nav_key().to_string());
    let is_player_stage =
        Signal::derive(move || route.get() == ActiveRoute::Player && launch_state.get().is_some());

    let nav_items = vec![
        make_nav_item("search", "Search", nav_icon_search),
        make_nav_item("library", "Library", nav_icon_library),
        make_nav_item("player", "Player", nav_icon_player),
        make_nav_item("statistics", "Statistics", nav_icon_statistics),
        make_nav_item("settings", "Settings", nav_icon_settings),
    ];

    view! {
        <ThemeScope
            theme=ak_theme
            class="miiru-app"
        >
            <div class="miiru-shell" class:is-player-stage=move || is_player_stage.get()>
                <header class="miiru-topbar">
                    <div class="miiru-topbar-inner">
                        <a
                            href="#search"
                            class="miiru-brand"
                            on:click=move |ev| {
                                ev.prevent_default();
                                navigate_to(ActiveRoute::Search);
                            }
                        >
                            <span class="miiru-brand-mark" aria-hidden="true">"観"</span>
                            <span class="miiru-brand-name">"Miiru"</span>
                        </a>

                        <nav class="miiru-topbar-nav" aria-label="Primary navigation">
                            <SegmentedPicker
                                name="miiru-primary-nav"
                                label="Primary navigation"
                                items=nav_items
                                selected=nav_current
                                on_change=Callback::new(move |val: String| {
                                    navigate_to(ActiveRoute::from_nav_key(&val));
                                })
                            />
                        </nav>
                    </div>
                </header>

                <main class="miiru-main" class:is-player-stage=move || is_player_stage.get()>

                    <Show when=move || source_error.get().is_some()>
                        <Notice tone=Tone::Danger announce=true>
                            {move || source_error.get().unwrap_or_default()}
                        </Notice>
                    </Show>

                    <div style:display=move || {
                        if matches!(route.get(), ActiveRoute::Search | ActiveRoute::Library) {
                            "block"
                        } else {
                            "none"
                        }
                    }>
                        <HomePage
                            view_mode=Signal::derive(move || {
                                if route.get() == ActiveRoute::Library {
                                    HomeViewMode::Library
                                } else {
                                    HomeViewMode::Search
                                }
                            })
                            settings=settings
                            sessions=sessions
                            favourites=favourites
                            mined_words=mined_words
                            bookmarks=bookmarks
                            on_open_player=on_open_player
                            is_active=Signal::derive(move || {
                                matches!(route.get(), ActiveRoute::Search | ActiveRoute::Library)
                            })
                        />
                    </div>

                    <Show when=move || route.get() == ActiveRoute::Player && launch_state.get().is_none()>
                        <Section>
                            <EmptyState
                                title="No active stream"
                                description="Search trackers, open a YouTube URL, pick a local file, or resume an episode from your Library."
                            >
                                <div class="ak-cluster">
                                    <Button
                                        variant=ButtonVariant::Primary
                                        on_press=Callback::new(move |_| navigate_to(ActiveRoute::Search))
                                    >
                                        "Go to Search"
                                    </Button>
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        on_press=Callback::new(move |_| navigate_to(ActiveRoute::Library))
                                    >
                                        "Open Library"
                                    </Button>
                                </div>
                            </EmptyState>
                        </Section>
                    </Show>

                    <For
                        each=move || {
                            if launch_state.get().is_some() {
                                vec![launch_nonce.get()]
                            } else {
                                Vec::new()
                            }
                        }
                        key=|id| *id
                        children=move |_| view! {
                            <div style:display=move || if route.get() == ActiveRoute::Player { "block" } else { "none" }>
                                <PlayerPage
                                    launch=launch_state
                                    settings=settings
                                    saved_settings=saved_settings
                                    sessions=sessions
                                    favourites=favourites
                                    mined_words=mined_words
                                    bookmarks=bookmarks
                                    on_back_home=on_back_home
                                    shortcuts_enabled=Signal::derive(move || route.get() != ActiveRoute::Statistics)
                                />
                            </div>
                        }
                    />

                    <Show when=move || route.get() == ActiveRoute::Statistics>
                        <StatisticsPage
                            configured=Signal::derive(move || saved_settings.with(|s| s.shinchoku.is_configured()))
                            shinchoku_url=Signal::derive(move || saved_settings.with(|s| s.shinchoku.url.clone()))
                            shinchoku_preset=Signal::derive(move || saved_settings.with(|s| s.shinchoku.normalized_preset().to_string()))
                            on_configure=Callback::new(move |()| {
                                settings_tab.set(SettingsTab::Shinchoku);
                                navigate_to(ActiveRoute::Settings);
                            })
                        />
                    </Show>

                    <div style:display=move || if route.get() == ActiveRoute::Settings { "block" } else { "none" }>
                        <SettingsPage
                            settings=settings
                            saved_settings=saved_settings
                            is_active=Signal::derive(move || route.get() == ActiveRoute::Settings)
                            active_tab=settings_tab
                        />
                    </div>
                </main>
            </div>

            <Show when=move || pending_route.get().is_some()>
                <div
                    class="miiru-modal-backdrop"
                    on:click=move |_| {
                        if !modal_saving.get_untracked() {
                            pending_route.set(None);
                        }
                    }
                >
                    <div
                        class="miiru-modal-card"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="unsaved-modal-title"
                        on:click=move |ev| ev.stop_propagation()
                    >
                        <Section
                            title="Unsaved Changes"
                            description="You have unsaved changes in Settings. Leaving now without saving will discard those edits."
                        >
                            <div id="unsaved-modal-title" class="ak-visually-hidden">
                                "Unsaved Changes"
                            </div>
                            <Show when=move || modal_error.get().is_some()>
                                <Notice tone=Tone::Danger announce=true>
                                    {move || modal_error.get().unwrap_or_default()}
                                </Notice>
                            </Show>
                            <div class="miiru-modal-actions">
                                <Button
                                    variant=ButtonVariant::Ghost
                                    disabled=Signal::derive(move || modal_saving.get())
                                    on_press=Callback::new(move |_| pending_route.set(None))
                                >
                                    "Stay on Settings"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Danger
                                    disabled=Signal::derive(move || modal_saving.get())
                                    on_press=Callback::new(move |_| {
                                        let Some(target) = pending_route.get_untracked() else {
                                            return;
                                        };
                                        settings.set(saved_settings.get_untracked());
                                        pending_route.set(None);
                                        commit_route(target, None);
                                    })
                                >
                                    "Discard Changes"
                                </Button>
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=Signal::derive(move || modal_saving.get())
                                    on_press=Callback::new(move |_| {
                                        let Some(target) = pending_route.get_untracked() else {
                                            return;
                                        };
                                        let to_save = settings.get_untracked();
                                        modal_saving.set(true);
                                        modal_error.set(None);
                                        leptos::task::spawn_local(async move {
                                            match api::save_settings(&to_save).await {
                                                Ok(saved) => {
                                                    saved_settings.set(saved.clone());
                                                    settings.set(saved);
                                                    pending_route.set(None);
                                                    commit_route(target, None);
                                                }
                                                Err(e) => {
                                                    modal_error.set(Some(e));
                                                }
                                            }
                                            modal_saving.set(false);
                                        });
                                    })
                                >
                                    {move || if modal_saving.get() { "Saving..." } else { "Save & Leave" }}
                                </Button>
                            </div>
                        </Section>
                    </div>
                </div>
            </Show>
        </ThemeScope>
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
