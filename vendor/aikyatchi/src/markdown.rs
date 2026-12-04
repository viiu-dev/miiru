use crate::{DocHeading, TableOptions};
use leptos::prelude::*;
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CowStr, Event, Options, Parser, Tag, TagEnd, html,
};
use pulldown_cmark_escape::escape_html;
use std::{borrow::Cow, collections::HashSet, fmt::Write};

#[derive(Clone, Debug)]
pub struct MarkdownOptions {
    pub table: TableOptions,
    /// Accessible label prefix. Tables are numbered in document order.
    pub table_label: String,
    pub visible_table_captions: bool,
    /// Treat the first column of each body row as a header.
    pub table_row_headers: bool,
    pub alerts: bool,
    pub show_alert_icons: bool,
    pub images: bool,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self {
            table: TableOptions::default(),
            table_label: "Table".into(),
            visible_table_captions: false,
            table_row_headers: false,
            alerts: true,
            show_alert_icons: true,
            images: true,
        }
    }
}

/// Styled CommonMark with GitHub tables, alerts, task lists, and strikethrough.
/// Embedded HTML is escaped and link destinations are checked before rendering.
#[component]
pub fn Markdown(
    #[prop(into)] source: Signal<String>,
    #[prop(optional, into)] options: Signal<MarkdownOptions>,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] heading_prefix: Option<String>,
) -> impl IntoView {
    let content = move || {
        source.with(|source| {
            options.with(|options| render_with_headings(source, options, heading_prefix.as_deref()))
        })
    };
    view! { <div class=format!("ak-markdown {class}") inner_html=content></div> }
}

const EXTENSIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);

/// Generate the same heading IDs as `Markdown` with the supplied `heading_prefix`.
pub fn markdown_outline(source: &str, prefix: &str) -> Vec<DocHeading> {
    let mut headings = Vec::new();
    let mut seen = HashSet::new();
    let mut active = None;
    for event in Parser::new_ext(source, EXTENSIONS) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => active = Some((level as u8, String::new())),
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, label)) = &mut active {
                    label.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, label)) = &mut active {
                    label.push(' ');
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some((level, label)) = active.take() else {
                    continue;
                };
                let slug = label
                    .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("-")
                    .to_lowercase();
                let base = format!(
                    "{prefix}{}",
                    if slug.is_empty() { "section" } else { &slug }
                );
                let mut id = base.clone();
                let mut suffix = 2;
                while !seen.insert(id.clone()) {
                    id = format!("{base}-{suffix}");
                    suffix += 1;
                }
                headings.push(DocHeading::new(level, id, label));
            }
            _ => {}
        }
    }
    headings
}

fn alert_aliases(source: &str) -> Cow<'_, str> {
    let mut edits = Vec::new();
    for (event, range) in Parser::new_ext(source, EXTENSIONS).into_offset_iter() {
        if !matches!(event, Event::Start(Tag::BlockQuote(None))) {
            continue;
        }
        let line = source[range.start..].lines().next().unwrap_or_default();
        let Some(body) = line.strip_prefix('>') else {
            continue;
        };
        let marker = body.trim();
        let replacement = match marker {
            "[NOTE]" => "[!NOTE]",
            "[TIP]" => "[!TIP]",
            "[IMPORTANT]" => "[!IMPORTANT]",
            "[WARNING]" => "[!WARNING]",
            "[CAUTION]" | "[ERROR]" | "[!ERROR]" => "[!CAUTION]",
            _ => continue,
        };
        let start = range.start + 1 + body.len() - body.trim_start().len();
        edits.push((start..start + marker.len(), replacement));
    }
    if edits.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut updated = source.to_owned();
    for (range, replacement) in edits.into_iter().rev() {
        updated.replace_range(range, replacement);
    }
    Cow::Owned(updated)
}

fn safe_destination(destination: &str, image: bool) -> bool {
    let value = destination.trim();
    if value.chars().any(|c| c.is_ascii_control()) {
        return false;
    }
    match value.find([':', '/', '?', '#']) {
        Some(index) if value.as_bytes()[index] == b':' => {
            let scheme = &value[..index];
            scheme.eq_ignore_ascii_case("https")
                || scheme.eq_ignore_ascii_case("http")
                || (!image && scheme.eq_ignore_ascii_case("mailto"))
        }
        _ => !image || !value.is_empty(),
    }
}

