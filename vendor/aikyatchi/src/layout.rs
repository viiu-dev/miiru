use leptos::html;
use leptos::prelude::*;

#[component]
pub fn Reveal(#[prop(into)] open: Signal<bool>, children: Children) -> impl IntoView {
    view! { <div class="ak-reveal" hidden=move || !open.get() data-open=move || open.get().then_some("") inert=move || !open.get()>
        <div>{children()}</div>
    </div> }
}

#[component]
pub fn PanelGrid(
    children: Children,
    #[prop(default = 14)] min_rem: u16,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! { <div class=format!("ak-panel-grid {class}") style:--ak-panel-min=format!("{}rem", min_rem.max(1))>{children()}</div> }
}

#[component]
pub fn PreferenceGroup(#[prop(into)] label: String, children: Children) -> impl IntoView {
    view! { <fieldset class="ak-preference-group"><legend>{label}</legend>{children()}</fieldset> }
}

#[component]
pub fn MediaShelf(
    children: Children,
    #[prop(default = 22)] card_rem: u16,
    #[prop(default = 38)] max_rem: u16,
) -> impl IntoView {
    view! { <div class="ak-media-shelf" style:--ak-card-basis=format!("{}rem",card_rem.max(1))
    style:--ak-card-max=format!("{}rem", max_rem.max(card_rem))>{children()}</div> }
}

#[component]
pub fn ActionList(
    #[prop(into)] label: String,
    children: Children,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! { <ul class=format!("ak-action-list {class}") aria-label=label>{children()}</ul> }
}

#[component]
pub fn FilterMenu(#[prop(into)] label: String, children: Children) -> impl IntoView {
    view! { <details class="ak-filter-menu"><summary>{label}</summary><div>{children()}</div></details> }
}

#[component]
pub fn GoalProgress(
    #[prop(into)] label: String,
    current: f64,
    target: f64,
    #[prop(into)] reading: String,
    #[prop(optional_no_strip)] remaining: Option<String>,
) -> impl IntoView {
    view! { <div class="ak-goal-progress"><b>{label.clone()}</b><span>{reading}</span>
        <progress aria-label=label max=target value=current.max(0.0).min(target) />
        {remaining.map(|text| view! { <small>{text}</small> })}
    </div> }
}

#[component]
pub fn CollectionDialog(
    #[prop(into)] label: String,
    on_close: Callback<()>,
    children: Children,
) -> impl IntoView {
    let element = NodeRef::<html::Dialog>::new();
    Effect::new(move |_| {
        if let Some(dialog) = element.get() {
            let _ = dialog.show_modal();
        }
    });
    view! { <dialog node_ref=element class="ak-collection-dialog" aria-label=label
    on:cancel=move |_: leptos::ev::Event| on_close.run(())
    on:click=move |event| { if event.target() == event.current_target() { on_close.run(()); } }>
    <div>{children()}</div></dialog> }
}

#[component]
pub fn MotionRegion(
    #[prop(into)] state: Signal<String>,
    children: Children,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    view! { <div class=class data-ak-motion=move || state.get()>{children()}</div> }
}

#[component]
pub fn TrendCard(
    #[prop(into)] title: String,
    #[prop(optional, into)] description: Option<String>,
    #[prop(optional)] controls: Option<Children>,
    #[prop(optional)] summary: Option<Children>,
    children: Children,
) -> impl IntoView {
    view! { <section class="ak-section ak-trend-card">
        <header><div><h2>{title}</h2>{description.map(|text| view! { <p>{text}</p> })}</div>{controls.map(|content|content())}</header>
        {summary.map(|content|view! { <div class="ak-trend-summary">{content()}</div> })}
        {children()}
    </section> }
}

#[component]
pub fn ChoiceTile(
    #[prop(into)] name: String,
    #[prop(into)] value: String,
    #[prop(into)] label: String,
    #[prop(optional, into)] unit: String,
    #[prop(into)] checked: Signal<bool>,
    on_select: Callback<()>,
    children: Children,
) -> impl IntoView {
    view! { <label class="ak-choice-tile">
        <input type="radio" name=name value=value checked=move || checked.get() prop:checked=move || checked.get()
            on:change=move |_| on_select.run(()) />
        <span aria-hidden="true">{children()}</span><span>{label}<small>{unit}</small></span>
    </label> }
}

#[component]
pub fn MilestoneCard(
    #[prop(into)] label: String,
    #[prop(into)] estimate: Signal<String>,
    #[prop(into)] complete: Signal<bool>,
    #[prop(into)] upcoming: Signal<bool>,
    children: Children,
) -> impl IntoView {
    view! { <li class="ak-milestone-card" data-next=move || upcoming.get().then_some("") data-complete=move || complete.get().then_some("")>
        <strong>{label}</strong><span data-ak-motion=move || estimate.get()>{move || estimate.get()}</span>{children()}
    </li> }
}
