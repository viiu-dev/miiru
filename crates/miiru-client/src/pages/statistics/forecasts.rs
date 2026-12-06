use aikyatchi::{Field, LoadingSpinner, Notice, Section, Tone};
use leptos::prelude::*;
use miiru_shared::shinchoku::{ForecastSnapshot, MetricPace};

use aikyatchi::{
    ChartAnnotation, ChartOptions, ChartPoint, GoalProgress, LineChart, LineSeries, Reveal,
};
use chrono::{Datelike, Days, NaiveDate};

use std::collections::BTreeMap;

const METRICS: [(&str, &str); 4] = [
    ("vocabulary", "Words"),
    ("kanji", "Kanji"),
    ("immersion", "Immersion (h)"),
    ("grammar", "Grammar"),
];
const LEVELS: [(&str, [u32; 4]); 5] = [
    ("N5", [800, 100, 120, 81]),
    ("N4", [1500, 300, 225, 179]),
    ("N3", [3750, 650, 563, 280]),
    ("N2", [6000, 1000, 900, 403]),
    ("N1", [10000, 2000, 1500, 526]),
];

fn active_metric_indices(include_hours: bool, include_grammar: bool) -> Vec<usize> {
    let mut indices = vec![0, 1];
    if include_hours {
        indices.push(2);
    }
    if include_grammar {
        indices.push(3);
    }
    indices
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
        Some(days) if days <= 3650 => today
            .parse::<NaiveDate>()
            .ok()
            .and_then(|date| date.checked_add_days(Days::new(days)))
            .map(|date| date.format("%d %b %Y").to_string())
            .unwrap_or_else(|| "Date unavailable".into()),
        Some(_) => "Over 10 years at this pace".into(),
    }
}

fn joint_days(paces: &[MetricPace], targets: &[f64]) -> Option<u64> {
    paces
        .iter()
        .zip(targets)
        .try_fold(0, |latest, (&pace, &goal)| {
            days_until_goal(pace, goal).map(|days| latest.max(days))
        })
}

