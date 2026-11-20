use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Notice, Section, Table, TableDensity, TableHeader,
    TableOptions, Tone,
};
use leptos::prelude::*;
use miiru_shared::{AppSettings, binds::Action};

use crate::binds::key_label;

#[component]
pub fn BindSettings(settings: RwSignal<AppSettings>) -> impl IntoView {
    let recording = RwSignal::new(Option::<(Action, usize)>::None);
    let error = RwSignal::new(Option::<String>::None);

    let table_opts = TableOptions {
        header: TableHeader::Tinted,
        density: TableDensity::Compact,
        striped: true,
        hover_rows: true,
        framed: true,
        ..Default::default()
    };

    view! {
        <Section
            title="Keyboard Shortcuts"
            description="Select any slot and press a key or key combination. Press Escape to cancel."
        >
            <div class="ak-stack">
                <div class="miiru-section-toolbar">
                    <Button
                        variant=ButtonVariant::Secondary
                        size=ButtonSize::Small
                        on_press=Callback::new(move |_| {
                            error.set(None);
                            recording.set(None);
                            settings.update(|s| s.binds.clear());
                        })
                    >
                        "Restore defaults"
                    </Button>
                </div>

                <Show when=move || error.get().is_some()>
                    <Notice tone=Tone::Warning announce=true>
                        {move || error.get().unwrap_or_default()}
                    </Notice>
                </Show>

                <Table
                    label="Player keyboard shortcuts"
                    options=table_opts
                    head=|| view! {
                        <tr>
                            <th scope="col">"Action"</th>
                            <th scope="col">"Primary"</th>
                            <th scope="col">"Secondary"</th>
                        </tr>
                    }
                >
                    {Action::ALL.iter().map(|&action| view! {
                        <tr>
                            <th scope="row">{action.label()}</th>
                            {(0..2).map(|slot| {
                                let target = (action, slot);
                                let value = Memo::new(move |_| {
                                    settings.with(|s| action.keys(&s.binds).get(slot).cloned().unwrap_or_default())
                                });
                                let active = Memo::new(move |_| recording.get() == Some(target));
                                view! {
                                    <td>
                                        <div class="ak-cluster">
                                            <span
                                                class="miiru-bind-capture"
                                                on:focusout=move |_| {
                                                    if active.get_untracked() {
                                                        recording.set(None);
                                                    }
                                                }
                                                on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                                                    if !active.get_untracked() {
                                                        return;
                                                    }
                                                    ev.prevent_default();
                                                    if ev.key() == "Escape" {
                                                        recording.set(None);
                                                        return;
                                                    }
                                                    let Some(key) = key_label(&ev) else {
                                                        return;
                                                    };
                                                    let conflict = settings.with_untracked(|s| {
                                                        Action::ALL.iter().copied().find(|other| {
                                                            other.keys(&s.binds).iter().enumerate().any(|(i, bind)| {
                                                                bind == &key && (*other, i) != (action, slot)
                                                            })
                                                        })
                                                    });
                                                    if let Some(other) = conflict {
                                                        error.set(Some(format!("{key} is already assigned to {}.", other.label())));
                                                        return;
                                                    }
                                                    settings.update(|s| {
                                                        let mut keys = action.keys(&s.binds);
                                                        keys.resize_with(keys.len().max(slot + 1), String::new);
                                                        keys[slot] = key;
                                                        keys.retain(|k| !k.is_empty());
                                                        s.binds.insert(action, keys);
                                                    });
                                                    recording.set(None);
                                                }
                                            >
                                                <Button
                                                    variant=ButtonVariant::Secondary
                                                    size=ButtonSize::Small
                                                    pressed=Signal::derive(move || active.get())
                                                    on_press=Callback::new(move |_| {
                                                        error.set(None);
                                                        recording.set(Some(target));
                                                    })
                                                >
                                                    {move || {
                                                        if active.get() {
                                                            "Press key…".to_string()
                                                        } else {
                                                            let label = value.get();
                                                            if label.is_empty() { "Unbound".to_string() } else { label }
                                                        }
                                                    }}
                                                </Button>
                                            </span>
                                            <Button
                                                variant=ButtonVariant::Ghost
                                                size=ButtonSize::Small
                                                accessible_label=format!("Clear shortcut {} for {}", slot + 1, action.label())
                                                disabled=Signal::derive(move || value.get().is_empty())
                                                on_press=Callback::new(move |_| {
                                                    error.set(None);
                                                    settings.update(|s| {
                                                        let mut keys = action.keys(&s.binds);
                                                        if slot < keys.len() {
                                                            keys.remove(slot);
                                                            s.binds.insert(action, keys);
                                                        }
                                                    });
                                                })
                                            >
                                                "Clear"
                                            </Button>
                                        </div>
                                    </td>
                                }
                            }).collect_view()}
                        </tr>
                    }).collect_view()}
                </Table>
            </div>
        </Section>
    }
}
