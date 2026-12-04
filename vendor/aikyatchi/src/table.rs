use leptos::prelude::*;

/// Background treatment for column headings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableHeader {
    Plain,
    #[default]
    Tinted,
    Accent,
}

impl TableHeader {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Tinted => "tinted",
            Self::Accent => "accent",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl TableDensity {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
            Self::Spacious => "spacious",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableBorders {
    None,
    #[default]
    Rows,
    Grid,
}

impl TableBorders {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Rows => "rows",
            Self::Grid => "grid",
        }
    }
}

/// Scroll and presentation settings for a data table.
#[derive(Clone, Debug)]
pub struct TableOptions {
    pub header: TableHeader,
    pub density: TableDensity,
    pub borders: TableBorders,
    pub striped: bool,
    pub hover_rows: bool,
    pub sticky_header: bool,
    /// Pins the leading row header. Mark it up with `<th scope="row">`.
    pub sticky_row_headers: bool,
    pub framed: bool,
    /// A CSS length, such as `"38rem"`. Wider tables scroll horizontally.
    pub min_width: Option<String>,
    /// A CSS length, such as `"20rem"`, that enables scrolling within a tall table.
    pub max_height: Option<String>,
}

impl Default for TableOptions {
    fn default() -> Self {
        Self {
            header: TableHeader::Tinted,
            density: TableDensity::Comfortable,
            borders: TableBorders::Rows,
            striped: false,
            hover_rows: true,
            sticky_header: false,
            sticky_row_headers: false,
            framed: true,
            min_width: None,
            max_height: None,
        }
    }
}

/// Native data table with configurable styling and full control over row and cell content.
/// Supply header rows in `head` and body rows as children. Use `scope` on header cells.
#[component]
pub fn Table(
    #[prop(into)] label: String,
    #[prop(into)] head: ViewFn,
    children: Children,
    #[prop(optional, into)] foot: Option<ViewFn>,
    #[prop(optional)] visible_caption: bool,
    #[prop(optional, into)] options: Signal<TableOptions>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let region_label = label.clone();
    view! {
        <div class=format!("ak-table-wrap ak-data-table {class}") tabindex="0" role="region" aria-label=region_label
            data-header=move || options.read().header.name()
            data-density=move || options.read().density.name()
            data-borders=move || options.read().borders.name()
            data-striped=move || options.read().striped.then_some("")
            data-hover-rows=move || options.read().hover_rows.then_some("")
            data-sticky-header=move || options.read().sticky_header.then_some("")
            data-sticky-row-headers=move || options.read().sticky_row_headers.then_some("")
            data-framed=move || options.read().framed.then_some("")
            style:max-block-size=move || options.read().max_height.clone()
            style:--ak-table-min-width=move || options.read().min_width.clone()>
            <table class="ak-table">
                <caption class=if visible_caption { "ak-table-caption" } else { "ak-visually-hidden" }>{label}</caption>
                <thead>{head.run()}</thead>
                <tbody>{children()}</tbody>
                {foot.map(|foot| view! { <tfoot>{foot.run()}</tfoot> })}
            </table>
        </div>
    }.into_any()
}
