//! Audio-only practice. Never seek the episode video, change subtitle settings,
//! or start another stream: the player already knows this episode's media URL.
use std::time::Duration;

use aikyatchi::{Button, ButtonSize, ButtonVariant};
use leptos::{html, prelude::*};
use miiru_shared::BookmarkedCueRecord;
use wasm_bindgen_futures::JsFuture;

use crate::{icons::IconVolume2, pages::home::format_duration_sec};

struct Line {
    start: f64,
    end: f64,
    text: String,
}

fn lines(bookmarks: &[BookmarkedCueRecord], duration: f64) -> Vec<Line> {
    let mut lines: Vec<_> = bookmarks
        .iter()
        .filter_map(|b| {
            let start = b.start_ms as f64 / 1000.0;
            let end = (b.end_ms as f64 / 1000.0).min(duration);
            (start < end && !b.sentence.trim().is_empty()).then(|| Line {
                start,
                end,
                text: b.sentence.clone(),
            })
        })
        .collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    lines
}

#[component]
pub(super) fn ListenAgain(
    video: NodeRef<html::Video>,
    bookmarks: Memo<Vec<BookmarkedCueRecord>>,
    source: Memo<String>,
    enabled: Signal<bool>,
    open: RwSignal<bool>,
    playing: RwSignal<bool>,
) -> impl IntoView {
    let dialog = NodeRef::<html::Dialog>::new();
    let audio = NodeRef::<html::Audio>::new();
    let queue = RwSignal::new(Vec::<Line>::new());
    let index = RwSignal::new(0usize);
    let revealed = RwSignal::new(false);
    let failed = RwSignal::new(false);
    let clip_playing = RwSignal::new(false);
    let muted = RwSignal::new(false);
    let resume = StoredValue::new(false);
    let episode = StoredValue::new(String::new());
    let attempt = StoredValue::new(0u64);
    let empty = move || queue.with(Vec::is_empty);
    let last = move || index.get() + 1 >= queue.with(Vec::len);

    let release = move || {
        if let Some(a) = audio.try_get_untracked().flatten() {
            let _ = a.pause();
            let _ = a.remove_attribute("src");
            a.load();
        }
    };
    on_cleanup(release);

    let play = move || {
        let Some(a) = audio.get_untracked() else {
            return;
        };
        muted.set(false);
        let Some((start, end)) = queue.with_untracked(|lines| {
            lines
                .get(index.get_untracked())
                .map(|line| (line.start, line.end))
        }) else {
            return;
        };
        let id = attempt.get_value() + 1;
        attempt.set_value(id);
        let retry = failed.get_untracked();
        failed.set(false);
        let url = format!("{}#t={start},{end}", episode.get_value());
        if a.get_attribute("src").as_deref() != Some(&url) || retry {
            a.set_src(&url);
        }
        a.set_current_time(start);
        let result = a.play();
        leptos::task::spawn_local(async move {
            let rejected = match result {
                Ok(promise) => JsFuture::from(promise).await.is_err(),
                Err(_) => true,
            };
            // Next, Replay and closing the dialog may cancel a pending play().
            if rejected && attempt.try_get_value() == Some(id) {
                failed.try_set(true);
            }
        });
    };

    // Media-fragment end times are not supported everywhere, and timeupdate
    // alone can spill a quarter-second into the next sentence.
    Effect::new(move |_| {
        if !open.get() || !clip_playing.get() {
            return;
        }
        let Some(end) = queue.with(|lines| lines.get(index.get()).map(|line| line.end)) else {
            return;
        };
        if let Ok(interval) = set_interval_with_handle(
            move || {
                if let Some(a) = audio.try_get_untracked().flatten()
                    && !a.paused()
                    && !a.seeking()
                    && a.current_time() >= end
                {
                    let _ = a.pause();
                }
            },
            Duration::from_millis(16),
        ) {
            on_cleanup(move || interval.clear());
        }
    });

    // Changing source, leaving the player, or resuming via an external media
    // control cancels practice. Only a deliberate close can resume playback.
    Effect::new(move |_| {
        if open.get()
            && (!enabled.get()
                || source.get() != episode.get_value()
                || (!empty() && playing.get() && video.get().is_some_and(|v| !v.paused())))
        {
            resume.set_value(false);
            release();
            if let Some(d) = dialog.get_untracked() {
                d.close();
            }
        }
    });

    let launch = Callback::new(move |_| {
        let (Some(d), Some(v), Some(a)) = (
            dialog.get_untracked(),
            video.get_untracked(),
            audio.get_untracked(),
        ) else {
            return;
        };
        if !enabled.get_untracked() || open.get_untracked() || d.show_modal().is_err() {
            return;
        }
        let items = bookmarks.with_untracked(|bookmarks| lines(bookmarks, v.duration()));
        episode.set_value(source.get_untracked());
        resume.set_value(!items.is_empty() && !v.paused());
        index.set(0);
        revealed.set(false);
        failed.set(false);
        queue.set(items);
        open.set(true);
        if !queue.with_untracked(Vec::is_empty) {
            let _ = v.pause();
            muted.set(v.muted() || v.volume() == 0.0);
            a.set_volume(if v.volume() > 0.0 { v.volume() } else { 0.5 });
            if !muted.get_untracked() {
                play();
            }
        }
    });
    let finish = move |_| {
        if !open.get_untracked() {
            return;
        }
        attempt.update_value(|id| *id += 1);
        release();
        open.set(false);
        queue.set(Vec::new());
        if resume.get_value()
            && enabled.get_untracked()
            && source.get_untracked() == episode.get_value()
            && let Some(v) = video.get_untracked()
            && v.paused()
            && !v.ended()
            && let Ok(promise) = v.play()
        {
            leptos::task::spawn_local(async move {
                // Browser autoplay policy may require the user to press Play again.
                let _ = JsFuture::from(promise).await;
            });
        }
    };
    let close = move || {
        if let Some(d) = dialog.get_untracked() {
            d.close();
        }
    };

    view! {
        <Button class="miiru-listen-trigger" size=ButtonSize::Small variant=ButtonVariant::Ghost
            attr:aria-haspopup="dialog" disabled=Signal::derive(move || !enabled.get() || source.with(String::is_empty))
            on_press=launch>
            <IconVolume2 size=14 />
            <span>"Listen Again"</span>
        </Button>
        <dialog class="ak-collection-dialog miiru-listen" node_ref=dialog
            aria-labelledby="miiru-listen-title" on:close=finish>
            <header class="player-dialog-header">
                <h2 id="miiru-listen-title">"Listen Again"</h2>
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost
                    on_press=Callback::new(move |_| close())>"Close"</Button>
            </header>
            <audio node_ref=audio preload="none"
                on:playing=move |_| clip_playing.set(true)
                on:pause=move |_| clip_playing.set(false)
                on:ended=move |_| clip_playing.set(false)
                on:emptied=move |_| clip_playing.set(false)
            ></audio>
            <div class="player-dialog-body ak-stack">
                <Show when=move || !empty() fallback=move || view! {
                    <p class="miiru-study-empty">"No saved lines for this episode. Use Bookmark Cue while watching to save one."</p>
                }>
                    <small class="miiru-cue-position" aria-live="polite">
                        {move || queue.with(|q| {
                            let i = index.get();
                            q.get(i).map(|line| format!(
                                "Line {} of {} · {}", i + 1, q.len(), format_duration_sec(line.start)
                            ))
                        })}
                    </small>
                    <p class="miiru-listen-line" aria-live="polite" lang=move || revealed.get().then_some("ja")>
                        {move || if revealed.get() {
                            queue.with(|q| q.get(index.get()).map(|line| line.text.clone()))
                        } else {
                            Some("Listen first. What did you hear?".to_string())
                        }}
                    </p>
                    <Show when=move || failed.get()>
                        <small role="alert">"Couldn’t play this line. Try Replay or move on."</small>
                    </Show>
                    <div class="ak-cluster">
                        <Button variant=ButtonVariant::Secondary on_press=Callback::new(move |_| play())>
                            {move || if muted.get() { "Play with sound" } else { "Replay" }}
                        </Button>
                        <Button variant=ButtonVariant::Primary on_press=Callback::new(move |_| revealed.update(|shown| *shown = !*shown))>
                            {move || if revealed.get() { "Hide Japanese" } else { "Reveal Japanese" }}
                        </Button>
                        <Button variant=ButtonVariant::Secondary on_press=Callback::new(move |_| {
                            if index.get_untracked() + 1 >= queue.with_untracked(Vec::len) {
                                close();
                            } else {
                                revealed.set(false);
                                index.update(|i| *i += 1);
                                if !muted.get_untracked() { play(); }
                            }
                        })>{move || if last() { "Finish" } else { "Next" }}</Button>
                    </div>
                </Show>
            </div>
        </dialog>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bookmark(start_ms: u64, end_ms: u64, text: &str) -> BookmarkedCueRecord {
        BookmarkedCueRecord {
            start_ms,
            end_ms,
            sentence: text.to_owned(),
            secondary_text: Some("translation".into()),
            timestamp_ms: start_ms + 50,
            id: 1,
            anime_key: String::new(),
            anime_title: String::new(),
            info_hash: String::new(),
            torrent_title: String::new(),
            file_id: 1,
            file_name: String::new(),
            episode_number: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn cue_bounds_not_bookmark_click_time_drive_order_and_end() {
        let items = lines(
            &[
                bookmark(15_000, 19_000, "終わり"),
                bookmark(2_500, 3_750, "始まり"),
            ],
            17.5,
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].text, "始まり");
        assert_eq!((items[0].start, items[0].end), (2.5, 3.75));
        assert_eq!((items[1].start, items[1].end), (15.0, 17.5));
    }

    #[test]
    fn invalid_or_unavailable_lines_do_not_start_practice() {
        let items = lines(
            &[
                bookmark(1, 2, "  "),
                bookmark(5, 4, "逆"),
                bookmark(10_000, 11_000, "範囲外"),
            ],
            10.0,
        );
        assert!(items.is_empty());
    }
}
