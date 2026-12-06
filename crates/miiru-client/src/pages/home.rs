use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use aikyatchi::{
    Badge, Button, ButtonSize, ButtonType, ButtonVariant, EmptyState, Field, LoadingSpinner,
    Notice, PickerItem, ProgressBar, ProgressOptions, Section, SegmentedPicker, Slider,
    SliderOptions, Table, TableDensity, TableHeader, TableOptions, Tone,
};
use leptos::{html, prelude::*};
use miiru_shared::{
    ActiveStreamInfo, AppSettings, WatchTogetherRoomSummary, BookmarkedCueRecord, FavouriteRecord,
    JoinWatchTogetherRoomRequest, MinedWordRecord, StartStreamRequest, TorrentSearchResult,
    UpsertFavouriteRequest, WatchSessionRecord, clean_anime_title,
    episode::{EpisodeRelease, EpisodeSubtitles, OfflineEpisode},
    format_bytes, normalize_anime_group_key, parse_episode_number,
    subtitles::SubtitleTrack,
};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::{
    api,
    icons::{
        IconBookOpen, IconBookmark, IconFilter, IconFolder, IconHeart, IconLock, IconPlay,
        IconRefreshCw, IconSearch, IconTrash2, IconUsers,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeViewMode {
    Search,
    Library,
}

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

fn counts_by_title<'a>(keys: impl Iterator<Item = &'a str>) -> HashMap<String, usize> {
    let mut counts = HashMap::<String, usize>::new();
    for key in keys {
        if let Some(count) = counts.get_mut(key) {
            *count += 1;
        } else {
            counts.insert(key.to_owned(), 1);
        }
    }
    counts
}

fn recent_session(updated_at: &str, now_minute: i64) -> bool {
    let timestamp = chrono::NaiveDateTime::parse_from_str(updated_at, "%Y-%m-%d %H:%M:%S%.f")
        .map(|date| date.and_utc().timestamp())
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(updated_at).map(|date| date.timestamp()));
    timestamp.is_ok_and(|seconds| seconds >= (now_minute - 14 * 24 * 60) * 60)
}