fn attribute(out: &mut String, name: &str, value: &str) {
    write!(out, " {name}=\"").unwrap();
    escape_html(&mut *out, value).unwrap();
    out.push('"');
}

fn table_start(options: &MarkdownOptions, number: usize) -> String {
    let table = &options.table;
    let title = format!("{} {number}", options.table_label);
    let mut out =
        String::from("<div class=\"ak-table-wrap ak-data-table\" tabindex=\"0\" role=\"region\"");
    attribute(&mut out, "aria-label", &title);
    attribute(&mut out, "data-header", table.header.name());
    attribute(&mut out, "data-density", table.density.name());
    attribute(&mut out, "data-borders", table.borders.name());
    for (name, enabled) in [
        ("data-striped", table.striped),
        ("data-hover-rows", table.hover_rows),
        ("data-sticky-header", table.sticky_header),
        (
            "data-sticky-row-headers",
            table.sticky_row_headers && options.table_row_headers,
        ),
        ("data-framed", table.framed),
    ] {
        if enabled {
            attribute(&mut out, name, "");
        }
    }
    let mut style = String::new();
    if let Some(width) = &table.min_width {
        write!(style, "--ak-table-min-width:{width};").unwrap();
    }
    if let Some(height) = &table.max_height {
        write!(style, "max-block-size:{height};").unwrap();
    }
    if !style.is_empty() {
        attribute(&mut out, "style", &style);
    }
    out.push_str("><table class=\"ak-table\"><caption");
    attribute(
        &mut out,
        "class",
        if options.visible_table_captions {
            "ak-table-caption"
        } else {
            "ak-visually-hidden"
        },
    );
    out.push('>');
    escape_html(&mut out, &title).unwrap();
    out.push_str("</caption>");
    out
}

fn alert_start(kind: BlockQuoteKind, show_icon: bool) -> String {
    let (kind, title) = match kind {
        BlockQuoteKind::Note => ("note", "Note"),
        BlockQuoteKind::Tip => ("tip", "Tip"),
        BlockQuoteKind::Important => ("important", "Important"),
        BlockQuoteKind::Warning => ("warning", "Warning"),
        BlockQuoteKind::Caution => ("caution", "Caution"),
    };
    let icon = if show_icon {
        "<span class=\"ak-markdown-alert-icon\" aria-hidden=\"true\"></span>"
    } else {
        ""
    };
    format!(
        "<blockquote class=\"ak-markdown-alert\" data-alert=\"{kind}\"><p class=\"ak-markdown-alert-title\">{icon}{title}</p>"
    )
}

#[cfg(test)]
fn render(source: &str, options: &MarkdownOptions) -> String {
    render_with_headings(source, options, None)
}

