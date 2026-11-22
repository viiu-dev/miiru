use aikyatchi::{
    Badge, ButtonSize, Counter, EmptyState, Link, LoadingSpinner, Notice, PickerItem, Section,
    SegmentedPicker, Table, TableDensity, TableHeader, TableOptions, Tone,
};
use leptos::prelude::*;
use miiru_shared::shinchoku::{Leaderboard, LearningRecap};

fn display_amount(amount: f64, unit: &str) -> String {
    match unit {
        "hours" => super::format_hours(amount),
        "percentage" => super::format_percentage(amount),
        _ => super::format_count(amount),
    }
}

#[component]
pub(super) fn LearningWrapped(revision: RwSignal<u64>) -> impl IntoView {
    let period = RwSignal::new("month".to_string());
    let recap_state = RwSignal::new(None::<Result<LearningRecap, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(revision.get_untracked());

    Effect::new(move |_| {
        let rev = revision.get();
        let force_refresh = rev != last_revision.get_untracked();
        last_revision.set(rev);
        let url = format!("/api/shinchoku/reports/recap?period={}", period.get());
        super::spawn_cached_fetch::<LearningRecap, _>(
            url,
            force_refresh,
            fetch_seq,
            recap_state,
            None,
            |data| data,
        );
    });

    let period_items = vec![
        PickerItem::new("day", "Today"),
        PickerItem::new("week", "This week"),
        PickerItem::new("month", "This month"),
        PickerItem::new("year", "This year"),
    ];

    view! {
        <Section
            title="Learning recap"
            description="Highlights synced across your Shinchoku study activity."
        >
            <div class="miiru-section-toolbar">
                <SegmentedPicker
                    name="recap-period"
                    label="Recap period"
                    size=ButtonSize::Small
                    items=period_items
                    selected=Signal::derive(move || period.get())
                    on_change=Callback::new(move |value: String| period.set(value))
                />
            </div>

            {move || match recap_state.get() {
                None => view! { <LoadingSpinner label="Loading your recap…" /> }.into_any(),
                Some(Err(error)) => view! {
                    <Notice tone=Tone::Danger announce=true>{error}</Notice>
                }.into_any(),
                Some(Ok(data)) => view! { <Wrapped data=data /> }.into_any(),
            }}
        </Section>
    }
}

#[component]
fn Wrapped(data: LearningRecap) -> impl IntoView {
    let total_minutes = data.active_ms / 60_000;
    let empty = data.mined == 0
        && data.completed == 0
        && data.active_ms == 0
        && data.top_title.is_none()
        && data.metrics.is_empty();
    if empty {
        return view! {
            <EmptyState
                title="No activity recorded for this period yet"
                description="Watch an episode or mine vocabulary while Shinchoku sync is enabled."
            />
        }
        .into_any();
    }

    let range_text = format!("{} to {} · UTC", data.since, data.through);

    view! {
        <div class="ak-stack">
            <div class="ak-cluster">
                <Badge tone=Tone::Neutral>{range_text}</Badge>
                {data.top_title.map(|title| view! {
                    <Badge tone=Tone::Info>{format!("Top title: {title}")}</Badge>
                })}
            </div>

            <div class="miiru-kpi-grid">
                <div class="miiru-kpi-card">
                    <span class="miiru-kpi-label">"Mined"</span>
                    <strong class="miiru-kpi-value">
                        <Counter value=data.mined as f64 />
                    </strong>
                </div>
                <div class="miiru-kpi-card">
                    <span class="miiru-kpi-label">"Episodes completed"</span>
                    <strong class="miiru-kpi-value">
                        <Counter value=data.completed as f64 />
                    </strong>
                </div>
                <div class="miiru-kpi-card">
                    <span class="miiru-kpi-label">"Active watch time"</span>
                    <strong class="miiru-kpi-value">
                        {format!("{}h {}m", total_minutes / 60, total_minutes % 60)}
                    </strong>
                </div>
                {data.metrics.into_iter().map(|metric| view! {
                    <div class="miiru-kpi-card">
                        <span class="miiru-kpi-label">{metric.label}</span>
                        <strong class="miiru-kpi-value">
                            {display_amount(metric.amount, &metric.unit)}
                        </strong>
                    </div>
                }).collect_view()}
            </div>
        </div>
    }
    .into_any()
}

fn leaderboard_href(base: &str) -> Option<String> {
    let trimmed = base.trim().trim_end_matches('/');
    (!trimmed.is_empty()).then(|| format!("{trimmed}/leaderboard"))
}

#[component]
pub(super) fn LeaderboardPanel(
    revision: RwSignal<u64>,
    shinchoku_url: Signal<String>,
) -> impl IntoView {
    let period = RwSignal::new("month".to_string());
    let metric = RwSignal::new("mined_words".to_string());
    let board_state = RwSignal::new(None::<Result<Leaderboard, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(revision.get_untracked());

    Effect::new(move |_| {
        let rev = revision.get();
        let force_refresh = rev != last_revision.get_untracked();
        last_revision.set(rev);
        let selected_metric = metric.get();
        let effective_metric = if selected_metric.trim().is_empty() {
            "mined_words"
        } else {
            selected_metric.as_str()
        };
        let url = format!(
            "/api/shinchoku/reports/leaderboard?period={}&metric={}",
            period.get(),
            urlencoding::encode(effective_metric)
        );
        super::spawn_cached_fetch::<Leaderboard, _>(
            url,
            force_refresh,
            fetch_seq,
            board_state,
            None,
            |board| board,
        );
    });

    let period_items = vec![
        PickerItem::new("day", "Daily"),
        PickerItem::new("month", "Monthly"),
        PickerItem::new("year", "Yearly"),
    ];

    let table_options = TableOptions {
        header: TableHeader::Tinted,
        density: TableDensity::Compact,
        striped: true,
        hover_rows: true,
        framed: true,
        ..Default::default()
    };

    view! {
        <Section
            title="Leaderboard"
            description="Optional community rankings managed on your Shinchoku account."
        >
            <div class="miiru-section-toolbar">
                <SegmentedPicker
                    name="leaderboard-period"
                    label="Leaderboard period"
                    size=ButtonSize::Small
                    items=period_items
                    selected=Signal::derive(move || period.get())
                    on_change=Callback::new(move |value: String| period.set(value))
                />
                {move || leaderboard_href(&shinchoku_url.get()).map(|href| view! {
                    <Link href=href>"Open Shinchoku Leaderboard"</Link>
                })}
            </div>

            {move || {
                let table_options = table_options.clone();
                match board_state.get() {
                    None => view! { <LoadingSpinner label="Loading rankings…" /> }.into_any(),
                    Some(Err(error)) => view! {
                        <Notice tone=Tone::Danger announce=true>{error}</Notice>
                    }.into_any(),
                    Some(Ok(board)) => {
                        if board.unavailable_reason.is_some() || (board.rows.is_empty() && board.metrics.is_empty()) {
                            return view! {
                                <EmptyState
                                    title="No rankings available"
                                    description="No learners have opted in yet. Opt in on Shinchoku to join."
                                />
                            }.into_any();
                        }
                        let unit = board.metrics.iter()
                            .find(|item| item.key == board.metric)
                            .map(|item| item.unit.clone())
                            .unwrap_or_default();
                        let active_metric = board.metric.clone();
                        let metric_items: Vec<PickerItem> = board.metrics.into_iter()
                            .map(|item| PickerItem::new(
                                item.key,
                                format!("{} ({})", item.label, item.unit),
                            ))
                            .collect();
                        let empty = board.rows.is_empty();
                        let rows = board.rows;

                        view! {
                            <div class="ak-stack">
                                {(!board.participating).then(|| view! {
                                    <Notice tone=Tone::Info>
                                        "Participation is off by default — opt in on Shinchoku to appear in rankings."
                                    </Notice>
                                })}
                                {(!metric_items.is_empty()).then(|| view! {
                                    <SegmentedPicker
                                        name="leaderboard-metric"
                                        label="Ranking metric"
                                        size=ButtonSize::Small
                                        items=metric_items
                                        selected=Signal::derive(move || {
                                            let current = metric.get();
                                            if current.is_empty() { active_metric.clone() } else { current }
                                        })
                                        on_change=Callback::new(move |value: String| metric.set(value))
                                    />
                                })}
                                <div class="ak-cluster">
                                    <Badge tone=Tone::Neutral>
                                        {format!("{} to {} · UTC", board.since, board.through)}
                                    </Badge>
                                </div>
                                {if empty {
                                    view! {
                                        <EmptyState
                                            title="No entries yet"
                                            description="No shared activity for this period and metric."
                                        />
                                    }.into_any()
                                } else {
                                    view! {
                                        <Table
                                            label="Community leaderboard"
                                            options=table_options.clone()
                                            head=|| view! {
                                                <tr>
                                                    <th scope="col" data-nowrap="">"Rank"</th>
                                                    <th scope="col">"Learner"</th>
                                                    <th scope="col" data-align="end">"Score"</th>
                                                </tr>
                                            }
                                        >
                                            {rows.into_iter().map(|row| view! {
                                                <tr>
                                                    <td data-nowrap="">{format!("#{}", row.place)}</td>
                                                    <th scope="row">{row.name}</th>
                                                    <td data-align="end">{display_amount(row.amount, &unit)}</td>
                                                </tr>
                                            }).collect_view()}
                                        </Table>
                                    }.into_any()
                                }}
                            </div>
                        }.into_any()
                    }
                }
            }}
        </Section>
    }
}
