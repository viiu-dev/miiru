mod api;
mod pages;

use leptos::prelude::*;
use miiru_shared::{AppSettings, WatchSessionRecord};
use pages::{
    home::{HomePage, PlayerLaunchState},
    player::PlayerPage,
    settings::SettingsPage,
};
use wasm_bindgen::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveRoute {
    Home,
    Player,
    Settings,
}

#[component]
fn App() -> impl IntoView {
    let route = RwSignal::new(ActiveRoute::Home);
    let settings = RwSignal::new(AppSettings::default());
    let sessions = RwSignal::new(Vec::<WatchSessionRecord>::new());
    let launch_state = RwSignal::new(Option::<PlayerLaunchState>::None);

    // Load initial settings & server-tracked playback sessions
    leptos::task::spawn_local(async move {
        if let Ok(loaded) = api::fetch_settings().await {
            settings.set(loaded);
        }
        if let Ok(history) = api::fetch_watch_sessions().await {
            sessions.set(history);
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

    let on_open_player = Callback::new(move |next: PlayerLaunchState| {
        launch_state.set(Some(next));
        route.set(ActiveRoute::Player);
    });

    let on_back_home = Callback::new(move |_| {
        route.set(ActiveRoute::Home);
        leptos::task::spawn_local(async move {
            if let Ok(history) = api::fetch_watch_sessions().await {
                sessions.set(history);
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
                        on:click=move |_| route.set(ActiveRoute::Home)
                    >
                        <span class="brand-mark">"観"</span>
                        <span class="brand-name">"Miiru"</span>
                        <span class="brand-tag">"Torrent + Yomitan"</span>
                    </button>

                    <nav class="nav-links">
                        <button
                            type="button"
                            class=move || if route.get() == ActiveRoute::Home { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| route.set(ActiveRoute::Home)
                        >
                            "Search"
                        </button>

                        <Show when=move || launch_state.get().is_some()>
                            <button
                                type="button"
                                class=move || if route.get() == ActiveRoute::Player { "nav-btn active" } else { "nav-btn" }
                                on:click=move |_| route.set(ActiveRoute::Player)
                            >
                                "▶ Player"
                            </button>
                        </Show>

                        <button
                            type="button"
                            class=move || if route.get() == ActiveRoute::Settings { "nav-btn active" } else { "nav-btn" }
                            on:click=move |_| route.set(ActiveRoute::Settings)
                        >
                            "Settings"
                        </button>
                    </nav>
                </div>
            </header>

            <main class="main-shell">
                <Show when=move || route.get() == ActiveRoute::Home>
                    <HomePage
                        settings=settings
                        sessions=sessions
                        on_open_player=on_open_player
                    />
                </Show>

                <Show when=move || route.get() == ActiveRoute::Player>
                    <PlayerPage
                        launch=launch_state
                        settings=settings
                        sessions=sessions
                        on_back_home=on_back_home
                    />
                </Show>

                <Show when=move || route.get() == ActiveRoute::Settings>
                    <SettingsPage settings=settings />
                </Show>
            </main>
        </div>
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}
