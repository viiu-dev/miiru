use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use leptos::{
    html,
    leptos_dom::helpers::{set_interval_with_handle, window_event_listener_untyped},
    prelude::*,
};
use miiru_shared::{
    AppSettings,
    shinchoku::{ActivityResource, PlaybackActivity, PlaybackInterval, PlaybackUploads},
};
use wasm_bindgen::JsValue;
use web_sys::{Blob, BlobPropertyBag};

const MAX_DURATION_MS: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy)]
pub enum PlaybackEvent {
    Playing,
    Resuming,
    Pausing,
    Waiting,
    Finished,
    Checkpoint,
}

struct Interval {
    data: PlaybackInterval,
    monotonic_start: f64,
}

#[derive(Default)]
struct Recorder {
    interval: Option<Interval>,
    has_played: bool,
    pending: Vec<PlaybackInterval>,
}

impl Recorder {
    fn close(&mut self, now: f64) {
        if let Some(Interval {
            mut data,
            monotonic_start,
        }) = self.interval.take()
        {
            data.duration_ms = ((now - monotonic_start).round() as u64).min(MAX_DURATION_MS);
            if data.duration_ms != 0 || data.kind == PlaybackActivity::Pause {
                self.pending.push(data);
            }
        }
    }

    fn flush(&mut self) {
        for batch in self.pending.chunks(64) {
            post("/api/shinchoku/playback/batch", &batch);
        }
        self.pending.clear();
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        kind: PlaybackActivity,
        now: f64,
        destination: String,
        uploads: PlaybackUploads,
        mut resource: ActivityResource,
        position_sec: f64,
        anime_key: Option<String>,
    ) {
        if self
            .interval
            .as_ref()
            .is_some_and(|active| active.data.kind == kind)
        {
            return;
        }
        self.close(now);
        let Ok(crypto) = window().crypto() else {
            return;
        };
        resource.position_ms = (position_sec * 1000.0).round() as u64;
        self.interval = Some(Interval {
            data: PlaybackInterval {
                destination,
                uploads,
                external_id: crypto.random_uuid(),
                kind,
                started_at_ms: js_sys::Date::now() as i64,
                duration_ms: 0,
                resource,
                anime_key,
                local_hour: Some(js_sys::Date::new_0().get_hours()),
            },
            monotonic_start: now,
        });
    }
}

pub(super) fn clock() -> f64 {
    window()
        .performance()
        .map_or_else(js_sys::Date::now, |performance| performance.now())
}

pub(super) fn post(path: &'static str, payload: &impl serde::Serialize) {
    let Ok(body) = serde_json::to_string(payload) else {
        return;
    };
    let parts = js_sys::Array::of1(&JsValue::from_str(&body));
    let options = BlobPropertyBag::new();
    options.set_type("application/json");
    if let Ok(blob) = Blob::new_with_str_sequence_and_options(&parts, &options)
        && window()
            .navigator()
            .send_beacon_with_opt_blob(path, Some(&blob))
            == Ok(true)
    {
        return;
    }
    leptos::task::spawn_local(async move {
        if let Ok(request) = gloo_net::http::Request::post(path)
            .header("Content-Type", "application/json")
            .body(body)
        {
            let _ = request.send().await;
        }
    });
}

