use std::time::Duration;

use leptos::prelude::*;
use miiru_shared::{
    episode::{DownloadPlan, DownloadProgress, DownloadRequest, EpisodeSubtitles},
    format_bytes,
};

use crate::{api, icons::IconDownload};

#[component]
pub fn EpisodeDownload(
    episode: Memo<Option<(usize, usize)>>,
    subtitles: Signal<EpisodeSubtitles>,
    open: RwSignal<bool>,
) -> impl IntoView {
    let progress = RwSignal::new(None::<DownloadProgress>);
    let error = RwSignal::new(None::<String>);
    let plan = RwSignal::new(None::<DownloadPlan>);
    let plan_pending = RwSignal::new(false);
    let starting = RwSignal::new(false);
    let folder = RwSignal::new("~/Documents/miiru/".into());
    let request = RwSignal::new(None::<DownloadRequest>);
    let poll_in_flight = RwSignal::new(false);

    Effect::new(move |_| {
        let target = episode.get();
        progress.set(None);
        plan.set(None);
        request.set(None);
        error.set(None);
        open.set(false);
        starting.set(false);
        poll_in_flight.set(false);
        let Some((torrent, file)) = target else {
            return;
        };
        let poll = move || {
            if poll_in_flight.get_untracked() {
                return;
            }
            poll_in_flight.set(true);
            leptos::task::spawn_local(async move {
                let state: Result<Option<DownloadProgress>, _> =
                    api::episode_get(torrent, file, "download").await;
                if episode.try_get_untracked().flatten() == target {
                    if let Ok(value) = state {
                        progress.try_set(value);
                    }
                    poll_in_flight.try_set(false);
                }
            });
        };
        poll();
        if let Ok(timer) = set_interval_with_handle(poll, Duration::from_secs(1)) {
            on_cleanup(move || timer.clear());
        }
    });

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let target = episode.get();
        let Some((torrent, file)) = target else {
            return;
        };
        let Some(req) = request.get() else {
            return;
        };
        plan_pending.set(true);
        plan.set(None);
        error.set(None);
        leptos::task::spawn_local(async move {
            let result = api::download_post::<DownloadPlan>(torrent, file, true, &req).await;
            if episode.try_get_untracked().flatten() != target
                || request.try_get_untracked().flatten().as_ref() != Some(&req)
            {
                return;
            }
            plan_pending.try_set(false);
            match result {
                Ok(value) => {
                    plan.try_set(Some(value));
                }
                Err(err) => {
                    error.try_set(Some(err));
                }
            }
        });
    });

    let refresh_plan = move || {
        request.set(Some(DownloadRequest {
            subtitles: subtitles.get_untracked(),
            location: Some(folder.get_untracked()),
        }));
    };
    view! {
        <div class="episode-download">
            {move || {
                match progress.get() {
                    Some(state) if state.complete => view! { <span class="badge badge-surface">"Downloaded"</span> }.into_any(),
                    Some(state) if state.error.is_none() => {
                        let percent = if state.total_bytes == 0 { 0 } else { state.written_bytes.saturating_mul(100) / state.total_bytes };
                        view! {
                            <div class="download-progress">
                                <progress aria-label="Episode download progress" max=state.total_bytes.max(1) value=state.written_bytes></progress>
                                <span>{format!("{}%", percent.min(100))}</span>
                            </div>
                        }.into_any()
                    }
                    _ => view! {
                        <button class="btn btn-secondary btn-sm" type="button"
                            on:click=move |_| {
                                refresh_plan();
                                open.set(true);
                            }>
                            <IconDownload size=14 /><span>"Download"</span>
                        </button>
                    }.into_any(),
                }
            }}
            {move || progress.with(|state| state.as_ref().and_then(|state| state.error.clone())).map(|err| {
                view! { <span class="download-error" role="alert">{err}</span> }
            })}
            <Show when=move || open.get()>
                <div class="modal-backdrop">
                    <section class="modal-card card" role="dialog" aria-modal="true" aria-labelledby="episode-download-label">
                        <div class="modal-header"><h3 id="episode-download-label">"Download for offline playback"</h3></div>
                        <label class="field">
                            <span class="field-label">"Destination folder on the Miiru server"</span>
                            <input class="input" type="text" prop:value=move || folder.get()
                                on:input=move |ev| folder.set(event_target_value(&ev))
                                on:change=move |_| refresh_plan() />
                        </label>
                        <Show when=move || plan_pending.get()><p class="text-sub">"Preparing download details…"</p></Show>
                        {move || plan.get().map(|plan| view! {
                            <dl class="download-plan">
                                <dt>"Title"</dt><dd>{plan.title}</dd>
                                <dt>"Episode"</dt><dd>{plan.episode}</dd>
                                <dt>"Size"</dt><dd>{format_bytes(plan.total_bytes)}</dd>
                                <dt>"Location"</dt><dd>{plan.location}</dd>
                                <dt>"Subtitles"</dt><dd>{if plan.subtitles.is_empty() { "None".into() } else { plan.subtitles.join(", ") }}</dd>
                            </dl>
                        })}
                        <Show when=move || error.get().is_some()>
                            <p class="alert alert-danger" role="alert">{move || error.get().unwrap_or_default()}</p>
                        </Show>
                        <div class="modal-actions">
                            <button class="btn btn-ghost" type="button"
                                disabled=move || starting.get() on:click=move |_| open.set(false)>"Cancel"</button>
                            <button class="btn btn-primary" type="button"
                                disabled=move || plan.get().is_none() || starting.get()
                                    || request.with(|req| req.as_ref().and_then(|r| r.location.clone())) != Some(folder.get())
                                on:click=move |_| {
                                    let target = episode.get_untracked();
                                    let Some((torrent, file)) = target else { return; };
                                    let Some(req) = request.get_untracked() else { return; };
                                    starting.set(true);
                                    leptos::task::spawn_local(async move {
                                        let result = api::download_post(torrent, file, false, &req).await;
                                        if episode.try_get_untracked().flatten() != target { return; }
                                        starting.try_set(false);
                                        match result {
                                            Ok(value) => {
                                                progress.try_set(Some(value));
                                                open.try_set(false);
                                            }
                                            Err(err) => { error.try_set(Some(err)); }
                                        }
                                    });
                                }>"Download"</button>
                        </div>
                    </section>
                </div>
            </Show>
        </div>
    }
}
