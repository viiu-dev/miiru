use aikyatchi::{
    Badge, Button, ButtonSize, ButtonVariant, ChartAxis, ChartOptions, ChartPoint, ColumnChart, ColumnEntry, Counter,
    CounterOptions, EmptyState, Field, LineChart, Link, LoadingSpinner, Notice,
    PickerItem, PieChart, PieOptions, PieSlice, ProgressBar, ProgressOptions, Section, SegmentedPicker, Tone,
};
use chrono::NaiveDate;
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
    use_grammar_stats: Signal<bool>,
    include_grammar_in_forecasts: Signal<bool>,
    on_toggle_forecast_grammar: Callback<bool>,
    on_configure: Callback<()>,
) -> impl IntoView {
    let study_sync = expect_context::<crate::pages::study::StudySync>();
    let active_tab = RwSignal::new(StatsTab::Overview);
    let metric = RwSignal::new(if shinchoku_preset.get_untracked() == "tenset" {
        Metric::Vocabulary
    } else {
        Metric::Immersion
    });
    let days = RwSignal::new(7_i32);
    let revision = RwSignal::new(0_u64);
    let stats_state = RwSignal::new(None::<Result<Statistics, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(0_u64);
    let refreshing = RwSignal::new(false);

    Effect::new(move |_| {
        let rev = revision.get();
        let is_configured = configured.get();
        let preset = shinchoku_preset.get();
        let _use_grammar = use_grammar_stats.get();
        let _gv = study_sync.grammar_version.get();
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

            <Show
                when=move || configured.get()
                fallback=move || view! {
                    <div class="ak-stack">
                        <Show when=move || use_grammar_stats.get()>
                            <GrammarProgressSection revision=revision />
                        </Show>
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
                    </div>
                }
            >
                <div data-ak-motion=move || active_tab.get().key() class="ak-stack">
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
                                <Show when=move || use_grammar_stats.get()>
                                    <GrammarProgressSection revision=revision />
                                </Show>
                                <LearningWrapped revision=revision />
                            </div>
                        }.into_any(),
                        StatsTab::Forecasts => view! {
                            <ForecastsPanel
                                revision=revision
                                use_grammar_stats=use_grammar_stats
                                include_grammar_pref=include_grammar_in_forecasts
                                on_toggle_grammar=on_toggle_forecast_grammar
                            />
                        }.into_any(),
                        StatsTab::WatchMining => view! {
                            <div class="miiru-watch-mining">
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
    let fallback_metric = if is_tenset { Metric::Vocabulary } else { Metric::Immersion };
    let through = stats.date.parse::<NaiveDate>().ok();
    let study_days = overview_defs.iter().filter_map(|&(key, label, ..)| {
        let through = through?;
        let history = stats.histories.get(key).or_else(|| (key == fallback_metric.key()).then_some(&stats.history))?;
        let days = history.windows(2).filter(|pair| {
            pair[1].date.parse::<NaiveDate>().is_ok_and(|date| {
                (0..30).contains(&(through - date).num_days())
            }) && daily_change(&pair[0], &pair[1]).is_some_and(|delta| delta > 0.0)
        }).count();
        (days > 0).then(|| PieSlice::new(key, label, days as f64))
    }).collect::<Vec<_>>();
    let histories = StoredValue::new((stats.histories, stats.history));
    let columns = RwSignal::new(true);
    let history = Signal::derive(move || {
        let metric = metric.get();
        let window = days.get().max(1) as usize;
        let daily = columns.get();
        histories.with_value(|(by_metric, fallback)| {
            let full = by_metric.get(metric.key()).map(Vec::as_slice).unwrap_or_else(|| {
                if metric == fallback_metric { fallback } else { &[] }
            });
            let first = full.len().saturating_sub(window);
            let index = if daily {
                first
            } else {
                first + trim_leading_zeros(&full[first..])
            };
            let has_previous = daily && index > 0;
            (full[index - usize::from(has_previous)..].to_vec(), has_previous)
        })
    });
    let history_points = Signal::derive(move || {
        let daily = columns.get();
        history.with(|(points, has_previous)| {
            points
                .iter()
                .enumerate()
                .skip(usize::from(*has_previous))
                .map(|(index, current)| {
                    let value = if daily {
                        index.checked_sub(1)
                            .and_then(|previous| daily_change(&points[previous], current))
                    } else {
                        current.value
                    };
                    let mut point = ChartPoint::new(current.date.clone(), current.date.clone(), value);
                    point.axis_label = Some(current.date.get(5..).unwrap_or(&current.date).to_string());
                    point
                })
                .collect()
        })
    });
    let chart_options = Signal::derive(move || metric_chart_options(metric.get(), columns.get()));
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
                        {overview_defs.iter().copied().map(|(key, label, hint, default_target, default_weight)| {
                            let entry = progress_metrics.get(key);
                            let current = entry.map_or(0.0, |m| m.current);
                            let target = f64::from(entry.map_or(default_target, |m| m.target));
                            let weight = entry.map_or(default_weight, |m| m.weight);
                            let display_hint = if !is_tenset {
                                match key {
                                    "immersion" => format!("Watch + listen + read · {weight}%"),
                                    "output" => format!("Speak + write · {weight}%"),
                                    _ => format!("{weight}% weight"),
                                }
                            } else {
                                hint.to_string()
                            };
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
                                    <span class="miiru-muted-note">{display_hint}</span>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                </div>
            </Section>

            {(stats.pending > 0).then(|| view! {
                <Notice tone=Tone::Info>
                    {format!("{} watch interval(s) queued to sync with Shinchoku.", stats.pending)}
                </Notice>
            })}

            <Section title="Metric history">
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
                    <SegmentedPicker
                        name="stats-chart"
                        label="Chart view"
                        size=ButtonSize::Small
                        items=vec![PickerItem::new("trend", "Trend"), PickerItem::new("changes", "Daily change")]
                        selected=Signal::derive(move || if columns.get() { "changes" } else { "trend" }.to_string())
                        on_change=Callback::new(move |value: String| columns.set(value == "changes"))
                    />
                    {move || {
                        let active = metric.get();
                        history.with(|(points, has_previous)| {
                            let points = &points[usize::from(*has_previous)..];
                            let values = points.iter().filter_map(|point| point.value.filter(|v| v.is_finite()));
                            let latest = values.clone().next_back()?;
                            let peak = values.fold(latest, f64::max);
                            Some(view! {
                                <div class="miiru-chart-summary">
                                    <div><span>"Latest total"</span><strong>{active.display(latest)}</strong></div>
                                    <div><span>"Peak in range"</span><strong>{active.display(peak)}</strong></div>
                                </div>
                            })
                        })
                    }}
                    <Show when=move || columns.get()
                        fallback=move || view! { <LineChart label="Metric trend" points=history_points options=chart_options /> }>
                        <ColumnChart label="Daily metric change" points=history_points options=chart_options />
                    </Show>
                </div>
            </Section>

            <Section title="Study activity by category"
                description="Last 30 days · Each day counts once per category whose recorded total increased.">
                <PieChart label="Active study days by category" slices=study_days
                    options=PieOptions {
                        hole: 0.65, size: "14rem".into(), unit: " days".into(),
                        precision: 0, empty_message: "No recorded increases in the last 30 days".into(),
                        ..Default::default()
                    }
                />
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
    let longest = videos.iter().map(|video| video.counts.active_ms).max().unwrap_or(0).max(1);
    view! {
        <Section title="Top videos" description="Last 30 days · UTC">
            {if videos.is_empty() {
                view! { <p>"No watch activity in this period."</p> }.into_any()
            } else {
                view! {
                    <ol class="miiru-watch-ranking">
                        {videos.into_iter().map(|video| view! {
                            <li>
                                <div><strong>{video.title}</strong><b>{duration(video.counts.active_ms)}</b></div>
                                <progress aria-hidden="true" max=longest value=video.counts.active_ms />
                                <small>{format!("{} pauses · {} mined", video.counts.pause_count, video.counts.terms_mined)}</small>
                            </li>
                        }).collect_view()}
                    </ol>
                }.into_any()
            }}
        </Section>
    }
}

fn trim_leading_zeros(points: &[MetricPoint]) -> usize {
    points
        .iter()
        .position(|p| p.value.is_some_and(|v| v.is_finite() && v > 0.0))
        .map(|idx| {
            if idx > 0 && idx + 1 == points.len() {
                idx - 1
            } else {
                idx
            }
        })
        .unwrap_or(0)
}

fn daily_change(previous: &MetricPoint, current: &MetricPoint) -> Option<f64> {
    let prior_date = previous.date.parse::<NaiveDate>().ok()?;
    let date = current.date.parse::<NaiveDate>().ok()?;
    let delta = current.value? - previous.value?;
    (prior_date.succ_opt() == Some(date) && delta.is_finite()).then_some(delta)
}

fn metric_chart_options(metric: Metric, columns: bool) -> ChartOptions {
    let (unit, precision) = match metric {
        Metric::Immersion | Metric::Output => (" h", 2),
        Metric::Vocabulary | Metric::Kanji => ("", 0),
        Metric::Grammar => (if columns { " pp" } else { "%" }, 1),
    };
    ChartOptions {
        x_axis: ChartAxis {
            title: None,
            ticks: 6,
        },
        minimum: (!columns).then_some(0.0),
        maximum: (!columns && metric == Metric::Grammar).then_some(100.0),
        format_value: (!columns).then(|| metric.formatter()),
        unit: unit.into(),
        precision,
        height: 240,
        show_zero_line: columns,
        negative_color: Some("var(--ak-danger)".into()),
        column_opacity: 0.88,
        column_width: 0.78,
        column_radius: 5.0,
        column_entry: ColumnEntry::Staggered,
        entry_ms: if columns { 720 } else { 460 },
        empty_message: if columns {
            "No consecutive daily values in this range".into()
        } else {
            "No chart history in this range".into()
        },
        ..Default::default()
    }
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


    view! {
        <Section
            title="Mined words"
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
                            prop:value=move || input.get()
                            on:input=move |ev| input.set(event_target_value(&ev))
                        />
                    </Field>
                    <div class="miiru-form-actions">
                        <Button kind=aikyatchi::ButtonType::Submit variant=ButtonVariant::Primary>
                            "Search"
                        </Button>
                    </div>
                </form>
                <details class="miiru-mining-sync">
                    <summary>"Sync with Anki"</summary>
                    <p>"Open Anki before syncing."</p>
                    <div class="ak-cluster">
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=Signal::derive(move || busy.get())
                            on_press=Callback::new(move |_| sync("history"))
                        >
                            "Mining history"
                        </Button>
                        <Button
                            variant=ButtonVariant::Secondary
                            disabled=Signal::derive(move || busy.get())
                            on_press=Callback::new(move |_| sync("retention"))
                        >
                            "Retention"
                        </Button>
                    </div>
                </details>

                {move || status.get().map(|(ok, message)| {
                    let tone = if ok { Tone::Success } else { Tone::Danger };
                    view! { <Notice tone=tone announce=true>{message}</Notice> }
                })}

                {move || {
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
                                    <li>
                                        <div><strong lang="ja">{event.term}</strong><time>{date}</time></div>
                                        {event.metadata.sentence.map(|s| view! { <p lang="ja">{s}</p> })}
                                        <footer>
                                            {match source {
                                                Some(url) => view! { <Link href=url>{title.unwrap_or_else(|| "Source".into())}</Link> }.into_any(),
                                                None => title.into_any(),
                                            }}
                                            <small>{format!("{} later encounters in {} titles", event.later_encounters, event.later_titles)}</small>
                                        </footer>
                                    </li>
                                }
                            }).collect_view();

                            view! {
                                <div class="ak-stack">
                                    <ul class="miiru-mined-terms">{rows}</ul>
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

#[component]
fn GrammarProgressSection(revision: RwSignal<u64>) -> impl IntoView {
    let study_sync = expect_context::<crate::pages::study::StudySync>();
    let summary = RwSignal::new(None::<miiru_shared::grammar::GrammarProgressSummary>);

    Effect::new(move |_| {
        let _rev = revision.get();
        let _gv = study_sync.grammar_version.get();
        leptos::task::spawn_local(async move {
            if let Ok(data) = api::fetch_grammar_progress().await {
                let _ = summary.try_set(Some(data));
            }
        });
    });

    view! {
        <Show when=move || summary.with(Option::is_some)>
            {move || summary.get().map(|data| {
                let total_pct = data.known_percentage;
                let yokubi_pct = if data.chapters_total > 0 {
                    f64::from(data.chapters_done) * 100.0 / f64::from(data.chapters_total)
                } else {
                    0.0
                };
                view! {
                    <Section title="Grammar progress">
                        <div class="ak-stack grammar-stats-section">
                            <div class="miiru-section-toolbar">
                                <div class="ak-cluster">
                                    <Badge tone=Tone::Neutral>
                                        {format!("{} / {} known", data.known_points, data.total_points)}
                                    </Badge>
                                    {(data.learning_points > 0).then(|| view! {
                                        <Badge tone=Tone::Warning>
                                            {format!("{} learning", data.learning_points)}
                                        </Badge>
                                    })}
                                </div>
                                <strong class="grammar-stats-pct">
                                    {format_percentage(total_pct)}
                                </strong>
                            </div>
                            <div class="grammar-stats-rows">
                                {data.levels.into_iter().map(|lvl| {
                                    let pct = if lvl.total > 0 {
                                        f64::from(lvl.known) * 100.0 / f64::from(lvl.total)
                                    } else {
                                        0.0
                                    };
                                    let bar_opts = ProgressOptions {
                                        max: 100.0,
                                        animate: false,
                                        show_percentage: false,
                                        ..Default::default()
                                    };
                                    let label = lvl.level.as_str();
                                    view! {
                                        <div class="grammar-stats-row">
                                            <span class="grammar-stats-level">{label}</span>
                                            <div class="grammar-stats-bar">
                                                <ProgressBar
                                                    label=format!("{label} grammar")
                                                    value=Signal::derive(move || pct)
                                                    options=Signal::derive(move || bar_opts.clone())
                                                />
                                            </div>
                                            <span class="grammar-stats-count">
                                                {format!("{} / {}", lvl.known, lvl.total)}
                                            </span>
                                        </div>
                                    }
                                }).collect_view()}
                                <div class="grammar-stats-row grammar-stats-row-yokubi">
                                    <span class="grammar-stats-level">"Sakubi"</span>
                                    <div class="grammar-stats-bar">
                                        <ProgressBar
                                            label="Sakubi chapters"
                                            value=Signal::derive(move || yokubi_pct)
                                            options=Signal::derive(move || ProgressOptions {
                                                max: 100.0,
                                                animate: false,
                                                show_percentage: false,
                                                ..Default::default()
                                            })
                                        />
                                    </div>
                                    <span class="grammar-stats-count">
                                        {format!("{} / {}", data.chapters_done, data.chapters_total)}
                                    </span>
                                </div>
                            </div>
                        </div>
                    </Section>
                }
            })}
        </Show>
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