#[component]
pub(super) fn ForecastsPanel(
    revision: RwSignal<u64>,
    use_grammar_stats: Signal<bool>,
    include_grammar_pref: Signal<bool>,
    on_toggle_grammar: Callback<bool>,
) -> impl IntoView {
    let study_sync = expect_context::<crate::pages::study::StudySync>();
    let forecast_state = RwSignal::new(None::<Result<ForecastSnapshot, String>>);
    let fetch_seq = RwSignal::new(0_u64);
    let last_revision = RwSignal::new(revision.get_untracked());
    let goals = ["10000", "2136", "1500", "526"].map(|value| RwSignal::new(value.to_owned()));
    let word_rate = RwSignal::new(String::new());
    let immersion = RwSignal::new(false);
    let near_term = RwSignal::new(false);

    Effect::new(move |_| {
        let rev = revision.get();
        let _grammar_on = use_grammar_stats.get();
        let _gv = study_sync.grammar_version.get();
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

    view! {
        <div class="ak-stack">
            {move || {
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
                        let viiset = snapshot.preset == "viiset";
                        let snapshot = StoredValue::new(snapshot);
                        let include_hours = Signal::derive(move || viiset && immersion.get());
                        let include_grammar = Signal::derive(move || {
                            use_grammar_stats.get() && include_grammar_pref.get()
                        });
                        let plotted = Memo::new(move |_| {
                            let active = active_metric_indices(include_hours.get(), include_grammar.get());
                            snapshot.with_value(|data| {
                                projection(
                                    data,
                                    &active,
                                    &forecast_paces(data, &active),
                                    &goal_values(goals, &active),
                                    &word_rate.get(),
                                    near_term.get(),
                                )
                            })
                        });
                        let boundary = snapshot.with_value(|data| data.today.parse::<NaiveDate>().ok().map(|date| date.num_days_from_ce().to_string()));
                        view! {
                            <div class="ak-stack">
                                <Section title="JLPT study milestones" description="Estimated months for reaching both word and kanji targets, using recent and longer-term growth.">
                                    <div class="ak-cluster">
                                        {viiset.then(|| view! {
                                            <aikyatchi::Checkbox label="Include immersion hours" checked=Signal::derive(move || immersion.get())
                                                on_change=Callback::new(move |value| immersion.set(value)) />
                                        })}
                                        <aikyatchi::Checkbox
                                            label="Include grammar"
                                            checked=include_grammar
                                            disabled=Signal::derive(move || !use_grammar_stats.get())
                                            on_change=on_toggle_grammar
                                        />
                                    </div>
                                    <ol class="miiru-milestones">{LEVELS.into_iter().enumerate().map(|(i,(level,targets))| {
                                        let days = Memo::new(move |_| {
                                            let active = active_metric_indices(include_hours.get(), include_grammar.get());
                                            let lvl_targets: Vec<f64> = active.iter().map(|&idx| f64::from(targets[idx])).collect();
                                            snapshot.with_value(|data| joint_days(&forecast_paces(data, &active), &lvl_targets))
                                        });
                                        let next = move || {
                                            let active = active_metric_indices(include_hours.get(), include_grammar.get());
                                            snapshot.with_value(|data| {
                                                let paces = forecast_paces(data, &active);
                                                let prev_done = i == 0 || {
                                                    let prev_targets: Vec<f64> = active.iter().map(|&idx| f64::from(LEVELS[i - 1].1[idx])).collect();
                                                    joint_days(&paces, &prev_targets) == Some(0)
                                                };
                                                days.get() != Some(0) && prev_done
                                            })
                                        };
                                        let date = move || plotted.with(|calendar| calendar.level_estimate(level, days.get()));
                                        let display_indices = active_metric_indices(viiset, true);
                                        view! { <aikyatchi::MilestoneCard label=level upcoming=Signal::derive(next) complete=Signal::derive(move || days.get()==Some(0)) estimate=Signal::derive(date)>
                                            {snapshot.with_value(|data| display_indices.into_iter().map(|m_idx| {
                                                let pace = data.metrics.get(METRICS[m_idx].0).copied().unwrap_or_default();
                                                let target = f64::from(targets[m_idx]);
                                                let remaining = (target - pace.current).max(0.0);
                                                let reading = if remaining == 0.0 { super::format_count(target) } else { format!("{} / {}", super::format_count(pace.current), super::format_count(target)) };
                                                let row = view! { <GoalProgress label=METRICS[m_idx].1 current=pace.current target=target reading=reading
                                                    remaining=(remaining > 0.0).then(|| format!("{} left", super::format_count(remaining))) /> };
                                                if m_idx == 2 {
                                                    view! { <Reveal open=include_hours>{row}</Reveal> }.into_any()
                                                } else if m_idx == 3 {
                                                    view! { <Reveal open=include_grammar>{row}</Reveal> }.into_any()
                                                } else {
                                                    row.into_any()
                                                }
                                            }).collect_view())}
                                        </aikyatchi::MilestoneCard> }
                                    }).collect_view()}</ol>
                                </Section>
                                <aikyatchi::TrendCard title="Forecast calendar"
                                    controls=Box::new(move || view! { <aikyatchi::SegmentedPicker name="forecast-horizon" label="Calendar range"
                                        size=aikyatchi::ButtonSize::Small items=vec![aikyatchi::PickerItem::new("all","All milestones"), aikyatchi::PickerItem::new("near","Next 90 days")]
                                        selected=Signal::derive(move || if near_term.get() { "near".to_owned() } else { "all".to_owned() })
                                        on_change=Callback::new(move |value: String| near_term.set(value == "near")) /> }.into_any())
                                    summary=Box::new(move || {
                                        let next = Memo::new(move |_| {
                                            let active = active_metric_indices(include_hours.get(), include_grammar.get());
                                            snapshot.with_value(|data| {
                                                let paces = forecast_paces(data, &active);
                                                LEVELS.iter().find_map(|(level, targets)| {
                                                    let lvl_targets: Vec<f64> = active.iter().map(|&idx| f64::from(targets[idx])).collect();
                                                    let days = joint_days(&paces, &lvl_targets);
                                                    (days != Some(0)).then(|| (format!("{} milestone", level), plotted.with(|calendar| calendar.level_estimate(level, days))))
                                                }).unwrap_or_else(|| ("N1 milestone".into(), "Target reached".into()))
                                            })
                                        });
                                        let pace_indices = active_metric_indices(viiset, true);
                                        view! { <div class="miiru-forecast-summary">
                                            <p><strong data-ak-motion=move || next.get().1>{move || next.get().1}</strong>" "{move || next.get().0}</p>
                                            <div class="miiru-forecast-pace" aria-label="Current daily pace">
                                                {snapshot.with_value(|data| pace_indices.into_iter().map(|m_idx| {
                                                    let pace = data.metrics.get(METRICS[m_idx].0).copied().unwrap_or_default();
                                                    let reading = view! { <span>{format!("{} {}/day", super::format_grouped_decimal(pace.per_day, 2), ["words", "kanji", "h immersion", "grammar"][m_idx])}</span> };
                                                    if m_idx == 2 {
                                                        view! { <Reveal open=include_hours>{reading}</Reveal> }.into_any()
                                                    } else if m_idx == 3 {
                                                        view! { <Reveal open=include_grammar>{reading}</Reveal> }.into_any()
                                                    } else {
                                                        reading.into_any()
                                                    }
                                                }).collect_view())}
                                            </div>
                                        </div> }.into_any()
                                    })>
                                    <div class="miiru-forecast-key"><span>"Recorded"</span><span>"Projected"</span></div>
                                    <div class="miiru-calendar-plot">
                                    <LineChart label="JLPT forecast calendar" class="miiru-forecast-chart" series_label="Words"
                                        points=Signal::derive(move || plotted.with(|calendar| calendar.series.first().map(|line|line.points.clone()).unwrap_or_default()))
                                        series=Signal::derive(move || plotted.with(|calendar| calendar.series.iter().skip(1).cloned().collect::<Vec<_>>()))
                                        data_summary=std::sync::Arc::new(move || view! {
                                            <dl class="miiru-calendar-dates">{move || plotted.with(|calendar| calendar.dates.iter().map(|(name,date)| view! {
                                                <div><dt>{*name}</dt><dd>{date.clone()}</dd></div>
                                            }).collect_view())}</dl>
                                        }.into_any())
                                        options=Signal::derive(move || ChartOptions { bands:plotted.with(|calendar| calendar.bands.clone()), explicit_axis_labels:true, annotation_snap_px:14, show_annotation_labels:true, numeric_key_spacing:true, projected_after:boundary.clone(), height:268,
                                            projection_label: Some("Today".into()),
                                            minimum:Some(0.0), unit:"%".into(), precision:1, ..Default::default() }) />

                                    </div>
                                </aikyatchi::TrendCard>
                                <Section title="Goal estimate">
                                    <div class="miiru-joint-goals" data-hours=move || (include_hours.get() || include_grammar.get()).then_some("")>
                                        {snapshot.with_value(|data| active_metric_indices(viiset, true).into_iter().map(|m_idx| {
                                            let pace = data.metrics.get(METRICS[m_idx].0).copied().unwrap_or_default();
                                            let input = goals[m_idx];
                                            let field = view! { <div class="miiru-goal-field"><Field label=METRICS[m_idx].1><input class="ak-input" type="number"
                                                min=if m_idx == 2 { "0.01" } else { "1" } step=if m_idx == 2 { "any" } else { "1" }
                                                prop:value=move || input.get() on:input=move |ev| input.set(event_target_value(&ev)) /></Field>
                                                <small>{format!("Current {} · {}/day", super::format_grouped_decimal(pace.current, 2), super::format_grouped_decimal(pace.per_day, 2))}</small></div> };
                                            if m_idx == 2 {
                                                view! { <Reveal open=include_hours>{field}</Reveal> }.into_any()
                                            } else if m_idx == 3 {
                                                view! { <Reveal open=include_grammar>{field}</Reveal> }.into_any()
                                            } else {
                                                field.into_any()
                                            }
                                        }).collect_view())}
                                        <div class="miiru-joint-date" aria-live="polite"><small>"All goals reached by"</small>
                                            {let date = Memo::new(move |_| {
                                                let active = active_metric_indices(include_hours.get(), include_grammar.get());
                                                snapshot.with_value(|data| {
                                                    let targets = goal_values(goals, &active);
                                                    if targets.iter().any(|v| !v.is_finite()) {
                                                        "Enter valid targets".into()
                                                    } else if let Some(paces) = goal_paces(&forecast_paces(data, &active), &word_rate.get()) {
                                                        format_forecast_date(&data.today, joint_days(&paces, &targets))
                                                    } else {
                                                        "Enter a positive word pace".into()
                                                    }
                                                })
                                            }); view! {<strong data-ak-motion=move || date.get()>{move || date.get()}</strong>} }
                                        </div>
                                    </div>
                                    <Field label="Custom word pace (words/day)"><input class="ak-input miiru-word-rate" type="number" min="0.01" step="any"
                                        placeholder="Use recorded pace" prop:value=move || word_rate.get() on:input=move |ev| word_rate.set(event_target_value(&ev)) /></Field>
                                </Section>
                            </div>
                        }.into_any()
                    }
                }
            }}
        </div>
    }
}

