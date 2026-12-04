use leptos::prelude::*;

/// Configuration for a native GET search form and its optional browser history.
#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub name: String,
    pub placeholder: String,
    pub submit_label: String,
    pub recents_label: String,
    pub remove_label: String,
    /// Set a key to persist recents in local storage. An empty key keeps them in memory.
    pub storage_key: String,
    /// Set to zero to disable recents.
    pub max_recents: usize,
    pub max_length: u32,
    /// CSS length, percentage or expression.
    pub max_width: String,
    /// CSS backdrop filter applied to the idle input.
    pub backdrop_filter: Option<String>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            name: "q".into(),
            placeholder: "Search".into(),
            submit_label: "Search".into(),
            recents_label: "Recent searches".into(),
            remove_label: "Remove search for".into(),
            storage_key: String::new(),
            max_recents: 7,
            max_length: 120,
            max_width: "32rem".into(),
            backdrop_filter: None,
        }
    }
}

/// A search field with collapsible recent queries. The host owns form submission and results.
#[component]
pub fn SearchInput(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(into)] action: String,
    #[prop(optional, into)] value: Signal<String>,
    #[prop(optional)] options: SearchOptions,
    #[prop(optional)] on_search: Option<Callback<String>>,
    #[prop(optional)] icon: Option<Children>,
    #[prop(optional)] fields: Option<Children>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let recents_id = format!("{id}-recents");
    let heading_id = format!("{id}-recents-label");
    let input = NodeRef::<leptos::html::Input>::new();
    let submit = move |event: leptos::ev::SubmitEvent| {
        if let (Some(callback), Some(input)) = (on_search, input.get()) {
            event.prevent_default();
            let query = input.value();
            let query = query.trim();
            if !query.is_empty() {
                callback.run(query.to_owned());
            }
        }
    };
    view! {
        <form on:submit=submit class=format!("ak-search {class}") role="search" aria-label=label.clone()
            action=action method="get" data-ak-search="" data-storage-key=options.storage_key
            data-max-recents=options.max_recents data-remove-label=options.remove_label
            style:--ak-search-max-width=options.max_width style:--ak-search-filter=options.backdrop_filter>
            <div class="ak-search-field">
                <label class="ak-visually-hidden" for=id.clone()>{label.clone()}</label>
                <button type="submit" aria-label=options.submit_label>
                    {icon.map(|icon| icon()).unwrap_or_else(|| view! {
                        <svg aria-hidden="true" viewBox="0 0 24 24" width="20" height="20"
                            fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
                            <circle cx="10.5" cy="10.5" r="6.5" /><path d="m16 16 4 4" />
                        </svg>
                    }.into_any())}
                </button>
                <input node_ref=input id=id name=options.name type="search" value=move || value.get() prop:value=move || value.get()
                    placeholder=options.placeholder maxlength=options.max_length.max(1) required
                    autocomplete="off" autocapitalize="none" spellcheck="false" enterkeyhint="search"
                    data-ak-search-query="" />
            </div>
            {fields.map(|fields| fields())}
            {(options.max_recents > 0).then(|| view! {
                <div class="ak-search-history" id=recents_id data-ak-search-history="" inert>
                    <div class="ak-search-recents">
                        <p id=heading_id.clone()>{options.recents_label}</p>
                        <ul aria-labelledby=heading_id data-ak-owned=""></ul>
                    </div>
                </div>
            })}
        </form>
    }
}
