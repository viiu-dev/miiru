use std::collections::HashSet;

use leptos::prelude::*;

use crate::{
    ChartLegend, LegendItem, LegendPlacement, LegendSymbol, Table, TableDensity, TableHeader,
    TableOptions,
};

#[derive(Clone, Debug, PartialEq)]
pub struct PieSlice {
    pub key: String,
    pub label: String,
    pub value: f64,
    /// Optional CSS color. Unset slices use the theme palette.
    pub color: Option<String>,
    pub symbol: LegendSymbol,
    pub detail: Option<String>,
}

impl PieSlice {
    pub fn new(key: impl Into<String>, label: impl Into<String>, value: f64) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            value,
            color: None,
            symbol: LegendSymbol::default(),
            detail: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PieOptions {
    /// CSS size for the plot, constrained to the available width.
    pub size: String,
    /// Inner radius as a fraction of the outer radius, clamped to 0–0.9.
    pub hole: f64,
    /// Degrees clockwise from 12 o'clock.
    pub start_angle: f64,
    /// Gap measured in degrees at the outer rim and converted to a constant-width divider.
    /// Narrow slices and small holes may limit the effective gap.
    pub gap_degrees: f64,
    /// Rounded contour width in SVG units. Zero uses sharp edges.
    pub rounding: f64,
    /// Extra contour width in SVG units on hover and keyboard focus.
    pub hover_growth: f64,
    pub entry_ms: u32,
    pub hover_ms: u32,
    pub interactive: bool,
    pub legend: LegendPlacement,
    pub show_data_table: bool,
    pub unit: String,
    pub precision: u8,
    pub format_value: Option<fn(f64) -> String>,
    pub empty_message: String,
}

impl Default for PieOptions {
    fn default() -> Self {
        Self {
            size: "17rem".into(),
            hole: 0.0,
            start_angle: 0.0,
            gap_degrees: 6.0,
            rounding: 2.8,
            hover_growth: 4.0,
            entry_ms: 700,
            hover_ms: 180,
            interactive: true,
            legend: LegendPlacement::Bottom,
            show_data_table: true,
            unit: String::new(),
            precision: 1,
            format_value: None,
            empty_message: "No data".into(),
        }
    }
}

const PALETTE: [&str; 6] = [
    "accent",
    "success",
    "warning",
    "danger",
    "secondary",
    "muted",
];
const RADIUS: f64 = 40.0;

fn bounded(value: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, max)
    } else {
        0.0
    }
}

fn arc_point(radius: f64, angle: f64) -> String {
    let (sin, cos) = angle.to_radians().sin_cos();
    format!("{:.6},{:.6}", 50.0 + radius * sin, 50.0 - radius * cos)
}

fn circle(radius: f64, angle: f64, clockwise: bool) -> String {
    let start = arc_point(radius, angle);
    let end = arc_point(radius, angle + 180.0);
    let direction = u8::from(clockwise);
    format!(
        "M{start}A{radius},{radius} 0 0 {direction} {end}A{radius},{radius} 0 0 {direction} {start}Z"
    )
}

