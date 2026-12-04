use leptos::prelude::*;

/// Built-in chart legend placement. Custom adds the given class to the chart's legend layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LegendPlacement {
    Hidden,
    Top,
    Left,
    Right,
    #[default]
    Bottom,
    Custom(String),
}

impl LegendPlacement {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Custom(_) => "custom",
        }
    }

    pub(crate) fn class(&self) -> &str {
        match self {
            Self::Custom(class) => class,
            _ => "",
        }
    }
}

/// Visual marker rendered immediately before a legend entry's label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LegendSymbol {
    #[default]
    Circle,
    Square,
    Line,
    /// A glyph or other short string rendered in the series color.
    Icon(String),
    /// A URL for a decorative image or SVG logo.
    Image(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegendItem {
    pub label: String,
    pub color: String,
    pub symbol: LegendSymbol,
}

impl LegendItem {
    pub fn new(label: impl Into<String>, color: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            color: color.into(),
            symbol: LegendSymbol::default(),
        }
    }
}

/// A standalone legend for custom chart layouts or externally rendered graphs.
#[component]
pub fn ChartLegend(
    #[prop(into)] items: Signal<Vec<LegendItem>>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <ul class=format!("ak-chart-legend {class}") role="list" aria-label="Legend">
            {move || items.get().into_iter().map(|item| {
                let symbol = match item.symbol {
                    LegendSymbol::Circle => view! { <i data-shape="circle"></i> }.into_any(),
                    LegendSymbol::Square => view! { <i data-shape="square"></i> }.into_any(),
                    LegendSymbol::Line => view! { <i data-shape="line"></i> }.into_any(),
                    LegendSymbol::Icon(icon) => view! { <span data-shape="icon">{icon}</span> }.into_any(),
                    LegendSymbol::Image(url) => view! { <img data-shape="image" src=url alt="" /> }.into_any(),
                };
                view! {
                    <li>
                        <span class="ak-chart-legend-symbol" aria-hidden="true" style:--ak-legend-color=item.color>{symbol}</span>
                        <span>{item.label}</span>
                    </li>
                }
            }).collect_view()}
        </ul>
    }
}
