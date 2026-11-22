use aikyatchi::{
    Badge, ButtonSize, Field, LoadingSpinner, Notice, PickerItem, Section, SegmentedPicker, Table,
    TableDensity, TableHeader, TableOptions, Tone,
};
use leptos::prelude::*;
use miiru_shared::shinchoku::{ForecastSnapshot, MetricPace};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let d = i64::from(d);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

fn parse_ymd(date: &str) -> Option<(i64, u32, u32)> {
    let mut parts = date.split('-');
    let y = parts.next()?.parse::<i64>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let d = parts.next()?.parse::<u32>().ok()?;
    Some((y, m, d))
}

fn days_until_goal(pace: MetricPace, goal: f64) -> Option<u64> {
    if !goal.is_finite() || goal <= 0.0 {
        return None;
    }
    if pace.current >= goal {
        return Some(0);
    }
    if pace.per_day <= 1e-9 || !pace.per_day.is_finite() {
        return None;
    }
    let remaining = (goal - pace.current) / pace.per_day;
    if !remaining.is_finite() || remaining < 0.0 {
        return None;
    }
    Some(remaining.ceil() as u64)
}

fn format_forecast_date(today: &str, days: Option<u64>) -> String {
    match days {
        None => "More history needed".into(),
        Some(0) => "Target reached".into(),
        Some(days) if days <= 365 * 10 => match parse_ymd(today) {
            Some((y, m, d)) => {
                let target_days = days_from_civil(y, m, d) + days as i64;
                let (ty, tm, td) = civil_from_days(target_days);
                let month = MONTHS.get((tm.saturating_sub(1)) as usize).copied().unwrap_or("");
                format!("{td:02} {month} {ty}")
            }
            None => "Date unavailable".into(),
        },
        Some(_) => "Over 10 years at this pace".into(),
    }
}

fn format_metric_value(key: &str, value: f64) -> String {
    match key {
        "immersion" | "output" => super::format_hours(value),
        "grammar" => super::format_percentage(value),
        _ => super::format_count(value),
    }
}

fn format_pace_rate(key: &str, per_day: f64) -> String {
    if per_day <= 1e-9 {
        return "—".into();
    }
    match key {
        "immersion" | "output" => format!("{} h/day", super::format_grouped_decimal(per_day, 2)),
        "grammar" => format!("{}%/day", super::format_grouped_decimal(per_day, 2)),
        _ => format!("{}/day", super::format_grouped_decimal(per_day, 1)),
    }
}

