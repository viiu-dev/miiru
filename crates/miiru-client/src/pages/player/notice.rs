use aikyatchi::{Button, ButtonSize, ButtonVariant, Notice as AkNotice, Tone};
use leptos::prelude::*;
use std::time::Duration;

#[derive(Clone)]
pub struct Notice {
    pub message: String,
    pub action: Option<NoticeAction>,
}

#[derive(Clone)]
pub struct NoticeAction {
    pub label: String,
    pub callback: Callback<()>,
}

#[derive(Clone, Copy)]
pub struct Notices {
    current: RwSignal<Option<(u64, Notice)>>,
    serial: RwSignal<u64>,
}

impl Notices {
    pub fn new() -> Self {
        Self {
            current: RwSignal::new(None),
            serial: RwSignal::new(0),
        }
    }

    pub fn show(self, notice: Notice) {
        let id = self.serial.get_untracked() + 1;
        self.serial.set(id);
        self.current.set(Some((id, notice)));
    }

    pub fn clear(self) {
        self.current.try_set(None);
    }
}

#[component]
pub fn PlayerNotice(notices: Notices) -> impl IntoView {
    Effect::new(move |_| {
        if notices.current.with(Option::is_some) {
            if let Ok(timer) =
                set_timeout_with_handle(move || notices.clear(), Duration::from_millis(5250))
            {
                on_cleanup(move || timer.clear());
            }
        }
    });
    view! {
        <div class="player-notice-region" aria-live="polite">
            <For each=move || notices.current.get().into_iter()
                key=|(id, _)| *id
                children=move |(_, notice)| view! {
                    <div class="player-notice-card">
                        <AkNotice tone=Tone::Info announce=true>
                            <div class="miiru-notice-body">
                                <span>{notice.message}</span>
                                {notice.action.map(|action| view! {
                                    <Button
                                        variant=ButtonVariant::Secondary
                                        size=ButtonSize::Small
                                        on_press=Callback::new(move |_| {
                                            notices.clear();
                                            action.callback.run(());
                                        })
                                    >
                                        {action.label}
                                    </Button>
                                })}
                            </div>
                        </AkNotice>
                        <div class="player-notice-timer" aria-hidden="true"></div>
                    </div>
                }
            />
        </div>
    }
}
