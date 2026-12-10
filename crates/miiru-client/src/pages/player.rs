mod airplane;
mod analysis;
pub(crate) mod audio;
pub mod controls_config;
mod downloads;
mod heartbeat;
mod notice;
mod observation;
mod preview;
mod session;
mod telemetry;
mod transcript;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use gloo_timers::future::TimeoutFuture;
use leptos::{html, prelude::*};
use miiru_shared::{
    AppSettings, AutoPauseCueState, BookmarkedCueRecord, CreateWatchTogetherRoomRequest,
    CreateBookmarkRequest, EmbeddedSubtitleInfo, FavouriteRecord, JimakuEntry, JimakuFile,
    JoinWatchTogetherRoomRequest, MinedWordRecord, PlaybackHeartbeat, PlaybackHeartbeatRequest, PlaybackSubtitleSync, ShareMinedWordRequest,
    SubtitleArchiveEntry, SyncWatchTogetherRoomRequest, UpsertFavouriteRequest, WatchSessionRecord,
    WatchTogetherParticipant, active_secondary_cues_for_time, binds::Action, clean_anime_title,
    compute_auto_playback_rate,
    episode::{Chapter, EpisodeSubtitles},
    format_bytes, group_torrent_videos, is_archive_filename,
    mining::{
        AnkiWord, CardKind, MiningCaptureRequest, MiningField, MiningStealRequest, PendingAnkiNote,
        SharedMinedCard,
    },
    normalize_anime_group_key, parse_episode_number, parse_season_number, rank_jimaku_entries,
    rank_jimaku_files_with_season, step_auto_pause_at_cue_end,
    subtitles::{
        CueLookup, SkipKind, SkipSegment, SubtitleCue, SubtitleTrack, detect_op_ed_segments_for_duration,
        parse_subtitle_content,
    },
    suggest_anime_search_queries,
};
use analysis::{EpisodeStatistics, WordSegmenter, highlight_index};
use downloads::EpisodeDownload;
use notice::{Notice, NoticeAction, Notices};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{FileReader, HtmlElement, HtmlInputElement};

use aikyatchi::{
    Badge, BufferedRange, Button, ButtonSize, ButtonVariant, Checkbox, EmptyState, LoadingSpinner,
    MediaPlayer, Notice as AkNotice, PickerItem, PlayerActionButton, PlayerActionPill,
    PlayerActionState,
    PlayerControlBar, PlayerControlButton, PlayerControlPriority, PlayerControlSeparator,
    PlayerFeedback, PlayerFeedbackEvent,
    PlayerFeedbackState, PlayerLayout, PlayerNotification, PlayerNotificationState,
    PlayerNotificationStatus, PlayerSettingAction, PlayerSettingToggle, PlayerSettingsPopover,
    PlayerTimeDisplay, PlayerTimeline, PlayerVolumeControl, Section, SegmentedPicker,
    TimelinePreview, Tone, format_player_time,
};
use crate::{
    api,
    icons::{
        IconBookOpen, IconBookmark, IconCaptions, IconChevronLeft,
        IconChevronRight, IconEye, IconEyeOff, IconHeart, IconLanguages, IconList, IconLock,
        IconMaximize, IconMinimize, IconPause, IconPictureInPicture, IconPlay,
        IconRepeat, IconRotateCcw, IconSkipBack, IconSkipForward, IconSparkles, IconSquare,
        IconStepForward, IconTrash2, IconUsers,
    },
    pages::home::{format_duration_sec, PlayerLaunchState},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubtitleDrawerTab {
    Jimaku,
    Embedded,
    LocalFile,
}

fn suggest_anime_search_query(raw: &str) -> String {
    let cleaned = clean_anime_title(raw);
    if !cleaned.is_empty() {
        return cleaned;
    }
    raw.trim().to_string()
}

fn short_episode_label(name: &str, len_bytes: u64) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let size = format_bytes(len_bytes);
    if let Some(ep) = parse_episode_number(base) {
        format!("Ep {ep:02} · {base} ({size})")
    } else {
        format!("{base} ({size})")
    }
}

fn track_exceeds_video_duration(track: &SubtitleTrack, video_dur_sec: f64) -> bool {
    video_dur_sec.is_finite()
        && video_dur_sec > 60.0
        && track
            .cues
            .last()
            .is_some_and(|c| (c.end_ms as f64 / 1000.0) > video_dur_sec + 1.5)
}

fn compact_sub_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn record_recent_cue(buf: &mut Vec<(SubtitleCue, u64)>, cue: SubtitleCue, time_ms: u64) {
    if let Some(pos) = buf
        .iter()
        .position(|(c, _)| c.index == cue.index && c.start_ms == cue.start_ms)
    {
        buf.remove(pos);
    }
    buf.push((cue, time_ms));
    if buf.len() > 30 {
        let excess = buf.len() - 30;
        buf.drain(0..excess);
    }
}

fn pick_cue_for_note(
    field_texts: &[String],
    hovered: Option<&SubtitleCue>,
    active: &[SubtitleCue],
    recent: &[(SubtitleCue, u64)],
    cur_ms: u64,
) -> Option<(SubtitleCue, Option<u64>)> {
    let needles: Vec<String> = field_texts
        .iter()
        .map(|s| compact_sub_text(s))
        .filter(|s| !s.is_empty() && s.chars().count() <= 80)
        .collect();

    let matches_any = |cue: &SubtitleCue| -> bool {
        let hay = compact_sub_text(&cue.text);
        !hay.is_empty()
            && needles
                .iter()
                .any(|n| hay.contains(n.as_str()) || n.contains(hay.as_str()))
    };

    if !needles.is_empty() {
        if let Some(c) = active.iter().find(|c| matches_any(c)) {
            return Some((c.clone(), Some(cur_ms)));
        }
        if let Some(h) = hovered.filter(|h| matches_any(h)) {
            let rec_t = recent
                .iter()
                .rev()
                .find(|(c, _)| c.index == h.index && c.start_ms == h.start_ms)
                .map(|(_, t)| *t);
            return Some((h.clone(), rec_t));
        }
        if let Some((c, t)) = recent.iter().rev().find(|(c, _)| matches_any(c)) {
            return Some((c.clone(), Some(*t)));
        }
    }

    if let Some(h) = hovered {
        let rec_t = recent
            .iter()
            .rev()
            .find(|(c, _)| c.index == h.index && c.start_ms == h.start_ms)
            .map(|(_, t)| *t);
        return Some((h.clone(), rec_t));
    }
    if let Some(c) = active.first() {
        return Some((c.clone(), Some(cur_ms)));
    }
    recent.last().map(|(c, t)| (c.clone(), Some(*t)))
}

/// Fetches ranked Jimaku candidates for an anime release, season, and episode, trying all
/// clean title aliases and season-matching entries (including `.zip` packs), and returns
/// the first valid subtitle track that contains dialogue and fits within `video_dur_sec`.
#[allow(clippy::too_many_arguments)]
async fn fetch_best_jimaku_track(
    search_queries: &[String],
    context_name: &str,
    target_season: Option<u32>,
    target_ep: Option<u32>,
    video_dur_sec: f64,
    jimaku_entries: RwSignal<Vec<JimakuEntry>>,
    jimaku_selected_entry: RwSignal<Option<JimakuEntry>>,
    jimaku_files: RwSignal<Vec<JimakuFile>>,
) -> Option<SubtitleTrack> {
    for q in search_queries {
        if q.trim().is_empty() {
            continue;
        }
        let Ok(entries) = api::search_jimaku(q).await else {
            continue;
        };
        if entries.is_empty() {
            continue;
        }

        let ranked_entries = rank_jimaku_entries(&entries, target_season, context_name);
        jimaku_entries.try_set(ranked_entries.clone());

        for entry in ranked_entries.into_iter().take(4) {
            jimaku_selected_entry.try_set(Some(entry.clone()));
            let mut files = api::fetch_jimaku_files(entry.id, target_ep)
                .await
                .unwrap_or_default();
            if files.is_empty() && target_ep.is_some() {
                files = api::fetch_jimaku_files(entry.id, None)
                    .await
                    .unwrap_or_default();
            }
            if files.is_empty() {
                continue;
            }
            jimaku_files.try_set(files.clone());

            for candidate in rank_jimaku_files_with_season(
                &files,
                target_season,
                target_ep,
                context_name,
            )
            .into_iter()
            .take(4)
            {
                if let Ok(track) = api::download_jimaku_subtitle_with_opts(
                    &candidate.url,
                    &candidate.name,
                    None,
                    target_ep,
                    target_season,
                    Some(context_name),
                )
                .await
                {
                    if track.cues.len() >= 20
                        && !track_exceeds_video_duration(&track, video_dur_sec)
                    {
                        return Some(track);
                    }
                }
            }
        }
    }
    None
}

fn cue_media_time(ms: u64, offset_ms: i64) -> u64 {
    ms.saturating_add_signed(offset_ms.saturating_neg())
}

