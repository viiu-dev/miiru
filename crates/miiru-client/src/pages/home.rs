use std::collections::{BTreeMap, BTreeSet, HashSet};

use leptos::{html, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;
use miiru_shared::{
    ActiveStreamInfo, AppSettings, AtsumaruRoomSummary, BookmarkedCueRecord, FavouriteRecord,
    JoinAtsumaruRoomRequest, MinedWordRecord, StartStreamRequest, TorrentSearchResult,
    UpsertFavouriteRequest, WatchSessionRecord, clean_anime_title,
    episode::{EpisodeRelease, EpisodeSubtitles, OfflineEpisode},
    format_bytes, normalize_anime_group_key, parse_episode_number,
    subtitles::SubtitleTrack,
};

use crate::{
    api,
    icons::{
        IconBookOpen, IconBookmark, IconFilter, IconFolder, IconHeart, IconLock, IconPlay,
        IconRefreshCw, IconSearch, IconTrash2, IconUsers,
    },
};

#[derive(Debug, Clone)]
pub struct PlayerLaunchState {
    pub stream: ActiveStreamInfo,
    pub magnet_or_url: String,
    pub initial_seek_sec: Option<f64>,
    pub subtitle_track: Option<SubtitleTrack>,
    pub subtitle_offset_ms: i64,
    pub secondary_subtitle_track: Option<SubtitleTrack>,
    pub secondary_subtitle_offset_ms: i64,
    pub watch_together_room_id: Option<String>,
    pub watch_together_latest_event_id: u64,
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

#[component]
pub fn HomePage(
    settings: RwSignal<AppSettings>,
    sessions: RwSignal<Vec<WatchSessionRecord>>,
    favourites: RwSignal<Vec<FavouriteRecord>>,
    mined_words: RwSignal<Vec<MinedWordRecord>>,
    bookmarks: RwSignal<Vec<BookmarkedCueRecord>>,
    on_open_player: Callback<PlayerLaunchState>,
    is_active: Signal<bool>,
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
    let active_vocab_modal = RwSignal::new(Option::<(String, String, bool)>::None);

    let releases = RwSignal::new(BTreeMap::<String, EpisodeRelease>::new());
    let downloads = RwSignal::new(Vec::<OfflineEpisode>::new());
    let watch_together_rooms = RwSignal::new(Vec::<AtsumaruRoomSummary>::new());
    let local_video_input_ref = NodeRef::<html::Input>::new();
    let pin_modal_room = RwSignal::new(Option::<AtsumaruRoomSummary>::None);
    let pin_input = RwSignal::new(String::new());
    let pin_error = RwSignal::new(Option::<String>::None);
    let pin_busy = RwSignal::new(false);

    Effect::new(move |_| {
        if !is_active.get() {
            return;
        }
        let configured_atsumaru = settings.with(|s| s.atsumaru.is_configured());
        let refresh = move || {
            leptos::task::spawn_local(async move {
                if let Ok(list) = api::get_json("/api/downloads").await {
                    downloads.try_set(list);
                }
                if let Ok(list) = api::get_json("/api/releases").await {
                    releases.try_set(list);
                }
                if configured_atsumaru {
                    if let Ok(rooms) = api::fetch_atsumaru_rooms().await {
                        watch_together_rooms.try_set(rooms);
                    }
                } else {
                    watch_together_rooms.try_set(Vec::new());
                }
            })
        };
        refresh();
        if let Ok(timer) = set_interval_with_handle(refresh, std::time::Duration::from_secs(5)) {
            on_cleanup(move || timer.clear());
        }
    });

    let filter_resolution = RwSignal::new(String::new());
    let filter_tags = RwSignal::new(String::new());
    let filter_size = RwSignal::new(100_u64);
    let filter_seeds = RwSignal::new(0_u32);
    let largest_result = Memo::new(move |_| {
        results.with(|items| {
            items
                .iter()
                .filter_map(|item| item.size_bytes)
                .max()
                .unwrap_or_default()
        })
    });
    let max_size = Memo::new(move |_| largest_result.get().saturating_mul(filter_size.get()) / 100);
    let filtered_results = Memo::new(move |_| {
        let resolution = filter_resolution.get();
        let tags = filter_tags.get().to_lowercase();
        let terms: Vec<_> = tags
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .collect();
        let seeds = filter_seeds.get();
        let size_cap = (filter_size.get() < 100).then(|| max_size.get());
        results.with(|items| {
            items
                .iter()
                .filter(|item| {
                    let name = item.title.to_lowercase();
                    (resolution.is_empty()
                        || name.contains(&resolution)
                        || (resolution == "2160p" && name.contains("4k")))
                        && terms.iter().all(|tag| name.contains(tag))
                        && item.seeders.unwrap_or(0) >= seeds
                        && size_cap
                            .is_none_or(|max| item.size_bytes.is_some_and(|size| size <= max))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });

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
                    results.try_set(resp.results);
                    warnings.try_set(resp.warnings);
                }
                Err(e) => {
                    error_msg.try_set(Some(e));
                }
            }
            searching.try_set(false);
        });
    };

    let launch_stream = move |req: StartStreamRequest,
                              key: String,
                              seek_sec: Option<f64>,
                              sub_track: Option<SubtitleTrack>,
                              sub_offset_ms: i64,
                              sec_sub_track: Option<SubtitleTrack>,
                              sec_sub_offset_ms: i64| {
        let magnet_fallback = req.magnet_or_url.clone();
        launching_id.set(Some(key));
        error_msg.set(None);
        leptos::task::spawn_local(async move {
            match api::start_stream(&req).await {
                Ok(stream) => {
                    let state = api::launch_episode(
                        stream,
                        magnet_fallback,
                        seek_sec,
                        EpisodeSubtitles {
                            primary: sub_track,
                            primary_offset_ms: sub_offset_ms,
                            secondary: sec_sub_track,
                            secondary_offset_ms: sec_sub_offset_ms,
                        },
                    )
                    .await;
                    launching_id.try_set(None);
                    on_open_player.run(state);
                }
                Err(e) => {
                    launching_id.try_set(None);
                    error_msg.try_set(Some(format!("Failed to start torrent stream: {e}")));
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
            error_msg.set(Some(
                "Paste a magnet:? URI, .torrent URL, YouTube link, or local file path first."
                    .to_string(),
            ));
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
            None,
            0,
        );
    };

    let on_pick_local_video = move |ev: leptos::ev::Event| {
        let target: HtmlInputElement = event_target(&ev);
        let Some(files) = target.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        launching_id.set(Some("local-upload".to_string()));
        error_msg.set(None);
        leptos::task::spawn_local(async move {
            match api::upload_local_video_file(&file).await {
                Ok(stream) => {
                    let magnet_fallback = format!("local-hash:{}", stream.info_hash);
                    let state = api::launch_episode(
                        stream,
                        magnet_fallback,
                        None,
                        EpisodeSubtitles::default(),
                    )
                    .await;
                    launching_id.try_set(None);
                    on_open_player.run(state);
                }
                Err(e) => {
                    launching_id.try_set(None);
                    error_msg.try_set(Some(format!("Failed opening local video file: {e}")));
                }
            }
        });
        target.set_value("");
    };

    let join_watch_together = move |room_id: String, pin_code: Option<String>, from_modal: bool| {
        let cfg = settings.get_untracked().atsumaru;
        if from_modal {
            pin_busy.try_set(true);
            pin_error.try_set(None);
        } else {
            launching_id.try_set(Some(format!("wt-{room_id}")));
            error_msg.try_set(None);
        }
        let effective_cid = api::effective_atsumaru_client_id(&cfg.client_id);
        let req = JoinAtsumaruRoomRequest {
            client_id: effective_cid,
            display_name: cfg.display_name,
            pin_code,
        };
        leptos::task::spawn_local(async move {
            match api::join_atsumaru_room(&room_id, &req).await {
                Ok(joined) => {
                    let stream_req = StartStreamRequest {
                        magnet_or_url: joined.magnet_or_url.clone(),
                        title: Some(joined.torrent_title.clone()),
                        tracker_id: None,
                        page_url: None,
                        preferred_file_id: Some(joined.file_id),
                    };
                    match api::start_stream(&stream_req).await {
                        Ok(stream) => {
                            let state = PlayerLaunchState {
                                stream,
                                magnet_or_url: joined.magnet_or_url,
                                initial_seek_sec: Some(joined.position_sec),
                                subtitle_track: joined.subtitle_track_data,
                                subtitle_offset_ms: joined.subtitle_offset_ms,
                                secondary_subtitle_track: joined.secondary_subtitle_track_data,
                                secondary_subtitle_offset_ms: joined.secondary_subtitle_offset_ms,
                                watch_together_room_id: Some(joined.room_id),
                                watch_together_latest_event_id: joined.latest_event_id,
                            };
                            pin_modal_room.try_set(None);
                            pin_busy.try_set(false);
                            launching_id.try_set(None);
                            on_open_player.run(state);
                        }
                        Err(e) => {
                            pin_busy.try_set(false);
                            launching_id.try_set(None);
                            let msg = format!("Joined room, but failed starting stream: {e}");
                            if from_modal {
                                pin_error.try_set(Some(msg));
                            } else {
                                error_msg.try_set(Some(msg));
                            }
                        }
                    }
                }
                Err(e) => {
                    pin_busy.try_set(false);
                    launching_id.try_set(None);
                    if from_modal {
                        pin_error.try_set(Some(e));
                    } else {
                        error_msg.try_set(Some(format!("Could not join Watch Together room: {e}")));
                    }
                }
            }
        });
    };

    let refresh_sessions = move |_| {
        let configured_atsumaru = settings.with_untracked(|s| s.atsumaru.is_configured());
        leptos::task::spawn_local(async move {
            if let Ok(list) = api::fetch_watch_sessions().await {
                sessions.try_set(list);
            }
            if let Ok(favs) = api::fetch_favourites().await {
                favourites.try_set(favs);
            }
            if let Ok(words) = api::fetch_mined_words(None, None, None).await {
                mined_words.try_set(words);
            }
            if let Ok(bms) = api::fetch_bookmarks(None, None, None).await {
                bookmarks.try_set(bms);
            }
            if configured_atsumaru {
                if let Ok(rooms) = api::fetch_atsumaru_rooms().await {
                    watch_together_rooms.try_set(rooms);
                }
            }
        });
    };

    let coverage = LocalResource::new(move || {
        favourites.track();
        async {
            api::get_json::<Vec<miiru_shared::shinchoku::VocabularyCoverage>>(
                "/api/vocabulary-coverage",
            )
            .await
            .unwrap_or_default()
        }
    });
    let toggle_favourite = move |req: UpsertFavouriteRequest| {
        let key = normalize_anime_group_key(&req.torrent_title);
        let existing_id = favourites
            .get_untracked()
            .into_iter()
            .find(|f| f.anime_key == key)
            .map(|f| f.id);
        if let Some(id) = existing_id {
            leptos::task::spawn_local(async move {
                if api::delete_favourite(id).await.is_ok() {
                    favourites.try_update(|list| list.retain(|f| f.id != id));
                }
            });
        } else {
            leptos::task::spawn_local(async move {
                if let Ok(saved) = api::save_favourite(&req).await {
                    favourites.try_update(|list| {
                        list.retain(|f| f.anime_key != saved.anime_key);
                        list.insert(0, saved);
                    });
                }
            });
        }
    };

    view! {
        <div class="page-container">
            <section class="card search-card">
                <div class="card-header">
                    <div>
                        <h1 class="page-title">"Stream Media & Mine Vocabulary"</h1>
                        <p class="page-subtitle">
                            "Play magnet links, .torrent files, YouTube links, local video files, or search your user-configured sources with Yomitan-ready subtitles."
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
                    <details class="torrent-filters"
                        on:focusout=move |ev: web_sys::FocusEvent| {
                            let Some(menu) = ev.target()
                                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                                .and_then(|target| target.closest(".torrent-filters").ok().flatten())
                            else { return; };
                            let next = ev.related_target().and_then(|target| target.dyn_into::<web_sys::Node>().ok());
                            if !next.is_some_and(|next| menu.contains(Some(&next))) {
                                let _ = menu.remove_attribute("open");
                            }
                        }
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            if ev.key() != "Escape" { return; }
                            if let Some(menu) = ev.target()
                                .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                                .and_then(|target| target.closest(".torrent-filters").ok().flatten())
                            {
                                let _ = menu.remove_attribute("open");
                                if let Ok(Some(summary)) = menu.query_selector("summary") {
                                    let _ = summary.unchecked_into::<web_sys::HtmlElement>().focus();
                                }
                            }
                        }
                    >
                        <summary class="btn btn-secondary" aria-label="Torrent filters" title="Torrent filters">
                            <IconFilter size=16 />
                        </summary>
                        <div class="card torrent-filter-menu">
                            <label class="field">
                                <span class="field-label">"Resolution"</span>
                                <select class="select" prop:value=move || filter_resolution.get()
                                    on:change=move |ev| filter_resolution.set(event_target_value(&ev))>
                                    <option value="">"Any"</option>
                                    <option value="2160p">"2160p / 4K"</option>
                                    <option value="1080p">"1080p"</option>
                                    <option value="720p">"720p"</option>
                                    <option value="480p">"480p"</option>
                                </select>
                            </label>
                            <label class="field">
                                <span class="field-label">"Tags or release groups"</span>
                                <input class="input" type="text" placeholder="HEVC, Dual Audio"
                                    prop:value=move || filter_tags.get()
                                    on:input=move |ev| filter_tags.set(event_target_value(&ev)) />
                            </label>
                            <label class="field">
                                <span class="field-label">{move || if filter_size.get() == 100 {
                                    "Maximum size · Any".to_owned()
                                } else { format!("Maximum size · {}", format_bytes(max_size.get())) }}</span>
                                <input type="range" min="0" max="100"
                                    disabled=move || largest_result.get() == 0
                                    prop:value=move || filter_size.get()
                                    on:input=move |ev| filter_size.set(event_target_value(&ev).parse().unwrap_or(100)) />
                            </label>
                            <label class="field">
                                <span class="field-label">"Minimum seeds"</span>
                                <input class="input" type="number" min="0" prop:value=move || filter_seeds.get()
                                    on:input=move |ev| filter_seeds.set(event_target_value(&ev).parse().unwrap_or(0)) />
                            </label>
                            <button type="button" class="btn btn-ghost btn-sm" on:click=move |_| {
                                filter_resolution.set(String::new());
                                filter_tags.set(String::new());
                                filter_size.set(100);
                                filter_seeds.set(0);
                            }>"Reset filters"</button>
                        </div>
                    </details>
                </form>

                <form class="direct-play-bar" on:submit=on_direct_play>
                    <input
                        class="input"
                        type="text"
                        placeholder="Quick play: paste magnet:?..., .torrent URL, YouTube link, or local file path"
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
                                    "Play Link / URL"
                                }
                            }}
                        </span>
                    </button>
                    <button
                        class="btn btn-secondary"
                        type="button"
                        disabled=move || launching_id.get().as_deref() == Some("local-upload")
                        title="Pick a video file from your computer"
                        on:click=move |_| {
                            if let Some(inp) = local_video_input_ref.get_untracked() {
                                inp.click();
                            }
                        }
                    >
                        <IconFolder size=15 />
                        <span>
                            {move || {
                                if launching_id.get().as_deref() == Some("local-upload") {
                                    "Uploading..."
                                } else {
                                    "Local File"
                                }
                            }}
                        </span>
                    </button>
                    <input
                        node_ref=local_video_input_ref
                        type="file"
                        accept="video/*,.mkv,.mp4,.webm,.avi,.m4v,.mov,.ts"
                        style="display: none;"
                        on:change=on_pick_local_video
                    />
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

            <Show when=move || !downloads.get().is_empty()>
                <section class="card">
                    <div class="section-header"><h2>"Downloaded episodes"</h2></div>
                    <div class="offline-list">
                        <For each=move || downloads.get()
                            key=|item| (item.info_hash.clone(), item.file.file_id)
                            children=move |item| {
                                let magnet_or_url = format!("magnet:?xt=urn:btih:{}", item.info_hash);
                                let key = format!("offline-{}-{}", item.info_hash, item.file.file_id);
                                let busy_key = key.clone();
                                let req = StartStreamRequest {
                                    magnet_or_url, title: Some(item.torrent_title.clone()),
                                    tracker_id: None, page_url: None,
                                    preferred_file_id: Some(item.file.file_id),
                                };
                                view! {
                                    <div class="offline-row">
                                        <div>
                                            <strong>{clean_anime_title(&item.torrent_title)}</strong>
                                            <div class="text-sub">{item.file.name}</div>
                                        </div>
                                        <button type="button" class="btn btn-secondary btn-sm"
                                            disabled=move || launching_id.get().as_ref() == Some(&busy_key)
                                            on:click=move |_| launch_stream(req.clone(), key.clone(), None, None, 0, None, 0)>
                                            <IconPlay size=14 />"Play offline"
                                        </button>
                                    </div>
                                }
                            } />
                    </div>
                </section>
            </Show>

            <Show when=move || !grouped_sessions.get().is_empty() || !watch_together_rooms.get().is_empty()>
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
                            each=move || watch_together_rooms.get()
                            key=|r| format!("wt-{}-{}", r.room_id, r.updated_ms)
                            children=move |room| {
                                let room_for_click = room.clone();
                                let room_for_btn = room.clone();
                                let room_id_cmp = format!("wt-{}", room.room_id);
                                let display_title = room
                                    .anime_title
                                    .clone()
                                    .filter(|t| !t.trim().is_empty())
                                    .unwrap_or_else(|| clean_anime_title(&room.torrent_title));
                                let pct = if room.duration_sec > 0.0 {
                                    ((room.position_sec / room.duration_sec) * 100.0).clamp(0.0, 100.0)
                                } else {
                                    0.0
                                };
                                let ep_label = parse_episode_number(&room.file_name)
                                    .map(|ep| format!("Episode {ep}"))
                                    .unwrap_or_else(|| "Watch Room".to_string());
                                let handle_click = move |chosen: AtsumaruRoomSummary| {
                                    if chosen.has_pin {
                                        pin_input.set(String::new());
                                        pin_error.set(None);
                                        pin_modal_room.set(Some(chosen));
                                    } else {
                                        join_watch_together(chosen.room_id, None, false);
                                    }
                                };
                                let handle_card = handle_click.clone();
                                let handle_btn = handle_click;
                                view! {
                                    <div
                                        class="session-card session-card-with-poster watch-together-card"
                                        on:click=move |_| handle_card(room_for_click.clone())
                                    >
                                        <div class="media-poster">
                                            {match room.cover_url.clone() {
                                                Some(url) => view! {
                                                    <img src=url alt=display_title.clone() loading="lazy" />
                                                }.into_any(),
                                                None => view! {
                                                    <div class="poster-fallback">"観"</div>
                                                }.into_any(),
                                            }}
                                        </div>
                                        <div class="session-body">
                                            <div class="session-top">
                                                <span class="badge badge-accent">
                                                    <IconUsers size=12 />
                                                    <span>"Watching together"</span>
                                                </span>
                                                <span class="badge badge-surface">{ep_label}</span>
                                                {room.has_pin.then(|| view! {
                                                    <span class="badge badge-surface" title="6-character PIN required">
                                                        <IconLock size=11 />
                                                        <span>"PIN"</span>
                                                    </span>
                                                })}
                                            </div>
                                            <div class="session-title" title=room.torrent_title.clone()>
                                                {display_title}
                                            </div>
                                            <div class="session-file" title=room.file_name.clone()>
                                                {format!("Host: {} · {} watching", room.host_name, room.participant_count)}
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
                                                        format_duration_sec(room.position_sec),
                                                        format_duration_sec(room.duration_sec)
                                                    )}
                                                </span>
                                                <div class="session-actions">
                                                    <button
                                                        class="btn btn-primary btn-sm"
                                                        type="button"
                                                        disabled=move || launching_id.get().as_deref() == Some(room_id_cmp.as_str())
                                                        on:click=move |ev| {
                                                            ev.stop_propagation();
                                                            handle_btn(room_for_btn.clone());
                                                        }
                                                    >
                                                        <IconUsers size=13 />
                                                        <span>"Join"</span>
                                                    </button>
                                                </div>
                                            </div>
                                        </div>
                                    </div>
                                }
                            }
                        />
                        <For
                            each=move || grouped_sessions.get()
                            key=|s| format!("{}-{}-{}", s.id, s.updated_at, s.position_sec as u64)
                            children=move |s| {
                                let release_key = normalize_anime_group_key(&s.torrent_title);
                                let pct = if s.duration_sec > 0.0 {
                                    ((s.position_sec / s.duration_sec) * 100.0).clamp(0.0, 100.0)
                                } else {
                                    0.0
                                };
                                let session_key = format!("resume-{}", s.id);
                                let session_key_btn = session_key.clone();
                                let magnet = s.magnet_or_url.clone();
                                let resume_hash = s.info_hash.clone();
                                let title = s.torrent_title.clone();
                                let file_id = s.file_id;
                                let pos = s.position_sec;
                                let sub_track = s.subtitle_track_data.clone();
                                let sub_offset = s.subtitle_offset_ms;
                                let sec_sub_track = s.secondary_subtitle_track_data.clone();
                                let sec_sub_offset = s.secondary_subtitle_offset_ms;
                                let sid = s.id;
                                let hash_del = s.info_hash.clone();
                                let display_title = s
                                    .anime_title
                                    .clone()
                                    .unwrap_or_else(|| clean_anime_title(&s.torrent_title));
                                let cover_url = s.cover_url.clone();
                                let fav_key = normalize_anime_group_key(&s.torrent_title);
                                let mined_key = fav_key.clone();
                                let mined_key_click = fav_key.clone();
                                let bm_key = fav_key.clone();
                                let bm_key_click = fav_key.clone();
                                let mined_title_click = display_title.clone();
                                let bm_title_click = display_title.clone();
                                let fav_req = UpsertFavouriteRequest {
                                    torrent_title: s.torrent_title.clone(),
                                    magnet_or_url: s.magnet_or_url.clone(),
                                    tracker_id: None,
                                    page_url: None,
                                    size_formatted: None,
                                };
                                let is_fav = Signal::derive(move || {
                                    favourites.get().iter().any(|f| f.anime_key == fav_key)
                                });
                                let mined_count = move || {
                                    mined_words
                                        .get()
                                        .iter()
                                        .filter(|w| w.anime_key == mined_key)
                                        .count()
                                };
                                let bm_count = move || {
                                    bookmarks
                                        .get()
                                        .iter()
                                        .filter(|b| b.anime_key == bm_key)
                                        .count()
                                };

                                let ep_label = parse_episode_number(&s.file_name)
                                    .map(|ep| format!("Episode {ep}"))
                                    .unwrap_or_else(|| "Recent Episode".to_string());

                                view! {
                                    <div class="session-card session-card-with-poster">
                                        <div class="media-poster">
                                            {match cover_url {
                                                Some(url) => view! {
                                                    <img src=url alt=display_title.clone() loading="lazy" />
                                                }.into_any(),
                                                None => view! {
                                                    <div class="poster-fallback">"観"</div>
                                                }.into_any(),
                                            }}
                                        </div>
                                        <div class="session-body">
                                            <div class="session-top">
                                                <span class="badge badge-accent">{ep_label}</span>
                                                <span class="badge badge-surface">
                                                    {if s.is_playing { "Playing" } else { "Paused" }}
                                                </span>
                                            </div>
                                            {move || {
                                                releases.with(|items| items.get(&release_key).copied())
                                                    .map(|release| view! {
                                                        <div class="session-release badge badge-accent" role="status">
                                                            {format!("Episode {} aired", release.episode)}
                                                        </div>
                                                    })
                                            }}
                                            <div class="session-title" title=s.torrent_title.clone()>
                                                {display_title}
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
                                                                    magnet_or_url: if downloads.with_untracked(|list| list.iter().any(|episode| {
                                                                        episode.info_hash == resume_hash && episode.file.file_id == file_id
                                                                    })) { format!("magnet:?xt=urn:btih:{resume_hash}") }
                                                                    else { magnet.clone() },
                                                                    title: Some(title.clone()),
                                                                    tracker_id: None,
                                                                    page_url: None,
                                                                    preferred_file_id: Some(file_id),
                                                                },
                                                                session_key.clone(),
                                                                Some(pos),
                                                                sub_track.clone(),
                                                                sub_offset,
                                                                sec_sub_track.clone(),
                                                                sec_sub_offset,
                                                            );
                                                        }
                                                    >
                                                        <IconPlay size=13 />
                                                        <span>"Resume"</span>
                                                    </button>
                                                    <button
                                                        class="btn btn-ghost btn-sm"
                                                        type="button"
                                                        title="View mined words for this anime"
                                                        on:click=move |_| {
                                                            active_vocab_modal.set(Some((
                                                                mined_key_click.clone(),
                                                                mined_title_click.clone(),
                                                                false,
                                                            )));
                                                        }
                                                    >
                                                        <IconBookOpen size=14 />
                                                        {move || {
                                                            let count = mined_count();
                                                            (count > 0).then(|| view! { <span>{count}</span> })
                                                        }}
                                                    </button>
                                                    <button
                                                        class="btn btn-ghost btn-sm"
                                                        type="button"
                                                        title="View bookmarked cues for this anime"
                                                        on:click=move |_| {
                                                            active_vocab_modal.set(Some((
                                                                bm_key_click.clone(),
                                                                bm_title_click.clone(),
                                                                true,
                                                            )));
                                                        }
                                                    >
                                                        <IconBookmark size=14 />
                                                        {move || {
                                                            let count = bm_count();
                                                            (count > 0).then(|| view! { <span>{count}</span> })
                                                        }}
                                                    </button>
                                                    <button
                                                        class=move || if is_fav.get() { "btn btn-secondary btn-sm" } else { "btn btn-ghost btn-sm" }
                                                        type="button"
                                                        title=move || if is_fav.get() { "Remove from Favourites" } else { "Save to Favourites" }
                                                        on:click=move |_| toggle_favourite(fav_req.clone())
                                                    >
                                                        <IconHeart size=14 filled=is_fav />
                                                    </button>
                                                    <button
                                                        class="btn btn-ghost btn-sm"
                                                        type="button"
                                                        title="Remove anime from history"
                                                        on:click=move |_| {
                                                            let del_hash = hash_del.clone();
                                                            leptos::task::spawn_local(async move {
                                                                if api::delete_watch_session(sid).await.is_ok() {
                                                                    sessions.try_update(|list| {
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
                                    </div>
                                }
                            }
                        />
                    </div>
                </section>
            </Show>

            <Show when=move || !favourites.get().is_empty()>
                <section class="card">
                    <div class="section-header">
                        <h2>{move || format!("Favourites ({})", favourites.get().len())}</h2>
                    </div>
                    <div class="session-grid">
                        <For
                            each=move || favourites.get()
                            key=|f| format!("{}-{}", f.id, f.cover_url.as_deref().unwrap_or(""))
                            children=move |fav| {
                                let fid = fav.id;
                                let fav_key = fav.anime_key.clone();
                                let coverage_key = fav_key.clone();
                                let fav_mined_key = fav_key.clone();
                                let fav_mined_key_click = fav_key.clone();
                                let fav_bm_key = fav_key.clone();
                                let fav_bm_key_click = fav_key.clone();
                                let fav_launch_key = format!("fav-{}", fav.id);
                                let fav_launch_btn = fav_launch_key.clone();
                                let fav_title = fav.anime_title.clone();
                                let fav_mined_title_click = fav_title.clone();
                                let fav_bm_title_click = fav_title.clone();
                                let fav_torrent_title = fav.torrent_title.clone();
                                let fav_magnet = fav.magnet_or_url.clone();
                                let fav_tracker = fav.tracker_id.clone();
                                let fav_page = fav.page_url.clone();
                                let fav_size = fav.size_formatted.clone();
                                let matched_session = Memo::new(move |_| {
                                    sessions.get().into_iter().find(|s| {
                                        normalize_anime_group_key(&s.torrent_title) == fav_key
                                    })
                                });
                                let fav_mined_count = move || {
                                    mined_words
                                        .get()
                                        .iter()
                                        .filter(|w| w.anime_key == fav_mined_key)
                                        .count()
                                };
                                let fav_bm_count = move || {
                                    bookmarks
                                        .get()
                                        .iter()
                                        .filter(|b| b.anime_key == fav_bm_key)
                                        .count()
                                };

                                view! {
                                    <div class="session-card session-card-with-poster">
                                        <div class="media-poster">
                                            {match fav.cover_url.clone() {
                                                Some(url) => view! {
                                                    <img src=url alt=fav_title.clone() loading="lazy" />
                                                }.into_any(),
                                                None => view! {
                                                    <div class="poster-fallback">"観"</div>
                                                }.into_any(),
                                            }}
                                        </div>
                                        <div class="session-body">
                                            <div class="session-top">
                                                <span class="badge badge-accent">"Saved"</span>
                                                {move || coverage.get().and_then(|values| {
                                                    let entry = values.iter().find(|item| item.anime_key == coverage_key && item.total > 0)?;
                                                    Some(view! {
                                                        <span class="badge badge-surface" title="Reviewed Anki headwords in sampled subtitle words from this title">
                                                            {format!("{:.0}% vocab overlap", 100.0 * entry.known as f64 / entry.total as f64)}
                                                        </span>
                                                    })
                                                })}

                                                {fav_size.map(|sz| view! {
                                                    <span class="badge badge-surface">{sz}</span>
                                                })}
                                            </div>
                                            <div class="session-title" title=fav_torrent_title.clone()>
                                                {fav_title}
                                            </div>
                                            <div class="session-file" title=fav_torrent_title.clone()>
                                                {fav_torrent_title.clone()}
                                            </div>
                                            <div class="session-meta">
                                                <span class="text-sub">
                                                    {move || {
                                                        if let Some(s) = matched_session.get() {
                                                            parse_episode_number(&s.file_name)
                                                                .map(|ep| format!("Ep {ep} · {}", format_duration_sec(s.position_sec)))
                                                                .unwrap_or_else(|| "Ready to resume".to_string())
                                                        } else {
                                                            "Saved for later".to_string()
                                                        }
                                                    }}
                                                </span>
                                                <div class="session-actions">
                                                    <button
                                                        class="btn btn-primary btn-sm"
                                                        type="button"
                                                        disabled=move || launching_id.get().as_deref() == Some(fav_launch_btn.as_str())
                                                        on:click=move |_| {
                                                            if let Some(s) = matched_session.get_untracked() {
                                                                launch_stream(
                                                                    StartStreamRequest {
                                                                        magnet_or_url: s.magnet_or_url,
                                                                        title: Some(s.torrent_title),
                                                                        tracker_id: None,
                                                                        page_url: None,
                                                                        preferred_file_id: Some(s.file_id),
                                                                    },
                                                                    fav_launch_key.clone(),
                                                                    Some(s.position_sec),
                                                                    s.subtitle_track_data,
                                                                    s.subtitle_offset_ms,
                                                                    s.secondary_subtitle_track_data,
                                                                    s.secondary_subtitle_offset_ms,
                                                                );
                                                            } else {
                                                                launch_stream(
                                                                    StartStreamRequest {
                                                                        magnet_or_url: fav_magnet.clone(),
                                                                        title: Some(fav_torrent_title.clone()),
                                                                        tracker_id: fav_tracker.clone(),
                                                                        page_url: fav_page.clone(),
                                                                        preferred_file_id: None,
                                                                    },
                                                                    fav_launch_key.clone(),
                                                                    None,
                                                                    None,
                                                                    0,
                                                                    None,
                                                                    0,
                                                                );
                                                            }
                                                        }
                                                    >
                                                        <IconPlay size=13 />
                                                        <span>{move || if matched_session.get().is_some() { "Resume" } else { "Watch" }}</span>
                                                    </button>
                                                    <button
                                                        class="btn btn-ghost btn-sm"
                                                        type="button"
                                                        title="View mined words for this anime"
                                                        on:click=move |_| {
                                                            active_vocab_modal.set(Some((
                                                                fav_mined_key_click.clone(),
                                                                fav_mined_title_click.clone(),
                                                                false,
                                                            )));
                                                        }
                                                    >
                                                        <IconBookOpen size=14 />
                                                        {move || {
                                                            let count = fav_mined_count();
                                                            (count > 0).then(|| view! { <span>{count}</span> })
                                                        }}
                                                    </button>
                                                    <button
                                                        class="btn btn-ghost btn-sm"
                                                        type="button"
                                                        title="View bookmarked cues for this anime"
                                                        on:click=move |_| {
                                                            active_vocab_modal.set(Some((
                                                                fav_bm_key_click.clone(),
                                                                fav_bm_title_click.clone(),
                                                                true,
                                                            )));
                                                        }
                                                    >
                                                        <IconBookmark size=14 />
                                                        {move || {
                                                            let count = fav_bm_count();
                                                            (count > 0).then(|| view! { <span>{count}</span> })
                                                        }}
                                                    </button>
                                                    <button
                                                        class="btn btn-ghost btn-sm"
                                                        type="button"
                                                        title="Remove from Favourites"
                                                        on:click=move |_| {
                                                            leptos::task::spawn_local(async move {
                                                                if api::delete_favourite(fid).await.is_ok() {
                                                                    favourites.try_update(|list| list.retain(|item| item.id != fid));
                                                                }
                                                            });
                                                        }
                                                    >
                                                        <IconTrash2 size=14 />
                                                    </button>
                                                </div>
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
                            {move || format!("Search Results ({} of {})", filtered_results.with(Vec::len), results.with(Vec::len))}
                        </h2>
                    </div>

                    <Show
                        when=move || !filtered_results.get().is_empty()
                        fallback=move || view! {
                            <div class="empty-state">
                                {move || if searching.get() {
                                    "Searching trackers..."
                                } else if !results.get().is_empty() {
                                    "No results match your filters."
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
                                        each=move || filtered_results.get()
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

                                            let item_fav_key = normalize_anime_group_key(&item.title);
                                            let item_fav_req = UpsertFavouriteRequest {
                                                torrent_title: item.title.clone(),
                                                magnet_or_url: item.magnet_or_url.clone(),
                                                tracker_id: Some(item.tracker_id.clone()),
                                                page_url: item.page_url.clone(),
                                                size_formatted: Some(item.size_formatted.clone()),
                                            };
                                            let is_item_fav = Signal::derive(move || {
                                                favourites.get().iter().any(|f| f.anime_key == item_fav_key)
                                            });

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
                                                        <div class="table-actions">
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
                                                            <button
                                                                class=move || if is_item_fav.get() { "btn btn-secondary btn-sm" } else { "btn btn-ghost btn-sm" }
                                                                type="button"
                                                                title=move || if is_item_fav.get() { "Remove from Favourites" } else { "Save to Favourites" }
                                                                on:click=move |_| toggle_favourite(item_fav_req.clone())
                                                            >
                                                                <IconHeart size=14 filled=is_item_fav />
                                                            </button>
                                                        </div>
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

            {move || {
                active_vocab_modal.get().map(|(modal_key, modal_title, start_with_bookmarks)| {
                    let modal_title_sv = StoredValue::new(modal_title.clone());
                    let modal_key_words = modal_key.clone();
                    let modal_key_bms = modal_key.clone();
                    let show_bookmarks_tab = RwSignal::new(start_with_bookmarks);
                    let mined_search = RwSignal::new(String::new());
                    let mined_ep_filter = RwSignal::new(String::new());
                    let mined_sort = RwSignal::new("newest".to_string());

                    let all_words_for_anime = Memo::new(move |_| {
                        mined_words
                            .get()
                            .into_iter()
                            .filter(|w| w.anime_key == modal_key_words)
                            .collect::<Vec<_>>()
                    });

                    let all_bookmarks_for_anime = Memo::new(move |_| {
                        bookmarks
                            .get()
                            .into_iter()
                            .filter(|b| b.anime_key == modal_key_bms)
                            .collect::<Vec<_>>()
                    });

                    let episode_options = Memo::new(move |_| {
                        let mut eps = BTreeSet::new();
                        if show_bookmarks_tab.get() {
                            for b in all_bookmarks_for_anime.get() {
                                if let Some(ep) = b.episode_number {
                                    eps.insert(ep);
                                }
                            }
                        } else {
                            for w in all_words_for_anime.get() {
                                if let Some(ep) = w.episode_number {
                                    eps.insert(ep);
                                }
                            }
                        }
                        eps.into_iter().collect::<Vec<_>>()
                    });

                    let filtered_words = Memo::new(move |_| {
                        let query = mined_search.get().trim().to_lowercase();
                        let ep_f = mined_ep_filter.get();
                        let sort_mode = mined_sort.get();
                        let mut list = all_words_for_anime
                            .get()
                            .into_iter()
                            .filter(|w| {
                                if !ep_f.is_empty() {
                                    let matches_ep = w
                                        .episode_number
                                        .is_some_and(|e| e.to_string() == ep_f);
                                    if !matches_ep {
                                        return false;
                                    }
                                }
                                if !query.is_empty() {
                                    let hay_word = w.word.to_lowercase().contains(&query);
                                    let hay_reading = w
                                        .reading
                                        .as_deref()
                                        .is_some_and(|r| r.to_lowercase().contains(&query));
                                    let hay_sentence = w.sentence.to_lowercase().contains(&query);
                                    return hay_word || hay_reading || hay_sentence;
                                }
                                true
                            })
                            .collect::<Vec<_>>();

                        match sort_mode.as_str() {
                            "oldest" => list.sort_by_key(|w| w.id),
                            "episode" => list.sort_by_key(|w| {
                                (w.episode_number.unwrap_or(u32::MAX), w.file_id, w.timestamp_ms)
                            }),
                            "alpha" => list.sort_by(|a, b| a.word.cmp(&b.word)),
                            _ => list.sort_by(|a, b| b.id.cmp(&a.id)),
                        }
                        list
                    });

                    let filtered_bookmarks = Memo::new(move |_| {
                        let query = mined_search.get().trim().to_lowercase();
                        let ep_f = mined_ep_filter.get();
                        let sort_mode = mined_sort.get();
                        let mut list = all_bookmarks_for_anime
                            .get()
                            .into_iter()
                            .filter(|b| {
                                if !ep_f.is_empty() {
                                    let matches_ep = b
                                        .episode_number
                                        .is_some_and(|e| e.to_string() == ep_f);
                                    if !matches_ep {
                                        return false;
                                    }
                                }
                                if !query.is_empty() {
                                    let hay_sent = b.sentence.to_lowercase().contains(&query);
                                    let hay_sec = b
                                        .secondary_text
                                        .as_deref()
                                        .is_some_and(|t| t.to_lowercase().contains(&query));
                                    return hay_sent || hay_sec;
                                }
                                true
                            })
                            .collect::<Vec<_>>();

                        match sort_mode.as_str() {
                            "oldest" => list.sort_by_key(|b| b.id),
                            "episode" => list.sort_by_key(|b| {
                                (b.episode_number.unwrap_or(u32::MAX), b.file_id, b.start_ms)
                            }),
                            "alpha" => list.sort_by(|a, b| a.sentence.cmp(&b.sentence)),
                            _ => list.sort_by(|a, b| b.id.cmp(&a.id)),
                        }
                        list
                    });

                    view! {
                        <div
                            class="modal-backdrop"
                            on:click=move |_| active_vocab_modal.set(None)
                        >
                            <div
                                class="modal-card card mined-modal-card"
                                role="dialog"
                                aria-modal="true"
                                on:click=move |ev| ev.stop_propagation()
                            >
                                <div class="section-header">
                                    <div class="modal-header">
                                        <Show
                                            when=move || show_bookmarks_tab.get()
                                            fallback=move || view! { <IconBookOpen size=18 /> }
                                        >
                                            <IconBookmark size=18 filled=Signal::derive(|| true) />
                                        </Show>
                                        <h3>{modal_title.clone()}</h3>
                                    </div>
                                    <div class="tab-strip">
                                        <button
                                            type="button"
                                            class=move || if !show_bookmarks_tab.get() { "btn btn-primary btn-sm" } else { "btn btn-ghost btn-sm" }
                                            on:click=move |_| {
                                                mined_ep_filter.set(String::new());
                                                show_bookmarks_tab.set(false);
                                            }
                                        >
                                            {move || format!("Mined Words ({})", all_words_for_anime.get().len())}
                                        </button>
                                        <button
                                            type="button"
                                            class=move || if show_bookmarks_tab.get() { "btn btn-primary btn-sm" } else { "btn btn-ghost btn-sm" }
                                            on:click=move |_| {
                                                mined_ep_filter.set(String::new());
                                                show_bookmarks_tab.set(true);
                                            }
                                        >
                                            {move || format!("Bookmarks ({})", all_bookmarks_for_anime.get().len())}
                                        </button>
                                        <button
                                            type="button"
                                            class="btn btn-ghost btn-sm"
                                            on:click=move |_| active_vocab_modal.set(None)
                                        >
                                            "Close"
                                        </button>
                                    </div>
                                </div>

                                <Show when=move || {
                                    if show_bookmarks_tab.get() {
                                        !all_bookmarks_for_anime.get().is_empty()
                                    } else {
                                        !all_words_for_anime.get().is_empty()
                                    }
                                }>
                                    <div class="mined-toolbar">
                                        <input
                                            type="text"
                                            class="input input-sm mined-search-input"
                                            placeholder=move || {
                                                if show_bookmarks_tab.get() {
                                                    "Filter bookmarked sentence or translation…"
                                                } else {
                                                    "Filter word, reading, or sentence…"
                                                }
                                            }
                                            prop:value=move || mined_search.get()
                                            on:input=move |ev| mined_search.set(event_target_value(&ev))
                                        />
                                        <select
                                            class="select select-sm"
                                            prop:value=move || mined_ep_filter.get()
                                            on:change=move |ev| mined_ep_filter.set(event_target_value(&ev))
                                        >
                                            <option value="">"All Episodes"</option>
                                            {move || {
                                                episode_options
                                                    .get()
                                                    .into_iter()
                                                    .map(|ep| view! {
                                                        <option value={ep.to_string()}>{format!("Episode {ep}")}</option>
                                                    })
                                                    .collect_view()
                                            }}
                                        </select>
                                        <select
                                            class="select select-sm"
                                            prop:value=move || mined_sort.get()
                                            on:change=move |ev| mined_sort.set(event_target_value(&ev))
                                        >
                                            <option value="newest">"Newest First"</option>
                                            <option value="oldest">"Oldest First"</option>
                                            <option value="episode">"Episode & Time"</option>
                                            <option value="alpha">"Text (A-Z)"</option>
                                        </select>
                                    </div>
                                </Show>

                                <Show
                                    when=move || !show_bookmarks_tab.get()
                                    fallback=move || view! {
                                        <Show
                                            when=move || !filtered_bookmarks.get().is_empty()
                                            fallback=move || view! {
                                                <p class="text-sub">
                                                    {move || {
                                                        if all_bookmarks_for_anime.get().is_empty() {
                                                            "No cues bookmarked for this anime yet. Use Bookmark Cue while watching to save a line."
                                                        } else {
                                                            "No bookmarked cues match your current filter."
                                                        }
                                                    }}
                                                </p>
                                            }
                                        >
                                            <div class="mined-words-list">
                                                <For
                                                    each=move || filtered_bookmarks.get()
                                                    key=|b| b.id
                                                    children=move |item| {
                                                        let bid = item.id;
                                                        let play_hash = item.info_hash.clone();
                                                        let play_anime_key = item.anime_key.clone();
                                                        let play_fid = item.file_id;
                                                        let play_ts_ms = item.start_ms;
                                                        let play_title = modal_title_sv.get_value();
                                                        let ep_tag = item
                                                            .episode_number
                                                            .map(|ep| format!("Ep {ep}"))
                                                            .unwrap_or_else(|| "Episode".to_string());
                                                        let ts = format_duration_sec(item.start_ms as f64 / 1000.0);
                                                        view! {
                                                            <div class="mined-word-item">
                                                                <div class="mined-word-top">
                                                                    <div class="mined-word-badges">
                                                                        <span class="badge badge-accent">{ep_tag}</span>
                                                                        <span class="badge badge-surface">{ts}</span>
                                                                    </div>
                                                                    <div class="mined-word-actions">
                                                                        <button
                                                                            type="button"
                                                                            class="btn btn-primary btn-sm"
                                                                            title="Open player at this cue's timestamp"
                                                                            on:click=move |_| {
                                                                                let hash_lower = play_hash.to_lowercase();
                                                                                let magnet = sessions
                                                                                    .get_untracked()
                                                                                    .iter()
                                                                                    .find(|s| s.info_hash == play_hash && !s.magnet_or_url.trim().is_empty())
                                                                                    .map(|s| s.magnet_or_url.clone())
                                                                                    .or_else(|| {
                                                                                        favourites
                                                                                            .get_untracked()
                                                                                            .iter()
                                                                                            .find(|f| {
                                                                                                !f.magnet_or_url.trim().is_empty()
                                                                                                    && (f.magnet_or_url.to_lowercase().contains(&hash_lower)
                                                                                                        || f.anime_key == play_anime_key)
                                                                                            })
                                                                                            .map(|f| f.magnet_or_url.clone())
                                                                                    })
                                                                                    .unwrap_or_else(|| format!("magnet:?xt=urn:btih:{play_hash}"));
                                                                                active_vocab_modal.set(None);
                                                                                launch_stream(
                                                                                    StartStreamRequest {
                                                                                        magnet_or_url: magnet,
                                                                                        title: Some(play_title.clone()),
                                                                                        tracker_id: None,
                                                                                        page_url: None,
                                                                                        preferred_file_id: Some(play_fid),
                                                                                    },
                                                                                    format!("bm-{bid}"),
                                                                                    Some(play_ts_ms as f64 / 1000.0),
                                                                                    None,
                                                                                    0,
                                                                                    None,
                                                                                    0,
                                                                                );
                                                                            }
                                                                        >
                                                                            <IconPlay size=12 />
                                                                            <span>"Play"</span>
                                                                        </button>
                                                                        <button
                                                                            type="button"
                                                                            class="btn btn-ghost btn-sm"
                                                                            title="Remove bookmark"
                                                                            on:click=move |_| {
                                                                                leptos::task::spawn_local(async move {
                                                                                    if api::delete_bookmark(bid).await.is_ok() {
                                                                                        bookmarks.try_update(|list| {
                                                                                            list.retain(|b| b.id != bid);
                                                                                        });
                                                                                    }
                                                                                });
                                                                            }
                                                                        >
                                                                            <IconTrash2 size=13 />
                                                                        </button>
                                                                    </div>
                                                                </div>
                                                                <div class="mined-word-head">
                                                                    <strong>{item.sentence.clone()}</strong>
                                                                </div>
                                                                {item.secondary_text.clone().filter(|t| !t.trim().is_empty()).map(|sec| view! {
                                                                    <div class="mined-word-sentence">{sec}</div>
                                                                })}
                                                            </div>
                                                        }
                                                    }
                                                />
                                            </div>
                                        </Show>
                                    }
                                >
                                    <Show
                                        when=move || !filtered_words.get().is_empty()
                                        fallback=move || view! {
                                            <p class="text-sub">
                                                {move || {
                                                    if all_words_for_anime.get().is_empty() {
                                                        "No words mined for this anime yet. Hover over subtitles while watching and add cards with Yomitan or use Update Anki."
                                                    } else {
                                                        "No mined words match your current filter."
                                                    }
                                                }}
                                            </p>
                                        }
                                    >
                                        <div class="mined-words-list">
                                            <For
                                                each=move || filtered_words.get()
                                                key=|w| w.id
                                                children=move |item| {
                                                    let wid = item.id;
                                                    let play_hash = item.info_hash.clone();
                                                    let play_anime_key = item.anime_key.clone();
                                                    let play_fid = item.file_id;
                                                    let play_ts_ms = item.timestamp_ms;
                                                    let play_title = modal_title_sv.get_value();
                                                    let ep_tag = item
                                                        .episode_number
                                                        .map(|ep| format!("Ep {ep}"))
                                                        .unwrap_or_else(|| "Episode".to_string());
                                                    let ts = format_duration_sec(item.timestamp_ms as f64 / 1000.0);
                                                    view! {
                                                        <div class="mined-word-item">
                                                            <div class="mined-word-top">
                                                                <div class="mined-word-badges">
                                                                    <span class="badge badge-accent">{ep_tag}</span>
                                                                    <span class="badge badge-surface">{ts}</span>
                                                                </div>
                                                                <div class="mined-word-actions">
                                                                    <button
                                                                        type="button"
                                                                        class="btn btn-primary btn-sm"
                                                                        title="Open player at this word's exact timestamp"
                                                                        on:click=move |_| {
                                                                            let hash_lower = play_hash.to_lowercase();
                                                                            let magnet = sessions
                                                                                .get_untracked()
                                                                                .iter()
                                                                                .find(|s| s.info_hash == play_hash && !s.magnet_or_url.trim().is_empty())
                                                                                .map(|s| s.magnet_or_url.clone())
                                                                                .or_else(|| {
                                                                                    favourites
                                                                                        .get_untracked()
                                                                                        .iter()
                                                                                        .find(|f| {
                                                                                            !f.magnet_or_url.trim().is_empty()
                                                                                                && (f.magnet_or_url.to_lowercase().contains(&hash_lower)
                                                                                                    || f.anime_key == play_anime_key)
                                                                                        })
                                                                                        .map(|f| f.magnet_or_url.clone())
                                                                                })
                                                                                .unwrap_or_else(|| format!("magnet:?xt=urn:btih:{play_hash}"));
                                                                            active_vocab_modal.set(None);
                                                                            launch_stream(
                                                                                StartStreamRequest {
                                                                                    magnet_or_url: magnet,
                                                                                    title: Some(play_title.clone()),
                                                                                    tracker_id: None,
                                                                                    page_url: None,
                                                                                    preferred_file_id: Some(play_fid),
                                                                                },
                                                                                format!("mined-{wid}"),
                                                                                Some(play_ts_ms as f64 / 1000.0),
                                                                                None,
                                                                                0,
                                                                                None,
                                                                                0,
                                                                            );
                                                                        }
                                                                    >
                                                                        <IconPlay size=12 />
                                                                        <span>"Play"</span>
                                                                    </button>
                                                                    <button
                                                                        type="button"
                                                                        class="btn btn-ghost btn-sm"
                                                                        title="Remove word from list"
                                                                        on:click=move |_| {
                                                                            leptos::task::spawn_local(async move {
                                                                                if api::delete_mined_word(wid).await.is_ok() {
                                                                                    mined_words.try_update(|list| {
                                                                                        list.retain(|w| w.id != wid);
                                                                                    });
                                                                                }
                                                                            });
                                                                        }
                                                                    >
                                                                        <IconTrash2 size=13 />
                                                                    </button>
                                                                </div>
                                                            </div>
                                                            <div class="mined-word-head">
                                                                <strong>{item.word.clone()}</strong>
                                                                {item.reading.clone().map(|r| view! {
                                                                    <span class="mined-word-reading">{format!(" ({r})")}</span>
                                                                })}
                                                            </div>
                                                            {(!item.sentence.trim().is_empty()).then(|| view! {
                                                                <div class="mined-word-sentence">{item.sentence.clone()}</div>
                                                            })}
                                                        </div>
                                                    }
                                                }
                                            />
                                        </div>
                                    </Show>
                                </Show>
                            </div>
                        </div>
                    }
                })
            }}

            {move || {
                pin_modal_room.get().map(|room| {
                    let room_id = room.room_id.clone();
                    let room_title = room
                        .anime_title
                        .clone()
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| clean_anime_title(&room.torrent_title));
                    let on_submit_pin = move |ev: leptos::ev::SubmitEvent| {
                        ev.prevent_default();
                        let code = pin_input.get_untracked().trim().to_ascii_uppercase();
                        if code.len() != 6 {
                            pin_error.set(Some("Enter the 6-character PIN code.".to_string()));
                            return;
                        }
                        join_watch_together(room_id.clone(), Some(code), true);
                    };
                    view! {
                        <div class="modal-backdrop" on:click=move |_| pin_modal_room.set(None)>
                            <div
                                class="modal-card card"
                                role="dialog"
                                aria-modal="true"
                                aria-labelledby="wt-pin-title"
                                on:click=move |ev| ev.stop_propagation()
                            >
                                <div class="modal-header">
                                    <IconLock size=18 />
                                    <h3 id="wt-pin-title">"Enter 6-Character Watch Together PIN"</h3>
                                </div>
                                <p class="page-subtitle">
                                    {format!("{} requested a 6-character PIN to watch \"{}\" together.", room.host_name, room_title)}
                                </p>
                                <form class="pin-modal-form" on:submit=on_submit_pin>
                                    <input
                                        class="input pin-code-input"
                                        type="text"
                                        maxlength="6"
                                        placeholder="6-character PIN"
                                        autofocus=true
                                        prop:value=move || pin_input.get()
                                        on:input=move |ev| {
                                            pin_error.set(None);
                                            pin_input.set(event_target_value(&ev).to_ascii_uppercase());
                                        }
                                    />
                                    <Show when=move || pin_error.get().is_some()>
                                        <div class="alert alert-danger">
                                            {move || pin_error.get().unwrap_or_default()}
                                        </div>
                                    </Show>
                                    <div class="modal-actions">
                                        <button
                                            type="button"
                                            class="btn btn-ghost"
                                            disabled=move || pin_busy.get()
                                            on:click=move |_| pin_modal_room.set(None)
                                        >
                                            "Cancel"
                                        </button>
                                        <button
                                            type="submit"
                                            class="btn btn-primary"
                                            disabled=move || pin_busy.get()
                                        >
                                            <IconUsers size=15 />
                                            <span>{move || if pin_busy.get() { "Verifying..." } else { "Join Watch Together" }}</span>
                                        </button>
                                    </div>
                                </form>
                            </div>
                        </div>
                    }
                })
            }}
        </div>
    }
}