fn sector(start: f64, sweep: f64, hole: f64, gap: f64, rounding: f64) -> (String, f64) {
    if sweep >= 360.0 {
        let mut path = circle(RADIUS, start, true);
        if hole > 0.0 {
            path.push_str(&circle(hole, start, false));
        }
        return (path, 0.0);
    }

    let half_sweep = (sweep / 2.0).to_radians();
    let narrow = half_sweep.sin();
    let limiting_radius = if hole > 0.0 { hole } else { RADIUS };
    let max_inset = limiting_radius * narrow * 0.85;
    let rounding = rounding.min(max_inset).min((RADIUS - hole) * 0.4);
    let offset = (gap + rounding / 2.0).min(max_inset);
    let outer = RADIUS - rounding / 2.0;
    let outer_trim = (offset / outer).asin().to_degrees();
    let end = start + sweep;
    let outer_start = arc_point(outer, start + outer_trim);
    let outer_end = arc_point(outer, end - outer_trim);
    let outer_large = u8::from(sweep - 2.0 * outer_trim > 180.0);
    let outline = format!("M{outer_start}A{outer},{outer} 0 {outer_large} 1 {outer_end}");

    // Intersect circles with parallel offsets from the two boundary rays. Both rims
    // then meet the same straight divider instead of trimming by the same angle.
    if hole > 0.0 {
        let inner = hole + rounding / 2.0;
        let inner_trim = (offset / inner).asin().to_degrees();
        let inner_large = u8::from(sweep - 2.0 * inner_trim > 180.0);
        let inner_end = arc_point(inner, end - inner_trim);
        let inner_start = arc_point(inner, start + inner_trim);
        return (
            format!("{outline}L{inner_end}A{inner},{inner} 0 {inner_large} 0 {inner_start}Z"),
            rounding,
        );
    }

    // A half circle has parallel end rays on a common line, with no apex.
    if (sweep - 180.0).abs() < 1e-8 {
        return (format!("{outline}Z"), rounding);
    }
    // The offset edges meet on the interior bisector, forming a concave notch for major sectors.
    let apex = arc_point(offset / narrow, start + sweep / 2.0);
    (format!("{outline}L{apex}Z"), rounding)
}

#[derive(Clone, PartialEq)]
struct Wedge {
    key: String,
    label: String,
    value: String,
    share: String,
    color: String,
    symbol: LegendSymbol,
    detail: Option<String>,
    path: String,
    edge: String,
}

fn wedges(slices: &[PieSlice], options: &PieOptions) -> Vec<Wedge> {
    let mut seen = HashSet::new();
    let slices = slices
        .iter()
        .filter(|slice| slice.value.is_finite() && slice.value > 0.0 && seen.insert(&slice.key))
        .collect::<Vec<_>>();
    let scale = slices.iter().map(|slice| slice.value).fold(0.0, f64::max);
    let total: f64 = slices.iter().map(|slice| slice.value / scale).sum();
    let hole = RADIUS * bounded(options.hole, 0.9);
    let mut angle = start_angle(options);
    slices
        .iter()
        .enumerate()
        .filter_map(|(index, slice)| {
            let share = (slice.value / scale) / total;
            let sweep = 360.0 * share;
            if sweep < f64::EPSILON {
                return None;
            }
            let sweep = if slices.len() == 1 { 360.0 } else { sweep };
            let half_gap = RADIUS
                * (bounded(options.gap_degrees, 45.0) / 2.0)
                    .to_radians()
                    .sin();
            let (path, edge) = sector(angle, sweep, hole, half_gap, bounded(options.rounding, 8.0));
            angle += sweep;
            let precision = usize::from(options.precision.min(8));
            let value = options.format_value.map_or_else(
                || format!("{:.*}{}", precision, slice.value, options.unit),
                |format| format(slice.value),
            );
            Some(Wedge {
                key: slice.key.clone(),
                label: slice.label.clone(),
                value,
                share: format!("{:.1}%", 100.0 * share),
                color: slice
                    .color
                    .clone()
                    .unwrap_or_else(|| format!("var(--ak-{})", PALETTE[index % PALETTE.len()])),
                symbol: slice.symbol.clone(),
                detail: slice.detail.clone(),
                path,
                edge: edge.to_string(),
            })
        })
        .collect()
}

fn start_angle(options: &PieOptions) -> f64 {
    if options.start_angle.is_finite() {
        options.start_angle.rem_euclid(360.0)
    } else {
        0.0
    }
}

