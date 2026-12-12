use std::time::Duration;

use aikyatchi::{Button, ButtonSize, ButtonVariant, CollectionDialog, PickerItem, SegmentedPicker};
use leptos::{html, prelude::*};
use wasm_bindgen::JsCast;

const QUICK_SETTINGS_FADE: Duration = Duration::from_millis(200);

#[component]
pub(super) fn PlayerDialog(
    title: &'static str,
    on_close: Callback<()>,
    #[prop(optional, into)] open: Option<Signal<bool>>,
    children: Children,
) -> impl IntoView {
    let wrapper = NodeRef::<html::Div>::new();
    if let Some(open) = open {
        // Close natively so focus is restored while CSS fades the top layer.
        Effect::new(move |_| {
            let open = open.get();
            if let Some(dialog) = wrapper
                .get()
                .and_then(|wrapper| wrapper.first_element_child())
                .and_then(|dialog| dialog.dyn_into::<web_sys::HtmlDialogElement>().ok())
            {
                if open && !dialog.open() {
                    let _ = dialog.show_modal();
                } else if !open && dialog.open() {
                    dialog.close();
                }
            }
        });
    }
    view! {
        // Let MediaPlayer recognize the open dialog while the native element handles focus and dismissal.
        <div class="player-dialog"
            node_ref=wrapper
            data-ak-player-modal=""
            data-open=move || open.is_none_or(|open| open.get()).then_some("")
            data-fade=open.map(|_| "")
            style:--player-dialog-fade=open.map(|_| format!("{}ms", QUICK_SETTINGS_FADE.as_millis()))
        >
            <CollectionDialog label=title on_close=on_close>
                <header class="player-dialog-header">
                    <h2>{title}</h2>
                    <Button
                        variant=ButtonVariant::Ghost
                        size=ButtonSize::Small
                        on_press=Callback::new(move |_| on_close.run(()))
                    >
                        "Close"
                    </Button>
                </header>
                <div class="player-dialog-body">{children()}</div>
            </CollectionDialog>
        </div>
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum QuickSettingsTab {
    #[default]
    Subtitles,
    Statistics,
}

#[component]
pub(super) fn PlayerQuickSettings(
    #[prop(into)] open: Signal<bool>,
    tab: RwSignal<QuickSettingsTab>,
    #[prop(into)] subtitles: ViewFn,
    #[prop(into)] statistics: ViewFn,
    on_close: Callback<()>,
) -> impl IntoView {
    view! {
        <AnimatedShow
            when=open
            hide_delay={QUICK_SETTINGS_FADE + Duration::from_millis(32)}
        >
            {
                let subtitles = subtitles.clone();
                let statistics = statistics.clone();
                view! {
                    <PlayerDialog title="Quick settings" on_close=on_close open=open>
                        <div class="ak-stack">
                            <SegmentedPicker
                                name="player-quick-settings"
                                label="Quick settings section"
                                size=ButtonSize::Small
                                items=vec![
                                    PickerItem::new("subtitles", "Subtitles"),
                                    PickerItem::new("statistics", "Statistics"),
                                ]
                                selected=Signal::derive(move || match tab.get() {
                                    QuickSettingsTab::Subtitles => "subtitles".to_string(),
                                    QuickSettingsTab::Statistics => "statistics".to_string(),
                                })
                                on_change=Callback::new(move |selected: String| {
                                    tab.set(match selected.as_str() {
                                        "statistics" => QuickSettingsTab::Statistics,
                                        _ => QuickSettingsTab::Subtitles,
                                    });
                                })
                            />
                            <div hidden=move || tab.get() != QuickSettingsTab::Subtitles>
                                {subtitles.run()}
                            </div>
                            <Show when=move || tab.get() == QuickSettingsTab::Statistics>
                                {statistics.run()}
                            </Show>
                        </div>
                    </PlayerDialog>
                }
            }
        </AnimatedShow>
    }
}