pub fn record_playback(
    settings: RwSignal<AppSettings>,
    resource: Memo<Option<ActivityResource>>,
    video: NodeRef<html::Video>,
    anime: Memo<Option<String>>,
) -> Callback<PlaybackEvent> {
    let destination = Memo::new(move |_| {
        settings.with(|settings| {
            let config = &settings.shinchoku;
            (config.is_configured() && (config.send_telemetry || config.send_watch_time))
                .then(|| config.destination())
        })
    });
    let recorder = Arc::new(Mutex::new(Recorder::default()));
    let on_event = {
        let recorder = recorder.clone();
        Callback::new(move |event| {
            let mut recorder = recorder.lock().expect("playback recorder");
            let now = clock();
            if matches!(event, PlaybackEvent::Finished) {
                recorder.close(now);
                recorder.has_played = false;
                recorder.flush();
                return;
            }
            let (Some(destination), Some(resource), Some(video)) = (
                destination.get_untracked(),
                resource.get_untracked(),
                video.get_untracked(),
            ) else {
                if matches!(event, PlaybackEvent::Checkpoint) {
                    recorder.flush();
                }
                return;
            };
            if recorder.interval.as_ref().is_some_and(|active| {
                active.data.destination != destination || active.data.resource.id != resource.id
            }) {
                recorder.close(now);
                recorder.has_played = false;
            }

            if video.current_src() != video.src() {
                if matches!(event, PlaybackEvent::Checkpoint) {
                    recorder.flush();
                }
                return;
            }
            let uploads = settings.with_untracked(|saved| PlaybackUploads {
                telemetry: saved.shinchoku.send_telemetry,
                watch_time: saved.shinchoku.send_watch_time,
            });
            let position = video.current_time();
            let playing =
                !video.paused() && !video.ended() && !video.seeking() && video.ready_state() >= 3;
            let kind = recorder.interval.as_ref().map(|active| active.data.kind);
            match event {
                PlaybackEvent::Playing if playing => {
                    recorder.has_played = true;
                    recorder.start(
                        PlaybackActivity::Activity,
                        now,
                        destination,
                        uploads,
                        resource,
                        position,
                        anime.get_untracked(),
                    );
                }
                PlaybackEvent::Resuming if kind == Some(PlaybackActivity::Pause) => {
                    recorder.close(now)
                }
                PlaybackEvent::Pausing
                    if recorder.has_played && !video.ended() && video.ready_state() > 0 =>
                {
                    if uploads.telemetry {
                        recorder.start(
                            PlaybackActivity::Pause,
                            now,
                            destination,
                            uploads,
                            resource,
                            position,
                            anime.get_untracked(),
                        );
                    } else {
                        recorder.close(now);
                    }
                }
                PlaybackEvent::Waiting if kind == Some(PlaybackActivity::Activity) => {
                    recorder.close(now)
                }
                PlaybackEvent::Checkpoint if kind == Some(PlaybackActivity::Activity) => {
                    if !playing {
                        recorder.close(now);
                    } else {
                        recorder.close(now);
                        recorder.start(
                            PlaybackActivity::Activity,
                            now,
                            destination,
                            uploads,
                            resource,
                            position,
                            anime.get_untracked(),
                        );
                    }
                }
                _ => {}
            }
            if matches!(event, PlaybackEvent::Checkpoint) {
                recorder.flush();
            }
        })
    };

    // Preserve completed intervals when the player switches media or the upload destination changes.
    Effect::new(move |previous: Option<(Option<String>, Option<String>)>| {
        let key = (
            destination.get(),
            resource.get().map(|resource| resource.id),
        );
        if let Some(previous) = previous
            && previous != key
        {
            on_event.run(PlaybackEvent::Finished);
            if previous.1 == key.1 {
                on_event.run(PlaybackEvent::Playing);
            }
        } else if key.0.is_some() {
            on_event.run(PlaybackEvent::Playing);
        }
        key
    });

    if let Ok(timer) = set_interval_with_handle(
        move || on_event.run(PlaybackEvent::Checkpoint),
        Duration::from_secs(5),
    ) {
        on_cleanup(move || timer.clear());
    }
    let pagehide =
        window_event_listener_untyped("pagehide", move |_| on_event.run(PlaybackEvent::Finished));
    let pageshow =
        window_event_listener_untyped("pageshow", move |_| on_event.run(PlaybackEvent::Playing));
    on_cleanup(move || {
        pagehide.remove();
        pageshow.remove();
        let mut recorder = recorder.lock().expect("playback recorder");
        recorder.close(clock());
        recorder.flush();
    });

    on_event
}
