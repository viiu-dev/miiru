use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use gloo_timers::future::TimeoutFuture;
use leptos::{html, prelude::*};
use miiru_shared::{
    format_bytes,
    mining::MiningCaptureRequest,
    parse_episode_number, rank_jimaku_files,
    subtitles::{parse_subtitle_content, SubtitleCue, SubtitleTrack},
    AppSettings, EmbeddedSubtitleInfo, JimakuEntry, JimakuFile, PlaybackHeartbeat,
    WatchSessionRecord,
};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{FileReader, HtmlElement, HtmlInputElement};

use crate::{
    api,
    icons::{
        IconArrowLeft, IconCaptions, IconList, IconMaximize, IconMinimize, IconPause, IconPlay,
        IconRotateCcw, IconRotateCw, IconSkipBack, IconSkipForward, IconSparkles, IconSquare,
        IconVolume2, IconVolumeX,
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
    let mut cleaned = String::new();
    let mut in_bracket = 0usize;
    for ch in raw.chars() {
        match ch {
            '[' | '(' => in_bracket += 1,
            ']' | ')' => in_bracket = in_bracket.saturating_sub(1),
            _ if in_bracket == 0 => cleaned.push(ch),
            _ => {}
        }
    }
    let cleaned = cleaned
        .replace('.', " ")
        .replace('_', " ")
        .replace('-', " ");
    let mut words = Vec::new();
    for w in cleaned.split_whitespace() {
        let lower = w.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "1080p" | "720p" | "480p" | "2160p" | "4k" | "x264" | "x265" | "hevc" | "h264"
                | "h265" | "aac" | "flac" | "web" | "webrip" | "bdrip" | "bluray" | "mkv" | "mp4"
                | "multi" | "dual" | "audio" | "batch" | "complete"
        ) {
            continue;
        }
        words.push(w);
        if words.len() >= 5 {
            break;
        }
    }
    words.join(" ")
}

fn track_exceeds_video_duration(track: &SubtitleTrack, video_dur_sec: f64) -> bool {
    video_dur_sec.is_finite()
        && video_dur_sec > 60.0
        && track
            .cues
            .last()
            .is_some_and(|c| (c.end_ms as f64 / 1000.0) > video_dur_sec + 1.5)
}

/// Fetches ranked Jimaku candidates for an anime episode and returns the first valid track
/// that contains dialogue and fits within `video_dur_sec`.
async fn fetch_best_jimaku_track(
    search_q: &str,
    context_name: &str,
    target_ep: Option<u32>,
    video_dur_sec: f64,
    jimaku_entries: RwSignal<Vec<JimakuEntry>>,
    jimaku_selected_entry: RwSignal<Option<JimakuEntry>>,
    jimaku_files: RwSignal<Vec<JimakuFile>>,
) -> Option<SubtitleTrack> {
    if search_q.is_empty() {
        return None;
    }
    let entries = api::search_jimaku(search_q).await.ok()?;
    jimaku_entries.try_set(entries.clone());
    let entry = entries.into_iter().next()?;
    jimaku_selected_entry.try_set(Some(entry.clone()));

    let mut files = api::fetch_jimaku_files(entry.id, target_ep)
        .await
        .unwrap_or_default();
    if files.is_empty() && target_ep.is_some() {
        files = api::fetch_jimaku_files(entry.id, None)
            .await
            .unwrap_or_default();
    }
    jimaku_files.try_set(files.clone());

    for candidate in rank_jimaku_files(&files, target_ep, context_name)
        .into_iter()
        .take(4)
    {
        if let Ok(track) = api::download_jimaku_subtitle(&candidate.url, &candidate.name).await {
            if track.cues.len() >= 20 && !track_exceeds_video_duration(&track, video_dur_sec) {
                return Some(track);
            }
        }
    }
    None
}

