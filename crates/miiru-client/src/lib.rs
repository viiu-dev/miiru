use aikyatchi::{
    Button, ButtonSize, ButtonVariant, EmptyState, NavItem, NavList, Notice, Reveal, Section,
    ThemeId as AkThemeId, ThemeScope, Tone,
};
use leptos::prelude::*;
use miiru_shared::theme::ThemeId;
use miiru_shared::{
    AppSettings, BookmarkedCueRecord, FavouriteRecord, MinedWordRecord, NavSection, UiDensity,
    UiFontScale, WatchSessionRecord,
};
use wasm_bindgen::prelude::*;

pub mod api;
pub mod binds;
pub mod icons;
pub mod pages;
pub mod pitch;
pub mod snow;

use icons::{IconFolder, IconPlay, IconSearch, IconSettings, IconSliders};
use pages::{
    home::{HomePage, HomeViewMode, PlayerLaunchState},
    player::PlayerPage,
    settings::{SettingsPage, SettingsTab},
    statistics::StatisticsPage,
    study::{StudyPage, StudySync},
    welcome::WelcomeGuideModal,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveRoute {
    Search,
    Library,
    Player,
    Statistics,
    Study,
    Settings,
}

impl ActiveRoute {
    const fn nav_key(self) -> &'static str {
        match self {
            ActiveRoute::Search => "search",
            ActiveRoute::Library => "library",
            ActiveRoute::Player => "player",
            ActiveRoute::Statistics => "statistics",
            ActiveRoute::Study => "study",
            ActiveRoute::Settings => "settings",
        }
    }

    const fn as_nav_section(self) -> NavSection {
        match self {
            ActiveRoute::Search => NavSection::Search,
            ActiveRoute::Library => NavSection::Library,
            ActiveRoute::Player => NavSection::Player,
            ActiveRoute::Statistics => NavSection::Statistics,
            ActiveRoute::Study => NavSection::Study,
            ActiveRoute::Settings => NavSection::Settings,
        }
    }

    const fn from_nav_section(section: NavSection) -> Self {
        match section {
            NavSection::Search => ActiveRoute::Search,
            NavSection::Library => ActiveRoute::Library,
            NavSection::Player => ActiveRoute::Player,
            NavSection::Statistics => ActiveRoute::Statistics,
            NavSection::Study => ActiveRoute::Study,
            NavSection::Settings => ActiveRoute::Settings,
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
    if lower == "study" || lower.starts_with("study/") {
        return (ActiveRoute::Study, None);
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
        ActiveRoute::Study => "#study".to_string(),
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

fn apply_document_font_scale(scale: UiFontScale) {
    let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let value = match scale {
        UiFontScale::Small => "90%",
        UiFontScale::Default => "",
        UiFontScale::Large => "110%",
    };
    let _ = root.style().set_property("font-size", value);
}

fn make_nav_item(key: &str, label: &str, icon: fn() -> AnyView) -> NavItem {
    NavItem::new(key, label, format!("#{key}")).with_icon(icon)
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

fn nav_icon_study() -> AnyView {
    view! { <icons::IconBookOpen size=18 /> }.into_any()
}

fn nav_icon_settings() -> AnyView {
    view! { <IconSettings size=15 /> }.into_any()
}

#[component]
fn App() -> impl IntoView {
    let initial_hash = web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default();
    let had_initial_hash = !initial_hash.trim().trim_start_matches('#').is_empty();
    let (initial_route, initial_tab) = parse_hash(&initial_hash);

    let route = RwSignal::new(initial_route);
    let welcome_open = RwSignal::new(false);
    let last_home_route = RwSignal::new(if initial_route == ActiveRoute::Library {
        ActiveRoute::Library
    } else {
        ActiveRoute::Search
    });
    let settings = RwSignal::new(AppSettings::default());
    let saved_settings = RwSignal::new(AppSettings::default());
    let plugins = RwSignal::new(Vec::<miiru_shared::plugins::InstalledPlugin>::new());
    let airplane_available = Signal::derive(move || plugins.with(|items| {
        items.iter().any(|plugin| plugin.id == miiru_shared::plugins::AIRPLANE_ID && plugin.configured)
    }));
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
            let landing = ActiveRoute::from_nav_section(loaded.ui.resolved_landing());
            let cur = route.get_untracked();
            if !had_initial_hash || !loaded.ui.nav.is_visible(cur.as_nav_section()) {
                route.set(landing);
                replace_url_hash(&route_hash(landing, settings_tab.get_untracked()));
            }
            if !loaded.ui.welcome_completed {
                welcome_open.set(true);
            }
            saved_settings.set(loaded.clone());
            settings.set(loaded);
        }
        refresh_library();
    });

    // If the currently active route is hidden in saved settings, redirect cleanly.
    Effect::new(move |_| {
        let ui = saved_settings.with(|s| s.ui.clone());
        let cur = route.get();
        if cur != ActiveRoute::Settings && !ui.nav.is_visible(cur.as_nav_section()) {
            let fallback = ActiveRoute::from_nav_section(ui.resolved_landing());
            route.set(fallback);
            replace_url_hash(&route_hash(fallback, settings_tab.get_untracked()));
        }
    });

    leptos::task::spawn_local(async move {
        if let Ok(installed) = api::fetch_plugins().await {
            plugins.update(|items| {
                if items.is_empty() { *items = installed; }
            });
        }
    });

    // Keep document root & body synchronized with active aikyatchi theme key and font scale.
    Effect::new(move |_| {
        apply_document_theme(settings.with(|s| s.theme));
    });
    Effect::new(move |_| {
        apply_document_font_scale(settings.with(|s| s.ui.font_scale));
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

    // Subscribe to server-pushed MCP player commands only when MCP is enabled.
    let remote_es = StoredValue::new_local(None::<web_sys::EventSource>);
    Effect::new(move |_| {
        let enabled = saved_settings.with(|s| s.mcp.enabled);
        if let Some(prev) = remote_es.get_value() {
            prev.close();
            remote_es.set_value(None);
        }
        if !enabled {
            return;
        }
        let Ok(es) = web_sys::EventSource::new("/api/player/remote") else {
            return;
        };
        let on_cmd = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |ev: web_sys::MessageEvent| {
                let Some(text) = ev.data().as_string() else {
                    return;
                };
                let Ok(cmd) = serde_json::from_str::<miiru_shared::PlayerRemoteCommand>(&text)
                else {
                    return;
                };
                match cmd {
                    miiru_shared::PlayerRemoteCommand::OpenEpisode {
                        magnet_or_url,
                        torrent_title,
                        file_id,
                        timestamp_ms,
                    } => {
                        leptos::task::spawn_local(async move {
                            let req = miiru_shared::StartStreamRequest {
                                magnet_or_url: magnet_or_url.clone(),
                                title: Some(torrent_title),
                                tracker_id: None,
                                page_url: None,
                                preferred_file_id: Some(file_id),
                            };
                            if let Ok(stream) = api::start_stream(&req).await {
                                on_open_player.run(PlayerLaunchState {
                                    stream,
                                    magnet_or_url,
                                    initial_seek_sec: Some(timestamp_ms as f64 / 1000.0),
                                    subtitle_track: None,
                                    subtitle_offset_ms: 0,
                                    secondary_subtitle_track: None,
                                    secondary_subtitle_offset_ms: 0,
                                    watch_together_room_id: None,
                                    watch_together_latest_event_id: 0,
                                });
                            }
                        });
                    }
                    miiru_shared::PlayerRemoteCommand::Play => {
                        if let Some(video) = web_sys::window()
                            .and_then(|w| w.document())
                            .and_then(|d| d.query_selector("video").ok().flatten())
                            .and_then(|el| el.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            let _ = video.play();
                        }
                    }
                    miiru_shared::PlayerRemoteCommand::Pause => {
                        if let Some(video) = web_sys::window()
                            .and_then(|w| w.document())
                            .and_then(|d| d.query_selector("video").ok().flatten())
                            .and_then(|el| el.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            let _ = video.pause();
                        }
                    }
                    miiru_shared::PlayerRemoteCommand::Seek { position_sec } => {
                        if let Some(video) = web_sys::window()
                            .and_then(|w| w.document())
                            .and_then(|d| d.query_selector("video").ok().flatten())
                            .and_then(|el| el.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            video.set_current_time(position_sec.max(0.0));
                        }
                    }
                }
            },
        );
        let _ = es.add_event_listener_with_callback("command", on_cmd.as_ref().unchecked_ref());
        on_cmd.forget();
        remote_es.set_value(Some(es));
    });

    let on_back_home = Callback::new(move |_| {
        let dest = last_home_route.get_untracked();
        commit_route(dest, None);
    });

    let ak_theme = Signal::derive(move || to_ak_theme(settings.with(|s| s.theme)));
    let nav_current = Signal::derive(move || route.get().nav_key().to_string());
    let player_nav_open = RwSignal::new(false);
    let is_player_stage = Signal::derive(move || {
        route.get() == ActiveRoute::Player && launch_state.with(Option::is_some)
    });

    Effect::new(move |_| {
        if !is_player_stage.get() {
            player_nav_open.set(false);
        }
    });

    let is_airplane_stage = Signal::derive(move || {
        is_player_stage.get()
            && airplane_available.get()
            && saved_settings.with(|s| s.general.player_kind == miiru_shared::PlayerKind::Airplane)
    });

    Effect::new(move |_| {
        if is_player_stage.get() {
            window().scroll_to_with_x_and_y(0.0, 0.0);
        }
    });

    let study_sync = StudySync::new();
    provide_context(study_sync);
    let update_status = RwSignal::new(Option::<miiru_shared::UpdateStatus>::None);
    let update_action_busy = RwSignal::new(false);
    provide_context(update_status);

    // Fetch GitHub update status shortly after boot and poll while updating or periodically.
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(st) = api::fetch_update_status().await {
                update_status.try_set(Some(st));
            }
            loop {
                let polling_fast = update_status
                    .try_get_untracked()
                    .flatten()
                    .is_some_and(|s| s.state == miiru_shared::UpdateState::Updating);
                let wait_ms = if polling_fast { 2_500 } else { 5 * 60 * 1000 };
                gloo_timers::future::TimeoutFuture::new(wait_ms).await;
                if update_status.is_disposed() {
                    break;
                }
                if let Ok(st) = api::fetch_update_status().await {
                    update_status.try_set(Some(st));
                }
            }
        });
    });

    let study_open = Signal::derive(move || route.get() == ActiveRoute::Study);
    let study_visited = Memo::new(move |previous: Option<&bool>| {
        study_open.get() || previous.copied().unwrap_or(false)
    });

    view! {
        <ThemeScope
            theme=ak_theme
            class="miiru-app"
        >
            <div
                class="miiru-shell"
                class:is-compact=move || settings.with(|s| s.ui.density == UiDensity::Compact)
                class:is-player-stage=move || is_player_stage.get()
                class:is-airplane-stage=move || is_airplane_stage.get()
                class:is-snow-enabled=move || settings.with(|s| s.ui.snow_effect)
            >
                <snow::SnowOverlay
                    enabled=Signal::derive(move || {
                        settings.with(|s| s.ui.snow_effect) && !is_airplane_stage.get()
                    })
                />
                <header class="miiru-topbar"
                    on:pointerenter=move |ev| {
                        if is_player_stage.get_untracked() && ev.pointer_type() == "mouse" {
                            player_nav_open.set(true);
                        }
                    }
                    on:pointerleave=move |ev| {
                        let keyboard_focus = ev.current_target()
                            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                            .is_some_and(|el| el.query_selector(":focus-visible").ok().flatten().is_some());
                        if ev.pointer_type() == "mouse" && !keyboard_focus {
                            player_nav_open.set(false);
                        }
                    }
                    on:focusout=move |ev| {
                        let remains_inside = ev.related_target()
                            .and_then(|target| target.dyn_into::<web_sys::Node>().ok())
                            .zip(ev.current_target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()))
                            .is_some_and(|(target, header)| header.contains(Some(&target)) || header.matches(":hover").unwrap_or(false));
                        if !remains_inside {
                            player_nav_open.set(false);
                        }
                    }
                    on:keydown=move |ev| {
                        if ev.key() == "Escape" && is_player_stage.get_untracked() && player_nav_open.get_untracked() {
                            ev.prevent_default();
                            player_nav_open.set(false);
                            if let Some(trigger) = document().get_element_by_id("miiru-player-nav-trigger")
                                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
                            {
                                let _ = trigger.focus();
                            }
                        }
                    }
                >
                    <div class="miiru-topbar-inner">
                        <Show when=move || is_player_stage.get() fallback=move || view! {
                            <a
                                href=move || format!("#{}", settings.with(|s| s.ui.resolved_landing().key()))
                                class="miiru-brand"
                                aria-label="Miiru home"
                                on:click=move |ev| {
                                    ev.prevent_default();
                                    let landing = ActiveRoute::from_nav_section(
                                        settings.with_untracked(|s| s.ui.resolved_landing()),
                                    );
                                    navigate_to(landing);
                                }
                            >
                                <span class="miiru-brand-mark" aria-hidden="true">"観"</span>
                            </a>
                        }>
                            <Button
                                class="miiru-player-nav-trigger"
                                variant=ButtonVariant::Ghost
                                accessible_label="Toggle primary navigation"
                                on_press=Callback::new(move |_| player_nav_open.update(|open| *open = !*open))
                                attr:id="miiru-player-nav-trigger"
                                attr:aria-controls="miiru-primary-navigation"
                                attr:aria-expanded=move || if player_nav_open.get() { "true" } else { "false" }
                            >
                                <span class="miiru-brand-mark" aria-hidden="true">"観"</span>
                            </Button>
                        </Show>

                        <Reveal
                            open=Signal::derive(move || !is_player_stage.get() || player_nav_open.get())
                            attr:id="miiru-primary-navigation"
                            class:miiru-topbar-menu=true
                        >
                            {move || {
                                let nav = settings.with(|s| s.ui.nav.clone());
                                let mut items = Vec::with_capacity(6);
                                if nav.search {
                                    items.push(make_nav_item("search", "Search", nav_icon_search));
                                }
                                if nav.library {
                                    items.push(make_nav_item("library", "Library", nav_icon_library));
                                }
                                if nav.player {
                                    items.push(make_nav_item("player", "Player", nav_icon_player));
                                }
                                if nav.study {
                                    items.push(make_nav_item("study", "Study", nav_icon_study));
                                }
                                if nav.statistics {
                                    items.push(make_nav_item("statistics", "Statistics", nav_icon_statistics));
                                }
                                items.push(make_nav_item("settings", "Settings", nav_icon_settings));
                                view! {
                                    <NavList icons_only=true class="miiru-topbar-nav" label="Primary navigation" items=items current=nav_current />
                                }
                            }}
                        </Reveal>
                    </div>
                </header>

                <main data-ak-motion=move || route.get().nav_key() class="miiru-main" class:is-player-stage=move || is_player_stage.get() class:is-study-stage=move || study_open.get()>

                    <Show when=move || !is_player_stage.get() && !study_open.get()>
                        <h1 class="miiru-page-title">{move || match route.get() {
                            ActiveRoute::Search => "Search",
                            ActiveRoute::Library => "Library",
                            ActiveRoute::Player => "Player",
                            ActiveRoute::Statistics => "Statistics",
                            ActiveRoute::Study => "Study",
                            ActiveRoute::Settings => "Settings",
                        }}</h1>
                    </Show>
                    <Show when=move || source_error.get().is_some()>
                        <Notice tone=Tone::Danger announce=true>
                            {move || source_error.get().unwrap_or_default()}
                        </Notice>
                    </Show>

                    {move || {
                        let st = update_status.get()?;
                        let show_popup = (st.update_available && !st.dismissed)
                            || matches!(
                                st.state,
                                miiru_shared::UpdateState::Updating
                                    | miiru_shared::UpdateState::RestartRequired
                            );
                        if !show_popup {
                            return None;
                        }
                        let is_updating = st.state == miiru_shared::UpdateState::Updating;
                        let is_restart = st.state == miiru_shared::UpdateState::RestartRequired;
                        let title = if is_restart {
                            "Miiru update installed".to_string()
                        } else if is_updating {
                            "Updating Miiru…".to_string()
                        } else if st.update_kind.as_deref() == Some("release") {
                            format!(
                                "New Miiru version v{} is available on GitHub",
                                st.latest_version.as_deref().unwrap_or("latest")
                            )
                        } else {
                            format!(
                                "New commit pushed to GitHub ({})",
                                st.latest_commit_short.as_deref().unwrap_or("new")
                            )
                        };
                        let detail = if is_updating || is_restart {
                            st.progress_message.clone().unwrap_or_default()
                        } else {
                            st.latest_commit_message.clone().unwrap_or_else(|| {
                                format!("Updates available on {}/{}", st.repo, st.branch)
                            })
                        };
                        let compare_url = st.compare_url.clone();
                        let can_auto = st.can_auto_update && !is_updating && !is_restart;
                        let dismiss_ref = st
                            .latest_commit
                            .clone()
                            .or_else(|| st.latest_version.clone())
                            .unwrap_or_default();
                        let tone = if is_restart { Tone::Success } else { Tone::Info };
                        Some(view! {
                            <div class="miiru-update-popup" role="status" aria-live="polite">
                                <Notice tone=tone>
                                    <div class="miiru-update-popup-inner">
                                        <div class="miiru-update-popup-copy">
                                            <strong>{title}</strong>
                                            {(!detail.is_empty()).then(|| view! {
                                                <span class="miiru-muted-note">{detail}</span>
                                            })}
                                        </div>
                                        <div class="ak-cluster miiru-update-popup-actions">
                                            {can_auto.then(|| view! {
                                                <Button
                                                    variant=ButtonVariant::Primary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || update_action_busy.get())
                                                    on_press=Callback::new(move |_| {
                                                        update_action_busy.set(true);
                                                        leptos::task::spawn_local(async move {
                                                            if let Ok(next) = api::install_update().await {
                                                                update_status.try_set(Some(next));
                                                            }
                                                            update_action_busy.try_set(false);
                                                        });
                                                    })
                                                >
                                                    "Update Now"
                                                </Button>
                                            })}
                                            {compare_url.map(|href| view! {
                                                <a
                                                    href=href
                                                    target="_blank"
                                                    rel="noopener noreferrer"
                                                    class="ak-button ak-button-ghost ak-button-sm"
                                                >
                                                    "View on GitHub"
                                                </a>
                                            })}
                                            {(!is_updating).then(|| {
                                                let dref = dismiss_ref.clone();
                                                view! {
                                                    <Button
                                                        variant=ButtonVariant::Ghost
                                                        size=ButtonSize::Small
                                                        on_press=Callback::new(move |_| {
                                                            let r = dref.clone();
                                                            update_status.update(|slot| {
                                                                if let Some(s) = slot.as_mut() {
                                                                    s.dismissed = true;
                                                                    if s.state == miiru_shared::UpdateState::RestartRequired {
                                                                        s.state = miiru_shared::UpdateState::Idle;
                                                                    }
                                                                }
                                                            });
                                                            if !r.is_empty() {
                                                                leptos::task::spawn_local(async move {
                                                                    let _ = api::dismiss_update(&r).await;
                                                                });
                                                            }
                                                        })
                                                    >
                                                        "Dismiss"
                                                    </Button>
                                                }
                                            })}
                                        </div>
                                    </div>
                                </Notice>
                            </div>
                        })
                    }}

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
                                    active=is_player_stage
                                    launch=launch_state
                                    settings=settings
                                    saved_settings=saved_settings
                                    sessions=sessions
                                    favourites=favourites
                                    mined_words=mined_words
                                    bookmarks=bookmarks
                                    on_back_home=on_back_home
                                    on_open_grammar=Callback::new(move |point_id: String| {
                                        study_sync.open_grammar_point.set(Some(point_id));
                                        navigate_to(ActiveRoute::Study);
                                    })
                                    airplane_requested=is_airplane_stage
                                    shortcuts_enabled=Signal::derive(move || !matches!(route.get(), ActiveRoute::Statistics | ActiveRoute::Study))
                                />
                            </div>
                        }
                    />

                    <Show when=move || study_visited.get()>
                        <div hidden=move || !study_open.get()>
                            <StudyPage
                                active=study_open
                                study_settings=Signal::derive(move || saved_settings.with(|s| s.study.clone()))
                                show_pitch_accent=Signal::derive(move || saved_settings.with(|s| s.subtitles.show_pitch_accent))
                                on_open_player=on_open_player
                            />
                        </div>
                    </Show>

                    <Show when=move || route.get() == ActiveRoute::Statistics>
                        <StatisticsPage
                            configured=Signal::derive(move || saved_settings.with(|s| s.shinchoku.is_configured()))
                            shinchoku_url=Signal::derive(move || saved_settings.with(|s| s.shinchoku.url.clone()))
                            shinchoku_preset=Signal::derive(move || saved_settings.with(|s| s.shinchoku.normalized_preset().to_string()))
                            use_grammar_stats=Signal::derive(move || saved_settings.with(|s| s.shinchoku.use_grammar_trainer_stats))
                            include_grammar_in_forecasts=Signal::derive(move || saved_settings.with(|s| s.shinchoku.include_grammar_in_forecasts))
                            on_toggle_forecast_grammar=Callback::new(move |checked: bool| {
                                let mut next = saved_settings.get_untracked();
                                if !next.shinchoku.use_grammar_trainer_stats {
                                    return;
                                }
                                next.shinchoku.include_grammar_in_forecasts = checked;
                                settings.update(|s| s.shinchoku.include_grammar_in_forecasts = checked);
                                saved_settings.set(next.clone());
                                leptos::task::spawn_local(async move {
                                    if let Ok(saved) = api::save_settings(&next).await {
                                        saved_settings.try_set(saved);
                                    }
                                });
                            })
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
                            plugins=plugins
                            airplane_available=airplane_available
                            on_open_welcome=Callback::new(move |_| welcome_open.set(true))
                        />
                    </div>
                </main>
            </div>

            <WelcomeGuideModal
                open=welcome_open
                settings=settings
                saved_settings=saved_settings
                on_open_shinchoku=Callback::new(move |_| {
                    settings_tab.set(SettingsTab::Shinchoku);
                    commit_route(ActiveRoute::Settings, Some(SettingsTab::Shinchoku));
                })
            />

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