/// SVG pie or donut with a data table, optional legend, and browser-enhanced inspection.
#[component]
pub fn PieChart(
    #[prop(into)] slices: Signal<Vec<PieSlice>>,
    #[prop(into)] label: String,
    #[prop(optional, into)] description: Option<String>,
    #[prop(optional, into)] options: Signal<PieOptions>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let data =
        Memo::new(move |_| slices.with(|slices| options.with(|options| wedges(slices, options))));
    let legend_items = Memo::new(move |_| {
        data.with(|wedges| {
            wedges
                .iter()
                .map(|wedge| LegendItem {
                    label: wedge.label.clone(),
                    color: wedge.color.clone(),
                    symbol: wedge.symbol.clone(),
                })
                .collect()
        })
    });
    let table_label = label.clone();
    let interactive = Memo::new(move |_| options.read().interactive);
    view! {
        <figure class=format!("ak-pie {class}") aria-label=label data-ak-pie=""
            data-entry-ms=move || options.read().entry_ms
            style:--ak-pie-start=move || format!("{}deg", start_angle(&options.read()))
            style:--ak-pie-size=move || options.read().size.clone()
            style:--ak-pie-grow=move || bounded(options.read().hover_growth, 10.0).to_string()
            style:--ak-pie-hover-time=move || format!("{}ms", options.read().hover_ms)>
            {description.map(|text| view! { <figcaption>{text}</figcaption> })}
            <div class=move || format!("ak-chart-legend-layout {}", options.read().legend.class())
                data-legend=move || options.read().legend.name()>
                <div class="ak-pie-plot" data-ak-pie-plot="">
                    <svg viewBox="0 0 100 100" role="group" aria-label="Slices">
                        {move || {
                            let interactive = interactive.get();
                            data.with(|wedges| wedges.iter().map(|wedge| {
                                let heading = format!("{}: {} ({})", wedge.label, wedge.value, wedge.share);
                                let accessible_name = wedge.detail.as_ref().map_or_else(|| heading.clone(), |detail| format!("{heading}. {detail}"));
                                view! {
                                    <path class="ak-pie-slice" d=wedge.path.clone() role="img"
                                        data-ak-pie-slice=interactive.then(|| wedge.key.clone())
                                        data-heading=heading data-detail=wedge.detail.clone()
                                        tabindex=interactive.then_some("0") aria-label=accessible_name
                                        fill-rule="evenodd" stroke-linejoin="round"
                                        style:--ak-pie-color=wedge.color.clone() style:--ak-pie-edge=wedge.edge.clone() />
                                }
                            }).collect_view())
                        }}
                    </svg>
                    {move || data.read().is_empty().then(|| view! { <p class="ak-chart-empty">{options.read().empty_message.clone()}</p> })}
                </div>
                {move || (!data.read().is_empty() && options.read().legend != LegendPlacement::Hidden)
                    .then(|| view! { <ChartLegend items=legend_items /> })}
            </div>
            <span class="ak-tooltip" data-ak-tooltip-surface="" data-ak-pie-tooltip="" data-ak-owned="" aria-hidden="true" hidden></span>
            {move || (options.read().show_data_table && !data.read().is_empty()).then(|| {
                let label = table_label.clone();
                view! {
                    <details class="ak-chart-data">
                        <summary>"View chart data"</summary>
                        <Table label=label options=TableOptions { header: TableHeader::Plain, density: TableDensity::Compact, framed: false, ..Default::default() }
                            head=|| view! { <tr><th scope="col">"Category"</th><th scope="col">"Value"</th><th scope="col">"Share"</th><th scope="col">"Details"</th></tr> }>
                            {move || data.with(|wedges| wedges.iter().map(|wedge| view! {
                                <tr><th scope="row">{wedge.label.clone()}</th><td>{wedge.value.clone()}</td>
                                    <td>{wedge.share.clone()}</td><td>{wedge.detail.clone()}</td></tr>
                            }).collect_view())}
                        </Table>
                    </details>
                }
            })}
        </figure>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn donut_cut_edges_use_the_same_offset_at_both_radii() {
        let (path, rounding) = sector(0.0, 90.0, 24.0, 2.0, 2.8);
        let x = |point: &str| point.split_once(',').unwrap().0.parse::<f64>().unwrap();
        let outer_start = path[1..].split('A').next().unwrap();
        let inner_start = path
            .split_whitespace()
            .last()
            .unwrap()
            .trim_end_matches('Z');
        assert!((x(outer_start) - 53.4).abs() < 1e-6);
        assert!((x(outer_start) - x(inner_start)).abs() < 1e-6);
        assert_eq!(rounding, 2.8);
    }
}
