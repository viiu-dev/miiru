use leptos::prelude::*;
use miiru_shared::{AppSettings, binds::Action};

use crate::binds::key_label;

#[component]
pub fn BindSettings(settings: RwSignal<AppSettings>) -> impl IntoView {
    let recording = RwSignal::new(None::<(Action, usize)>);
    let error = RwSignal::new(None::<String>);
    view! {
        <section class="card">
            <div class="section-header">
                <h2>"Player binds"</h2>
                <button class="btn btn-secondary btn-sm" type="button" on:click=move |_| {
                    settings.update(|s| s.binds.clear());
                    error.set(None);
                    recording.set(None);
                }>"Restore defaults"</button>
            </div>
            <p class="page-subtitle">"Select a shortcut and press a key or key combination. Press Escape to cancel."</p>
            <Show when=move || error.get().is_some()>
                <p class="alert alert-warning" role="alert">{move || error.get().unwrap_or_default()}</p>
            </Show>
            <div class="bind-list">
                {Action::ALL.iter().map(|&action| view! {
                    <div class="bind-row">
                        <span>{action.label()}</span>
                        {(0..2).map(|slot| {
                            let value = Memo::new(move |_| settings.with(|s| action.keys(&s.binds).get(slot).cloned().unwrap_or_default()));
                            view! {
                                <div class="bind-slot">
                                    <button type="button" class="btn btn-secondary btn-sm"
                                        aria-label=format!("Change shortcut {} for {}", slot + 1, action.label())
                                        on:click=move |_| {
                                            error.set(None);
                                            recording.set(Some((action, slot)));
                                        }
                                        on:blur=move |_| {
                                            if recording.get_untracked() == Some((action, slot)) {
                                                recording.set(None);
                                            }
                                        }
                                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                                            if recording.get_untracked() != Some((action, slot)) || ev.is_composing() {
                                                return;
                                            }
                                            ev.prevent_default();
                                            ev.stop_propagation();
                                            if ev.key() == "Escape" {
                                                recording.set(None);
                                                return;
                                            }
                                            let Some(key) = key_label(&ev) else { return; };
                                            let conflict = settings.with_untracked(|s| {
                                                Action::ALL.iter().copied().find(|other| {
                                                    other.keys(&s.binds).iter().enumerate().any(|(i, bind)| {
                                                        bind == &key && (*other, i) != (action, slot)
                                                    })
                                                })
                                            });
                                            if let Some(other) = conflict {
                                                error.set(Some(format!("{key} is assigned to {}.", other.label())));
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
                                            error.set(None);
                                        }
                                    >{move || {
                                        if recording.get() == Some((action, slot)) { "Press a key…".into() }
                                        else if value.get().is_empty() { "Set shortcut".into() }
                                        else { value.get() }
                                    }}</button>
                                    <button type="button" class="btn btn-ghost btn-sm"
                                        aria-label=format!("Clear shortcut {} for {}", slot + 1, action.label())
                                        disabled=move || value.get().is_empty()
                                        on:click=move |_| {
                                            settings.update(|s| {
                                                let mut keys = action.keys(&s.binds);
                                                if slot < keys.len() {
                                                    keys.remove(slot);
                                                    s.binds.insert(action, keys);
                                                }
                                            });
                                            error.set(None);
                                        }
                                    >"×"</button>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }).collect_view()}
            </div>
        </section>
    }
}