fn render_with_headings(source: &str, options: &MarkdownOptions, prefix: Option<&str>) -> String {
    let source = if options.alerts {
        alert_aliases(source)
    } else {
        Cow::Borrowed(source)
    };
    let extensions = if options.alerts {
        EXTENSIONS | Options::ENABLE_GFM
    } else {
        EXTENSIONS
    };
    let mut table_number = 0;
    let mut alignments = Vec::new();
    let mut header = false;
    let mut column = 0;
    let mut image_stack = Vec::new();
    let mut headings = prefix.map(|prefix| markdown_outline(&source, prefix).into_iter());
    let markup = |s: &'static str| Event::Html(s.into());
    let events = Parser::new_ext(&source, extensions).map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
        Event::Start(Tag::Heading { level, .. }) if headings.is_some() => {
            let id = headings
                .as_mut()
                .and_then(Iterator::next)
                .map(|heading| heading.id.into());
            Event::Start(Tag::Heading {
                level,
                id,
                classes: Vec::new(),
                attrs: vec![("tabindex".into(), Some("-1".into()))],
            })
        }
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let dest_url = if safe_destination(&dest_url, false) {
                dest_url
            } else {
                "#".into()
            };
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            })
        }
        Event::Start(Tag::Image { ref dest_url, .. }) => {
            let enabled = options.images && safe_destination(dest_url, true);
            image_stack.push(enabled);
            if enabled { event } else { markup("") }
        }
        Event::End(TagEnd::Image) if !image_stack.pop().unwrap_or(false) => markup(""),
        Event::Start(Tag::BlockQuote(Some(kind))) => {
            Event::Html(alert_start(kind, options.show_alert_icons).into())
        }
        Event::Start(Tag::Table(columns)) => {
            table_number += 1;
            alignments = columns;
            Event::Html(table_start(options, table_number).into())
        }
        Event::Start(Tag::TableHead) => {
            header = true;
            column = 0;
            markup("<thead><tr>")
        }
        Event::End(TagEnd::TableHead) => {
            header = false;
            // Open the body when its first row appears, including for tables with no body.
            markup("</tr></thead><tbody>")
        }
        Event::Start(Tag::TableRow) => {
            column = 0;
            markup("<tr>")
        }
        Event::End(TagEnd::TableRow) => markup("</tr>"),
        Event::End(TagEnd::Table) => markup("</tbody></table></div>"),
        Event::Start(Tag::TableCell) => {
            let mut cell = if header {
                String::from("<th scope=\"col\"")
            } else if options.table_row_headers && column == 0 {
                String::from("<th scope=\"row\"")
            } else {
                String::from("<td")
            };
            match alignments.get(column) {
                Some(Alignment::Center) => attribute(&mut cell, "data-align", "center"),
                Some(Alignment::Right) => attribute(&mut cell, "data-align", "end"),
                _ => {}
            }
            cell.push('>');
            Event::Html(CowStr::from(cell))
        }
        Event::End(TagEnd::TableCell) => {
            let is_header = header || options.table_row_headers && column == 0;
            column += 1;
            markup(if is_header { "</th>" } else { "</td>" })
        }
        event => event,
    });
    let mut output = String::new();
    html::push_html(&mut output, events);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_alerts_tables_and_quotes_without_rewriting_code() {
        let md = "> [NOTE]\n> Read this\n\n> [!WARNING]\n> Check the details\n\n> A quote\n\n```text\n> [TIP]\n```\n\n| Name | Count |\n| :--- | ---: |\n| **Books** | 4 |";
        let html = render(md, &MarkdownOptions::default());
        assert!(html.contains("data-alert=\"note\""), "{html}");
        assert!(html.contains("data-alert=\"warning\""));
        assert!(html.contains("<blockquote>\n<p>A quote</p>"));
        assert!(html.contains("&gt; [TIP]"));
        assert!(html.contains("class=\"ak-table-wrap ak-data-table\""));
        assert!(html.contains("<th scope=\"col\" data-align=\"end\">Count</th>"));
        assert!(html.contains("<td><strong>Books</strong></td>"));
    }

    #[test]
    fn alert_icons_can_be_hidden_without_removing_titles() {
        let source = "> [!TIP]\n> A useful tip\n\n> A plain quote";
        let default_html = render(source, &MarkdownOptions::default());
        assert_eq!(
            default_html
                .matches("class=\"ak-markdown-alert-icon\"")
                .count(),
            1
        );
        let options = MarkdownOptions {
            show_alert_icons: false,
            ..Default::default()
        };
        let plain_html = render(source, &options);
        assert!(!plain_html.contains("ak-markdown-alert-icon"));
        assert!(plain_html.contains("class=\"ak-markdown-alert-title\">Tip</p>"));
    }

    #[test]
    fn escapes_html_and_filters_link_and_image_schemes() {
        let md = "<script>alert(1)</script>\n\n[unsafe](jav&#97;script:alert%281%29) ![image](data:image/svg+xml,invalid)\n\n[docs](/docs#start)";
        let html = render(md, &MarkdownOptions::default());
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("href=\"javascript:"));
        assert!(!html.contains("<img"));
        assert!(html.contains("href=\"/docs#start\""));
    }
}
