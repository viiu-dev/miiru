use std::{cell::RefCell, collections::VecDeque};

use leptos::prelude::*;
use miiru_shared::{PlaybackHeartbeatRequest, PlaybackSubtitleSync, WatchSessionRecord};

use crate::api;

type Sessions = RwSignal<Vec<WatchSessionRecord>>;

#[derive(Default)]
struct Queue {
    running: bool,
    pending: VecDeque<(PlaybackHeartbeatRequest, Sessions)>,
    acknowledged: Option<(String, usize, String)>,
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::new(Queue::default());
}

pub fn can_reuse(hash: &str, file: usize, revision: &str) -> bool {
    QUEUE.with_borrow(|queue| {
        queue
            .acknowledged
            .as_ref()
            .is_some_and(|(saved_hash, saved_file, saved_revision)| {
                hash == saved_hash && file == *saved_file && revision == saved_revision
            })
    })
}

pub fn enqueue(request: PlaybackHeartbeatRequest, sessions: Sessions) {
    let start = QUEUE.with_borrow_mut(|queue| {
        if let Some((last, _)) = queue.pending.back()
            && last.heartbeat.info_hash == request.heartbeat.info_hash
            && last.heartbeat.file_id == request.heartbeat.file_id
        {
            queue.pending.pop_back();
        }
        queue.pending.push_back((request, sessions));
        !std::mem::replace(&mut queue.running, true)
    });
    if start {
        leptos::task::spawn_local(drain());
    }
}

async fn drain() {
    while let Some((mut request, sessions)) =
        QUEUE.with_borrow_mut(|queue| queue.pending.pop_front())
    {
        let reuse = matches!(&request.subtitle_sync, Some(PlaybackSubtitleSync::Reuse(_)));
        let mut result = api::send_playback_heartbeat(&request).await;
        if matches!(result, Ok(None))
            && let Some(PlaybackSubtitleSync::Reuse(revision)) = request.subtitle_sync.as_ref()
            && let Some((primary, secondary, primary_label, secondary_label)) = sessions
                .try_with_untracked(|list| {
                    list.iter()
                        .find(|saved| {
                            saved.info_hash == request.heartbeat.info_hash
                                && saved.file_id == request.heartbeat.file_id
                        })
                        .map(|saved| {
                            (
                                saved.subtitle_track_data.clone(),
                                saved.secondary_subtitle_track_data.clone(),
                                saved.subtitle_track.clone(),
                                saved.secondary_subtitle_track.clone(),
                            )
                        })
                })
                .flatten()
        {
            request.heartbeat.subtitle_track_data = primary;
            request.heartbeat.secondary_subtitle_track_data = secondary;
            request.heartbeat.subtitle_track = primary_label;
            request.heartbeat.secondary_subtitle_track = secondary_label;
            request.subtitle_sync = Some(PlaybackSubtitleSync::Full(revision.clone()));
            result = api::send_playback_heartbeat(&request).await;
        }

        let is_delta =
            reuse && matches!(request.subtitle_sync, Some(PlaybackSubtitleSync::Reuse(_)));
        let acknowledged = match (&result, request.subtitle_sync) {
            (
                Ok(Some(_)),
                Some(PlaybackSubtitleSync::Full(revision) | PlaybackSubtitleSync::Reuse(revision)),
            ) => Some((
                request.heartbeat.info_hash,
                request.heartbeat.file_id,
                revision,
            )),
            _ => None,
        };
        QUEUE.with_borrow_mut(|queue| queue.acknowledged = acknowledged);
        if let Ok(Some(mut saved)) = result {
            sessions.try_update(|list| {
                if let Some(i) = list.iter().position(|session| {
                    session.info_hash == saved.info_hash
                        && session.file_id == saved.file_id
                        && session.user_id == saved.user_id
                }) {
                    let previous = list.remove(i);
                    if is_delta {
                        saved.subtitle_track_data = previous.subtitle_track_data;
                        saved.secondary_subtitle_track_data =
                            previous.secondary_subtitle_track_data;
                    }
                }
                let index = if miiru_shared::is_bonus_video(&saved.file_name) {
                    list.iter()
                        .position(|s| {
                            s.info_hash == saved.info_hash
                                && s.user_id == saved.user_id
                                && s.position_sec > 0.0
                                && !miiru_shared::is_bonus_video(&s.file_name)
                        })
                        .map_or(0, |i| i + 1)
                } else {
                    0
                };
                list.insert(index, saved);
            });
        }
    }
    QUEUE.with_borrow_mut(|queue| queue.running = false);
}