fn forecast_paces(snapshot: &ForecastSnapshot, active: &[usize]) -> Vec<MetricPace> {
    active
        .iter()
        .map(|&idx| snapshot.metrics.get(METRICS[idx].0).copied().unwrap_or_default())
        .collect()
}

fn goal_values(inputs: [RwSignal<String>; 4], active: &[usize]) -> Vec<f64> {
    active
        .iter()
        .map(|&idx| {
            inputs[idx]
                .get()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n > 0.0 && (idx == 2 || n.fract() == 0.0))
                .unwrap_or(f64::NAN)
        })
        .collect()
}

#[derive(Clone, Default, PartialEq)]
struct ForecastCalendar {
    bands: Vec<aikyatchi::ChartBand>,
    windows: BTreeMap<&'static str, String>,
    series: Vec<LineSeries>,
    dates: Vec<(&'static str, String)>,
}

impl ForecastCalendar {
    fn level_estimate(&self, level: &str, days: Option<u64>) -> String {
        match days {
            Some(0) => "Target reached".into(),
            Some(n) if n > 3650 => "Over 10 years at this pace".into(),
            _ => self
                .windows
                .get(level)
                .cloned()
                .unwrap_or_else(|| "More history needed".into()),
        }
    }
}

fn goal_paces(paces: &[MetricPace], rate: &str) -> Option<Vec<MetricPace>> {
    let mut scenario = paces.to_vec();
    if !rate.trim().is_empty() {
        scenario.first_mut()?.per_day = rate
            .parse::<f64>()
            .ok()
            .filter(|rate| rate.is_finite() && *rate > 0.0)?;
    }
    Some(scenario)
}

fn projection(
    snapshot: &ForecastSnapshot,
    active: &[usize],
    paces: &[MetricPace],
    goals: &[f64],
    word_rate: &str,
    near_term: bool,
) -> ForecastCalendar {
    let Ok(today) = snapshot.today.parse::<NaiveDate>() else {
        return ForecastCalendar::default();
    };
    let histories: Vec<BTreeMap<i64, f64>> = active
        .iter()
        .map(|&m_idx| {
            snapshot
                .histories
                .get(METRICS[m_idx].0)
                .into_iter()
                .flatten()
                .filter_map(|point| {
                    let day = (point.date.parse::<NaiveDate>().ok()? - today).num_days();
                    Some((
                        day,
                        point.value.filter(|value| value.is_finite() && day <= 0)?,
                    ))
                })
                .collect()
        })
        .collect();
    let first = histories
        .iter()
        .filter_map(|series| series.first_key_value().map(|(&day, _)| day))
        .min()
        .unwrap_or(0)
        .min(-1);
    let recent: Vec<_> = histories
        .iter()
        .zip(paces)
        .map(|(history, &pace)| {
            let samples: Vec<_> = history.range(-30..0).collect();
            let rate = samples
                .first()
                .zip(samples.last())
                .and_then(|(&(a, x), &(b, y))| {
                    (samples.len() >= 14 && b > a).then(|| (y - x) / (b - a) as f64)
                })
                .filter(|rate| rate.is_finite() && *rate > 0.0);
            MetricPace {
                per_day: rate.unwrap_or(pace.per_day),
                ..pace
            }
        })
        .collect();
    let scenario = goal_paces(paces, word_rate);
    let mut bands = Vec::new();
    let mut windows = BTreeMap::new();
    let milestones = LEVELS
        .iter()
        .map(|(name, values)| {
            (
                *name,
                active.iter().map(|&idx| f64::from(values[idx])).collect::<Vec<_>>(),
            )
        })
        .chain(std::iter::once(("Goal", goals.to_vec())));
    let mut events = Vec::new();
    for (label, targets) in milestones {
        let paces = if label == "Goal" {
            let Some(scenario) = scenario.as_deref() else {
                continue;
            };
            scenario
        } else {
            paces
        };
        let Some(days) = joint_days(paces, &targets) else {
            continue;
        };
        if days > 3650 {
            continue;
        }
        let day = if days == 0 {
            (first..=0)
                .find(|day| {
                    histories.iter().zip(&targets).all(|(series, target)| {
                        series.get(day).is_some_and(|value| value >= target)
                    })
                })
                .unwrap_or(0)
        } else {
            days as i64
        };
        let limiting = paces
            .iter()
            .zip(&targets)
            .enumerate()
            .max_by(|(_, (a, ga)), (_, (b, gb))| {
                let crossing = |p: &MetricPace, goal: f64| {
                    if p.per_day > 0.0 {
                        (goal - p.current) / p.per_day
                    } else {
                        f64::NEG_INFINITY
                    }
                };
                crossing(a, **ga).total_cmp(&crossing(b, **gb))
            })
            .map_or(0, |(i, _)| i);
        if label != "Goal" {
            let other = if day <= 0 {
                day
            } else {
                joint_days(&recent, &targets).unwrap_or(days).min(3650) as i64
            };
            let early = today + chrono::Duration::days(day.min(other));
            let late = today + chrono::Duration::days(day.max(other));
            let start = early.with_day(1).unwrap();
            let end = late.with_day(1).unwrap() + chrono::Months::new(1);
            let reading = if start.year() == late.year() && start.month() == late.month() {
                late.format("%b %Y").to_string()
            } else {
                format!("{} – {}", start.format("%b %Y"), late.format("%b %Y"))
            };
            windows.insert(label, reading);
            let color = match label {
                "N5" => "success",
                "N4" => "accent",
                "N3" => "secondary",
                "N2" => "warning",
                _ => "danger",
            };
            bands.push(aikyatchi::ChartBand {
                label: label.into(),
                start: f64::from(start.num_days_from_ce()),
                end: f64::from(end.num_days_from_ce()),
                color: format!("var(--ak-{color})"),
            });
        }
        events.push((label, day, limiting));
    }
    let end = events
        .iter()
        .map(|(_, day, _)| *day)
        .chain(
            bands
                .iter()
                .map(|band| band.end as i64 - i64::from(today.num_days_from_ce())),
        )
        .max()
        .unwrap_or(0)
        .max(30);
    let end = if near_term { 90 } else { end };
    events.retain(|(_, day, _)| *day <= end);
    let mut days = (first..=0).collect::<std::collections::BTreeSet<_>>();
    let step = (end / 100).max(1) as usize;
    days.extend((1..=end).step_by(step));
    let starts: Vec<_> = (first..=end)
        .filter(|day| *day == first || (today + chrono::Duration::days(*day)).day() == 1)
        .collect();
    let months: Vec<_> = starts
        .iter()
        .zip(starts.iter().copied().skip(1).chain([end + 1]))
        .map(|(start, next)| (start + next - 1).div_euclid(2))
        .collect();
    days.extend(&months);
    days.insert(end);
    days.extend(events.iter().map(|(_, day, _)| *day));
    events.sort_by_key(|(_, day, _)| *day);
    let dates = events
        .iter()
        .map(|&(label, day, _)| {
            let date = today + chrono::Duration::days(day);
            let date = date.format("%d %b %Y");
            (
                label,
                if let Some(window) = windows.get(label) {
                    window.clone()
                } else if day <= 0 {
                    format!("Reached by {date}")
                } else {
                    date.to_string()
                },
            )
        })
        .collect();
    let series = paces
        .iter()
        .enumerate()
        .map(|(index, pace)| {
            let m_idx = active[index];
            let scale = f64::from(LEVELS[4].1[m_idx]);
            let points = days
                .iter()
                .map(|&day| {
                    let date = today + chrono::Duration::days(day);
                    let value = if day == 0 {
                        Some(pace.current)
                    } else if day < 0 {
                        histories[index].get(&day).copied()
                    } else {
                        (pace.per_day > 0.0).then_some(pace.current + pace.per_day * day as f64)
                    };
                    let mut point = ChartPoint::new(
                        date.num_days_from_ce().to_string(),
                        date.format("%d %b %Y").to_string(),
                        value.map(|v| 100.0 * v / scale),
                    );
                    point.axis_label = months.binary_search(&day).is_ok().then(|| {
                        date.format(if day == months[0] || date.month() == 1 {
                            "%b %Y"
                        } else {
                            "%b"
                        })
                        .to_string()
                    });
                    point.detail = value.map(|v| {
                        format!(
                            "{} {}{}",
                            super::format_grouped_decimal(v, if m_idx == 2 { 1 } else { 0 }),
                            ["words", "kanji", "h", "grammar"][m_idx],
                            if day > 0 { " projected" } else { " recorded" }
                        )
                    });
                    let labels: Vec<_> = events
                        .iter()
                        .filter(|(label, d, i)| *label == "Goal" && *d == day && *i == index)
                        .map(|(label, _, _)| *label)
                        .collect();
                    if index == 0 {
                        let key = f64::from(date.num_days_from_ce());
                        for band in bands
                            .iter()
                            .filter(|band| key >= band.start && key < band.end)
                        {
                            point
                                .detail
                                .get_or_insert_with(String::new)
                                .push_str(&format!(
                                    " · {} window ({})",
                                    band.label,
                                    windows[band.label.as_str()]
                                ));
                        }
                    }
                    if !labels.is_empty() {
                        let value = point.value.unwrap_or(100.0 * goals[index] / scale);
                        point.emphasis_marker = labels.contains(&"Goal");
                        point.annotation = Some(ChartAnnotation {
                            label: labels.join(" · "),
                            value,
                        });
                    }
                    point
                })
                .collect();
            LineSeries::new(
                METRICS[m_idx].0,
                METRICS[m_idx].1,
                points,
                [
                    "var(--ak-accent)",
                    "var(--ak-secondary)",
                    "var(--ak-success)",
                    "var(--ak-warning)",
                ][m_idx],
            )
        })
        .collect();
    ForecastCalendar {
        series,
        dates,
        bands,
        windows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_require_both_metrics_and_manual_pace_only_moves_the_personal_goal() {
        let snapshot = ForecastSnapshot {
            today: "2027-01-01".into(),
            ..Default::default()
        };
        let paces = [
            MetricPace {
                current: 1400.0,
                per_day: 10.0,
            },
            MetricPace {
                current: 200.0,
                per_day: 1.0,
            },
        ];
        let goal = [2400.0, 200.0];
        let recorded = projection(&snapshot, &[0, 1], &paces, &goal, "", false);
        let manual = projection(&snapshot, &[0, 1], &paces, &goal, "100", false);
        assert_eq!(recorded.windows["N4"], "Apr 2027");
        assert_eq!(recorded.windows, manual.windows);
        assert!(manual.dates.contains(&("Goal", "11 Jan 2027".into())));
        assert!(!recorded.dates.contains(&("Goal", "11 Jan 2027".into())));
        assert!(goal_paces(&paces, "-1").is_none());
        let mut with_hours = paces.to_vec();
        with_hours.push(MetricPace::default());
        assert!(
            projection(&snapshot, &[0, 1, 2], &with_hours, &[2400.0, 200.0, 225.0], "", false)
                .bands
                .is_empty()
        );
    }

    #[test]
    fn cumulative_grammar_targets_and_zero_pace_handle_gracefully() {
        assert_eq!(
            LEVELS.map(|(_, t)| t[3]),
            [81, 179, 280, 403, 526]
        );
        let snapshot = ForecastSnapshot {
            today: "2027-01-01".into(),
            ..Default::default()
        };
        let paces_zero_grammar = [
            MetricPace { current: 1400.0, per_day: 10.0 },
            MetricPace { current: 200.0, per_day: 1.0 },
            MetricPace { current: 10.0, per_day: 0.0 },
        ];
        let cal = projection(
            &snapshot,
            &[0, 1, 3],
            &paces_zero_grammar,
            &[2400.0, 200.0, 526.0],
            "",
            false,
        );
        assert!(cal.bands.is_empty());
        assert_eq!(cal.series.len(), 3);
        assert!(cal.series[2].points.iter().all(|p| p.value.is_none_or(f64::is_finite)));

        let paces_active_grammar = [
            MetricPace { current: 1400.0, per_day: 10.0 },
            MetricPace { current: 200.0, per_day: 1.0 },
            MetricPace { current: 100.0, per_day: 1.0 },
        ];
        let cal_active = projection(
            &snapshot,
            &[0, 1, 3],
            &paces_active_grammar,
            &[2400.0, 200.0, 526.0],
            "",
            false,
        );
        assert!(cal_active.windows.contains_key("N4"));
    }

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
                days_until_goal(
                    MetricPace {
                        current: 10.0,
                        per_day: 0.0
                    },
                    15.0
                )
            ),
            "More history needed"
        );
    }
}
