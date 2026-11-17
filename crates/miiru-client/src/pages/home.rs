use std::collections::HashSet;

use leptos::prelude::*;
use miiru_shared::{
    parse_episode_number, subtitles::SubtitleTrack, ActiveStreamInfo, AppSettings,
    StartStreamRequest, TorrentSearchResult, WatchSessionRecord,
};

use crate::{
    api,
    icons::{IconPlay, IconRefreshCw, IconSearch, IconTrash2},
};

#[derive(Debug, Clone)]
pub struct PlayerLaunchState {
    pub stream: ActiveStreamInfo,
    pub magnet_or_url: String,
    pub initial_seek_sec: Option<f64>,
    pub subtitle_track: Option<SubtitleTrack>,
    pub subtitle_offset_ms: i64,
}

pub fn format_duration_sec(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "00:00".to_string();
    }
    let total = sec as u64;
    let hrs = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hrs > 0 {
        format!("{hrs:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Normalizes an anime torrent/file title to group individual episodes of the same series.
pub fn normalize_anime_group_key(title: &str) -> String {
    let mut cleaned = String::new();
    let mut depth = 0usize;
    for ch in title.chars() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => cleaned.push(ch),
            _ => {}
        }
    }
    let cleaned = cleaned
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(&cleaned);
    let base = cleaned
        .split(" - ")
        .next()
        .unwrap_or(cleaned)
        .replace(['.', '_'], " ");

    let tokens: Vec<String> = base
        .split_whitespace()
        .filter(|w| {
            let low = w.to_ascii_lowercase();
            !low.starts_with("ep")
                && !(low.starts_with('s')
                    && low.contains('e')
                    && low.chars().any(|c| c.is_ascii_digit()))
                && !w.chars().all(|c| c.is_ascii_digit())
                && !matches!(low.as_str(), "1080p" | "720p" | "480p" | "2160p" | "mkv" | "mp4")
        })
        .map(|w| w.to_ascii_lowercase())
        .collect();

    if tokens.is_empty() {
        title.to_ascii_lowercase()
    } else {
        tokens.join(" ")
    }
}

