use leptos::{ev::MouseEvent, html, prelude::*};

#[derive(Clone)]
pub struct NavItem {
    pub key: String,
    pub label: String,
    pub href: String,
    pub icon: Option<fn() -> AnyView>,
}

impl NavItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            href: href.into(),
            icon: None,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: fn() -> AnyView) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NavMotion {
    pub follow_hover: bool,
    pub entry_ms: u32,
    pub transition_ms: u32,
}

impl Default for NavMotion {
    fn default() -> Self {
        Self {
            follow_hover: true,
            entry_ms: 125,
            transition_ms: 180,
        }
    }
}

/// Vertical navigation links with a moving pill. Use real hrefs for full-page or client routing.
#[component]
pub fn NavList(
    items: Vec<NavItem>,
    #[prop(into)] current: Signal<String>,
    #[prop(into)] label: String,
    #[prop(optional)] motion: NavMotion,
    #[prop(optional)] icons_only: bool,
    /// Keep the active page's background visible while the moving pill is elsewhere.
    #[prop(default = true.into(), into)]
    persistent_highlight: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    navigation(
        items,
        current,
        label,
        motion,
        class,
        "pill",
        icons_only,
        persistent_highlight,
    )
}

/// Horizontal navigation links with a moving underline, for report or settings subpages.
#[component]
pub fn UnderlineNav(
    items: Vec<NavItem>,
    #[prop(into)] current: Signal<String>,
    #[prop(into)] label: String,
    #[prop(optional)] motion: NavMotion,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    navigation(
        items,
        current,
        label,
        motion,
        class,
        "underline",
        false,
        true.into(),
    )
}

/// A vertical action list that uses the same moving pill as NavList.
/// Supply NavActionItem children and mark the active item as current.
#[component]
pub fn NavActionList(
    children: Children,
    #[prop(into)] label: String,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    navigation_list(
        children(),
        label,
        NavMotion {
            follow_hover: false,
            ..NavMotion::default()
        },
        class,
        "pill",
        true.into(),
        true,
    )
}

/// A native button for activating an item in a NavActionList.
#[component]
pub fn NavActionItem(
    #[prop(into)] label: String,
    #[prop(into)] current: Signal<bool>,
    #[prop(optional, into)] icon: Option<ViewFn>,
    on_press: Callback<MouseEvent>,
) -> impl IntoView {
    view! {
        <li>
            <button type="button" data-ak-nav-item=""
                aria-current=move || current.get().then_some("true")
                on:click=move |event| on_press.run(event)>
                {icon.map(|icon| view! {
                    <span class="ak-nav-icon" aria-hidden="true">{icon.run()}</span>
                })}
                <span>{label}</span>
            </button>
        </li>
    }
}

fn navigation(
    items: Vec<NavItem>,
    current: Signal<String>,
    label: String,
    motion: NavMotion,
    class: String,
    variant: &'static str,
    icons_only: bool,
    persistent_highlight: Signal<bool>,
) -> impl IntoView {
    let items = items
        .into_iter()
        .map(|item| {
            let hide_label = icons_only && item.icon.is_some();
            let title = hide_label.then(|| item.label.clone());
            view! {
                <li>
                    <a href=item.href title=title draggable="false" data-ak-nav-item=""
                        aria-current=move || (current.read().as_str() == item.key).then_some("page")>
                        {item.icon.map(|icon| view! {
                            <span class="ak-nav-icon" aria-hidden="true">{icon()}</span>
                        })}
                        <span class:ak-visually-hidden=hide_label>{item.label}</span>
                    </a>
                </li>
            }
        })
        .collect_view();
    navigation_list(
        items,
        label,
        motion,
        class,
        variant,
        persistent_highlight,
        false,
    )
}

