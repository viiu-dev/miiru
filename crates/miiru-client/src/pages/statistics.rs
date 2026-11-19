use leptos::prelude::*;
use miiru_shared::shinchoku::{ActivityCounts, MetricPoint, Statistics};

use crate::api;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Vocabulary,
    Kanji,
    Grammar,
    WatchTime,
}

impl Metric {
    fn key(self) -> &'static str {
        match self {
            Self::Vocabulary => "vocabulary",
            Self::Kanji => "kanji",
            Self::Grammar => "grammar",
            Self::WatchTime => "watch_time",
        }
    }

    fn display(self, value: f64) -> String {
        match self {
            Self::Vocabulary | Self::Kanji => format!("{value:.0}"),
            Self::Grammar => format!("{value:.1}%"),
            Self::WatchTime => format!("{value:.2} h"),
        }
    }
}

#[component]
pub fn StatisticsPage(configured: Signal<bool>, on_configure: Callback<()>) -> impl IntoView {
    let metric = RwSignal::new(Metric::Vocabulary);
    let days = RwSignal::new(30);
    let revision = RwSignal::new(0_u64);
    let statistics = LocalResource::new(move || {
        revision.track();
        let configured = configured.get();
        let url = format!(
            "/api/shinchoku/statistics?metric={}&days={}",
            metric.get().key(),
            days.get()
        );
        async move {
            if configured {
                api::get_json::<Statistics>(&url).await.map(Some)
            } else {
                Ok(None)
            }
        }
    });

    view! {
        <section class="page-container statistics">
            <div class="statistics-header">
                <h1 class="page-title">"Statistics"</h1>
                <Show when=move || configured.get()>
                    <button
                        type="button" class="btn btn-secondary"
                        on:click=move |_| revision.update(|n| *n += 1)
                    >
                        "Refresh"
                    </button>
                </Show>
            </div>
            <Show when=move || configured.get()>
                <div class="statistics-controls">
                    <label class="field">
                        <span class="field-label">"Learning curve metric"</span>
                        <select class="input" on:change=move |ev| metric.set(match event_target_value(&ev).as_str() {
                            "kanji" => Metric::Kanji,
                            "grammar" => Metric::Grammar,
                            "watch_time" => Metric::WatchTime,
                            _ => Metric::Vocabulary,
                        })>
                            <option value="vocabulary">"Vocabulary"</option>
                            <option value="kanji">"Kanji"</option>
                            <option value="grammar">"Grammar"</option>
                            <option value="watch_time">"Watch time"</option>
                        </select>
                    </label>
                    <label class="field">
                        <span class="field-label">"Learning curve range"</span>
                        <select class="input" on:change=move |ev| {
                            if let Ok(value) = event_target_value(&ev).parse() {
                                days.set(value);
                            }
                        }>
                            <option value="30">"30 days"</option>
                            <option value="90">"90 days"</option>
                            <option value="365">"365 days"</option>
                        </select>
                    </label>
                </div>
            </Show>
            <Suspense fallback=move || view! { <p role="status">"Loading Shinchoku statistics…"</p> }>
                {move || Suspend::new(async move {
                    let selected = metric.get_untracked();
                    match statistics.await {
                        Ok(Some(stats)) => view! { <Dashboard stats=stats metric=selected /> }.into_any(),
                        Ok(None) => view! {
                            <div class="card">
                                <h2 class="section-title">"Connect Shinchoku"</h2>
                                <p class="page-subtitle">"Add your Shinchoku account in Settings to see your player activity and Japanese learning progress."</p>
                                <button type="button" class="btn btn-primary" on:click=move |_| on_configure.run(())>
                                    "Open Shinchoku Settings"
                                </button>
                            </div>
                        }.into_any(),
                        Err(error) => view! {
                            <div class="alert alert-danger" role="alert">{error}</div>
                        }.into_any(),
                    }
                })}
            </Suspense>
        </section>
    }
}

fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0 if ms > 0 => "<1 s".into(),
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, (seconds % 3600) / 60),
    }
}

#[component]
fn Counts(counts: ActivityCounts) -> impl IntoView {
    view! {
        <dl class="statistics-counts">
            <div><dt>"Words mined"</dt><dd>{counts.terms_mined}</dd></div>
            <div><dt>"Pauses"</dt><dd>{counts.pause_count}</dd></div>
            <div><dt>"Active watching"</dt><dd>{duration(counts.active_ms)}</dd></div>
            <div><dt>"Time paused"</dt><dd>{duration(counts.paused_ms)}</dd></div>
        </dl>
    }
}

