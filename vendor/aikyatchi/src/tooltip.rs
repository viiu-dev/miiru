use leptos::prelude::*;

/// Where a tooltip opens relative to its trigger. The browser flips it when space runs out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipPlacement {
    #[default]
    Top,
    Right,
    Bottom,
    Left,
}

impl TooltipPlacement {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }
}

/// Automatic dismissal policy. Escape always dismisses an open tooltip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipDismiss {
    #[default]
    Leave,
    After(u32),
    CloseButton,
}

#[derive(Clone, Debug)]
pub struct TooltipOptions {
    pub placement: TooltipPlacement,
    pub dismiss: TooltipDismiss,
    pub keep_open_on_hover: bool,
    pub show_close: bool,
    /// Opens supplemental content on click or tap, including keyboard button activation.
    pub open_on_click: bool,
    pub close_label: String,
}

impl Default for TooltipOptions {
    fn default() -> Self {
        Self {
            placement: TooltipPlacement::Top,
            dismiss: TooltipDismiss::Leave,
            keep_open_on_hover: true,
            show_close: false,
            open_on_click: false,
            close_label: "Close tooltip".into(),
        }
    }
}

/// Wrap one focusable trigger. Use a unique ID and supply `content` for rich, interactive markup.
#[component]
pub fn Tooltip(
    #[prop(into)] id: String,
    children: Children,
    #[prop(optional, into)] text: Signal<String>,
    #[prop(optional)] content: Option<Children>,
    #[prop(optional)] options: TooltipOptions,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] surface_class: String,
) -> impl IntoView {
    let close = options.show_close || options.dismiss == TooltipDismiss::CloseButton;
    let rich = content.is_some() || close;
    let (dismiss, timeout) = match options.dismiss {
        TooltipDismiss::Leave => ("leave", None),
        TooltipDismiss::After(ms) => ("after", Some(ms)),
        TooltipDismiss::CloseButton => ("close", None),
    };
    view! {
        <div class=format!("ak-tooltip-anchor {class}") data-ak-tooltip-anchor=""
            data-placement=options.placement.name() data-dismiss=dismiss data-timeout=timeout
            data-keep-hover=options.keep_open_on_hover.then_some("") data-open-on-click=options.open_on_click.then_some("")>
            <span class="ak-tooltip-trigger" data-ak-tooltip-trigger="">{children()}</span>
            <div id=id class=format!("ak-tooltip {surface_class}") data-ak-tooltip-surface=""
                role=if rich { "group" } else { "tooltip" } hidden>
                <div class="ak-tooltip-content">
                    {move || text.get()}
                    {content.map(|content| content())}
                </div>
                {close.then(|| view! {
                    <button class="ak-tooltip-close" type="button" data-ak-tooltip-close="" aria-label=options.close_label>
                        <span aria-hidden="true">"×"</span>
                    </button>
                })}
            </div>
        </div>
    }
}
