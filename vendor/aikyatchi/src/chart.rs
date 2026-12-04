use crate::{
    ChartLegend, LegendItem, LegendPlacement, LegendSymbol, Table, TableDensity, TableHeader,
    TableOptions,
};
use leptos::prelude::*;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

const WIDTH: f64 = 1000.0;
const HEIGHT: f64 = 300.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ChartPoint {
    /// Stable identity across updates, such as an ISO date or a database ID.
    pub key: String,
    pub label: String,
    pub axis_label: Option<String>,
    pub emphasis_marker: bool,
    pub value: Option<f64>,
    pub detail: Option<String>,
    pub annotation: Option<ChartAnnotation>,
}

impl ChartPoint {
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<Option<f64>>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            axis_label: None,
            emphasis_marker: false,
            value: value.into(),
            detail: None,
            annotation: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartAnnotation {
    pub label: String,
    pub value: f64,
}

/// A named, independently styled line on the chart's shared axes.
#[derive(Clone, Debug, PartialEq)]
pub struct LineSeries {
    pub key: String,
    pub label: String,
    pub points: Vec<ChartPoint>,
    pub color: String,
    pub symbol: LegendSymbol,
    /// Fill toward the zero baseline with a gradient in the line color.
    pub show_fill: bool,
    /// Overrides the themed fill opacity for this line, clamped to 0–1.
    pub fill_opacity: Option<f64>,
    /// CSS mask image. Use `none` for a solid fill or a gradient for custom fade stops.
    pub fill_gradient: Option<String>,
    pub line_width: Option<f64>,
}

impl LineSeries {
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        points: Vec<ChartPoint>,
        color: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            points,
            color: color.into(),
            symbol: LegendSymbol::default(),
            show_fill: true,
            fill_opacity: None,
            fill_gradient: None,
            line_width: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineCurve {
    Straight,
    #[default]
    Smooth,
    Step,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnEntry {
    #[default]
    Grow,
    Staggered,
    None,
}

#[derive(Clone, Debug)]
pub struct ChartAxis {
    pub title: Option<String>,
    /// Set to zero to hide tick labels and gridlines for this axis.
    pub ticks: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartBand {
    pub label: String,
    pub start: f64,
    pub end: f64,
    pub color: String,
}

#[derive(Clone, Debug)]
pub struct ChartOptions {
    pub show_annotation_labels: bool,
    pub numeric_key_spacing: bool,
    pub bands: Vec<ChartBand>,
    pub projected_after: Option<String>,
    pub projection_label: Option<String>,
    pub explicit_axis_labels: bool,
    pub annotation_snap_px: u8,
    pub x_axis: ChartAxis,
    pub y_axis: ChartAxis,
    /// Explicit bounds clip the plot. Automatic bounds include all finite values and annotations.
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub include_zero: bool,
    pub show_grid: bool,
    /// Draws a distinct zero line when zero is in the Y domain.
    pub show_zero_line: bool,
    pub show_points: bool,
    pub show_fill: bool,
    pub interactive: bool,
    pub show_hover_dot: bool,
    pub show_data_table: bool,
    pub curve: LineCurve,
    /// A CSS color or custom property, such as `var(--ak-secondary)`.
    pub color: String,
    pub annotation_color: String,
    /// Optional separate color for values below zero in a column chart.
    pub negative_color: Option<String>,
    pub column_opacity: f64,
    /// Height of the plot itself in CSS pixels, excluding axes.
    pub height: u16,
    pub line_width: f64,
    /// Fraction of one slot occupied by a column, between 0 and 1.
    pub column_width: f64,
    pub column_radius: f64,
    pub column_entry: ColumnEntry,
    pub show_column_values: bool,
    pub show_column_highlight: bool,
    pub unit: String,
    pub precision: u8,
    /// Optional complete formatter for values and Y-axis ticks, including units.
    pub format_value: Option<fn(f64) -> String>,
    pub entry_ms: u32,
    pub update_ms: u32,
    pub empty_message: String,
}

impl Default for ChartOptions {
    fn default() -> Self {
        Self {
            show_annotation_labels: false,
            numeric_key_spacing: false,
            bands: Vec::new(),
            projected_after: None,
            projection_label: None,
            explicit_axis_labels: false,
            annotation_snap_px: 0,
            x_axis: ChartAxis {
                title: None,
                ticks: 7,
            },
            y_axis: ChartAxis {
                title: None,
                ticks: 5,
            },
            minimum: None,
            maximum: None,
            include_zero: true,
            show_grid: true,
            show_zero_line: false,
            show_points: false,
            show_fill: true,
            interactive: true,
            show_hover_dot: true,
            show_data_table: true,
            curve: LineCurve::Smooth,
            color: "var(--ak-accent)".into(),
            annotation_color: "var(--ak-warning)".into(),
            negative_color: None,
            column_opacity: 0.75,
            height: 256,
            line_width: 2.0,
            column_width: 0.68,
            column_radius: 3.0,
            column_entry: ColumnEntry::Grow,
            show_column_values: true,
            show_column_highlight: true,
            unit: String::new(),
            precision: 2,
            format_value: None,
            entry_ms: 460,
            update_ms: 360,
            empty_message: "No data in this range".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Line,
    Column,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Column => "column",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Mark {
    key: String,
    label: String,
    #[serde(skip)]
    axis_label: String,
    value: String,
    is_zero: bool,
    detail: Option<String>,
    annotation: Option<String>,
    marker_label: Option<String>,
    emphasis_marker: bool,
    x: f64,
    y: Option<f64>,
    marker: Option<f64>,
    dot: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Frame {
    projection_x: Option<f64>,
    marks: Vec<Mark>,
    baseline: f64,
    zero_visible: bool,
    width: f64,
    #[serde(skip)]
    ticks: Vec<(f64, String)>,
}

fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite())
}

fn setting(value: f64, fallback: f64, minimum: f64, maximum: f64) -> f64 {
    finite(Some(value))
        .unwrap_or(fallback)
        .clamp(minimum, maximum)
}

fn format_value(value: f64, options: &ChartOptions) -> String {
    if let Some(format) = options.format_value {
        return format(value);
    }
    let precision = options.precision.min(8) as usize;
    let number = format!("{value:.precision$}");
    let number = if precision == 0 {
        &number
    } else {
        number.trim_end_matches('0').trim_end_matches('.')
    };
    let number = if number == "-0" { "0" } else { number };
    format!("{number}{}", options.unit)
}

fn domain<'a>(
    data: impl IntoIterator<Item = &'a ChartPoint>,
    options: &ChartOptions,
    kind: Kind,
) -> (f64, f64) {
    let mut range = if options.include_zero || kind == Kind::Column {
        (0.0_f64, 0.0_f64)
    } else {
        (f64::INFINITY, f64::NEG_INFINITY)
    };
    for point in data {
        for value in [
            finite(point.value),
            finite(point.annotation.as_ref().map(|item| item.value)),
        ]
        .into_iter()
        .flatten()
        {
            range = (range.0.min(value), range.1.max(value));
        }
    }
    let mut min = finite(options.minimum)
        .or(finite(Some(range.0)))
        .unwrap_or(0.0);
    let mut max = finite(options.maximum)
        .or(finite(Some(range.1)))
        .unwrap_or(1.0);
    if min >= max {
        let margin = (min.abs() * 0.05).max(1.0);
        if options.maximum.is_some() && options.minimum.is_none() {
            min = max - margin;
        } else if options.minimum.is_none() && min < 0.0 {
            min -= margin;
        } else {
            max = min + margin;
        }
    }
    // Normalize first so a domain spanning very large opposite-sign values stays finite.
    let scale = min.abs().max(max.abs()).max(f64::MIN_POSITIVE);
    if !min.is_finite() || !max.is_finite() || min / scale >= max / scale {
        (min, max) = (0.0, 1.0);
    }
    (min, max)
}

fn frame(data: &[ChartPoint], options: &ChartOptions, kind: Kind, bounds: (f64, f64)) -> Frame {
    let mut seen = HashSet::new();
    let data = data
        .iter()
        .filter(|point| seen.insert(point.key.as_str()))
        .collect::<Vec<_>>();
    let (min, max) = bounds;
    let scale = min.abs().max(max.abs()).max(f64::MIN_POSITIVE);
    let y = |value: f64| {
        let relative = (value.clamp(min, max) / scale - min / scale) / (max / scale - min / scale);
        3.0 + (1.0 - relative.clamp(0.0, 1.0)) * (HEIGHT - 6.0)
    };
    let tick_count = options.y_axis.ticks.min(12);
    let ticks = (0..tick_count)
        .map(|index| {
            let ratio = f64::from(index) / f64::from(tick_count.saturating_sub(1).max(1));
            let value = min * ratio + max * (1.0 - ratio);
            (y(value), format_value(value, options))
        })
        .collect();
    let slot = WIDTH / data.len().max(1) as f64;
    let positions = (kind == Kind::Line && options.numeric_key_spacing)
        .then(|| {
            let values = data
                .iter()
                .map(|p| p.key.parse::<f64>().ok().filter(|n| n.is_finite()))
                .collect::<Option<Vec<_>>>()?;
            let start = *values.first()?;
            let span = values.last()? - start;
            (span > 0.0 && span.is_finite() && values.windows(2).all(|pair| pair[0] < pair[1]))
                .then(|| {
                    values
                        .iter()
                        .map(|value| 4.0 + (WIDTH - 8.0) * ((value - start) / span))
                        .collect::<Vec<_>>()
                })
        })
        .flatten();
    let marks: Vec<_> = data
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let value = finite(point.value);
            let annotation = point
                .annotation
                .as_ref()
                .filter(|item| item.value.is_finite());
            let neighbor_exists = |index: usize| {
                data.get(index)
                    .is_some_and(|item| finite(item.value).is_some())
            };
            let isolated =
                !index.checked_sub(1).is_some_and(neighbor_exists) && !neighbor_exists(index + 1);
            Mark {
                key: point.key.clone(),
                label: point.label.clone(),
                axis_label: point.axis_label.clone().unwrap_or_else(|| {
                    if options.explicit_axis_labels {
                        String::new()
                    } else {
                        point.label.clone()
                    }
                }),
                value: value.map_or_else(|| "No data".into(), |value| format_value(value, options)),
                is_zero: value == Some(0.0),
                detail: point.detail.clone(),
                annotation: annotation
                    .map(|item| format!("{} · {}", item.label, format_value(item.value, options))),
                x: positions
                    .as_ref()
                    .map_or(slot * (index as f64 + 0.5), |positions| positions[index]),
                y: value.map(y),
                emphasis_marker: point.emphasis_marker,
                marker_label: annotation
                    .filter(|_| options.show_annotation_labels)
                    .map(|item| item.label.clone()),
                marker: annotation.map(|item| y(item.value)),
                dot: kind == Kind::Line && (options.show_points || isolated),
            }
        })
        .collect();
    Frame {
        projection_x: options
            .projected_after
            .as_ref()
            .and_then(|key| marks.iter().find(|m| &m.key == key))
            .map(|mark| mark.x)
            .or_else(|| {
                let boundary = options.projected_after.as_ref()?.parse::<f64>().ok()?;
                (options.numeric_key_spacing && marks.first()?.key.parse::<f64>().ok()? > boundary)
                    .then_some(0.0)
            }),
        marks,
        baseline: y(0.0),
        zero_visible: options.show_zero_line && min <= 0.0 && max >= 0.0,
        width: slot * setting(options.column_width, 0.68, 0.0, 1.0),
        ticks,
    }
}

fn paths(frame: &Frame, curve: LineCurve) -> (String, String) {
    let mut stroke = String::new();
    let mut fill = String::new();
    for segment in frame
        .marks
        .split(|mark| mark.y.is_none())
        .filter(|segment| !segment.is_empty())
    {
        let first = &segment[0];
        let mut path = format!("M{},{}", first.x, first.y.unwrap());
        for pair in segment.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let (ay, by) = (a.y.unwrap(), b.y.unwrap());
            match curve {
                LineCurve::Straight => write!(path, "L{},{}", b.x, by),
                LineCurve::Step => write!(path, "H{}V{}", b.x, by),
                LineCurve::Smooth => {
                    let mid = (a.x + b.x) / 2.0;
                    write!(path, "C{mid},{ay} {mid},{by} {},{by}", b.x)
                }
            }
            .unwrap();
        }
        stroke.push_str(&path);
        write!(fill, "{path}V{}H{}Z", frame.baseline, first.x).unwrap();
    }
    (stroke, fill)
}

fn line_strokes(path: String, width: f64, boundary: Option<f64>) -> impl IntoView {
    view! {
        <path class="ak-chart-line" d=path.clone() stroke-width=width
            style:clip-path=boundary.map(|x| format!("inset(-1% {}% -1% -1%)", 100.0-x/10.0)) />
        {boundary.map(|x| view! { <path class="ak-chart-line ak-chart-projection" stroke-dasharray="2 5" stroke-linecap="round" d=path stroke-width=width
            style:clip-path=format!("inset(-1% -1% -1% {}%)",x/10.0) /> })}
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ExtraLine {
    key: String,
    label: String,
    color: String,
    #[serde(skip)]
    symbol: LegendSymbol,
    fill: bool,
    fill_opacity: Option<f64>,
    fill_gradient: Option<String>,
    line_width: f64,
    frame: Frame,
}

#[derive(Clone, Debug, PartialEq)]
struct ChartLayout {
    primary: Frame,
    extra: Vec<ExtraLine>,
}

fn chart_layout(
    points: &[ChartPoint],
    series: &[LineSeries],
    options: &ChartOptions,
    kind: Kind,
) -> ChartLayout {
    let unique_points = |points: &[ChartPoint]| {
        let mut seen = HashSet::new();
        points
            .iter()
            .filter(|point| seen.insert(point.key.as_str()))
            .cloned()
            .collect::<Vec<_>>()
    };
    let primary = unique_points(points);
    let mut seen = HashSet::new();
    let extra = series
        .iter()
        .filter(|line| seen.insert(&line.key))
        .map(|line| (line, unique_points(&line.points)))
        .collect::<Vec<_>>();
    let bounds = domain(
        primary
            .iter()
            .chain(extra.iter().flat_map(|(_, points)| points)),
        options,
        kind,
    );
    if extra.is_empty() {
        return ChartLayout {
            primary: frame(&primary, options, kind, bounds),
            extra: Vec::new(),
        };
    }

    // The primary series determines slot order. Append keys seen only in later series in their input order.
    let mut slots = Vec::new();
    seen.clear();
    for point in primary
        .iter()
        .chain(extra.iter().flat_map(|(_, points)| points))
    {
        if seen.insert(&point.key) {
            let mut slot = ChartPoint::new(point.key.clone(), point.label.clone(), None);
            slot.axis_label = point.axis_label.clone();
            slots.push(slot);
        }
    }
    let align = |points: &[ChartPoint]| {
        let lookup = points
            .iter()
            .map(|point| (&point.key, point))
            .collect::<HashMap<_, _>>();
        slots
            .iter()
            .map(|slot| {
                lookup
                    .get(&slot.key)
                    .map_or_else(|| slot.clone(), |point| (*point).clone())
            })
            .collect::<Vec<_>>()
    };
    ChartLayout {
        primary: frame(&align(&primary), options, kind, bounds),
        extra: extra
            .iter()
            .map(|(line, points)| ExtraLine {
                key: line.key.clone(),
                label: line.label.clone(),
                color: line.color.clone(),
                symbol: line.symbol.clone(),
                fill: line.show_fill,
                fill_opacity: finite(line.fill_opacity).map(|value| value.clamp(0.0, 1.0)),
                fill_gradient: line.fill_gradient.clone(),
                line_width: setting(
                    line.line_width.unwrap_or(options.line_width),
                    2.0,
                    0.0,
                    20.0,
                ),
                frame: frame(&align(points), options, kind, bounds),
            })
            .collect(),
    }
}

/// Optional overview and two-ended category range for a Cartesian chart.
#[derive(Clone, Debug)]
pub struct ChartRangeOptions {
    pub label: String,
    pub start_label: String,
    pub end_label: String,
    /// Inclusive zero-based category indices. Defaults to the entire domain.
    pub initial: Option<(usize, usize)>,
    pub minimum_points: usize,
}

impl Default for ChartRangeOptions {
    fn default() -> Self {
        Self {
            label: "Visible range".into(),
            start_label: "Range start".into(),
            end_label: "Range end".into(),
            initial: None,
            minimum_points: 2,
        }
    }
}

fn range_indices(range: Option<(usize, usize)>, count: usize, minimum: usize) -> (usize, usize) {
    let last = count.saturating_sub(1);
    let span = minimum.saturating_sub(1).min(last);
    let (start, end) = range.unwrap_or((0, last));
    let start = start.min(last - span);
    (start, end.clamp(start + span, last))
}

fn range_picker(
    full: Memo<ChartLayout>,
    selection: RwSignal<Option<(usize, usize)>>,
    range: ChartRangeOptions,
    options: Signal<ChartOptions>,
) -> impl IntoView {
    let minimum = range.minimum_points;
    let count = Memo::new(move |_| full.read().primary.marks.len());
    let selected = Memo::new(move |_| range_indices(selection.get(), count.get(), minimum));
    let ready = RwSignal::new(false);
    Effect::new(move |_| ready.set(true));
    let labels = move || {
        full.with(|full| {
            let (start, end) = selected.get();
            let label = |index| {
                full.primary
                    .marks
                    .get(index)
                    .map(|mark: &Mark| mark.label.clone())
                    .unwrap_or_default()
            };
            (label(start), label(end))
        })
    };
    let set_endpoint = move |event: leptos::ev::Event, is_start| {
        let value = event_target_value(&event)
            .parse::<usize>()
            .unwrap_or_default();
        let (start, end) = selected.get_untracked();
        let span = minimum
            .saturating_sub(1)
            .min(count.get_untracked().saturating_sub(1));
        let next = if is_start {
            (value.min(end - span), end)
        } else {
            (start, value.max(start + span))
        };
        if let Some(input) = event.target() {
            use leptos::wasm_bindgen::JsCast;
            if let Ok(input) = input.dyn_into::<leptos::web_sys::HtmlInputElement>() {
                input.set_value(&if is_start { next.0 } else { next.1 }.to_string());
            }
        }
        let full_range = (0, count.get_untracked().saturating_sub(1));
        selection.set((next != full_range).then_some(next));
    };
    view! {
        <fieldset class="ak-chart-range" data-ak-chart-range="" disabled=move || !ready.get() || count.get() < 2
            data-range-start=move || selected.get().0 data-range-end=move || selected.get().1
            data-range-max=move || count.get().saturating_sub(1)>
            <legend>{range.label}</legend>
            <span class="ak-chart-range-labels">{move || { let (a,b) = labels(); format!("{a} – {b}") }}</span>
            <div class="ak-chart-range-track" data-ak-range-track=""
                style:--ak-range-start=move || format!("{}%", 100.0 * selected.get().0 as f64 / count.get().saturating_sub(1).max(1) as f64)
                style:--ak-range-end=move || format!("{}%", 100.0 * selected.get().1 as f64 / count.get().saturating_sub(1).max(1) as f64)>
                <svg viewBox="0 0 1000 300" preserveAspectRatio="none" aria-hidden="true">
                    {move || full.with(|full| {
                        let (line, area) = paths(&full.primary, options.read().curve);
                        view! { <path class="ak-chart-range-area" d=area /><path class="ak-chart-line" d=line stroke-width="1.5" /> }
                    })}
                </svg>
                <div class="ak-chart-range-window" aria-hidden="true"></div>
                <input type="range" min="0" max=move || count.get().saturating_sub(1) data-ak-range-start=""
                    aria-label=range.start_label aria-valuetext=move || labels().0
                    value=move || selected.get().0 prop:value=move || selected.get().0
                    on:input=move |event| set_endpoint(event, true) />
                <input type="range" min="0" max=move || count.get().saturating_sub(1) data-ak-range-end=""
                    aria-label=range.end_label aria-valuetext=move || labels().1
                    value=move || selected.get().1 prop:value=move || selected.get().1
                    on:input=move |event| set_endpoint(event, false) />
            </div>
        </fieldset>
    }
}

/// A line chart with gaps, optional checkpoint annotations and keyboard point inspection.
#[component]
pub fn LineChart(
    #[prop(into)] points: Signal<Vec<ChartPoint>>,
    #[prop(into)] label: String,
    #[prop(optional, into)] description: Option<String>,
    #[prop(optional, into)] options: Signal<ChartOptions>,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] series: Signal<Vec<LineSeries>>,
    #[prop(optional, into)] series_label: Option<String>,
    #[prop(optional)] data_summary: Option<ChildrenFn>,
    #[prop(optional)] series_symbol: LegendSymbol,
    #[prop(optional, into)] legend: Option<Signal<LegendPlacement>>,
    #[prop(optional)] range: Option<ChartRangeOptions>,
) -> impl IntoView {
    chart(
        points,
        label,
        description,
        options,
        class,
        Kind::Line,
        series,
        series_label,
        series_symbol,
        legend,
        data_summary,
        range,
    )
}

/// A column chart with support for both positive and negative values.
#[component]
pub fn ColumnChart(
    #[prop(into)] points: Signal<Vec<ChartPoint>>,
    #[prop(into)] label: String,
    #[prop(optional, into)] description: Option<String>,
    #[prop(optional, into)] options: Signal<ChartOptions>,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] legend: Option<Signal<LegendPlacement>>,
    #[prop(optional)] legend_symbol: LegendSymbol,
    #[prop(optional)] range: Option<ChartRangeOptions>,
) -> impl IntoView {
    chart(
        points,
        label,
        description,
        options,
        class,
        Kind::Column,
        Signal::default(),
        None,
        legend_symbol,
        legend,
        None,
        range,
    )
}

#[derive(Serialize)]
struct ClientFrame<'a> {
    #[serde(flatten)]
    frame: &'a Frame,
    extra: &'a [ExtraLine],
    series_label: Option<String>,
    curve: LineCurve,
    fill: bool,
    line_width: f64,
    radius: f64,
    entry_ms: u32,
    update_ms: u32,
    interactive: bool,
    hover_dot: bool,
    annotation_snap_px: u8,
    column_entry: ColumnEntry,
    column_values: bool,
    column_highlight: bool,
}

fn chart(
    points: Signal<Vec<ChartPoint>>,
    label: String,
    description: Option<String>,
    options: Signal<ChartOptions>,
    class: String,
    kind: Kind,
    series: Signal<Vec<LineSeries>>,
    series_label: Option<String>,
    series_symbol: LegendSymbol,
    legend: Option<Signal<LegendPlacement>>,
    data_summary: Option<ChildrenFn>,
    range: Option<ChartRangeOptions>,
) -> AnyView {
    let explicit_legend = legend.is_some();
    let legend = legend.unwrap_or_default();
    let primary_name = StoredValue::new(series_label.unwrap_or_else(|| label.clone()));
    let primary_symbol = StoredValue::new(series_symbol);
    let full = Memo::new(move |_| {
        points.with(|points| {
            series
                .with(|series| options.with(|options| chart_layout(points, series, options, kind)))
        })
    });
    let range_enabled = range.is_some();
    let minimum = range.as_ref().map_or(1, |range| range.minimum_points);
    let selection = RwSignal::new(range.as_ref().and_then(|range| range.initial));
    let layout = Memo::new(move |_| {
        let full = full.read();
        let count = full.primary.marks.len();
        if !range_enabled || count == 0 {
            return full.clone();
        }
        let (start, end) = range_indices(selection.get(), count, minimum);
        if start == 0 && end + 1 == count {
            return full.clone();
        }
        let keys = full.primary.marks[start..=end]
            .iter()
            .map(|mark| mark.key.as_str())
            .collect::<HashSet<_>>();
        let filter = |points: &[ChartPoint]| {
            points
                .iter()
                .filter(|point| keys.contains(point.key.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };
        let primary = points.with(|points| filter(points));
        let extra = series.with(|series| {
            series
                .iter()
                .map(|line| LineSeries {
                    points: filter(&line.points),
                    ..line.clone()
                })
                .collect::<Vec<_>>()
        });
        options.with(|options| chart_layout(&primary, &extra, options, kind))
    });
    let prepared = Memo::new(move |_| layout.read().primary.clone());
    let spec = move || {
        options.with(|options| {
            layout.with(|layout| {
                serde_json::to_string(&ClientFrame {
                    frame: &layout.primary,
                    extra: &layout.extra,
                    series_label: (!layout.extra.is_empty()).then(|| primary_name.get_value()),
                    curve: options.curve,
                    fill: options.show_fill,
                    line_width: setting(options.line_width, 2.0, 0.0, 20.0),
                    radius: setting(options.column_radius, 3.0, 0.0, 30.0),
                    entry_ms: options.entry_ms,
                    update_ms: options.update_ms,
                    interactive: options.interactive,
                    hover_dot: options.show_hover_dot,
                    annotation_snap_px: options.annotation_snap_px,
                    column_entry: options.column_entry,
                    column_values: options.show_column_values,
                    column_highlight: options.show_column_highlight,
                })
                .expect("chart frame is serializable")
            })
        })
    };
    let fallback = move || {
        options.with(|options| prepared.with(|frame| {
        let (line, area) = if kind == Kind::Line { paths(frame, options.curve) } else { (String::new(), String::new()) };
        let line_width = setting(options.line_width, 2.0, 0.0, 20.0);
        let radius = setting(options.column_radius, 3.0, 0.0, 30.0);
        let markers = frame.marks.iter().map(|mark| {
            view! {
                {mark.y.filter(|_| kind == Kind::Column).map(|y| view! {
                    <rect class="ak-chart-column" data-negative=(y > frame.baseline).then_some("") x=mark.x - frame.width / 2.0
                        width=frame.width y=y.min(frame.baseline) height=(y - frame.baseline).abs() rx=radius />
                })}
                {mark.y.filter(|_| mark.dot).map(|y| view! {
                    <circle class="ak-chart-dot" cx=mark.x cy=y r="4" />
                })}
            }
        }).collect_view();
        view! {
            <g>
                {frame.zero_visible.then(|| view! {
                    <path class="ak-chart-baseline" d=format!("M0 {}H1000", frame.baseline) />
                })}
                {(kind == Kind::Line).then(|| view! {
                    {options.show_fill.then(|| view! { <path class="ak-chart-fill" d=area /> })}
                    {line_strokes(line, line_width, frame.projection_x)}
                })}
                {markers}
            </g>
        }
    }))
    };
    let extra_paths = move || {
        layout.with(|layout| options.with(|options| {
        layout.extra.iter().map(|line| {
            let (stroke, area) = paths(&line.frame, options.curve);
            view! {
                <g style:--ak-chart-color=line.color.clone()
                    style:--ak-chart-fill-opacity=line.fill_opacity.map(|value| value.to_string())
                    style:--ak-chart-fill-gradient=line.fill_gradient.clone()>
                    {line.fill.then(|| view! { <path class="ak-chart-fill" d=area /> })}
                    {line_strokes(stroke, line.line_width, line.frame.projection_x)}
                    {line.frame.marks.iter().filter_map(|mark| mark.y.filter(|_| mark.dot).map(|y| view! {
                        <circle class="ak-chart-dot" cx=mark.x cy=y r="4" />
                    })).collect_view()}
                </g>
            }
        }).collect_view()
    }))
    };
    let annotations = move || {
        layout.with(|layout| {
            layout
                .primary
                .marks
                .iter()
                .chain(layout.extra.iter().flat_map(|line| &line.frame.marks))
                .filter_map(|mark| {
                    mark.marker.map(|y| view! {
            <span class="ak-chart-annotation" data-emphasis=mark.emphasis_marker.then_some("") data-label=mark.marker_label.clone() data-end=(mark.x > WIDTH * 0.9).then_some("") style:left=format!("{}%", mark.x / WIDTH * 100.0)
                style:top=format!("{}%", y / HEIGHT * 100.0)></span>
        })
                })
                .collect_view()
        })
    };
    let column_values = move || {
        (kind == Kind::Column && options.read().show_column_values).then(|| {
            prepared.with(|frame| {
                frame
                    .marks
                    .iter()
                    .filter(|mark| !mark.is_zero)
                    .filter_map(|mark| {
                        mark.y.map(|y| view! {
                    <span class="ak-chart-column-value" data-negative=(y > frame.baseline).then_some("")
                        style:left=format!("{}%", (mark.x - frame.width / 2.0) / WIDTH * 100.0)
                        style:--ak-column-label-width=format!("{}%", frame.width / WIDTH * 100.0)
                        style:top=format!("{}%", y.min(frame.baseline) / HEIGHT * 100.0)
                        style:--ak-column-label-height=format!("{}%", (y - frame.baseline).abs() / HEIGHT * 100.0)
                        style:--ak-column-characters=mark.value.chars().count().to_string()
                    ><span>{mark.value.clone()}</span></span>
                })
                    })
                    .collect_view()
            })
        })
    };
    let y_axis = move || {
        prepared.with(|frame| {
            frame.ticks.iter().map(|(y, label)| view! {
        <span style:inset-block-start=format!("{}%", y / HEIGHT * 100.0)>{label.clone()}</span>
    }).collect_view()
        })
    };
    let x_axis = move || {
        let count = usize::from(options.read().x_axis.ticks.min(12));
        prepared.with(|frame| {
            let tick = |mark: &Mark| view! { <span style:left=format!("{}%",mark.x / WIDTH * 100.0)>{mark.axis_label.clone()}</span> };
            if options.read().explicit_axis_labels {
                return frame.marks.iter().filter(|mark| !mark.axis_label.is_empty()).map(tick).collect_view();
            }
            let count = count.min(frame.marks.len());
            let mut seen = HashSet::new();
            (0..count).filter_map(|index| {
                let ratio = index as f64 / count.saturating_sub(1).max(1) as f64;
                let mark = if options.read().numeric_key_spacing {
                    frame.marks.iter().min_by(|a,b| (a.x-ratio*WIDTH).abs().total_cmp(&(b.x-ratio*WIDTH).abs()))?
                } else {
                    &frame.marks[index * (frame.marks.len() - 1) / count.saturating_sub(1).max(1)]
                };
                if !seen.insert(&mark.key) { return None; }
                Some(tick(mark))
            }).collect_view()
        })
    };
    let table = move || {
        layout.with(|layout| layout.primary.marks.iter().enumerate().map(|(index, mark)| {
        let details = std::iter::once(mark).map(|mark| (None, mark)).chain(
            layout.extra.iter().map(|line| (Some(line.label.as_str()), &line.frame.marks[index]))
        ).filter_map(|(label, mark)| {
            let text = mark.annotation.iter().chain(mark.detail.iter()).cloned().collect::<Vec<_>>().join(" · ");
            (!text.is_empty()).then(|| label.map_or(text.clone(), |label| format!("{label}: {text}")))
        }).collect::<Vec<_>>().join(" · ");
        view! {
            <tr><th scope="row">{mark.label.clone()}</th><td>{mark.value.clone()}</td>
                {layout.extra.iter().map(|line| view! { <td>{line.frame.marks[index].value.clone()}</td> }).collect_view()}
                <td>{details}</td></tr>
        }
    }).collect_view())
    };
    let table_head = move || {
        view! {
            <tr>
                <th scope="col">"Category"</th>
                <th scope="col">{move || if layout.read().extra.is_empty() { "Value".into() } else { primary_name.get_value() }}</th>
                {move || layout.with(|layout| layout.extra.iter().map(|line| view! { <th scope="col">{line.label.clone()}</th> }).collect_view())}
                <th scope="col">"Details"</th>
            </tr>
        }
    };
    let legend_items = Memo::new(move |_| {
        layout.with(|layout| {
            std::iter::once(LegendItem {
                label: primary_name.get_value(),
                color: options.read().color.clone(),
                symbol: primary_symbol.get_value(),
            })
            .chain(layout.extra.iter().map(|line| LegendItem {
                label: line.label.clone(),
                color: line.color.clone(),
                symbol: line.symbol.clone(),
            }))
            .collect()
        })
    });
    let show_table =
        Memo::new(move |_| options.read().show_data_table && !prepared.read().marks.is_empty());
    let show_legend = Memo::new(move |_| {
        (explicit_legend || !layout.read().extra.is_empty())
            && *legend.read() != LegendPlacement::Hidden
    });
    let label_for_table = label.clone();
    let label_for_plot = label.clone();
    view! {
        <figure class=format!("ak-chart {class}") aria-label=label data-ak-chart=kind.name()
            data-ak-frame=spec
            style:--ak-chart-color=move || options.read().color.clone()
            style:--ak-chart-annotation=move || options.read().annotation_color.clone()
            style:--ak-chart-negative=move || options.read().negative_color.clone()
            style:--ak-chart-column-opacity=move || setting(options.read().column_opacity, 0.75, 0.0, 1.0).to_string()
            style:--ak-chart-height=move || format!("{}px", options.read().height.max(80))>
            {description.map(|text| view! { <figcaption>{text}</figcaption> })}
            <div class=move || format!("ak-chart-legend-layout {}", legend.read().class())
                data-ak-chart-legend-layout="" data-legend=move || legend.read().name()>
            <div class="ak-chart-layout">
                {move || options.read().y_axis.title.clone().map(|title| view! { <span class="ak-chart-y-title">{title}</span> })}
                <div class="ak-chart-y-axis" aria-hidden="true">{y_axis}</div>
                <div class="ak-chart-content">
                    <div class="ak-chart-plot" data-ak-plot="" role="group" aria-label=label_for_plot>
                        {(kind == Kind::Column).then(|| view! {
                            <div class="ak-chart-column-highlight" data-ak-column-highlight="" aria-hidden="true" hidden></div>
                        })}
                        <div class="ak-chart-bands" aria-hidden="true">
                            {move || prepared.with(|frame| {
                                let domain = frame.marks.first().zip(frame.marks.last()).and_then(|(a,b)| {
                                    Some((a.key.parse::<f64>().ok()?, b.key.parse::<f64>().ok()?))
                                });
                                options.with(|options| options.bands.iter().enumerate().filter_map(|(i, band)| {
                                    let (first,last) = domain?;
                                    let start = band.start.max(first);
                                    let end = band.end.min(last);
                                    if end <= start || last <= first {return None;}
                                    Some(view! { <span data-ak-band-start=start data-ak-band-end=end style:left=format!("{}%", 0.4 + 99.2*(start-first)/(last-first))
                                        style:width=format!("{}%", 99.2*(end-start)/(last-first))
                                        style:--ak-band-color=band.color.clone()><b style:top=format!("{}rem", 1.2 + (i%3) as f64)>{band.label.clone()}</b></span> })
                                }).collect_view())
                            })}
                        </div>
                        <svg viewBox="0 0 1000 300" preserveAspectRatio="none" aria-hidden="true">
                            <g class="ak-chart-grid">
                                {move || options.read().show_grid.then(|| prepared.with(|frame| frame.ticks.iter().map(|(y, _)| view! {
                                    <path d=format!("M0 {y}H1000") />
                                }).collect_view()))}
                            </g>
                            <g data-ak-static="">{fallback}{extra_paths}</g>
                            <g data-ak-series="" data-ak-owned=""></g>
                        </svg>
                        {move || prepared.read().projection_x.filter(|x| *x > 0.0).zip(options.read().projection_label.clone()).map(|(x, label)| view! {
                            <span class="ak-chart-boundary" style:left=format!("{}%", x / 10.0)><span>{label}</span></span>
                        })}
                        <div data-ak-static-annotations="" aria-hidden="true">{column_values}{annotations}</div>
                        <div data-ak-annotations="" data-ak-owned="" aria-hidden="true"></div>
                        <span class="ak-chart-empty">
                            {move || layout.with(|layout| (!layout.primary.marks.iter().chain(layout.extra.iter().flat_map(|line| &line.frame.marks)).any(|mark| mark.y.is_some() || mark.marker.is_some()))
                                .then(|| options.read().empty_message.clone()))}
                        </span>
                        <div class="ak-chart-guide" data-ak-guide="" hidden></div>
                        {(kind == Kind::Line).then(|| view! {
                            <span class="ak-chart-hover-dot" data-ak-hover-dot="" aria-hidden="true" hidden></span>
                        })}
                        <div class="ak-tooltip ak-chart-tooltip" data-ak-tooltip="" data-ak-owned="" aria-hidden="true" hidden></div>
                        <span class="ak-visually-hidden" data-ak-chart-status="" data-ak-owned="" role="status"></span>
                    </div>
                    <div class="ak-chart-x-axis" data-explicit=move || options.read().explicit_axis_labels.then_some("") aria-hidden="true">{x_axis}</div>
                    {move || options.read().x_axis.title.clone().map(|title| view! { <span class="ak-chart-x-title">{title}</span> })}
                </div>
            </div>
            {move || show_legend.get().then(|| view! { <ChartLegend items=legend_items /> })}
            </div>
            {range.map(|range| range_picker(full, selection, range, options))}
            {move || show_table.get().then(|| view! {
                <details class="ak-chart-data">
                    <summary>"View chart data"</summary>
                    {data_summary.as_ref().map(|summary| summary())}
                    <Table label=label_for_table.clone()
                        options=TableOptions { header: TableHeader::Plain, density: TableDensity::Compact, framed: false, ..Default::default() }
                        head=table_head>
                        {table}
                    </Table>
                </details>
            })}
        </figure>
    }.into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forecast_dates_keep_calendar_spacing_and_the_projection_boundary() {
        let points = ["100", "101", "110"].map(|day| ChartPoint::new(day, day, 1.0));
        let options = ChartOptions {
            numeric_key_spacing: true,
            projected_after: Some("101".into()),
            ..Default::default()
        };
        let prepared = frame(&points, &options, Kind::Line, (0.0, 2.0));
        let x = |i: usize| prepared.marks[i].x;
        assert!(((x(1) - x(0)) / (x(2) - x(0)) - 0.1).abs() < 1e-8);
        assert_eq!(prepared.projection_x, Some(x(1)));
        assert!(
            frame(&[], &options, Kind::Line, (0.0, 1.0))
                .projection_x
                .is_none()
        );
    }

    #[test]
    fn gaps_and_annotations_survive_layout() {
        let options = ChartOptions::default();
        let mut missing = ChartPoint::new("b", "B", Some(f64::NAN));
        missing.annotation = Some(ChartAnnotation {
            label: "Checkpoint".into(),
            value: 3.0,
        });
        let data = [
            ChartPoint::new("a", "A", -2.0),
            missing,
            ChartPoint::new("c", "C", 5.0),
        ];
        let layout = frame(
            &data,
            &options,
            Kind::Line,
            domain(&data, &options, Kind::Line),
        );
        assert!(layout.marks[0].y.unwrap() > layout.baseline);
        assert!(layout.marks[1].y.is_none());
        assert!(layout.marks[1].marker.is_some());
        assert_eq!(paths(&layout, LineCurve::Smooth).0.matches('M').count(), 2);
    }

    #[test]
    fn empty_and_extreme_domains_produce_finite_coordinates() {
        let options = ChartOptions::default();
        for values in [
            vec![],
            vec![
                ChartPoint::new("a", "A", -f64::MAX),
                ChartPoint::new("b", "B", f64::MAX),
            ],
        ] {
            let layout = frame(
                &values,
                &options,
                Kind::Column,
                domain(&values, &options, Kind::Column),
            );
            assert!(layout.baseline.is_finite());
            assert!(layout.ticks.iter().all(|(y, _)| y.is_finite()));
            assert!(layout.marks.iter().all(|mark| mark.y.unwrap().is_finite()));
        }
    }
}
