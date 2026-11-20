use aikyatchi::{
    Badge, Button, ButtonSize, ButtonVariant, ChartAxis, ChartOptions, ChartPoint, Counter,
    CounterOptions, EmptyState, Field, LineChart, LineCurve, Link, LoadingSpinner, Notice,
    PickerItem, ProgressBar, ProgressOptions, Section, SegmentedPicker, Table, TableDensity,
    TableHeader, TableOptions, Tone,
};
use leptos::prelude::*;
use miiru_shared::shinchoku::{ActivityCounts, MetricPoint, MiningPage, Statistics};

use crate::api;
use crate::icons::IconRefreshCw;
mod reports;
use reports::{LeaderboardPanel, LearningWrapped};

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

    fn label(self) -> &'static str {
        match self {
            Self::Vocabulary => "Vocabulary",
            Self::Kanji => "Kanji",
            Self::Grammar => "Grammar",
            Self::WatchTime => "Watch time",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "kanji" => Self::Kanji,
            "grammar" => Self::Grammar,
            "watch_time" => Self::WatchTime,
            _ => Self::Vocabulary,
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

fn duration(ms: u64) -> String {
    let minutes = ms / 60_000;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else if minutes > 0 {
        format!("{minutes}m")
    } else {
        format!("{}s", ms / 1000)
    }
}

fn statistics_refresh_icon() -> AnyView {
    view! { <IconRefreshCw size=15 /> }.into_any()
}

#[component]
pub fn StatisticsPage(configured: Signal<bool>, on_configure: Callback<()>) -> impl IntoView {
    let metric = RwSignal::new(Metric::Vocabulary);
    let days = RwSignal::new(30_i32);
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

    fn stats_metric_items() -> Vec<PickerItem> {
        vec![
            PickerItem::new("vocabulary", "Vocabulary"),
            PickerItem::new("kanji", "Kanji"),
            PickerItem::new("grammar", "Grammar"),
            PickerItem::new("watch_time", "Watch time"),
        ]
    }
    fn stats_window_items() -> Vec<PickerItem> {
        vec![
            PickerItem::new("30", "30 days"),
            PickerItem::new("90", "90 days"),
            PickerItem::new("365", "365 days"),
        ]
    }

    view! {
        <div class="miiru-page ak-stack">
            <Section
                title="Shinchoku Statistics"
                description="Live watch telemetry, mined terms, and Japanese immersion progression."
            >
                <Show when=move || configured.get()>
                    <div class="miiru-section-toolbar">
                        <SegmentedPicker
                            name="stats-metric"
                            label="Chart metric"
                            size=ButtonSize::Small
                            items=stats_metric_items()
                            selected=Signal::derive(move || metric.get().key().to_string())
                            on_change=Callback::new(move |value: String| {
                                metric.set(Metric::from_key(&value));
                            })
                        />
                        <div class="ak-cluster">
                            <SegmentedPicker
                                name="stats-days"
                                label="Window"
                                size=ButtonSize::Small
                                items=stats_window_items()
                                selected=Signal::derive(move || days.get().to_string())
                                on_change=Callback::new(move |value: String| {
                                    if let Ok(parsed) = value.parse::<i32>() {
                                        days.set(parsed);
                                    }
                                })
                            />
                            <Button
                                variant=ButtonVariant::Secondary
                                size=ButtonSize::Small
                                icon=statistics_refresh_icon
                                on_press=Callback::new(move |_| revision.update(|n| *n += 1))
                            >
                                "Refresh"
                            </Button>
                        </div>
                    </div>
                </Show>
            </Section>

            <Show
                when=move || configured.get()
                fallback=move || view! {
                    <Section>
                        <EmptyState
                            title="Shinchoku is not configured"
                            description="Connect your Shinchoku account in Settings to track anime watch time, mined cards, and learning recaps."
                        >
                            <Button
                                variant=ButtonVariant::Primary
                                on_press=Callback::new(move |_| on_configure.run(()))
                            >
                                "Configure Shinchoku"
                            </Button>
                        </EmptyState>
                    </Section>
                }
            >
                <div class="ak-stack">
                    <Suspense fallback=|| view! {
                        <Section>
                            <LoadingSpinner label="Loading Shinchoku statistics…" />
                        </Section>
                    }>
                        {move || Suspend::new(async move {
                            match statistics.await {
                                Err(error) => view! {
                                    <Section>
                                        <Notice tone=Tone::Danger announce=true>
                                            {format!("Could not load Shinchoku statistics: {error}")}
                                        </Notice>
                                    </Section>
                                }.into_any(),
                                Ok(None) => view! { <span></span> }.into_any(),
                                Ok(Some(stats)) => view! {
                                    <Dashboard stats=stats metric=metric.get() />
                                }.into_any(),
                            }
                        })}
                    </Suspense>

                    <LearningWrapped revision=revision />
                    <LeaderboardPanel revision=revision />
                    <MinedWords />
                </div>
            </Show>
        </div>
    }
}

#[component]
fn Counts(counts: ActivityCounts) -> impl IntoView {
    let counter_opts = CounterOptions {
        grouping: Some(','),
        ..Default::default()
    };

    view! {
        <div class="miiru-kpi-grid">
            <div class="miiru-kpi-card">
                <span class="miiru-kpi-label">"Watched"</span>
                <strong class="miiru-kpi-value">{duration(counts.active_ms)}</strong>
            </div>
            <div class="miiru-kpi-card">
                <span class="miiru-kpi-label">"Pauses"</span>
                <strong class="miiru-kpi-value">
                    <Counter value=counts.pause_count as f64 options=counter_opts.clone() />
                </strong>
            </div>
            <div class="miiru-kpi-card">
                <span class="miiru-kpi-label">"Pause time"</span>
                <strong class="miiru-kpi-value">{duration(counts.paused_ms)}</strong>
            </div>
            <div class="miiru-kpi-card">
                <span class="miiru-kpi-label">"Terms mined"</span>
                <strong class="miiru-kpi-value">
                    <Counter value=counts.terms_mined as f64 options=counter_opts />
                </strong>
            </div>
        </div>
    }
}

#[component]
fn Dashboard(stats: Statistics, metric: Metric) -> impl IntoView {
    let progress_pct = stats.progress.percentage.clamp(0.0, 100.0);
    let progress_opts = ProgressOptions {
        max: 100.0,
        animate: true,
        show_percentage: true,
        ..Default::default()
    };
    let table_opts = TableOptions {
        header: TableHeader::Tinted,
        density: TableDensity::Compact,
        striped: true,
        hover_rows: true,
        framed: true,
        ..Default::default()
    };

    view! {
        <div class="ak-stack">
            {(stats.pending > 0).then(|| view! {
                <Notice tone=Tone::Info>
                    {format!("{} watch interval(s) queued to sync with Shinchoku.", stats.pending)}
                </Notice>
            })}

            <div class="miiru-card-grid">
                <Section
                    title="Today"
                    description=format!("{} · UTC", stats.date)
                >
                    <Counts counts=stats.today />
                </Section>

                <Section
                    title="Last 30 days"
                    description="Rolling UTC total"
                >
                    <Counts counts=stats.last_30_days />
                </Section>
            </div>

            <Section
                title="Japanese learning progress"
                description="Stage progression reported by Shinchoku."
            >
                <div class="ak-stack">
                    <div class="ak-cluster">
                        <Badge tone=Tone::Info>
                            {format!("Stage {} · {}", stats.progress.stage.stage, stats.progress.stage.title)}
                        </Badge>
                        <Badge tone=Tone::Neutral>{stats.progress.preset}</Badge>
                    </div>
                    <ProgressBar
                        label="Stage completion"
                        value=Signal::derive(move || progress_pct)
                        options=Signal::derive(move || progress_opts)
                    />
                </div>
            </Section>

            <Section
                title=format!("{} history", metric.label())
                description="Daily progression across the selected window."
            >
                <MetricHistory points=stats.history metric=metric />
            </Section>

            <Section
                title="Top videos"
                description="Last 30 days · UTC"
            >
                {if stats.top_videos.is_empty() {
                    view! {
                        <EmptyState
                            title="No video activity recorded yet"
                            description="Watch an episode while Shinchoku telemetry is enabled to populate top videos."
                        />
                    }.into_any()
                } else {
                    view! {
                        <Table
                            label="Top watched videos"
                            options=table_opts
                            head=|| view! {
                                <tr>
                                    <th scope="col">"Video"</th>
                                    <th scope="col" data-align="end" data-nowrap="">"Watched"</th>
                                    <th scope="col" data-align="end" data-nowrap="">"Pauses"</th>
                                    <th scope="col" data-align="end" data-nowrap="">"Mined"</th>
                                </tr>
                            }
                        >
                            {stats.top_videos.into_iter().map(|video| view! {
                                <tr>
                                    <th scope="row">{video.title}</th>
                                    <td data-align="end" data-nowrap="">{duration(video.counts.active_ms)}</td>
                                    <td data-align="end" data-nowrap="">{video.counts.pause_count}</td>
                                    <td data-align="end" data-nowrap="">{video.counts.terms_mined}</td>
                                </tr>
                            }).collect_view()}
                        </Table>
                    }.into_any()
                }}
            </Section>
        </div>
    }
}

#[component]
fn MetricHistory(points: Vec<MetricPoint>, metric: Metric) -> impl IntoView {
    let finite: Vec<f64> = points
        .iter()
        .filter_map(|p| p.value)
        .filter(|v| v.is_finite())
        .collect();

    if finite.is_empty() {
        return view! {
            <EmptyState
                title="No chart history yet"
                description="Recorded metric points appear here once daily snapshots are logged."
            />
        }
        .into_any();
    }

    let first_date = points.first().map(|p| p.date.as_str()).unwrap_or_default().to_owned();
    let last_date = points.last().map(|p| p.date.as_str()).unwrap_or_default().to_owned();
    let latest_text = points
        .iter()
        .rev()
        .find_map(|p| p.value)
        .map(|v| metric.display(v))
        .unwrap_or_else(|| "—".to_string());
    let peak = finite.iter().copied().fold(0.0_f64, f64::max);

    let chart_points: Vec<ChartPoint> = points
        .into_iter()
        .map(|p| {
            let short_axis = p.date.get(5..).unwrap_or(&p.date).to_string();
            let mut cp = ChartPoint::new(p.date.clone(), p.date, p.value);
            cp.axis_label = Some(short_axis);
            cp.detail = p.value.map(|v| metric.display(v));
            cp
        })
        .collect();

    let unit = match metric {
        Metric::Grammar => "%",
        Metric::WatchTime => " h",
        _ => "",
    }
    .to_string();

    let options = ChartOptions {
        x_axis: ChartAxis {
            title: None,
            ticks: 6,
        },
        y_axis: ChartAxis {
            title: Some(metric.label().to_string()),
            ticks: 5,
        },
        minimum: Some(0.0),
        maximum: (metric == Metric::Grammar).then_some(100.0),
        include_zero: true,
        show_grid: true,
        show_points: false,
        show_fill: true,
        interactive: true,
        show_hover_dot: true,
        curve: LineCurve::Smooth,
        unit,
        precision: match metric {
            Metric::Vocabulary | Metric::Kanji => 0,
            Metric::Grammar => 1,
            Metric::WatchTime => 2,
        },
        height: 240,
        ..Default::default()
    };

    view! {
        <div class="ak-stack">
            <div class="ak-cluster">
                <Badge tone=Tone::Info>{format!("Latest: {latest_text}")}</Badge>
                <Badge tone=Tone::Neutral>{format!("Peak: {}", metric.display(peak))}</Badge>
                <Badge tone=Tone::Neutral>{format!("{first_date} -> {last_date}")}</Badge>
            </div>
            <LineChart
                label=format!("{} progression", metric.label())
                points=Signal::derive(move || chart_points.clone())
                options=Signal::derive(move || options.clone())
            />
        </div>
    }
    .into_any()
}

#[component]
fn MinedWords() -> impl IntoView {
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let offset = RwSignal::new(0_u64);
    let refresh = RwSignal::new(0_u64);
    let busy = RwSignal::new(false);
    let status = RwSignal::new(None::<(bool, String)>);

    let events = LocalResource::new(move || {
        refresh.track();
        let url = format!(
            "/api/shinchoku/mined?q={}&offset={}",
            urlencoding::encode(&search.get()),
            offset.get()
        );
        async move { api::get_json::<MiningPage>(&url).await }
    });

    let sync = move |action: &'static str| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        status.set(None);
        leptos::task::spawn_local(async move {
            let result = api::sync_mining_statistics(action).await;
            busy.try_set(false);
            status.try_set(Some(match result {
                Ok(0) => (true, "Nothing new to queue.".into()),
                Ok(queued) => (
                    true,
                    format!("Queued {queued} records for background delivery to Shinchoku."),
                ),
                Err(error) => (false, error),
            }));
        });
    };

    let table_opts = TableOptions {
        header: TableHeader::Tinted,
        density: TableDensity::Compact,
        striped: true,
        hover_rows: true,
        framed: true,
        ..Default::default()
    };

    view! {
        <Section
            title="Mined words"
            description="Search synced terms or push mining history and Anki retention to Shinchoku while Anki is open."
        >
            <div class="ak-stack">
                <form
                    class="miiru-inline-form"
                    on:submit=move |ev| {
                        ev.prevent_default();
                        offset.set(0);
                        search.set(input.get_untracked().trim().to_owned());
                        refresh.update(|n| *n += 1);
                    }
                >
                    <Field label="Word, phrase or exact source link">
                        <input
                            class="ak-input"
                            type="search"
                            maxlength="1200"
                            placeholder="Search mined terms..."
                            prop:value=move || input.get()
                            on:input=move |ev| input.set(event_target_value(&ev))
                        />
                    </Field>
                    <div class="miiru-form-actions">
                        <Button kind=aikyatchi::ButtonType::Submit variant=ButtonVariant::Primary>
                            "Search"
                        </Button>
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=Signal::derive(move || busy.get())
                            on_press=Callback::new(move |_| sync("history"))
                        >
                            "Sync mining history"
                        </Button>
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=Signal::derive(move || busy.get())
                            on_press=Callback::new(move |_| sync("retention"))
                        >
                            "Sync Anki retention"
                        </Button>
                    </div>
                </form>

                {move || status.get().map(|(ok, message)| {
                    let tone = if ok { Tone::Success } else { Tone::Danger };
                    view! { <Notice tone=tone announce=true>{message}</Notice> }
                })}

                <Suspense fallback=|| view! { <LoadingSpinner label="Loading mined words…" /> }>
                    {move || {
                        let table_opts = table_opts.clone();
                        Suspend::new(async move {
                        match events.await {
                            Err(error) => view! {
                                <Notice tone=Tone::Danger announce=true>{error}</Notice>
                            }.into_any(),
                            Ok(page) => {
                                let previous = offset.get_untracked().checked_sub(30);
                                let next = page.next_offset;
                                if page.events.is_empty() {
                                    return view! {
                                        <div class="ak-stack">
                                            <EmptyState
                                                title="No mined word events found"
                                                description="Try clearing your search filter or sync existing mining history from Anki."
                                            />
                                            {previous.map(|prev_offset| view! {
                                                <div class="ak-cluster">
                                                    <Button
                                                        variant=ButtonVariant::Ghost
                                                        on_press=Callback::new(move |_| offset.set(prev_offset))
                                                    >
                                                        "Previous"
                                                    </Button>
                                                </div>
                                            })}
                                        </div>
                                    }.into_any();
                                }

                                let rows = page.events.into_iter().map(|event| {
                                    let date = event.occurred_at.split('T').next().unwrap_or_default().to_owned();
                                    let source = event.metadata.source_url.filter(|url| {
                                        url.starts_with("http://") || url.starts_with("https://")
                                    });
                                    let title = event.metadata.anime_title.or_else(|| event.resource.map(|r| r.title));
                                    view! {
                                        <tr>
                                            <th scope="row">{event.term}</th>
                                            <td>
                                                <div class="ak-stack" style="gap: 4px;">
                                                    {event.metadata.sentence.map(|s| view! { <span lang="ja">{s}</span> })}
                                                    {source.map(|url| view! {
                                                        <Link href=url>"Open source"</Link>
                                                    })}
                                                </div>
                                            </td>
                                            <td>{title.unwrap_or_default()}</td>
                                            <td data-nowrap="">{date}</td>
                                            <td data-align="end" data-nowrap="">
                                                {format!("{} in {} titles", event.later_encounters, event.later_titles)}
                                            </td>
                                        </tr>
                                    }
                                }).collect_view();

                                view! {
                                    <div class="ak-stack">
                                        <Table
                                            label="Synced mined words"
                                            options=table_opts.clone()
                                            head=|| view! {
                                                <tr>
                                                    <th scope="col">"Term"</th>
                                                    <th scope="col">"Context"</th>
                                                    <th scope="col">"Title"</th>
                                                    <th scope="col" data-nowrap="">"Date"</th>
                                                    <th scope="col" data-align="end" data-nowrap="">"Encounters"</th>
                                                </tr>
                                            }
                                        >
                                            {rows}
                                        </Table>
                                        {(previous.is_some() || next.is_some()).then(|| view! {
                                            <div class="ak-cluster">
                                                {previous.map(|prev_offset| view! {
                                                    <Button
                                                        variant=ButtonVariant::Secondary
                                                        size=ButtonSize::Small
                                                        on_press=Callback::new(move |_| offset.set(prev_offset))
                                                    >
                                                        "Previous"
                                                    </Button>
                                                })}
                                                {next.map(|next_offset| view! {
                                                    <Button
                                                        variant=ButtonVariant::Secondary
                                                        size=ButtonSize::Small
                                                        on_press=Callback::new(move |_| offset.set(next_offset))
                                                    >
                                                        "Next"
                                                    </Button>
                                                })}
                                            </div>
                                        })}
                                    </div>
                                }.into_any()
                            }
                        }
                    })}}
                </Suspense>
            </div>
        </Section>
    }
}
