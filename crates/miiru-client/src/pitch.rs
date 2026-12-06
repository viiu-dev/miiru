use leptos::prelude::*;
use miiru_shared::pitch::{PitchEntry, pitch_mora_levels};

#[component]
pub fn PitchTag(entry: PitchEntry, #[prop(optional)] show_line: bool) -> impl IntoView {
    let label = format!("{} [{}]", entry.pattern.jp_label(), entry.downstep);
    let title = format!("{} · {}", entry.reading, label);
    let levels = if show_line {
        Some(pitch_mora_levels(&entry.reading, entry.downstep))
    } else {
        None
    };

    view! {
        <span class="miiru-pitch-tag" title=title>
            {levels.map(|morae| view! {
                <span class="miiru-pitch-line" lang="ja" aria-hidden="true">
                    {morae.into_iter().map(|(mora, high, drop)| {
                        view! {
                            <span
                                class="miiru-pitch-mora"
                                class:is-high=high
                                class:is-drop=drop
                            >
                                {mora}
                            </span>
                        }
                    }).collect_view()}
                </span>
            })}
            <span class="miiru-pitch-label">{label}</span>
        </span>
    }
}
