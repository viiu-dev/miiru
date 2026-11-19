use std::sync::{Arc, Mutex};

use leptos::{html, prelude::*};
use miiru_shared::{
    AppSettings,
    mining::AnkiWord,
    shinchoku::{EpisodeEvent, PlaybackSettings, SubtitleSelection},
    subtitles::SubtitleTrack,
};

use super::{observation::Observation, telemetry};

#[derive(Clone, Copy)]
pub enum Event {
    Playing,
    Time,
    Pause,
    Seeking,
    Seeked,
    Waiting,
    Rate,
    Mining(f64),
    Ended,
    Reset,
}

#[derive(Clone, PartialEq)]
pub struct Episode {
    pub resource: miiru_shared::shinchoku::ActivityResource,
    pub anime_key: String,
    pub anime_title: String,
    pub episode: Option<u32>,
    pub season: Option<u32>,
}

pub struct Inputs {
    pub episode: Memo<Option<Episode>>,
    pub settings: RwSignal<AppSettings>,
    pub video: NodeRef<html::Video>,
    pub primary: RwSignal<Option<SubtitleTrack>>,
    pub secondary: RwSignal<Option<SubtitleTrack>>,
    pub enabled: RwSignal<bool>,
    pub show_secondary: Memo<bool>,
    pub offset: RwSignal<i64>,
    pub secondary_offset: RwSignal<i64>,
    pub deck: RwSignal<Result<Option<Vec<AnkiWord>>, String>>,
    pub result: RwSignal<Option<(u32, u32, u32)>>,
}

struct Session {
    event: EpisodeEvent,
    observation: Observation,
    last: Option<Sample>,
    seek_origin: Option<f64>,
    position: f64,
}

struct Sample {
    clock: f64,
    position: f64,
    speed: f64,
    track_id: Option<String>,
    offset: i64,
}

