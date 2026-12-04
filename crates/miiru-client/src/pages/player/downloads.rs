use std::time::Duration;

use aikyatchi::{
    Badge, Button, ButtonSize, ButtonVariant, Field, LoadingSpinner, Notice, ProgressBar,
    ProgressOptions, Section, Tone,
};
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
                    Some(state) if state.complete => view! { <Badge tone=Tone::Success>"Downloaded"</Badge> }.into_any(),
                    Some(state) if state.error.is_none() => {
                        let percent = if state.total_bytes == 0 {
                            0.0
                        } else {
                            (state.written_bytes as f64 / state.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
                        };
                        view! {
                            <div class="download-progress">
                                <ProgressBar
                                    label="Episode download progress"
                                    value=Signal::derive(move || percent)
                                    options=ProgressOptions {
                                        max: 100.0,
                                        show_percentage: true,
                                        ..Default::default()
                                    }
                                />
                            </div>
                        }.into_any()
                    }
                    _ => view! {
                        <Button
                            variant=ButtonVariant::Secondary
                            size=ButtonSize::Small
                            class="player-download-action" accessible_label="Download" attr:title="Download"
                            on_press=Callback::new(move |_| {
                                refresh_plan();
                                open.set(true);
                            })
                        >
                            <IconDownload size=14 />
                            <span>"Download"</span>
                        </Button>
                    }.into_any(),
                }
            }}
            {move || progress.with(|state| state.as_ref().and_then(|state| state.error.clone())).map(|err| {
                view! { <Notice tone=Tone::Danger announce=true>{err}</Notice> }
            })}
            <Show when=move || open.get()>
                <div class="miiru-modal-backdrop" on:click=move |_| {
                    if !starting.get_untracked() {
                        open.set(false);
                    }
                }>
                    <div
                        class="miiru-modal-card"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="episode-download-label"
                        on:click=move |ev| ev.stop_propagation()
                    >
                        <Section
                            title="Download for offline playback"
                            description="Choose a folder on the Miiru server to store the episode and subtitle files."
                        >
                            <div id="episode-download-label" class="ak-visually-hidden">
                                "Download for offline playback"
                            </div>
                            <div class="ak-stack">
                                <Field label="Destination folder on the Miiru server">
                                    <input
                                        class="ak-input"
                                        type="text"
                                        prop:value=move || folder.get()
                                        on:input=move |ev| folder.set(event_target_value(&ev))
                                        on:change=move |_| refresh_plan()
                                    />
                                </Field>
                                <Show when=move || plan_pending.get()>
                                    <LoadingSpinner label="Preparing download details…" />
                                </Show>
                                {move || plan.get().map(|plan| view! {
                                    <dl class="miiru-download-plan">
                                        <dt>"Title"</dt><dd>{plan.title}</dd>
                                        <dt>"Episode"</dt><dd>{plan.episode}</dd>
                                        <dt>"Size"</dt><dd>{format_bytes(plan.total_bytes)}</dd>
                                        <dt>"Location"</dt><dd>{plan.location}</dd>
                                        <dt>"Subtitles"</dt><dd>{if plan.subtitles.is_empty() { "None".into() } else { plan.subtitles.join(", ") }}</dd>
                                    </dl>
                                })}
                                <Show when=move || error.get().is_some()>
                                    <Notice tone=Tone::Danger announce=true>
                                        {move || error.get().unwrap_or_default()}
                                    </Notice>
                                </Show>
                                <div class="miiru-modal-actions">
                                    <Button
                                        variant=ButtonVariant::Ghost
                                        disabled=Signal::derive(move || starting.get())
                                        on_press=Callback::new(move |_| open.set(false))
                                    >
                                        "Cancel"
                                    </Button>
                                    <Button
                                        variant=ButtonVariant::Primary
                                        disabled=Signal::derive(move || {
                                            plan.get().is_none()
                                                || starting.get()
                                                || request.with(|req| req.as_ref().and_then(|r| r.location.clone()))
                                                    != Some(folder.get())
                                        })
                                        on_press=Callback::new(move |_| {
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
                                        })
                                    >
                                        "Download"
                                    </Button>
                                </div>
                            </div>
                        </Section>
                    </div>
                </div>
            </Show>
        </div>
    }
}
