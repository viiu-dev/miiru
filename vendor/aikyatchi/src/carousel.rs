use leptos::prelude::*;

/// Position of the previous and next buttons. `Sides` places one button on each side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CarouselArrows {
    #[default]
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
    Sides,
    Hidden,
}

impl CarouselArrows {
    fn name(self) -> &'static str {
        match self {
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
            Self::BottomRight => "bottom-right",
            Self::BottomLeft => "bottom-left",
            Self::Sides => "sides",
            Self::Hidden => "hidden",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CarouselOptions {
    pub max_width: String,
    pub min_item_width: String,
    pub gap: String,
    pub max_visible: u16,
    pub max_items: Option<usize>,
    /// Items to advance. By default advance one visible page.
    pub step: Option<u16>,
    pub arrows: CarouselArrows,
    pub previous_label: String,
    pub next_label: String,
    pub show_scrollbar: bool,
    pub status_format: String,
}

impl Default for CarouselOptions {
    fn default() -> Self {
        Self {
            max_width: "100%".into(),
            min_item_width: "9rem".into(),
            gap: "1rem".into(),
            max_visible: 6,
            max_items: None,
            step: None,
            arrows: CarouselArrows::TopRight,
            previous_label: "Previous items".into(),
            next_label: "Next items".into(),
            show_scrollbar: false,
            status_format: "Item {first} of {total}".into(),
        }
    }
}

/// Native horizontal scroll-snap shelf. Supply items in display order as direct children.
#[component]
pub fn Carousel(
    #[prop(into)] label: String,
    children: ChildrenFragment,
    #[prop(optional)] options: CarouselOptions,
    #[prop(optional)] previous_icon: Option<Children>,
    #[prop(optional)] next_icon: Option<Children>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let items = children()
        .nodes
        .into_iter()
        .take(options.max_items.unwrap_or(usize::MAX))
        .map(|item| view! { <li>{item}</li> })
        .collect_view();
    let controls = move || {
        view! {
            <button class="ak-carousel-arrow" type="button" data-ak-carousel-prev=""
                aria-label=options.previous_label hidden>
                {previous_icon.map(|icon| icon()).unwrap_or_else(|| view! { <span aria-hidden="true">"‹"</span> }.into_any())}
            </button>
            <button class="ak-carousel-arrow" type="button" data-ak-carousel-next=""
                aria-label=options.next_label hidden>
                {next_icon.map(|icon| icon()).unwrap_or_else(|| view! { <span aria-hidden="true">"›"</span> }.into_any())}
            </button>
        }
    };
    view! {
        <div class=format!("ak-carousel {class}") role="region" aria-roledescription="carousel"
            aria-label=label.clone() data-ak-carousel="" data-status-format=options.status_format data-arrows=options.arrows.name()
            data-hide-scrollbar=(!options.show_scrollbar).then_some("") data-step=options.step
            style:--ak-carousel-width=options.max_width style:--ak-carousel-item=options.min_item_width
            style:--ak-carousel-gap=options.gap style:--ak-carousel-count=options.max_visible.max(1).to_string()>
            {(options.arrows != CarouselArrows::Hidden).then(controls)}
            <ul class="ak-carousel-track" data-ak-carousel-track="" tabindex="0" role="list" aria-label=label.clone()>
                {items}
            </ul>
            <span class="ak-visually-hidden" role="status" data-ak-carousel-status="" data-ak-owned=""></span>
        </div>
    }
}