pub fn record(input: Inputs) -> Callback<Event> {
    let audio_supported = super::audio::supported();
    let state = Arc::new(Mutex::new(None::<Session>));
    let episode = input.episode;
    let settings = input.settings;
    let callback = Callback::new(move |event| {
        let mut state = state.lock().expect("episode observation");
        if matches!(event, Event::Reset) {
            *state = None;
            input.result.try_set(None);
            return;
        }
        let (Some(episode), Some(video)) =
            (input.episode.get_untracked(), input.video.get_untracked())
        else {
            return;
        };
        if video.src() != video.current_src() {
            return;
        }
        let position = video.current_time();
        let speed = video.playback_rate();
        let offset = input.offset.get_untracked();
        let now = telemetry::clock();
        input.primary.with_untracked(|primary| {
            let track = primary.as_ref().filter(|_| input.enabled.get_untracked());
            let playback = || PlaybackSettings {
                speed,
                primary: track.map(SubtitleSelection::from_track),
                secondary: input.secondary.with_untracked(|secondary| {
                    secondary
                        .as_ref()
                        .filter(|_| {
                            input.enabled.get_untracked() && input.show_secondary.get_untracked()
                        })
                        .map(SubtitleSelection::from_track)
                }),
                audio_normalization: audio_supported
                    && input
                        .settings
                        .with_untracked(|s| s.general.audio_normalization),
                primary_offset_ms: offset,
                secondary_offset_ms: input.secondary_offset.get_untracked(),
                blur_subtitles: input
                    .settings
                    .with_untracked(|s| s.subtitles.blur_subtitles),
            };
            if state
                .as_ref()
                .is_some_and(|s| s.event.resource.id != episode.resource.id)
            {
                *state = None;
            }
            if state.is_none() && matches!(event, Event::Playing) && !video.paused() {
                let Ok(crypto) = window().crypto() else {
                    return;
                };
                let mut resource = episode.resource;
                resource.position_ms = (position * 1000.0).round() as u64;
                let destination = input.settings.with_untracked(|settings| {
                    let config = &settings.shinchoku;
                    if config.send_telemetry && config.is_configured() {
                        config.destination()
                    } else {
                        String::new()
                    }
                });
                let data = EpisodeEvent {
                    destination,
                    session_id: crypto.random_uuid(),
                    occurred_at_ms: js_sys::Date::now() as i64,
                    resource,
                    anime_key: episode.anime_key,
                    anime_title: episode.anime_title,
                    episode: episode.episode,
                    season: episode.season,
                    media_duration_ms: (video.duration() * 1000.0).round() as u64,
                    playback: playback(),
                    local_hour: js_sys::Date::new_0().get_hours(),
                    completed: None,
                };
                if !data.destination.is_empty() {
                    telemetry::post("/api/shinchoku/episode", &data);
                }
                *state = Some(Session {
                    event: data,
                    observation: Observation::default(),
                    last: None,
                    seek_origin: None,
                    position,
                });
            }
            let Some(session) = state.as_mut() else {
                return;
            };
            if matches!(event, Event::Seeking) {
                session.last = None;
                session.seek_origin.get_or_insert(session.position);
                return;
            }
            if matches!(event, Event::Seeked)
                && let Some(origin) = session.seek_origin.take()
                && position + 0.1 < origin
            {
                session.observation.rewind();
                session
                    .observation
                    .interrupt(origin, position, track, offset);
            }
            if let Some(last) = session.last.take() {
                let elapsed = (now - last.clock).max(0.0);
                let delta = position - last.position;
                if delta > 0.0 && delta <= elapsed / 1000.0 * last.speed + 0.4 {
                    let same_track = last.offset == offset
                        && last.track_id.as_deref() == track.map(|t| t.id.as_str());
                    let wall_ms = elapsed.min(delta * 1000.0 / last.speed.max(0.01)) as u64;
                    session.observation.played(
                        last.position,
                        position,
                        wall_ms,
                        last.speed,
                        track.filter(|_| same_track),
                        offset,
                    );
                }
            }
            session.position = position;
            match event {
                Event::Pause if !video.ended() => {
                    session.observation.pause();
                    session
                        .observation
                        .interrupt(position, position, track, offset);
                }
                Event::Mining(at) => session.observation.interrupt(at, at, track, offset),
                _ => {}
            }
            if matches!(event, Event::Ended) {
                let mut session = state.take().expect("active session");
                let observed = input.deck.with_untracked(|deck| {
                    session
                        .observation
                        .finish(deck.as_ref().ok().and_then(|d| d.as_deref()))
                });
                let words = if observed.analysis_track.is_some() {
                    observed.subtitle_words
                } else {
                    primary
                        .as_ref()
                        .map_or(0, super::analysis::count_track_words)
                };
                input.result.try_set(Some((
                    words,
                    observed.uninterrupted_cues,
                    observed.viewed_cues,
                )));
                session.event.occurred_at_ms = js_sys::Date::now() as i64;
                session.event.media_duration_ms = (video.duration() * 1000.0).round() as u64;
                session.event.resource.position_ms = (position * 1000.0).round() as u64;
                session.event.playback = playback();
                let share = input.settings.with_untracked(|settings| {
                    let config = &settings.shinchoku;
                    config.send_telemetry && session.event.destination == config.destination()
                });
                let mut observed = observed;
                if !share {
                    if observed.known_words.is_none() {
                        return;
                    }
                    session.event.destination.clear();
                    observed.terms.clear();
                    observed.kanji.clear();
                    observed.speaker_ms.clear();
                }
                session.event.completed = Some(observed);
                telemetry::post("/api/shinchoku/episode", &session.event);
            } else if !video.paused()
                && !video.seeking()
                && !video.ended()
                && !matches!(event, Event::Waiting)
                && video.ready_state() >= 3
            {
                session.last = Some(Sample {
                    clock: now,
                    position,
                    speed,
                    track_id: track.map(|t| t.id.clone()),
                    offset,
                });
            }
        });
    });
    Effect::new(move |previous: Option<Option<String>>| {
        let current = episode.get().map(|e| e.resource.id);
        if previous.is_some_and(|previous| previous != current) {
            callback.run(Event::Reset);
        }
        current
    });
    Effect::new(move |previous: Option<String>| {
        let current = settings.with(|s| s.shinchoku.destination());
        if previous.is_some_and(|old| old != current) {
            callback.run(Event::Reset);
        }
        current
    });
    callback
}