fn cue_media_time(ms: u64, offset_ms: i64) -> u64 {
    ms.saturating_add_signed(offset_ms.saturating_neg())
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
    sessions: RwSignal<Vec<WatchSessionRecord>>,
    on_back_home: Callback<()>,
) -> impl IntoView {
    let stage_ref = NodeRef::<html::Div>::new();
    let video_ref = NodeRef::<html::Video>::new();
    let cue_list_ref = NodeRef::<html::Div>::new();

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
    let duration = RwSignal::new(0.0f64);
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

    // Controls auto-hide state (YouTube-style)
    let controls_visible = RwSignal::new(true);
    let is_hovering_controls = RwSignal::new(false);
    let last_activity_ms = StoredValue::new(js_sys::Date::now());

    // Subtitle state (initialized from persisted launch state)
    let subtitles_enabled = RwSignal::new(true);
    let subtitle_track = RwSignal::new(initial.as_ref().and_then(|l| l.subtitle_track.clone()));
    let subtitle_offset_ms =
        RwSignal::new(initial.as_ref().map(|l| l.subtitle_offset_ms).unwrap_or(0));
    let sub_drawer_tab = RwSignal::new(SubtitleDrawerTab::Jimaku);
    let show_transcript = RwSignal::new(false);
    let last_hovered_cue = RwSignal::new(Option::<SubtitleCue>::None);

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

    // Embedded subtitle state
    let embedded_list = RwSignal::new(Vec::<EmbeddedSubtitleInfo>::new());
    let embedded_busy = RwSignal::new(false);
    let embedded_status = RwSignal::new(Option::<String>::None);

    let last_auto_fetched_fid = StoredValue::new(Option::<(usize, usize)>::None);
    let last_dur_checked_track = StoredValue::new(Option::<(usize, String)>::None);

    let bump_controls = move || {
        last_activity_ms.set_value(js_sys::Date::now());
        if !controls_visible.get_untracked() {
            controls_visible.set(true);
        }
    };

    let sync_launch_snapshot = move || {
        let cur_fid = selected_file_id.get_untracked();
        let cur_time = current_time.get_untracked();
        let cur_sub = subtitle_track.get_untracked();
        let cur_off = subtitle_offset_ms.get_untracked();
        launch.update_untracked(|opt| {
            if let Some(st) = opt.as_mut() {
                st.stream.selected_file_id = cur_fid;
                st.initial_seek_sec = Some(cur_time);
                st.subtitle_track = cur_sub;
                st.subtitle_offset_ms = cur_off;
            }
        });
    };

    let stream_url = Memo::new(move |_| {
        stream_info
            .get()
            .map(|s| format!("/api/stream/{}/{}", s.torrent_id, selected_file_id.get()))
            .unwrap_or_default()
    });

    let active_file_name = Memo::new(move |_| {
        let fid = selected_file_id.get();
        stream_info
            .get()
            .and_then(|s| s.files.into_iter().find(|f| f.file_id == fid).map(|f| f.name))
            .unwrap_or_else(|| "video".to_string())
    });

    let active_cues = Memo::new(move |_| -> Vec<SubtitleCue> {
        if !subtitles_enabled.get() {
            return Vec::new();
        }
        let Some(track) = subtitle_track.get() else {
            return Vec::new();
        };
        let t_ms = (current_time.get() * 1000.0).round() as i64 + subtitle_offset_ms.get();
        if t_ms < 0 {
            return Vec::new();
        }
        let target = t_ms as u64;
        track
            .cues
            .into_iter()
            .filter(|c| c.start_ms <= target && target <= c.end_ms)
            .collect()
    });

    // Latest cue index matching playback time so the transcript sidebar scrolls with the video
    let follow_cue_index = Memo::new(move |_| -> Option<usize> {
        let track = subtitle_track.get()?;
        if track.cues.is_empty() {
            return None;
        }
        let t_ms = (current_time.get() * 1000.0).round() as i64 + subtitle_offset_ms.get();
        if t_ms < 0 {
            return Some(track.cues[0].index);
        }
        let target = t_ms as u64;
        if let Some(active) = track
            .cues
            .iter()
            .find(|c| c.start_ms <= target && target <= c.end_ms)
        {
            return Some(active.index);
        }
        track
            .cues
            .iter()
            .rev()
            .find(|c| c.start_ms <= target)
            .map(|c| c.index)
    });

    // Auto-scroll the cue container inside itself without jumping the outer page
    Effect::new(move |_| {
        if !show_transcript.get() {
            return;
        }
        let Some(cue_idx) = follow_cue_index.get() else {
            return;
        };
        let Some(container_el) = cue_list_ref.get() else {
            return;
        };
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let Some(cue_el) = doc.get_element_by_id(&format!("miiru-cue-{cue_idx}")) else {
            return;
        };
        let Ok(container_html) = container_el.clone().dyn_into::<HtmlElement>() else {
            return;
        };
        let Ok(cue_html) = cue_el.dyn_into::<HtmlElement>() else {
            return;
        };
        let rel_top = cue_html.offset_top() - container_html.offset_top();
        let center_offset = (container_html.client_height() / 2) - (cue_html.client_height() / 2);
        let desired_scroll = (rel_top - center_offset).max(0);
        container_el.set_scroll_top(desired_scroll);
    });

    let send_heartbeat_now = move || {
        sync_launch_snapshot();
        let Some(info) = stream_info.get_untracked() else {
            return;
        };
        let fid = selected_file_id.get_untracked();
        let fname = info
            .files
            .iter()
            .find(|f| f.file_id == fid)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| info.name.clone());
        let sub_data = subtitle_track.get_untracked();
        let hb = PlaybackHeartbeat {
            user_id: None,
            torrent_id: info.torrent_id,
            info_hash: info.info_hash,
            torrent_title: info.name,
            file_id: fid,
            file_name: fname,
            magnet_or_url: magnet_or_url.get_untracked(),
            position_sec: current_time.get_untracked(),
            duration_sec: duration.get_untracked(),
            playback_rate: playback_rate.get_untracked(),
            is_playing: is_playing.get_untracked(),
            subtitle_track: sub_data.as_ref().map(|t| t.label.clone()),
            subtitle_track_data: sub_data,
            subtitle_offset_ms: subtitle_offset_ms.get_untracked(),
        };
        leptos::task::spawn_local(async move {
            if let Ok(saved) = api::send_playback_heartbeat(&hb).await {
                sessions.update(|list| {
                    list.retain(|s| s.id != saved.id);
                    list.insert(0, saved);
                });
            }
        });
    };

    // Keep launch snapshot updated and clear hovered cue whenever subtitle track changes
    Effect::new(move |_| {
        let _ = subtitle_track.get();
        let _ = subtitle_offset_ms.get();
        last_hovered_cue.set(None);
        sync_launch_snapshot();
    });

    // Auto-fetch subtitles for the active episode when enabled in General preferences
    Effect::new(move |_| {
        let Some(info) = stream_info.get() else {
            return;
        };
        let fid = selected_file_id.get();
        if last_auto_fetched_fid.get_value() == Some((info.torrent_id, fid)) {
            return;
        }
        last_auto_fetched_fid.set_value(Some((info.torrent_id, fid)));

        if subtitle_track.get_untracked().is_some() {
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
        let search_q = suggest_anime_search_query(&info.name);
        let context_name = format!("{} {}", info.name, fname);
        let video_dur_sec = duration.get_untracked();
        let try_jimaku =
            cfg.subtitles.jimaku_enabled && !cfg.subtitles.jimaku_api_key.trim().is_empty();
        let try_embedded = cfg.subtitles.auto_load_japanese;

        leptos::task::spawn_local(async move {
            let mut loaded_from_jimaku = false;
            if try_jimaku {
                if let Some(track) = fetch_best_jimaku_track(
                    &search_q,
                    &context_name,
                    target_ep,
                    video_dur_sec,
                    jimaku_entries,
                    jimaku_selected_entry,
                    jimaku_files,
                )
                .await
                {
                    if subtitle_track.get_untracked().is_none()
                        && selected_file_id.get_untracked() == fid
                    {
                        subtitle_track.set(Some(track));
                        subtitles_enabled.set(true);
                        send_heartbeat_now();
                        loaded_from_jimaku = true;
                    }
                }
            }

            if !loaded_from_jimaku && try_embedded && subtitle_track.get_untracked().is_none() {
                if let Ok(resp) = api::fetch_embedded_subtitles(tid, fid, None).await {
                    embedded_list.set(resp.available_tracks);
                    if let Some(track) = resp.loaded_track {
                        if subtitle_track.get_untracked().is_none()
                            && selected_file_id.get_untracked() == fid
                        {
                            subtitle_track.set(Some(track));
                            subtitles_enabled.set(true);
                            send_heartbeat_now();
                        }
                    }
                }
            }
        });
    });

    // Replace mismatched Jimaku tracks (e.g. TV-sponsor CC files) once video duration is known
    Effect::new(move |_| {
        let dur = duration.get();
        let Some(track) = subtitle_track.get() else {
            return;
        };
        let Some(info) = stream_info.get_untracked() else {
            return;
        };
        let fid = selected_file_id.get_untracked();
        if !track.id.starts_with("jimaku-") || !track_exceeds_video_duration(&track, dur) {
            return;
        }
        let check_key = (fid, track.id.clone());
        if last_dur_checked_track.get_value().as_ref() == Some(&check_key) {
            return;
        }
        last_dur_checked_track.set_value(Some(check_key));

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
        let search_q = suggest_anime_search_query(&info.name);
        let context_name = format!("{} {}", info.name, fname);
        let bad_id = track.id;

        leptos::task::spawn_local(async move {
            if let Some(candidate) = fetch_best_jimaku_track(
                &search_q,
                &context_name,
                target_ep,
                dur,
                jimaku_entries,
                jimaku_selected_entry,
                jimaku_files,
            )
            .await
            {
                if candidate.id != bad_id
                    && selected_file_id.get_untracked() == fid
                    && subtitle_track
                        .get_untracked()
                        .is_some_and(|cur| cur.id == bad_id)
                {
                    subtitle_track.set(Some(candidate));
                    subtitles_enabled.set(true);
                    send_heartbeat_now();
                }
            }
        });
    });

    // Background polling loop:
    // - Every 500ms: check controls auto-hide timeout
    // - Every 2500ms: poll torrent swarm status + send server playback heartbeat
    let alive = Arc::new(AtomicBool::new(true));
    {
        let alive_bg = alive.clone();
        leptos::task::spawn_local(async move {
            let mut ticks = 0u64;
            while alive_bg.load(Ordering::Relaxed) {
                TimeoutFuture::new(500).await;
                if !alive_bg.load(Ordering::Relaxed) {
                    break;
                }
                ticks += 1;

                // Auto-hide controls after configured inactivity when playing
                let gen_cfg = settings.get_untracked().general;
                if gen_cfg.auto_hide_controls
                    && is_playing.get_untracked()
                    && !is_hovering_controls.get_untracked()
                {
                    let elapsed_ms = js_sys::Date::now() - last_activity_ms.get_value();
                    let limit_ms = (gen_cfg.controls_hide_timeout_sec.max(1) as f64) * 1000.0;
                    if elapsed_ms >= limit_ms && controls_visible.get_untracked() {
                        controls_visible.set(false);
                    }
                } else if !is_playing.get_untracked() || !gen_cfg.auto_hide_controls {
                    if !controls_visible.get_untracked() {
                        controls_visible.set(true);
                    }
                }

                if ticks % 5 == 0 {
                    if let Some(info) = stream_info.get_untracked() {
                        if let Ok(updated) = api::fetch_stream_status(info.torrent_id).await {
                            stream_info.update(|slot| {
                                if let Some(cur) = slot.as_mut() {
                                    cur.download_speed_bps = updated.download_speed_bps;
                                    cur.uploaded_bytes = updated.uploaded_bytes;
                                    cur.downloaded_bytes = updated.downloaded_bytes;
                                    cur.connected_peers = updated.connected_peers;
                                    cur.state_label = updated.state_label;
                                }
                            });
                        }
                        if let Some(v) = video_ref.get_untracked() {
                            current_time.set(v.current_time());
                            let dur = v.duration();
                            if dur.is_finite() && dur > 0.0 {
                                duration.set(dur);
                            }
                            is_playing.set(!v.paused());
                        }
                        send_heartbeat_now();
                    }
                }
            }
        });
        let alive_drop = alive.clone();
        on_cleanup(move || {
            alive_drop.store(false, Ordering::Relaxed);
            send_heartbeat_now();
        });
    }

    // Video actions
    let toggle_play = move || {
        bump_controls();
        if let Some(v) = video_ref.get_untracked() {
            if v.paused() {
                let _ = v.play();
                is_playing.set(true);
            } else {
                let _ = v.pause();
                is_playing.set(false);
            }
            send_heartbeat_now();
        }
    };

    let seek_by = move |delta: f64| {
        bump_controls();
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
            send_heartbeat_now();
        }
    };

    let seek_to = move |pos: f64| {
        bump_controls();
        if let Some(v) = video_ref.get_untracked() {
            let clamped = pos.max(0.0);
            v.set_current_time(clamped);
            current_time.set(clamped);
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

    let toggle_fullscreen = move || {
        bump_controls();
        let Some(win) = web_sys::window() else {
            return;
        };
        let Some(doc) = win.document() else {
            return;
        };
        if doc.fullscreen_element().is_some() {
            doc.exit_fullscreen();
            is_fullscreen.set(false);
        } else if let Some(stage) = stage_ref.get_untracked() {
            let el: &web_sys::Element = stage.as_ref();
            let _ = el.request_fullscreen();
            is_fullscreen.set(true);
        }
    };

    let mining_busy = RwSignal::new(false);
    let mining_status = RwSignal::new(Option::<(bool, String)>::None);
    let mine_cue = move |cue: SubtitleCue, at_ms: Option<u64>| {
        bump_controls();
        if mining_busy.get_untracked() {
            return;
        }
        let Some(info) = stream_info.get_untracked() else {
            return;
        };
        let offset = subtitle_offset_ms.get_untracked();
        let start_ms = cue_media_time(cue.start_ms, offset);
        let mut end_ms = cue_media_time(cue.end_ms, offset);
        if let Some(video) = video_ref.get_untracked() {
            let duration_sec = video.duration();
            if duration_sec.is_finite() && duration_sec > 0.0 {
                end_ms = end_ms.min((duration_sec * 1000.0).round() as u64);
            }
        }
        if end_ms <= start_ms {
            mining_status.set(Some((false, "This cue is outside the video timeline.".into())));
            return;
        }
        let screenshot_ms = at_ms
            .unwrap_or_else(|| start_ms + (end_ms - start_ms) / 2)
            .clamp(start_ms, end_ms - 1);
        let word = selected_subtitle_text().filter(|text| cue.text.contains(text.as_str()));
        let req = MiningCaptureRequest {
            torrent_id: info.torrent_id,
            file_id: selected_file_id.get_untracked(),
            start_ms,
            end_ms,
            screenshot_ms,
            sentence: cue.text,
            word,
        };

        mining_busy.set(true);
        mining_status.set(None);
        leptos::task::spawn_local(async move {
            let status = match api::request_mining_capture(&req).await {
                Ok(result) if result.updated_fields == 0 => (
                    true,
                    "No fields needed updating. Check your field mappings and overwrite settings."
                        .into(),
                ),
                Ok(result) => (
                    true,
                    format!(
                        "Updated Anki note {} ({} fields).",
                        result.note_id, result.updated_fields
                    ),
                ),
                Err(message) => (false, message),
            };
            if mining_busy.is_disposed() {
                return;
            }
            mining_status.set(Some(status));
            mining_busy.set(false);
            bump_controls();
        });
    };

    let mine_current = move || {
        bump_controls();
        let cues = active_cues.get_untracked();
        let hovered = last_hovered_cue.get_untracked();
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
            let time_ms =
                video_ref.get_untracked().map(|v| (v.current_time() * 1000.0).round() as u64);
            mine_cue(cue.clone(), time_ms);
        } else if !mining_busy.get_untracked() {
            mining_status.set(Some((
                false,
                "Choose a cue in the transcript or wait for a subtitle.".into(),
            )));
        }
    };

    // Global window keydown listener (capture phase) & document fullscreenchange listener
    if let Some(win) = web_sys::window() {
        let key_cb = Closure::wrap(Box::new(move |ev: web_sys::KeyboardEvent| {
            if ev.ctrl_key() || ev.meta_key() || ev.alt_key() || ev.is_composing() {
                return;
            }
            let mut active_control_to_blur: Option<HtmlElement> = None;
            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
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

            let step = settings.get_untracked().general.step_seconds;
            let handled = match ev.key().as_str() {
                " " | "k" | "K" => {
                    toggle_play();
                    true
                }
                "ArrowLeft" => {
                    seek_by(-step);
                    true
                }
                "ArrowRight" => {
                    seek_by(step);
                    true
                }
                "j" | "J" => {
                    seek_by(-10.0);
                    true
                }
                "l" | "L" => {
                    seek_by(10.0);
                    true
                }
                "ArrowUp" => {
                    adjust_volume(0.05);
                    true
                }
                "ArrowDown" => {
                    adjust_volume(-0.05);
                    true
                }
                "a" | "A" => {
                    jump_cue(-1);
                    true
                }
                "d" | "D" => {
                    jump_cue(1);
                    true
                }
                "c" | "C" => {
                    bump_controls();
                    subtitles_enabled.update(|v| *v = !*v);
                    true
                }
                "f" | "F" => {
                    toggle_fullscreen();
                    true
                }
                "m" | "M" => {
                    toggle_mute();
                    true
                }
                "u" | "U" if !ev.repeat() => {
                    mine_current();
                    true
                }
                _ => false,
            };

            if handled {
                ev.prevent_default();
                ev.stop_propagation();
                if let Some(h) = active_control_to_blur {
                    let _ = h.blur();
                }
            }
        }) as Box<dyn FnMut(web_sys::KeyboardEvent)>);

        let target_win: &web_sys::EventTarget = win.as_ref();
        let _ = target_win.add_event_listener_with_callback_and_bool(
            "keydown",
            key_cb.as_ref().unchecked_ref(),
            true,
        );
        let key_cb_cleanup = StoredValue::new_local(key_cb);

        let fs_cb = win.document().map(|doc| {
            let cb = Closure::wrap(Box::new(move |_ev: web_sys::Event| {
                let in_fs = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.fullscreen_element())
                    .is_some();
                is_fullscreen.set(in_fs);
            }) as Box<dyn FnMut(web_sys::Event)>);
            let doc_target: &web_sys::EventTarget = doc.as_ref();
            let _ = doc_target
                .add_event_listener_with_callback("fullscreenchange", cb.as_ref().unchecked_ref());
            StoredValue::new_local(cb)
        });

        on_cleanup(move || {
            if let Some(w) = web_sys::window() {
                let t: &web_sys::EventTarget = w.as_ref();
                key_cb_cleanup.with_value(|cb| {
                    let _ = t.remove_event_listener_with_callback_and_bool(
                        "keydown",
                        cb.as_ref().unchecked_ref(),
                        true,
                    );
                });
                if let (Some(doc), Some(fs_stored)) = (w.document(), fs_cb) {
                    let dt: &web_sys::EventTarget = doc.as_ref();
                    fs_stored.with_value(|cb| {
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
        leptos::task::spawn_local(async move {
            match api::search_jimaku(&q).await {
                Ok(list) => {
                    if list.is_empty() {
                        jimaku_status.set(Some("No entries matched on Jimaku.cc.".to_string()));
                    }
                    jimaku_entries.set(list);
                }
                Err(e) => jimaku_status.set(Some(e)),
            }
            jimaku_busy.set(false);
        });
    };

    let load_jimaku_entry = move |entry: JimakuEntry| {
        let eid = entry.id;
        jimaku_selected_entry.set(Some(entry));
        jimaku_busy.set(true);
        jimaku_status.set(None);
        let ep = jimaku_episode.get_untracked().trim().parse::<u32>().ok();
        leptos::task::spawn_local(async move {
            match api::fetch_jimaku_files(eid, ep).await {
                Ok(files) => {
                    if files.is_empty() {
                        jimaku_status.set(Some(
                            "No subtitle files found for that entry/episode.".to_string(),
                        ));
                    }
                    jimaku_files.set(files);
                }
                Err(e) => jimaku_status.set(Some(e)),
            }
            jimaku_busy.set(false);
        });
    };

    let load_embedded_subs = move |stream_idx: Option<usize>| {
        let Some(info) = stream_info.get_untracked() else {
            return;
        };
        let fid = selected_file_id.get_untracked();
        embedded_busy.set(true);
        embedded_status.set(None);
        leptos::task::spawn_local(async move {
            match api::fetch_embedded_subtitles(info.torrent_id, fid, stream_idx).await {
                Ok(resp) => {
                    embedded_list.set(resp.available_tracks);
                    if let Some(track) = resp.loaded_track {
                        embedded_status.set(Some(format!(
                            "Loaded embedded subtitle track: {} ({} cues)",
                            track.label,
                            track.cues.len()
                        )));
                        subtitle_track.set(Some(track));
                        subtitles_enabled.set(true);
                        send_heartbeat_now();
                    } else {
                        embedded_status.set(Some(
                            "Scanned stream. Select an embedded track below to extract."
                                .to_string(),
                        ));
                    }
                }
                Err(e) => embedded_status.set(Some(e)),
            }
            embedded_busy.set(false);
        });
    };

    let on_local_file_change = move |ev: leptos::ev::Event| {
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
                    let track = parse_subtitle_content(
                        format!("local-{fname}"),
                        fname.clone(),
                        Some("ja".to_string()),
                        &fname,
                        &text,
                        strip,
                    );
                    subtitle_track.set(Some(track));
                    subtitles_enabled.set(true);
                    send_heartbeat_now();
                }
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        reader.set_onload(Some(onload.as_ref().unchecked_ref()));
        onload.forget();
        let _ = reader.read_as_text(&file);
    };

    view! {
        <div class="page-container player-page">
            <Show
                when=move || stream_info.get().is_some()
                fallback=move || view! {
                    <div class="card empty-state">
                        <h2>"No active media stream"</h2>
                        <p>"Search a configured source or paste a magnet link on the main page to start playback."</p>
                        <button class="btn btn-primary" type="button" on:click=move |_| on_back_home.run(())>
                            "Back to Search"
                        </button>
                    </div>
                }
            >
                <div class="player-topbar card">
                    <div class="player-topbar-left">
                        <button
                            class="btn btn-ghost btn-sm"
                            type="button"
                            title="Back to Search"
                            on:click=move |_| on_back_home.run(())
                        >
                            <IconArrowLeft size=15 />
                            <span>"Search"</span>
                        </button>
                        <div class="player-title-wrap">
                            <div class="player-torrent-title">
                                {move || stream_info.get().map(|s| s.name).unwrap_or_default()}
                            </div>
                            <div class="player-file-sub">
                                {move || active_file_name.get()}
                            </div>
                        </div>
                    </div>

                    <div class="player-topbar-right">
                        {move || {
                            stream_info.get().map(|s| {
                                let speed = format_bytes(s.download_speed_bps);
                                let dl = format_bytes(s.downloaded_bytes);
                                view! {
                                    <div class="swarm-stats">
                                        <span class="badge badge-surface">{format!("{} peers", s.connected_peers)}</span>
                                        <span class="badge badge-surface">{format!("{speed}/s")}</span>
                                        <span class="badge badge-surface">{format!("{dl} buffered")}</span>
                                    </div>
                                }
                            })
                        }}

                        <Show when=move || {
                            stream_info.get().map(|s| s.files.len() > 1).unwrap_or(false)
                        }>
                            <select
                                class="select file-select"
                                prop:value=move || selected_file_id.get().to_string()
                                on:change=move |ev| {
                                    let el: HtmlElement = event_target(&ev);
                                    let _ = el.blur();
                                    if let Ok(fid) = event_target_value(&ev).parse::<usize>() {
                                        send_heartbeat_now();
                                        let info_hash = stream_info
                                            .get_untracked()
                                            .map(|s| s.info_hash)
                                            .unwrap_or_default();
                                        let fname = stream_info
                                            .get_untracked()
                                            .and_then(|s| s.files.into_iter().find(|f| f.file_id == fid).map(|f| f.name))
                                            .unwrap_or_default();
                                        if let Some(ep) = parse_episode_number(&fname) {
                                            jimaku_episode.set(ep.to_string());
                                        }

                                        selected_file_id.set(fid);
                                        current_time.set(0.0);
                                        pending_seek.set(None);
                                        subtitle_track.set(None);
                                        subtitle_offset_ms.set(0);
                                        video_error.set(None);
                                        last_auto_fetched_fid.set_value(None);

                                        leptos::task::spawn_local(async move {
                                            if !info_hash.is_empty() {
                                                if let Ok(Some(saved)) = api::fetch_episode_session(&info_hash, fid).await {
                                                    if selected_file_id.get_untracked() == fid {
                                                        if saved.position_sec > 0.0 {
                                                            pending_seek.set(Some(saved.position_sec));
                                                            if let Some(v) = video_ref.get_untracked() {
                                                                if v.ready_state() >= 1 {
                                                                    v.set_current_time(saved.position_sec);
                                                                    current_time.set(saved.position_sec);
                                                                    pending_seek.set(None);
                                                                }
                                                            }
                                                        }
                                                        if let Some(sub) = saved.subtitle_track_data {
                                                            subtitle_track.set(Some(sub));
                                                            subtitle_offset_ms.set(saved.subtitle_offset_ms);
                                                            subtitles_enabled.set(true);
                                                        }
                                                    }
                                                }
                                            }
                                            send_heartbeat_now();
                                        });
                                    }
                                }
                            >
                                <For
                                    each=move || stream_info.get().map(|s| s.files).unwrap_or_default()
                                    key=|f| f.file_id
                                    children=move |file| {
                                        let label = format!(
                                            "{} ({})",
                                            file.name,
                                            format_bytes(file.length)
                                        );
                                        view! {
                                            <option value=file.file_id.to_string()>{label}</option>
                                        }
                                    }
                                />
                            </select>
                        </Show>

                        <button
                            class="btn btn-danger btn-sm"
                            type="button"
                            title="Stop Torrent Stream"
                            on:click=move |_| {
                                send_heartbeat_now();
                                if let Some(info) = stream_info.get_untracked() {
                                    let tid = info.torrent_id;
                                    leptos::task::spawn_local(async move {
                                        let _ = api::stop_stream(tid).await;
                                        launch.set(None);
                                        on_back_home.run(());
                                    });
                                }
                            }
                        >
                            <IconSquare size=14 />
                            <span>"Stop"</span>
                        </button>
                    </div>
                </div>

                <div class="player-layout">
                    <div
                        class=move || {
                            if controls_visible.get() {
                                "miiru-player-stage"
                            } else {
                                "miiru-player-stage controls-hidden"
                            }
                        }
                        style=move || {
                            let clearance = if controls_visible.get() { 76 } else { 10 };
                            format!("--controls-clearance: {clearance}px;")
                        }
                        node_ref=stage_ref
                        tabindex="0"
                        on:mousemove=move |_| bump_controls()
                        on:mousedown=move |_| bump_controls()
                    >
                        <video
                            class="miiru-video"
                            node_ref=video_ref
                            src=move || stream_url.get()
                            preload="metadata"
                            autoplay=true
                            on:click=move |_| toggle_play()
                            on:loadedmetadata=move |_| {
                                if let Some(v) = video_ref.get_untracked() {
                                    let dur = v.duration();
                                    if dur.is_finite() && dur > 0.0 {
                                        duration.set(dur);
                                    }
                                    let rate = playback_rate.get_untracked();
                                    v.set_playback_rate(rate);
                                    if let Some(seek_pos) = pending_seek.get_untracked() {
                                        v.set_current_time(seek_pos);
                                        current_time.set(seek_pos);
                                        pending_seek.set(None);
                                    }
                                }
                            }
                            on:timeupdate=move |_| {
                                if let Some(v) = video_ref.get_untracked() {
                                    current_time.set(v.current_time());
                                }
                            }
                            on:play=move |_| {
                                is_playing.set(true);
                                is_buffering.set(false);
                                bump_controls();
                                send_heartbeat_now();
                            }
                            on:pause=move |_| {
                                is_playing.set(false);
                                controls_visible.set(true);
                                send_heartbeat_now();
                            }
                            on:waiting=move |_| is_buffering.set(true)
                            on:canplay=move |_| is_buffering.set(false)
                            on:error=move |_| {
                                video_error.set(Some(
                                    "Browser could not decode this video container/codec directly (for example HEVC or non-MP4 audio in Firefox/Chrome), or the torrent stream timed out. Check codec compatibility or try another release.".to_string(),
                                ));
                            }
                        />

                        <Show when=move || is_buffering.get()>
                            <div class="player-buffering-badge">"Buffering..."</div>
                        </Show>

                        <Show when=move || !active_cues.get().is_empty()>
                            <div
                                class="miiru-subtitle-overlay"
                                style=move || {
                                    let sub_cfg = settings.get().subtitles;
                                    format!(
                                        "bottom: calc(var(--controls-clearance, 76px) + {}px);",
                                        sub_cfg.bottom_offset_px
                                    )
                                }
                                on:mouseenter=move |_| {
                                    if settings.get_untracked().general.pause_on_subtitle_hover {
                                        if let Some(v) = video_ref.get_untracked() {
                                            if !v.paused() {
                                                let _ = v.pause();
                                                is_playing.set(false);
                                            }
                                        }
                                    }
                                }
                            >
                                <For
                                    each=move || active_cues.get()
                                    key=|c| format!("{}-{}", c.index, c.text)
                                    children=move |cue| {
                                        let cue_hover = cue.clone();
                                        view! {
                                            <div
                                                class="miiru-subtitle-line"
                                                style=move || settings.get().subtitles.line_css()
                                                on:mouseenter=move |_| {
                                                    last_hovered_cue.set(Some(cue_hover.clone()));
                                                }
                                            >
                                                {cue.text}
                                            </div>
                                        }
                                    }
                                />
                            </div>
                        </Show>

                        <div
                            class="miiru-controls"
                            on:mouseenter=move |_| {
                                is_hovering_controls.set(true);
                                bump_controls();
                            }
                            on:mouseleave=move |_| {
                                is_hovering_controls.set(false);
                                last_activity_ms.set_value(js_sys::Date::now());
                            }
                        >
                            <div class="scrubber-row">
                                <input
                                    class="miiru-scrubber"
                                    type="range"
                                    min="0"
                                    max=move || {
                                        let d = duration.get();
                                        if d > 0.0 { d } else { 100.0 }
                                    }
                                    step="0.1"
                                    prop:value=move || current_time.get()
                                    style=move || {
                                        let d = duration.get();
                                        let pct = if d > 0.0 {
                                            (current_time.get() / d * 100.0).clamp(0.0, 100.0)
                                        } else {
                                            0.0
                                        };
                                        format!("--progress-pct: {pct:.2}%;")
                                    }
                                    on:input=move |ev| {
                                        if let Ok(val) = event_target_value(&ev).parse::<f64>() {
                                            seek_to(val);
                                        }
                                    }
                                />
                            </div>

                            <div class="controls-row">
                                <div class="controls-left">
                                    <button
                                        class="ctrl-btn ctrl-icon"
                                        type="button"
                                        title="Play / Pause (Space / K)"
                                        on:click=move |_| toggle_play()
                                    >
                                        <Show
                                            when=move || is_playing.get()
                                            fallback=move || view! { <IconPlay size=16 /> }
                                        >
                                            <IconPause size=16 />
                                        </Show>
                                    </button>

                                    <Show when=move || settings.get().general.show_seek_buttons>
                                        <button
                                            class="ctrl-btn ctrl-icon"
                                            type="button"
                                            title="Rewind 10s (J)"
                                            on:click=move |_| seek_by(-10.0)
                                        >
                                            <IconRotateCcw size=15 />
                                        </button>
                                        <button
                                            class="ctrl-btn ctrl-icon"
                                            type="button"
                                            title="Rewind Step (Left Arrow)"
                                            on:click=move |_| {
                                                let s = settings.get_untracked().general.step_seconds;
                                                seek_by(-s);
                                            }
                                        >
                                            <IconRotateCcw size=14 />
                                        </button>
                                        <button
                                            class="ctrl-btn ctrl-icon"
                                            type="button"
                                            title="Forward Step (Right Arrow)"
                                            on:click=move |_| {
                                                let s = settings.get_untracked().general.step_seconds;
                                                seek_by(s);
                                            }
                                        >
                                            <IconRotateCw size=14 />
                                        </button>
                                        <button
                                            class="ctrl-btn ctrl-icon"
                                            type="button"
                                            title="Forward 10s (L)"
                                            on:click=move |_| seek_by(10.0)
                                        >
                                            <IconRotateCw size=15 />
                                        </button>
                                    </Show>

                                    <button
                                        class="ctrl-btn ctrl-icon"
                                        type="button"
                                        title="Previous Subtitle Cue (A)"
                                        on:click=move |_| jump_cue(-1)
                                    >
                                        <IconSkipBack size=15 />
                                    </button>
                                    <button
                                        class="ctrl-btn ctrl-icon"
                                        type="button"
                                        title="Next Subtitle Cue (D)"
                                        on:click=move |_| jump_cue(1)
                                    >
                                        <IconSkipForward size=15 />
                                    </button>

                                    <button
                                        class="ctrl-btn ctrl-icon"
                                        type="button"
                                        title="Mute / Unmute (M)"
                                        on:click=move |_| toggle_mute()
                                    >
                                        <Show
                                            when=move || is_muted.get()
                                            fallback=move || view! { <IconVolume2 size=15 /> }
                                        >
                                            <IconVolumeX size=15 />
                                        </Show>
                                    </button>
                                    <input
                                        class="volume-slider"
                                        type="range"
                                        title="Volume (Up / Down Arrow)"
                                        min="0"
                                        max="1"
                                        step="0.05"
                                        prop:value=move || volume.get()
                                        style=move || {
                                            let pct = if is_muted.get() {
                                                0.0
                                            } else {
                                                (volume.get() * 100.0).clamp(0.0, 100.0)
                                            };
                                            format!("--progress-pct: {pct:.1}%;")
                                        }
                                        on:input=move |ev| {
                                            bump_controls();
                                            if let Ok(val) = event_target_value(&ev).parse::<f64>() {
                                                volume.set(val);
                                                if let Some(v) = video_ref.get_untracked() {
                                                    v.set_volume(val);
                                                    v.set_muted(val == 0.0);
                                                    is_muted.set(val == 0.0);
                                                }
                                            }
                                        }
                                    />

                                    <span class="time-display">
                                        {move || format!(
                                            "{} / {}",
                                            format_duration_sec(current_time.get()),
                                            format_duration_sec(duration.get())
                                        )}
                                    </span>
                                </div>

                                <div class="controls-right">
                                    <select
                                        class="ctrl-select"
                                        title="Playback Speed"
                                        prop:value=move || format!("{:.2}", playback_rate.get())
                                        on:change=move |ev| {
                                            let el: HtmlElement = event_target(&ev);
                                            let _ = el.blur();
                                            bump_controls();
                                            if let Ok(rate) = event_target_value(&ev).parse::<f64>() {
                                                playback_rate.set(rate);
                                                if let Some(v) = video_ref.get_untracked() {
                                                    v.set_playback_rate(rate);
                                                }
                                                send_heartbeat_now();
                                            }
                                        }
                                    >
                                        <option value="0.25">"0.25x"</option>
                                        <option value="0.50">"0.5x"</option>
                                        <option value="0.75">"0.75x"</option>
                                        <option value="1.00">"1.0x"</option>
                                        <option value="1.25">"1.25x"</option>
                                        <option value="1.50">"1.5x"</option>
                                        <option value="1.75">"1.75x"</option>
                                        <option value="2.00">"2.0x"</option>
                                    </select>

                                    <button
                                        class=move || if subtitles_enabled.get() { "ctrl-btn ctrl-icon ctrl-active" } else { "ctrl-btn ctrl-icon" }
                                        type="button"
                                        title="Toggle Subtitles On / Off (C)"
                                        on:click=move |_| {
                                            bump_controls();
                                            subtitles_enabled.update(|v| *v = !*v);
                                        }
                                    >
                                        <IconCaptions size=16 />
                                    </button>

                                    <button
                                        class=move || if show_transcript.get() { "ctrl-btn ctrl-icon ctrl-active" } else { "ctrl-btn ctrl-icon" }
                                        type="button"
                                        title="Toggle Subtitle Cue List"
                                        on:click=move |_| {
                                            bump_controls();
                                            show_transcript.update(|v| *v = !*v);
                                        }
                                    >
                                        <IconList size=16 />
                                    </button>

                                    <button
                                        class="ctrl-btn ctrl-icon"
                                        type="button"
                                        title="Update the latest Anki card (U)"
                                        aria-keyshortcuts="U"
                                        disabled=move || mining_busy.get()
                                        on:mousedown=move |ev| {
                                            if selected_subtitle_text().is_some() {
                                                ev.prevent_default();
                                            }
                                        }
                                        on:click=move |_| mine_current()
                                    >
                                        <IconSparkles size=16 />
                                    </button>

                                    <button
                                        class="ctrl-btn ctrl-icon"
                                        type="button"
                                        title="Toggle Fullscreen (F)"
                                        on:click=move |_| toggle_fullscreen()
                                    >
                                        <Show
                                            when=move || is_fullscreen.get()
                                            fallback=move || view! { <IconMaximize size=16 /> }
                                        >
                                            <IconMinimize size=16 />
                                        </Show>
                                    </button>
                                </div>
                            </div>
                            <div role="status">
                                {move || {
                                    let status = if mining_busy.get() {
                                        Some(("mining-status text-sub", "Updating Anki…".to_string()))
                                    } else {
                                        mining_status.get().map(|(ok, message)| {
                                            let class = if ok { "mining-status alert-success" } else { "mining-status alert-danger" };
                                            (class, message)
                                        })
                                    };
                                    status.map(|(class, message)| view! { <p class=class>{message}</p> })
                                }}
                            </div>
                        </div>
                    </div>

                    <Show when=move || show_transcript.get()>
                        <aside class="card transcript-sidebar">
                            <div class="section-header">
                                <h3>"Subtitle Cues"</h3>
                                <span class="badge badge-surface">
                                    {move || subtitle_track.get().map(|t| format!("{} cues", t.cues.len())).unwrap_or_else(|| "None".to_string())}
                                </span>
                            </div>
                            <Show
                                when=move || subtitle_track.get().is_some()
                                fallback=move || view! {
                                    <p class="text-sub">
                                        "No subtitle track loaded yet. Pick one from the Subtitle Manager below."
                                    </p>
                                }
                            >
                                <div class="cue-list" node_ref=cue_list_ref>
                                    <For
                                        each=move || subtitle_track.get().map(|t| t.cues).unwrap_or_default()
                                        key=|c| (c.index, c.start_ms, c.end_ms, c.text.clone())
                                        children=move |cue| {
                                            let cue_idx = cue.index;
                                            let cue_text = cue.text.clone();
                                            let start_sec = move || cue_media_time(cue.start_ms, subtitle_offset_ms.get()) as f64 / 1000.0;
                                            let is_current = move || {
                                                follow_cue_index.get() == Some(cue_idx)
                                            };
                                            view! {
                                                <div id=format!("miiru-cue-{cue_idx}") class="cue-row">
                                                    <button
                                                        type="button"
                                                        class=move || if is_current() { "cue-item active" } else { "cue-item" }
                                                        on:click=move |_| seek_to(start_sec())
                                                    >
                                                        <span class="cue-time">{move || format_duration_sec(start_sec())}</span>
                                                        <span class="cue-text">{cue_text}</span>
                                                    </button>
                                                    <button
                                                        type="button"
                                                        class="ctrl-btn"
                                                        title="Update the latest Anki card from this cue"
                                                        disabled=move || mining_busy.get()
                                                        on:mousedown=move |ev| {
                                                            if selected_subtitle_text().is_some() {
                                                                ev.prevent_default();
                                                            }
                                                        }
                                                        on:click=move |_| mine_cue(cue.clone(), None)
                                                    >
                                                        "Mine"
                                                    </button>
                                                </div>
                                            }
                                        }
                                    />
                                </div>
                            </Show>
                        </aside>
                    </Show>
                </div>

                <Show when=move || video_error.get().is_some()>
                    <div class="alert alert-danger">
                        {move || video_error.get().unwrap_or_default()}
                    </div>
                </Show>

                <section class="card subtitle-drawer">
                    <div class="section-header">
                        <div>
                            <h2>"Subtitles"</h2>
                            <p class="page-subtitle">
                                {move || {
                                    subtitle_track
                                        .get()
                                        .map(|t| format!("Active track: {} ({} cues)", t.label, t.cues.len()))
                                        .unwrap_or_else(|| "No subtitle track currently loaded.".to_string())
                                }}
                            </p>
                        </div>

                        <div class="sub-drawer-controls">
                            <div class="sub-offset-box">
                                <span class="field-label">"Timing Offset:"</span>
                                <button
                                    class="btn btn-secondary btn-sm"
                                    type="button"
                                    title="Delay subtitles -0.5s"
                                    on:click=move |_| {
                                        subtitle_offset_ms.update(|o| *o -= 500);
                                        send_heartbeat_now();
                                    }
                                >
                                    "-0.5s"
                                </button>
                                <span class="offset-pill">
                                    {move || format!("{:+.1}s", subtitle_offset_ms.get() as f64 / 1000.0)}
                                </span>
                                <button
                                    class="btn btn-secondary btn-sm"
                                    type="button"
                                    title="Advance subtitles +0.5s"
                                    on:click=move |_| {
                                        subtitle_offset_ms.update(|o| *o += 500);
                                        send_heartbeat_now();
                                    }
                                >
                                    "+0.5s"
                                </button>
                                <Show when=move || subtitle_offset_ms.get() != 0>
                                    <button
                                        class="btn btn-ghost btn-sm"
                                        type="button"
                                        title="Reset subtitle timing offset to 0s"
                                        on:click=move |_| {
                                            subtitle_offset_ms.set(0);
                                            send_heartbeat_now();
                                        }
                                    >
                                        "Reset"
                                    </button>
                                </Show>
                            </div>

                            <div class="tab-strip">
                                <button
                                    type="button"
                                    class=move || if sub_drawer_tab.get() == SubtitleDrawerTab::Jimaku { "btn btn-primary btn-sm" } else { "btn btn-ghost btn-sm" }
                                    on:click=move |_| sub_drawer_tab.set(SubtitleDrawerTab::Jimaku)
                                >
                                    "Jimaku.cc"
                                </button>
                                <button
                                    type="button"
                                    class=move || if sub_drawer_tab.get() == SubtitleDrawerTab::Embedded { "btn btn-primary btn-sm" } else { "btn btn-ghost btn-sm" }
                                    on:click=move |_| sub_drawer_tab.set(SubtitleDrawerTab::Embedded)
                                >
                                    "Embedded MKV"
                                </button>
                                <button
                                    type="button"
                                    class=move || if sub_drawer_tab.get() == SubtitleDrawerTab::LocalFile { "btn btn-primary btn-sm" } else { "btn btn-ghost btn-sm" }
                                    on:click=move |_| sub_drawer_tab.set(SubtitleDrawerTab::LocalFile)
                                >
                                    "Local File (.srt/.ass/.vtt)"
                                </button>
                            </div>
                        </div>
                    </div>

                    <Show when=move || sub_drawer_tab.get() == SubtitleDrawerTab::Jimaku>
                        <div class="jimaku-panel">
                            <div class="jimaku-search-row">
                                <input
                                    class="input"
                                    type="text"
                                    placeholder="Anime title on Jimaku.cc..."
                                    prop:value=move || jimaku_query.get()
                                    on:input=move |ev| jimaku_query.set(event_target_value(&ev))
                                />
                                <input
                                    class="input episode-input"
                                    type="number"
                                    min="1"
                                    placeholder="Episode #"
                                    prop:value=move || jimaku_episode.get()
                                    on:input=move |ev| jimaku_episode.set(event_target_value(&ev))
                                />
                                <button
                                    class="btn btn-primary"
                                    type="button"
                                    disabled=move || jimaku_busy.get()
                                    on:click=move |_| do_jimaku_search()
                                >
                                    {move || if jimaku_busy.get() { "Searching..." } else { "Search Jimaku" }}
                                </button>
                            </div>

                            <Show when=move || jimaku_status.get().is_some()>
                                <div class="alert alert-warning">
                                    {move || jimaku_status.get().unwrap_or_default()}
                                </div>
                            </Show>

                            <div class="jimaku-columns">
                                <div class="jimaku-list">
                                    <h4>"Matching Anime Entries"</h4>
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

                                <div class="jimaku-list">
                                    <h4>"Subtitle Files"</h4>
                                    <For
                                        each=move || jimaku_files.get()
                                        key=|f| f.url.clone()
                                        children=move |file| {
                                            let furl = file.url.clone();
                                            let fname = file.name.clone();
                                            view! {
                                                <div class="jimaku-file-row">
                                                    <span class="jimaku-file-name">{file.name.clone()}</span>
                                                    <span class="text-sub">{format_bytes(file.size)}</span>
                                                    <button
                                                        class="btn btn-primary btn-sm"
                                                        type="button"
                                                        on:click=move |_| {
                                                            let u = furl.clone();
                                                            let n = fname.clone();
                                                            jimaku_busy.set(true);
                                                            leptos::task::spawn_local(async move {
                                                                match api::download_jimaku_subtitle(&u, &n).await {
                                                                    Ok(track) => {
                                                                        jimaku_status.set(Some(format!(
                                                                            "Loaded {} ({} cues)",
                                                                            track.label,
                                                                            track.cues.len()
                                                                        )));
                                                                        subtitle_track.set(Some(track));
                                                                        subtitles_enabled.set(true);
                                                                        send_heartbeat_now();
                                                                    }
                                                                    Err(e) => jimaku_status.set(Some(e)),
                                                                }
                                                                jimaku_busy.set(false);
                                                            });
                                                        }
                                                    >
                                                        "Load"
                                                    </button>
                                                </div>
                                            }
                                        }
                                    />
                                </div>
                            </div>
                        </div>
                    </Show>

                    <Show when=move || sub_drawer_tab.get() == SubtitleDrawerTab::Embedded>
                        <div class="embedded-panel">
                            <button
                                class="btn btn-primary"
                                type="button"
                                disabled=move || embedded_busy.get()
                                on:click=move |_| load_embedded_subs(None)
                            >
                                {move || if embedded_busy.get() { "Scanning MKV..." } else { "Scan & Auto-Extract Japanese Track" }}
                            </button>

                            <Show when=move || embedded_status.get().is_some()>
                                <div class="alert alert-surface">
                                    {move || embedded_status.get().unwrap_or_default()}
                                </div>
                            </Show>

                            <div class="embedded-list">
                                <For
                                    each=move || embedded_list.get()
                                    key=|t| t.stream_index
                                    children=move |t| {
                                        let sidx = t.stream_index;
                                        let label = format!(
                                            "#{} [{}] {} ({})",
                                            t.stream_index,
                                            t.language.clone().unwrap_or_else(|| "und".into()),
                                            t.title.clone().unwrap_or_else(|| "Untitled".into()),
                                            t.codec
                                        );
                                        view! {
                                            <button
                                                class="btn btn-secondary btn-sm"
                                                type="button"
                                                on:click=move |_| load_embedded_subs(Some(sidx))
                                            >
                                                {label}
                                            </button>
                                        }
                                    }
                                />
                            </div>
                        </div>
                    </Show>

                    <Show when=move || sub_drawer_tab.get() == SubtitleDrawerTab::LocalFile>
                        <div class="local-sub-panel">
                            <p class="text-sub">
                                "Select a .srt, .ass, .ssa, or .vtt subtitle file from your computer. Parsed locally in WebAssembly."
                            </p>
                            <input
                                class="input"
                                type="file"
                                accept=".srt,.ass,.ssa,.vtt"
                                on:change=on_local_file_change
                            />
                        </div>
                    </Show>
                </section>
            </Show>
        </div>
    }
}
