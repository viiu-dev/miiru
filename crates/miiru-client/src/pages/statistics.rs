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
mod forecasts;
mod manual_entry;
mod reports;
use forecasts::ForecastsPanel;
use manual_entry::ManualEntryPanel;
use reports::{LeaderboardPanel, LearningWrapped};

pub(super) fn format_grouped_decimal(value: f64, max_dp: usize) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let formatted = format!("{value:.max_dp$}");
    let trimmed = if max_dp > 0 {
        formatted.trim_end_matches('0').trim_end_matches('.')
    } else {
        formatted.as_str()
    };
    if trimmed.is_empty() || trimmed == "-0" {
        return "0".to_string();
    }
    let (sign, unsigned) = trimmed
        .strip_prefix('-')
        .map_or(("", trimmed), |rest| ("-", rest));
    let (int_part, frac_part) = unsigned
        .split_once('.')
        .map_or((unsigned, None), |(i, f)| (i, Some(f)));
    let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3 + 4);
    grouped.push_str(sign);
    let bytes = int_part.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (bytes.len() - idx) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(b as char);
    }
    if let Some(frac) = frac_part {
        grouped.push('.');
        grouped.push_str(frac);
    }
    grouped
}

pub(super) fn format_hours(value: f64) -> String {
    format!("{} h", format_grouped_decimal(value.max(0.0), 2))
}

pub(super) fn format_percentage(value: f64) -> String {
    format!("{}%", format_grouped_decimal(value.max(0.0), 1))
}