#[component]
pub(super) fn ForecastsPanel(revision: RwSignal<u64>) -> impl IntoView {
    let forecast_state = RwSignal::new(None::<Result<ForecastSnapshot, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(revision.get_untracked());
    let selected_metric = RwSignal::new("vocabulary".to_string());
    let target_input = RwSignal::new("10000".to_string());

    Effect::new(move |_| {
        let rev = revision.get();
        let force_refresh = rev != last_revision.get_untracked();
        last_revision.set(rev);
        super::spawn_cached_fetch::<ForecastSnapshot, _>(
            "/api/shinchoku/forecasts".to_string(),
            force_refresh,
            fetch_seq,
            forecast_state,
            None,
            |data| data,
        );
    });

    let metric_items = vec![
        PickerItem::new("vocabulary", "Vocabulary"),
        PickerItem::new("kanji", "Kanji"),
        PickerItem::new("immersion", "Immersion"),
        PickerItem::new("output", "Output"),
        PickerItem::new("grammar", "Grammar"),
    ];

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
            {move || {
                let table_opts = table_opts.clone();
                let metric_items = metric_items.clone();
                match forecast_state.get() {
                    None => view! {
                        <Section title="Learning forecasts">
                            <LoadingSpinner label="Calculating learning forecasts…" />
                        </Section>
                    }.into_any(),
                    Some(Err(error)) => view! {
                        <Section title="Learning forecasts">
                            <Notice tone=Tone::Danger announce=true>{error}</Notice>
                        </Section>
                    }.into_any(),
                    Some(Ok(snapshot)) => {
                        let vocab_pace = snapshot.metrics.get("vocabulary").copied().unwrap_or_default();
                        let kanji_pace = snapshot.metrics.get("kanji").copied().unwrap_or_default();
                        let today = snapshot.today.clone();
                        let milestones = [
                            ("N5", 800_u32, 100_u32),
                            ("N4", 1_500, 300),
                            ("N3", 3_750, 650),
                            ("N2", 6_000, 1_000),
                            ("N1", 10_000, 2_000),
                        ];
                        let rows = milestones.into_iter().map(|(level, words, kanji)| {
                            let days = days_until_goal(vocab_pace, f64::from(words))
                                .zip(days_until_goal(kanji_pace, f64::from(kanji)))
                                .map(|(w, k)| w.max(k));
                            let estimate = format_forecast_date(&today, days);
                            view! {
                                <tr>
                                    <th scope="row">{level}</th>
                                    <td data-align="end" data-nowrap="">{super::format_count(f64::from(words))}</td>
                                    <td data-align="end" data-nowrap="">{super::format_count(f64::from(kanji))}</td>
                                    <td data-align="end" data-nowrap="">{estimate}</td>
                                </tr>
                            }
                        }).collect_view();

                        let metrics_map = snapshot.metrics.clone();
                        let today_goal = snapshot.today.clone();

                        view! {
                            <div class="ak-stack">
                                <Section
                                    title="JLPT study milestones"
                                    description="Estimated dates when both vocabulary and kanji targets are reached based on up to 90 days of net growth."
                                >
                                    <div class="ak-stack">
                                        <div class="ak-cluster">
                                            <Badge tone=Tone::Neutral>
                                                {format!("Vocabulary: {} ({})", format_metric_value("vocabulary", vocab_pace.current), format_pace_rate("vocabulary", vocab_pace.per_day))}
                                            </Badge>
                                            <Badge tone=Tone::Neutral>
                                                {format!("Kanji: {} ({})", format_metric_value("kanji", kanji_pace.current), format_pace_rate("kanji", kanji_pace.per_day))}
                                            </Badge>
                                        </div>
                                        <Table
                                            label="JLPT milestones"
                                            options=table_opts
                                            head=|| view! {
                                                <tr>
                                                    <th scope="col">"Level"</th>
                                                    <th scope="col" data-align="end" data-nowrap="">"Word target"</th>
                                                    <th scope="col" data-align="end" data-nowrap="">"Kanji target"</th>
                                                    <th scope="col" data-align="end" data-nowrap="">"Estimated milestone"</th>
                                                </tr>
                                            }
                                        >
                                            {rows}
                                        </Table>
                                    </div>
                                </Section>

                                <Section
                                    title="Custom goal estimator"
                                    description="Pick a metric and target to estimate a completion date (needs 14+ days of positive pace)."
                                >
                                    <div class="ak-stack">
                                        <SegmentedPicker
                                            name="forecast-metric"
                                            label="Forecast metric"
                                            size=ButtonSize::Small
                                            items=metric_items
                                            selected=Signal::derive(move || selected_metric.get())
                                            on_change=Callback::new(move |value: String| {
                                                let default_target = match value.as_str() {
                                                    "kanji" => "2136",
                                                    "immersion" => "1500",
                                                    "output" => "100",
                                                    "grammar" => "100",
                                                    _ => "10000",
                                                };
                                                selected_metric.set(value);
                                                target_input.set(default_target.to_string());
                                            })
                                        />
                                        <div class="miiru-inline-form">
                                            <Field label="Target value">
                                                <input
                                                    class="ak-input"
                                                    type="number"
                                                    min="0.01"
                                                    step="any"
                                                    prop:value=move || target_input.get()
                                                    on:input=move |ev| target_input.set(event_target_value(&ev))
                                                />
                                            </Field>
                                        </div>
                                        {move || {
                                            let key = selected_metric.get();
                                            let pace = metrics_map.get(&key).copied().unwrap_or_default();
                                            let parsed = target_input.get().trim().parse::<f64>().ok();
                                            let valid = parsed.filter(|&v| {
                                                v.is_finite()
                                                    && v > 0.0
                                                    && (key != "grammar" || v <= 100.0)
                                                    && (!matches!(key.as_str(), "vocabulary" | "kanji") || (v - v.round()).abs() < 1e-9)
                                            });
                                            let estimate = match valid {
                                                Some(goal) => format_forecast_date(&today_goal, days_until_goal(pace, goal)),
                                                None => "Enter a valid positive target".into(),
                                            };
                                            view! {
                                                <div class="miiru-kpi-grid">
                                                    <div class="miiru-kpi-card">
                                                        <span class="miiru-kpi-label">"Current"</span>
                                                        <strong class="miiru-kpi-value">{format_metric_value(&key, pace.current)}</strong>
                                                    </div>
                                                    <div class="miiru-kpi-card">
                                                        <span class="miiru-kpi-label">"90-day pace"</span>
                                                        <strong class="miiru-kpi-value">{format_pace_rate(&key, pace.per_day)}</strong>
                                                    </div>
                                                    <div class="miiru-kpi-card">
                                                        <span class="miiru-kpi-label">"Estimated date"</span>
                                                        <strong class="miiru-kpi-value">{estimate}</strong>
                                                    </div>
                                                </div>
                                            }
                                        }}
                                    </div>
                                </Section>
                            </div>
                        }.into_any()
                    }
                }
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_forecast_dates_and_edge_cases() {
        let pace = MetricPace {
            current: 10.0,
            per_day: 2.0,
        };
        assert_eq!(
            format_forecast_date("2026-11-19", days_until_goal(pace, 15.0)),
            "22 Nov 2026"
        );
        assert_eq!(
            format_forecast_date("2026-11-19", days_until_goal(pace, 10.0)),
            "Target reached"
        );
        assert_eq!(
            format_forecast_date(
                "2026-11-19",
                days_until_goal(MetricPace { current: 10.0, per_day: 0.0 }, 15.0)
            ),
            "More history needed"
        );
    }
}
