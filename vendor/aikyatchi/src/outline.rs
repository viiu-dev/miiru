use crate::{NavItem, NavTreeItem, navigation::tree_items};
use leptos::prelude::*;
use std::collections::HashSet;

/// A document heading in reading order. IDs match the corresponding HTML headings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocHeading {
    pub level: u8,
    pub id: String,
    pub label: String,
}

impl DocHeading {
    pub fn new(level: u8, id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            level: level.clamp(1, 6),
            id: id.into(),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct OutlineOptions {
    /// Keep all heading levels open while tracking the current location.
    pub expand_all: bool,
    /// Follow the reading position. When disabled, the outline tracks fragment links only.
    pub follow_scroll: bool,
    /// Distance from the top of the viewport at which a heading becomes current.
    pub scroll_offset: u16,
    pub transition_ms: u32,
}

impl Default for OutlineOptions {
    fn default() -> Self {
        Self {
            expand_all: false,
            follow_scroll: true,
            scroll_offset: 104,
            transition_ms: 220,
        }
    }
}

fn heading_tree(
    headings: &mut std::iter::Peekable<impl Iterator<Item = DocHeading>>,
    parent: u8,
) -> Vec<NavTreeItem> {
    let mut items = Vec::new();
    while headings
        .peek()
        .is_some_and(|heading| heading.level > parent)
    {
        let heading = headings.next().unwrap();
        let item = NavTreeItem::from(NavItem::new(
            heading.id.clone(),
            heading.label,
            format!("#{}", heading.id),
        ));
        items.push(item.with_children(heading_tree(headings, heading.level)));
    }
    items
}

/// A document's location and heading hierarchy, with native fragment links.
#[component]
pub fn DocumentationOutline(
    #[prop(into)] headings: Signal<Vec<DocHeading>>,
    #[prop(default = "On this page".into(), into)] label: String,
    #[prop(optional, into)] page: Option<String>,
    #[prop(optional, into)] page_href: Option<String>,
    #[prop(optional)] options: OutlineOptions,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! {
        <nav class=format!("ak-nav ak-nav-tree ak-outline {class}") aria-label=label data-ak-outline=""
            data-follow-scroll=options.follow_scroll.to_string() data-scroll-offset=options.scroll_offset
            style:--ak-tree-duration=format!("{}ms", options.transition_ms)>
            {page.map(|page| match page_href {
                Some(href) => view! { <a class="ak-outline-page" href=href>{page}</a> }.into_any(),
                None => view! { <span class="ak-outline-page">{page}</span> }.into_any(),
            })}
            <ul role="list">
                {move || {
                    let mut ids = HashSet::new();
                    let mut headings = headings.get().into_iter().filter(|heading| !heading.id.is_empty() && ids.insert(heading.id.clone())).peekable();
                    // Keep all headings available in the server response. The enhancer owns scroll state.
                    tree_items(heading_tree(&mut headings, 0), String::new().into(), true, options.expand_all)
                }}
            </ul>
        </nav>
    }
}
