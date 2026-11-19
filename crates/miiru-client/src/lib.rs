mod api;
mod binds;
mod icons;
mod pages;

use icons::{IconAlertTriangle, IconPlay, IconSearch, IconSettings};
use leptos::prelude::*;
use miiru_shared::{
    AppSettings, BookmarkedCueRecord, FavouriteRecord, MinedWordRecord, WatchSessionRecord,
};
use pages::{
    home::{HomePage, PlayerLaunchState},
    player::PlayerPage,
    settings::{SettingsPage, SettingsTab},
    statistics::StatisticsPage,
};
use wasm_bindgen::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveRoute {
    Home,
    Player,
    Settings,
    Statistics,
}

#[component]
fn App() -> impl IntoView {
    let route = RwSignal::new(ActiveRoute::Home);
    let settings = RwSignal::new(AppSettings::default());
    let saved_settings = RwSignal::new(AppSettings::default());
    let sessions = RwSignal::new(Vec::<WatchSessionRecord>::new());
    let favourites = RwSignal::new(Vec::<FavouriteRecord>::new());
    let mined_words = RwSignal::new(Vec::<MinedWordRecord>::new());
    let bookmarks = RwSignal::new(Vec::<BookmarkedCueRecord>::new());
    let launch_state = RwSignal::new(Option::<PlayerLaunchState>::None);
    let launch_nonce = RwSignal::new(0u64);
    let pending_route = RwSignal::new(Option::<ActiveRoute>::None);
    let settings_tab = RwSignal::new(SettingsTab::Themes);
    let modal_saving = RwSignal::new(false);
    let modal_error = RwSignal::new(Option::<String>::None);

    let source_error = RwSignal::new(None::<String>);
    if let Some(window) = web_sys::window() {
        let query = window.location().search().unwrap_or_default();
        if let Ok(params) = web_sys::UrlSearchParams::new_with_str(&query) {
            if let (Some(torrent), Some(file), Some(time)) =
                (params.get("torrent"), params.get("file"), params.get("t"))
            {
                let valid = torrent.len() == 40 && torrent.bytes().all(|b| b.is_ascii_hexdigit());
                if let (true, Ok(file), Ok(time)) =
                    (valid, file.parse::<usize>(), time.parse::<u64>())
                {
                    leptos::task::spawn_local(async move {
                        match api::start_linked_episode(&torrent.to_ascii_lowercase(), file, time)
                            .await
                        {
                            Ok(state) => {
                                if route.get_untracked() == ActiveRoute::Home
                                    && launch_state.get_untracked().is_none()
                                {
                                    launch_nonce.update(|n| *n += 1);
                                    launch_state.set(Some(state));
                                    route.set(ActiveRoute::Player);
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
    }

    // Load initial settings, playback sessions, favourites, mined vocabulary, and bookmarks
    leptos::task::spawn_local(async move {
        if let Ok(loaded) = api::fetch_settings().await {
            saved_settings.set(loaded.clone());
            settings.set(loaded);
        }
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

    // Keep document body background in sync with theme CSS vars
    Effect::new(move |_| {
        let palette = settings.get().theme.palette();
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(body) = doc.body() {
                let _ = body
                    .style()
                    .set_property("background-color", palette.base);
                let _ = body.style().set_property("color", palette.text);
            }
        }
    });

    let navigate_to = move |target: ActiveRoute| {
        if route.get_untracked() == ActiveRoute::Settings
            && target != ActiveRoute::Settings
            && settings.get_untracked() != saved_settings.get_untracked()
        {
            modal_error.set(None);
            pending_route.set(Some(target));
            return;
        }
        route.set(target);
        if target == ActiveRoute::Home {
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
        }
    };

    let on_open_player = Callback::new(move |next: PlayerLaunchState| {
        launch_nonce.update(|n| *n += 1);
        launch_state.set(Some(next));
        route.set(ActiveRoute::Player);
    });

    let on_back_home = Callback::new(move |_| {
        route.set(ActiveRoute::Home);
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
    });

    view! {
        <div class="miiru-app" style=move || settings.get().theme.to_css_vars()>
            <header class="navbar">
                <div class="navbar-inner">
                    <button
                        type="button"
                        class="brand-btn"
                        on:click=move |_| navigate_to(ActiveRoute::Home)
                    >
                        <span class="brand-mark">"観"</span>
                        <span class="brand-name">"Miiru"</span>
                    </button>

                    <nav class="nav-links">
                        <button
                            type="button"
                            class=move || if route.get() == ActiveRoute::Home { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| navigate_to(ActiveRoute::Home)
                        >
                            <IconSearch size=15 />
                            <span>"Search"</span>
                        </button>

                        <Show when=move || launch_state.get().is_some()>
                            <button
                                type="button"
                                class=move || if route.get() == ActiveRoute::Player { "nav-btn active" } else { "nav-btn" }
                                on:click=move |_| navigate_to(ActiveRoute::Player)
                            >
                                <IconPlay size=15 />
                                <span>"Player"</span>
                            </button>
                        </Show>

                        <button
                            type="button"
                            class=move || if route.get() == ActiveRoute::Statistics { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| navigate_to(ActiveRoute::Statistics)
                        >
                            <span>"Statistics"</span>
                        </button>

                        <button
                            type="button"
                            class=move || if route.get() == ActiveRoute::Settings { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| navigate_to(ActiveRoute::Settings)
                        >
                            <IconSettings size=15 />
                            <span>"Settings"</span>
                        </button>
                    </nav>
                </div>
            </header>

            <main class="main-shell">
                <Show when=move || source_error.get().is_some()>
                    <div class="alert alert-danger" role="alert">{move || source_error.get().unwrap_or_default()}</div>
                </Show>
                <div style:display=move || if route.get() == ActiveRoute::Home { "block" } else { "none" }>
                    <HomePage
                        settings=settings
                        sessions=sessions
                        favourites=favourites
                        mined_words=mined_words
                        bookmarks=bookmarks
                        on_open_player=on_open_player
                        is_active=Signal::derive(move || route.get() == ActiveRoute::Home)
                    />
                </div>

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
                        configured=Signal::derive(move || saved_settings.with(|settings| settings.shinchoku.is_configured()))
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

            <Show when=move || pending_route.get().is_some()>
                <div class="modal-backdrop">
                    <div class="modal-card card" role="dialog" aria-modal="true" aria-labelledby="unsaved-modal-title">
                        <div class="modal-header">
                            <span class="modal-warn-icon"><IconAlertTriangle size=20 /></span>
                            <h3 id="unsaved-modal-title">"Unsaved Changes"</h3>
                        </div>
                        <p class="page-subtitle">
                            "You have unsaved changes in Settings. If you leave now without saving, those edits will be discarded."
                        </p>

                        <Show when=move || modal_error.get().is_some()>
                            <div class="alert alert-danger">
                                {move || modal_error.get().unwrap_or_default()}
                            </div>
                        </Show>

                        <div class="modal-actions">
                            <button
                                type="button"
                                class="btn btn-ghost"
                                disabled=move || modal_saving.get()
                                on:click=move |_| pending_route.set(None)
                            >
                                "Stay"
                            </button>
                            <button
                                type="button"
                                class="btn btn-danger"
                                disabled=move || modal_saving.get()
                                on:click=move |_| {
                                    let target = pending_route.get_untracked().unwrap_or(ActiveRoute::Home);
                                    settings.set(saved_settings.get_untracked());
                                    pending_route.set(None);
                                    route.set(target);
                                }
                            >
                                "Discard Changes"
                            </button>
                            <button
                                type="button"
                                class="btn btn-primary"
                                disabled=move || modal_saving.get()
                                on:click=move |_| {
                                    let target = pending_route.get_untracked().unwrap_or(ActiveRoute::Home);
                                    let to_save = settings.get_untracked();
                                    modal_saving.set(true);
                                    modal_error.set(None);
                                    leptos::task::spawn_local(async move {
                                        match api::save_settings(&to_save).await {
                                            Ok(saved) => {
                                                saved_settings.set(saved.clone());
                                                settings.set(saved);
                                                pending_route.set(None);
                                                route.set(target);
                                            }
                                            Err(e) => {
                                                modal_error.set(Some(format!("Save failed: {e}")));
                                            }
                                        }
                                        modal_saving.set(false);
                                    });
                                }
                            >
                                {move || if modal_saving.get() { "Saving..." } else { "Save & Leave" }}
                            </button>
                        </div>
                    </div>
                </div>
            </Show>
        </div>
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
