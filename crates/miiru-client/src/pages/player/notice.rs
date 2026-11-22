use aikyatchi::{PlayerNotificationState, PlayerNotificationStatus};
use leptos::prelude::*;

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

    pub fn notification_state(self) -> Option<PlayerNotificationState> {
        self.current.get().map(|(id, notice)| {
            let mut state = PlayerNotificationState::new(
                100_000 + id,
                PlayerNotificationStatus::Info,
                notice.message,
            )
            .with_auto_dismiss_ms(5000);
            if let Some(action) = notice.action {
                state = state.with_action("notice-action", action.label);
            }
            state
        })
    }

    pub fn trigger_action(self) {
        let cb = self
            .current
            .get_untracked()
            .and_then(|(_, notice)| notice.action.map(|a| a.callback));
        self.clear();
        if let Some(cb) = cb {
            cb.run(());
        }
    }
}