#[component]
pub fn HomePage(
    #[prop(into)] view_mode: Signal<HomeViewMode>,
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
    let open_source = RwSignal::new(false);
    let direct_magnet = RwSignal::new(String::new());
    let results = RwSignal::new(Vec::<TorrentSearchResult>::new());
    let warnings = RwSignal::new(Vec::<String>::new());
    let searching = RwSignal::new(false);
    let launching_id = RwSignal::new(Option::<String>::None);
    let search_error = RwSignal::new(Option::<String>::None);
    let library_error = RwSignal::new(Option::<String>::None);
    let has_searched = RwSignal::new(false);
    let active_vocab_modal = RwSignal::new(Option::<(String, String, bool)>::None);

    let releases = RwSignal::new(BTreeMap::<String, EpisodeRelease>::new());
    let readiness_map = RwSignal::new(
        BTreeMap::<(String, usize), miiru_shared::EpisodeReadiness>::new(),
    );
    let mined_pitch_map = RwSignal::new(
        BTreeMap::<String, miiru_shared::pitch::PitchEntry>::new(),
    );
    let downloads = RwSignal::new(Vec::<OfflineEpisode>::new());
    let watch_together_rooms = RwSignal::new(Vec::<WatchTogetherRoomSummary>::new());
    let local_video_input_ref = NodeRef::<html::Input>::new();
    let pin_modal_room = RwSignal::new(Option::<WatchTogetherRoomSummary>::None);
    let pin_input = RwSignal::new(String::new());
    let pin_error = RwSignal::new(Option::<String>::None);
    let pin_busy = RwSignal::new(false);

    let current_minute = || (js_sys::Date::now() / 60_000.0) as i64;
    let shelf_minute = RwSignal::new(current_minute());
    let favourite_keys = Memo::new(move |_| favourites.with(|items| {
        items.iter().map(|item| item.anime_key.clone()).collect::<HashSet<_>>()
    }));
    let mined_counts = Memo::new(move |_| mined_words.with(|items| {
        counts_by_title(items.iter().map(|word| word.anime_key.as_str()))
    }));
    let bookmark_counts = Memo::new(move |_| bookmarks.with(|items| {
        counts_by_title(items.iter().map(|bookmark| bookmark.anime_key.as_str()))
    }));
    let favourite_query = RwSignal::new(String::new());

    Effect::new(move |_| {
        if active_vocab_modal.with(Option::is_none)
            || !settings.with(|s| s.subtitles.show_pitch_accent)
        {
            return;
        }
        let words: Vec<String> = mined_words.with(|items| {
            items
                .iter()
                .map(|w| w.word.clone())
                .filter(|w| !mined_pitch_map.with_untracked(|m| m.contains_key(w)))
                .take(128)
                .collect()
        });
        if words.is_empty() {
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(found) = api::lookup_pitch_accents(words).await {
                mined_pitch_map.try_update(|m| m.extend(found));
            }
        });
    });

    Effect::new(move |_| {
        if !is_active.get() {
            return;
        }
        let configured_watch_together = settings.with(|s| s.watch_together_configured());
        let refresh = move || {
            let minute = current_minute();
            if minute != shelf_minute.get_untracked() { shelf_minute.set(minute); }
            leptos::task::spawn_local(async move {
                if let Ok(list) = api::get_json("/api/downloads").await {
                    downloads.try_set(list);
                }
                if let Ok(list) = api::get_json("/api/releases").await {
                    releases.try_set(list);
                }
                if configured_watch_together {
                    if let Ok(rooms) = api::fetch_watch_together_rooms().await {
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

    // Fetch SQLite-cached episode readiness on Library activation or session changes (not every 5s).
    Effect::new(move |_| {
        if !is_active.get() {
            return;
        }
        let show_difficulty = settings.with(|s| s.ui.show_episode_difficulty);
        let _session_count = sessions.with(Vec::len);
        let _mined_count = mined_words.with(Vec::len);
        if !show_difficulty {
            readiness_map.set(BTreeMap::new());
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(items) = api::fetch_episode_readiness().await {
                let map = items
                    .into_iter()
                    .map(|r| ((r.info_hash.clone(), r.file_id), r))
                    .collect();
                readiness_map.try_set(map);
            }
        });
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
                    let name = if resolution.is_empty() && terms.is_empty() {
                        String::new()
                    } else {
                        item.title.to_lowercase()
                    };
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

    let has_active_filters = Signal::derive(move || {
        selected_tracker.get() != "all"
            || !filter_resolution.get().is_empty()
            || !filter_tags.get().trim().is_empty()
            || filter_size.get() < 100
            || filter_seeds.get() > 0
    });

    // Deduplicate recent sessions by title group, keeping the most recently watched episode.
    let grouped_sessions = Memo::new(move |_| {
        if !is_active.get() {
            return Vec::new();
        }
        let raw = sessions.get();
        let mut seen_hashes = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut grouped = Vec::new();
        let now = shelf_minute.get();
        for rec in raw.into_iter().filter(|rec| recent_session(&rec.updated_at, now)) {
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
            search_error.set(Some("Enter a search query or magnet link to search.".to_string()));
            return;
        }
        let tracker = selected_tracker.get();
        searching.set(true);
        search_error.set(None);
        has_searched.set(true);

        leptos::task::spawn_local(async move {
            match api::search_torrents(&q, Some(&tracker)).await {
                Ok(resp) => {
                    results.try_set(resp.results);
                    warnings.try_set(resp.warnings);
                }
                Err(e) => {
                    search_error.try_set(Some(e));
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
        let active_err = if view_mode.get_untracked() == HomeViewMode::Library {
            library_error
        } else {
            search_error
        };
        launching_id.set(Some(key));
        active_err.set(None);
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
                    active_err.try_set(Some(format!("Failed to start stream: {e}")));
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
            search_error.set(Some(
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
        search_error.set(None);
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
                    search_error.try_set(Some(format!("Failed opening local video file: {e}")));
                }
            }
        });
        target.set_value("");
    };

    let join_watch_together = move |room_id: String, pin_code: Option<String>, from_modal: bool| {
        let cfg = settings.get_untracked().watch_together;
        let active_err = if view_mode.get_untracked() == HomeViewMode::Library {
            library_error
        } else {
            search_error
        };
        if from_modal {
            pin_busy.try_set(true);
            pin_error.try_set(None);
        } else {
            launching_id.try_set(Some(format!("wt-{room_id}")));
            active_err.try_set(None);
        }
        let effective_cid = api::effective_watch_together_client_id(&cfg.client_id);
        let req = JoinWatchTogetherRoomRequest {
            client_id: effective_cid,
            display_name: cfg.display_name,
            pin_code,
        };
        leptos::task::spawn_local(async move {
            match api::join_watch_together_room(&room_id, &req).await {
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
                                active_err.try_set(Some(msg));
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
                        active_err.try_set(Some(format!("Could not join Watch Together room: {e}")));
                    }
                }
            }
        });
    };

    let refresh_library_action = Callback::new(move |_| {
        let configured_watch_together = settings.with_untracked(|s| s.watch_together_configured());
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
            if let Ok(list) = api::get_json("/api/downloads").await {
                downloads.try_set(list);
            }
            if let Ok(list) = api::get_json("/api/releases").await {
                releases.try_set(list);
            }
            if configured_watch_together {
                if let Ok(rooms) = api::fetch_watch_together_rooms().await {
                    watch_together_rooms.try_set(rooms);
                }
            }
        });
    });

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

    let progress_opts = ProgressOptions {
        max: 100.0,
        animate: false,
        show_label: false,
        show_percentage: false,
        ..Default::default()
    };

    fn home_table_opts() -> TableOptions {
        TableOptions {
            header: TableHeader::Tinted,
            density: TableDensity::Compact,
            striped: true,
            hover_rows: true,
            framed: true,
            ..Default::default()
        }
    }

    let render_session_and_rooms_section = {
        let progress_opts = progress_opts;
        move |compact_only: bool| {
            view! {
                <Section class="miiru-shelf">
                    <div class="miiru-section-toolbar">
                        <h2>"Continue watching"</h2>
                        <Button
                            variant=ButtonVariant::Secondary
                            size=ButtonSize::Small
                            on_press=refresh_library_action
                        >
                            <IconRefreshCw size=14 />
                            <span>"Refresh"</span>
                        </Button>
                    </div>

                    <aikyatchi::MediaShelf card_rem=22 max_rem=38>
                        <For
                            each=move || watch_together_rooms.get()
                            key=|room| format!("wt-{}-{}", room.room_id, room.updated_ms)
                            children=move |room| {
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
                                    .unwrap_or_else(|| "Episode".to_string());
                                let room_pos = format_duration_sec(room.position_sec);
                                let room_dur = if room.duration_sec > 0.0 {
                                    format_duration_sec(room.duration_sec)
                                } else {
                                    "--:--".to_string()
                                };

                                view! {
                                    <article class="miiru-media-card">
                                        {match room.cover_url.clone() {
                                            Some(url) if !url.is_empty() => view! {
                                                <img class="miiru-media-thumb" src=url alt="" />
                                            }.into_any(),
                                            _ => view! {
                                                <div class="miiru-media-thumb miiru-media-thumb-empty">
                                                    <IconUsers size=20 />
                                                </div>
                                            }.into_any(),
                                        }}
                                        <div class="miiru-media-body">
                                            <div class="ak-cluster">
                                                <Badge tone=Tone::Info>{ep_label}</Badge>
                                                <Badge tone=Tone::Success>"Watching together"</Badge>
                                                {room.has_pin.then(|| view! {
                                                    <Badge tone=Tone::Warning>
                                                        <IconLock size=12 />
                                                        " PIN"
                                                    </Badge>
                                                })}
                                                <Badge tone=Tone::Neutral>
                                                    {if room.is_playing { "Playing" } else { "Paused" }}
                                                </Badge>
                                            </div>
                                            <strong class="miiru-media-title">{display_title}</strong>
                                            <span class="miiru-media-sub">
                                                {format!("Host: {} · {} viewer(s) · {} / {}", room.host_name, room.participant_count.max(1), room_pos, room_dur)}
                                            </span>
                                            <ProgressBar
                                                label="Room progress"
                                                value=Signal::derive(move || pct)
                                                options=progress_opts
                                            />
                                            <div class="miiru-media-actions">
                                                <Button
                                                    variant=ButtonVariant::Primary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || launching_id.get().as_ref() == Some(&room_id_cmp))
                                                    on_press=Callback::new(move |_| {
                                                        let chosen = room_for_btn.clone();
                                                        if chosen.has_pin {
                                                            pin_input.set(String::new());
                                                            pin_error.set(None);
                                                            pin_modal_room.set(Some(chosen));
                                                        } else {
                                                            join_watch_together(chosen.room_id, None, false);
                                                        }
                                                    })
                                                >
                                                    <IconUsers size=14 />
                                                    <span>"Join room"</span>
                                                </Button>
                                            </div>
                                        </div>
                                    </article>
                                }
                            }
                        />

                        <For
                            each=move || {
                                let list = grouped_sessions.get();
                                if compact_only {
                                    list.into_iter().take(4).collect()
                                } else {
                                    list
                                }
                            }
                            key=|s| format!("{}-{}-{}", s.id, s.updated_at, s.cover_url.as_deref().unwrap_or(""))
                            children=move |s| {
                                let release_key = normalize_anime_group_key(&s.torrent_title);
                                let pct = if s.duration_sec > 0.0 {
                                    ((s.position_sec / s.duration_sec) * 100.0).clamp(0.0, 100.0)
                                } else {
                                    0.0
                                };
                                let session_key = format!("resume-{}", s.id);
                                let session_key_cmp = session_key.clone();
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
                                let display_title = s
                                    .anime_title
                                    .clone()
                                    .filter(|t| !t.trim().is_empty())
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
                                    favourite_keys.with(|keys| keys.contains(&fav_key))
                                });
                                let ep_label = parse_episode_number(&s.file_name)
                                    .map(|ep| format!("Episode {ep}"))
                                    .unwrap_or_else(|| "Recent episode".to_string());
                                let status_label = if s.is_playing { "Playing" } else { "Paused" };
                                let readiness_key = (s.info_hash.clone(), s.file_id);
                                let pos_text = format_duration_sec(s.position_sec);
                                let dur_text = if s.duration_sec > 0.0 {
                                    format_duration_sec(s.duration_sec)
                                } else {
                                    "--:--".to_string()
                                };

                                view! {
                                    <article class="miiru-media-card">
                                        {match cover_url {
                                            Some(url) if !url.is_empty() => view! {
                                                <img class="miiru-media-thumb" src=url alt="" />
                                            }.into_any(),
                                            _ => view! {
                                                <div class="miiru-media-thumb miiru-media-thumb-empty">
                                                    <IconPlay size=20 />
                                                </div>
                                            }.into_any(),
                                        }}
                                        <div class="miiru-media-body">
                                            <div class="ak-cluster">
                                                <Badge tone=Tone::Info>{ep_label}</Badge>
                                                <Badge tone=if s.is_playing { Tone::Success } else { Tone::Neutral }>
                                                    {status_label}
                                                </Badge>
                                                {move || releases.with(|items| items.get(&release_key).copied()).map(|release| view! {
                                                    <Badge tone=Tone::Warning>
                                                        {format!("Ep {} aired", release.episode)}
                                                    </Badge>
                                                })}
                                            </div>
                                            <strong class="miiru-media-title">{display_title}</strong>
                                            <span class="miiru-media-sub" title=s.file_name.clone()>
                                                {format!("{pos_text} / {dur_text}")}
                                            </span>
                                            {move || {
                                                if !settings.with(|s| s.ui.show_episode_difficulty) {
                                                    return None;
                                                }
                                                let r = readiness_map.with(|m| m.get(&readiness_key).cloned())?;
                                                if r.total_words == 0 && r.learning_grammar_count == 0 {
                                                    return None;
                                                }
                                                let text = if r.learning_grammar_count > 0 {
                                                    format!("{}% known · {} learning grammar", r.known_pct, r.learning_grammar_count)
                                                } else {
                                                    format!("{}% known", r.known_pct)
                                                };
                                                Some(view! {
                                                    <span class="miiru-media-readiness">{text}</span>
                                                })
                                            }}
                                            <ProgressBar
                                                label="Playback progress"
                                                value=Signal::derive(move || pct)
                                                options=progress_opts
                                            />
                                            <div class="miiru-media-actions">
                                                <Button
                                                    variant=ButtonVariant::Primary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || launching_id.get().as_ref() == Some(&session_key_cmp))
                                                    on_press=Callback::new(move |_| {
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
                                                            sec_sub_track.clone(),
                                                            sec_sub_offset,
                                                        );
                                                    })
                                                >
                                                    <IconPlay size=13 />
                                                    <span>"Resume"</span>
                                                </Button>
                                                <Button
                                                    variant=ButtonVariant::Secondary
                                                    size=ButtonSize::Small
                                                    accessible_label="View mined words"
                                                    on_press=Callback::new(move |_| {
                                                        active_vocab_modal.set(Some((
                                                            mined_key_click.clone(),
                                                            mined_title_click.clone(),
                                                            false,
                                                        )));
                                                    })
                                                >
                                                    <IconBookOpen size=13 />
                                                    <span>{move || {
                                                        let mk = &mined_key;
                                                        mined_counts.with(|counts| counts.get(mk).copied().unwrap_or(0))
                                                    }}</span>
                                                </Button>
                                                <Button
                                                    variant=ButtonVariant::Secondary
                                                    size=ButtonSize::Small
                                                    accessible_label="View bookmarked cues"
                                                    on_press=Callback::new(move |_| {
                                                        active_vocab_modal.set(Some((
                                                            bm_key_click.clone(),
                                                            bm_title_click.clone(),
                                                            true,
                                                        )));
                                                    })
                                                >
                                                    <IconBookmark size=13 filled=Signal::derive(|| true) />
                                                    <span>{move || {
                                                        let bk = &bm_key;
                                                        bookmark_counts.with(|counts| counts.get(bk).copied().unwrap_or(0))
                                                    }}</span>
                                                </Button>
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    pressed=is_fav
                                                    accessible_label="Toggle favourite"
                                                    on_press=Callback::new(move |_| toggle_favourite(fav_req.clone()))
                                                >
                                                    <IconHeart size=14 filled=is_fav />
                                                </Button>
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    accessible_label="Remove from currently watching"
                                                    on_press=Callback::new(move |_| {
                                                        let del_hash = resume_hash.clone();
                                                        leptos::task::spawn_local(async move {
                                                            if api::delete_watch_session(sid).await.is_ok() {
                                                                sessions.try_update(|list| {
                                                                    list.retain(|x| x.id != sid && x.info_hash != del_hash);
                                                                });
                                                            }
                                                        });
                                                    })
                                                >
                                                    <IconTrash2 size=14 />
                                                </Button>
                                            </div>
                                        </div>
                                    </article>
                                }
                            }
                        />
                    </aikyatchi::MediaShelf>
                </Section>
            }
        }
    };

    let library_empty = Signal::derive(move || {
        downloads.with(Vec::is_empty)
            && grouped_sessions.with(Vec::is_empty)
            && watch_together_rooms.with(Vec::is_empty)
            && favourites.with(Vec::is_empty)
    });

    view! {
        <div class="miiru-page ak-stack">
            <Show when=move || view_mode.get() == HomeViewMode::Search>
                <div class="ak-stack">
                    <Section class="miiru-search-surface">
                        <div class="ak-stack">
                            <div class="miiru-source-toolbar">
                                <SegmentedPicker name="source-mode" label="Media source" size=ButtonSize::Small
                                    items=vec![PickerItem::new("titles", "Find titles"), PickerItem::new("link", "Open link or path")]
                                    selected=Signal::derive(move || if open_source.get() { "link".to_owned() } else { "titles".to_owned() })
                                    on_change=Callback::new(move |value: String| { open_source.set(value == "link"); search_error.set(None); })
                                />
                                <input
                                    node_ref=local_video_input_ref
                                    type="file"
                                    accept="video/*,.mkv,.mp4,.webm,.avi,.m4v,.mov,.ts"
                                    style="display: none;"
                                    on:change=on_pick_local_video
                                />
                                <Button
                                    variant=ButtonVariant::Ghost
                                    size=ButtonSize::Small
                                    disabled=Signal::derive(move || launching_id.get().as_deref() == Some("local-upload"))
                                    on_press=Callback::new(move |_| {
                                        if let Some(inp) = local_video_input_ref.get_untracked() {
                                            inp.click();
                                        }
                                    })
                                >
                                    <IconFolder size=15 />
                                    <span>{move || {
                                        if launching_id.get().as_deref() == Some("local-upload") {
                                            "Loading..."
                                        } else {
                                            "Local file"
                                        }
                                    }}</span>
                                </Button>
                            </div>
                            <form class="miiru-search-row" hidden=move || open_source.get() on:submit=on_search_submit>
                                <input
                                    class="ak-input miiru-flex-1"
                                    type="search"
                                    aria-label="Search trackers or paste a media URL"
                                    placeholder="Title or magnet link"
                                    prop:value=move || query.get()
                                    on:input=move |ev| query.set(event_target_value(&ev))
                                />



                                <details
                                    class="miiru-filter-details"
                                    on:focusout=move |ev| {
                                        let Some(menu) = ev.target()
                                            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                            .and_then(|el| el.closest("details").ok().flatten())
                                        else {
                                            return;
                                        };
                                        let next = ev.related_target()
                                            .and_then(|t| t.dyn_into::<web_sys::Node>().ok());
                                        if !menu.contains(next.as_ref()) {
                                            let _ = menu.remove_attribute("open");
                                        }
                                    }
                                    on:keydown=move |ev| {
                                        if ev.key() == "Escape" {
                                            if let Some(menu) = ev.target()
                                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                                .and_then(|el| el.closest("details").ok().flatten())
                                            {
                                                let _ = menu.remove_attribute("open");
                                                if let Ok(Some(summary)) = menu.query_selector("summary") {
                                                    let _ = summary.unchecked_into::<web_sys::HtmlElement>().focus();
                                                }
                                            }
                                        }
                                    }
                                >
                                    <summary
                                        class="ak-button"
                                        data-variant="outline"
                                        data-size="md"
                                    >
                                        <IconFilter size=15 />
                                        <span>"Filters"</span>
                                        <Show when=move || has_active_filters.get()>
                                            <Badge tone=Tone::Info>"Active"</Badge>
                                        </Show>
                                    </summary>
                                    <div class="miiru-popover ak-stack">
                                        <Field label="Tracker">
                                            <select
                                                class="ak-input miiru-tracker-select"
                                                aria-label="Tracker source"
                                                prop:value=move || selected_tracker.get()
                                                on:change=move |ev| selected_tracker.set(event_target_value(&ev))
                                            >
                                                <option value="all">"All trackers"</option>
                                                <For
                                                    each=move || {
                                                        settings
                                                            .get()
                                                            .trackers
                                                            .into_iter()
                                                            .filter(|t| t.enabled)
                                                            .collect::<Vec<_>>()
                                                    }
                                                    key=|t| t.id.clone()
                                                    children=move |tracker| view! {
                                                        <option value=tracker.id>{tracker.name}</option>
                                                    }
                                                />
                                            </select>
                                        </Field>
                                        <Field label="Resolution">
                                            <select
                                                class="ak-input"
                                                prop:value=move || filter_resolution.get()
                                                on:change=move |ev| filter_resolution.set(event_target_value(&ev))
                                            >
                                                <option value="">"Any"</option>
                                                <option value="2160p">"2160p / 4K"</option>
                                                <option value="1080p">"1080p"</option>
                                                <option value="720p">"720p"</option>
                                                <option value="480p">"480p"</option>
                                            </select>
                                        </Field>
                                        <Field label="Tags or release groups">
                                            <input
                                                class="ak-input"
                                                type="text"
                                                placeholder="HEVC, Dual Audio"
                                                prop:value=move || filter_tags.get()
                                                on:input=move |ev| filter_tags.set(event_target_value(&ev))
                                            />
                                        </Field>
                                        <div class="ak-stack" style="gap: 4px;">
                                            <Slider
                                                label="Maximum file size (%)"
                                                value=Signal::derive(move || filter_size.get() as f64)
                                                options=SliderOptions {
                                                    min: 0.0,
                                                    max: 100.0,
                                                    step: Some(1.0),
                                                }
                                                disabled=Signal::derive(move || largest_result.get() == 0)
                                                on_input=Callback::new(move |val: f64| {
                                                    filter_size.set(val.round().clamp(0.0, 100.0) as u64);
                                                })
                                            />
                                            <small class="miiru-muted-note">
                                                {move || {
                                                    if largest_result.get() == 0 || filter_size.get() >= 100 {
                                                        "Limit: Any size".to_string()
                                                    } else {
                                                        format!("Up to {}", format_bytes(max_size.get()))
                                                    }
                                                }}
                                            </small>
                                        </div>
                                        <Field label="Minimum seeders">
                                            <input
                                                class="ak-input"
                                                type="number"
                                                min="0"
                                                prop:value=move || filter_seeds.get()
                                                on:input=move |ev| {
                                                    filter_seeds.set(event_target_value(&ev).parse().unwrap_or(0));
                                                }
                                            />
                                        </Field>
                                        <Button
                                            variant=ButtonVariant::Ghost
                                            size=ButtonSize::Small
                                            on_press=Callback::new(move |_| {
                                                selected_tracker.set("all".into());
                                                filter_resolution.set(String::new());
                                                filter_tags.set(String::new());
                                                filter_size.set(100);
                                                filter_seeds.set(0);
                                            })
                                        >
                                            "Clear filters"
                                        </Button>
                                    </div>
                                </details>

                                <Button
                                    kind=ButtonType::Submit
                                    variant=ButtonVariant::Primary
                                    disabled=Signal::derive(move || searching.get())
                                >
                                    <IconSearch size=15 />
                                    <span>{move || if searching.get() { "Searching..." } else { "Search" }}</span>
                                </Button>
                            </form>

                            <form class="miiru-search-row" hidden=move || !open_source.get() on:submit=on_direct_play>
                                <input
                                    class="ak-input miiru-flex-1"
                                    type="text"
                                    aria-label="Media link or file path"
                                    placeholder="Magnet, torrent URL, YouTube link or file path"
                                    prop:value=move || direct_magnet.get()
                                    on:input=move |ev| direct_magnet.set(event_target_value(&ev))
                                />
                                <Button
                                    kind=ButtonType::Submit
                                    variant=ButtonVariant::Secondary
                                    disabled=Signal::derive(move || launching_id.get().as_deref() == Some("direct-magnet"))
                                >
                                    <IconPlay size=15 />
                                    <span>{move || {
                                        if launching_id.get().as_deref() == Some("direct-magnet") {
                                            "Connecting..."
                                        } else {
                                            "Open"
                                        }
                                    }}</span>
                                </Button>

                            </form>

                            <Show when=move || search_error.get().is_some()>
                                <Notice tone=Tone::Danger announce=true>
                                    {move || search_error.get().unwrap_or_default()}
                                </Notice>
                            </Show>

                            <For
                                each=move || warnings.get()
                                key=|w| w.clone()
                                children=move |w| view! {
                                    <Notice tone=Tone::Warning>{w}</Notice>
                                }
                            />
                        </div>
                    </Section>

                    <Show when=move || has_searched.get()>
                        <Section
                            title="Results"
                        >
                            {move || {
                                if searching.get() && results.with(Vec::is_empty) {
                                    return view! {
                                        <LoadingSpinner label="Searching enabled trackers…" />
                                    }.into_any();
                                }
                                let items = filtered_results.get();
                                if items.is_empty() {
                                    return view! {
                                        <EmptyState
                                            title="No matching releases found"
                                            description="Try different search terms or adjust active size/resolution/seeder filters."
                                        />
                                    }.into_any();
                                }
                                view! {
                                    <div class="ak-stack">
                                        <small class="miiru-muted-note">{format!("{} {}", items.len(), if items.len() == 1 { "release" } else { "releases" })}</small>
                                        <aikyatchi::ActionList class="miiru-release-list" label="Search results">
                                            {items.into_iter().map(|item| {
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
                                                let item_key = normalize_anime_group_key(&item.title);
                                                let is_item_fav = Signal::derive(move || {
                                                    favourite_keys.with(|keys| keys.contains(&item_key))
                                                });
                                                let fav_req = UpsertFavouriteRequest {
                                                    torrent_title: item.title.clone(),
                                                    magnet_or_url: item.magnet_or_url.clone(),
                                                    tracker_id: Some(item.tracker_id.clone()),
                                                    page_url: item.page_url.clone(),
                                                    size_formatted: Some(item.size_formatted.clone()),
                                                };
                                                view! {
                                                    <li>
                                                        <div class="miiru-release-info">
                                                            <strong>{item.title}</strong>
                                                            <div class="miiru-release-meta">
                                                                <span>{item.tracker_name}</span><span>{item.size_formatted}</span>
                                                                <span>{format!("{seeds} seeders")}</span><span>{format!("{leech} leechers")}</span>
                                                                {item.published_at.map(|date| view! { <time>{date}</time> })}
                                                            </div>
                                                        </div>
                                                        <div class="miiru-release-actions">
                                                                <Button
                                                                    variant=ButtonVariant::Secondary
                                                                    size=ButtonSize::Small
                                                                    pressed=is_item_fav
                                                                    accessible_label="Toggle favourite"
                                                                    on_press=Callback::new(move |_| toggle_favourite(fav_req.clone()))
                                                                >
                                                                    <IconHeart size=14 filled=is_item_fav />
                                                                </Button>
                                                                <Button
                                                                    variant=ButtonVariant::Primary
                                                                    size=ButtonSize::Small
                                                                    disabled=Signal::derive(move || launching_id.get().as_ref() == Some(&rid_cmp))
                                                                    on_press=Callback::new(move |_| {
                                                                        launch_stream(
                                                                            req.clone(),
                                                                            rid.clone(),
                                                                            None,
                                                                            None,
                                                                            0,
                                                                            None,
                                                                            0,
                                                                        );
                                                                    })
                                                                >
                                                                    <IconPlay size=13 />
                                                                    <span>"Stream"</span>
                                                                </Button>
                                                        </div>
                                                    </li>
                                                }
                                            }).collect_view()}
                                        </aikyatchi::ActionList>
                                    </div>
                                }.into_any()
                            }}
                        </Section>
                    </Show>

                    <Show when=move || {
                        !has_searched.get()
                            && (!grouped_sessions.get().is_empty() || !watch_together_rooms.get().is_empty())
                    }>
                        {render_session_and_rooms_section(true)}
                    </Show>
                </div>
            </Show>

            <Show when=move || view_mode.get() == HomeViewMode::Library>
                <div class="ak-stack">
                    <Show when=move || library_error.get().is_some()>
                        <Notice tone=Tone::Danger announce=true>
                            {move || library_error.get().unwrap_or_default()}
                        </Notice>
                    </Show>

                    <Show when=move || library_empty.get()>
                        <Section>
                            <div class="ak-stack">
                                <div class="miiru-section-toolbar">
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        size=ButtonSize::Small
                                        on_press=refresh_library_action
                                    >
                                        <IconRefreshCw size=14 />
                                        <span>"Refresh"</span>
                                    </Button>
                                </div>
                                <EmptyState
                                    title="Your library is empty"
                                    description="Watched episodes, favourites and downloads appear here."
                                />
                            </div>
                        </Section>
                    </Show>

                    <Show when=move || !downloads.get().is_empty()>
                        <Section
                            title="Offline Downloads"
                            class="miiru-shelf"
                        >
                            <Table
                                label="Downloaded offline episodes"
                                options=home_table_opts()
                                head=|| view! {
                                    <tr>
                                        <th scope="col">"Series"</th>
                                        <th scope="col">"File"</th>
                                        <th scope="col" data-align="end" data-nowrap="">"Action"</th>
                                    </tr>
                                }
                            >
                                <For
                                    each=move || downloads.get()
                                    key=|item| (item.info_hash.clone(), item.file.file_id)
                                    children=move |item| {
                                        let magnet_or_url = format!("magnet:?xt=urn:btih:{}", item.info_hash);
                                        let key = format!("offline-{}-{}", item.info_hash, item.file.file_id);
                                        let busy_key = key.clone();
                                        let req = StartStreamRequest {
                                            magnet_or_url,
                                            title: Some(item.torrent_title.clone()),
                                            tracker_id: None,
                                            page_url: None,
                                            preferred_file_id: Some(item.file.file_id),
                                        };
                                        view! {
                                            <tr>
                                                <th scope="row">{clean_anime_title(&item.torrent_title)}</th>
                                                <td>{item.file.name}</td>
                                                <td data-align="end" data-nowrap="">
                                                    <Button
                                                        variant=ButtonVariant::Secondary
                                                        size=ButtonSize::Small
                                                        disabled=Signal::derive(move || launching_id.get().as_ref() == Some(&busy_key))
                                                        on_press=Callback::new(move |_| {
                                                            launch_stream(req.clone(), key.clone(), None, None, 0, None, 0);
                                                        })
                                                    >
                                                        <IconPlay size=14 />
                                                        <span>"Play offline"</span>
                                                    </Button>
                                                </td>
                                            </tr>
                                        }
                                    }
                                />
                            </Table>
                        </Section>
                    </Show>

                    <Show when=move || !grouped_sessions.get().is_empty() || !watch_together_rooms.get().is_empty()>
                        {render_session_and_rooms_section(false)}
                    </Show>

                    <Show when=move || !favourites.with(Vec::is_empty)>
                        <Section
                            class="miiru-shelf"
                        >
                            <div class="miiru-section-toolbar">
                                <h2>"Favourites"</h2>
                                <Show when=move || favourites.with(|items| items.len() > 8) || !favourite_query.get().is_empty()>
                                    <input class="ak-input miiru-shelf-search" type="search" aria-label="Filter favourites"
                                        placeholder="Filter favourites" prop:value=move || favourite_query.get()
                                        on:input=move |ev| favourite_query.set(event_target_value(&ev)) />
                                </Show>
                            </div>
                            <aikyatchi::MediaShelf card_rem=22 max_rem=38>
                                <For
                                    each=move || {
                                        let query = favourite_query.get().trim().to_lowercase();
                                        favourites.with(|items| items.iter().filter(|item| item.anime_title.to_lowercase().contains(&query)).cloned().collect::<Vec<_>>())
                                    }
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
                                        let fav_launch_key_cmp = fav_launch_key.clone();
                                        let fav_title = fav.anime_title.clone();
                                        let fav_mined_title = fav_title.clone();
                                        let fav_bm_title = fav_title.clone();
                                        let fav_torrent_title = fav.torrent_title.clone();
                                        let fav_magnet = fav.magnet_or_url.clone();
                                        let fav_tracker = fav.tracker_id.clone();
                                        let fav_page = fav.page_url.clone();
                                        let fav_size = fav.size_formatted.clone();
                                        let matched_session = Memo::new(move |_| {
                                            if !is_active.get() {
                                                return None;
                                            }
                                            sessions.with(|list| list.iter().find(|s| {
                                                normalize_anime_group_key(&s.torrent_title) == fav_key
                                            }).cloned())
                                        });

                                        view! {
                                            <article class="miiru-media-card">
                                                {match fav.cover_url.clone() {
                                                    Some(url) if !url.is_empty() => view! {
                                                        <img class="miiru-media-thumb" src=url alt="" />
                                                    }.into_any(),
                                                    _ => view! {
                                                        <div class="miiru-media-thumb miiru-media-thumb-empty">
                                                            <IconHeart size=20 filled=Signal::derive(|| true) />
                                                        </div>
                                                    }.into_any(),
                                                }}
                                                <div class="miiru-media-body">
                                                    <div class="ak-cluster">
                                                        {fav_size.map(|sz| view! { <Badge tone=Tone::Neutral>{sz}</Badge> })}
                                                        {move || coverage.get().and_then(|values| {
                                                            let entry = values.iter().find(|item| {
                                                                item.anime_key == coverage_key && item.total > 0
                                                            })?;
                                                            Some(view! {
                                                                <Badge tone=Tone::Success>
                                                                    {format!("{:.0}% vocab overlap", 100.0 * entry.known as f64 / entry.total as f64)}
                                                                </Badge>
                                                            })
                                                        })}
                                                    </div>
                                                    <strong class="miiru-media-title">{fav_title}</strong>
                                                    <span class="miiru-media-sub">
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
                                                    <div class="miiru-media-actions">
                                                        <Button
                                                            variant=ButtonVariant::Primary
                                                            size=ButtonSize::Small
                                                            disabled=Signal::derive(move || launching_id.get().as_ref() == Some(&fav_launch_key_cmp))
                                                            on_press=Callback::new(move |_| {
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
                                                            })
                                                        >
                                                            <IconPlay size=13 />
                                                            <span>{move || if matched_session.get().is_some() { "Resume" } else { "Watch" }}</span>
                                                        </Button>
                                                        <Button
                                                            variant=ButtonVariant::Secondary
                                                            size=ButtonSize::Small
                                                            accessible_label="View mined words"
                                                            on_press=Callback::new(move |_| {
                                                                active_vocab_modal.set(Some((
                                                                    fav_mined_key_click.clone(),
                                                                    fav_mined_title.clone(),
                                                                    false,
                                                                )));
                                                            })
                                                        >
                                                            <IconBookOpen size=13 />
                                                            <span>{move || {
                                                                let mk = &fav_mined_key;
                                                                mined_counts.with(|counts| counts.get(mk).copied().unwrap_or(0))
                                                            }}</span>
                                                        </Button>
                                                        <Button
                                                            variant=ButtonVariant::Secondary
                                                            size=ButtonSize::Small
                                                            accessible_label="View bookmarked cues"
                                                            on_press=Callback::new(move |_| {
                                                                active_vocab_modal.set(Some((
                                                                    fav_bm_key_click.clone(),
                                                                    fav_bm_title.clone(),
                                                                    true,
                                                                )));
                                                            })
                                                        >
                                                            <IconBookmark size=13 filled=Signal::derive(|| true) />
                                                            <span>{move || {
                                                                let bk = &fav_bm_key;
                                                                bookmark_counts.with(|counts| counts.get(bk).copied().unwrap_or(0))
                                                            }}</span>
                                                        </Button>
                                                        <Button
                                                            variant=ButtonVariant::Ghost
                                                            size=ButtonSize::Small
                                                            accessible_label="Remove favourite"
                                                            on_press=Callback::new(move |_| {
                                                                leptos::task::spawn_local(async move {
                                                                    if api::delete_favourite(fid).await.is_ok() {
                                                                        favourites.try_update(|list| list.retain(|item| item.id != fid));
                                                                    }
                                                                });
                                                            })
                                                        >
                                                            <IconTrash2 size=14 />
                                                        </Button>
                                                    </div>
                                                </div>
                                            </article>
                                        }
                                    }
                                />
                            </aikyatchi::MediaShelf>
                        </Section>
                    </Show>
                </div>
            </Show>

            // Mined words & Bookmarks modal
            {move || {
                active_vocab_modal.get().map(|(modal_key, modal_title, start_with_bookmarks)| {
                    let modal_title_sv = StoredValue::new(modal_title.clone());
                    let modal_key_words = modal_key.clone();
                    let modal_key_bms = modal_key.clone();
                    let show_bookmarks_tab = RwSignal::new(start_with_bookmarks);
                    let mined_search = RwSignal::new(String::new());
                    let mined_ep_filter = RwSignal::new(String::new());
                    let mined_sort = RwSignal::new("newest".to_string());

                    let all_words_for_title = Memo::new(move |_| {
                        mined_words
                            .get()
                            .into_iter()
                            .filter(|w| w.anime_key == modal_key_words)
                            .collect::<Vec<_>>()
                    });
                    let all_bookmarks_for_title = Memo::new(move |_| {
                        bookmarks
                            .get()
                            .into_iter()
                            .filter(|b| b.anime_key == modal_key_bms)
                            .collect::<Vec<_>>()
                    });

                    let episode_options = Memo::new(move |_| {
                        let mut eps = BTreeSet::new();
                        if show_bookmarks_tab.get() {
                            for b in all_bookmarks_for_title.get() {
                                if let Some(ep) = b.episode_number {
                                    eps.insert(ep);
                                }
                            }
                        } else {
                            for w in all_words_for_title.get() {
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
                        let mut list = all_words_for_title
                            .get()
                            .into_iter()
                            .filter(|w| {
                                let matches_ep = w
                                    .episode_number
                                    .map(|e| e.to_string())
                                    .as_deref()
                                    == Some(ep_f.as_str())
                                    || ep_f.is_empty();
                                let matches_q = query.is_empty()
                                    || w.word.to_lowercase().contains(&query)
                                    || w.reading
                                        .as_deref()
                                        .unwrap_or("")
                                        .to_lowercase()
                                        .contains(&query)
                                    || w.sentence.to_lowercase().contains(&query);
                                matches_ep && matches_q
                            })
                            .collect::<Vec<_>>();
                        match sort_mode.as_str() {
                            "oldest" => list.sort_by_key(|w| w.id),
                            "episode" => list.sort_by_key(|w| {
                                (w.episode_number.unwrap_or(u32::MAX), w.timestamp_ms, w.id)
                            }),
                            _ => list.sort_by_key(|w| std::cmp::Reverse(w.id)),
                        }
                        list
                    });

                    let filtered_bookmarks = Memo::new(move |_| {
                        let query = mined_search.get().trim().to_lowercase();
                        let ep_f = mined_ep_filter.get();
                        let sort_mode = mined_sort.get();
                        let mut list = all_bookmarks_for_title
                            .get()
                            .into_iter()
                            .filter(|b| {
                                let matches_ep = b
                                    .episode_number
                                    .map(|e| e.to_string())
                                    .as_deref()
                                    == Some(ep_f.as_str())
                                    || ep_f.is_empty();
                                let matches_q = query.is_empty()
                                    || b.sentence.to_lowercase().contains(&query)
                                    || b.secondary_text
                                        .as_deref()
                                        .unwrap_or("")
                                        .to_lowercase()
                                        .contains(&query);
                                matches_ep && matches_q
                            })
                            .collect::<Vec<_>>();
                        match sort_mode.as_str() {
                            "oldest" => list.sort_by_key(|b| b.id),
                            "episode" => list.sort_by_key(|b| {
                                (b.episode_number.unwrap_or(u32::MAX), b.start_ms, b.id)
                            }),
                            _ => list.sort_by_key(|b| std::cmp::Reverse(b.id)),
                        }
                        list
                    });

                    let tab_items = vec![
                        PickerItem::new("mined", "Mined words"),
                        PickerItem::new("bookmarks", "Bookmarks"),
                    ];
                    view! {
                        <aikyatchi::CollectionDialog label=modal_title.clone() on_close=Callback::new(move |_| active_vocab_modal.set(None))>
                            <div class="miiru-study-content">
                                <header class="miiru-section-toolbar">
                                    <h2 id="saved-title">{modal_title}</h2>
                                    <Button variant=ButtonVariant::Ghost size=ButtonSize::Small accessible_label="Close"
                                        on_press=Callback::new(move |_| active_vocab_modal.set(None))>"×"</Button>
                                </header>
                                <div class="ak-stack">
                                        <div class="miiru-section-toolbar">
                                            <SegmentedPicker
                                                name="vocab-modal-tab"
                                                label="View"
                                                size=ButtonSize::Small
                                                items=tab_items
                                                selected=Signal::derive(move || {
                                                    if show_bookmarks_tab.get() {
                                                        "bookmarks".to_string()
                                                    } else {
                                                        "mined".to_string()
                                                    }
                                                })
                                                on_change=Callback::new(move |val: String| {
                                                    show_bookmarks_tab.set(val == "bookmarks");
                                                    mined_ep_filter.set(String::new());
                                                })
                                            />
                                        </div>
                                        <Show when=move || if show_bookmarks_tab.get() { !all_bookmarks_for_title.with(Vec::is_empty) } else { !all_words_for_title.with(Vec::is_empty) }>
                                        <div class="miiru-study-filters">
                                            <Field label="Search">

                                                <input
                                                    class="ak-input"
                                                    type="search"
                                                    placeholder=move || if show_bookmarks_tab.get() { "Subtitle text" } else { "Word, reading or sentence" }
                                                    prop:value=move || mined_search.get()
                                                    on:input=move |ev| mined_search.set(event_target_value(&ev))
                                                />
                                            </Field>
                                            <Field label="Episode">
                                                <select
                                                    class="ak-input"
                                                    prop:value=move || mined_ep_filter.get()
                                                    on:change=move |ev| mined_ep_filter.set(event_target_value(&ev))
                                                >
                                                    <option value="">"All Episodes"</option>
                                                    {move || {
                                                        episode_options
                                                            .get()
                                                            .into_iter()
                                                            .map(|ep| {
                                                                view! {
                                                                    <option value={ep.to_string()}>
                                                                        {format!("Episode {ep}")}
                                                                    </option>
                                                                }
                                                            })
                                                            .collect_view()
                                                    }}
                                                </select>
                                            </Field>
                                            <Field label="Sort by">
                                                <select
                                                    class="ak-input"
                                                    prop:value=move || mined_sort.get()
                                                    on:change=move |ev| mined_sort.set(event_target_value(&ev))
                                                >
                                                    <option value="newest">"Newest First"</option>
                                                    <option value="oldest">"Oldest First"</option>
                                                    <option value="episode">"Episode & Time"</option>
                                                </select>
                                            </Field>
                                        </div>

                                        </Show>
                                        <Show
                                            when=move || show_bookmarks_tab.get()
                                            fallback=move || {
                                                let list = filtered_words.get();
                                                if list.is_empty() {
                                                    return view! {
                                                        <p class="miiru-study-empty">{if all_words_for_title.with(Vec::is_empty) { "No mined words yet." } else { "No matching words." }}</p>
                                                    }.into_any();
                                                }
                                                let title_for_play = modal_title_sv.get_value();
                                                view! {
                                                    <div class="miiru-modal-scroll ak-stack">
                                                        {list.into_iter().map(|item| {
                                                            let wid = item.id;
                                                            let play_hash = item.info_hash.clone();
                                                            let play_anime_key = item.anime_key.clone();
                                                            let play_fid = item.file_id;
                                                            let play_ts_ms = item.timestamp_ms;
                                                            let play_title = title_for_play.clone();
                                                            let ep_tag = item
                                                                .episode_number
                                                                .map(|e| format!("Ep {e}"))
                                                                .unwrap_or_else(|| "Episode".to_string());
                                                            let ts = format_duration_sec(item.timestamp_ms as f64 / 1000.0);
                                                                            let word_pitch_key = item.word.clone();
                                                                            view! {
                                                                                <div class="miiru-saved-row">
                                                                                    <div class="ak-stack" style="gap: 4px; flex: 1; min-width: 0;">
                                                                                        <div class="ak-cluster">
                                                                                            <strong>{item.word}</strong>
                                                                                            {item.reading.filter(|r| !r.is_empty()).map(|r| view! {
                                                                                                <Badge tone=Tone::Neutral>{r}</Badge>
                                                                                            })}
                                                                                            {move || {
                                                                                                if !settings.with(|s| s.subtitles.show_pitch_accent) {
                                                                                                    return None;
                                                                                                }
                                                                                                let entry = mined_pitch_map.with(|m| m.get(&word_pitch_key).cloned())?;
                                                                                                Some(view! { <crate::pitch::PitchTag entry=entry /> })
                                                                                            }}
                                                                                            <small class="miiru-cue-position">{format!("{ep_tag} · {ts}")}</small>
                                                                                        </div>
                                                                        <div lang="ja">{item.sentence}</div>
                                                                    </div>
                                                                    <div class="ak-cluster">
                                                                        <Button
                                                                            variant=ButtonVariant::Secondary
                                                                            size=ButtonSize::Small
                                                                            on_press=Callback::new(move |_| {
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
                                                                            })
                                                                        >
                                                                            <IconPlay size=13 />
                                                                            <span>"Jump"</span>
                                                                        </Button>
                                                                        <Button
                                                                            variant=ButtonVariant::Ghost
                                                                            size=ButtonSize::Small
                                                                            accessible_label="Delete mined word record"
                                                                            on_press=Callback::new(move |_| {
                                                                                leptos::task::spawn_local(async move {
                                                                                    if api::delete_mined_word(wid).await.is_ok() {
                                                                                        mined_words.try_update(|list| list.retain(|w| w.id != wid));
                                                                                    }
                                                                                });
                                                                            })
                                                                        >
                                                                            <IconTrash2 size=14 />
                                                                        </Button>
                                                                    </div>
                                                                </div>
                                                            }
                                                        }).collect_view()}
                                                    </div>
                                                }.into_any()
                                            }
                                        >
                                            {move || {
                                                let list = filtered_bookmarks.get();
                                                if list.is_empty() {
                                                    return view! {
                                                        <p class="miiru-study-empty">{if all_bookmarks_for_title.with(Vec::is_empty) { "No bookmarks yet." } else { "No matching bookmarks." }}</p>
                                                    }.into_any();
                                                }
                                                let title_for_play = modal_title_sv.get_value();
                                                view! {
                                                    <div class="miiru-modal-scroll ak-stack">
                                                        {list.into_iter().map(|item| {
                                                            let bid = item.id;
                                                            let play_hash = item.info_hash.clone();
                                                            let play_anime_key = item.anime_key.clone();
                                                            let play_fid = item.file_id;
                                                            let play_ts_ms = item.start_ms;
                                                            let play_title = title_for_play.clone();
                                                            let ep_tag = item
                                                                .episode_number
                                                                .map(|e| format!("Ep {e}"))
                                                                .unwrap_or_else(|| "Episode".to_string());
                                                            let ts = format_duration_sec(item.start_ms as f64 / 1000.0);
                                                            view! {
                                                                <div class="miiru-saved-row">
                                                                    <div class="ak-stack" style="gap: 4px; flex: 1; min-width: 0;">
                                                                        <div class="ak-cluster">
                                                                            <small class="miiru-cue-position">{format!("{ep_tag} · {ts}")}</small>
                                                                        </div>
                                                                        <div lang="ja">{item.sentence}</div>
                                                                        {item.secondary_text.filter(|s| !s.is_empty()).map(|sec| view! {
                                                                            <div class="miiru-muted-note">{sec}</div>
                                                                        })}
                                                                    </div>
                                                                    <div class="ak-cluster">
                                                                        <Button
                                                                            variant=ButtonVariant::Secondary
                                                                            size=ButtonSize::Small
                                                                            on_press=Callback::new(move |_| {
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
                                                                            })
                                                                        >
                                                                            <IconPlay size=13 />
                                                                            <span>"Jump"</span>
                                                                        </Button>
                                                                        <Button
                                                                            variant=ButtonVariant::Ghost
                                                                            size=ButtonSize::Small
                                                                            accessible_label="Delete bookmark"
                                                                            on_press=Callback::new(move |_| {
                                                                                leptos::task::spawn_local(async move {
                                                                                    if api::delete_bookmark(bid).await.is_ok() {
                                                                                        bookmarks.try_update(|list| list.retain(|b| b.id != bid));
                                                                                    }
                                                                                });
                                                                            })
                                                                        >
                                                                            <IconTrash2 size=14 />
                                                                        </Button>
                                                                    </div>
                                                                </div>
                                                            }
                                                        }).collect_view()}
                                                    </div>
                                                }.into_any()
                                            }}
                                        </Show>
                                    </div>
                            </div>
                        </aikyatchi::CollectionDialog>
                    }
                })
            }}

            // Watch Together PIN entry modal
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
                        <div class="miiru-modal-backdrop" on:click=move |_| pin_modal_room.set(None)>
                            <div
                                class="miiru-modal-card"
                                role="dialog"
                                aria-modal="true"
                                aria-labelledby="wt-pin-title"
                                on:click=move |ev| ev.stop_propagation()
                            >
                                <Section
                                    title="Enter 6-Character Watch Together PIN"
                                    description=format!(
                                        "{} requested a 6-character PIN to watch \"{}\" together.",
                                        room.host_name, room_title
                                    )
                                >
                                    <div id="wt-pin-title" class="ak-visually-hidden">
                                        "Enter 6-Character Watch Together PIN"
                                    </div>
                                    <form class="ak-stack" on:submit=on_submit_pin>
                                        <Field label="PIN code">
                                            <input
                                                class="ak-input miiru-pin-input"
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
                                        </Field>
                                        <Show when=move || pin_error.get().is_some()>
                                            <Notice tone=Tone::Danger announce=true>
                                                {move || pin_error.get().unwrap_or_default()}
                                            </Notice>
                                        </Show>
                                        <div class="miiru-modal-actions">
                                            <Button
                                                variant=ButtonVariant::Ghost
                                                disabled=Signal::derive(move || pin_busy.get())
                                                on_press=Callback::new(move |_| pin_modal_room.set(None))
                                            >
                                                "Cancel"
                                            </Button>
                                            <Button
                                                kind=ButtonType::Submit
                                                variant=ButtonVariant::Primary
                                                disabled=Signal::derive(move || pin_busy.get())
                                            >
                                                <IconUsers size=15 />
                                                <span>{move || if pin_busy.get() { "Verifying..." } else { "Join Watch Together" }}</span>
                                            </Button>
                                        </div>
                                    </form>
                                </Section>
                            </div>
                        </div>
                    }
                })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::counts_by_title;
    use std::{hint::black_box, time::Instant};

    #[test]
    #[ignore = "release-mode title badge benchmark"]
    fn library_badge_counts() {
        let titles: Vec<_> = (0..1000).map(|i| format!("title-{i}")).collect();
        let words: Vec<_> = (0..100_000).map(|i| titles[i % titles.len()].clone()).collect();
        fn measure(mut count: impl FnMut() -> Vec<usize>) -> (std::time::Duration, Vec<usize>) {
            let mut times = Vec::new();
            let mut result = Vec::new();
            for _ in 0..5 {
                let start = Instant::now();
                result = black_box(count());
                times.push(start.elapsed());
            }
            times.sort_unstable();
            (times[2], result)
        }

        for visible in [24, 1000] {
            let keys = &titles[..visible];
            let read_counts = |counts: &std::collections::HashMap<String, usize>| {
                keys.iter().map(|key| counts[key]).collect::<Vec<_>>()
            };
            let (before, expected) = measure(|| {
                keys.iter().map(|key| black_box(&words).iter().filter(|word| *word == key).count()).collect()
            });
            let (cold, actual) = measure(|| {
                read_counts(&counts_by_title(black_box(&words).iter().map(String::as_str)))
            });
            let existing = counts_by_title(words.iter().map(String::as_str));
            let (warm, cached) = measure(|| read_counts(black_box(&existing)));
            assert_eq!(actual, expected);
            assert_eq!(cached, expected);
            println!("{visible} visible titles: {before:?} -> {cold:?} (rebuild), {warm:?} (reuse)");
        }
    }
}