#[component]
fn Dashboard(stats: Statistics, metric: Metric) -> impl IntoView {
    let percentage = stats.progress.percentage;
    let preset = stats.progress.preset;
    let stage = format!(
        "Stage {} · {}",
        stats.progress.stage.stage, stats.progress.stage.title
    );

    view! {
        { (stats.pending > 0).then(|| view! {
            <p class="alert" role="status">
                {format!("Pending uploads to Shinchoku · {}", stats.pending)}
            </p>
        }) }
        <section class="card statistics-card">
            <h2 class="section-title">"Today in Miiru"</h2>
            <p class="statistics-date">{format!("{} UTC", stats.date)}</p>
            <Counts counts=stats.today />
        </section>

        <section class="card statistics-card">
            <div class="statistics-header">
                <div>
                    <h2 class="section-title">"Japanese learning curve"</h2>
                    <p class="page-subtitle">"Running totals from all Shinchoku sources"</p>
                </div>
                <div class="statistics-progress">
                    <strong>{format!("{percentage:.2}%")}</strong>
                    <span>{format!("{preset} · {stage}")}</span>
                    <progress max="100" value=percentage aria-label="Japanese learning progress"></progress>
                </div>
            </div>
            <MetricHistory points=stats.history metric=metric />
        </section>

        <div class="statistics-activity">
            <section class="card statistics-card">
                <h2 class="section-title">"Miiru activity"</h2>
                <p class="page-subtitle">"Last 30 days · UTC"</p>
                <Counts counts=stats.last_30_days />
            </section>
            <section class="card statistics-card">
                <h2 class="section-title">"Top videos"</h2>
                <p class="page-subtitle">"Last 30 days · UTC"</p>
                {if stats.top_videos.is_empty() {
                    view! { <p class="statistics-date">"No video activity recorded yet."</p> }.into_any()
                } else {
                    view! {
                        <div class="statistics-table">
                            <table>
                                <thead><tr><th scope="col">"Video"</th><th scope="col">"Watched"</th><th scope="col">"Pauses"</th><th scope="col">"Mined"</th></tr></thead>
                                <tbody>
                                    {stats.top_videos.into_iter().map(|video| view! {
                                        <tr>
                                            <th scope="row">{video.title}</th>
                                            <td>{duration(video.counts.active_ms)}</td>
                                            <td>{video.counts.pause_count}</td>
                                            <td>{video.counts.terms_mined}</td>
                                        </tr>
                                    }).collect_view()}
                                </tbody>
                            </table>
                        </div>
                    }.into_any()
                }}
            </section>
        </div>
    }
}

#[component]
fn MetricHistory(points: Vec<MetricPoint>, metric: Metric) -> impl IntoView {
    let Some(peak) = points
        .iter()
        .filter_map(|point| point.value)
        .reduce(f64::max)
    else {
        return view! { <p class="statistics-date">"Shinchoku has no values for this metric in the selected range."</p> }.into_any();
    };
    let last = points.len() - 1;
    let x = move |idx: usize| 5.0 + 590.0 * idx as f64 / last.max(1) as f64;
    let scale = match metric {
        Metric::Grammar => 100.0,
        Metric::WatchTime => peak.max(0.01),
        _ => peak.max(1.0),
    };
    let y = move |value: f64| 115.0 - 110.0 * value / scale;
    let line = points
        .iter()
        .enumerate()
        .filter_map(|(idx, point)| {
            point
                .value
                .map(|value| format!("{:.2},{:.2}", x(idx), y(value)))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let first_date = points[0].date.clone();
    let last_date = points[last].date.clone();
    let selection = RwSignal::new(last);
    let points = StoredValue::new(points);
    let selected_value = move || {
        points.with_value(|points| {
            let point = &points[selection.get()];
            let value = point
                .value
                .map(|value| metric.display(value))
                .unwrap_or_else(|| "No value".into());
            format!("{} · {value}", point.date)
        })
    };

    view! {
        <figure class="statistics-figure">
            <div class="statistics-plot">
                <div class="statistics-axis" aria-hidden="true">
                    <span>{metric.display(scale)}</span>
                    <span>{metric.display(0.0)}</span>
                </div>
                <svg viewBox="0 0 600 120" preserveAspectRatio="none" aria-hidden="true">
                    <line x1="5" x2="595" y1="5" y2="5" class="statistics-gridline" />
                    <line x1="5" x2="595" y1="60" y2="60" class="statistics-gridline" />
                    <line x1="5" x2="595" y1="115" y2="115" class="statistics-gridline" />
                    <polyline points=line class="statistics-line" />
                    <line x1=move || x(selection.get()) x2=move || x(selection.get()) y1="5" y2="115" class="statistics-marker" />
                    {move || {
                        let idx = selection.get();
                        points.with_value(|points| points[idx].value).map(|value| view! {
                            <circle cx=x(idx) cy=y(value) r="3" class="statistics-dot" />
                        })
                    }}
                </svg>
            </div>
            <div class="statistics-axis-dates" aria-hidden="true"><span>{first_date}</span><span>{last_date}</span></div>
            <figcaption class="statistics-point">
                <label>
                    <span>"Inspect date"</span>
                    <input
                        type="range"
                        min="0" max=last.to_string() prop:value=last.to_string()
                        on:input=move |ev| {
                            if let Ok(idx) = event_target_value(&ev).parse::<usize>() {
                                selection.set(idx.min(last));
                            }
                        }
                        aria-valuetext=selected_value
                    />
                </label>
                <output>{selected_value}</output>
            </figcaption>
        </figure>
    }.into_any()
}
