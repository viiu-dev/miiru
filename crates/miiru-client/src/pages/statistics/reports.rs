use leptos::prelude::*;
use miiru_shared::shinchoku::{Leaderboard, LearningRecap};

use crate::api;

fn display_amount(amount: f64, unit: &str) -> String {
    match unit {
        "hours" => format!("{amount:.2} h"),
        "percentage" => format!("{amount:.1}%"),
        _ => format!("{amount:.0}"),
    }
}

#[component]
pub(super) fn LearningWrapped(revision: RwSignal<u64>) -> impl IntoView {
    let period = RwSignal::new("month".to_owned());
    let recap = LocalResource::new(move || {
        revision.track();
        let period = period.get();
        async move {
            api::get_json::<LearningRecap>(&format!("/api/shinchoku/reports/recap?period={period}"))
                .await
        }
    });
    view! {
        <section class="card learning-wrapped">
            <div class="learning-wrapped-heading">
                <h2 class="section-title">"Learning Wrapped"</h2>
                <label class="field">
                    <span class="field-label">"Period"</span>
                    <select class="select" prop:value=move || period.get() on:change=move |e| period.set(event_target_value(&e))>
                        <option value="day">"Today"</option><option value="week">"This week"</option>
                        <option value="month" selected=true>"This month"</option><option value="year">"This year"</option>
                    </select>
                </label>
            </div>
            <Suspense fallback=|| view! { <p role="status">"Loading your recap…"</p> }>
                {move || Suspend::new(async move {
                    match recap.await {
                        Ok(data) => view! { <Wrapped data /> }.into_any(),
                        Err(error) => view! { <p role="alert">{error}</p> }.into_any(),
                    }
                })}
            </Suspense>
        </section>
    }
}

#[component]
fn Wrapped(data: LearningRecap) -> impl IntoView {
    let watch = data
        .metrics
        .iter()
        .find(|m| m.key == "watch_time")
        .map_or(data.active_ms as f64 / 3_600_000.0, |m| m.amount);
    let study = data
        .metrics
        .iter()
        .find(|m| m.key == "study_time")
        .map(|m| m.amount);
    let dates = if data.since == data.through {
        format!("{} · UTC", data.since)
    } else {
        format!("{} to {} · UTC", data.since, data.through)
    };
    let metrics = data
        .metrics
        .into_iter()
        .filter(|m| !matches!(m.key.as_str(), "watch_time" | "study_time"))
        .map(
            |m| view! { <div><dt>{m.label}</dt><dd>{display_amount(m.amount, &m.unit)}</dd></div> },
        )
        .collect_view();
    view! {
        <p class="wrapped-period">{dates}</p>
        <div class="wrapped-cards">
            <article><strong>{display_amount(watch, "hours")}</strong><span>"Watching"</span></article>
            <article><strong>{data.mined}</strong><span>"Words mined"</span></article>
            <article><strong>{data.completed}</strong><span>"Episodes finished"</span></article>
            {study.map(|hours| view! { <article><strong>{display_amount(hours, "hours")}</strong><span>"Studying"</span></article> })}
        </div>
        {data.top_title.map(|title| view! { <p class="wrapped-favourite"><span>"Most watched"</span><strong>{title}</strong></p> })}
        <dl class="wrapped-metrics">{metrics}</dl>
    }
}

#[component]
pub(super) fn LeaderboardPanel(revision: RwSignal<u64>) -> impl IntoView {
    let period = RwSignal::new("month".to_owned());
    let metric = RwSignal::new("mined_words".to_owned());
    let board = LocalResource::new(move || {
        revision.track();
        let path = format!(
            "/api/shinchoku/reports/leaderboard?period={}&metric={}",
            period.get(),
            urlencoding::encode(&metric.get())
        );
        async move { api::get_json::<Leaderboard>(&path).await }
    });
    view! {
        <section class="card statistics-leaderboard">
            <div class="learning-wrapped-heading">
                <h2 class="section-title">"Leaderboard"</h2>
                <label class="field">
                    <span class="field-label">"Period"</span>
                    <select class="select" prop:value=move || period.get() on:change=move |e| period.set(event_target_value(&e))>
                        <option value="day">"Daily"</option><option value="month" selected=true>"Monthly"</option><option value="year">"Yearly"</option>
                    </select>
                </label>
            </div>
            <Suspense fallback=|| view! { <p role="status">"Loading rankings…"</p> }>
                {move || Suspend::new(async move {
                    match board.await {
                        Err(error) => view! { <p role="alert">{error}</p> }.into_any(),
                        Ok(board) => {
                            let unit = board.metrics.iter().find(|m| m.key == board.metric)
                                .map_or("count".into(), |m| m.unit.clone());
                            let empty = board.rows.is_empty();
                            view! {
                                <label class="field">
                                    <span class="field-label">"Metric"</span>
                                    <select class="select" on:change=move |e| metric.set(event_target_value(&e))>
                                        {board.metrics.into_iter().map(|item| {
                                            let selected = item.key == board.metric;
                                            view! { <option value=item.key selected=selected>{format!("{} ({})",item.label,item.unit)}</option> }
                                        }).collect_view()}
                                    </select>
                                </label>
                                <p class="text-sub">{format!("{} to {} · UTC", board.since, board.through)}</p>
                                {empty.then(|| view! { <p>"No shared activity for this period and metric."</p> })}
                                <table>
                                    <thead><tr><th>"Rank"</th><th>"Learner"</th><th>"Amount"</th></tr></thead>
                                    <tbody>{board.rows.into_iter().map(|row| view! {
                                        <tr><td>{row.place}</td><th scope="row">{row.name}</th>
                                        <td>{display_amount(row.amount, &unit)}</td></tr>
                                    }).collect_view()}</tbody>
                                </table>
                                <p class="text-sub">"Manage participation on Shinchoku’s Leaderboard page."</p>
                            }.into_any()
                        }
                    }
                })}
            </Suspense>
        </section>
    }
}