#[component]
pub fn HomePage(
    settings: RwSignal<AppSettings>,
    sessions: RwSignal<Vec<WatchSessionRecord>>,
    on_open_player: Callback<PlayerLaunchState>,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let selected_tracker = RwSignal::new("all".to_string());
    let direct_magnet = RwSignal::new(String::new());
    let results = RwSignal::new(Vec::<TorrentSearchResult>::new());
    let warnings = RwSignal::new(Vec::<String>::new());
    let searching = RwSignal::new(false);
    let launching_id = RwSignal::new(Option::<String>::None);
    let error_msg = RwSignal::new(Option::<String>::None);
    let has_searched = RwSignal::new(false);

    // Deduplicate recent sessions by anime (info_hash + normalized anime title),
    // keeping only the most recently watched episode per anime.
    let grouped_sessions = Memo::new(move |_| {
        let raw = sessions.get();
        let mut seen_hashes = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut grouped = Vec::new();
        for rec in raw {
            let hash_ok = seen_hashes.insert(rec.info_hash.clone());
            let name_key = normalize_anime_group_key(&rec.torrent_title);
            let name_ok = seen_names.insert(name_key);
            if hash_ok && name_ok {
                grouped.push(rec);
            }
        }
        grouped
    });

    let do_search = move || {
        let q = query.get().trim().to_string();
        if q.is_empty() {
            error_msg.set(Some("Enter a search query or magnet link to search.".to_string()));
            return;
        }
        let tracker = selected_tracker.get();
        searching.set(true);
        error_msg.set(None);
        has_searched.set(true);

        leptos::task::spawn_local(async move {
            match api::search_torrents(&q, Some(&tracker)).await {
                Ok(resp) => {
                    results.set(resp.results);
                    warnings.set(resp.warnings);
                }
                Err(e) => {
                    error_msg.set(Some(e));
                }
            }
            searching.set(false);
        });
    };

    let launch_stream = move |req: StartStreamRequest,
                              key: String,
                              seek_sec: Option<f64>,
                              sub_track: Option<SubtitleTrack>,
                              sub_offset_ms: i64| {
        let magnet_fallback = req.magnet_or_url.clone();
        launching_id.set(Some(key));
        error_msg.set(None);
        leptos::task::spawn_local(async move {
            match api::start_stream(&req).await {
                Ok(stream) => {
                    // Check if we already have saved progress & subtitles for this anime episode
                    let mut final_seek = seek_sec;
                    let mut final_sub = sub_track;
                    let mut final_offset = sub_offset_ms;
                    if final_seek.is_none() && final_sub.is_none() {
                        if let Ok(Some(saved)) =
                            api::fetch_episode_session(&stream.info_hash, stream.selected_file_id)
                                .await
                        {
                            if saved.position_sec > 0.0 {
                                final_seek = Some(saved.position_sec);
                            }
                            final_sub = saved.subtitle_track_data;
                            final_offset = saved.subtitle_offset_ms;
                        }
                    }

                    launching_id.set(None);
                    on_open_player.run(PlayerLaunchState {
                        stream,
                        magnet_or_url: magnet_fallback,
                        initial_seek_sec: final_seek,
                        subtitle_track: final_sub,
                        subtitle_offset_ms: final_offset,
                    });
                }
                Err(e) => {
                    launching_id.set(None);
                    error_msg.set(Some(format!("Failed to start torrent stream: {e}")));
                }
            }
        });
    };

    let on_search_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        do_search();
    };

    let on_direct_play = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let url = direct_magnet.get().trim().to_string();
        if url.is_empty() {
            error_msg.set(Some("Paste a magnet:? URI or .torrent URL first.".to_string()));
            return;
        }
        launch_stream(
            StartStreamRequest {
                magnet_or_url: url.clone(),
                title: None,
                tracker_id: Some("magnet".to_string()),
                page_url: None,
                preferred_file_id: None,
            },
            "direct-magnet".to_string(),
            None,
            None,
            0,
        );
    };

    let refresh_sessions = move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(list) = api::fetch_watch_sessions().await {
                sessions.set(list);
            }
        });
    };

    view! {
        <div class="page-container">
            <section class="card search-card">
                <div class="card-header">
                    <div>
                        <h1 class="page-title">"Stream Media & Mine Vocabulary"</h1>
                        <p class="page-subtitle">
                            "Play magnet links, .torrent files, or search your user-configured sources with Yomitan-ready subtitles."
                        </p>
                    </div>
                </div>

                <form class="search-bar" on:submit=on_search_submit>
                    <input
                        class="input search-input"
                        type="text"
                        placeholder="Search configured sources or paste magnet:?..."
                        prop:value=move || query.get()
                        on:input=move |ev| query.set(event_target_value(&ev))
                    />
                    <select
                        class="select tracker-select"
                        prop:value=move || selected_tracker.get()
                        on:change=move |ev| selected_tracker.set(event_target_value(&ev))
                    >
                        <option value="all">"All Enabled Trackers"</option>
                        <For
                            each=move || settings.get().trackers
                            key=|t| t.id.clone()
                            children=move |tracker| {
                                let label = if tracker.enabled {
                                    tracker.name.clone()
                                } else {
                                    format!("{} (disabled)", tracker.name)
                                };
                                view! {
                                    <option value=tracker.id.clone()>{label}</option>
                                }
                            }
                        />
                    </select>
                    <button
                        class="btn btn-primary"
                        type="submit"
                        disabled=move || searching.get()
                    >
                        <IconSearch size=15 />
                        <span>{move || if searching.get() { "Searching..." } else { "Search" }}</span>
                    </button>
                </form>

                <form class="direct-play-bar" on:submit=on_direct_play>
                    <input
                        class="input"
                        type="text"
                        placeholder="Quick play: paste magnet:?xt=urn:btih:... or .torrent URL"
                        prop:value=move || direct_magnet.get()
                        on:input=move |ev| direct_magnet.set(event_target_value(&ev))
                    />
                    <button
                        class="btn btn-secondary"
                        type="submit"
                        disabled=move || launching_id.get().as_deref() == Some("direct-magnet")
                    >
                        <IconPlay size=15 />
                        <span>
                            {move || {
                                if launching_id.get().as_deref() == Some("direct-magnet") {
                                    "Connecting..."
                                } else {
                                    "Play Magnet / URL"
                                }
                            }}
                        </span>
                    </button>
                </form>

                <Show when=move || error_msg.get().is_some()>
                    <div class="alert alert-danger">
                        {move || error_msg.get().unwrap_or_default()}
                    </div>
                </Show>

                <For
                    each=move || warnings.get()
                    key=|w| w.clone()
                    children=move |w| {
                        view! { <div class="alert alert-warning">{w}</div> }
                    }
                />
            </section>

            <Show when=move || !grouped_sessions.get().is_empty()>
                <section class="card">
                    <div class="section-header">
                        <h2>"Currently Watching"</h2>
                        <button class="btn btn-ghost btn-sm" type="button" on:click=refresh_sessions title="Refresh recent anime list">
                            <IconRefreshCw size=14 />
                            <span>"Refresh"</span>
                        </button>
                    </div>
                    <div class="session-grid">
                        <For
                            each=move || grouped_sessions.get()
                            key=|s| format!("{}-{}-{}", s.id, s.updated_at, s.position_sec as u64)
                            children=move |s| {
                                let pct = if s.duration_sec > 0.0 {
                                    ((s.position_sec / s.duration_sec) * 100.0).clamp(0.0, 100.0)
                                } else {
                                    0.0
                                };
                                let session_key = format!("resume-{}", s.id);
                                let session_key_btn = session_key.clone();
                                let magnet = s.magnet_or_url.clone();
                                let title = s.torrent_title.clone();
                                let file_id = s.file_id;
                                let pos = s.position_sec;
                                let sub_track = s.subtitle_track_data.clone();
                                let sub_offset = s.subtitle_offset_ms;
                                let sid = s.id;
                                let hash_del = s.info_hash.clone();

                                let ep_label = parse_episode_number(&s.file_name)
                                    .map(|ep| format!("Episode {ep}"))
                                    .unwrap_or_else(|| "Recent Episode".to_string());

                                view! {
                                    <div class="session-card">
                                        <div class="session-top">
                                            <span class="badge badge-accent">{ep_label}</span>
                                            <span class="badge badge-surface">
                                                {if s.is_playing { "Playing" } else { "Paused" }}
                                            </span>
                                        </div>
                                        <div class="session-title" title=s.torrent_title.clone()>
                                            {s.torrent_title.clone()}
                                        </div>
                                        <div class="session-file" title=s.file_name.clone()>
                                            {s.file_name.clone()}
                                        </div>
                                        <div class="session-progress-track">
                                            <div
                                                class="session-progress-fill"
                                                style=format!("width: {pct:.1}%")
                                            ></div>
                                        </div>
                                        <div class="session-meta">
                                            <span>
                                                {format!(
                                                    "{} / {}",
                                                    format_duration_sec(s.position_sec),
                                                    format_duration_sec(s.duration_sec)
                                                )}
                                            </span>
                                            <div class="session-actions">
                                                <button
                                                    class="btn btn-primary btn-sm"
                                                    type="button"
                                                    disabled=move || launching_id.get().as_deref() == Some(session_key_btn.as_str())
                                                    on:click=move |_| {
                                                        launch_stream(
                                                            StartStreamRequest {
                                                                magnet_or_url: magnet.clone(),
                                                                title: Some(title.clone()),
                                                                tracker_id: None,
                                                                page_url: None,
                                                                preferred_file_id: Some(file_id),
                                                            },
                                                            session_key.clone(),
                                                            Some(pos),
                                                            sub_track.clone(),
                                                            sub_offset,
                                                        );
                                                    }
                                                >
                                                    <IconPlay size=13 />
                                                    <span>"Resume"</span>
                                                </button>
                                                <button
                                                    class="btn btn-ghost btn-sm"
                                                    type="button"
                                                    title="Remove anime from history"
                                                    on:click=move |_| {
                                                        let del_hash = hash_del.clone();
                                                        leptos::task::spawn_local(async move {
                                                            if api::delete_watch_session(sid).await.is_ok() {
                                                                sessions.update(|list| {
                                                                    list.retain(|item| item.id != sid && item.info_hash != del_hash);
                                                                });
                                                            }
                                                        });
                                                    }
                                                >
                                                    <IconTrash2 size=14 />
                                                </button>
                                            </div>
                                        </div>
                                    </div>
                                }
                            }
                        />
                    </div>
                </section>
            </Show>

            <Show when=move || has_searched.get()>
                <section class="card">
                    <div class="section-header">
                        <h2>
                            {move || format!("Search Results ({})", results.get().len())}
                        </h2>
                    </div>

                    <Show
                        when=move || !results.get().is_empty()
                        fallback=move || view! {
                            <div class="empty-state">
                                {move || if searching.get() {
                                    "Searching trackers..."
                                } else {
                                    "No results found. Try enabling more trackers or FlareSolverr in Settings."
                                }}
                            </div>
                        }
                    >
                        <div class="table-wrap">
                            <table class="results-table">
                                <thead>
                                    <tr>
                                        <th>"Source"</th>
                                        <th>"Title"</th>
                                        <th>"Size"</th>
                                        <th>"Seeds"</th>
                                        <th>"Peers"</th>
                                        <th>"Published"</th>
                                        <th>"Action"</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    <For
                                        each=move || results.get()
                                        key=|r| r.id.clone()
                                        children=move |item| {
                                            let rid = item.id.clone();
                                            let rid_cmp = item.id.clone();
                                            let req = StartStreamRequest {
                                                magnet_or_url: item.magnet_or_url.clone(),
                                                title: Some(item.title.clone()),
                                                tracker_id: Some(item.tracker_id.clone()),
                                                page_url: item.page_url.clone(),
                                                preferred_file_id: None,
                                            };
                                            let seeds = item
                                                .seeders
                                                .map(|s| s.to_string())
                                                .unwrap_or_else(|| "-".to_string());
                                            let leech = item
                                                .leechers
                                                .map(|l| l.to_string())
                                                .unwrap_or_else(|| "-".to_string());
                                            let date = item
                                                .published_at
                                                .clone()
                                                .unwrap_or_else(|| "-".to_string());

                                            view! {
                                                <tr>
                                                    <td>
                                                        <span class="badge badge-surface">
                                                            {item.tracker_name.clone()}
                                                        </span>
                                                    </td>
                                                    <td class="title-cell">{item.title.clone()}</td>
                                                    <td class="mono-cell">{item.size_formatted.clone()}</td>
                                                    <td class="mono-cell text-success">{seeds}</td>
                                                    <td class="mono-cell text-danger">{leech}</td>
                                                    <td class="mono-cell text-sub">{date}</td>
                                                    <td>
                                                        <button
                                                            class="btn btn-primary btn-sm"
                                                            type="button"
                                                            disabled=move || launching_id.get().as_deref() == Some(rid_cmp.as_str())
                                                            on:click=move |_| {
                                                                launch_stream(
                                                                    req.clone(),
                                                                    rid.clone(),
                                                                    None,
                                                                    None,
                                                                    0,
                                                                );
                                                            }
                                                        >
                                                            <IconPlay size=13 />
                                                            <span>
                                                                {
                                                                    let rid_lbl = item.id.clone();
                                                                    move || {
                                                                        if launching_id.get().as_deref() == Some(rid_lbl.as_str()) {
                                                                            "Loading..."
                                                                        } else {
                                                                            "Play"
                                                                        }
                                                                    }
                                                                }
                                                            </span>
                                                        </button>
                                                    </td>
                                                </tr>
                                            }
                                        }
                                    />
                                </tbody>
                            </table>
                        </div>
                    </Show>
                </section>
            </Show>
        </div>
    }
}