pub(super) fn format_count(value: f64) -> String {
    format_grouped_decimal(value.max(0.0), 0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Immersion,
    Output,
    Vocabulary,
    Kanji,
    Grammar,
}

impl Metric {
    fn key(self) -> &'static str {
        match self {
            Self::Immersion => "immersion",
            Self::Output => "output",
            Self::Vocabulary => "vocabulary",
            Self::Kanji => "kanji",
            Self::Grammar => "grammar",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Immersion => "Immersion",
            Self::Output => "Output",
            Self::Vocabulary => "Vocabulary",
            Self::Kanji => "Kanji",
            Self::Grammar => "Grammar",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "output" => Self::Output,
            "vocabulary" => Self::Vocabulary,
            "kanji" => Self::Kanji,
            "grammar" => Self::Grammar,
            _ => Self::Immersion,
        }
    }

    fn display(self, value: f64) -> String {
        match self {
            Self::Immersion | Self::Output => format_hours(value),
            Self::Vocabulary | Self::Kanji => format_count(value),
            Self::Grammar => format_percentage(value),
        }
    }

    fn formatter(self) -> fn(f64) -> String {
        match self {
            Self::Immersion | Self::Output => format_hours,
            Self::Vocabulary | Self::Kanji => format_count,
            Self::Grammar => format_percentage,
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

pub(super) fn append_query_flag(base: &str, flag: &str) -> String {
    if base.contains('?') {
        format!("{base}&{flag}=1")
    } else {
        format!("{base}?{flag}=1")
    }
}

pub(super) fn spawn_cached_fetch<T, R>(
    base_url: String,
    force_refresh: bool,
    fetch_seq: RwSignal<u64>,
    target: RwSignal<Option<Result<R, String>>>,
    refreshing: Option<RwSignal<bool>>,
    map: impl Fn(T) -> R + 'static,
) where
    T: serde::de::DeserializeOwned + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    let seq = fetch_seq.get_untracked().wrapping_add(1);
    fetch_seq.set(seq);
    if let Some(flag) = refreshing {
        flag.set(force_refresh);
    }
    let request_url = if force_refresh {
        append_query_flag(&base_url, "refresh")
    } else {
        base_url.clone()
    };
    leptos::task::spawn_local(async move {
        let res = api::get_json_cached::<T>(&request_url).await;
        if fetch_seq.try_get_untracked() != Some(seq) {
            return;
        }
        match res {
            Ok((value, is_stale)) => {
                let _ = target.try_set(Some(Ok(map(value))));
                if let Some(flag) = refreshing {
                    let _ = flag.try_set(false);
                }
                if !force_refresh && is_stale {
                    let wait_url = append_query_flag(&base_url, "wait_refresh");
                    if let Ok((fresh, _)) = api::get_json_cached::<T>(&wait_url).await
                        && fetch_seq.try_get_untracked() == Some(seq)
                    {
                        let _ = target.try_set(Some(Ok(map(fresh))));
                    }
                }
            }
            Err(err) => {
                let _ = target.try_set(Some(Err(err)));
                if let Some(flag) = refreshing {
                    let _ = flag.try_set(false);
                }
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatsTab {
    Overview,
    Forecasts,
    WatchMining,
    LogEntry,
}

impl StatsTab {
    fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Forecasts => "forecasts",
            Self::WatchMining => "watch_mining",
            Self::LogEntry => "log_entry",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "forecasts" => Self::Forecasts,
            "watch_mining" => Self::WatchMining,
            "log_entry" => Self::LogEntry,
            _ => Self::Overview,
        }
    }
}

#[component]
pub fn StatisticsPage(
    configured: Signal<bool>,
    shinchoku_url: Signal<String>,
    shinchoku_preset: Signal<String>,
    on_configure: Callback<()>,
) -> impl IntoView {
    let active_tab = RwSignal::new(StatsTab::Overview);
    let metric = RwSignal::new(if shinchoku_preset.get_untracked() == "tenset" {
        Metric::Vocabulary
    } else {
        Metric::Immersion
    });
    let days = RwSignal::new(30_i32);
    let revision = RwSignal::new(0_u64);
    let stats_state = RwSignal::new(None::<Result<Statistics, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(0_u64);
    let refreshing = RwSignal::new(false);

    Effect::new(move |_| {
        let rev = revision.get();
        let is_configured = configured.get();
        let preset = shinchoku_preset.get();
        let force_refresh = rev != last_revision.get_untracked();
        last_revision.set(rev);

        if preset == "tenset" {
            if matches!(metric.get_untracked(), Metric::Immersion | Metric::Output) {
                metric.set(Metric::Vocabulary);
            }
        } else if metric.get_untracked() == Metric::Kanji {
            metric.set(Metric::Immersion);
        }

        if !is_configured {
            let next = fetch_seq.get_untracked().wrapping_add(1);
            fetch_seq.set(next);
            stats_state.set(None);
            refreshing.set(false);
            return;
        }

        spawn_cached_fetch::<Statistics, _>(
            "/api/shinchoku/statistics?days=365".to_string(),
            force_refresh,
            fetch_seq,
            stats_state,
            Some(refreshing),
            |stats| stats,
        );
    });

    let tab_items = vec![
        PickerItem::new("overview", "Overview"),
        PickerItem::new("forecasts", "Forecasts"),
        PickerItem::new("watch_mining", "Watch & Mining"),
        PickerItem::new("log_entry", "Log Entry"),
    ];

    view! {
        <div class="miiru-page ak-stack">
            <Section
                title="Shinchoku Statistics"
                description="Live watch telemetry, Japanese progression, forecasts, and manual logging."
            >
                <Show when=move || configured.get()>
                    <div class="miiru-section-toolbar">
                        <SegmentedPicker
                            name="stats-tab"
                            label="Statistics sections"
                            size=ButtonSize::Small
                            items=tab_items.clone()
                            selected=Signal::derive(move || active_tab.get().key().to_string())
                            on_change=Callback::new(move |value: String| {
                                active_tab.set(StatsTab::from_key(&value));
                            })
                        />
                        <Button
                            variant=ButtonVariant::Secondary
                            size=ButtonSize::Small
                            icon=statistics_refresh_icon
                            disabled=Signal::derive(move || refreshing.get())
                            on_press=Callback::new(move |_| revision.update(|n| *n += 1))
                        >
                            "Refresh"
                        </Button>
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
                    {move || match active_tab.get() {
                        StatsTab::Overview => view! {
                            <div class="ak-stack">
                                {move || match stats_state.get() {
                                    None => view! {
                                        <Section>
                                            <LoadingSpinner label="Loading Shinchoku statistics…" />
                                        </Section>
                                    }.into_any(),
                                    Some(Err(error)) => view! {
                                        <Section>
                                            <Notice tone=Tone::Danger announce=true>
                                                {format!("Could not load Shinchoku statistics: {error}")}
                                            </Notice>
                                        </Section>
                                    }.into_any(),
                                    Some(Ok(stats)) => view! {
                                        <OverviewDashboard stats=stats metric=metric days=days />
                                    }.into_any(),
                                }}
                                <LearningWrapped revision=revision />
                            </div>
                        }.into_any(),
                        StatsTab::Forecasts => view! {
                            <ForecastsPanel revision=revision />
                        }.into_any(),
                        StatsTab::WatchMining => view! {
                            <div class="ak-stack">
                                {move || match stats_state.get() {
                                    None => view! {
                                        <Section title="Top videos" description="Last 30 days · UTC">
                                            <LoadingSpinner label="Loading top videos…" />
                                        </Section>
                                    }.into_any(),
                                    Some(Err(error)) => view! {
                                        <Section title="Top videos" description="Last 30 days · UTC">
                                            <Notice tone=Tone::Danger announce=true>{error}</Notice>
                                        </Section>
                                    }.into_any(),
                                    Some(Ok(stats)) => view! {
                                        <TopVideosSection videos=stats.top_videos />
                                    }.into_any(),
                                }}
                                <MinedWords revision=revision />
                                <LeaderboardPanel revision=revision shinchoku_url=shinchoku_url />
                            </div>
                        }.into_any(),
                        StatsTab::LogEntry => view! {
                            <ManualEntryPanel revision=revision />
                        }.into_any(),
                    }}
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
fn OverviewDashboard(
    stats: Statistics,
    metric: RwSignal<Metric>,
    days: RwSignal<i32>,
) -> impl IntoView {
    const VIISET_OVERVIEW: &[(&str, &str, &str, u32, u8)] = &[
        ("immersion", "Immersion", "Watch + listen + read · 40%", 1500, 40),
        ("output", "Output", "Speak + write · 10%", 100, 10),
        ("vocabulary", "Vocabulary", "45% weight", 10000, 45),
        ("grammar", "Grammar", "5% weight", 100, 5),
    ];
    const TENSET_OVERVIEW: &[(&str, &str, &str, u32, u8)] = &[
        ("vocabulary", "Vocabulary", "82% weight", 15000, 82),
        ("kanji", "Kanji", "11% weight", 2136, 11),
        ("grammar", "Grammar", "7% weight", 100, 7),
    ];
    let is_tenset = stats.progress.preset.eq_ignore_ascii_case("tenset");
    let overview_defs = if is_tenset {
        TENSET_OVERVIEW
    } else {
        VIISET_OVERVIEW
    };
    let progress_pct = (stats.progress.percentage.clamp(0.0, 100.0) * 100.0).round() / 100.0;
    let progress_metrics = stats.progress.metrics;
    let progress_opts = ProgressOptions {
        max: 100.0,
        animate: true,
        show_percentage: false,
        ..Default::default()
    };
    let pct_counter_opts = CounterOptions {
        decimals: 2,
        suffix: "%".into(),
        ..Default::default()
    };
    let histories = stats.histories;
    let fallback_history = stats.history;
    let metric_items = if is_tenset {
        vec![
            PickerItem::new("vocabulary", "Vocabulary"),
            PickerItem::new("kanji", "Kanji"),
            PickerItem::new("grammar", "Grammar"),
        ]
    } else {
        vec![
            PickerItem::new("immersion", "Immersion"),
            PickerItem::new("output", "Output"),
            PickerItem::new("vocabulary", "Vocabulary"),
            PickerItem::new("grammar", "Grammar"),
        ]
    };
    let window_items = vec![
        PickerItem::new("7", "7 days"),
        PickerItem::new("30", "30 days"),
        PickerItem::new("90", "90 days"),
        PickerItem::new("365", "365 days"),
    ];

    view! {
        <div class="ak-stack">
            {(stats.pending > 0).then(|| view! {
                <Notice tone=Tone::Info>
                    {format!("{} watch interval(s) queued to sync with Shinchoku.", stats.pending)}
                </Notice>
            })}

            <Section
                title="Japanese learning progress"
                description="Weighted stage progression across your study goals."
            >
                <div class="ak-stack">
                    <div class="miiru-section-toolbar">
                        <div class="ak-cluster">
                            <Badge tone=Tone::Info>
                                {format!("Stage {} · {}", stats.progress.stage.stage, stats.progress.stage.title)}
                            </Badge>
                            <Badge tone=Tone::Neutral>{stats.progress.preset}</Badge>
                        </div>
                        <strong class="miiru-kpi-value">
                            <Counter value=progress_pct options=pct_counter_opts />
                        </strong>
                    </div>
                    <ProgressBar
                        label="Stage completion"
                        value=Signal::derive(move || progress_pct)
                        options=Signal::derive(move || progress_opts)
                    />
                    <div class="miiru-kpi-grid">
                        {overview_defs.iter().copied().map(|(key, label, hint, default_target, _weight)| {
                            let entry = progress_metrics.get(key);
                            let current = entry.map_or(0.0, |m| m.current);
                            let target = f64::from(entry.map_or(default_target, |m| m.target));
                            let value_text = match key {
                                "immersion" | "output" => {
                                    format!("{} / {}", format_hours(current), format_hours(target))
                                }
                                "grammar" => {
                                    format!("{} / {}", format_percentage(current), format_percentage(target))
                                }
                                _ => format!("{} / {}", format_count(current), format_count(target)),
                            };
                            view! {
                                <div class="miiru-kpi-card">
                                    <span class="miiru-kpi-label">{label}</span>
                                    <strong class="miiru-kpi-value" style="font-size: 1.05rem;">{value_text}</strong>
                                    <span class="miiru-muted-note">{hint}</span>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                </div>
            </Section>

            <Section
                title="Metric history"
                description="Daily progression across the selected metric and time range."
            >
                <div class="ak-stack">
                    <div class="miiru-section-toolbar">
                        <SegmentedPicker
                            name="stats-metric"
                            label="Chart metric"
                            size=ButtonSize::Small
                            items=metric_items
                            selected=Signal::derive(move || metric.get().key().to_string())
                            on_change=Callback::new(move |value: String| {
                                metric.set(Metric::from_key(&value));
                            })
                        />
                        <SegmentedPicker
                            name="stats-days"
                            label="Window"
                            size=ButtonSize::Small
                            items=window_items
                            selected=Signal::derive(move || days.get().to_string())
                            on_change=Callback::new(move |value: String| {
                                if let Ok(parsed) = value.parse::<i32>() {
                                    days.set(parsed);
                                }
                            })
                        />
                    </div>
                    {move || {
                        let active = metric.get();
                        let window = days.get().max(1) as usize;
                        let all_points = histories
                            .get(active.key())
                            .cloned()
                            .unwrap_or_else(|| fallback_history.clone());
                        let points = if all_points.len() > window {
                            all_points[all_points.len() - window..].to_vec()
                        } else {
                            all_points
                        };
                        view! { <MetricHistory points=points metric=active /> }
                    }}
                </div>
            </Section>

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
        </div>
    }
}

#[component]
fn TopVideosSection(videos: Vec<miiru_shared::shinchoku::VideoActivity>) -> impl IntoView {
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
            title="Top videos"
            description="Last 30 days · UTC"
        >
            {if videos.is_empty() {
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
                        {videos.into_iter().map(|video| view! {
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
    }
}

fn trim_leading_zeros(points: Vec<MetricPoint>) -> Vec<MetricPoint> {
    let start = points
        .iter()
        .position(|p| p.value.is_some_and(|v| v.is_finite() && v > 0.0))
        .map(|idx| {
            if idx > 0 && idx + 1 == points.len() {
                idx - 1
            } else {
                idx
            }
        })
        .unwrap_or(0);
    points.into_iter().skip(start).collect()
}

#[component]
fn MetricHistory(points: Vec<MetricPoint>, metric: Metric) -> impl IntoView {
    let points = trim_leading_zeros(points);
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
        Metric::Immersion | Metric::Output => " h",
        Metric::Vocabulary | Metric::Kanji => "",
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
            Metric::Immersion | Metric::Output => 2,
        },
        format_value: Some(metric.formatter()),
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
fn MinedWords(revision: RwSignal<u64>) -> impl IntoView {
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let offset = RwSignal::new(0_u64);
    let local_refresh = RwSignal::new(0_u64);
    let busy = RwSignal::new(false);
    let status = RwSignal::new(None::<(bool, String)>);
    let events_state = RwSignal::new(None::<Result<MiningPage, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(revision.get_untracked());

    Effect::new(move |_| {
        let rev = revision.get();
        local_refresh.track();
        let force_refresh = rev != last_revision.get_untracked();
        last_revision.set(rev);
        let url = format!(
            "/api/shinchoku/mined?q={}&offset={}",
            urlencoding::encode(&search.get()),
            offset.get()
        );
        spawn_cached_fetch::<MiningPage, _>(url, force_refresh, fetch_seq, events_state, None, |page| page);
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
                        local_refresh.update(|n| *n += 1);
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

                {move || {
                    let table_opts = table_opts.clone();
                    match events_state.get() {
                        None => view! { <LoadingSpinner label="Loading mined words…" /> }.into_any(),
                        Some(Err(error)) => view! {
                            <Notice tone=Tone::Danger announce=true>{error}</Notice>
                        }.into_any(),
                        Some(Ok(page)) => {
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
                }}
            </div>
        </Section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_hours_percentages_and_counts_without_six_decimal_floats() {
        assert_eq!(format_hours(0.0), "0 h");
        assert_eq!(format_hours(0.000278), "0 h");
        assert_eq!(format_hours(0.401234), "0.4 h");
        assert_eq!(format_hours(12.345678), "12.35 h");
        assert_eq!(format_hours(1500.0), "1,500 h");
        assert_eq!(format_percentage(42.0), "42%");
        assert_eq!(format_percentage(42.54), "42.5%");
        assert_eq!(format_count(10000.0), "10,000");
    }
}
