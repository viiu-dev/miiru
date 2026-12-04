use crate::{
    ChartLegend, LegendItem, LegendPlacement, LegendSymbol, Table, TableDensity, TableHeader,
    TableOptions,
};
use leptos::prelude::*;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

#[derive(Clone, Debug, PartialEq)]
pub struct RadarAxis {
    pub key: String,
    pub label: String,
    pub minimum: f64,
    pub maximum: f64,
}

impl RadarAxis {
    pub fn new(key: impl Into<String>, label: impl Into<String>, maximum: f64) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            minimum: 0.0,
            maximum,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RadarSeries {
    pub label: String,
    pub values: HashMap<String, f64>,
    pub color: String,
    pub symbol: LegendSymbol,
    pub fill_opacity: Option<f64>,
}

impl RadarSeries {
    pub fn new<K: Into<String>>(
        label: impl Into<String>,
        values: impl IntoIterator<Item = (K, f64)>,
        color: impl Into<String>,
    ) -> Self {
        Self {
            label: label.into(),
            values: values
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
            color: color.into(),
            symbol: LegendSymbol::Circle,
            fill_opacity: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RadarOptions {
    pub size: String,
    pub rings: u8,
    pub start_angle: f64,
    pub show_labels: bool,
    pub show_spokes: bool,
    pub show_points: bool,
    pub interactive: bool,
    pub show_data_table: bool,
    pub legend: LegendPlacement,
    pub fill_opacity: f64,
    pub entry_ms: u32,
    pub precision: usize,
    pub unit: String,
    pub empty_message: String,
}

impl Default for RadarOptions {
    fn default() -> Self {
        Self {
            size: "27rem".into(),
            rings: 4,
            start_angle: 0.0,
            show_labels: true,
            show_spokes: true,
            show_points: true,
            interactive: true,
            show_data_table: true,
            legend: LegendPlacement::Bottom,
            fill_opacity: 0.16,
            entry_ms: 580,
            precision: 1,
            unit: String::new(),
            empty_message: "Add at least three axes and one reading.".into(),
        }
    }
}

const CENTER: f64 = 180.0;
const RADIUS: f64 = 112.0;

fn point(angle: f64, radius: f64) -> (f64, f64) {
    let (sin, cos) = angle.sin_cos();
    (CENTER + radius * sin, CENTER - radius * cos)
}

fn coordinates((x, y): (f64, f64)) -> String {
    format!("{x:.4},{y:.4}")
}

fn fraction(value: f64, axis: &RadarAxis) -> f64 {
    let scale = axis
        .minimum
        .abs()
        .max(axis.maximum.abs())
        .max(f64::MIN_POSITIVE);
    let min = axis.minimum / scale;
    let max = axis.maximum / scale;
    ((value.clamp(axis.minimum, axis.maximum) / scale - min) / (max - min)).clamp(0.0, 1.0)
}

fn opacity(value: f64) -> String {
    if value.is_finite() {
        value.clamp(0.0, 1.0).to_string()
    } else {
        "0.16".into()
    }
}

fn reading(series: &RadarSeries, axis: &RadarAxis) -> Option<f64> {
    series
        .values
        .get(&axis.key)
        .copied()
        .filter(|value| value.is_finite())
}

/// Compare multiple keyed readings across three or more axes.
#[component]
pub fn RadarChart(
    #[prop(into)] label: String,
    #[prop(into)] axes: Signal<Vec<RadarAxis>>,
    #[prop(into)] series: Signal<Vec<RadarSeries>>,
    #[prop(optional, into)] options: Signal<RadarOptions>,
    #[prop(optional, into)] description: Option<String>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let valid_axes = Memo::new(move |_| {
        let mut keys = HashSet::new();
        axes.get()
            .into_iter()
            .filter(|axis| {
                axis.minimum.is_finite()
                    && axis.maximum.is_finite()
                    && axis.minimum < axis.maximum
                    && keys.insert(axis.key.clone())
            })
            .collect::<Vec<_>>()
    });
    let available = Memo::new(move |_| {
        valid_axes.read().len() >= 3
            && series.with(|series| {
                valid_axes.with(|axes| {
                    series
                        .iter()
                        .any(|series| axes.iter().any(|axis| reading(series, axis).is_some()))
                })
            })
    });
    let legend = Signal::derive(move || {
        series.with(|series| {
            series
                .iter()
                .map(|line| LegendItem {
                    label: line.label.clone(),
                    color: line.color.clone(),
                    symbol: line.symbol.clone(),
                })
                .collect()
        })
    });
    let value_text = move |value: f64| {
        options.with(|options| format!("{:.*}{}", options.precision.min(8), value, options.unit))
    };
    let angles = move || {
        let rotation = options.read().start_angle;
        let start = if rotation.is_finite() {
            rotation.rem_euclid(360.0).to_radians()
        } else {
            0.0
        };
        let count = valid_axes.read().len();
        (0..count)
            .map(|index| start + TAU * index as f64 / count as f64)
            .collect::<Vec<_>>()
    };
    let table_label = label.clone();
    view! {
        <figure class=format!("ak-radar {class}") aria-label=label data-ak-data-plot="radar"
            style:--ak-radar-size=move || options.read().size.clone()
            style:--ak-plot-entry=move || format!("{}ms", options.read().entry_ms)>
            {description.map(|text| view! { <figcaption>{text}</figcaption> })}
            {move || if available.get() { view! {
                <div class=move || format!("ak-chart-legend-layout {}", options.read().legend.class())
                    data-legend=move || options.read().legend.name()>
                    <div class="ak-radar-plot" data-ak-data-surface="">
                        <svg viewBox="0 0 360 360" role="group" aria-label="Radar plot">
                            <g class="ak-radar-grid" aria-hidden="true">
                                {move || {
                                    let angles = angles();
                                    let rings = options.read().rings.min(12);
                                    (1..=rings).map(|ring| {
                                        let radius = RADIUS * f64::from(ring) / f64::from(rings);
                                        let polygon = angles.iter().map(|angle| coordinates(point(*angle, radius))).collect::<Vec<_>>().join(" ");
                                        view! { <polygon points=polygon /> }
                                    }).collect_view()
                                }}
                                {move || options.read().show_spokes.then(|| angles().into_iter().map(|angle| {
                                    let (x,y) = point(angle,RADIUS);
                                    view! { <line x1=CENTER y1=CENTER x2=x y2=y /> }
                                }).collect_view())}
                            </g>
                            <g class="ak-radar-series">
                                {move || {
                                    let angles = angles();
                                    let axes = valid_axes.read();
                                    let options = options.read();
                                    series.with(|series| series.iter().map(|series| {
                                        let vertices = axes.iter().zip(&angles).map(|(axis,angle)| reading(series,axis)
                                            .map(|value| (point(*angle, RADIUS * fraction(value,axis)), value, axis))).collect::<Vec<_>>();
                                        let outline = vertices.iter().enumerate().filter_map(|(index, current)| {
                                            let next = vertices.get((index+1)%vertices.len())?.as_ref()?;
                                            Some(format!("M{}L{}", coordinates(current.as_ref()?.0), coordinates(next.0)))
                                        }).collect::<Vec<_>>().join("");
                                        let polygon = vertices.iter().map(|vertex| vertex.as_ref().map(|value| coordinates(value.0))).collect::<Option<Vec<_>>>().map(|coords| coords.join(" "));
                                        view! {
                                            <g style:--ak-radar-color=series.color.clone()
                                                style:--ak-radar-fill=opacity(series.fill_opacity.unwrap_or(options.fill_opacity))>
                                                {polygon.map_or_else(|| view! { <path class="ak-radar-edge" d=outline /> }.into_any(),
                                                    |polygon| view! { <polygon class="ak-radar-polygon" points=polygon /> }.into_any())}
                                                {(options.show_points || options.interactive).then(|| vertices.into_iter().flatten().map(|((x,y), value, axis)| {
                                                    let title = format!("{} · {}: {}", axis.label, series.label, value_text(value));
                                                    view! {
                                                        <circle class="ak-radar-mark" cx=x cy=y r=if options.show_points { 3.4 } else { 6.0 }
                                                            data-quiet=(!options.show_points).then_some("") role="img" aria-label=title.clone()
                                                            data-ak-data-mark=options.interactive.then_some("") data-heading=title tabindex=options.interactive.then_some("0") />
                                                    }
                                                }).collect_view())}
                                            </g>
                                        }
                                    }).collect_view())
                                }}
                            </g>
                        </svg>
                        {move || options.read().show_labels.then(|| valid_axes.with(|axes| axes.iter().zip(angles()).map(|(axis,angle)| {
                            let (x,y) = point(angle, RADIUS + 27.0);
                            view! { <span class="ak-radar-label" style:left=format!("{}%", x / 3.6)
                                style:top=format!("{}%", y / 3.6) aria-hidden="true">{axis.label.clone()}</span> }
                        }).collect_view()))}
                    </div>
                    {move || (options.read().legend != LegendPlacement::Hidden).then(|| view! { <ChartLegend items=legend /> })}
                </div>
            }.into_any() } else { view! { <p class="ak-plot-empty">{options.read().empty_message.clone()}</p> }.into_any() }}
            <span class="ak-tooltip ak-data-tooltip" data-ak-tooltip-surface="" data-ak-data-tooltip="" data-ak-owned="" aria-hidden="true" hidden></span>
            {move || (available.get() && options.read().show_data_table).then(|| view! {
                <details class="ak-chart-data">
                    <summary>"View chart data"</summary>
                    <Table label=table_label.clone()
                        options=TableOptions { header: TableHeader::Plain, density: TableDensity::Compact, framed: false, ..Default::default() }
                        head=move || view! { <tr><th scope="col">"Axis"</th>{move || series.with(|series| series.iter().map(|line| view! { <th scope="col">{line.label.clone()}</th> }).collect_view())}</tr> }>
                        {move || valid_axes.with(|axes| axes.iter().map(|axis| view! {
                            <tr><th scope="row">{axis.label.clone()}</th>
                                {series.with(|series| series.iter().map(|line| view! { <td>{reading(line,axis).map_or_else(|| "No data".into(), value_text)}</td> }).collect_view())}
                            </tr>
                        }).collect_view())}
                    </Table>
                </details>
            })}
        </figure>
    }
}