fn navigation_list(
    items: impl IntoView,
    label: String,
    motion: NavMotion,
    class: String,
    variant: &'static str,
    persistent_highlight: Signal<bool>,
    actions: bool,
) -> impl IntoView {
    html::custom(if actions { "div" } else { "nav" })
        .attr("role", actions.then_some("group"))
        .attr("aria-label", label)
        .attr("class", format!("ak-nav {class}"))
        .attr("data-ak-nav", variant)
        .attr("data-ak-nav-actions", actions.then_some(""))
        .attr("data-follow-hover", motion.follow_hover.to_string())
        .attr("data-no-persistent-highlight", move || {
            (!persistent_highlight.get()).then_some("")
        })
        .style(format!(
            "--ak-nav-enter:{}ms;--ak-nav-duration:{}ms",
            motion.entry_ms, motion.transition_ms
        ))
        .child(view! { <ul role="list">{items}</ul> })
}

/// Visibility policy for the children of a navigation item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavBranchVisibility {
    #[default]
    Active,
    Always,
}

/// A navigation link and its optional child links. Keys must be unique across the tree.
#[derive(Clone)]
pub struct NavTreeItem {
    pub item: NavItem,
    pub children: Vec<NavTreeItem>,
    pub visibility: NavBranchVisibility,
}

impl From<NavItem> for NavTreeItem {
    fn from(item: NavItem) -> Self {
        Self {
            item,
            children: Vec::new(),
            visibility: NavBranchVisibility::Active,
        }
    }
}

impl NavTreeItem {
    pub fn with_children(mut self, children: Vec<Self>) -> Self {
        self.children = children;
        self
    }

    pub fn with_visibility(mut self, visibility: NavBranchVisibility) -> Self {
        self.visibility = visibility;
        self
    }
}

/// Hierarchical vertical navigation. The host supplies the current route and real links.
#[component]
pub fn NavTree(
    items: Vec<NavTreeItem>,
    #[prop(into)] current: Signal<String>,
    #[prop(into)] label: String,
    #[prop(optional)] motion: NavMotion,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    navigation_list(
        tree_items(items, current, false, false),
        label,
        motion,
        format!("ak-nav-tree {class}"),
        "pill",
        true.into(),
        false,
    )
}

fn collect_keys(branch: &NavTreeItem, keys: &mut Vec<String>) {
    keys.push(branch.item.key.clone());
    for child in &branch.children {
        collect_keys(child, keys);
    }
}

pub(crate) fn tree_items(
    items: Vec<NavTreeItem>,
    current: Signal<String>,
    outline: bool,
    expand_all: bool,
) -> AnyView {
    items.into_iter().map(|branch| {
        let mut keys = Vec::new();
        collect_keys(&branch, &mut keys);
        let keys = StoredValue::new(keys);
        let key = StoredValue::new(branch.item.key);
        let always = expand_all || branch.visibility == NavBranchVisibility::Always;
        let active = move || current.with(|current| keys.with_value(|keys| keys.iter().any(|key| key == current)));
        let open = move || always || active();
        let has_children = !branch.children.is_empty();
        let toggle_label = format!("Subheadings for {}", branch.item.label);
        let children = has_children.then(|| {
            view! {
                <div class="ak-nav-branch" data-ak-branch="" data-always=always.then_some("")
                    data-open=move || (outline || open()).then_some("") inert=move || !outline && !open()>
                    <div class="ak-nav-branch-inner">
                        <ul role="list">{tree_items(branch.children, current, outline, expand_all)}</ul>
                    </div>
                </div>
            }
        });
        view! {
            <li data-ak-tree-node="" data-active-branch=move || active().then_some("")>
                <a href=branch.item.href draggable="false" data-ak-nav-item=""
                    aria-current=move || current.with(|current| key.with_value(|key| key == current))
                        .then_some(if outline { "location" } else { "page" })>
                    {branch.item.icon.map(|icon| view! { <span class="ak-nav-icon" aria-hidden="true">{icon()}</span> })}
                    <span>{branch.item.label}</span>
                </a>
                {(outline && has_children && !always).then(|| view! {
                    <button type="button" class="ak-outline-toggle" data-ak-outline-toggle=""
                        aria-label=toggle_label aria-expanded="true" hidden>
                        <svg viewBox="0 0 12 12" aria-hidden="true"><path d="m4 2.5 3.5 3.5L4 9.5" /></svg>
                    </button>
                })}
                {children}
            </li>
        }
    }).collect_view().into_any()
}