fn find_secondary_text_for_cue(
    sec_track: Option<&SubtitleTrack>,
    sec_offset_ms: i64,
    cue: &SubtitleCue,
    pri_offset_ms: i64,
) -> Option<String> {
    let track = sec_track?;
    let start_m = cue_media_time(cue.start_ms, pri_offset_ms);
    let end_m = cue_media_time(cue.end_ms, pri_offset_ms);
    let mid_m = start_m + end_m.saturating_sub(start_m) / 2;
    let matches = active_secondary_cues_for_time(
        &track.cues,
        mid_m,
        sec_offset_ms,
        std::slice::from_ref(cue),
        pri_offset_ms,
    );
    let joined: Vec<String> = matches
        .into_iter()
        .map(|c| c.text.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    (!joined.is_empty()).then(|| joined.join("\n"))
}

fn is_japanese_lang(lang: Option<&str>) -> bool {
    lang.map(|l| matches!(l.to_ascii_lowercase().as_str(), "jpn" | "ja" | "jp"))
        .unwrap_or(false)
}

fn is_english_lang(lang: Option<&str>) -> bool {
    lang.map(|l| matches!(l.to_ascii_lowercase().as_str(), "eng" | "en"))
        .unwrap_or(false)
}

fn is_text_embedded_codec(codec: &str) -> bool {
    !matches!(
        codec.to_ascii_lowercase().as_str(),
        "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub"
    )
}

fn pick_secondary_embedded_index(tracks: &[EmbeddedSubtitleInfo]) -> Option<usize> {
    tracks
        .iter()
        .find(|t| is_text_embedded_codec(&t.codec) && is_english_lang(t.language.as_deref()))
        .or_else(|| {
            tracks
                .iter()
                .find(|t| is_text_embedded_codec(&t.codec) && !is_japanese_lang(t.language.as_deref()))
        })
        .or_else(|| tracks.iter().find(|t| is_text_embedded_codec(&t.codec)))
        .map(|t| t.stream_index)
}

fn selected_subtitle_text() -> Option<String> {
    let selection = web_sys::window()?.get_selection().ok()??;
    if selection.is_collapsed() {
        return None;
    }
    let range = selection.get_range_at(0).ok()?;
    let ancestor = range.common_ancestor_container().ok()?;
    let element = ancestor
        .dyn_ref::<web_sys::Element>()
        .cloned()
        .or_else(|| ancestor.parent_element())?;
    element.closest(".miiru-subtitle-overlay, .cue-text").ok()??;
    let text = range.clone_contents().ok()?.text_content()?.trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[component]
pub fn PlayerPage(
    launch: RwSignal<Option<PlayerLaunchState>>,
    settings: RwSignal<AppSettings>,
    saved_settings: RwSignal<AppSettings>,
    sessions: RwSignal<Vec<WatchSessionRecord>>,
    favourites: RwSignal<Vec<FavouriteRecord>>,
    mined_words: RwSignal<Vec<MinedWordRecord>>,
    bookmarks: RwSignal<Vec<BookmarkedCueRecord>>,
    on_back_home: Callback<()>,
    on_open_grammar: Callback<String>,
    shortcuts_enabled: Signal<bool>,
    airplane_requested: Signal<bool>,
) -> impl IntoView {
    let _stage_ref = NodeRef::<html::Div>::new();
    let video_ref = NodeRef::<html::Video>::new();
    let airplane_host = NodeRef::<html::Div>::new();
    let airplane_subtitle_close = NodeRef::<html::Button>::new();
    let airplane_failed = RwSignal::new(false);
    let airplane_tracks_open = RwSignal::new(false);
    let airplane_focused = RwSignal::new(false);
    let airplane_feedback = RwSignal::new(None::<(u64, bool, String)>);
    let airplane_feedback_seq = RwSignal::new(0u64);
    let airplane_active = Signal::derive(move || airplane_requested.get() && !airplane_failed.get());
    airplane::bind(airplane_host, video_ref, airplane_active);


    let initial = launch.get_untracked();
    let stream_info = RwSignal::new(initial.as_ref().map(|l| l.stream.clone()));
    let magnet_or_url = RwSignal::new(
        initial
            .as_ref()
            .map(|l| l.magnet_or_url.clone())
            .unwrap_or_default(),
    );
    let pending_seek = RwSignal::new(initial.as_ref().and_then(|l| l.initial_seek_sec));

    let selected_file_id = RwSignal::new(
        initial
            .as_ref()
            .map(|l| l.stream.selected_file_id)
            .unwrap_or(0),
    );
    let current_time = RwSignal::new(
        initial
            .as_ref()
            .and_then(|l| l.initial_seek_sec)
            .unwrap_or(0.0),
    );
    let duration = RwSignal::new(
        initial
            .as_ref()
            .and_then(|l| l.stream.duration_sec)
            .unwrap_or(0.0f64),
    );
    let is_playing = RwSignal::new(false);
    let is_buffering = RwSignal::new(false);
    let volume = RwSignal::new(1.0f64);
    let is_muted = RwSignal::new(false);
    let playback_rate = RwSignal::new(settings.get_untracked().general.default_playback_rate);
    let is_fullscreen = RwSignal::new(
        web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.fullscreen_element())
            .is_some(),
    );
    let video_error = RwSignal::new(Option::<String>::None);
    let should_autoplay = RwSignal::new(true);
    let episode_ended = RwSignal::new(false);
    let show_mined_modal = RwSignal::new(false);
    let show_bookmarks_modal = RwSignal::new(false);

    // Watch Together state
    let wt_room_id = RwSignal::new(
        initial
            .as_ref()
            .and_then(|l| l.watch_together_room_id.clone()),
    );
    let wt_latest_event_id = RwSignal::new(
        initial
            .as_ref()
            .map(|l| l.watch_together_latest_event_id)
            .unwrap_or(0),
    );
    let wt_modal_open = RwSignal::new(false);
    let wt_use_pin = RwSignal::new(false);
    let wt_pin_code = RwSignal::new(Option::<String>::None);
    let wt_busy = RwSignal::new(false);
    let wt_error = RwSignal::new(Option::<String>::None);
    let wt_participant_count = RwSignal::new(1usize);
    let wt_participants = RwSignal::new(Vec::<WatchTogetherParticipant>::new());
    let wt_catchup_rate = RwSignal::new(Option::<f64>::None);
    let auto_ff_from_silence = RwSignal::new(false);
    let wt_catching_up = RwSignal::new(false);
    let wt_catchup_cooldown_until_ms = RwSignal::new(0u64);
    let wt_is_host = RwSignal::new(
        initial
            .as_ref()
            .and_then(|l| l.watch_together_room_id.as_ref())
            .is_none(),
    );
    let last_wt_sync_ms = RwSignal::new(0u64);
    let wt_sync_started_ms = RwSignal::new(0u64);
    let last_wt_beacon_ms = RwSignal::new(0u64);
    let last_wt_beacon_pos = StoredValue::new(Option::<(f64, bool)>::None);
    let wt_peer_beacons = StoredValue::new(BTreeMap::<String, WatchTogetherParticipant>::new());
    let wt_notified_paused_peers = StoredValue::new(BTreeSet::<String>::new());
    let wt_notified_far_delay = StoredValue::new(BTreeSet::<String>::new());
    let wt_seen_event_ids = StoredValue::new(BTreeSet::<u64>::new());

    // Controls auto-hide state (YouTube-style)
    let controls_visible = RwSignal::new(true);
    let _is_hovering_controls = RwSignal::new(false);
    let is_hovering_subtitles = RwSignal::new(false);
    let last_activity_ms = Arc::new(AtomicU64::new(js_sys::Date::now() as u64));

    // Subtitle state (initialized from persisted launch state)
    let subtitles_enabled = RwSignal::new(true);
    let subtitle_track = RwSignal::new(initial.as_ref().and_then(|l| l.subtitle_track.clone()));
    let subtitle_offset_ms =
        RwSignal::new(initial.as_ref().map(|l| l.subtitle_offset_ms).unwrap_or(0));
    let secondary_subtitle_track = RwSignal::new(
        initial
            .as_ref()
            .and_then(|l| l.secondary_subtitle_track.clone()),
    );
    let secondary_subtitle_offset_ms = RwSignal::new(
        initial
            .as_ref()
            .map(|l| l.secondary_subtitle_offset_ms)
            .unwrap_or(0),
    );
    let secondary_key_held = RwSignal::new(false);
    let secondary_btn_held = RwSignal::new(false);
    let _secondary_btn_down_ms = Arc::new(AtomicU64::new(0));
    let secondary_pinned = RwSignal::new(false);
    let show_secondary_sub = Memo::new(move |_| {
        secondary_key_held.get() || secondary_btn_held.get() || secondary_pinned.get()
    });
    let sub_drawer_tab = RwSignal::new(SubtitleDrawerTab::Jimaku);
    let show_transcript = RwSignal::new(false);
    let episode_readiness = RwSignal::new(Vec::<miiru_shared::EpisodeReadiness>::new());
    Effect::new(move |_| {
        if !show_transcript.get() || !settings.with(|s| s.ui.show_episode_difficulty) {
            return;
        }
        let _track_present = subtitle_track.with(Option::is_some);
        leptos::task::spawn_local(async move {
            if let Ok(items) = api::fetch_episode_readiness().await {
                episode_readiness.try_set(items);
            }
        });
    });
    let last_hovered_cue = RwSignal::new(Option::<SubtitleCue>::None);
    let loop_cue = RwSignal::new(Option::<SubtitleCue>::None);
    let auto_ff_rate = RwSignal::new(Option::<f64>::None);
    let autopause_state = RwSignal::new(AutoPauseCueState::default());
    let switching_episode = Arc::new(AtomicBool::new(false));
    let dismissed_op_skip = RwSignal::new(false);
    let dismissed_ed_skip = RwSignal::new(false);
    let download_open = RwSignal::new(false);
    let notices = Notices::new();
    let episode = Memo::new(move |_| {
        stream_info.with(|info| {
            info.as_ref()
                .map(|info| (info.torrent_id, selected_file_id.get()))
        })
    });
    let chapters = RwSignal::new(Vec::<Chapter>::new());
    let needs_chapters = Memo::new(move |_| {
        settings.with(|s| {
            s.general.show_chapters
                || s.general.highlight_op_ed
                || s.general.auto_skip_opening
                || s.general.auto_skip_ending
        })
    });
    Effect::new(move |_| {
        let target = episode.get();
        chapters.set(Vec::new());
        if !needs_chapters.get() {
            return;
        }
        let Some((torrent, file)) = target else {
            return;
        };
        leptos::task::spawn_local(async move {
            if let Ok(value) = api::episode_get(torrent, file, "chapters").await {
                if episode.try_get_untracked().flatten() == target {
                    chapters.try_set(value);
                }
            }
        });
    });

    let anki_words = RwSignal::new(Ok::<_, String>(None::<Vec<AnkiWord>>));
    let deck_refetch = RwSignal::new(0_u64);
    let deck_query = Memo::new(move |_| {
        settings.with(|s| {
            (
                s.mining.deck.clone(),
                s.mining.reference_decks.clone(),
                s.general.ankiconnect_url.clone(),
                s.mining.fields.get(&MiningField::Word).cloned(),
            )
        })
    });
    let deck_in_flight = RwSignal::new(false);
    let fetch_deck = move |wait_refresh: bool| {
        let query = deck_query.get_untracked();
        if query.0.trim().is_empty() && query.1.is_empty() {
            return;
        }
        if deck_in_flight.try_get_untracked().unwrap_or(true) {
            return;
        }
        deck_in_flight.try_set(true);
        leptos::task::spawn_local(async move {
            let result = api::fetch_known_anki_words(wait_refresh).await.map(Some);
            deck_in_flight.try_set(false);
            if deck_query.try_get_untracked().as_ref() == Some(&query) {
                anki_words.try_set(result);
            }
        });
    };
    Effect::new(move |_| {
        deck_query.track();
        anki_words.set(Ok(None));
        fetch_deck(false);
        if let Ok(timer) =
            set_interval_with_handle(move || fetch_deck(false), std::time::Duration::from_secs(60))
        {
            on_cleanup(move || timer.clear());
        }
    });
    Effect::new(move |_| {
        if deck_refetch.get() > 0 {
            fetch_deck(true);
        }
    });
    let study_sync = expect_context::<crate::pages::study::StudySync>();
    let learning_matchers = RwSignal::new(Vec::<miiru_shared::grammar::LearningMatcherItem>::new());
    let active_grammar_note = RwSignal::new(None::<(String, String, String, String)>);

    Effect::new(move |_| {
        let enabled = settings.with(|s| s.subtitles.highlight_learning_grammar);
        let _version = study_sync.grammar_version.get();
        if !enabled {
            learning_matchers.set(Vec::new());
            active_grammar_note.set(None);
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(items) = api::fetch_learning_matchers().await {
                let _ = learning_matchers.try_set(items);
            }
        });
    });

    let grammar_highlight_index = Memo::new(move |_| {
        if !settings.with(|s| s.subtitles.highlight_learning_grammar) {
            return std::sync::Arc::new(miiru_shared::grammar::GrammarHighlightIndex::default());
        }
        learning_matchers.with(|items| {
            std::sync::Arc::new(miiru_shared::grammar::GrammarHighlightIndex::compile(items))
        })
    });

    let known_word_index = Memo::new(move |_| {
        let cfg = settings.with(AppSettings::anki_highlights);
        let local = if cfg.enabled {
            mined_words.with(|words| words.iter().map(|w| w.word.clone()).collect())
        } else {
            Vec::new()
        };
        anki_words.with(|state| {
            highlight_index(
                state
                    .as_ref()
                    .ok()
                    .and_then(|cards| cards.as_deref())
                    .unwrap_or_default(),
                cfg,
                local,
            )
        })
    });
    let key_hint = move |action: Action| settings.with(|s| action.tooltip(&s.binds));

    // Jimaku search state
    let default_search = initial
        .as_ref()
        .map(|l| suggest_anime_search_query(&l.stream.name))
        .unwrap_or_default();
    let default_ep = initial
        .as_ref()
        .and_then(|l| {
            l.stream
                .files
                .iter()
                .find(|f| f.file_id == l.stream.selected_file_id)
                .and_then(|f| parse_episode_number(&f.name))
                .map(|ep| ep.to_string())
        })
        .unwrap_or_default();

    let jimaku_query = RwSignal::new(default_search);
    let jimaku_episode = RwSignal::new(default_ep);
    let jimaku_entries = RwSignal::new(Vec::<JimakuEntry>::new());
    let jimaku_selected_entry = RwSignal::new(Option::<JimakuEntry>::None);
    let jimaku_files = RwSignal::new(Vec::<JimakuFile>::new());
    let jimaku_busy = RwSignal::new(false);
    let jimaku_status = RwSignal::new(Option::<String>::None);
    let jimaku_archive_source = RwSignal::new(Option::<JimakuFile>::None);
    let jimaku_archive_entries = RwSignal::new(Vec::<SubtitleArchiveEntry>::new());
    let jimaku_archive_filter = RwSignal::new(String::new());
    let jimaku_archive_busy = RwSignal::new(false);

    // Embedded subtitle state
    let embedded_list = RwSignal::new(Vec::<EmbeddedSubtitleInfo>::new());
    let embedded_busy = RwSignal::new(false);
    let embedded_status = RwSignal::new(Option::<String>::None);

    let last_auto_fetched_fid = Arc::new(Mutex::new(Option::<(usize, usize)>::None));
    let last_dur_checked_track = Arc::new(Mutex::new(Option::<(usize, String)>::None));
    let recent_cues = Arc::new(Mutex::new(Vec::<(SubtitleCue, u64)>::new()));
    let anki_baseline = Arc::new(Mutex::new(Option::<(String, u64)>::None));
    let anki_check_in_flight = RwSignal::new(false);

    let episode_mined_words = Memo::new(move |_| -> Vec<MinedWordRecord> {
        let Some(info) = stream_info.get() else {
            return Vec::new();
        };
        let fid = selected_file_id.get();
        mined_words
            .get()
            .into_iter()
            .filter(|w| w.info_hash == info.info_hash && w.file_id == fid)
            .collect()
    });

    let anime_mined_words = Memo::new(move |_| -> Vec<MinedWordRecord> {
        let Some(info) = stream_info.get() else {
            return Vec::new();
        };
        let key = normalize_anime_group_key(&info.name);
        mined_words
            .get()
            .into_iter()
            .filter(|w| w.anime_key == key)
            .collect()
    });

    let episode_bookmarks = Memo::new(move |_| -> Vec<BookmarkedCueRecord> {
        let Some(info) = stream_info.get() else {
            return Vec::new();
        };
        let fid = selected_file_id.get();
        bookmarks
            .get()
            .into_iter()
            .filter(|b| b.info_hash == info.info_hash && b.file_id == fid)
            .collect()
    });

    let anime_bookmarks = Memo::new(move |_| -> Vec<BookmarkedCueRecord> {
        let Some(info) = stream_info.get() else {
            return Vec::new();
        };
        let key = normalize_anime_group_key(&info.name);
        bookmarks
            .get()
            .into_iter()
            .filter(|b| b.anime_key == key)
            .collect()
    });

    let video_groups = Memo::new(move |_| {
        stream_info
            .get()
            .map(|s| group_torrent_videos(&s.files))
            .unwrap_or_default()
    });

    let active_group_key = Memo::new(move |_| -> String {
        let cur = selected_file_id.get();
        let groups = video_groups.get();
        groups
            .iter()
            .find(|g| g.files.iter().any(|f| f.file_id == cur))
            .or_else(|| groups.first())
            .map(|g| g.key.clone())
            .unwrap_or_default()
    });

    let active_group_files = Memo::new(move |_| {
        let key = active_group_key.get();
        video_groups
            .get()
            .into_iter()
            .find(|g| g.key == key)
            .map(|g| g.files)
            .unwrap_or_default()
    });

    let prev_episode_fid = Memo::new(move |_| -> Option<usize> {
        let info = stream_info.get()?;
        let cur = selected_file_id.get();
        let has_video = info.files.iter().any(|f| f.is_video);
        let list: Vec<_> = info
            .files
            .into_iter()
            .filter(|f| !has_video || f.is_video)
            .collect();
        let idx = list.iter().position(|f| f.file_id == cur)?;
        idx.checked_sub(1).and_then(|i| list.get(i).map(|f| f.file_id))
    });

    let next_episode_fid = Memo::new(move |_| -> Option<usize> {
        let info = stream_info.get()?;
        let cur = selected_file_id.get();
        let has_video = info.files.iter().any(|f| f.is_video);
        let list: Vec<_> = info
            .files
            .into_iter()
            .filter(|f| !has_video || f.is_video)
            .collect();
        let idx = list.iter().position(|f| f.file_id == cur)?;
        list.get(idx + 1).map(|f| f.file_id)
    });

    let is_current_favourited = Memo::new(move |_| -> bool {
        let Some(info) = stream_info.get() else {
            return false;
        };
        let key = normalize_anime_group_key(&info.name);
        favourites.get().iter().any(|f| f.anime_key == key)
    });

    let bump_cb = {
        let last_activity_ms = last_activity_ms.clone();
        Callback::new(move |()| {
            last_activity_ms.store(js_sys::Date::now() as u64, Ordering::Relaxed);
            if controls_visible.try_get_untracked() == Some(false) {
                controls_visible.try_set(true);
            }
        })
    };
    let bump_controls = move || {
        let _ = bump_cb.try_run(());
    };

    let track_version = Memo::new(move |previous: Option<&u64>| {
        subtitle_track.track();
        secondary_subtitle_track.track();
        previous.map_or(0, |version| version.wrapping_add(1))
    });
    let last_launch_track_version = RwSignal::new(None);
    let sync_launch_tracks = move || {
        let version = track_version.try_get_untracked();
        if version.is_none() || last_launch_track_version.try_get_untracked() == Some(version) {
            return;
        }
        last_launch_track_version.try_set(version);
        launch.try_update_untracked(|slot| {
            if let Some(state) = slot {
                if let Some(track) = subtitle_track.try_get_untracked() {
                    state.subtitle_track = track;
                }
                if let Some(track) = secondary_subtitle_track.try_get_untracked() {
                    state.secondary_subtitle_track = track;
                }
            }
        });
    };

    let sync_launch_snapshot = move || {
        let Some(cur_fid) = selected_file_id.try_get_untracked() else {
            return;
        };
        let Some(cur_time) = current_time.try_get_untracked() else {
            return;
        };
        let Some(cur_off) = subtitle_offset_ms.try_get_untracked() else {
            return;
        };
        let Some(cur_sec_off) = secondary_subtitle_offset_ms.try_get_untracked() else {
            return;
        };
        let _ = launch.try_update_untracked(|opt| {
            if let Some(st) = opt.as_mut() {
                st.stream.selected_file_id = cur_fid;
                st.initial_seek_sec = Some(cur_time);
                st.subtitle_offset_ms = cur_off;
                st.secondary_subtitle_offset_ms = cur_sec_off;
                st.watch_together_room_id = wt_room_id.try_get_untracked().flatten();
                st.watch_together_latest_event_id = wt_latest_event_id.try_get_untracked().unwrap_or(0);
            }
        });
    };

    let stream_reconnect_nonce = RwSignal::new(0_u64);
    let last_reconnect_ms = StoredValue::new(0.0_f64);
    let stall_polls = StoredValue::new(0_u32);
    let auto_error_retries = StoredValue::new(0_u32);
    let needs_reconnect_on_play = StoredValue::new(false);
    let paused_since_ms = StoredValue::new(Option::<f64>::None);
    let pause_hold_canvas_ref = NodeRef::<html::Canvas>::new();
    let pause_hold_visible = RwSignal::new(false);
    let pause_hold_has_frame = StoredValue::new(false);
    let pause_hold_seq = StoredValue::new(0_u64);
    let pause_hold_time = StoredValue::new(Option::<f64>::None);

    let capture_pause_frame = move || {
        let Some(Some(v)) = video_ref.try_get_untracked() else {
            return;
        };
        let Some(Some(canvas)) = pause_hold_canvas_ref.try_get_untracked() else {
            return;
        };
        if v.ready_state() < 2 {
            return;
        }
        let vw = v.video_width();
        let vh = v.video_height();
        if vw == 0 || vh == 0 {
            return;
        }
        let scale = if vw > 1280 { 1280.0 / f64::from(vw) } else { 1.0 };
        let cw = ((f64::from(vw) * scale).round() as u32).max(2);
        let ch = ((f64::from(vh) * scale).round() as u32).max(2);
        if canvas.width() != cw {
            canvas.set_width(cw);
        }
        if canvas.height() != ch {
            canvas.set_height(ch);
        }
        if let Ok(Some(ctx_obj)) = canvas.get_context("2d")
            && let Ok(ctx) = ctx_obj.dyn_into::<web_sys::CanvasRenderingContext2d>()
            && ctx
                .draw_image_with_html_video_element_and_dw_and_dh(
                    &v,
                    0.0,
                    0.0,
                    f64::from(cw),
                    f64::from(ch),
                )
                .is_ok()
        {
            pause_hold_has_frame.set_value(true);
            pause_hold_time.set_value(Some(v.current_time()));
        }
    };

    let arm_pause_hold = move || {
        if !pause_hold_has_frame.get_value() {
            return;
        }
        let seq = pause_hold_seq
            .try_update_value(|n| {
                *n = n.wrapping_add(1);
                *n
            })
            .unwrap_or(1);
        pause_hold_visible.try_set(true);
        leptos::task::spawn_local(async move {
            TimeoutFuture::new(450).await;
            if pause_hold_seq.try_get_value() == Some(seq) {
                pause_hold_visible.try_set(false);
            }
        });
    };

    let stream_url = Memo::new(move |_| {
        let nonce = stream_reconnect_nonce.get();
        stream_info
            .get()
            .map(|s| {
                let base = format!("/api/stream/{}/{}", s.torrent_id, selected_file_id.get());
                if nonce == 0 {
                    base
                } else {
                    format!("{base}?r={nonce}")
                }
            })
            .unwrap_or_default()
    });

    let trigger_reconnect = Callback::new(move |(force, resume_playback): (bool, bool)| {
        let now_ms = js_sys::Date::now();
        if !force && now_ms - last_reconnect_ms.get_value() < 15_000.0 {
            return;
        }
        last_reconnect_ms.set_value(now_ms);
        needs_reconnect_on_play.set_value(false);
        let cur_time = video_ref
            .try_get_untracked()
            .flatten()
            .map(|v| v.current_time())
            .filter(|t| t.is_finite() && *t > 0.5)
            .or_else(|| current_time.try_get_untracked().filter(|t| *t > 0.5));
        if let Some(t) = cur_time {
            pending_seek.try_set(Some(t));
        }
        if resume_playback {
            arm_pause_hold();
        }
        should_autoplay.try_set(resume_playback);
        video_error.try_set(None);
        is_buffering.try_set(resume_playback);

        let info = stream_info.try_get_untracked().flatten();
        let launch_snap = launch.try_get_untracked().flatten();
        let fid = selected_file_id.try_get_untracked().unwrap_or(0);
        leptos::task::spawn_local(async move {
            let mut ok = false;
            if let Some(info) = info {
                if let Ok(updated) = api::reconnect_stream(info.torrent_id).await {
                    let _ = stream_info.try_update(|slot| {
                        if let Some(cur) = slot.as_mut() {
                            cur.download_speed_bps = updated.download_speed_bps;
                            cur.connected_peers = updated.connected_peers;
                            cur.state_label = updated.state_label;
                        }
                    });
                    ok = true;
                }
            }
            // If the torrent session vanished from memory, re-open it transparently from magnet_or_url.
            if !ok
                && let Some(ls) = launch_snap
                && !ls.magnet_or_url.trim().is_empty()
            {
                let req = miiru_shared::StartStreamRequest {
                    magnet_or_url: ls.magnet_or_url.clone(),
                    title: Some(ls.stream.name.clone()),
                    tracker_id: None,
                    page_url: None,
                    preferred_file_id: Some(fid),
                };
                if let Ok(restarted) = api::start_stream(&req).await {
                    let _ = stream_info.try_set(Some(restarted));
                }
            }
            let _ = stream_reconnect_nonce.try_update(|n| *n = n.wrapping_add(1));
        });
    });

    // Automatically recover stalled playback when browser network connectivity returns,
    // without ever auto-starting a video that the user left paused.
    {
        let on_online = window_event_listener(leptos::ev::online, move |_| {
            let wants_play = video_ref
                .try_get_untracked()
                .flatten()
                .is_some_and(|v| !v.paused())
                || should_autoplay.try_get_untracked() == Some(true);
            let stream_dropped = stream_info
                .try_get_untracked()
                .flatten()
                .is_some_and(|s| s.connected_peers == 0 && s.download_speed_bps == 0);
            if !wants_play {
                if stream_dropped || video_error.try_with_untracked(Option::is_some) == Some(true) {
                    needs_reconnect_on_play.set_value(true);
                }
                return;
            }
            let needs_recover = is_buffering.try_get_untracked() == Some(true)
                || video_error.try_with_untracked(Option::is_some) == Some(true)
                || stream_dropped;
            if needs_recover {
                trigger_reconnect.run((false, true));
            }
        });
        on_cleanup(move || on_online.remove());
    }

    let active_file_name = Memo::new(move |_| {
        let fid = selected_file_id.get();
        stream_info
            .get()
            .and_then(|s| s.files.into_iter().find(|f| f.file_id == fid).map(|f| f.name))
            .unwrap_or_else(|| "video".to_string())
    });

    let telemetry_resource = Memo::new(move |_| {
        let file_id = selected_file_id.get();
        let file_name = active_file_name.get();
        stream_info.with(|info| {
            let stream = info.as_ref()?;
            Some(miiru_shared::shinchoku::ActivityResource::video(
                &stream.info_hash,
                file_id,
                &file_name,
                0,
            ))
        })
    });
    let telemetry_anime = Memo::new(move |_| {
        stream_info.with(|info| {
            info.as_ref()
                .map(|stream| normalize_anime_group_key(&stream.name))
        })
    });
    let record_playback = telemetry::record_playback(
        saved_settings,
        telemetry_resource,
        video_ref,
        telemetry_anime,
    );
    let use_normalization = Memo::new(move |_| settings.with(|s| s.general.audio_normalization));
    let focus_gain = Signal::derive(move || {
        if airplane_active.get() && !airplane_focused.get() { 0.67 } else { 1.0 }
    });
    let normalize_audio = audio::normalization(video_ref, use_normalization, focus_gain);
    let observed_episode = Memo::new(move |_| {
        let resource = telemetry_resource.get()?;
        let stream = stream_info.get()?;
        Some(session::Episode {
            resource,
            anime_key: normalize_anime_group_key(&stream.name),
            anime_title: miiru_shared::clean_anime_title(&stream.name),
            episode: miiru_shared::parse_episode_number(&active_file_name.get()),
            season: miiru_shared::parse_season_number(&active_file_name.get())
                .or_else(|| miiru_shared::parse_season_number(&stream.name)),
        })
    });
    let episode_observation = RwSignal::new(None);
    let observe = session::record(session::Inputs {
        episode: observed_episode,
        settings: saved_settings,
        video: video_ref,
        primary: subtitle_track,
        secondary: secondary_subtitle_track,
        enabled: subtitles_enabled,
        show_secondary: show_secondary_sub,
        offset: subtitle_offset_ms,
        secondary_offset: secondary_subtitle_offset_ms,
        deck: anki_words,
        result: episode_observation,
    });
    use session::Event as ObservationEvent;
    use telemetry::PlaybackEvent;

    let primary_lookup = Memo::new(move |_| {
        subtitle_track.with(|track| {
            track
                .as_ref()
                .map(|t| CueLookup::new(&t.cues))
                .unwrap_or_default()
        })
    });
    let secondary_lookup = Memo::new(move |_| {
        secondary_subtitle_track.with(|track| {
            track
                .as_ref()
                .map(|t| CueLookup::new(&t.cues))
                .unwrap_or_default()
        })
    });
    let primary_time = move || {
        let ms = (current_time.get() * 1000.0).round() as i64;
        ms.saturating_add(subtitle_offset_ms.get())
    };
    let active_cues = Memo::new(move |_| -> Vec<SubtitleCue> {
        if !subtitles_enabled.get() {
            return Vec::new();
        }
        let Ok(time) = u64::try_from(primary_time()) else {
            return Vec::new();
        };
        subtitle_track.with(|track| {
            track
                .as_ref()
                .map(|t| {
                    primary_lookup
                        .get()
                        .active(&t.cues, time)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        })
    });

    let subtitle_css = Memo::new(move |_| settings.with(|s| s.subtitles.line_css()));
    let secondary_subtitle_css = Memo::new(move |_| {
        let size = settings.with(|s| (f64::from(s.subtitles.font_size_px) * 0.82).round().max(12.0));
        format!("{} font-size: {size}px;", subtitle_css.get())
    });
    let active_secondary_cues = Memo::new(move |_| -> Vec<SubtitleCue> {
        if !subtitles_enabled.get() || !show_secondary_sub.get() {
            return Vec::new();
        }
        secondary_subtitle_track.with(|track| {
            let Some(track) = track else {
                return Vec::new();
            };
            active_cues.with(|primary| {
                miiru_shared::secondary_cues_with_lookup(
                    &track.cues,
                    secondary_lookup.get(),
                    (current_time.get() * 1000.0).round() as u64,
                    secondary_subtitle_offset_ms.get(),
                    primary,
                    subtitle_offset_ms.get(),
                )
            })
        })
    });

    let is_current_cue_bookmarked = Memo::new(move |_| -> bool {
        let active = active_cues.get();
        if active.is_empty() {
            return false;
        }
        let pri_offset = subtitle_offset_ms.get();
        let bms = episode_bookmarks.get();
        active.iter().any(|cue| {
            let start_m = cue_media_time(cue.start_ms, pri_offset);
            bms.iter()
                .any(|b| b.sentence == cue.text && b.start_ms.abs_diff(start_m) <= 500)
        })
    });

    let transcript_position = Memo::new(move |_| {
        if !show_transcript.get() {
            return None;
        }
        subtitle_track.with(|track| {
            let cues = &track.as_ref()?.cues;
            let Ok(time) = u64::try_from(primary_time()) else {
                return (!cues.is_empty()).then_some(0);
            };
            let index = primary_lookup.get().follow(cues, time)?;
            if cues.get(index).is_some_and(|cue| cue.index == index) {
                Some(index)
            } else {
                cues.iter().position(|cue| cue.index == index)
            }
        })
    });

    // Chapter times already use the video clock. Subtitle-derived ranges need the subtitle offset.
    let subtitle_segments = Memo::new(move |_| {
        let track = subtitle_track.read();
        let Some(track) = track.as_ref() else { return Vec::new() };
        let dur_ms = (duration.get() * 1000.0).round().max(0.0) as u64;
        detect_op_ed_segments_for_duration(track, dur_ms)
    });
    let detected_skip_segments = Memo::new(move |_| {
        let mut segments: Vec<_> = chapters.with(|chapters| {
            chapters
                .iter()
                .filter_map(|chapter| {
                    Some(SkipSegment {
                        kind: chapter.skip_kind()?,
                        start_ms: chapter.start_ms,
                        end_ms: chapter.end_ms,
                    })
                })
                .collect()
        });
        let offset = subtitle_offset_ms.get();
        let has_opening = segments
            .iter()
            .any(|segment| segment.kind == SkipKind::Opening);
        let has_ending = segments
            .iter()
            .any(|segment| segment.kind == SkipKind::Ending);
        for seg in subtitle_segments.get() {
            if (seg.kind == SkipKind::Opening && has_opening)
                || (seg.kind == SkipKind::Ending && has_ending)
            {
                continue;
            }
            segments.push(SkipSegment {
                kind: seg.kind,
                start_ms: cue_media_time(seg.start_ms, offset),
                end_ms: cue_media_time(seg.end_ms, offset),
            });
        }
        segments
    });

    // Returns (kind, target_seek_ms, is_fallback_estimate) when an OP/ED skip modal should show on the left
    let active_skip_overlay = Memo::new(move |_| -> Option<(SkipKind, u64, bool)> {
        if episode_ended.get() {
            return None;
        }
        let now_ms = (current_time.get() * 1000.0).round().max(0.0) as u64;
        let dur_ms = (duration.get() * 1000.0).round().max(0.0) as u64;
        let segments = detected_skip_segments.get();

        let mut has_op = false;
        let mut has_ed = false;
        for seg in &segments {
            match seg.kind {
                SkipKind::Opening => has_op = true,
                SkipKind::Ending => has_ed = true,
            }
            let start_m = seg.start_ms;
            let end_m = seg.end_ms;
            let dismissed = match seg.kind {
                SkipKind::Opening => dismissed_op_skip.get(),
                SkipKind::Ending => dismissed_ed_skip.get(),
            };
            if !dismissed && now_ms >= start_m && now_ms.saturating_add(1500) < end_m {
                return Some((seg.kind, end_m, false));
            }
        }

        if dur_ms >= 600_000 {
            if !has_op
                && !dismissed_op_skip.get()
                && now_ms >= 10_000
                && now_ms <= 200_000
            {
                let target = (now_ms + 85_000).min(dur_ms.saturating_sub(5_000));
                return Some((SkipKind::Opening, target, true));
            }
            if !has_ed
                && !dismissed_ed_skip.get()
                && now_ms >= dur_ms.saturating_sub(125_000)
                && now_ms.saturating_add(12_000) < dur_ms
            {
                let target = dur_ms.saturating_sub(4_000);
                return Some((SkipKind::Ending, target, true));
            }
        }
        None
    });

    let enforce_loop_and_silence_ff_cb = Callback::new(move |()| {
        let Some(Some(v)) = video_ref.try_get_untracked() else {
            return;
        };
        let cur_sec = v.current_time();
        if current_time.try_get_untracked() != Some(cur_sec) {
            current_time.try_set(cur_sec);
        }
        let offset = subtitle_offset_ms.try_get_untracked().unwrap_or(0);

        // Enforce active single-cue loop
        let bounds = loop_cue.with_untracked(|cue| cue.as_ref().map(|c| (c.start_ms, c.end_ms)));
        if let Some((start_ms, end_ms)) = bounds {
            if !v.paused() {
                let start_sec = cue_media_time(start_ms, offset) as f64 / 1000.0;
                let end_sec = cue_media_time(end_ms, offset) as f64 / 1000.0;
                if cur_sec >= (end_sec - 0.04).max(start_sec)
                    || cur_sec + 0.15 < start_sec
                {
                    v.set_current_time(start_sec);
                    current_time.try_set(start_sec);
                }
            }
        }

        let prefs = settings.read_untracked();
        let gen_cfg = &prefs.general;
        let base_rate = playback_rate
            .try_get_untracked()
            .unwrap_or(gen_cfg.default_playback_rate);
        let is_looping = bounds.is_some();

        if !v.paused() && !is_looping && (gen_cfg.auto_skip_opening || gen_cfg.auto_skip_ending) {
            let now_ms = (cur_sec * 1000.0).round() as u64;
            let limit = (v.duration() * 1000.0).round() as u64;
            if let Some(end) = detected_skip_segments.with_untracked(|segments| {
                segments
                    .iter()
                    .filter_map(|seg| {
                        let enabled = match seg.kind {
                            SkipKind::Opening => gen_cfg.auto_skip_opening,
                            SkipKind::Ending => gen_cfg.auto_skip_ending,
                        };
                        let end = seg.end_ms.min(limit);
                        (enabled && now_ms >= seg.start_ms && now_ms.saturating_add(250) < end)
                            .then_some(end)
                    })
                    .max()
            }) {
                v.set_current_time(end as f64 / 1000.0);
                current_time.try_set(end as f64 / 1000.0);
                return;
            }
        }

        // Enforce auto-pause at the end of each subtitle cue
        if !v.paused() && !is_looping && gen_cfg.auto_pause_at_cue_end {
            let cur_media_ms = (cur_sec * 1000.0).round() as u64;
            let hold = subtitle_track.with_untracked(|track| {
                let cues = &track.as_ref()?.cues;
                let mut hold = None;
                autopause_state.try_update_untracked(|state| {
                    hold = step_auto_pause_at_cue_end(cues, cur_media_ms, offset, state);
                });
                hold
            });
            if let Some(hold_ms) = hold {
                let hold_sec = hold_ms as f64 / 1000.0;
                v.set_current_time(hold_sec);
                current_time.try_set(hold_sec);
                let _ = v.pause();
                is_playing.try_set(false);
                controls_visible.try_set(true);
                if auto_ff_rate.try_get_untracked().flatten().is_some() {
                    auto_ff_rate.try_set(None);
                }
                if (v.playback_rate() - base_rate).abs() > 0.02 {
                    v.set_playback_rate(base_rate);
                }
                return;
            }
        }

        // Enforce Watch Together catch-up or fast-forward over long non-dialogue gaps
        let (wt_rate, silence_rate) = if !v.paused() && !is_looping {
            let wt_r = wt_catchup_rate.try_get_untracked().flatten();
            let sil_r = if wt_r.is_none() {
                subtitle_track.with_untracked(|track| {
                    let track = track.as_ref()?;
                    let cur_media_ms = (cur_sec * 1000.0).round() as u64;
                    let duration_ms =
                        (duration.try_get_untracked().unwrap_or(0.0) * 1000.0).round() as u64;
                    subtitle_segments.with_untracked(|segments| {
                        compute_auto_playback_rate(
                            track,
                            segments,
                            cur_media_ms,
                            offset,
                            duration_ms,
                            gen_cfg,
                        )
                    })
                })
            } else {
                None
            };
            (wt_r, sil_r)
        } else {
            (None, None)
        };
        let auto_rate = wt_rate.or(silence_rate);

        if let Some(target_rate) = auto_rate {
            if wt_rate.is_some() {
                auto_ff_from_silence.try_set(false);
            } else if silence_rate.is_some() {
                auto_ff_from_silence.try_set(true);
            }
            let cur_rate = v.playback_rate();
            let stepped = if (target_rate - cur_rate).abs() <= 0.16 {
                target_rate
            } else if target_rate > cur_rate {
                (cur_rate + 0.35).min(target_rate)
            } else {
                (cur_rate - 0.30).max(target_rate)
            };
            if (cur_rate - stepped).abs() > 0.02 {
                v.set_playback_rate(stepped);
            }
            if auto_ff_rate
                .try_get_untracked()
                .flatten()
                .is_none_or(|prev| (prev - stepped).abs() > 0.02)
            {
                auto_ff_rate.try_set(Some(stepped));
            }
        } else {
            let was_auto_ff = auto_ff_rate.try_get_untracked().flatten().is_some();
            let was_silence_ff = auto_ff_from_silence.try_get_untracked().unwrap_or(false);
            if was_auto_ff {
                // Only back up on cue openings when exiting silence fast-forward (never Watch Together catch-up).
                if was_silence_ff {
                    if let Some(track) = subtitle_track.try_get_untracked().flatten() {
                        let cur_sub_ms = ((cur_sec * 1000.0).round() as i64).saturating_add(offset);
                        if cur_sub_ms >= 0 {
                            let sub_u = cur_sub_ms as u64;
                            if let Some(cue) = track
                                .cues
                                .iter()
                                .find(|c| sub_u >= c.start_ms && sub_u <= c.start_ms.saturating_add(750))
                            {
                                let media_cue_start_ms =
                                    (cue.start_ms as i64 - offset).max(0) as u64;
                                let target_back_sec =
                                    (media_cue_start_ms.saturating_sub(200)) as f64 / 1000.0;
                                if target_back_sec + 0.08 < cur_sec {
                                    v.set_current_time(target_back_sec);
                                    current_time.try_set(target_back_sec);
                                }
                            }
                        }
                    }
                }
                auto_ff_from_silence.try_set(false);
                auto_ff_rate.try_set(None);
            }
            let cur_rate = v.playback_rate();
            if (cur_rate - base_rate).abs() > 0.02 {
                let eased_down = if cur_rate > base_rate + 0.35 {
                    (cur_rate - 0.45).max(base_rate)
                } else {
                    base_rate
                };
                v.set_playback_rate(eased_down);
            }
        }
    });

    let subtitle_revision = Memo::new(move |_| {
        track_version.track();
        let mut bytes = [0; 16];
        window().crypto().ok()?.get_random_values_with_u8_array(&mut bytes).ok()?;
        Some(format!("{:032x}", u128::from_be_bytes(bytes)))
    });
    let send_heartbeat_now = move || {
        sync_launch_snapshot();
        let Some(fid) = selected_file_id.try_get_untracked() else {
            return;
        };
        let Some((torrent_id, info_hash, title, file_name)) = stream_info.try_with_untracked(|info| {
            let info = info.as_ref()?;
            let name = info.files.iter().find(|f| f.file_id == fid).map_or(&info.name, |f| &f.name);
            Some((info.torrent_id, info.info_hash.clone(), info.name.clone(), name.clone()))
        }).flatten() else {
            return;
        };
        let subtitle_sync = subtitle_revision.try_get_untracked().flatten().map(|revision| {
            if heartbeat::can_reuse(&info_hash, fid, &revision) {
                PlaybackSubtitleSync::Reuse(revision)
            } else {
                PlaybackSubtitleSync::Full(revision)
            }
        });
        let (sub_data, sec_sub_data) = if matches!(subtitle_sync, Some(PlaybackSubtitleSync::Reuse(_))) {
            (None, None)
        } else {
            (subtitle_track.try_get_untracked().flatten(), secondary_subtitle_track.try_get_untracked().flatten())
        };
        let hb = PlaybackHeartbeat {
            user_id: None,
            torrent_id,
            info_hash,
            torrent_title: title,
            file_id: fid,
            file_name,
            magnet_or_url: magnet_or_url.try_get_untracked().unwrap_or_default(),
            position_sec: current_time.try_get_untracked().unwrap_or(0.0),
            duration_sec: duration.try_get_untracked().unwrap_or(0.0),
            playback_rate: playback_rate.try_get_untracked().unwrap_or(1.0),
            is_playing: is_playing.try_get_untracked().unwrap_or(false),
            subtitle_track: sub_data.as_ref().map(|t| t.label.clone()),
            subtitle_track_data: sub_data,
            subtitle_offset_ms: subtitle_offset_ms.try_get_untracked().unwrap_or(0),
            secondary_subtitle_track: sec_sub_data.as_ref().map(|t| t.label.clone()),
            secondary_subtitle_track_data: sec_sub_data,
            secondary_subtitle_offset_ms: secondary_subtitle_offset_ms
                .try_get_untracked()
                .unwrap_or(0),
        };
        heartbeat::enqueue(PlaybackHeartbeatRequest { heartbeat: hb, subtitle_sync }, sessions);
    };

    // Keep launch snapshot updated and clear hovered/recent cues whenever subtitle track changes
    {
        let recent_cues = recent_cues.clone();
        Effect::new(move |_| {
            subtitle_track.track();
            let _ = subtitle_offset_ms.get();
            secondary_subtitle_track.track();
            let _ = secondary_subtitle_offset_ms.get();
            last_hovered_cue.try_set(None);
            if let Ok(mut guard) = recent_cues.lock() {
                guard.clear();
            }
            autopause_state.try_set(AutoPauseCueState::default());
            sync_launch_tracks();
            sync_launch_snapshot();
        });
    }

    // Record active cues with timestamps so auto-mining matches lines even after playback moves on
    {
        let recent_cues = recent_cues.clone();
        Effect::new(move |_| {
            let cues = active_cues.get();
            if cues.is_empty() {
                return;
            }
            let t_ms = (current_time.try_get_untracked().unwrap_or(0.0) * 1000.0)
                .round()
                .max(0.0) as u64;
            if let Ok(mut buf) = recent_cues.lock() {
                for cue in cues {
                    record_recent_cue(&mut buf, cue, t_ms);
                }
            }
        });
    }

    let is_youtube = Memo::new(move |_| {
        stream_info.with(|s| {
            s.as_ref().is_some_and(|i| {
                i.state_label == "YouTube" || i.info_hash.starts_with("yt-")
            })
        })
    });

    // Auto-fetch subtitles for the active episode when enabled in General preferences (or always for YouTube)
    {
        let last_auto_fetched_fid = last_auto_fetched_fid.clone();
        Effect::new(move |_| {
            let Some(info) = stream_info.get() else {
                return;
            };
            let fid = selected_file_id.get();
            {
                let mut guard = last_auto_fetched_fid.lock().unwrap();
                if *guard == Some((info.torrent_id, fid)) {
                    return;
                }
                *guard = Some((info.torrent_id, fid));
            }

            let is_yt = info.state_label == "YouTube" || info.info_hash.starts_with("yt-");
            if is_yt {
                let tid = info.torrent_id;
                embedded_busy.try_set(true);
                leptos::task::spawn_local(async move {
                    if let Ok(resp) = api::fetch_embedded_subtitles(tid, fid, None).await {
                        embedded_list.try_set(resp.available_tracks);
                        if let Some(track) = resp.loaded_track {
                            if subtitle_track
                                .try_with_untracked(Option::is_none)
                                .unwrap_or(true)
                                && selected_file_id.try_get_untracked() == Some(fid)
                            {
                                subtitle_track.try_set(Some(track));
                                subtitles_enabled.try_set(true);
                                send_heartbeat_now();
                            }
                        }
                    }
                    embedded_busy.try_set(false);
                });
                return;
            }

            if subtitle_track
                .try_with_untracked(Option::is_some)
                .unwrap_or(false)
            {
                return;
            }

            let cfg = settings.get_untracked();
            if !cfg.general.auto_fetch_subtitles {
                return;
            }

            let tid = info.torrent_id;
            let fname = info
                .files
                .iter()
                .find(|f| f.file_id == fid)
                .map(|f| f.name.clone())
                .unwrap_or_else(|| info.name.clone());
            let target_ep = parse_episode_number(&fname);
            let target_season = parse_season_number(&fname);
            let search_queries = suggest_anime_search_queries(&info.name, Some(&fname));
            let context_name = format!("{} {}", info.name, fname);
            let video_dur_sec = duration.try_get_untracked().unwrap_or(0.0);
            let try_jimaku = info.state_label != "Offline"
                && cfg.subtitles.jimaku_enabled
                && !cfg.subtitles.jimaku_api_key.trim().is_empty();
            let try_embedded = cfg.subtitles.auto_load_japanese;

            leptos::task::spawn_local(async move {
                let mut loaded_from_jimaku = false;
                if try_jimaku {
                    if let Some(track) = fetch_best_jimaku_track(
                        &search_queries,
                        &context_name,
                        target_season,
                        target_ep,
                        video_dur_sec,
                        jimaku_entries,
                        jimaku_selected_entry,
                        jimaku_files,
                    )
                    .await
                    {
                        if subtitle_track
                            .try_with_untracked(Option::is_none)
                            .unwrap_or(true)
                            && selected_file_id.try_get_untracked() == Some(fid)
                        {
                            subtitle_track.try_set(Some(track));
                            subtitles_enabled.try_set(true);
                            send_heartbeat_now();
                            loaded_from_jimaku = true;
                        }
                    }
                }

                if !loaded_from_jimaku
                    && try_embedded
                    && subtitle_track
                        .try_with_untracked(Option::is_none)
                        .unwrap_or(true)
                {
                    if let Ok(resp) = api::fetch_embedded_subtitles(tid, fid, None).await {
                        embedded_list.try_set(resp.available_tracks);
                        if let Some(track) = resp.loaded_track {
                            if subtitle_track
                                .try_with_untracked(Option::is_none)
                                .unwrap_or(true)
                                && selected_file_id.try_get_untracked() == Some(fid)
                            {
                                subtitle_track.try_set(Some(track));
                                subtitles_enabled.try_set(true);
                                send_heartbeat_now();
                            }
                        }
                    }
                }
            });
        });
    }

    // Replace mismatched Jimaku tracks (e.g. TV-sponsor CC files) once video duration is known
    {
        let last_dur_checked_track = last_dur_checked_track.clone();
        Effect::new(move |_| {
            let dur = duration.get();
            let Some(track) = subtitle_track.get() else {
                return;
            };
            let Some(info) = stream_info.try_get_untracked().flatten() else {
                return;
            };
            let Some(fid) = selected_file_id.try_get_untracked() else {
                return;
            };
            if info.state_label == "Offline"
                || !track.id.starts_with("jimaku-")
                || !track_exceeds_video_duration(&track, dur)
            {
                return;
            }
            let check_key = (fid, track.id.clone());
            {
                let mut guard = last_dur_checked_track.lock().unwrap();
                if guard.as_ref() == Some(&check_key) {
                    return;
                }
                *guard = Some(check_key);
            }

            let cfg = settings.get_untracked();
            if !cfg.subtitles.jimaku_enabled || cfg.subtitles.jimaku_api_key.trim().is_empty() {
                return;
            }
            let fname = info
                .files
                .iter()
                .find(|f| f.file_id == fid)
                .map(|f| f.name.clone())
                .unwrap_or_else(|| info.name.clone());
            let target_ep = parse_episode_number(&fname);
            let target_season = parse_season_number(&fname);
            let search_queries = suggest_anime_search_queries(&info.name, Some(&fname));
            let context_name = format!("{} {}", info.name, fname);
            let bad_id = track.id;

            leptos::task::spawn_local(async move {
                if let Some(candidate) = fetch_best_jimaku_track(
                    &search_queries,
                    &context_name,
                    target_season,
                    target_ep,
                    dur,
                    jimaku_entries,
                    jimaku_selected_entry,
                    jimaku_files,
                )
                .await
                {
                    if candidate.id != bad_id
                        && selected_file_id.try_get_untracked() == Some(fid)
                        && subtitle_track
                            .try_get_untracked()
                            .flatten()
                            .is_some_and(|cur| cur.id == bad_id)
                    {
                        subtitle_track.try_set(Some(candidate));
                        subtitles_enabled.try_set(true);
                        send_heartbeat_now();
                    }
                }
            });
        });
    }

    let mining_busy = RwSignal::new(false);
    let mining_status = RwSignal::new(Option::<(bool, String)>::None);
    let mining_action_state = RwSignal::new(PlayerActionState::Idle);
    let notification_state = RwSignal::new(Option::<PlayerNotificationState>::None);
    let notification_seq = Arc::new(AtomicU64::new(0));
    let active_mining_notif_id = Arc::new(AtomicU64::new(0));
    let mining_status_seq = Arc::new(AtomicU64::new(0));
    let mining_queue = Arc::new(Mutex::new(VecDeque::<MiningCaptureRequest>::new()));
    let enqueued_auto_notes = Arc::new(Mutex::new(BTreeSet::<u64>::new()));
    let show_mining_toast = {
        let mining_status_seq = mining_status_seq.clone();
        let notification_seq = notification_seq.clone();
        let active_mining_notif_id = active_mining_notif_id.clone();
        Callback::new(move |(ok, msg): (bool, String)| {
            let seq = mining_status_seq.fetch_add(1, Ordering::Relaxed) + 1;
            mining_status.try_set(Some((ok, msg.clone())));
            let notif_id = {
                let pending_id = active_mining_notif_id.swap(0, Ordering::Relaxed);
                if pending_id > 0 {
                    pending_id
                } else {
                    notification_seq.fetch_add(1, Ordering::Relaxed) + 1
                }
            };
            let timeout_ms = if ok { 2200 } else { 4200 };
            let status = if ok {
                PlayerNotificationStatus::Success
            } else {
                PlayerNotificationStatus::Error
            };
            notification_state.try_set(Some(
                PlayerNotificationState::new(notif_id, status, msg)
                    .with_auto_dismiss_ms(timeout_ms),
            ));
            let seq_ref = mining_status_seq.clone();
            leptos::task::spawn_local(async move {
                TimeoutFuture::new(timeout_ms).await;
                if seq_ref.load(Ordering::Relaxed) == seq {
                    mining_status.try_set(None);
                    mining_action_state.try_set(PlayerActionState::Idle);
                }
            });
        })
    };
    // Drain mining requests one at a time in strict FIFO order so back-to-back cards never race.
    let enqueue_mining_request = {
        let mining_queue = mining_queue.clone();
        let notification_seq = notification_seq.clone();
        let active_mining_notif_id = active_mining_notif_id.clone();
        Callback::new(move |req: MiningCaptureRequest| {
            let was_idle = mining_busy.try_get_untracked() == Some(false);
            mining_queue.lock().unwrap().push_back(req);
            if !was_idle {
                return;
            }
            mining_busy.try_set(true);
            mining_action_state.try_set(PlayerActionState::Pending);
            mining_status.try_set(None);
            let notif_id = notification_seq.fetch_add(1, Ordering::Relaxed) + 1;
            active_mining_notif_id.store(notif_id, Ordering::Relaxed);
            notification_state.try_set(Some(PlayerNotificationState::new(
                notif_id,
                PlayerNotificationStatus::Pending,
                "Updating last card…",
            )));
            let queue_task = mining_queue.clone();
            leptos::task::spawn_local(async move {
                loop {
                    if mining_busy.is_disposed() {
                        return;
                    }
                    let next = queue_task.lock().unwrap().pop_front();
                    let Some(req) = next else {
                        break;
                    };
                    let status = match api::request_mining_capture(&req).await {
                        Ok(result) => {
                            deck_refetch.try_update(|n| *n += 1);
                            let word_label = result
                                .mined_word
                                .as_ref()
                                .map(|mw| mw.word.clone())
                                .filter(|w| !w.trim().is_empty());
                            if let Some(mw) = result.mined_word.clone() {
                                mined_words.try_update(|list| {
                                    list.retain(|item| item.id != mw.id && item.note_id != mw.note_id);
                                    list.insert(0, mw);
                                });
                            }
                            if let (Some(rid), Some(card)) =
                                (wt_room_id.try_get_untracked().flatten(), result.shared_card.clone())
                            {
                                let cfg_wt = settings.get_untracked().watch_together;
                                if settings.with_untracked(AppSettings::watch_together_configured) {
                                    leptos::task::spawn_local(async move {
                                        let _ = api::share_watch_together_mined_word(
                                            &rid,
                                            &ShareMinedWordRequest {
                                                client_id: api::effective_watch_together_client_id(&cfg_wt.client_id),
                                                miner_name: cfg_wt.display_name,
                                                card,
                                            },
                                        )
                                        .await;
                                    });
                                }
                            }
                            if airplane_active.try_get_untracked() == Some(true) {
                                airplane_feedback_seq.try_update(|seq| *seq += 1);
                                if let Some(seq) = airplane_feedback_seq.try_get_untracked() {
                                    airplane_feedback.try_set(Some((seq, result.updated_fields > 0,
                                        if result.updated_fields > 0 { "Anki updated".into() } else { "Anki unchanged".into() })));
                                }
                            }
                            if result.updated_fields == 0 {
                                (true, "Anki unchanged".to_string())
                            } else if let Some(w) = word_label {
                                (true, format!("Anki synced: {w}"))
                            } else {
                                (true, format!("Anki updated ({} fields)", result.updated_fields))
                            }
                        }
                        Err(message) => {
                            if airplane_active.try_get_untracked() == Some(true) {
                                airplane_feedback_seq.try_update(|seq| *seq += 1);
                                if let Some(seq) = airplane_feedback_seq.try_get_untracked() {
                                    airplane_feedback.try_set(Some((seq, false, message.clone())));
                                }
                            }
                            (false, message)
                        }
                    };
                    if mining_busy.is_disposed() {
                        return;
                    }
                    mining_action_state.try_set(if status.0 {
                        PlayerActionState::Success
                    } else {
                        PlayerActionState::Error
                    });
                    let _ = show_mining_toast.try_run(status);
                }
                if !mining_busy.is_disposed() {
                    mining_busy.try_set(false);
                }
            });
        })
    };
    let mine_cue_cb = Callback::new(
        move |(cue, at_ms, target_note_id, is_auto, refresh_leech_media): (
            SubtitleCue,
            Option<u64>,
            Option<u64>,
            bool,
            bool,
        )| {
            if !is_auto {
                bump_controls();
            }
            let Some(Some(info)) = stream_info.try_get_untracked() else {
                return;
            };
            let offset = subtitle_offset_ms.try_get_untracked().unwrap_or(0);
            let start_ms = cue_media_time(cue.start_ms, offset);
            let mut end_ms = cue_media_time(cue.end_ms, offset);
            if let Some(Some(video)) = video_ref.try_get_untracked() {
                let duration_sec = video.duration();
                if duration_sec.is_finite() && duration_sec > 0.0 {
                    end_ms = end_ms.min((duration_sec * 1000.0).round() as u64);
                }
            }
            if end_ms <= start_ms {
                let _ = show_mining_toast.try_run((false, "Cue is outside the video timeline.".into()));
                return;
            }
            let screenshot_ms = at_ms
                .unwrap_or_else(|| start_ms + (end_ms - start_ms) / 2)
                .clamp(start_ms, end_ms - 1);
            // Auto-enrichment inspects notes directly rather than trusting whatever browser text happens to be selected.
            let word = (!is_auto && !refresh_leech_media)
                .then(selected_subtitle_text)
                .flatten()
                .filter(|text| cue.text.contains(text.as_str()));
            let req = MiningCaptureRequest {
                torrent_id: info.torrent_id,
                file_id: selected_file_id.try_get_untracked().unwrap_or(0),
                start_ms,
                end_ms,
                screenshot_ms,
                sentence: cue.text,
                word,
                note_id: target_note_id,
                speaker: cue.speaker,
                refresh_leech_media,
                local_hour: Some(js_sys::Date::new_0().get_hours()),
            };

            observe.run(ObservationEvent::Mining(screenshot_ms as f64 / 1000.0));
            enqueue_mining_request.run(req);
        },
    );

    let mine_cue =
        move |cue: SubtitleCue, at_ms: Option<u64>, target_note_id: Option<u64>, is_auto: bool| {
            let _ = mine_cue_cb.try_run((cue, at_ms, target_note_id, is_auto, false));
        };

    let leech_words = Memo::new(move |_| {
        anki_words.with(|state| {
            let mut words = BTreeMap::<String, AnkiWord>::new();
            if let Ok(Some(cards)) = state {
                for card in cards
                    .iter()
                    .filter(|card| card.kind == CardKind::Leech && card.can_refresh)
                {
                    let key = card.word.to_lowercase();
                    if words.get(&key).is_none_or(|current| {
                        (card.lapses, card.note_id) > (current.lapses, current.note_id)
                    }) {
                        words.insert(key, card.clone());
                    }
                }
            }
            words
        })
    });
    let shown_leeches = StoredValue::new(BTreeSet::<(usize, u64, u64)>::new());
    Effect::new(move |_| {
        let fid = selected_file_id.get();
        if !is_playing.get()
            || !settings.with(|s| {
                [MiningField::Screenshot, MiningField::Audio]
                    .iter()
                    .any(|key| {
                        s.mining
                            .fields
                            .get(key)
                            .is_some_and(|mapping| !mapping.field.is_empty())
                    })
            })
        {
            return;
        }
        let cues = active_cues.get();
        let segmenter = WordSegmenter::new();
        let candidate = leech_words.with(|leeches| {
            if leeches.is_empty() {
                return None;
            }
            cues.into_iter().find_map(|cue| {
                let tokens = segmenter.words(&cue.text);
                let card = tokens
                    .iter()
                    .filter_map(|token| leeches.get(token))
                    .max_by_key(|card| card.lapses)?;
                let key = (fid, cue.start_ms, card.note_id);
                if shown_leeches.with_value(|shown| shown.contains(&key)) {
                    return None;
                }
                Some((key, cue, card.clone()))
            })
        });
        if let Some((key, cue, card)) = candidate {
            shown_leeches.update_value(|shown| {
                shown.insert(key);
            });
            let now_ms = (current_time.get_untracked() * 1000.0).round() as u64;
            notices.show(Notice {
                message: format!("Leech in this line: {}", card.word),
                action: Some(NoticeAction {
                    label: "Replace screenshot & audio".into(),
                    callback: Callback::new(move |()| {
                        if selected_file_id.try_get_untracked() == Some(fid) {
                            let _ = mine_cue_cb.try_run((
                                cue.clone(),
                                Some(now_ms),
                                Some(card.note_id),
                                false,
                                true,
                            ));
                        }
                    }),
                }),
            });
        }
    });

    let bookmark_cue_cb = Callback::new(move |(cue, at_ms): (SubtitleCue, Option<u64>)| {
        let Some(Some(info)) = stream_info.try_get_untracked() else {
            return;
        };
        let fid = selected_file_id.try_get_untracked().unwrap_or(0);
        let fname = info
            .files
            .iter()
            .find(|f| f.file_id == fid)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| info.name.clone());
        let pri_offset = subtitle_offset_ms.try_get_untracked().unwrap_or(0);
        let start_ms = cue_media_time(cue.start_ms, pri_offset);
        let end_ms = cue_media_time(cue.end_ms, pri_offset).max(start_ms + 1);
        let timestamp_ms = at_ms.unwrap_or(start_ms).clamp(start_ms, end_ms);
        let sec_track = secondary_subtitle_track.try_get_untracked().flatten();
        let sec_offset = secondary_subtitle_offset_ms
            .try_get_untracked()
            .unwrap_or(0);
        let secondary_text =
            find_secondary_text_for_cue(sec_track.as_ref(), sec_offset, &cue, pri_offset);

        let req = CreateBookmarkRequest {
            info_hash: info.info_hash,
            torrent_title: info.name,
            file_id: fid,
            file_name: fname.clone(),
            episode_number: parse_episode_number(&fname),
            start_ms,
            end_ms,
            timestamp_ms,
            sentence: cue.text,
            secondary_text,
        };
        leptos::task::spawn_local(async move {
            match api::save_bookmark(&req).await {
                Ok(saved) => {
                    bookmarks.try_update(|list| {
                        list.retain(|b| b.id != saved.id);
                        list.insert(0, saved);
                    });
                    let _ = show_mining_toast.try_run((true, "Bookmarked".into()));
                }
                Err(e) => {
                    let _ = show_mining_toast.try_run((false, e));
                }
            }
        });
    });

    let bookmark_cue = move |cue: SubtitleCue, at_ms: Option<u64>| {
        let _ = bookmark_cue_cb.try_run((cue, at_ms));
    };

    let bookmark_current_cb = {
        let recent_cues = recent_cues.clone();
        Callback::new(move |()| {
            let cues = active_cues.try_get_untracked().unwrap_or_default();
            let hovered = last_hovered_cue.try_get_untracked().flatten();
            let selection = selected_subtitle_text();
            let cur_ms = (current_time.try_get_untracked().unwrap_or(0.0) * 1000.0)
                .round()
                .max(0.0) as u64;
            let pri_offset = subtitle_offset_ms.try_get_untracked().unwrap_or(0);

            let cue = selection
                .as_deref()
                .and_then(|word| cues.iter().find(|cue| cue.text.contains(word)))
                .cloned()
                .or_else(|| cues.first().cloned())
                .or_else(|| {
                    hovered
                        .as_ref()
                        .filter(|h| selection.as_deref().is_none_or(|w| h.text.contains(w)))
                        .cloned()
                })
                .or_else(|| {
                    recent_cues.lock().ok().and_then(|buf| {
                        buf.iter()
                            .rev()
                            .find(|(c, _)| {
                                let end_m = cue_media_time(c.end_ms, pri_offset);
                                cur_ms <= end_m.saturating_add(3000)
                            })
                            .map(|(c, _)| c.clone())
                    })
                })
                .or_else(|| {
                    let track = subtitle_track.try_get_untracked().flatten()?;
                    let target = (cur_ms as i64).saturating_add(pri_offset).max(0) as u64;
                    track
                        .cues
                        .iter()
                        .rev()
                        .find(|c| c.start_ms <= target && target <= c.end_ms.saturating_add(3000))
                        .cloned()
                });

            if let Some(cue) = cue {
                bookmark_cue(cue, Some(cur_ms));
            } else {
                let _ = show_mining_toast.try_run((false, "No active cue to bookmark".into()));
            }
        })
    };

    let bookmark_current_cue = move || {
        let _ = bookmark_current_cb.try_run(());
    };

    let persist_player_settings_cb = Callback::new(move |(updated, toast_msg): (AppSettings, String)| {
        leptos::task::spawn_local(async move {
            if let Ok(saved) = api::save_settings(&updated).await {
                saved_settings.try_set(saved.clone());
                settings.try_set(saved);
            }
            let _ = show_mining_toast.try_run((true, toast_msg));
        });
    });

    let toggle_blur_subtitles = move || {
        bump_controls();
        let next_blur = !settings.with_untracked(|s| s.subtitles.blur_subtitles);
        settings.update(|s| s.subtitles.blur_subtitles = next_blur);
        let msg = if next_blur {
            "Subtitles blurred".to_string()
        } else {
            "Blur off".to_string()
        };
        if !saved_settings.with_untracked(|s| s.watch_together.client_id.trim().is_empty()) {
            let mut to_persist = saved_settings.get_untracked();
            to_persist.subtitles.blur_subtitles = next_blur;
            let _ = persist_player_settings_cb.try_run((to_persist, msg));
        } else {
            let _ = show_mining_toast.try_run((true, msg));
        }
    };

    let toggle_auto_pause_at_cue_end = move || {
        bump_controls();
        let next_ap = !settings.with_untracked(|s| s.general.auto_pause_at_cue_end);
        settings.update(|s| s.general.auto_pause_at_cue_end = next_ap);
        autopause_state.try_set(AutoPauseCueState::default());
        let msg = if next_ap {
            "Auto-pause cue end: On".to_string()
        } else {
            "Auto-pause cue end: Off".to_string()
        };
        if !saved_settings.with_untracked(|s| s.watch_together.client_id.trim().is_empty()) {
            let mut to_persist = saved_settings.get_untracked();
            to_persist.general.auto_pause_at_cue_end = next_ap;
            let _ = persist_player_settings_cb.try_run((to_persist, msg));
        } else {
            let _ = show_mining_toast.try_run((true, msg));
        }
    };

    let toggle_pitch_black_borders = move || {
        bump_controls();
        let next = !settings.with_untracked(|s| s.general.pitch_black_video_borders);
        settings.update(|s| s.general.pitch_black_video_borders = next);
        let msg = if next {
            "Pitch-black video borders: On".to_string()
        } else {
            "Pitch-black video borders: Off".to_string()
        };
        let mut to_persist = saved_settings.get_untracked();
        to_persist.general.pitch_black_video_borders = next;
        let _ = persist_player_settings_cb.try_run((to_persist, msg));
    };

    let mine_current = move || {
        bump_controls();
        let cues = active_cues.try_get_untracked().unwrap_or_default();
        let hovered = last_hovered_cue.try_get_untracked().flatten();
        let selection = selected_subtitle_text();
        let cue = selection
            .as_deref()
            .and_then(|word| cues.iter().find(|cue| cue.text.contains(word)))
            .or_else(|| cues.first())
            .or_else(|| {
                hovered.as_ref().filter(|h| {
                    selection
                        .as_deref()
                        .is_none_or(|word| h.text.contains(word))
                })
            });
        if let Some(cue) = cue {
            let time_ms = video_ref
                .try_get_untracked()
                .flatten()
                .map(|v| (v.current_time() * 1000.0).round() as u64);
            mine_cue(cue.clone(), time_ms, None, false);
        } else if mining_busy.try_get_untracked() == Some(false) {
            let _ = show_mining_toast.try_run((
                false,
                "Choose a cue in the transcript or wait for a subtitle.".into(),
            ));
        }
    };

    let push_wt_room_cb = Callback::new(move |(use_pin, regenerate_pin): (bool, bool)| {
        let Some(Some(info)) = stream_info.try_get_untracked() else {
            return;
        };
        let fid = selected_file_id.try_get_untracked().unwrap_or(0);
        let fname = info
            .files
            .iter()
            .find(|f| f.file_id == fid)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| info.name.clone());
        if !settings.with_untracked(AppSettings::watch_together_configured) {
            wt_error.try_set(Some(
                "Set up Watch together in Settings → Watch together.".to_string(),
            ));
            return;
        }
        let mag = magnet_or_url.try_get_untracked().unwrap_or_default();
        let fallback_mag = if mag.is_empty() {
            format!("magnet:?xt=urn:btih:{}", info.info_hash)
        } else {
            mag
        };
        let sub_data = subtitle_track.try_get_untracked().flatten();
        let sec_sub_data = secondary_subtitle_track.try_get_untracked().flatten();
        let cfg_wt = settings.get_untracked().watch_together;
        let effective_cid = api::effective_watch_together_client_id(&cfg_wt.client_id);
        let req = CreateWatchTogetherRoomRequest {
            room_id: wt_room_id.try_get_untracked().flatten(),
            host_client_id: effective_cid,
            host_name: cfg_wt.display_name,
            torrent_title: info.name,
            anime_title: None,
            cover_url: None,
            magnet_or_url: fallback_mag,
            info_hash: info.info_hash,
            file_id: fid,
            file_name: fname,
            position_sec: current_time.try_get_untracked().unwrap_or(0.0),
            duration_sec: duration.try_get_untracked().unwrap_or(0.0),
            is_playing: is_playing.try_get_untracked().unwrap_or(false),
            playback_rate: playback_rate.try_get_untracked().unwrap_or(1.0),
            subtitle_track: sub_data.as_ref().map(|t| t.label.clone()),
            subtitle_track_data: sub_data,
            subtitle_offset_ms: subtitle_offset_ms.try_get_untracked().unwrap_or(0),
            secondary_subtitle_track: sec_sub_data.as_ref().map(|t| t.label.clone()),
            secondary_subtitle_track_data: sec_sub_data,
            secondary_subtitle_offset_ms: secondary_subtitle_offset_ms
                .try_get_untracked()
                .unwrap_or(0),
            use_pin,
            regenerate_pin,
        };
        wt_busy.try_set(true);
        wt_error.try_set(None);
        leptos::task::spawn_local(async move {
            match api::create_watch_together_room(&req).await {
                Ok(resp) => {
                    wt_is_host.try_set(true);
                    wt_room_id.try_set(Some(resp.room_id));
                    wt_use_pin.try_set(resp.has_pin);
                    wt_pin_code.try_set(resp.pin_code);
                    wt_participant_count.try_set(resp.room.participant_count);
                    last_wt_sync_ms.try_set(0);
                    sync_launch_snapshot();
                }
                Err(e) => {
                    wt_error.try_set(Some(e));
                }
            }
            wt_busy.try_set(false);
        });
    });

    // Background polling loop (60ms tick):
    // - Every 60ms: enforce cue loop, auto-pause at cue end, & non-dialogue fast-forward timing precision
    // - Every ~480ms (ticks % 8): check controls auto-hide timeout
    // - Every ~960ms (ticks % 16): check AnkiConnect for newly created Yomitan notes if auto_update_new_notes is on
    // - Every ~2400ms (ticks % 40): poll torrent swarm status + send server playback heartbeat
    let alive = Arc::new(AtomicBool::new(true));
    {
        let alive_bg = alive.clone();
        let _last_activity_bg = last_activity_ms.clone();
        let anki_baseline_bg = anki_baseline.clone();
        let enqueued_auto_notes_bg = enqueued_auto_notes.clone();
        let recent_cues_bg = recent_cues.clone();
        let switching_ep_bg = switching_episode.clone();
        let anki_backoff_until_ms = Arc::new(AtomicU64::new(0));
        let anki_fail_streak = Arc::new(AtomicU64::new(0));
        leptos::task::spawn_local(async move {
            let mut ticks = 0u64;
            while alive_bg.load(Ordering::Relaxed) {
                TimeoutFuture::new(60).await;
                if !alive_bg.load(Ordering::Relaxed) || stream_info.is_disposed() {
                    break;
                }
                ticks += 1;

                let _ = enforce_loop_and_silence_ff_cb.try_run(());

                // Auto-hide controls is now managed natively by aikyatchi's MediaPlayer (`auto_hide_ms`).
                if ticks % 16 == 1 {
                    let now_poll_ms = js_sys::Date::now() as u64;
                    let backoff_until = anki_backoff_until_ms.load(Ordering::Relaxed);
                    if now_poll_ms >= backoff_until
                        && anki_check_in_flight.try_get_untracked() == Some(false)
                        && stream_info.with_untracked(Option::is_some)
                        && let Some((deck_snap, model_snap)) = settings.with_untracked(|s| {
                            let mining = &s.mining;
                            (mining.auto_update_new_notes && !mining.deck.is_empty()
                                && !mining.model.is_empty()
                                && mining.fields.values().any(|m| !m.field.is_empty()))
                                .then(|| (mining.deck.clone(), mining.model.clone()))
                        })
                        && (subtitle_track.with_untracked(Option::is_some)
                            || (airplane_active.try_get_untracked() == Some(true)
                                && anki_baseline_bg.lock().unwrap().as_ref()
                                    .is_none_or(|(deck, _)| deck != &deck_snap)))
                    {
                        anki_check_in_flight.try_set(true);
                        let after_id = anki_baseline_bg
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|(d, id)| (d == &deck_snap && *id > 0).then_some(*id));
                        let anki_baseline_task = anki_baseline_bg.clone();
                        let enqueued_auto_notes_task = enqueued_auto_notes_bg.clone();
                        let recent_cues_task = recent_cues_bg.clone();
                        let backoff_until_task = anki_backoff_until_ms.clone();
                        let fail_streak_task = anki_fail_streak.clone();
                        leptos::task::spawn_local(async move {
                            let res = api::fetch_latest_anki_note(after_id).await;
                            if anki_check_in_flight.is_disposed() {
                                return;
                            }
                            anki_check_in_flight.try_set(false);
                            match res {
                                Ok(latest) if !latest.anki_reachable => {
                                    let streak = fail_streak_task.fetch_add(1, Ordering::Relaxed) + 1;
                                    let delay_ms = match streak {
                                        1 => 5_000,
                                        2 => 15_000,
                                        3 => 30_000,
                                        _ => 60_000,
                                    };
                                    backoff_until_task.store(
                                        (js_sys::Date::now() as u64).saturating_add(delay_ms),
                                        Ordering::Relaxed,
                                    );
                                    return;
                                }
                                Err(_) => {
                                    let streak = fail_streak_task.fetch_add(1, Ordering::Relaxed) + 1;
                                    let delay_ms = match streak {
                                        1 => 5_000,
                                        2 => 15_000,
                                        3 => 30_000,
                                        _ => 60_000,
                                    };
                                    backoff_until_task.store(
                                        (js_sys::Date::now() as u64).saturating_add(delay_ms),
                                        Ordering::Relaxed,
                                    );
                                    return;
                                }
                                Ok(latest) => {
                                    fail_streak_task.store(0, Ordering::Relaxed);
                                    backoff_until_task.store(0, Ordering::Relaxed);
                                let cfg_now = settings.get_untracked().mining;
                                if cfg_now.deck != deck_snap {
                                    *anki_baseline_task.lock().unwrap() = None;
                                    enqueued_auto_notes_task.lock().unwrap().clear();
                                    return;
                                }
                                let nid = latest.note_id.unwrap_or(0);
                                let prev = anki_baseline_task.lock().unwrap().clone();
                                match prev {
                                    None => {
                                        *anki_baseline_task.lock().unwrap() = Some((deck_snap, nid));
                                        enqueued_auto_notes_task.lock().unwrap().clear();
                                    }
                                    Some((ref d, _)) if d != &deck_snap => {
                                        *anki_baseline_task.lock().unwrap() = Some((deck_snap, nid));
                                        enqueued_auto_notes_task.lock().unwrap().clear();
                                    }
                                    Some((_, prev_id)) => {
                                        let candidates = if !latest.new_notes.is_empty() {
                                            latest.new_notes
                                        } else if nid > prev_id {
                                            latest
                                                .model_name
                                                .clone()
                                                .map(|model_name| {
                                                    vec![PendingAnkiNote {
                                                        note_id: nid,
                                                        model_name,
                                                        already_enriched: latest.already_enriched,
                                                        field_texts: latest.field_texts.clone(),
                                                    }]
                                                })
                                                .unwrap_or_default()
                                        } else {
                                            Vec::new()
                                        };
                                        let max_seen = candidates
                                            .iter()
                                            .map(|n| n.note_id)
                                            .fold(nid, u64::max)
                                            .max(prev_id);
                                        *anki_baseline_task.lock().unwrap() =
                                            Some((deck_snap, max_seen));
                                        if !candidates.is_empty() {
                                            let cur_ms = (current_time
                                                .try_get_untracked()
                                                .unwrap_or(0.0)
                                                * 1000.0)
                                                .round()
                                                .max(0.0)
                                                as u64;
                                            let hovered =
                                                last_hovered_cue.try_get_untracked().flatten();
                                            let active = active_cues
                                                .try_get_untracked()
                                                .unwrap_or_default();
                                            let recent = recent_cues_task.lock().unwrap().clone();
                                            for note in candidates {
                                                if note.note_id <= prev_id
                                                    || note.already_enriched
                                                    || note.model_name != model_snap
                                                {
                                                    continue;
                                                }
                                                let first_seen = enqueued_auto_notes_task
                                                    .lock()
                                                    .unwrap()
                                                    .insert(note.note_id);
                                                if !first_seen {
                                                    continue;
                                                }
                                                if let Some((cue, matched_ms)) = pick_cue_for_note(
                                                    &note.field_texts,
                                                    hovered.as_ref(),
                                                    &active,
                                                    &recent,
                                                    cur_ms,
                                                ) {
                                                    let _ = mine_cue_cb.try_run((
                                                        cue,
                                                        matched_ms,
                                                        Some(note.note_id),
                                                        true,
                                                        false,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                                }
                            }
                        });
                    }
                }

                {
                    let now_wt_ms = js_sys::Date::now() as u64;
                    let last_sync = last_wt_sync_ms.try_get_untracked().unwrap_or(0);
                    let started_at = wt_sync_started_ms.try_get_untracked().unwrap_or(0);
                    let sync_idle_or_timed_out =
                        started_at == 0 || now_wt_ms.saturating_sub(started_at) > 6_000;
                    if now_wt_ms.saturating_sub(last_sync) >= 1_000 && sync_idle_or_timed_out {
                        if let (Some(rid), Some(Some(info))) = (
                            wt_room_id.try_get_untracked().flatten(),
                            stream_info.try_get_untracked(),
                        ) {
                            let cfg_wt = settings.get_untracked().watch_together;
                            if settings.with_untracked(AppSettings::watch_together_configured) {
                                last_wt_sync_ms.try_set(now_wt_ms);
                                wt_sync_started_ms.try_set(now_wt_ms);
                                let raw_cfg_cid = cfg_wt.client_id.trim().to_string();
                                let effective_cid = api::effective_watch_together_client_id(&cfg_wt.client_id);
                                let display_name_wt = cfg_wt.display_name.clone();
                                let (pos_sec, dur_sec, playing_now, rate_now) =
                                    if let Some(Some(v)) = video_ref.try_get_untracked() {
                                        (
                                            v.current_time(),
                                            if v.duration().is_finite() { v.duration() } else { 0.0 },
                                            !v.paused(),
                                            v.playback_rate(),
                                        )
                                    } else {
                                        (
                                            current_time.try_get_untracked().unwrap_or(0.0),
                                            duration.try_get_untracked().unwrap_or(0.0),
                                            is_playing.try_get_untracked().unwrap_or(false),
                                            playback_rate.try_get_untracked().unwrap_or(1.0),
                                        )
                                    };
                                let last_ev = wt_latest_event_id.try_get_untracked().unwrap_or(0);
                                let sync_req = SyncWatchTogetherRoomRequest {
                                    client_id: effective_cid.clone(),
                                    display_name: display_name_wt.clone(),
                                    position_sec: pos_sec,
                                    duration_sec: dur_sec,
                                    is_playing: playing_now,
                                    playback_rate: rate_now,
                                    last_event_id: last_ev,
                                };
                                let info_hash_snap = info.info_hash.clone();
                                let info_name_snap = info.name.clone();
                                leptos::task::spawn_local(async move {
                                    let res = api::sync_watch_together_room(&rid, &sync_req).await;
                                    if wt_sync_started_ms.is_disposed() {
                                        return;
                                    }
                                    wt_sync_started_ms.try_set(0);
                                    match res {
                                        Ok(sync) => {
                                            let is_self_cid = |cid: &str| -> bool {
                                                cid == effective_cid
                                                    || (!raw_cfg_cid.is_empty()
                                                        && (cid == raw_cfg_cid
                                                            || cid.starts_with(&format!("{raw_cfg_cid}-"))))
                                            };

                                            wt_participant_count.try_set(sync.participant_count);

                                            // Apply client-side catch-up hysteresis + cooldown so playback stabilizes cleanly
                                            let next_wt_rate = if !playing_now || sync.participant_count <= 1 {
                                                wt_catching_up.try_set(false);
                                                None
                                            } else {
                                                let was_catching = wt_catching_up.try_get_untracked().unwrap_or(false);
                                                let cooldown_until = wt_catchup_cooldown_until_ms.try_get_untracked().unwrap_or(0);
                                                let in_cooldown = now_wt_ms < cooldown_until;
                                                let lag = sync.lag_sec;
                                                if was_catching {
                                                    if lag <= 0.20 || (sync.recommended_playback_rate.is_none() && lag < 0.45) {
                                                        wt_catching_up.try_set(false);
                                                        wt_catchup_cooldown_until_ms.try_set(now_wt_ms + 3_500);
                                                        None
                                                    } else {
                                                        let ramp = ((lag - 0.20) / 3.0).clamp(0.0, 1.0);
                                                        let r = 1.10 + ramp * 0.40;
                                                        Some((r * 20.0).round() / 20.0)
                                                    }
                                                } else {
                                                    let enter_threshold = if in_cooldown { 1.35 } else { 0.80 };
                                                    if lag >= enter_threshold {
                                                        wt_catching_up.try_set(true);
                                                        let ramp = ((lag - enter_threshold) / 3.0).clamp(0.0, 1.0);
                                                        let r = 1.12 + ramp * 0.38;
                                                        Some((r * 20.0).round() / 20.0)
                                                    } else {
                                                        None
                                                    }
                                                }
                                            };
                                            wt_catchup_rate.try_set(next_wt_rate);

                                            wt_latest_event_id.try_update(|cur| {
                                                *cur = (*cur).max(sync.latest_event_id);
                                            });

                                            // Notify once per >20s pause episode per peer
                                            let active_paused_ids: BTreeSet<String> = sync
                                                .peers_paused_over_20s
                                                .iter()
                                                .map(|p| p.client_id.clone())
                                                .collect();
                                            wt_notified_paused_peers.update_value(|notified| {
                                                notified.retain(|id| active_paused_ids.contains(id));
                                                for peer in &sync.peers_paused_over_20s {
                                                    if !is_self_cid(&peer.client_id)
                                                        && notified.insert(peer.client_id.clone())
                                                    {
                                                        notices.show(Notice {
                                                            message: format!(
                                                                "{} paused for {}s — playback is too far apart",
                                                                peer.display_name, peer.paused_seconds
                                                            ),
                                                            action: None,
                                                        });
                                                    }
                                                }
                                            });

                                            // Consume silent position beacons and normal mined cards
                                            let mut regular_events = Vec::new();
                                            for ev in sync.new_mined_events {
                                                let is_new = wt_seen_event_ids
                                                    .try_update_value(|seen| seen.insert(ev.event_id))
                                                    .unwrap_or(false);
                                                if !is_new {
                                                    continue;
                                                }
                                                if ev.card.word == "__wt_pos__" {
                                                    if !is_self_cid(&ev.miner_client_id) {
                                                        wt_peer_beacons.try_update_value(|map| {
                                                            map.insert(
                                                                ev.miner_client_id.clone(),
                                                                WatchTogetherParticipant {
                                                                    client_id: ev.miner_client_id.clone(),
                                                                    display_name: ev.miner_name.clone(),
                                                                    position_sec: ev.card.timestamp_ms as f64 / 1000.0,
                                                                    is_playing: ev.card.reading.as_deref() != Some("0"),
                                                                },
                                                            );
                                                        });
                                                    }
                                                    continue;
                                                }
                                                regular_events.push(ev);
                                            }

                                            let peer_list: Vec<WatchTogetherParticipant> = if !sync.participants.is_empty() {
                                                sync.participants
                                                    .into_iter()
                                                    .filter(|p| !is_self_cid(&p.client_id))
                                                    .collect()
                                            } else if sync.participant_count <= 1 {
                                                wt_peer_beacons.try_update_value(|map| map.clear());
                                                Vec::new()
                                            } else {
                                                let paused_map: BTreeSet<String> = sync
                                                    .peers_paused_over_20s
                                                    .iter()
                                                    .map(|p| p.client_id.clone())
                                                    .collect();
                                                let mut merged: Vec<WatchTogetherParticipant> = wt_peer_beacons
                                                    .try_with_value(|map| {
                                                        map.values()
                                                            .filter(|p| !is_self_cid(&p.client_id))
                                                            .cloned()
                                                            .map(|mut p| {
                                                                if paused_map.contains(&p.client_id) {
                                                                    p.is_playing = false;
                                                                }
                                                                p
                                                            })
                                                            .collect()
                                                    })
                                                    .unwrap_or_default();
                                                if merged.is_empty()
                                                    && (sync.leader_position_sec - pos_sec).abs() >= 1.2
                                                {
                                                    merged.push(WatchTogetherParticipant {
                                                        client_id: "peer-leader".to_string(),
                                                        display_name: "Partner".to_string(),
                                                        position_sec: sync.leader_position_sec,
                                                        is_playing: sync.leader_is_playing,
                                                    });
                                                }

                                                // Broadcast silent position beacon for older Watch Together servers
                                                let last_b_ms = last_wt_beacon_ms.try_get_untracked().unwrap_or(0);
                                                let jumped_or_toggled = last_wt_beacon_pos
                                                    .try_with_value(|prev| {
                                                        prev.is_none_or(|(p, pl)| {
                                                            (p - pos_sec).abs() > 1.5 || pl != playing_now
                                                        })
                                                    })
                                                    .unwrap_or(true);
                                                if jumped_or_toggled || now_wt_ms.saturating_sub(last_b_ms) >= 2_200 {
                                                    last_wt_beacon_ms.try_set(now_wt_ms);
                                                    last_wt_beacon_pos.set_value(Some((pos_sec, playing_now)));
                                                    let beacon_rid = rid.clone();
                                                    let beacon_cid = effective_cid.clone();
                                                    let beacon_name = display_name_wt.clone();
                                                    let beacon_card = SharedMinedCard {
                                                        word: "__wt_pos__".to_string(),
                                                        reading: Some(if playing_now { "1" } else { "0" }.to_string()),
                                                        definition: None,
                                                        sentence: String::new(),
                                                        sentence_translation: None,
                                                        word_audio_filename: None,
                                                        word_audio_base64: None,
                                                        audio_filename: None,
                                                        audio_base64: None,
                                                        screenshot_filename: None,
                                                        screenshot_base64: None,
                                                        screenshot_format: None,
                                                        source: None,
                                                        speaker: None,
                                                        anime_title: String::new(),
                                                        torrent_title: String::new(),
                                                        info_hash: String::new(),
                                                        file_id: 0,
                                                        file_name: String::new(),
                                                        episode_number: None,
                                                        timestamp_ms: (pos_sec * 1000.0).round().max(0.0) as u64,
                                                        tags: Vec::new(),
                                                        extra_fields: BTreeMap::new(),
                                                    };
                                                    leptos::task::spawn_local(async move {
                                                        let _ = api::share_watch_together_mined_word(
                                                            &beacon_rid,
                                                            &ShareMinedWordRequest {
                                                                client_id: beacon_cid,
                                                                miner_name: beacon_name,
                                                                card: beacon_card,
                                                            },
                                                        )
                                                        .await;
                                                    });
                                                }
                                                merged
                                            };

                                            // Offer one-click sync if delay to another user exceeds 1 minute
                                            let far_peers: Vec<(String, String, f64, f64)> = {
                                                let mut found: Vec<(String, String, f64, f64)> = peer_list
                                                    .iter()
                                                    .filter_map(|p| {
                                                        let diff = (p.position_sec - pos_sec).abs();
                                                        (diff > 45.0).then(|| {
                                                            (
                                                                p.client_id.clone(),
                                                                p.display_name.clone(),
                                                                p.position_sec,
                                                                diff,
                                                            )
                                                        })
                                                    })
                                                    .collect();
                                                if found.is_empty()
                                                    && sync.participant_count > 1
                                                    && (sync.leader_position_sec - pos_sec).abs() > 45.0
                                                {
                                                    found.push((
                                                        "peer-leader".to_string(),
                                                        "Partner".to_string(),
                                                        sync.leader_position_sec,
                                                        (sync.leader_position_sec - pos_sec).abs(),
                                                    ));
                                                }
                                                found
                                            };
                                            let still_far_ids: BTreeSet<String> = far_peers
                                                .iter()
                                                .map(|(id, _, _, _)| id.clone())
                                                .collect();
                                            wt_notified_far_delay.update_value(|notified| {
                                                notified.retain(|id| still_far_ids.contains(id));
                                                if let Some((pid, pname, target_pos, diff_sec)) = far_peers
                                                    .into_iter()
                                                    .filter(|(_, _, _, d)| *d > 60.0)
                                                    .max_by(|a, b| a.3.total_cmp(&b.3))
                                                {
                                                    if notified.insert(pid) {
                                                        let dir = if target_pos > pos_sec {
                                                            "ahead"
                                                        } else {
                                                            "behind"
                                                        };
                                                        let target_fmt = format_duration_sec(target_pos);
                                                        let diff_fmt = format_duration_sec(diff_sec);
                                                        notices.show(Notice {
                                                            message: format!(
                                                                "{pname} is {diff_fmt} {dir} ({target_fmt})"
                                                            ),
                                                            action: Some(NoticeAction {
                                                                label: format!("Sync to {target_fmt}"),
                                                                callback: Callback::new(move |()| {
                                                                    autopause_state.try_set(AutoPauseCueState::default());
                                                                    wt_catching_up.try_set(false);
                                                                    wt_catchup_rate.try_set(None);
                                                                    if let Some(Some(v)) = video_ref.try_get_untracked() {
                                                                        let clamped = target_pos.max(0.0);
                                                                        v.set_current_time(clamped);
                                                                        current_time.try_set(clamped);
                                                                        last_wt_sync_ms.try_set(0);
                                                                        send_heartbeat_now();
                                                                    }
                                                                }),
                                                            }),
                                                        });
                                                    }
                                                }
                                            });

                                            wt_participants.try_set(peer_list);

                                            // Show Steal notification for newly mined cards from peers
                                            for ev in regular_events {
                                                let word_cmp = ev.card.word.trim().to_string();
                                                let already_in_deck = anki_words.with_untracked(|state| {
                                                    state
                                                        .as_ref()
                                                        .ok()
                                                        .and_then(|opt| opt.as_deref())
                                                        .is_some_and(|list| {
                                                            list.iter().any(|w| {
                                                                w.word.eq_ignore_ascii_case(&word_cmp)
                                                            })
                                                        })
                                                });
                                                let msg = if already_in_deck {
                                                    format!(
                                                        "{} mined \"{}\" (already in your deck)",
                                                        ev.miner_name, ev.card.word
                                                    )
                                                } else {
                                                    format!(
                                                        "{} mined a word: {}",
                                                        ev.miner_name, ev.card.word
                                                    )
                                                };
                                                let card_to_steal = ev.card.clone();
                                                notices.show(Notice {
                                                    message: msg,
                                                    action: Some(NoticeAction {
                                                        label: "Steal".into(),
                                                        callback: Callback::new(move |()| {
                                                            let card = card_to_steal.clone();
                                                            leptos::task::spawn_local(async move {
                                                                match api::steal_mined_card(&MiningStealRequest { card }).await {
                                                                    Ok(stolen) => {
                                                                        deck_refetch.try_update(|n| *n += 1);
                                                                        if let Some(mw) = stolen.mined_word {
                                                                            mined_words.try_update(|list| {
                                                                                list.retain(|item| item.id != mw.id && item.note_id != mw.note_id);
                                                                                list.insert(0, mw);
                                                                            });
                                                                        }
                                                                        let toast = if stolen.already_in_deck {
                                                                            format!(
                                                                                "Copied '{}' to {} (already in deck)",
                                                                                stolen.word, stolen.deck
                                                                            )
                                                                        } else {
                                                                            format!(
                                                                                "Stole card '{}' to {}",
                                                                                stolen.word, stolen.deck
                                                                            )
                                                                        };
                                                                        let _ = show_mining_toast.try_run((true, toast));
                                                                    }
                                                                    Err(err) => {
                                                                        let _ = show_mining_toast.try_run((false, err));
                                                                    }
                                                                }
                                                            });
                                                        }),
                                                    }),
                                                });
                                            }
                                        }
                                        Err(err) => {
                                            let lower = err.to_ascii_lowercase();
                                            if err.contains("404") || lower.contains("not found") {
                                                if wt_is_host.try_get_untracked().unwrap_or(false) {
                                                    let use_pin = wt_use_pin.try_get_untracked().unwrap_or(false);
                                                    let _ = push_wt_room_cb.try_run((use_pin, false));
                                                } else {
                                                    let cid_rejoin = effective_cid.clone();
                                                    let name_rejoin = display_name_wt.clone();
                                                    leptos::task::spawn_local(async move {
                                                        if let Ok(rooms) = api::fetch_watch_together_rooms().await {
                                                            if let Some(matching) = rooms.into_iter().find(|r| {
                                                                !r.has_pin
                                                                    && ((!info_hash_snap.is_empty() && r.info_hash == info_hash_snap)
                                                                        || r.torrent_title == info_name_snap)
                                                            }) {
                                                                if let Ok(joined) = api::join_watch_together_room(
                                                                    &matching.room_id,
                                                                    &JoinWatchTogetherRoomRequest {
                                                                        client_id: cid_rejoin,
                                                                        display_name: name_rejoin,
                                                                        pin_code: None,
                                                                    },
                                                                )
                                                                .await
                                                                {
                                                                    wt_room_id.try_set(Some(joined.room_id));
                                                                    wt_participant_count.try_set(joined.participant_count);
                                                                    wt_latest_event_id.try_set(joined.latest_event_id);
                                                                    last_wt_sync_ms.try_set(0);
                                                                    return;
                                                                }
                                                            }
                                                        }
                                                        wt_participant_count.try_set(1);
                                                        wt_participants.try_set(Vec::new());
                                                    });
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                }

                if ticks % 40 == 0 {
                    if let Some(Some(info)) = stream_info.try_get_untracked() {
                        if let Ok(updated) = api::fetch_stream_status(info.torrent_id).await {
                            if stream_info.is_disposed() {
                                break;
                            }
                            let actively_playing = video_ref
                                .try_get_untracked()
                                .flatten()
                                .is_some_and(|v| !v.paused());
                            let stalled = updated.connected_peers == 0
                                && updated.download_speed_bps == 0
                                && updated.state_label.eq_ignore_ascii_case("live")
                                && ((actively_playing
                                    && is_buffering.try_get_untracked() == Some(true))
                                    || should_autoplay.try_get_untracked() == Some(true));
                            if stalled {
                                let count = stall_polls.try_update_value(|n| {
                                    *n = n.saturating_add(1);
                                    *n
                                });
                                // After ~12s of 0 peers + 0 B/s while actively playing/buffering, kick the torrent session.
                                if count == Some(6) || count == Some(18) {
                                    trigger_reconnect.run((false, true));
                                }
                            } else {
                                let _ = stall_polls.try_set_value(0);
                            }
                            stream_info.try_update(|slot| {
                                if let Some(cur) = slot.as_mut() {
                                    cur.download_speed_bps = updated.download_speed_bps;
                                    cur.uploaded_bytes = updated.uploaded_bytes;
                                    cur.downloaded_bytes = updated.downloaded_bytes;
                                    cur.connected_peers = updated.connected_peers;
                                    cur.state_label = updated.state_label;
                                }
                            });
                        }
                        if let Some(Some(v)) = video_ref.try_get_untracked() {
                            current_time.try_set(v.current_time());
                            let known_dur = stream_info
                                .try_get_untracked()
                                .flatten()
                                .and_then(|s| s.duration_sec)
                                .unwrap_or(0.0);
                            let dur = v.duration();
                            let best_dur = if dur.is_finite() && dur > 0.0 {
                                dur.max(known_dur)
                            } else {
                                known_dur
                            };
                            if best_dur > 0.0 {
                                duration.try_set(best_dur);
                            }
                            is_playing.try_set(!v.paused());
                        }
                        if !switching_ep_bg.load(Ordering::Relaxed) {
                            send_heartbeat_now();
                        }
                    }
                }
            }
        });
        let alive_drop = alive.clone();
        on_cleanup(move || {
            alive_drop.store(false, Ordering::Relaxed);
            sync_launch_tracks();
            send_heartbeat_now();
            let cid = api::effective_watch_together_client_id(&settings.get_untracked().watch_together.client_id);
            if let Some(rid) = wt_room_id.try_get_untracked().flatten() {
                leptos::task::spawn_local(async move {
                    let _ = api::leave_watch_together_room(&rid, Some(&cid)).await;
                });
            }
        });
    }

    // Video actions
    let toggle_play = move || {
        bump_controls();
        if let Some(Some(v)) = video_ref.try_get_untracked() {
            if v.paused() {
                episode_ended.try_set(false);
                if needs_reconnect_on_play.get_value() {
                    trigger_reconnect.run((true, true));
                    last_wt_sync_ms.try_set(0);
                    send_heartbeat_now();
                    return;
                }
                let long_pause = paused_since_ms
                    .get_value()
                    .is_some_and(|since| js_sys::Date::now() - since >= 15_000.0);
                if long_pause || v.ready_state() < 3 {
                    arm_pause_hold();
                }
                let _ = v.play();
                is_playing.try_set(true);
            } else {
                should_autoplay.try_set(false);
                let _ = v.pause();
                is_playing.try_set(false);
            }
            last_wt_sync_ms.try_set(0);
            send_heartbeat_now();
        }
    };

    let seek_by = move |delta: f64| {
        bump_controls();
        autopause_state.try_set(AutoPauseCueState::default());
        if let Some(v) = video_ref.get_untracked() {
            let dur = v.duration();
            let max_t = if dur.is_finite() && dur > 0.0 {
                dur
            } else {
                f64::MAX
            };
            let next = (v.current_time() + delta).clamp(0.0, max_t);
            v.set_current_time(next);
            current_time.set(next);
            last_wt_sync_ms.try_set(0);
            send_heartbeat_now();
        }
    };

    let seek_to = move |pos: f64| {
        bump_controls();
        autopause_state.try_set(AutoPauseCueState::default());
        if let Some(v) = video_ref.get_untracked() {
            let clamped = pos.max(0.0);
            v.set_current_time(clamped);
            current_time.set(clamped);
            last_wt_sync_ms.try_set(0);
            send_heartbeat_now();
        }
    };

    let jump_cue = move |direction: i32| {
        bump_controls();
        let Some(track) = subtitle_track.get_untracked() else {
            return;
        };
        if track.cues.is_empty() {
            return;
        }
        let now_ms = ((current_time.get_untracked() * 1000.0).round() as i64
            + subtitle_offset_ms.get_untracked())
        .max(0) as u64;

        let target_cue = if direction < 0 {
            track
                .cues
                .iter()
                .rev()
                .find(|c| c.start_ms + 350 < now_ms)
                .or_else(|| track.cues.first())
        } else {
            track
                .cues
                .iter()
                .find(|c| c.start_ms > now_ms + 50)
                .or_else(|| track.cues.last())
        };

        if let Some(cue) = target_cue {
            let target_sec =
                ((cue.start_ms as i64 - subtitle_offset_ms.get_untracked()).max(0) as f64) / 1000.0;
            seek_to(target_sec);
        }
    };

    let replay_previous_cue = move || {
        bump_controls();
        let Some(track) = subtitle_track.get_untracked() else {
            return;
        };
        if track.cues.is_empty() {
            return;
        }
        let target_cue = if let Some(lc) = loop_cue.try_get_untracked().flatten() {
            Some(lc)
        } else {
            let now_ms = ((current_time.get_untracked() * 1000.0).round() as i64
                + subtitle_offset_ms.get_untracked())
            .max(0) as u64;
            track
                .cues
                .iter()
                .rev()
                .find(|c| c.start_ms + 350 < now_ms)
                .or_else(|| track.cues.first())
                .cloned()
        };
        if let Some(cue) = target_cue {
            let offset = subtitle_offset_ms.get_untracked();
            let target_sec = cue_media_time(cue.start_ms, offset) as f64 / 1000.0;
            seek_to(target_sec);
            if let Some(Some(v)) = video_ref.try_get_untracked() {
                if v.paused() {
                    let _ = v.play();
                    is_playing.try_set(true);
                }
            }
        }
    };

    let toggle_loop_cue = move || {
        bump_controls();
        if loop_cue.try_get_untracked().flatten().is_some() {
            loop_cue.try_set(None);
            let _ = show_mining_toast.try_run((true, "Loop off".into()));
            return;
        }
        let Some(track) = subtitle_track.try_get_untracked().flatten() else {
            return;
        };
        if track.cues.is_empty() {
            return;
        }
        let offset = subtitle_offset_ms.try_get_untracked().unwrap_or(0);
        let now_ms = ((current_time.try_get_untracked().unwrap_or(0.0) * 1000.0).round() as i64
            + offset)
            .max(0) as u64;

        let target = active_cues
            .try_get_untracked()
            .unwrap_or_default()
            .into_iter()
            .next()
            .or_else(|| {
                track
                    .cues
                    .iter()
                    .rev()
                    .find(|c| c.start_ms <= now_ms)
                    .cloned()
            })
            .or_else(|| track.cues.first().cloned());

        if let Some(cue) = target {
            let start_sec = cue_media_time(cue.start_ms, offset) as f64 / 1000.0;
            let end_sec = cue_media_time(cue.end_ms, offset) as f64 / 1000.0;
            loop_cue.try_set(Some(cue));
            let cur = current_time.try_get_untracked().unwrap_or(0.0);
            if cur < start_sec || cur >= end_sec {
                seek_to(start_sec);
            }
            if let Some(Some(v)) = video_ref.try_get_untracked() {
                if v.paused() {
                    let _ = v.play();
                    is_playing.try_set(true);
                }
            }
        }
    };

    let sync_cue_to_current_time = move |cue_start_ms: u64| {
        bump_controls();
        let cur_ms = (current_time.try_get_untracked().unwrap_or(0.0) * 1000.0)
            .round()
            .max(0.0) as i64;
        let new_offset = cue_start_ms as i64 - cur_ms;
        subtitle_offset_ms.try_set(new_offset);
        send_heartbeat_now();
        let _ = show_mining_toast.try_run((
            true,
            format!("Synced {:+.2}s", new_offset as f64 / 1000.0),
        ));
    };

    let sync_current_or_nearest_cue = move || {
        let Some(track) = subtitle_track.try_get_untracked().flatten() else {
            return;
        };
        if track.cues.is_empty() {
            return;
        }
        let cur_ms = (current_time.try_get_untracked().unwrap_or(0.0) * 1000.0)
            .round()
            .max(0.0) as i64;
        let old_offset = subtitle_offset_ms.try_get_untracked().unwrap_or(0);
        let adjusted_ms = (cur_ms + old_offset).max(0) as u64;
        let candidate = active_cues
            .try_get_untracked()
            .unwrap_or_default()
            .into_iter()
            .next()
            .or_else(|| {
                track
                    .cues
                    .iter()
                    .min_by_key(|c| c.start_ms.abs_diff(adjusted_ms))
                    .cloned()
            });
        if let Some(cue) = candidate {
            sync_cue_to_current_time(cue.start_ms);
        }
    };

    let toggle_mute = move || {
        bump_controls();
        if let Some(v) = video_ref.get_untracked() {
            let next = !v.muted();
            v.set_muted(next);
            is_muted.set(next);
        }
    };

    let adjust_volume = move |delta: f64| {
        bump_controls();
        if let Some(v) = video_ref.get_untracked() {
            let next = (v.volume() + delta).clamp(0.0, 1.0);
            v.set_volume(next);
            v.set_muted(next == 0.0);
            volume.set(next);
            is_muted.set(next == 0.0);
        }
    };

    let feedback_state = RwSignal::new(Option::<PlayerFeedbackState>::None);
    let feedback_seq = RwSignal::new(0_u64);
    let push_feedback = move |event: PlayerFeedbackEvent| {
        let id = feedback_seq.get_untracked().wrapping_add(1);
        feedback_seq.set(id);
        feedback_state.set(Some(PlayerFeedbackState { id, event }));
    };

    let toggle_fullscreen = move || {
        bump_controls();
        is_fullscreen.update(|active| *active = !*active);
    };

    let switch_ep_cb = {
        let last_auto_fetched_fid = last_auto_fetched_fid.clone();
        let recent_cues = recent_cues.clone();
        let switching_episode = switching_episode.clone();
        Callback::new(move |(fid, explicit_seek): (usize, Option<f64>)| {
            if selected_file_id.try_get_untracked() == Some(fid) {
                if let Some(sec) = explicit_seek {
                    episode_ended.try_set(false);
                    seek_to(sec);
                }
                return;
            }
            send_heartbeat_now();
            switching_episode.store(true, Ordering::Relaxed);
            let info_hash = stream_info
                .try_get_untracked()
                .flatten()
                .map(|s| s.info_hash)
                .unwrap_or_default();
            let fname = stream_info
                .try_get_untracked()
                .flatten()
                .and_then(|s| s.files.into_iter().find(|f| f.file_id == fid).map(|f| f.name))
                .unwrap_or_default();
            if let Some(ep) = parse_episode_number(&fname) {
                jimaku_episode.try_set(ep.to_string());
            }

            episode_ended.try_set(false);
            notices.clear();
            should_autoplay.try_set(true);
            show_mined_modal.try_set(false);
            show_bookmarks_modal.try_set(false);
            loop_cue.try_set(None);
            auto_ff_rate.try_set(None);
            autopause_state.try_set(AutoPauseCueState::default());
            dismissed_op_skip.try_set(false);
            dismissed_ed_skip.try_set(false);
            selected_file_id.try_set(fid);
            current_time.try_set(explicit_seek.unwrap_or(0.0));
            duration.try_set(0.0);
            pending_seek.try_set(explicit_seek);
            subtitle_track.try_set(None);
            subtitle_offset_ms.try_set(0);
            secondary_subtitle_track.try_set(None);
            secondary_subtitle_offset_ms.try_set(0);
            secondary_key_held.try_set(false);
            secondary_btn_held.try_set(false);
            secondary_pinned.try_set(false);
            video_error.try_set(None);
            if let Ok(mut guard) = last_auto_fetched_fid.lock() {
                *guard = None;
            }
            last_hovered_cue.try_set(None);
            if let Ok(mut guard) = recent_cues.lock() {
                guard.clear();
            }

            let switching_done = switching_episode.clone();
            leptos::task::spawn_local(async move {
                // Allow Leptos to apply the updated `src` attribute to `<video>` first, then nudge playback.
                TimeoutFuture::new(40).await;
                if video_ref.is_disposed() {
                    switching_done.store(false, Ordering::Relaxed);
                    return;
                }
                if !info_hash.is_empty() {
                    if let Ok(Some(saved)) = api::fetch_episode_session(&info_hash, fid).await {
                        if selected_file_id.try_get_untracked() == Some(fid) {
                            if explicit_seek.is_none() {
                                let near_end = saved.duration_sec > 10.0
                                    && saved.position_sec >= (saved.duration_sec - 5.0).max(0.0);
                                if saved.position_sec > 0.0 && !near_end {
                                    pending_seek.try_set(Some(saved.position_sec));
                                    if let Some(Some(v)) = video_ref.try_get_untracked() {
                                        if v.ready_state() >= 1 {
                                            v.set_current_time(saved.position_sec);
                                            current_time.try_set(saved.position_sec);
                                            pending_seek.try_set(None);
                                        }
                                    }
                                }
                            }
                            if let Some(sub) = saved.subtitle_track_data {
                                subtitle_track.try_set(Some(sub));
                                subtitle_offset_ms.try_set(saved.subtitle_offset_ms);
                                subtitles_enabled.try_set(true);
                            }
                            if let Some(sec_sub) = saved.secondary_subtitle_track_data {
                                secondary_subtitle_track.try_set(Some(sec_sub));
                                secondary_subtitle_offset_ms
                                    .try_set(saved.secondary_subtitle_offset_ms);
                            }
                        }
                    }
                }
                if let Some((torrent, file)) = episode.try_get_untracked().flatten() {
                    if file == fid
                        && (subtitle_track
                            .try_with_untracked(Option::is_none)
                            .unwrap_or(true)
                            || secondary_subtitle_track
                                .try_with_untracked(Option::is_none)
                                .unwrap_or(true))
                        && let Ok(Some(offline)) = api::episode_get::<Option<EpisodeSubtitles>>(
                            torrent,
                            file,
                            "offline-subs",
                        )
                        .await
                        && selected_file_id.try_get_untracked() == Some(fid)
                    {
                        if subtitle_track
                            .try_with_untracked(Option::is_none)
                            .unwrap_or(true)
                            && offline.primary.is_some()
                        {
                            subtitle_track.try_set(offline.primary);
                            subtitle_offset_ms.try_set(offline.primary_offset_ms);
                            subtitles_enabled.try_set(true);
                        }
                        if secondary_subtitle_track
                            .try_with_untracked(Option::is_none)
                            .unwrap_or(true)
                            && offline.secondary.is_some()
                        {
                            secondary_subtitle_track.try_set(offline.secondary);
                            secondary_subtitle_offset_ms.try_set(offline.secondary_offset_ms);
                        }
                    }
                }
                switching_done.store(false, Ordering::Relaxed);
                if selected_file_id.try_get_untracked() == Some(fid)
                    && should_autoplay.try_get_untracked() == Some(true)
                {
                    if let Some(Some(v)) = video_ref.try_get_untracked() {
                        if v.paused() {
                            let _ = v.play();
                        }
                    }
                }
                send_heartbeat_now();
            });
        })
    };
    let switch_episode_at = move |fid: usize, seek_sec: Option<f64>| {
        let _ = switch_ep_cb.try_run((fid, seek_sec));
    };
    let switch_episode = move |fid: usize| {
        let _ = switch_ep_cb.try_run((fid, None));
    };

    Effect::new(move |_| {
        let Some(host) = airplane_host.get() else { return; };
        if !airplane_active.get() { return; }
        let selected = selected_file_id.get();
        let mut items = video_groups.get().into_iter().flat_map(|group| {
            group.files.into_iter().map(move |file| serde_json::json!({
                "id": file.file_id.to_string(),
                "title": short_episode_label(&file.name, file.length),
                "season": group.label,
            }))
        }).collect::<Vec<_>>();
        if !items.iter().any(|item| item["id"] == selected.to_string()) {
            items.push(serde_json::json!({ "id": selected.to_string(), "title": active_file_name.get() }));
        }
        airplane::sync(&host, "episodes", &serde_json::json!({ "items": items, "active": selected.to_string() }));
    });
    let cockpit_stream_stats = Memo::new(move |_| {
        let selected = selected_file_id.get();
        let seconds = duration.get();
        stream_info.with(|info| info.as_ref().map(|info| {
            let average = info.files.iter().find(|file| file.file_id == selected)
                .filter(|file| seconds.is_finite() && seconds > 0.0 && file.length > 0)
                .map(|file| format!("AVG {:.1} Mb/s", file.length as f64 * 8.0 / seconds / 1_000_000.0));
            let offline = info.state_label.eq_ignore_ascii_case("offline");
            let connection = if offline { "OFFLINE".into() } else {
                format!("{} PEERS  ·  ↓ {}/s", info.connected_peers, format_bytes(info.download_speed_bps))
            };
            let mut details = Vec::new();
            if let Some(average) = average { details.push(average); }
            if !offline { details.push(format!("{} DL", format_bytes(info.downloaded_bytes))); }
            (connection, details.join("  ·  "))
        }))
    });
    Effect::new(move |_| {
        let Some(host) = airplane_host.get() else { return; };
        if !airplane_active.get() { return; }
        let stats = cockpit_stream_stats.get().map(|(connection, details)| serde_json::json!({
            "connection": connection, "details": details,
        }));
        airplane::sync(&host, "streamStats", &serde_json::json!(stats));
    });
    let cockpit_primary = Memo::new(move |_| subtitle_track.with(|track| track.as_ref().map(airplane::track)));
    let cockpit_secondary = Memo::new(move |_| secondary_subtitle_track.with(|track| track.as_ref().map(airplane::track)));
    Effect::new(move |_| {
        let Some(host) = airplane_host.get() else { return; };
        if !airplane_active.get() { return; }
        let secondary = show_secondary_sub.get().then(|| cockpit_secondary.get()).flatten();
        airplane::sync(&host, "tracks", &serde_json::json!({
            "primary": cockpit_primary.get(),
            "secondary": secondary,
            "secondaryOffset": -(secondary_subtitle_offset_ms.get() as f64) / 1000.0,
            "enabled": subtitles_enabled.get(),
        }));
    });
    Effect::new(move |_| {
        let Some(host) = airplane_host.get() else { return; };
        if !airplane_active.get() { return; }
        airplane::sync(&host, "offsets", &serde_json::json!(-(subtitle_offset_ms.get() as f64) / 1000.0));
    });
    Effect::new(move |_| {
        if let Some((seq, updated, message)) = airplane_feedback.get()
            && let Some(host) = airplane_host.get()
        {
            airplane::sync(&host, "feedback", &serde_json::json!({ "seq": seq, "updated": updated, "message": message }));
        }
    });
    Effect::new(move |_| {
        if !airplane_active.get() {
            airplane_tracks_open.set(false);
            airplane_focused.set(false);
            return;
        }
        if airplane_tracks_open.get() && let Some(button) = airplane_subtitle_close.get() {
            let _ = button.focus();
        }
    });
    let close_airplane_tracks = move || {
        airplane_tracks_open.set(false);
        if let Some(host) = airplane_host.get_untracked() { airplane::focus_airplane(&host); }
    };
    let record_hovered_cue = {
        let recent_cues = recent_cues.clone();
        Callback::new(move |(cue, t_ms): (SubtitleCue, u64)| {
            if let Ok(mut buf) = recent_cues.lock() {
                record_recent_cue(&mut buf, cue, t_ms);
            }
        })
    };
    let cockpit_action = move |event| {
        let Some(action) = airplane::action(event) else { return; };
        match action["action"].as_str() {
            Some("episode") => {
                if let Some(id) = action["episodeId"].as_str().and_then(|id| id.parse::<usize>().ok()) {
                    switch_episode(id);
                }
            }
            Some("subtitle") => {
                subtitles_enabled.set(action["trackId"].is_string());
                if let Some(offset) = action["offset"].as_f64() {
                    subtitle_offset_ms.set((-offset * 1000.0).round() as i64);
                }
                send_heartbeat_now();
            }
            Some("mine" | "cuehover") => {
                let cue = action["cue"]["id"].as_u64().and_then(|id|
                    subtitle_track.with_untracked(|track| track.as_ref()?.cues.iter().find(|cue| cue.index as u64 == id).cloned()));
                if action["action"] == "cuehover" {
                    if let Some(cue) = cue {
                        let seconds = video_ref.get_untracked().map_or(0.0, |video| video.current_time());
                        let _ = record_hovered_cue.try_run((cue.clone(), (seconds * 1000.0).round() as u64));
                        last_hovered_cue.set(Some(cue));
                    }
                    if action["surface"] == "screen"
                        && settings.with_untracked(|s| s.general.pause_on_subtitle_hover)
                        && let Some(video) = video_ref.get_untracked()
                    {
                        let _ = video.pause();
                    }
                } else if let Some(cue) = cue {
                    let position = action["position"].as_f64().map(|seconds| (seconds * 1000.0).round() as u64);
                    mine_cue(cue, position, None, false);
                }
            }
            Some("secondary") => secondary_pinned.update(|pinned| *pinned = !*pinned),
            Some("focus") => airplane_focused.set(action["focused"].as_bool().unwrap_or(false)),
            Some("browse") => airplane_tracks_open.set(true),
            Some("exit") => {
                if let Some(video) = video_ref.get_untracked() { let _ = video.pause(); }
                send_heartbeat_now();
                on_back_home.run(());
            }
            Some("error") => {
                airplane_failed.set(true);
                notices.show(notice::Notice { message: "Airplane could not open. Using Aikyatchi.".into(), action: None });
            }
            _ => {}
        }
    };

    let next_timer = Memo::new(move |_| {
        if episode_ended.get() && settings.with(|s| s.general.autoplay_next) {
            next_episode_fid.get()
        } else {
            None
        }
    });
    Effect::new(move |_| {
        if let Some(next) = next_timer.get() {
            if let Ok(timer) = set_timeout_with_handle(
                move || {
                    if next_timer.try_get_untracked().flatten() == Some(next) {
                        switch_episode_at(next, Some(0.0));
                    }
                },
                std::time::Duration::from_secs(5),
            ) {
                on_cleanup(move || timer.clear());
            }
        }
    });

    let peek_code = RwSignal::new(None::<String>);
    let handle_player_key = {
        let toggle_autopause_key = toggle_auto_pause_at_cue_end.clone();
        let bookmark_key = bookmark_current_cue.clone();
        Callback::new(move |ev: web_sys::KeyboardEvent| {
            if matches!(ev.key().as_str(), "ArrowUp" | "ArrowDown" | "Escape" | "Home" | "End")
                && ev.target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                    .is_some_and(|target| target.closest(".miiru-transcript").ok().flatten().is_some())
            {
                return;
            }
            if shortcuts_enabled.try_get_untracked() != Some(true) {
                return;
            }
            if airplane_active.get_untracked() {
                if airplane_tracks_open.get_untracked() {
                    if ev.key() == "Escape" {
                        ev.prevent_default();
                        ev.stop_propagation();
                        close_airplane_tracks();
                    }
                    return;
                }
                if matches!(ev.key().to_ascii_lowercase().as_str(),
                    "escape" | "enter" | " " | "arrowleft" | "arrowright" | "arrowup" | "arrowdown"
                    | "j" | "l" | "m" | "c" | "s" | "e" | "u" | "v" | "o")
                    && !ev.ctrl_key() && !ev.alt_key() && !ev.meta_key()
                {
                    return;
                }
            }
            if ev.is_composing() || download_open.get_untracked() || wt_modal_open.get_untracked() {
                if ev.key() == "Escape" {
                    if download_open.get_untracked() {
                        download_open.set(false);
                    }
                    if wt_modal_open.get_untracked() {
                        wt_modal_open.set(false);
                    }
                }
                return;
            }
            let mut active_control_to_blur: Option<HtmlElement> = None;
            let active_doc = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                .and_then(|n| n.owner_document())
                .or_else(|| web_sys::window().and_then(|w| w.document()));
            if let Some(doc) = active_doc {
                if let Some(active) = doc.active_element() {
                    let tag = active.tag_name().to_ascii_uppercase();
                    let is_editable = active
                        .dyn_ref::<HtmlElement>()
                        .is_some_and(|el| el.is_content_editable());
                    if tag == "TEXTAREA" || is_editable {
                        return;
                    }
                    if tag == "INPUT" {
                        let input_type = active
                            .get_attribute("type")
                            .unwrap_or_else(|| "text".into())
                            .to_ascii_lowercase();
                        if !matches!(input_type.as_str(), "range" | "button" | "checkbox") {
                            return;
                        }
                    }
                    if matches!(tag.as_str(), "SELECT" | "BUTTON" | "INPUT") {
                        if let Ok(h) = active.dyn_into::<HtmlElement>() {
                            active_control_to_blur = Some(h);
                        }
                    }
                }
            }

            let Some(key) = crate::binds::key_label(&ev) else {
                return;
            };
            let Some(action) = settings.with_untracked(|s| {
                Action::ALL
                    .iter()
                    .copied()
                    .find(|action| action.keys(&s.binds).contains(&key))
            }) else {
                return;
            };
            ev.prevent_default();
            ev.stop_propagation();
            let repeatable = matches!(
                action,
                Action::Rewind
                    | Action::Forward
                    | Action::RewindTen
                    | Action::ForwardTen
                    | Action::VolumeUp
                    | Action::VolumeDown
                    | Action::PrevCue
                    | Action::NextCue
            );
            if ev.repeat() && !repeatable {
                return;
            }

            let step = settings.with_untracked(|s| s.general.step_seconds);
            match action {
                Action::Play => {
                    loop_cue.try_set(None);
                    let was_playing = is_playing.get_untracked();
                    toggle_play();
                    push_feedback(if was_playing {
                        PlayerFeedbackEvent::Pause
                    } else {
                        PlayerFeedbackEvent::Play
                    });
                }
                Action::Rewind => {
                    seek_by(-step);
                    push_feedback(PlayerFeedbackEvent::Seek(-step));
                }
                Action::Forward => {
                    seek_by(step);
                    push_feedback(PlayerFeedbackEvent::Seek(step));
                }
                Action::RewindTen => {
                    seek_by(-10.0);
                    push_feedback(PlayerFeedbackEvent::Seek(-10.0));
                }
                Action::ForwardTen => {
                    seek_by(10.0);
                    push_feedback(PlayerFeedbackEvent::Seek(10.0));
                }
                Action::Loop => toggle_loop_cue(),
                Action::Replay => replay_previous_cue(),
                Action::VolumeUp => {
                    adjust_volume(0.05);
                    push_feedback(PlayerFeedbackEvent::Volume(
                        volume.get_untracked(),
                        is_muted.get_untracked(),
                    ));
                }
                Action::VolumeDown => {
                    adjust_volume(-0.05);
                    push_feedback(PlayerFeedbackEvent::Volume(
                        volume.get_untracked(),
                        is_muted.get_untracked(),
                    ));
                }
                Action::PrevCue => jump_cue(-1),
                Action::NextCue => jump_cue(1),
                Action::Subtitles => {
                    bump_controls();
                    subtitles_enabled.update(|v| *v = !*v);
                }
                Action::Fullscreen => toggle_fullscreen(),
                Action::Mute => {
                    toggle_mute();
                    push_feedback(PlayerFeedbackEvent::Volume(
                        volume.get_untracked(),
                        is_muted.get_untracked(),
                    ));
                }
                Action::PrevEpisode => {
                    if let Some(fid) = prev_episode_fid.get_untracked() {
                        switch_episode(fid);
                    }
                }
                Action::NextEpisode => {
                    if let Some(fid) = next_episode_fid.get_untracked() {
                        switch_episode(fid);
                    }
                }
                Action::Mine => mine_current(),
                Action::Blur => toggle_blur_subtitles(),
                Action::Bookmark => bookmark_key(),
                Action::AutoPause => toggle_autopause_key(),
                Action::Pin => {
                    bump_controls();
                    secondary_pinned.update(|v| *v = !*v);
                }
                Action::Peek => {
                    peek_code.try_set(Some(ev.code()));
                    secondary_key_held.try_set(true);
                }
            }
            if let Some(control) = active_control_to_blur {
                let _ = control.blur();
            }
        })
    };

    // Global window keydown listener (capture phase)
    if let Some(win) = web_sys::window() {
        let key_cb = Closure::wrap(Box::new(move |ev: web_sys::KeyboardEvent| {
            handle_player_key.run(ev);
        }) as Box<dyn FnMut(web_sys::KeyboardEvent)>);

        let keyup_cb = Closure::wrap(Box::new(move |ev: web_sys::KeyboardEvent| {
            if peek_code.try_get_untracked().flatten().is_some_and(|code| {
                ev.code() == code
                    || matches!(ev.key().as_str(), "Control" | "Alt" | "Shift" | "Meta")
            }) {
                peek_code.try_set(None);
                secondary_key_held.try_set(false);
            }
        }) as Box<dyn FnMut(web_sys::KeyboardEvent)>);

        let blur_cb = Closure::wrap(Box::new(move |_ev: web_sys::Event| {
            peek_code.try_set(None);
            secondary_key_held.try_set(false);
            secondary_btn_held.try_set(false);
        }) as Box<dyn FnMut(web_sys::Event)>);

        let target_win: &web_sys::EventTarget = win.as_ref();
        let _ = target_win.add_event_listener_with_callback_and_bool(
            "keydown",
            key_cb.as_ref().unchecked_ref(),
            true,
        );
        let _ = target_win.add_event_listener_with_callback_and_bool(
            "keyup",
            keyup_cb.as_ref().unchecked_ref(),
            true,
        );
        let _ = target_win.add_event_listener_with_callback(
            "blur",
            blur_cb.as_ref().unchecked_ref(),
        );
        let key_cb_cleanup = StoredValue::new_local(key_cb);
        let keyup_cb_cleanup = StoredValue::new_local(keyup_cb);
        let blur_cb_cleanup = StoredValue::new_local(blur_cb);

        let fs_cb = win.document().map(|doc| {
            let cb = Closure::wrap(Box::new(move |_ev: web_sys::Event| {
                let in_fs = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.fullscreen_element())
                    .is_some();
                is_fullscreen.try_set(in_fs);
            }) as Box<dyn FnMut(web_sys::Event)>);
            let doc_target: &web_sys::EventTarget = doc.as_ref();
            let _ = doc_target
                .add_event_listener_with_callback("fullscreenchange", cb.as_ref().unchecked_ref());
            StoredValue::new_local(cb)
        });

        on_cleanup(move || {
            if let Some(w) = web_sys::window() {
                let t: &web_sys::EventTarget = w.as_ref();
                let _ = key_cb_cleanup.try_with_value(|cb| {
                    let _ = t.remove_event_listener_with_callback_and_bool(
                        "keydown",
                        cb.as_ref().unchecked_ref(),
                        true,
                    );
                });
                let _ = keyup_cb_cleanup.try_with_value(|cb| {
                    let _ = t.remove_event_listener_with_callback_and_bool(
                        "keyup",
                        cb.as_ref().unchecked_ref(),
                        true,
                    );
                });
                let _ = blur_cb_cleanup.try_with_value(|cb| {
                    let _ = t.remove_event_listener_with_callback(
                        "blur",
                        cb.as_ref().unchecked_ref(),
                    );
                });
                if let (Some(doc), Some(fs_stored)) = (w.document(), fs_cb) {
                    let dt: &web_sys::EventTarget = doc.as_ref();
                    let _ = fs_stored.try_with_value(|cb| {
                        let _ = dt.remove_event_listener_with_callback(
                            "fullscreenchange",
                            cb.as_ref().unchecked_ref(),
                        );
                    });
                }
            }
        });
    }

    // Jimaku search handlers
    let do_jimaku_search = move || {
        let q = jimaku_query.get_untracked().trim().to_string();
        if q.is_empty() {
            jimaku_status.set(Some("Enter an anime title to search Jimaku.cc.".to_string()));
            return;
        }
        jimaku_busy.set(true);
        jimaku_status.set(None);
        jimaku_selected_entry.set(None);
        jimaku_files.set(Vec::new());
        jimaku_archive_source.set(None);
        jimaku_archive_entries.set(Vec::new());
        leptos::task::spawn_local(async move {
            match api::search_jimaku(&q).await {
                Ok(list) => {
                    if list.is_empty() {
                        jimaku_status.try_set(Some("No entries matched on Jimaku.cc.".to_string()));
                    }
                    jimaku_entries.try_set(list);
                }
                Err(e) => {
                    jimaku_status.try_set(Some(e));
                }
            }
            jimaku_busy.try_set(false);
        });
    };

    let load_jimaku_entry = move |entry: JimakuEntry| {
        let eid = entry.id;
        jimaku_selected_entry.set(Some(entry));
        jimaku_busy.set(true);
        jimaku_status.set(None);
        jimaku_archive_source.set(None);
        jimaku_archive_entries.set(Vec::new());
        let ep = jimaku_episode.get_untracked().trim().parse::<u32>().ok();
        leptos::task::spawn_local(async move {
            match api::fetch_jimaku_files(eid, ep).await {
                Ok(mut files) => {
                    if files.is_empty() && ep.is_some() {
                        files = api::fetch_jimaku_files(eid, None)
                            .await
                            .unwrap_or_default();
                    }
                    if files.is_empty() {
                        jimaku_status.try_set(Some(
                            "No subtitle files found for that entry/episode.".to_string(),
                        ));
                    }
                    jimaku_files.try_set(files);
                }
                Err(e) => {
                    jimaku_status.try_set(Some(e));
                }
            }
            jimaku_busy.try_set(false);
        });
    };

    let load_embedded_subs = move |stream_idx: Option<usize>, as_secondary: bool| {
        let Some(info) = stream_info.get_untracked() else {
            return;
        };
        let is_yt = info.state_label == "YouTube" || info.info_hash.starts_with("yt-");
        let fid = selected_file_id.get_untracked();
        embedded_busy.set(true);
        embedded_status.set(None);
        leptos::task::spawn_local(async move {
            match api::fetch_embedded_subtitles(info.torrent_id, fid, stream_idx).await {
                Ok(resp) => {
                    let has_tracks = !resp.available_tracks.is_empty();
                    embedded_list.try_set(resp.available_tracks);
                    if let Some(track) = resp.loaded_track {
                        if as_secondary {
                            embedded_status.try_set(Some(format!(
                                "Loaded secondary {}: {} ({} cues)",
                                if is_yt { "YouTube subtitle" } else { "embedded track" },
                                track.label,
                                track.cues.len()
                            )));
                            secondary_subtitle_track.try_set(Some(track));
                            subtitles_enabled.try_set(true);
                            send_heartbeat_now();
                        } else {
                            embedded_status.try_set(Some(format!(
                                "Loaded {}: {} ({} cues)",
                                if is_yt { "YouTube subtitle" } else { "embedded subtitle track" },
                                track.label,
                                track.cues.len()
                            )));
                            subtitle_track.try_set(Some(track));
                            subtitles_enabled.try_set(true);
                            send_heartbeat_now();
                        }
                    } else if is_yt {
                        if !has_tracks {
                            embedded_status.try_set(Some(
                                "No subtitles or automatic captions available for this YouTube video."
                                    .to_string(),
                            ));
                        }
                    } else {
                        embedded_status.try_set(Some(
                            "Scanned stream. Select an embedded track below to extract."
                                .to_string(),
                        ));
                    }
                }
                Err(e) => {
                    embedded_status.try_set(Some(e));
                }
            }
            embedded_busy.try_set(false);
        });
    };

    let auto_extract_secondary_embedded = move || {
        let Some(info) = stream_info.get_untracked() else {
            return;
        };
        let fid = selected_file_id.get_untracked();
        let existing = embedded_list.get_untracked();
        if let Some(idx) = pick_secondary_embedded_index(&existing) {
            load_embedded_subs(Some(idx), true);
            return;
        }
        embedded_busy.set(true);
        embedded_status.set(None);
        leptos::task::spawn_local(async move {
            match api::fetch_embedded_subtitles(info.torrent_id, fid, None).await {
                Ok(resp) => {
                    let tracks = resp.available_tracks.clone();
                    embedded_list.try_set(resp.available_tracks);
                    if let Some(sec_idx) = pick_secondary_embedded_index(&tracks) {
                        match api::fetch_embedded_subtitles(info.torrent_id, fid, Some(sec_idx))
                            .await
                        {
                            Ok(sec_resp) => {
                                if let Some(track) = sec_resp.loaded_track {
                                    embedded_status.try_set(Some(format!(
                                        "Loaded secondary embedded track: {} ({} cues)",
                                        track.label,
                                        track.cues.len()
                                    )));
                                    secondary_subtitle_track.try_set(Some(track));
                                    subtitles_enabled.try_set(true);
                                    send_heartbeat_now();
                                } else {
                                    embedded_status.try_set(Some(
                                        "Could not extract secondary embedded subtitle track."
                                            .to_string(),
                                    ));
                                }
                            }
                            Err(e) => {
                                embedded_status.try_set(Some(e));
                            }
                        }
                    } else {
                        embedded_status.try_set(Some(
                            "No text-based secondary subtitle track found in this MKV.".to_string(),
                        ));
                    }
                }
                Err(e) => {
                    embedded_status.try_set(Some(e));
                }
            }
            embedded_busy.try_set(false);
        });
    };

    let mined_modal_all_anime = RwSignal::new(false);
    let bookmarks_modal_all_anime = RwSignal::new(false);

    let load_local_file = move |ev: leptos::ev::Event, as_secondary: bool| {
        let target: HtmlInputElement = event_target(&ev);
        let Some(files) = target.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        let fname = file.name();
        let strip = settings.get_untracked().subtitles.strip_ass_tags;

        let Ok(reader) = FileReader::new() else {
            return;
        };
        let reader_clone = reader.clone();
        let onload = Closure::wrap(Box::new(move |_e: web_sys::Event| {
            if let Ok(result) = reader_clone.result() {
                if let Some(text) = result.as_string() {
                    let lang = if as_secondary {
                        None
                    } else {
                        Some("ja".to_string())
                    };
                    let id_prefix = if as_secondary { "local-sec" } else { "local" };
                    let track = parse_subtitle_content(
                        format!("{id_prefix}-{fname}"),
                        fname.clone(),
                        lang,
                        &fname,
                        &text,
                        strip,
                    );
                    if as_secondary {
                        secondary_subtitle_track.set(Some(track));
                        let _ =
                            show_mining_toast.try_run((true, "Translation subtitle loaded".into()));
                    } else {
                        subtitle_track.set(Some(track));
                    }
                    subtitles_enabled.set(true);
                    send_heartbeat_now();
                }
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        reader.set_onload(Some(onload.as_ref().unchecked_ref()));
        onload.forget();
        let _ = reader.read_as_text(&file);
    };

    // --- Aikyatchi MediaPlayer reactive state & layout bindings ---
    let buffered_ranges = RwSignal::new(Vec::<BufferedRange>::new());
    let hover_time = RwSignal::new(Option::<f64>::None);
    let thumbnailer = preview::HoverThumbnailer::new();
    let settings_open = RwSignal::new(false);
    let pip_active = RwSignal::new(false);
    let saved_hold_speed = RwSignal::new(Option::<f64>::None);

    let is_offline_or_local = Memo::new(move |_| {
        stream_info.with(|info| {
            info.as_ref().is_some_and(|s| {
                s.state_label == "Offline"
                    || s.state_label == "Local"
                    || s.info_hash.starts_with("local-")
                    || s.info_hash.starts_with("local:")
            })
        })
    });

    {
        let thumbnailer_src = thumbnailer.clone();
        Effect::new(move |_| {
            let src = stream_url.get();
            thumbnailer_src.reset_for_src(src);
        });
    }
    {
        let thumbnailer_hover = thumbnailer.clone();
        Effect::new(move |_| {
            let t = hover_time.get();
            let dur = duration.get_untracked();
            let fast = is_offline_or_local.get_untracked();
            thumbnailer_hover.update_hover(t, dur, fast);
        });
    }

    let hover_thumb = thumbnailer.active_thumbnail();
    let hover_thumb_loading = thumbnailer.is_loading();
    let timeline_segments = Memo::new(move |_| {
        let dur = duration.get();
        let (show_ch, hi_oped) =
            settings.with(|s| (s.general.show_chapters, s.general.highlight_op_ed));
        chapters.with(|chs| {
            detected_skip_segments.with(|skips| {
                preview::build_timeline_segments(dur, chs, skips, show_ch, hi_oped)
            })
        })
    });

    let timeline_preview = Memo::new(move |_| {
        let t = hover_time.get()?;
        let show_ch = settings.with(|s| s.general.show_chapters);
        let title = chapters.with(|chs| {
            detected_skip_segments.with(|skips| preview::chapter_at_time(chs, skips, t, show_ch))
        });
        let offset = subtitle_offset_ms.get();
        let caption = subtitle_track
            .with(|track| preview::subtitle_at_time(track.as_ref(), t, offset));
        Some(TimelinePreview {
            time: t,
            title,
            caption,
            thumbnail_url: None,
            thumbnail_alt: Some(format!("Frame at {}", format_player_time(t))),
        })
    });

    let bar_layout = Memo::new(move |_| {
        settings.with(|s| {
            controls_config::resolve_player_bar_layout(s.general.player_bar_layout.as_ref())
        })
    });

    let first_shortcut = move |action: Action| -> Option<String> {
        settings.with_untracked(|s| action.keys(&s.binds).into_iter().next())
    };

    let settings_toggles = Memo::new(move |_| {
        let popover_ids = bar_layout.with(|l| l.settings.clone());
        let mut out = Vec::new();
        for id in popover_ids {
            match id.as_str() {
                "subtitles" => out.push(PlayerSettingToggle::new(
                    "subtitles",
                    "Subtitles",
                    subtitles_enabled.get(),
                )),
                "secondary-sub" => out.push(PlayerSettingToggle::new(
                    "secondary-sub",
                    "Secondary subtitles",
                    show_secondary_sub.get(),
                )),
                "blur-sub" => out.push(PlayerSettingToggle::new(
                    "blur-sub",
                    "Blur subtitles",
                    settings.with(|s| s.subtitles.blur_subtitles),
                )),
                "pitch-black-borders" => out.push(PlayerSettingToggle::new(
                    "pitch-black-borders",
                    "Pitch-black video borders",
                    settings.with(|s| s.general.pitch_black_video_borders),
                )),
                "loop-cue" => out.push(PlayerSettingToggle::new(
                    "loop-cue",
                    "Loop current cue",
                    loop_cue.get().is_some(),
                )),
                "auto-pause" => out.push(PlayerSettingToggle::new(
                    "auto-pause",
                    "Auto-pause at cue end",
                    settings.with(|s| s.general.auto_pause_at_cue_end),
                )),
                "transcript" => out.push(PlayerSettingToggle::new(
                    "transcript",
                    "Transcript sidebar",
                    show_transcript.get(),
                )),
                "pip" => out.push(PlayerSettingToggle::new(
                    "pip",
                    "Picture-in-Picture",
                    pip_active.get(),
                )),
                _ => {}
            }
        }
        out
    });

    let settings_actions = Memo::new(move |_| {
        let popover_ids = bar_layout.with(|l| l.settings.clone());
        let mut out = Vec::new();
        for id in popover_ids {
            match id.as_str() {
                "replay-cue" => out.push(PlayerSettingAction::new("replay-cue", "Replay cue")),
                "prev-cue" => out.push(PlayerSettingAction::new("prev-cue", "Previous cue")),
                "next-cue" => out.push(PlayerSettingAction::new("next-cue", "Next cue")),
                "bookmark" => out.push(PlayerSettingAction::new("bookmark", "Bookmark cue")),
                "mine" => out.push(PlayerSettingAction::new("mine", "Update last card")),
                "prev-ep" => out.push(PlayerSettingAction::new("prev-ep", "Previous episode")),
                "next-ep" => out.push(PlayerSettingAction::new("next-ep", "Next episode")),
                _ => {}
            }
        }
        out
    });

    let toggle_autopause_bar = toggle_auto_pause_at_cue_end.clone();
    let toggle_autopause_popover = toggle_auto_pause_at_cue_end.clone();
    let bookmark_bar = bookmark_current_cue.clone();
    let bookmark_popover = bookmark_current_cue.clone();

    let render_bar_item = move |id: &str| -> AnyView {
        match id {
            "play" => {
                let sc = first_shortcut(Action::Play);
                view! {
                    <PlayerControlButton
                        label=Signal::derive(move || {
                            if is_playing.get() { "Pause".to_string() } else { "Play".to_string() }
                        })
                        shortcut=sc.unwrap_or_else(|| "Space".to_string())
                        priority=PlayerControlPriority::Primary
                        icon=move || {
                            if is_playing.get() {
                                view! { <IconPause size=16 /> }.into_any()
                            } else {
                                view! { <IconPlay size=16 /> }.into_any()
                            }
                        }
                        on_press=Callback::new(move |_| toggle_play())
                    />
                }
                .into_any()
            }
            "prev-ep" => {
                let sc = first_shortcut(Action::PrevEpisode).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Previous episode"
                        shortcut=sc
                        priority=PlayerControlPriority::Secondary
                        disabled=Signal::derive(move || prev_episode_fid.get().is_none())
                        icon=|| view! { <IconSkipBack size=15 /> }.into_any()
                        on_press=Callback::new(move |_| {
                            if let Some(fid) = prev_episode_fid.get_untracked() {
                                switch_episode(fid);
                            }
                        })
                    />
                }
                .into_any()
            }
            "next-ep" => {
                let sc = first_shortcut(Action::NextEpisode).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Next episode"
                        shortcut=sc
                        priority=PlayerControlPriority::Secondary
                        disabled=Signal::derive(move || next_episode_fid.get().is_none())
                        icon=|| view! { <IconSkipForward size=15 /> }.into_any()
                        on_press=Callback::new(move |_| {
                            if let Some(fid) = next_episode_fid.get_untracked() {
                                switch_episode(fid);
                            }
                        })
                    />
                }
                .into_any()
            }
            "volume" => {
                let sc = first_shortcut(Action::Mute).unwrap_or_else(|| "M".to_string());
                view! {
                    <PlayerVolumeControl
                        volume=volume
                        muted=is_muted
                        shortcut=sc
                        on_volume_change=Callback::new(move |val: f64| {
                            volume.set(val);
                            if let Some(v) = video_ref.get_untracked() {
                                v.set_volume(val);
                                let muted = val <= 0.001;
                                v.set_muted(muted);
                                is_muted.set(muted);
                            }
                        })
                        on_mute_toggle=Callback::new(move |_| toggle_mute())
                    />
                }
                .into_any()
            }
            "time" => view! {
                <PlayerTimeDisplay current_time=current_time duration=duration />
            }
            .into_any(),
            "mine" => {
                let sc = first_shortcut(Action::Mine).unwrap_or_default();
                view! {
                    <PlayerActionButton
                        label="Update last card"
                        shortcut=sc
                        state=mining_action_state
                        priority=PlayerControlPriority::Primary
                        icon=|| view! { <IconSparkles size=15 /> }.into_any()
                        on_press=Callback::new(move |_| mine_current())
                    />
                }
                .into_any()
            }
            "bookmark" => {
                let sc = first_shortcut(Action::Bookmark).unwrap_or_default();
                let bm = bookmark_bar.clone();
                view! {
                    <PlayerControlButton
                        label="Bookmark cue"
                        shortcut=sc
                        active=is_current_cue_bookmarked
                        disabled=Signal::derive(move || subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=move || view! { <IconBookmark size=15 filled=is_current_cue_bookmarked /> }.into_any()
                        on_press=Callback::new(move |_| bm())
                    />
                }
                .into_any()
            }
            "subtitles" => {
                let sc = first_shortcut(Action::Subtitles).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Subtitles"
                        shortcut=sc
                        active=subtitles_enabled
                        priority=PlayerControlPriority::Primary
                        icon=|| view! { <IconCaptions size=15 /> }.into_any()
                        on_press=Callback::new(move |_| subtitles_enabled.update(|v| *v = !*v))
                    />
                }
                .into_any()
            }
            "transcript" => view! {
                <PlayerControlButton
                    label="Transcript"
                    active=show_transcript
                    priority=PlayerControlPriority::Primary
                    icon=|| view! { <IconList size=15 /> }.into_any()
                    on_press=Callback::new(move |_| show_transcript.update(|v| *v = !*v))
                />
            }
            .into_any(),
            "pip" => view! {
                <PlayerControlButton
                    label="Picture-in-Picture"
                    active=pip_active
                    priority=PlayerControlPriority::Secondary
                    icon=|| view! { <IconPictureInPicture size=15 /> }.into_any()
                    on_press=Callback::new(move |_| pip_active.update(|v| *v = !*v))
                />
            }
            .into_any(),
            "fullscreen" => {
                let sc = first_shortcut(Action::Fullscreen).unwrap_or_else(|| "F".to_string());
                view! {
                    <PlayerControlButton
                        label=Signal::derive(move || {
                            if is_fullscreen.get() { "Exit fullscreen".to_string() } else { "Fullscreen".to_string() }
                        })
                        shortcut=sc
                        active=is_fullscreen
                        priority=PlayerControlPriority::Primary
                        icon=move || {
                            if is_fullscreen.get() {
                                view! { <IconMinimize size=15 /> }.into_any()
                            } else {
                                view! { <IconMaximize size=15 /> }.into_any()
                            }
                        }
                        on_press=Callback::new(move |_| toggle_fullscreen())
                    />
                }
                .into_any()
            }
            "replay-cue" => {
                let sc = first_shortcut(Action::Replay).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Replay cue"
                        shortcut=sc
                        disabled=Signal::derive(move || subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=|| view! { <IconRotateCcw size=15 /> }.into_any()
                        on_press=Callback::new(move |_| replay_previous_cue())
                    />
                }
                .into_any()
            }
            "loop-cue" => {
                let sc = first_shortcut(Action::Loop).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Loop cue"
                        shortcut=sc
                        active=Signal::derive(move || loop_cue.get().is_some())
                        disabled=Signal::derive(move || subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=|| view! { <IconRepeat size=15 /> }.into_any()
                        on_press=Callback::new(move |_| toggle_loop_cue())
                    />
                }
                .into_any()
            }
            "auto-pause" => {
                let sc = first_shortcut(Action::AutoPause).unwrap_or_default();
                let ap = toggle_autopause_bar.clone();
                view! {
                    <PlayerControlButton
                        label="Auto-pause at cue end"
                        shortcut=sc
                        active=Signal::derive(move || settings.with(|s| s.general.auto_pause_at_cue_end))
                        disabled=Signal::derive(move || subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=|| view! { <IconStepForward size=15 /> }.into_any()
                        on_press=Callback::new(move |_| ap())
                    />
                }
                .into_any()
            }
            "secondary-sub" => {
                let sc = first_shortcut(Action::Pin).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Secondary subtitles"
                        shortcut=sc
                        active=show_secondary_sub
                        disabled=Signal::derive(move || secondary_subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=|| view! { <IconLanguages size=15 /> }.into_any()
                        on_press=Callback::new(move |_| secondary_pinned.update(|v| *v = !*v))
                    />
                }
                .into_any()
            }
            "blur-sub" => {
                let sc = first_shortcut(Action::Blur).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Blur subtitles"
                        shortcut=sc
                        active=Signal::derive(move || settings.with(|s| s.subtitles.blur_subtitles))
                        priority=PlayerControlPriority::Secondary
                        icon=move || {
                            if settings.with(|s| s.subtitles.blur_subtitles) {
                                view! { <IconEyeOff size=15 /> }.into_any()
                            } else {
                                view! { <IconEye size=15 /> }.into_any()
                            }
                        }
                        on_press=Callback::new(move |_| toggle_blur_subtitles())
                    />
                }
                .into_any()
            }
            "pitch-black-borders" => view! {
                <PlayerControlButton
                    label="Pitch-black video borders"
                    active=Signal::derive(move || settings.with(|s| s.general.pitch_black_video_borders))
                    priority=PlayerControlPriority::Secondary
                    icon=|| view! {
                        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor"
                            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <rect x="2" y="4" width="20" height="16" rx="2" />
                            <rect x="5" y="7" width="14" height="10" fill="currentColor" stroke="none" />
                        </svg>
                    }.into_any()
                    on_press=Callback::new(move |_| toggle_pitch_black_borders())
                />
            }
            .into_any(),
            "prev-cue" => {
                let sc = first_shortcut(Action::PrevCue).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Previous cue"
                        shortcut=sc
                        disabled=Signal::derive(move || subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=|| view! { <IconChevronLeft size=15 /> }.into_any()
                        on_press=Callback::new(move |_| jump_cue(-1))
                    />
                }
                .into_any()
            }
            "next-cue" => {
                let sc = first_shortcut(Action::NextCue).unwrap_or_default();
                view! {
                    <PlayerControlButton
                        label="Next cue"
                        shortcut=sc
                        disabled=Signal::derive(move || subtitle_track.with(Option::is_none))
                        priority=PlayerControlPriority::Secondary
                        icon=|| view! { <IconChevronRight size=15 /> }.into_any()
                        on_press=Callback::new(move |_| jump_cue(1))
                    />
                }
                .into_any()
            }
            _ => ().into_any(),
        }
    };

    view! {
        <div class="page-container player-page" class:airplane-mode=move || airplane_active.get()>
            <Show
                when=move || stream_info.get().is_some()
                fallback=move || view! {
                    <Section>
                        <EmptyState
                            title="No active media stream"
                            description="Search a configured source or paste a magnet link on the Search page to start playback."
                        >
                            <Button
                                variant=ButtonVariant::Primary
                                on_press=Callback::new(move |_| on_back_home.run(()))
                            >
                                "Back to Search"
                            </Button>
                        </EmptyState>
                    </Section>
                }
            >
                <div class="miiru-airplane-stage"
                    hidden=move || !airplane_active.get()
                    node_ref=airplane_host
                    inert=move || airplane_tracks_open.get()
                    on:change=cockpit_action
                ></div>
                <div class="player-stage" inert=move || airplane_active.get()>
                        <header class="player-heading">
                            <div class="player-title-wrap">
                                <div class="player-torrent-title">
                                    {move || stream_info.get().map(|s| s.name).unwrap_or_default()}
                                </div>
                                <div class="player-file-sub">
                                    {move || active_file_name.get()}
                                </div>
                            </div>
                            {move || {
                                stream_info.get().map(|s| {
                                    let speed = format_bytes(s.download_speed_bps);
                                    let dl = format_bytes(s.downloaded_bytes);
                                    view! {
                                        <div class="swarm-stats">
                                            {if s.state_label == "Offline" {
                                                view! { <Badge tone=Tone::Success>"Offline playback"</Badge> }.into_any()
                                            } else {
                                                view! {
                                                    <Badge tone=Tone::Neutral>{format!("{} peers", s.connected_peers)}</Badge>
                                                    <Badge tone=Tone::Neutral>{format!("{speed}/s")}</Badge>
                                                    <Badge tone=Tone::Neutral>{format!("{dl} buffered")}</Badge>
                                                }.into_any()
                                            }}
                                        </div>
                                    }
                                })
                            }}

                        </header>
                <PlayerLayout
                    sidebar_open=show_transcript
                    sidebar=move || view! {
                        <transcript::Transcript
                            open=show_transcript
                            track=subtitle_track
                            offset=subtitle_offset_ms
                            secondary_track=secondary_subtitle_track
                            secondary_offset=secondary_subtitle_offset_ms
                            readiness=Signal::derive(move || {
                                if !settings.with(|s| s.ui.show_episode_difficulty) {
                                    return None;
                                }
                                let l = launch.get()?;
                                let hash = l.stream.info_hash.clone();
                                let fid = selected_file_id.get();
                                episode_readiness.with(|items| {
                                    items.iter().find(|r| r.info_hash == hash && r.file_id == fid).cloned()
                                })
                            })
                            active_position=transcript_position
                            seek=Callback::new(seek_to)
                            on_open_grammar=on_open_grammar
                            act=Callback::new(move |(cue, action)| {
                                match action {
                                    transcript::Action::Bookmark => bookmark_cue(cue, None),
                                    transcript::Action::Sync => sync_cue_to_current_time(cue.start_ms),
                                    transcript::Action::Mine => mine_cue(cue, None, None, false),
                                }
                            })
                        />
                    }
                >
                <MediaPlayer
                    label="Miiru video player"
                    controls_visible=controls_visible
                    auto_hide_ms={
                        let general = settings.get_untracked().general;
                        if general.auto_hide_controls {
                            general.controls_hide_timeout_sec.max(1) * 1000
                        } else {
                            0
                        }
                    }
                    frameless_dock=Signal::derive(move || settings.with(|s| s.general.transparent_control_bar))
                    fullscreen=is_fullscreen
                    on_fullscreen_change=Callback::new(move |active| {
                        is_fullscreen.set(active);
                    })
                    pip=pip_active
                    on_pip_change=Callback::new(move |active| {
                        pip_active.set(active);
                    })
                    on_key_down=Callback::new(move |ev: web_sys::KeyboardEvent| {
                        let in_pip = ev
                            .target()
                            .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                            .and_then(|n| n.owner_document())
                            .is_some_and(|owner| {
                                web_sys::window()
                                    .and_then(|w| w.document())
                                    .is_some_and(|main_doc| owner != main_doc)
                            });
                        if in_pip {
                            handle_player_key.run(ev);
                        }
                    })
                    seek_step=settings.get_untracked().general.step_seconds
                    hold_speed=2.0
                    on_surface_click=Callback::new(move |_| {
                        toggle_play();
                    })
                    on_surface_seek=Callback::new(move |delta: f64| {
                        seek_by(delta);
                    })
                    on_hold_speed=Callback::new(move |active| {
                        if active {
                            if saved_hold_speed.get_untracked().is_none() {
                                saved_hold_speed.set(Some(playback_rate.get_untracked()));
                            }
                            playback_rate.set(2.0);
                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                v.set_playback_rate(2.0);
                            }
                        } else if let Some(prev) = saved_hold_speed.get_untracked() {
                            saved_hold_speed.set(None);
                            playback_rate.set(prev);
                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                v.set_playback_rate(prev);
                            }
                        }
                    })
                    subtitles=move || view! {
                        <Show when=move || active_cues.with(|c| !c.is_empty()) || active_secondary_cues.with(|c| !c.is_empty())>
                            <div
                                class="miiru-subtitle-lines"
                                style=move || {
                                    settings.with(|s| format!("padding-bottom: {}px;", s.subtitles.bottom_offset_px))
                                }
                                on:mouseenter=move |_| {
                                    is_hovering_subtitles.try_set(true);
                                    if settings.with_untracked(|s| s.general.pause_on_subtitle_hover) {
                                        if let Some(Some(v)) = video_ref.try_get_untracked() {
                                            if !v.paused() {
                                                let _ = v.pause();
                                                is_playing.try_set(false);
                                            }
                                        }
                                    }
                                }
                                on:mouseleave=move |_| {
                                    is_hovering_subtitles.try_set(false);
                                }
                            >
                                <For
                                    each=move || active_secondary_cues.get()
                                    key=|c| format!("sec-{}-{}", c.index, c.text)
                                    children=move |cue| {
                                        view! {
                                            <div
                                                class="miiru-subtitle-line miiru-secondary-subtitle-line"
                                                style=move || secondary_subtitle_css.get()
                                            >
                                                {cue.text}
                                            </div>
                                        }
                                    }
                                />
                                <Show when=move || active_grammar_note.with(Option::is_some)>
                                    {move || active_grammar_note.get().map(|(point_id, pattern, level, meaning)| {
                                        view! {
                                            <div
                                                class="sub-grammar-note"
                                                on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                                            >
                                                <span class="sub-grammar-note-pattern" lang="ja">{pattern}</span>
                                                <span class="sub-grammar-note-level">{level}</span>
                                                <span class="sub-grammar-note-meaning">{meaning}</span>
                                                <button
                                                    type="button"
                                                    class="sub-grammar-note-btn"
                                                    on:click=move |_| {
                                                        active_grammar_note.set(None);
                                                        on_open_grammar.run(point_id.clone());
                                                    }
                                                >
                                                    "Open"
                                                </button>
                                                <button
                                                    type="button"
                                                    class="sub-grammar-note-btn"
                                                    aria-label="Close"
                                                    on:click=move |_| active_grammar_note.set(None)
                                                >
                                                    "×"
                                                </button>
                                            </div>
                                        }
                                    })}
                                </Show>
                                <For
                                    each=move || active_cues.get()
                                    key=|c| format!("{}-{}", c.index, c.text)
                                    children=move |cue| {
                                        let cue_hover = cue.clone();
                                        let cue_text = cue.text.clone();
                                        view! {
                                            <div
                                                class=move || {
                                                    let blurred = settings.with(|s| s.subtitles.blur_subtitles)
                                                        && is_playing.get()
                                                        && !is_hovering_subtitles.get();
                                                    if blurred {
                                                        "miiru-subtitle-line miiru-subtitle-blurred"
                                                    } else {
                                                        "miiru-subtitle-line"
                                                    }
                                                }
                                                style=move || subtitle_css.get()
                                                on:mouseenter=move |_| {
                                                    let t_ms = (current_time.try_get_untracked().unwrap_or(0.0) * 1000.0).round().max(0.0) as u64;
                                                    last_hovered_cue.try_set(Some(cue_hover.clone()));
                                                    let _ = record_hovered_cue.try_run((cue_hover.clone(), t_ms));
                                                }
                                            >
                                                {move || {
                                                    let idx = known_word_index.get();
                                                    let g_idx = grammar_highlight_index.get();
                                                    analysis::render_subtitle_text(
                                                        &cue_text,
                                                        &idx,
                                                        &g_idx,
                                                        Callback::new(move |info| active_grammar_note.set(Some(info))),
                                                    )
                                                }}
                                            </div>
                                        }
                                    }
                                />
                            </div>
                        </Show>
                    }
                    feedback=move || view! { <PlayerFeedback state=feedback_state /> }
                    notification=move || view! {
                        <PlayerNotification
                            state=Signal::derive(move || {
                                notification_state.get().or_else(|| notices.notification_state())
                            })
                            on_dismiss=Callback::new(move |_| {
                                if notification_state.get_untracked().is_some() {
                                    notification_state.set(None);
                                } else {
                                    notices.clear();
                                }
                            })
                            on_action=Callback::new(move |key: String| {
                                if key == "notice-action" {
                                    notices.trigger_action();
                                }
                            })
                        />
                    }
                    action_pill=move || view! {
                        <PlayerActionPill
                            label=Signal::derive(move || {
                                match active_skip_overlay.get() {
                                    Some((SkipKind::Opening, _, _)) => "Skip OP".to_string(),
                                    Some((SkipKind::Ending, _, true)) if next_episode_fid.get().is_some() => "Next Episode".to_string(),
                                    Some((SkipKind::Ending, _, _)) => "Skip ED".to_string(),
                                    None => String::new(),
                                }
                            })
                            detail=Signal::derive(move || {
                                active_skip_overlay.get().and_then(|(kind, target_ms, is_fallback)| {
                                    if matches!(kind, SkipKind::Ending) && is_fallback && next_episode_fid.get().is_some() {
                                        None
                                    } else {
                                        Some(format_player_time(target_ms as f64 / 1000.0))
                                    }
                                })
                            })
                            visible=Signal::derive(move || active_skip_overlay.get().is_some())
                            icon=|| view! { <IconSkipForward size=14 /> }.into_any()
                            on_press=Callback::new(move |_| {
                                if let Some((kind, target_ms, is_fallback)) = active_skip_overlay.get_untracked() {
                                    if matches!(kind, SkipKind::Ending) && is_fallback
                                        && let Some(next_fid) = next_episode_fid.get_untracked()
                                    {
                                        switch_episode(next_fid);
                                        return;
                                    }
                                    seek_to(target_ms as f64 / 1000.0);
                                    match kind {
                                        SkipKind::Opening => dismissed_op_skip.set(true),
                                        SkipKind::Ending => dismissed_ed_skip.set(true),
                                    }
                                }
                            })
                        />
                    }
                    modal=move || view! {
                        <Show when=move || episode_ended.get()>
                            <div
                                class="episode-end-overlay"
                                on:click:capture=move |ev| ev.stop_propagation()
                            >
                                <div class="episode-end-card">
                                    <Section>
                                        <div class="episode-end-header">
                                            <div>
                                                <Badge tone=Tone::Info>"Episode Complete"</Badge>
                                                <h3>{move || active_file_name.get()}</h3>
                                            </div>
                                            <Button
                                                variant=ButtonVariant::Ghost
                                                size=ButtonSize::Small
                                                on_press=Callback::new(move |_| episode_ended.set(false))
                                            >
                                                "Close"
                                            </Button>
                                        </div>

                                        {move || episode_observation.get().map(|(words, uninterrupted, viewed)| view! {
                                            <p class="miiru-muted-note">
                                                {if words > 0 { format!("{words} subtitle words") } else { "Subtitle word count unavailable".into() }}
                                                {(viewed > 0).then(|| format!(" · {:.0}% free-flow ({uninterrupted}/{viewed} lines)", 100.0 * f64::from(uninterrupted) / f64::from(viewed)))}
                                            </p>
                                        })}
                                        <Show when=move || next_timer.get().is_some()>
                                            <AkNotice tone=Tone::Info>
                                                "Autoplaying the next episode · Close to cancel"
                                            </AkNotice>
                                        </Show>
                                        <div class="episode-end-actions">
                                            {move || {
                                                next_episode_fid.get().map(|next_fid| {
                                                    view! {
                                                        <Button
                                                            variant=ButtonVariant::Primary
                                                            on_press=Callback::new(move |_| switch_episode(next_fid))
                                                        >
                                                            <IconSkipForward size=15 />
                                                            <span>"Next Episode"</span>
                                                        </Button>
                                                    }
                                                })
                                            }}
                                            <Button
                                                variant=ButtonVariant::Secondary
                                                on_press=Callback::new(move |_| {
                                                    episode_ended.set(false);
                                                    seek_to(0.0);
                                                    if let Some(Some(v)) = video_ref.try_get_untracked() {
                                                        let _ = v.play();
                                                    }
                                                })
                                            >
                                                <IconRotateCcw size=15 />
                                                <span>"Replay Episode"</span>
                                            </Button>
                                        </div>

                                        <div class="episode-end-mined">
                                            <h4>
                                                {move || format!("Words Mined in This Episode ({})", episode_mined_words.get().len())}
                                            </h4>
                                            <Show
                                                when=move || !episode_mined_words.get().is_empty()
                                                fallback=move || view! {
                                                    <p class="miiru-muted-note">
                                                        "No words mined during this episode yet."
                                                    </p>
                                                }
                                            >
                                                <div class="mined-words-list">
                                                    <For
                                                        each=move || episode_mined_words.get()
                                                        key=|w| w.id
                                                        children=move |item| {
                                                            let seek_sec = item.timestamp_ms as f64 / 1000.0;
                                                            let ts = format_duration_sec(seek_sec);
                                                            view! {
                                                                <div class="mined-word-item">
                                                                    <div class="mined-word-top">
                                                                        <Button
                                                                            variant=ButtonVariant::Ghost
                                                                            size=ButtonSize::Small
                                                                            accessible_label="Jump to this line in the video"
                                                                            on_press=Callback::new(move |_| {
                                                                                episode_ended.set(false);
                                                                                seek_to(seek_sec);
                                                                                if let Some(Some(v)) = video_ref.try_get_untracked() {
                                                                                    let _ = v.play();
                                                                                }
                                                                            })
                                                                        >
                                                                            {ts}
                                                                        </Button>
                                                                        <div class="mined-word-head">
                                                                            <strong>{item.word.clone()}</strong>
                                                                            {item.reading.clone().map(|r| view! {
                                                                                <span class="mined-word-reading">{format!(" ({r})")}</span>
                                                                            })}
                                                                        </div>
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
                                        </div>
                                    </Section>
                                </div>
                            </div>
                        </Show>
                    }
                    controls=move || {
                        let toggle_ap_pop = toggle_autopause_popover.clone();
                        let bm_pop = bookmark_popover.clone();
                        view! {
                            <PlayerTimeline
                                current_time=current_time
                                duration=duration
                                segments=timeline_segments
                                buffered=buffered_ranges
                                buffering=is_buffering
                                preview=timeline_preview
                                preview_thumbnail=move || {
                                    view! {
                                        {move || {
                                            if let Some(url) = hover_thumb.get() {
                                                let alt = hover_time
                                                    .get_untracked()
                                                    .map(|t| format!("Frame at {}", format_player_time(t)))
                                                    .unwrap_or_else(|| "Preview frame".to_string());
                                                view! {
                                                    <img class="miiru-preview-thumb-img" src=url alt=alt />
                                                }.into_any()
                                            } else if hover_thumb_loading.get() {
                                                view! {
                                                    <div class="miiru-preview-thumb-loading">
                                                        <LoadingSpinner label="Loading preview" />
                                                    </div>
                                                }.into_any()
                                            } else {
                                                view! {
                                                    <div class="miiru-preview-thumb-empty"></div>
                                                }.into_any()
                                            }
                                        }}
                                    }
                                    .into_any()
                                }
                                on_seek=Callback::new(move |time| {
                                    seek_to(time);
                                })
                                on_hover=Callback::new(move |time| {
                                    hover_time.set(time);
                                })
                            />

                            <PlayerControlBar
                                left=move || view! {
                                    {move || {
                                        let ids = bar_layout.read().left.clone();
                                        ids.into_iter().map(|id| render_bar_item(&id)).collect_view()
                                    }}
                                }
                                right=move || {
                                    let toggle_ap_inner = toggle_ap_pop.clone();
                                    let bm_inner = bm_pop.clone();
                                    view! {
                                        {move || {
                                            let ids = bar_layout.read().right.clone();
                                            ids.iter()
                                                .filter(|id| id.as_str() != "fullscreen")
                                                .map(|id| render_bar_item(id))
                                                .collect_view()
                                        }}
                                        <PlayerControlSeparator />
                                        <PlayerControlButton
                                            label="Settings"
                                            active=settings_open
                                            settings_trigger=true
                                            priority=PlayerControlPriority::Primary
                                            icon=|| view! {
                                                <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor"
                                                    stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                                    <circle cx="12" cy="12" r="3" />
                                                    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
                                                </svg>
                                            }.into_any()
                                            on_press=Callback::new(move |_| settings_open.update(|open| *open = !*open))
                                        />
                                        <PlayerSettingsPopover
                                            open=settings_open
                                            on_close=Callback::new(move |_| settings_open.set(false))
                                            speed=playback_rate
                                            on_speed_change=Callback::new(move |rate| {
                                                playback_rate.set(rate);
                                                if let Some(Some(v)) = video_ref.try_get_untracked() {
                                                    v.set_playback_rate(rate);
                                                }
                                                send_heartbeat_now();
                                            })
                                            toggles=settings_toggles
                                            on_toggle=Callback::new(move |(key, checked): (String, bool)| {
                                                match key.as_str() {
                                                    "subtitles" => subtitles_enabled.set(checked),
                                                    "secondary-sub" => secondary_pinned.set(checked),
                                                    "blur-sub" => {
                                                        if settings.with_untracked(|s| s.subtitles.blur_subtitles) != checked {
                                                            toggle_blur_subtitles();
                                                        }
                                                    }
                                                    "pitch-black-borders" => {
                                                        if settings.with_untracked(|s| s.general.pitch_black_video_borders) != checked {
                                                            toggle_pitch_black_borders();
                                                        }
                                                    }
                                                    "loop-cue" => {
                                                        if checked {
                                                            if loop_cue.get_untracked().is_none() {
                                                                toggle_loop_cue();
                                                            }
                                                        } else {
                                                            loop_cue.set(None);
                                                        }
                                                    }
                                                    "auto-pause" => {
                                                        if settings.with_untracked(|s| s.general.auto_pause_at_cue_end) != checked {
                                                            toggle_ap_inner();
                                                        }
                                                    }
                                                    "transcript" => show_transcript.set(checked),
                                                    "pip" => pip_active.set(checked),
                                                    _ => {}
                                                }
                                            })
                                            actions=settings_actions
                                            on_action=Callback::new(move |key: String| {
                                                match key.as_str() {
                                                    "replay-cue" => replay_previous_cue(),
                                                    "prev-cue" => jump_cue(-1),
                                                    "next-cue" => jump_cue(1),
                                                    "bookmark" => bm_inner(),
                                                    "mine" => mine_current(),
                                                    "prev-ep" => {
                                                        if let Some(fid) = prev_episode_fid.get_untracked() {
                                                            switch_episode(fid);
                                                        }
                                                    }
                                                    "next-ep" => {
                                                        if let Some(fid) = next_episode_fid.get_untracked() {
                                                            switch_episode(fid);
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                                settings_open.set(false);
                                            })
                                        />
                                        {move || {
                                            bar_layout
                                                .read()
                                                .right
                                                .iter()
                                                .any(|id| id == "fullscreen")
                                                .then(|| render_bar_item("fullscreen"))
                                        }}
                                    }
                                }
                            />
                        }
                    }
                >
                    <video
                        node_ref=video_ref
                        src=move || stream_url.get()
                        data-pitch-black-borders=move || {
                            settings.with(|s| s.general.pitch_black_video_borders).then_some("")
                        }
                        preload="metadata"
                        playsinline
                        on:loadedmetadata=move |_| {
                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                let known_dur = stream_info
                                    .try_get_untracked()
                                    .flatten()
                                    .and_then(|s| s.duration_sec)
                                    .unwrap_or(0.0);
                                let dur = v.duration();
                                let best_dur = if dur.is_finite() && dur > 0.0 {
                                    dur.max(known_dur)
                                } else {
                                    known_dur
                                };
                                if best_dur > 0.0 {
                                    duration.try_set(best_dur);
                                }
                                preview::sync_buffered_ranges(&v, buffered_ranges);
                                let rate = settings.get_untracked().general.default_playback_rate;
                                let cur_rate = playback_rate.try_get_untracked().unwrap_or(rate);
                                v.set_playback_rate(cur_rate);
                                if let Some(Some(seek_pos)) = pending_seek.try_get_untracked() {
                                    v.set_current_time(seek_pos);
                                    current_time.try_set(seek_pos);
                                    pending_seek.try_set(None);
                                }
                                if should_autoplay.try_get_untracked() == Some(true) && v.paused() {
                                    let _ = v.play();
                                }
                            }
                        }
                        on:progress=move |_| {
                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                preview::sync_buffered_ranges(&v, buffered_ranges);
                            }
                        }
                        on:timeupdate=move |_| {
                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                preview::sync_buffered_ranges(&v, buffered_ranges);
                                if pause_hold_visible.try_get_untracked() == Some(true) {
                                    let advanced = pause_hold_time
                                        .get_value()
                                        .is_none_or(|t0| (v.current_time() - t0).abs() > 0.015);
                                    if advanced && v.ready_state() >= 2 {
                                        pause_hold_visible.try_set(false);
                                    }
                                }
                            }
                            observe.run(ObservationEvent::Time);
                            let _ = enforce_loop_and_silence_ff_cb.try_run(());
                        }
                        on:playing=move |_| {
                            is_buffering.try_set(false);
                            paused_since_ms.set_value(None);
                            normalize_audio.run(());
                            observe.run(ObservationEvent::Playing);
                            record_playback.run(PlaybackEvent::Playing);
                        }
                        on:seeking=move |_| {
                            is_buffering.try_set(true);
                            observe.run(ObservationEvent::Seeking);
                            record_playback.run(PlaybackEvent::Waiting);
                        }
                        on:seeked=move |_| {
                            is_buffering.try_set(false);
                            observe.run(ObservationEvent::Seeked);
                            record_playback.run(PlaybackEvent::Playing);
                        }
                        on:emptied=move |_| {
                            buffered_ranges.try_set(Vec::new());
                            observe.run(ObservationEvent::Reset);
                            record_playback.run(PlaybackEvent::Finished);
                        }
                        on:play=move |_| {
                            let long_pause = paused_since_ms
                                .get_value()
                                .is_some_and(|since| js_sys::Date::now() - since >= 15_000.0);
                            if long_pause && pause_hold_visible.try_get_untracked() != Some(true) {
                                arm_pause_hold();
                            }
                            record_playback.run(PlaybackEvent::Resuming);
                            is_playing.try_set(true);
                            is_buffering.try_set(false);
                            should_autoplay.try_set(false);
                            episode_ended.try_set(false);
                            bump_controls();
                            send_heartbeat_now();
                        }
                        on:pause=move |_| {
                            observe.run(ObservationEvent::Pause);
                            record_playback.run(PlaybackEvent::Pausing);
                            is_playing.try_set(false);
                            is_buffering.try_set(false);
                            should_autoplay.try_set(false);
                            paused_since_ms.set_value(Some(js_sys::Date::now()));
                            capture_pause_frame();
                            controls_visible.try_set(true);
                            send_heartbeat_now();
                        }
                        on:ended=move |_| {
                            observe.run(ObservationEvent::Ended);
                            record_playback.run(PlaybackEvent::Finished);
                            is_playing.try_set(false);
                            is_buffering.try_set(false);
                            should_autoplay.try_set(false);
                            controls_visible.try_set(true);
                            episode_ended.try_set(true);
                            send_heartbeat_now();
                        }
                        on:ratechange=move |_| observe.run(ObservationEvent::Rate)
                        on:waiting=move |_| {
                            observe.run(ObservationEvent::Waiting);
                            record_playback.run(PlaybackEvent::Waiting);
                            is_buffering.try_set(true);
                        }
                        on:stalled=move |_| {
                            let wants_play = video_ref
                                .try_get_untracked()
                                .flatten()
                                .is_some_and(|v| !v.paused())
                                || should_autoplay.try_get_untracked() == Some(true);
                            if wants_play {
                                is_buffering.try_set(true);
                            }
                        }
                        on:canplay=move |_| {
                            is_buffering.try_set(false);
                            video_error.try_set(None);
                            let _ = auto_error_retries.try_set_value(0);
                            let _ = stall_polls.try_set_value(0);
                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                preview::sync_buffered_ranges(&v, buffered_ranges);
                                if should_autoplay.try_get_untracked() == Some(true) && v.paused() {
                                    let _ = v.play();
                                }
                            }
                        }
                        on:error=move |_| {
                            is_buffering.try_set(false);
                            let wants_play = video_ref
                                .try_get_untracked()
                                .flatten()
                                .is_some_and(|v| !v.paused())
                                || should_autoplay.try_get_untracked() == Some(true);
                            if !wants_play {
                                // Idle HTTP/range drop while paused: defer reconnect until the user presses Play.
                                needs_reconnect_on_play.set_value(true);
                                return;
                            }
                            let retries = auto_error_retries
                                .try_update_value(|n| {
                                    *n = n.saturating_add(1);
                                    *n
                                })
                                .unwrap_or(99);
                            if retries <= 1 {
                                trigger_reconnect.run((true, true));
                                return;
                            }
                            record_playback.run(PlaybackEvent::Finished);
                            video_error.try_set(Some(
                                "Playback interrupted or codec unsupported. Use Reconnect stream to retry without restarting Miiru.".to_string(),
                            ));
                        }
                    />
                    <canvas
                        node_ref=pause_hold_canvas_ref
                        class="miiru-pause-hold-frame"
                        class:is-visible=move || pause_hold_visible.get()
                        aria-hidden="true"
                    />
                </MediaPlayer>
                </PlayerLayout>
                        <div class="player-actions" role="group" aria-label="Episode actions">
                            <div class="player-action-group player-episode-selectors" role="group" aria-label="Episode selection">
                            <Show when=move || { video_groups.get().len() > 1 }>
                                <select
                                    class="ak-input season-select"
                                    aria-label="Season" title="Season"
                                    prop:value=move || active_group_key.get()
                                    on:change=move |ev| {
                                        let el: HtmlElement = event_target(&ev);
                                        let _ = el.blur();
                                        let next_key = event_target_value(&ev);
                                        if let Some(group) = video_groups.get_untracked().into_iter().find(|g| g.key == next_key)
                                            && let Some(first) = group.files.first()
                                        {
                                            switch_episode(first.file_id);
                                        }
                                    }
                                >
                                    <For
                                        each=move || video_groups.get()
                                        key=|g| g.key.clone()
                                        children=move |group| {
                                            let label = format!("{} ({})", group.label, group.files.len());
                                            view! {
                                                <option value=group.key>{label}</option>
                                            }
                                        }
                                    />
                                </select>
                            </Show>

                            <Show when=move || {
                                active_group_files.get().len() > 1
                                    || stream_info.get().map(|s| s.files.len() > 1).unwrap_or(false)
                            }>
                                <select
                                    class="ak-input file-select"
                                    aria-label="Episode" title="Episode"
                                    prop:value=move || selected_file_id.get().to_string()
                                    on:change=move |ev| {
                                        let el: HtmlElement = event_target(&ev);
                                        let _ = el.blur();
                                        if let Ok(fid) = event_target_value(&ev).parse::<usize>() {
                                            switch_episode(fid);
                                        }
                                    }
                                >
                                    <For
                                        each=move || active_group_files.get()
                                        key=|f| f.file_id
                                        children=move |file| {
                                            let label = short_episode_label(&file.name, file.length);
                                            view! {
                                                <option value=file.file_id.to_string()>{label}</option>
                                            }
                                        }
                                    />
                                </select>
                            </Show>

                            </div>
                            <div class="player-action-group player-study-actions" role="group" aria-label="Study and library">
                            <Button
                                variant=ButtonVariant::Ghost
                                size=ButtonSize::Small
                                accessible_label="View mined vocabulary"
                                on_press=Callback::new(move |_| show_mined_modal.set(true))
                            >
                                <IconBookOpen size=14 />
                                <span>{move || format!("Words · {}", episode_mined_words.get().len())}</span>
                            </Button>

                            <Button
                                variant=ButtonVariant::Ghost
                                size=ButtonSize::Small
                                attr:title="Bookmarks" accessible_label="View bookmarked subtitle cues"
                                on_press=Callback::new(move |_| show_bookmarks_modal.set(true))
                            >
                                <IconBookmark size=14 filled=Signal::derive(move || !episode_bookmarks.get().is_empty()) />
                                <span>{move || episode_bookmarks.get().len().to_string()}</span>
                            </Button>

                            <Button
                                variant=ButtonVariant::Secondary
                                size=ButtonSize::Small
                                pressed=is_current_favourited
                                attr:title="Favourite" accessible_label="Toggle favourite"
                                on_press=Callback::new(move |_| {
                                    let Some(info) = stream_info.get_untracked() else {
                                        return;
                                    };
                                    let key = normalize_anime_group_key(&info.name);
                                    let existing_id = favourites
                                        .get_untracked()
                                        .into_iter()
                                        .find(|f| f.anime_key == key)
                                        .map(|f| f.id);
                                    if let Some(fid_del) = existing_id {
                                        leptos::task::spawn_local(async move {
                                            if api::delete_favourite(fid_del).await.is_ok() {
                                                favourites.try_update(|list| list.retain(|f| f.id != fid_del));
                                            }
                                        });
                                    } else {
                                        let mag = magnet_or_url.get_untracked();
                                        let fallback_magnet = if mag.is_empty() {
                                            format!("magnet:?xt=urn:btih:{}", info.info_hash)
                                        } else {
                                            mag
                                        };
                                        let req = UpsertFavouriteRequest {
                                            torrent_title: info.name,
                                            magnet_or_url: fallback_magnet,
                                            tracker_id: None,
                                            page_url: None,
                                            size_formatted: None,
                                        };
                                        leptos::task::spawn_local(async move {
                                            if let Ok(saved) = api::save_favourite(&req).await {
                                                favourites.try_update(|list| {
                                                    list.retain(|f| f.anime_key != saved.anime_key);
                                                    list.insert(0, saved);
                                                });
                                            }
                                        });
                                    }
                                })
                            >
                                <IconHeart size=14 filled=is_current_favourited />
                            </Button>

                            </div>
                            <div class="player-action-group player-session-actions" role="group" aria-label="Playback session">
                            <Show when=move || settings.with(|s| s.watch_together_configured()) || wt_room_id.get().is_some()>
                                <Button
                                    variant=ButtonVariant::Secondary
                                    size=ButtonSize::Small
                                    pressed=Signal::derive(move || wt_room_id.get().is_some())
                                    accessible_label="Watch together"
                                    on_press=Callback::new(move |_| {
                                        wt_modal_open.set(true);
                                        if wt_room_id.get_untracked().is_none() {
                                            let _ = push_wt_room_cb.try_run((wt_use_pin.get_untracked(), false));
                                        }
                                    })
                                >
                                    <IconUsers size=14 />
                                    <span>
                                        {move || {
                                            if wt_room_id.get().is_some() {
                                                format!("Watch together ({})", wt_participant_count.get())
                                            } else {
                                                "Watch together".to_string()
                                            }
                                        }}
                                    </span>
                                </Button>
                            </Show>

                            <EpisodeDownload
                                episode=episode open=download_open
                                subtitles=Signal::derive(move || EpisodeSubtitles {
                                    primary: subtitle_track.get(), primary_offset_ms: subtitle_offset_ms.get(),
                                    secondary: secondary_subtitle_track.get(), secondary_offset_ms: secondary_subtitle_offset_ms.get(),
                                })
                            />
                            <Button
                                variant=ButtonVariant::Danger
                                size=ButtonSize::Small
                                accessible_label="Stop stream"
                                on_press=Callback::new(move |_| {
                                    send_heartbeat_now();
                                    if let Some(rid) = wt_room_id.try_get_untracked().flatten() {
                                        wt_room_id.try_set(None);
                                        wt_participants.try_set(Vec::new());
                                        let cid = api::effective_watch_together_client_id(&settings.get_untracked().watch_together.client_id);
                                        leptos::task::spawn_local(async move {
                                            let _ = api::leave_watch_together_room(&rid, Some(&cid)).await;
                                        });
                                    }
                                    if let Some(info) = stream_info.get_untracked() {
                                        let tid = info.torrent_id;
                                        leptos::task::spawn_local(async move {
                                            let _ = api::stop_stream(tid).await;
                                            launch.try_set(None);
                                            on_back_home.run(());
                                        });
                                    }
                                })
                            >
                                <IconSquare size=14 />
                                <span>"Stop"</span>
                            </Button>
                            </div>
                        </div>
                </div>

                <Show when=move || video_error.get().is_some()>
                    <AkNotice tone=Tone::Danger announce=true>
                        <div class="ak-cluster" style="justify-content: space-between; align-items: center;">
                            <span>{move || video_error.get().unwrap_or_default()}</span>
                            <Button
                                variant=ButtonVariant::Secondary
                                size=ButtonSize::Small
                                on_press=Callback::new(move |_| {
                                    let _ = auto_error_retries.try_set_value(0);
                                    trigger_reconnect.run((true, true));
                                })
                            >
                                "Reconnect stream"
                            </Button>
                        </div>
                    </AkNotice>
                </Show>

                <EpisodeStatistics
                    track=subtitle_track offset_ms=subtitle_offset_ms deck_words=anki_words
                    seek=Callback::new(move |sec| { episode_ended.try_set(false); seek_to(sec); })
                />

                <div class="airplane-subtitle-tools"
                    hidden=move || airplane_active.get() && !airplane_tracks_open.get()
                    role=move || airplane_active.get().then_some("dialog")
                    aria-modal=move || airplane_active.get().then_some("true")
                    aria-label=move || airplane_active.get().then_some("Miiru subtitle sources")
                >
                <Show when=move || airplane_active.get()>
                    <button type="button" class="airplane-subtitle-close" node_ref=airplane_subtitle_close
                        on:click=move |_| close_airplane_tracks()>"Return to cockpit"</button>
                </Show>
                <Section
                    title="Subtitles"
                    class="subtitle-drawer"
                >
                    <div class="miiru-section-toolbar">
                        <div>
                            <p class="miiru-muted-note">
                                {move || {
                                    subtitle_track
                                        .get()
                                        .map(|t| format!("Primary: {} ({} cues)", t.label, t.cues.len()))
                                        .unwrap_or_else(|| "No subtitle track selected.".to_string())
                                }}
                            </p>
                            {move || {
                                secondary_subtitle_track.get().map(|t| view! {
                                    <p class="miiru-muted-note secondary-sub-summary">
                                        {format!("Secondary: {} ({} cues) · {}", t.label, t.cues.len(), key_hint(Action::Peek))}
                                    </p>
                                })
                            }}
                        </div>

                        <div class="sub-drawer-controls">
                            <div class="sub-offset-box">
                                <span class="ak-field-label">"Timing"</span>
                                <Button
                                    variant=ButtonVariant::Secondary
                                    size=ButtonSize::Small
                                    accessible_label="Delay subtitles -0.5s"
                                    on_press=Callback::new(move |_| {
                                        subtitle_offset_ms.update(|o| *o -= 500);
                                        send_heartbeat_now();
                                    })
                                >
                                    "-0.5s"
                                </Button>
                                <Badge tone=Tone::Neutral>
                                    {move || format!("{:+.1}s", subtitle_offset_ms.get() as f64 / 1000.0)}
                                </Badge>
                                <Button
                                    variant=ButtonVariant::Secondary
                                    size=ButtonSize::Small
                                    accessible_label="Advance subtitles +0.5s"
                                    on_press=Callback::new(move |_| {
                                        subtitle_offset_ms.update(|o| *o += 500);
                                        send_heartbeat_now();
                                    })
                                >
                                    "+0.5s"
                                </Button>
                                <Show when=move || subtitle_track.with(Option::is_some)>
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        size=ButtonSize::Small
                                        accessible_label="Align subtitle cue to current playback time"
                                        on_press=Callback::new(move |_| sync_current_or_nearest_cue())
                                    >
                                        "Sync to playback"
                                    </Button>
                                </Show>
                                <Show when=move || subtitle_offset_ms.get() != 0>
                                    <Button
                                        variant=ButtonVariant::Ghost
                                        size=ButtonSize::Small
                                        on_press=Callback::new(move |_| {
                                            subtitle_offset_ms.set(0);
                                            send_heartbeat_now();
                                        })
                                    >
                                        "Reset"
                                    </Button>
                                </Show>
                            </div>

                            <Show when=move || secondary_subtitle_track.with(Option::is_some)>
                                <div class="sub-offset-box">
                                    <span class="ak-field-label">"Secondary timing"</span>
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        size=ButtonSize::Small
                                        accessible_label="Delay secondary subtitle -0.5s"
                                        on_press=Callback::new(move |_| {
                                            secondary_subtitle_offset_ms.update(|o| *o -= 500);
                                            send_heartbeat_now();
                                        })
                                    >
                                        "-0.5s"
                                    </Button>
                                    <Badge tone=Tone::Neutral>
                                        {move || format!("{:+.1}s", secondary_subtitle_offset_ms.get() as f64 / 1000.0)}
                                    </Badge>
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        size=ButtonSize::Small
                                        accessible_label="Advance secondary subtitle +0.5s"
                                        on_press=Callback::new(move |_| {
                                            secondary_subtitle_offset_ms.update(|o| *o += 500);
                                            send_heartbeat_now();
                                        })
                                    >
                                        "+0.5s"
                                    </Button>
                                    <Show when=move || secondary_subtitle_offset_ms.get() != 0>
                                        <Button
                                            variant=ButtonVariant::Ghost
                                            size=ButtonSize::Small
                                            on_press=Callback::new(move |_| {
                                                secondary_subtitle_offset_ms.set(0);
                                                send_heartbeat_now();
                                            })
                                        >
                                            "Reset"
                                        </Button>
                                    </Show>
                                    <Button
                                        variant=ButtonVariant::Ghost
                                        size=ButtonSize::Small
                                        on_press=Callback::new(move |_| {
                                            secondary_subtitle_track.set(None);
                                            secondary_subtitle_offset_ms.set(0);
                                            secondary_pinned.set(false);
                                            send_heartbeat_now();
                                        })
                                    >
                                        "Clear secondary"
                                    </Button>
                                </div>
                            </Show>
                        </div>
                    </div>
                    <Show when=move || !is_youtube.get()>
                        <SegmentedPicker
                            name="player-sub-source"
                            label="Subtitle source"
                            size=ButtonSize::Small
                            items=vec![
                                PickerItem::new("jimaku", "Jimaku.cc"),
                                PickerItem::new("embedded", "Embedded"),
                                PickerItem::new("local", "Local file"),
                            ]
                            selected=Signal::derive(move || match sub_drawer_tab.get() {
                                SubtitleDrawerTab::Jimaku => "jimaku".to_string(),
                                SubtitleDrawerTab::Embedded => "embedded".to_string(),
                                SubtitleDrawerTab::LocalFile => "local".to_string(),
                            })
                            on_change=Callback::new(move |val: String| {
                                sub_drawer_tab.set(match val.as_str() {
                                    "embedded" => SubtitleDrawerTab::Embedded,
                                    "local" => SubtitleDrawerTab::LocalFile,
                                    _ => SubtitleDrawerTab::Jimaku,
                                });
                            })
                        />
                    </Show>

                    <Show when=move || !is_youtube.get() && sub_drawer_tab.get() == SubtitleDrawerTab::Jimaku>
                        <div class="jimaku-panel">
                            <div class="jimaku-search-row">
                                <input
                                    class="ak-input miiru-flex-1"
                                    type="text"
                                    placeholder="Title on Jimaku.cc..."
                                    prop:value=move || jimaku_query.get()
                                    on:input=move |ev| jimaku_query.set(event_target_value(&ev))
                                />
                                <input
                                    class="ak-input episode-input"
                                    type="number"
                                    min="1"
                                    placeholder="Episode #"
                                    prop:value=move || jimaku_episode.get()
                                    on:input=move |ev| jimaku_episode.set(event_target_value(&ev))
                                />
                                <Button
                                    variant=ButtonVariant::Primary
                                    disabled=Signal::derive(move || jimaku_busy.get())
                                    on_press=Callback::new(move |_| do_jimaku_search())
                                >
                                    {move || if jimaku_busy.get() { "Searching..." } else { "Search Jimaku" }}
                                </Button>
                            </div>

                            <Show when=move || jimaku_status.get().is_some()>
                                <AkNotice tone=Tone::Info announce=true>
                                    {move || jimaku_status.get().unwrap_or_default()}
                                </AkNotice>
                            </Show>

                            <div class="jimaku-columns">
                                <div class="jimaku-list" hidden=move || jimaku_entries.with(Vec::is_empty)>
                                    <h4>"Matches"</h4>
                                    <For
                                        each=move || jimaku_entries.get()
                                        key=|e| e.id
                                        children=move |entry| {
                                            let e_clone = entry.clone();
                                            let eid = entry.id;
                                            let is_sel = move || {
                                                jimaku_selected_entry.get().map(|s| s.id) == Some(eid)
                                            };
                                            view! {
                                                <button
                                                    type="button"
                                                    class=move || if is_sel() { "list-item-btn active" } else { "list-item-btn" }
                                                    on:click=move |_| load_jimaku_entry(e_clone.clone())
                                                >
                                                    <strong>{entry.name.clone()}</strong>
                                                    {entry.japanese_name.clone().map(|ja| view! { <span class="text-sub">{ja}</span> })}
                                                </button>
                                            }
                                        }
                                    />
                                </div>

                                <div class="jimaku-list" hidden=move || jimaku_files.with(Vec::is_empty)>
                                    <h4>"Subtitle files"</h4>
                                    <For
                                        each=move || jimaku_files.get()
                                        key=|f| f.url.clone()
                                        children=move |file| {
                                            let file_browse = file.clone();
                                            let furl = file.url.clone();
                                            let fname = file.name.clone();
                                            let furl_sec = file.url.clone();
                                            let fname_sec = file.name.clone();
                                            let is_zip = is_archive_filename(&fname);
                                            view! {
                                                <div class="jimaku-file-row">
                                                    <span class="jimaku-file-name">{file.name.clone()}</span>
                                                    <span class="text-sub">{format_bytes(file.size)}</span>
                                                    {is_zip.then(|| {
                                                        let zip_file = file_browse.clone();
                                                        view! {
                                                            <Button
                                                                variant=ButtonVariant::Secondary
                                                                size=ButtonSize::Small
                                                                accessible_label="Open and choose any subtitle file inside this archive"
                                                                disabled=Signal::derive(move || jimaku_archive_busy.get())
                                                                on_press=Callback::new(move |_| {
                                                                    let zf = zip_file.clone();
                                                                    jimaku_archive_source.set(Some(zf.clone()));
                                                                    jimaku_archive_entries.set(Vec::new());
                                                                    jimaku_archive_filter.set(String::new());
                                                                    jimaku_archive_busy.set(true);
                                                                    jimaku_status.set(None);
                                                                    leptos::task::spawn_local(async move {
                                                                        match api::fetch_jimaku_archive_files(&zf.url, &zf.name).await {
                                                                            Ok(entries) => {
                                                                                jimaku_archive_entries.try_set(entries);
                                                                            }
                                                                            Err(e) => {
                                                                                jimaku_status.try_set(Some(e));
                                                                            }
                                                                        }
                                                                        jimaku_archive_busy.try_set(false);
                                                                    });
                                                                })
                                                            >
                                                                "Browse Pack"
                                                            </Button>
                                                        }
                                                    })}
                                                    <Button
                                                        variant=ButtonVariant::Primary
                                                        size=ButtonSize::Small
                                                        on_press=Callback::new(move |_| {
                                                            let u = furl.clone();
                                                            let n = fname.clone();
                                                            let ep = jimaku_episode.get_untracked().trim().parse::<u32>().ok();
                                                            let cur_fname = active_file_name.get_untracked();
                                                            let cur_season = parse_season_number(&cur_fname);
                                                            jimaku_busy.set(true);
                                                            leptos::task::spawn_local(async move {
                                                                match api::download_jimaku_subtitle_with_opts(
                                                                    &u,
                                                                    &n,
                                                                    None,
                                                                    ep,
                                                                    cur_season,
                                                                    Some(&cur_fname),
                                                                )
                                                                .await
                                                                {
                                                                    Ok(track) => {
                                                                        jimaku_status.try_set(Some(format!(
                                                                            "Loaded {} ({} cues)",
                                                                            track.label,
                                                                            track.cues.len()
                                                                        )));
                                                                        subtitle_track.try_set(Some(track));
                                                                        subtitles_enabled.try_set(true);
                                                                        send_heartbeat_now();
                                                                    }
                                                                    Err(e) => {
                                                                        jimaku_status.try_set(Some(e));
                                                                    }
                                                                }
                                                                jimaku_busy.try_set(false);
                                                            });
                                                        })
                                                    >
                                                        {if is_zip { "Auto-Load Ep" } else { "Load" }}
                                                    </Button>
                                                    <Button
                                                        variant=ButtonVariant::Secondary
                                                        size=ButtonSize::Small
                                                        accessible_label="Load as hidden secondary translation"
                                                        on_press=Callback::new(move |_| {
                                                            let u = furl_sec.clone();
                                                            let n = fname_sec.clone();
                                                            let ep = jimaku_episode.get_untracked().trim().parse::<u32>().ok();
                                                            let cur_fname = active_file_name.get_untracked();
                                                            let cur_season = parse_season_number(&cur_fname);
                                                            jimaku_busy.set(true);
                                                            leptos::task::spawn_local(async move {
                                                                match api::download_jimaku_subtitle_with_opts(
                                                                    &u,
                                                                    &n,
                                                                    None,
                                                                    ep,
                                                                    cur_season,
                                                                    Some(&cur_fname),
                                                                )
                                                                .await
                                                                {
                                                                    Ok(track) => {
                                                                        jimaku_status.try_set(Some(format!(
                                                                            "Loaded secondary {} ({} cues)",
                                                                            track.label,
                                                                            track.cues.len()
                                                                        )));
                                                                        secondary_subtitle_track.try_set(Some(track));
                                                                        subtitles_enabled.try_set(true);
                                                                        send_heartbeat_now();
                                                                    }
                                                                    Err(e) => {
                                                                        jimaku_status.try_set(Some(e));
                                                                    }
                                                                }
                                                                jimaku_busy.try_set(false);
                                                            });
                                                        })
                                                    >
                                                        "Load 2nd"
                                                    </Button>
                                                </div>
                                            }
                                        }
                                    />
                                </div>
                            </div>

                            {move || {
                                jimaku_archive_source.get().map(|zip_src| {
                                    let zip_url = zip_src.url.clone();
                                    let zip_name = zip_src.name.clone();
                                    view! {
                                        <div class="archive-browser">
                                            <Section>
                                                <div class="miiru-section-toolbar">
                                                    <div>
                                                        <h4>{format!("Archive Contents: {}", zip_name)}</h4>
                                                        <p class="miiru-muted-note">
                                                            {move || {
                                                                if jimaku_archive_busy.get() {
                                                                    "Extracting subtitle list from archive...".to_string()
                                                                } else {
                                                                    format!("{} subtitle files inside pack — choose any file to load", jimaku_archive_entries.get().len())
                                                                }
                                                            }}
                                                        </p>
                                                    </div>
                                                    <Button
                                                        variant=ButtonVariant::Ghost
                                                        size=ButtonSize::Small
                                                        on_press=Callback::new(move |_| {
                                                            jimaku_archive_source.set(None);
                                                            jimaku_archive_entries.set(Vec::new());
                                                        })
                                                    >
                                                        "Close"
                                                    </Button>
                                                </div>

                                                <input
                                                    class="ak-input"
                                                    type="text"
                                                    placeholder="Filter inside pack (e.g. S02, 05, WebRip)..."
                                                    prop:value=move || jimaku_archive_filter.get()
                                                    on:input=move |ev| jimaku_archive_filter.set(event_target_value(&ev))
                                                />

                                            <div class="archive-entry-list">
                                                <For
                                                    each=move || {
                                                        let needle = jimaku_archive_filter.get().trim().to_ascii_lowercase();
                                                        jimaku_archive_entries
                                                            .get()
                                                            .into_iter()
                                                            .filter(|e| needle.is_empty() || e.path.to_ascii_lowercase().contains(&needle))
                                                            .collect::<Vec<_>>()
                                                    }
                                                    key=|e| e.path.clone()
                                                    children=move |entry| {
                                                        let e_path = entry.path.clone();
                                                        let u = zip_url.clone();
                                                        let n = zip_name.clone();
                                                        let e_path_sec = entry.path.clone();
                                                        let u_sec = zip_url.clone();
                                                        let n_sec = zip_name.clone();
                                                        let tag = match (entry.season, entry.episode) {
                                                            (Some(s), Some(ep)) => Some(format!("S{s:02} · Ep {ep:02}")),
                                                            (None, Some(ep)) => Some(format!("Ep {ep:02}")),
                                                            (Some(s), None) => Some(format!("Season {s}")),
                                                            (None, None) => None,
                                                        };
                                                        view! {
                                                            <div class="jimaku-file-row">
                                                                {tag.map(|t| view! { <Badge tone=Tone::Info>{t}</Badge> })}
                                                                <span class="jimaku-file-name">{entry.path.clone()}</span>
                                                                <span class="miiru-muted-note">{format_bytes(entry.size)}</span>
                                                                <Button
                                                                    variant=ButtonVariant::Primary
                                                                    size=ButtonSize::Small
                                                                    disabled=Signal::derive(move || jimaku_busy.get())
                                                                    on_press=Callback::new(move |_| {
                                                                        let u2 = u.clone();
                                                                        let n2 = n.clone();
                                                                        let p2 = e_path.clone();
                                                                        jimaku_busy.set(true);
                                                                        leptos::task::spawn_local(async move {
                                                                            match api::download_jimaku_subtitle_with_opts(
                                                                                &u2,
                                                                                &n2,
                                                                                Some(&p2),
                                                                                None,
                                                                                None,
                                                                                None,
                                                                            )
                                                                            .await
                                                                            {
                                                                                Ok(track) => {
                                                                                    jimaku_status.try_set(Some(format!(
                                                                                        "Loaded {} ({} cues)",
                                                                                        track.label,
                                                                                        track.cues.len()
                                                                                    )));
                                                                                    subtitle_track.try_set(Some(track));
                                                                                    subtitles_enabled.try_set(true);
                                                                                    send_heartbeat_now();
                                                                                }
                                                                                Err(e) => {
                                                                                    jimaku_status.try_set(Some(e));
                                                                                }
                                                                            }
                                                                            jimaku_busy.try_set(false);
                                                                        });
                                                                    })
                                                                >
                                                                    "Load"
                                                                </Button>
                                                                <Button
                                                                    variant=ButtonVariant::Secondary
                                                                    size=ButtonSize::Small
                                                                    accessible_label="Load as hidden secondary translation"
                                                                    disabled=Signal::derive(move || jimaku_busy.get())
                                                                    on_press=Callback::new(move |_| {
                                                                        let u2 = u_sec.clone();
                                                                        let n2 = n_sec.clone();
                                                                        let p2 = e_path_sec.clone();
                                                                        jimaku_busy.set(true);
                                                                        leptos::task::spawn_local(async move {
                                                                            match api::download_jimaku_subtitle_with_opts(
                                                                                &u2,
                                                                                &n2,
                                                                                Some(&p2),
                                                                                None,
                                                                                None,
                                                                                None,
                                                                            )
                                                                            .await
                                                                            {
                                                                                Ok(track) => {
                                                                                    jimaku_status.try_set(Some(format!(
                                                                                        "Loaded secondary {} ({} cues)",
                                                                                        track.label,
                                                                                        track.cues.len()
                                                                                    )));
                                                                                    secondary_subtitle_track.try_set(Some(track));
                                                                                    subtitles_enabled.try_set(true);
                                                                                    send_heartbeat_now();
                                                                                }
                                                                                Err(e) => {
                                                                                    jimaku_status.try_set(Some(e));
                                                                                }
                                                                            }
                                                                            jimaku_busy.try_set(false);
                                                                        });
                                                                    })
                                                                >
                                                                    "Load 2nd"
                                                                </Button>
                                                            </div>
                                                        }
                                                    }
                                                />
                                            </div>
                                        </Section>
                                        </div>
                                    }
                                })
                            }}
                        </div>
                    </Show>

                    <Show when=move || is_youtube.get() || sub_drawer_tab.get() == SubtitleDrawerTab::Embedded>
                        <div class="embedded-panel">
                            <Show when=move || !is_youtube.get()>
                                <div class="ak-cluster">
                                    <Button
                                        variant=ButtonVariant::Primary
                                        disabled=Signal::derive(move || embedded_busy.get())
                                        on_press=Callback::new(move |_| load_embedded_subs(None, false))
                                    >
                                        {move || if embedded_busy.get() { "Scanning MKV..." } else { "Scan & Auto-Extract Japanese Track" }}
                                    </Button>
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        disabled=Signal::derive(move || embedded_busy.get())
                                        on_press=Callback::new(move |_| auto_extract_secondary_embedded())
                                    >
                                        "Scan & Auto-Extract Secondary Track"
                                    </Button>
                                </div>
                            </Show>

                            <Show when=move || is_youtube.get() && embedded_busy.get() && embedded_list.with(|l| l.is_empty())>
                                <p class="miiru-muted-note">"Loading YouTube subtitles..."</p>
                            </Show>

                            <Show when=move || is_youtube.get() && !embedded_busy.get() && embedded_list.with(|l| l.is_empty())>
                                <p class="miiru-muted-note">"No subtitles or automatic captions found for this YouTube video."</p>
                            </Show>

                            <Show when=move || embedded_status.get().is_some()>
                                <AkNotice tone=Tone::Info announce=true>
                                    {move || embedded_status.get().unwrap_or_default()}
                                </AkNotice>
                            </Show>

                            <div class="embedded-list">
                                <For
                                    each=move || embedded_list.get()
                                    key=|t| t.stream_index
                                    children=move |t| {
                                        let sidx = t.stream_index;
                                        let is_yt_track = t.codec.starts_with("youtube");
                                        let label = if is_yt_track {
                                            format!(
                                                "[{}] {}",
                                                t.language.clone().unwrap_or_else(|| "und".into()),
                                                t.title.clone().unwrap_or_else(|| "Subtitle".into())
                                            )
                                        } else {
                                            format!(
                                                "#{} [{}] {} ({})",
                                                t.stream_index,
                                                t.language.clone().unwrap_or_else(|| "und".into()),
                                                t.title.clone().unwrap_or_else(|| "Untitled".into()),
                                                t.codec
                                            )
                                        };
                                        view! {
                                            <div class="embedded-track-chip">
                                                <span class="embedded-track-label">{label}</span>
                                                <Button
                                                    variant=ButtonVariant::Primary
                                                    size=ButtonSize::Small
                                                    disabled=Signal::derive(move || embedded_busy.get())
                                                    on_press=Callback::new(move |_| load_embedded_subs(Some(sidx), false))
                                                >
                                                    {if is_yt_track { "Load" } else { "Primary" }}
                                                </Button>
                                                <Button
                                                    variant=ButtonVariant::Secondary
                                                    size=ButtonSize::Small
                                                    accessible_label="Load as hidden translation"
                                                    disabled=Signal::derive(move || embedded_busy.get())
                                                    on_press=Callback::new(move |_| load_embedded_subs(Some(sidx), true))
                                                >
                                                    {if is_yt_track { "Load 2nd" } else { "2nd" }}
                                                </Button>
                                            </div>
                                        }
                                    }
                                />
                            </div>
                        </div>
                    </Show>

                    <Show when=move || !is_youtube.get() && sub_drawer_tab.get() == SubtitleDrawerTab::LocalFile>
                        <div class="local-sub-grid">
                            <div class="local-sub-panel">
                                <strong>"Primary Subtitle File"</strong>
                                <p class="miiru-muted-note">
                                    "Select a .srt, .ass, .ssa, or .vtt file for your main subtitles."
                                </p>
                                <input
                                    class="ak-input"
                                    type="file"
                                    accept=".srt,.ass,.ssa,.vtt"
                                    on:change=move |ev| load_local_file(ev, false)
                                />
                            </div>
                            <div class="local-sub-panel">
                                <strong>"Secondary Translation File (Hidden until T)"</strong>
                                <p class="miiru-muted-note">
                                    "Load a translated .srt, .ass, .ssa, or .vtt file. Use the translation button to reveal it."
                                </p>
                                <input
                                    class="ak-input"
                                    type="file"
                                    accept=".srt,.ass,.ssa,.vtt"
                                    on:change=move |ev| load_local_file(ev, true)
                                />
                            </div>
                        </div>
                    </Show>
                </Section>
                </div>

                <Show when=move || show_mined_modal.get()>
                    {move || {
                        let mined_modal_search = RwSignal::new(String::new());
                        let mined_modal_sort = RwSignal::new("newest".to_string());
                        let base_words = Memo::new(move |_| {
                            if mined_modal_all_anime.get() {
                                anime_mined_words.get()
                            } else {
                                episode_mined_words.get()
                            }
                        });
                        let filtered_modal_words = Memo::new(move |_| {
                            let query = mined_modal_search.get().trim().to_lowercase();
                            let sort_mode = mined_modal_sort.get();
                            let mut list = base_words
                                .get()
                                .into_iter()
                                .filter(|w| {
                                    if query.is_empty() {
                                        return true;
                                    }
                                    w.word.to_lowercase().contains(&query)
                                        || w.reading
                                            .as_deref()
                                            .is_some_and(|r| r.to_lowercase().contains(&query))
                                        || w.sentence.to_lowercase().contains(&query)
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
                        view! {
                            <div
                                class="miiru-modal-backdrop"
                                on:click=move |_| show_mined_modal.set(false)
                            >
                                <div
                                    class="miiru-modal-card miiru-modal-wide"
                                    role="dialog"
                                    aria-modal="true"
                                    on:click=move |ev| ev.stop_propagation()
                                >
                                    <Section title="Mined Vocabulary">
                                        <div class="ak-stack">
                                            <div class="miiru-section-toolbar">
                                                <SegmentedPicker
                                                    name="player-mined-scope"
                                                    label="Scope"
                                                    size=ButtonSize::Small
                                                    items=vec![
                                                        PickerItem::new(
                                                            "episode",
                                                            format!("This Episode ({})", episode_mined_words.get_untracked().len()),
                                                        ),
                                                        PickerItem::new(
                                                            "all",
                                                            format!("All Episodes ({})", anime_mined_words.get_untracked().len()),
                                                        ),
                                                    ]
                                                    selected=Signal::derive(move || {
                                                        if mined_modal_all_anime.get() { "all".to_string() } else { "episode".to_string() }
                                                    })
                                                    on_change=Callback::new(move |val: String| {
                                                        mined_modal_all_anime.set(val == "all");
                                                    })
                                                />
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    on_press=Callback::new(move |_| show_mined_modal.set(false))
                                                >
                                                    "Close"
                                                </Button>
                                            </div>

                                            <Show when=move || !base_words.get().is_empty()>
                                                <div class="mined-toolbar">
                                                    <input
                                                        type="text"
                                                        class="ak-input miiru-flex-1"
                                                        placeholder="Filter word, reading, or sentence…"
                                                        prop:value=move || mined_modal_search.get()
                                                        on:input=move |ev| mined_modal_search.set(event_target_value(&ev))
                                                    />
                                                    <select
                                                        class="ak-input"
                                                        prop:value=move || mined_modal_sort.get()
                                                        on:change=move |ev| mined_modal_sort.set(event_target_value(&ev))
                                                    >
                                                        <option value="newest">"Newest First"</option>
                                                        <option value="oldest">"Oldest First"</option>
                                                        <option value="episode">"Episode & Time"</option>
                                                        <option value="alpha">"Word (A-Z)"</option>
                                                    </select>
                                                </div>
                                            </Show>

                                            <Show
                                                when=move || !filtered_modal_words.get().is_empty()
                                                fallback=move || view! {
                                                    <EmptyState
                                                        title="No mined vocabulary yet"
                                                        description="Add a card with Yomitan or click Mine on any subtitle cue."
                                                    />
                                                }
                                            >
                                                <div class="mined-words-list">
                                                    <For
                                                        each=move || filtered_modal_words.get()
                                                        key=|w| w.id
                                                        children=move |item| {
                                                            let wid = item.id;
                                                            let item_hash = item.info_hash.clone();
                                                            let item_fid = item.file_id;
                                                            let cur_hash = stream_info.get_untracked().map(|s| s.info_hash).unwrap_or_default();
                                                            let can_jump = item_hash == cur_hash;
                                                            let seek_sec = item.timestamp_ms as f64 / 1000.0;
                                                            let ts = format_duration_sec(seek_sec);
                                                            let ep_tag = item
                                                                .episode_number
                                                                .map(|ep| format!("Ep {ep}"))
                                                                .unwrap_or_else(|| "Episode".to_string());
                                                            view! {
                                                                <div class="mined-word-item">
                                                                    <div class="mined-word-top">
                                                                        <div class="ak-cluster">
                                                                            <Badge tone=Tone::Info>{ep_tag}</Badge>
                                                                            <Badge tone=Tone::Neutral>{ts}</Badge>
                                                                        </div>
                                                                        <div class="ak-cluster">
                                                                            {can_jump.then(|| view! {
                                                                                <Button
                                                                                    variant=ButtonVariant::Primary
                                                                                    size=ButtonSize::Small
                                                                                    on_press=Callback::new(move |_| {
                                                                                        show_mined_modal.set(false);
                                                                                        if selected_file_id.try_get_untracked() == Some(item_fid) {
                                                                                            episode_ended.set(false);
                                                                                            seek_to(seek_sec);
                                                                                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                                                                                let _ = v.play();
                                                                                            }
                                                                                        } else {
                                                                                            switch_episode_at(item_fid, Some(seek_sec));
                                                                                        }
                                                                                    })
                                                                                >
                                                                                    <IconPlay size=12 />
                                                                                    <span>"Play"</span>
                                                                                </Button>
                                                                            })}
                                                                            <Button
                                                                                variant=ButtonVariant::Ghost
                                                                                size=ButtonSize::Small
                                                                                accessible_label="Remove mined word"
                                                                                on_press=Callback::new(move |_| {
                                                                                    leptos::task::spawn_local(async move {
                                                                                        if api::delete_mined_word(wid).await.is_ok() {
                                                                                            mined_words.try_update(|l| l.retain(|w| w.id != wid));
                                                                                        }
                                                                                    });
                                                                                })
                                                                            >
                                                                                <IconTrash2 size=13 />
                                                                            </Button>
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
                                        </div>
                                    </Section>
                                </div>
                            </div>
                        }
                    }}
                </Show>

                <Show when=move || show_bookmarks_modal.get()>
                    {move || {
                        let bm_search = RwSignal::new(String::new());
                        let bm_sort = RwSignal::new("newest".to_string());
                        let base_bms = Memo::new(move |_| {
                            if bookmarks_modal_all_anime.get() {
                                anime_bookmarks.get()
                            } else {
                                episode_bookmarks.get()
                            }
                        });
                        let filtered_bms = Memo::new(move |_| {
                            let query = bm_search.get().trim().to_lowercase();
                            let sort_mode = bm_sort.get();
                            let mut list = base_bms
                                .get()
                                .into_iter()
                                .filter(|b| {
                                    if query.is_empty() {
                                        return true;
                                    }
                                    b.sentence.to_lowercase().contains(&query)
                                        || b.secondary_text
                                            .as_deref()
                                            .is_some_and(|s| s.to_lowercase().contains(&query))
                                })
                                .collect::<Vec<_>>();
                            match sort_mode.as_str() {
                                "oldest" => list.sort_by_key(|b| b.id),
                                "episode" => list.sort_by_key(|b| {
                                    (b.episode_number.unwrap_or(u32::MAX), b.file_id, b.start_ms)
                                }),
                                _ => list.sort_by(|a, b| b.id.cmp(&a.id)),
                            }
                            list
                        });
                        view! {
                            <div
                                class="miiru-modal-backdrop"
                                on:click=move |_| show_bookmarks_modal.set(false)
                            >
                                <div
                                    class="miiru-modal-card miiru-modal-wide"
                                    role="dialog"
                                    aria-modal="true"
                                    on:click=move |ev| ev.stop_propagation()
                                >
                                    <Section title="Bookmarked Cues">
                                        <div class="ak-stack">
                                            <div class="miiru-section-toolbar">
                                                <SegmentedPicker
                                                    name="player-bm-scope"
                                                    label="Scope"
                                                    size=ButtonSize::Small
                                                    items=vec![
                                                        PickerItem::new(
                                                            "episode",
                                                            format!("This Episode ({})", episode_bookmarks.get_untracked().len()),
                                                        ),
                                                        PickerItem::new(
                                                            "all",
                                                            format!("All Episodes ({})", anime_bookmarks.get_untracked().len()),
                                                        ),
                                                    ]
                                                    selected=Signal::derive(move || {
                                                        if bookmarks_modal_all_anime.get() { "all".to_string() } else { "episode".to_string() }
                                                    })
                                                    on_change=Callback::new(move |val: String| {
                                                        bookmarks_modal_all_anime.set(val == "all");
                                                    })
                                                />
                                                <Button
                                                    variant=ButtonVariant::Ghost
                                                    size=ButtonSize::Small
                                                    on_press=Callback::new(move |_| show_bookmarks_modal.set(false))
                                                >
                                                    "Close"
                                                </Button>
                                            </div>

                                            <Show when=move || !base_bms.get().is_empty()>
                                                <div class="mined-toolbar">
                                                    <input
                                                        type="text"
                                                        class="ak-input miiru-flex-1"
                                                        placeholder="Filter bookmarked sentence or translation…"
                                                        prop:value=move || bm_search.get()
                                                        on:input=move |ev| bm_search.set(event_target_value(&ev))
                                                    />
                                                    <select
                                                        class="ak-input"
                                                        prop:value=move || bm_sort.get()
                                                        on:change=move |ev| bm_sort.set(event_target_value(&ev))
                                                    >
                                                        <option value="newest">"Newest First"</option>
                                                        <option value="oldest">"Oldest First"</option>
                                                        <option value="episode">"Episode & Time"</option>
                                                    </select>
                                                </div>
                                            </Show>

                                            <Show
                                                when=move || !filtered_bms.get().is_empty()
                                                fallback=move || view! {
                                                    <EmptyState
                                                        title="No bookmarked cues yet"
                                                        description="Use Bookmark Cue while watching to save a line without pausing."
                                                    />
                                                }
                                            >
                                                <div class="mined-words-list">
                                                    <For
                                                        each=move || filtered_bms.get()
                                                        key=|b| b.id
                                                        children=move |item| {
                                                            let bid = item.id;
                                                            let item_hash = item.info_hash.clone();
                                                            let item_fid = item.file_id;
                                                            let cur_hash = stream_info.get_untracked().map(|s| s.info_hash).unwrap_or_default();
                                                            let cur_tid = stream_info.get_untracked().map(|s| s.torrent_id).unwrap_or(0);
                                                            let can_jump = item_hash == cur_hash;
                                                            let seek_sec = item.start_ms as f64 / 1000.0;
                                                            let ts = format_duration_sec(seek_sec);
                                                            let ep_tag = item
                                                                .episode_number
                                                                .map(|ep| format!("Ep {ep}"))
                                                                .unwrap_or_else(|| "Episode".to_string());
                                                            let mine_req = MiningCaptureRequest {
                                                                torrent_id: cur_tid,
                                                                file_id: item.file_id,
                                                                start_ms: item.start_ms,
                                                                end_ms: item.end_ms,
                                                                screenshot_ms: item.timestamp_ms,
                                                                sentence: item.sentence.clone(),
                                                                word: None,
                                                                note_id: None,
                                                                speaker: miiru_shared::subtitles::subtitle_speaker(&item.sentence),
                                                                refresh_leech_media: false,
                                                                local_hour: None,
                                                            };
                                                            view! {
                                                                <div class="mined-word-item">
                                                                    <div class="mined-word-top">
                                                                        <div class="ak-cluster">
                                                                            <Badge tone=Tone::Info>{ep_tag}</Badge>
                                                                            <Badge tone=Tone::Neutral>{ts}</Badge>
                                                                        </div>
                                                                        <div class="ak-cluster">
                                                                            {can_jump.then(|| view! {
                                                                                <Button
                                                                                    variant=ButtonVariant::Primary
                                                                                    size=ButtonSize::Small
                                                                                    on_press=Callback::new(move |_| {
                                                                                        show_bookmarks_modal.set(false);
                                                                                        if selected_file_id.try_get_untracked() == Some(item_fid) {
                                                                                            episode_ended.set(false);
                                                                                            seek_to(seek_sec);
                                                                                            if let Some(Some(v)) = video_ref.try_get_untracked() {
                                                                                                let _ = v.play();
                                                                                            }
                                                                                        } else {
                                                                                            switch_episode_at(item_fid, Some(seek_sec));
                                                                                        }
                                                                                    })
                                                                                >
                                                                                    <IconPlay size=12 />
                                                                                    <span>"Play"</span>
                                                                                </Button>
                                                                            })}
                                                                            {can_jump.then(|| {
                                                                                let req = mine_req.clone();
                                                                                view! {
                                                                                    <Button
                                                                                        variant=ButtonVariant::Secondary
                                                                                        size=ButtonSize::Small
                                                                                        accessible_label="Send audio and screenshot from this bookmarked cue to Anki"
                                                                                        on_press=Callback::new(move |_| {
                                                                                            let mut req = req.clone();
                                                                                            req.local_hour = Some(js_sys::Date::new_0().get_hours());
                                                                                            if selected_file_id.get_untracked() == req.file_id {
                                                                                                observe.run(ObservationEvent::Mining(req.screenshot_ms as f64 / 1000.0));
                                                                                            }
                                                                                            enqueue_mining_request.run(req);
                                                                                        })
                                                                                    >
                                                                                        <IconSparkles size=12 />
                                                                                        <span>"Mine"</span>
                                                                                    </Button>
                                                                                }
                                                                            })}
                                                                            <Button
                                                                                variant=ButtonVariant::Ghost
                                                                                size=ButtonSize::Small
                                                                                accessible_label="Remove bookmark"
                                                                                on_press=Callback::new(move |_| {
                                                                                    leptos::task::spawn_local(async move {
                                                                                        if api::delete_bookmark(bid).await.is_ok() {
                                                                                            bookmarks.try_update(|l| l.retain(|b| b.id != bid));
                                                                                        }
                                                                                    });
                                                                                })
                                                                            >
                                                                                <IconTrash2 size=13 />
                                                                            </Button>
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
                                        </div>
                                    </Section>
                                </div>
                            </div>
                        }
                    }}
                </Show>

                <Show when=move || wt_modal_open.get()>
                    <div
                        class="miiru-modal-backdrop"
                        on:click=move |_| wt_modal_open.set(false)
                    >
                        <div
                            class="miiru-modal-card"
                            role="dialog"
                            aria-modal="true"
                            aria-labelledby="wt-host-modal-title"
                            on:click=move |ev| ev.stop_propagation()
                        >
                            <Section
                                title="Watch together"
                                description="People on the same server can join from Continue watching. Pausing lets you mine words without stopping others, and resuming speeds up playback until you catch up."
                            >
                                <div id="wt-host-modal-title" class="ak-visually-hidden">
                                    "Watch together"
                                </div>
                                <div class="ak-stack">
                                    <Show when=move || wt_room_id.get().is_some()>
                                        <div class="ak-cluster">
                                            <Badge tone=Tone::Info>
                                                {move || format!("{} watching", wt_participant_count.get())}
                                            </Badge>
                                            <Badge tone=Tone::Neutral>
                                                {move || format!("Room: {}", wt_room_id.get().unwrap_or_default())}
                                            </Badge>
                                        </div>
                                    </Show>

                                    <Checkbox
                                        label="Enable random 6-character PIN code to join"
                                        disabled=Signal::derive(move || wt_busy.get())
                                        checked=Signal::derive(move || wt_use_pin.get())
                                        on_change=Callback::new(move |checked| {
                                            wt_use_pin.set(checked);
                                            let _ = push_wt_room_cb.try_run((checked, false));
                                        })
                                    />

                                    <Show when=move || wt_use_pin.get() && wt_pin_code.get().is_some()>
                                        <div class="wt-pin-display">
                                            <div class="ak-cluster">
                                                <IconLock size=15 />
                                                <span>"Room PIN Code:"</span>
                                                <code class="wt-pin-code">{move || wt_pin_code.get().unwrap_or_default()}</code>
                                            </div>
                                            <Button
                                                variant=ButtonVariant::Ghost
                                                size=ButtonSize::Small
                                                disabled=Signal::derive(move || wt_busy.get())
                                                on_press=Callback::new(move |_| {
                                                    let _ = push_wt_room_cb.try_run((true, true));
                                                })
                                            >
                                                "New Code"
                                            </Button>
                                        </div>
                                    </Show>

                                    <Show when=move || wt_error.get().is_some()>
                                        <AkNotice tone=Tone::Danger announce=true>
                                            {move || wt_error.get().unwrap_or_default()}
                                        </AkNotice>
                                    </Show>

                                    <div class="miiru-modal-actions">
                                        <Show when=move || wt_room_id.get().is_some()>
                                            <Button
                                                variant=ButtonVariant::Danger
                                                size=ButtonSize::Small
                                                on_press=Callback::new(move |_| {
                                                    if let Some(rid) = wt_room_id.get_untracked() {
                                                        let cid = api::effective_watch_together_client_id(&settings.get_untracked().watch_together.client_id);
                                                        wt_room_id.set(None);
                                                        wt_pin_code.set(None);
                                                        wt_participants.set(Vec::new());
                                                        wt_catchup_rate.set(None);
                                                        wt_modal_open.set(false);
                                                        leptos::task::spawn_local(async move {
                                                            let _ = api::leave_watch_together_room(&rid, Some(&cid)).await;
                                                        });
                                                    }
                                                })
                                            >
                                                "End Watch Together"
                                            </Button>
                                        </Show>
                                        <Button
                                            variant=ButtonVariant::Primary
                                            size=ButtonSize::Small
                                            disabled=Signal::derive(move || wt_busy.get())
                                            on_press=Callback::new(move |_| wt_modal_open.set(false))
                                        >
                                            "Done"
                                        </Button>
                                    </div>
                                </div>
                            </Section>
                        </div>
                    </div>
                </Show>
            </Show>
        </div>
    }
}
