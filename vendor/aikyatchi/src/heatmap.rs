use crate::{
    ChartLegend, LegendItem, LegendPlacement, LegendSymbol, Table, TableDensity, TableHeader,
    TableOptions,
};
use leptos::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeatmapCategory {
    pub key: String,
    pub label: String,
}

impl HeatmapCategory {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeatmapCell {
    pub column: String,
    pub row: String,
    pub value: f64,
    pub detail: Option<String>,
}

impl HeatmapCell {
    pub fn new(column: impl Into<String>, row: impl Into<String>, value: f64) -> Self {
        Self {
            column: column.into(),
            row: row.into(),
            value,
            detail: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HeatmapOptions {
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    /// Ordered CSS color stops. Defaults to five accent intensities.
    pub colors: Vec<String>,
    pub missing_color: String,
    pub cell_size: String,
    pub gap: String,
    pub radius: String,
    pub show_row_labels: bool,
    pub show_column_labels: bool,
    pub show_values: bool,
    pub interactive: bool,
    pub show_data_table: bool,
    pub legend: LegendPlacement,
    pub entry_ms: u32,
    pub precision: usize,
    pub unit: String,
    pub empty_message: String,
}

impl Default for HeatmapOptions {
    fn default() -> Self {
        Self {
            minimum: None,
            maximum: None,
            colors: Vec::new(),
            missing_color: "var(--ak-subtle)".into(),
            cell_size: "1.55rem".into(),
            gap: ".28rem".into(),
            radius: ".28rem".into(),
            show_row_labels: true,
            show_column_labels: true,
            show_values: false,
            interactive: true,
            show_data_table: true,
            legend: LegendPlacement::Bottom,
            entry_ms: 620,
            precision: 0,
            unit: String::new(),
            empty_message: "No heatmap categories.".into(),
        }
    }
}

fn categories(values: Vec<HeatmapCategory>) -> Vec<HeatmapCategory> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.key.clone()))
        .collect()
}

fn palette(options: &HeatmapOptions) -> Vec<String> {
    if !options.colors.is_empty() {
        return options.colors.clone();
    }
    [15, 30, 49, 70, 96]
        .map(|level| format!("color-mix(in srgb, var(--ak-accent) {level}%, var(--ak-surface))"))
        .into()
}

fn intensity(value: f64, minimum: f64, maximum: f64, count: usize) -> usize {
    if minimum == maximum {
        return 0;
    }
    let scale = minimum.abs().max(maximum.abs()).max(f64::MIN_POSITIVE);
    let fraction = (value.clamp(minimum, maximum) / scale - minimum / scale)
        / (maximum / scale - minimum / scale);
    ((fraction * count as f64) as usize).min(count - 1)
}

/// A grid of category pairs, suitable for calendar activity or tabular intensity data.
#[component]
pub fn HeatmapChart(
    #[prop(into)] label: String,
    #[prop(into)] columns: Signal<Vec<HeatmapCategory>>,
    #[prop(into)] rows: Signal<Vec<HeatmapCategory>>,
    #[prop(into)] cells: Signal<Vec<HeatmapCell>>,
    #[prop(optional, into)] options: Signal<HeatmapOptions>,
    #[prop(optional, into)] description: Option<String>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let columns = Memo::new(move |_| categories(columns.get()));
    let rows = Memo::new(move |_| categories(rows.get()));
    let data = Memo::new(move |_| {
        let columns = columns.read();
        let rows = rows.read();
        let col_keys = columns
            .iter()
            .map(|item| item.key.as_str())
            .collect::<HashSet<_>>();
        let row_keys = rows
            .iter()
            .map(|item| item.key.as_str())
            .collect::<HashSet<_>>();
        let mut data = HashMap::new();
        for cell in cells.get() {
            if cell.value.is_finite()
                && col_keys.contains(cell.column.as_str())
                && row_keys.contains(cell.row.as_str())
            {
                data.entry((cell.column, cell.row))
                    .or_insert((cell.value, cell.detail));
            }
        }
        data
    });
    let bounds = Memo::new(move |_| {
        let options = options.read();
        let (auto_min, auto_max) = data
            .read()
            .values()
            .map(|(value, _)| *value)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            });
        let minimum = options
            .minimum
            .filter(|value| value.is_finite())
            .unwrap_or(if auto_min.is_finite() { auto_min } else { 0.0 });
        let maximum = options
            .maximum
            .filter(|value| value.is_finite())
            .unwrap_or(if auto_max.is_finite() { auto_max } else { 1.0 });
        (minimum.min(maximum), minimum.max(maximum))
    });
    let format = move |value: f64| {
        options.with(|options| format!("{:.*}{}", options.precision.min(8), value, options.unit))
    };
    let legend = Signal::derive(move || {
        let (low, high) = bounds.get();
        let palette = palette(&options.read());
        let count = palette.len();
        palette
            .into_iter()
            .enumerate()
            .map(|(index, color)| {
                let boundary = |index| {
                    let t = index as f64 / count as f64;
                    low * (1.0 - t) + high * t
                };
                let name = if count == 1 || low == high {
                    format(low)
                } else {
                    format!(
                        "{}–{}",
                        format(boundary(index)),
                        format(boundary(index + 1))
                    )
                };
                LegendItem {
                    label: name,
                    color,
                    symbol: LegendSymbol::Square,
                }
            })
            .take(if low == high { 1 } else { count })
            .collect()
    });
    let available = Memo::new(move |_| !rows.read().is_empty() && !columns.read().is_empty());
    let table_label = label.clone();
    view! {
        <figure class=format!("ak-heatmap {class}") aria-label=label data-ak-data-plot="heatmap"
            style:--ak-heat-cell=move || options.read().cell_size.clone()
            style:--ak-heat-gap=move || options.read().gap.clone()
            style:--ak-heat-radius=move || options.read().radius.clone()
            style:--ak-plot-entry=move || format!("{}ms", options.read().entry_ms)>
            {description.map(|text| view! { <figcaption>{text}</figcaption> })}
            {move || if available.get() { view! {
                <div class=move || format!("ak-chart-legend-layout {}", options.read().legend.class()) data-legend=move || options.read().legend.name()>
                    <div class="ak-heatmap-plot" data-ak-data-surface="" role="group" aria-label="Heatmap grid"
                        aria-description=move || options.read().interactive.then_some("Use the arrow keys to inspect cells.")>
                        <div class="ak-heatmap-grid" style:grid-template-columns=move || format!("max-content repeat({}, var(--ak-heat-cell))", columns.read().len())>
                            {move || options.read().show_column_labels.then(|| columns.with(|columns| columns.iter().enumerate().map(|(index,column)| view! {
                                <span class="ak-heatmap-col" style:grid-column=(index+2).to_string() style:grid-row="1" aria-hidden="true">{column.label.clone()}</span>
                            }).collect_view()))}
                            {move || {
                                let rows = rows.read();
                                let columns = columns.read();
                                let options = options.read();
                                let data = data.read();
                                let colors = palette(&options);
                                let (low,high) = bounds.get();
                                rows.iter().enumerate().map(|(row_index,row)| view! {
                                    {options.show_row_labels.then(|| view! {
                                        <span class="ak-heatmap-row" style:grid-column="1" style:grid-row=(row_index+2).to_string() aria-hidden="true">{row.label.clone()}</span>
                                    })}
                                    {columns.iter().enumerate().map(|(index,column)| {
                                        let item = data.get(&(column.key.clone(),row.key.clone()));
                                        let text = item.map_or_else(|| "No data".into(), |(value,_)| format(*value));
                                        let color = item.map_or(&options.missing_color, |(value,_)| &colors[intensity(*value,low,high,colors.len())]);
                                        let heading = format!("{} · {}: {text}", column.label,row.label);
                                        let detail = item.and_then(|(_, detail)| detail.clone());
                                        let accessible = detail.as_ref().map_or_else(|| heading.clone(), |detail| format!("{heading}. {detail}"));
                                        let delay = f64::from(options.entry_ms) * 0.72 * index as f64 / columns.len().saturating_sub(1).max(1) as f64;
                                        view! {
                                            <span class="ak-heatmap-cell" style:grid-column=(index+2).to_string() style:grid-row=(row_index+2).to_string()
                                                style:--ak-heat-color=color.clone() style:--ak-heat-delay=format!("{delay:.1}ms")
                                                role="img" aria-label=accessible data-heading=heading
                                                data-detail=detail data-row=row_index data-column=index
                                                data-ak-data-mark=options.interactive.then_some("")
                                                tabindex=options.interactive.then_some(if index==0 && row_index==0 {"0"} else {"-1"})>
                                                {options.show_values.then_some(text)}
                                            </span>
                                        }
                                    }).collect_view()}
                                }).collect_view()
                            }}
                        </div>
                    </div>
                    {move || (options.read().legend != LegendPlacement::Hidden && !data.read().is_empty()).then(|| view! { <ChartLegend items=legend /> })}
                </div>
            }.into_any() } else { view! { <p class="ak-plot-empty">{options.read().empty_message.clone()}</p> }.into_any() }}
            <span class="ak-tooltip ak-data-tooltip" data-ak-tooltip-surface="" data-ak-data-tooltip="" data-ak-owned="" aria-hidden="true" hidden></span>
            {move || (available.get() && options.read().show_data_table).then(|| view! {
                <details class="ak-chart-data">
                    <summary>"View chart data"</summary>
                    <Table label=table_label.clone()
                        options=TableOptions { header: TableHeader::Plain, density: TableDensity::Compact, framed: false, ..Default::default() }
                        head=move || view! { <tr><th scope="col">"Category"</th>{move || columns.with(|columns| columns.iter().map(|item| view! { <th scope="col">{item.label.clone()}</th> }).collect_view())}</tr> }>
                        {move || rows.with(|rows| rows.iter().map(|row| view! {
                            <tr><th scope="row">{row.label.clone()}</th>
                                {columns.with(|columns| data.with(|data| columns.iter().map(|column| {
                                    let text = data.get(&(column.key.clone(),row.key.clone())).map_or_else(|| "No data".into(), |(value,_)| format(*value));
                                    view! { <td>{text}</td> }
                                }).collect_view()))}
                            </tr>
                        }).collect_view())}
                    </Table>
                </details>
            })}
        </figure>
    }
}
