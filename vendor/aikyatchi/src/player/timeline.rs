use crate::player::format_player_time;
use leptos::prelude::*;

/// A chapter or section along [`PlayerTimeline`].
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineSegment {
    pub key: String,
    pub title: String,
    pub start: f64,
    pub end: f64,
    /// Applies subtle secondary theme tinting (e.g. intro, outro, or highlighted section).
    pub marked: bool,
}

impl TimelineSegment {
    pub fn new(key: impl Into<String>, title: impl Into<String>, start: f64, end: f64) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            start,
            end,
            marked: false,
        }
    }

    #[must_use]
    pub fn with_marked(mut self, marked: bool) -> Self {
        self.marked = marked;
        self
    }
}

/// A buffered media range in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BufferedRange {
    pub start: f64,
    pub end: f64,
}

impl BufferedRange {
    pub const fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }
}

/// Content shown in the floating hover preview popover on [`PlayerTimeline`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimelinePreview {
    pub time: f64,
    pub title: Option<String>,
    pub caption: Option<String>,
    pub thumbnail_url: Option<String>,
    pub thumbnail_alt: Option<String>,
}

impl TimelinePreview {
    pub fn new(time: f64) -> Self {
        Self {
            time,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    #[must_use]
    pub fn with_thumbnail(mut self, url: impl Into<String>) -> Self {
        self.thumbnail_url = Some(url.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NormalizedSegment {
    pub key: String,
    pub title: String,
    pub start: f64,
    pub end: f64,
    pub marked: bool,
    pub weight: f64,
}

pub(crate) fn normalize_segments(
    duration: f64,
    segments: &[TimelineSegment],
) -> Vec<NormalizedSegment> {
    if !duration.is_finite() || duration <= 0.0 {
        return vec![NormalizedSegment {
            key: "full".into(),
            title: String::new(),
            start: 0.0,
            end: 0.0,
            marked: false,
            weight: 1.0,
        }];
    }
    if segments.is_empty() {
        return vec![NormalizedSegment {
            key: "full".into(),
            title: String::new(),
            start: 0.0,
            end: duration,
            marked: false,
            weight: duration,
        }];
    }
    let mut cleaned: Vec<_> = segments
        .iter()
        .filter_map(|seg| {
            if !seg.start.is_finite() || !seg.end.is_finite() {
                return None;
            }
            let start = seg.start.clamp(0.0, duration);
            let end = seg.end.clamp(0.0, duration);
            (end > start + 1e-4).then(|| NormalizedSegment {
                key: seg.key.clone(),
                title: seg.title.clone(),
                start,
                end,
                marked: seg.marked,
                weight: end - start,
            })
        })
        .collect();
    if cleaned.is_empty() {
        return vec![NormalizedSegment {
            key: "full".into(),
            title: String::new(),
            start: 0.0,
            end: duration,
            marked: false,
            weight: duration,
        }];
    }
    cleaned.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out = Vec::with_capacity(cleaned.len() + 2);
    let mut cursor = 0.0;
    let mut gap_index = 0_usize;
    for mut seg in cleaned {
        if seg.start > cursor + 0.05 {
            out.push(NormalizedSegment {
                key: format!("__gap-{gap_index}"),
                title: String::new(),
                start: cursor,
                end: seg.start,
                marked: false,
                weight: seg.start - cursor,
            });
            gap_index += 1;
        } else if seg.start < cursor {
            seg.start = cursor;
        }
        if seg.end > seg.start + 1e-4 {
            seg.weight = seg.end - seg.start;
            cursor = seg.end;
            out.push(seg);
        }
    }
    if duration > cursor + 0.05 {
        out.push(NormalizedSegment {
            key: format!("__gap-{gap_index}"),
            title: String::new(),
            start: cursor,
            end: duration,
            marked: false,
            weight: duration - cursor,
        });
    }
    out
}

pub(crate) fn segment_buffer_slices(
    seg_start: f64,
    seg_end: f64,
    buffered: &[BufferedRange],
) -> Vec<(f64, f64)> {
    let span = seg_end - seg_start;
    if !span.is_finite() || span <= 0.0 {
        return Vec::new();
    }
    buffered
        .iter()
        .filter_map(|range| {
            if !range.start.is_finite() || !range.end.is_finite() {
                return None;
            }
            let start = range.start.max(seg_start).min(seg_end);
            let end = range.end.max(seg_start).min(seg_end);
            (end > start + 1e-4).then_some((
                (start - seg_start) / span * 100.0,
                (end - start) / span * 100.0,
            ))
        })
        .collect()
}

fn find_segment_title(segments: &[NormalizedSegment], time: f64) -> Option<String> {
    segments
        .iter()
        .find(|seg| time >= seg.start && time <= seg.end)
        .or_else(|| segments.last())
        .and_then(|seg| (!seg.title.is_empty()).then(|| seg.title.clone()))
}

/// Segmented media timeline scrubber with chapters, buffered ranges, hover preview popover,
/// and a dynamic thumb that morphs into a loading ring when buffering.
#[component]
pub fn PlayerTimeline(
    #[prop(into)] current_time: Signal<f64>,
    #[prop(into)] duration: Signal<f64>,
    #[prop(default = "Seek timeline".into(), into)] label: String,
    #[prop(optional, into)] segments: Signal<Vec<TimelineSegment>>,
    #[prop(optional, into)] buffered: Signal<Vec<BufferedRange>>,
    #[prop(optional, into)] buffering: Signal<bool>,
    /// Shows the floating time and chapter preview when pointing at the timeline.
    #[prop(default = true)]
    show_hover_preview: bool,
    #[prop(optional, into)] preview: Option<Signal<Option<TimelinePreview>>>,
    /// Optional custom thumbnail view rendered inside the floating hover preview popover.
    #[prop(optional, into)]
    preview_thumbnail: Option<ViewFn>,
    #[prop(optional)] on_seek: Option<Callback<f64>>,
    #[prop(optional)] on_hover: Option<Callback<Option<f64>>>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let hover_time = RwSignal::new(None::<f64>);

    let safe_duration = Memo::new(move |_| {
        let value = duration.get();
        if value.is_finite() && value > 0.0 {
            value
        } else {
            0.0
        }
    });

    let safe_time = Memo::new(move |_| {
        let value = current_time.get();
        let max = safe_duration.get();
        if value.is_finite() {
            value.clamp(0.0, max)
        } else {
            0.0
        }
    });

    let progress = Memo::new(move |_| {
        let max = safe_duration.get();
        if max > 0.0 {
            (safe_time.get() / max).clamp(0.0, 1.0)
        } else {
            0.0
        }
    });

    let normalized = Memo::new(move |_| {
        let dur = safe_duration.get();
        segments.with(|list| normalize_segments(dur, list))
    });

    let active_preview = Memo::new(move |_| {
        if let Some(custom) = preview.and_then(|sig| sig.get()) {
            let title = custom
                .title
                .or_else(|| normalized.with(|segs| find_segment_title(segs, custom.time)));
            return Some(TimelinePreview { title, ..custom });
        }
        hover_time.get().map(|time| {
            let title = normalized.with(|segs| find_segment_title(segs, time));
            TimelinePreview {
                time,
                title,
                caption: None,
                thumbnail_url: None,
                thumbnail_alt: None,
            }
        })
    });

    let preview_thumbnail = StoredValue::new(preview_thumbnail);

    view! {
        <div class=format!("ak-player-timeline {class}")
            data-ak-player-timeline=""
            data-duration=move || safe_duration.get().to_string()
            data-buffering=move || buffering.get().then_some("")
            data-disabled=move || disabled.get().then_some("")
            style:--ak-player-progress=move || format!("{:.6}", progress.get())>

            {show_hover_preview.then(|| view! {
                <div class="ak-player-preview" data-ak-player-preview="" aria-hidden="true">
                    {move || active_preview.get().map(|item| {
                        let custom_thumb = preview_thumbnail.with_value(|slot| slot.as_ref().map(|f| f.run()));
                        let has_thumb = custom_thumb.is_some() || item.thumbnail_url.is_some();
                        view! {
                            <div class="ak-player-preview-card" data-has-thumb=has_thumb.then_some("")>
                                {if let Some(node) = custom_thumb {
                                    Some(view! { <div class="ak-player-preview-thumb">{node}</div> }.into_any())
                                } else {
                                    item.thumbnail_url.map(|url| view! {
                                        <div class="ak-player-preview-thumb">
                                            <img src=url alt=item.thumbnail_alt.unwrap_or_default() />
                                        </div>
                                    }.into_any())
                                }}
                                <div class="ak-player-preview-body">
                                    <div class="ak-player-preview-meta">
                                        {item.title.map(|title| view! {
                                            <span class="ak-player-preview-title">{title}</span>
                                        })}
                                        <span class="ak-player-preview-time">{format_player_time(item.time)}</span>
                                    </div>
                                    {item.caption.map(|caption| view! {
                                        <p class="ak-player-preview-caption">{caption}</p>
                                    })}
                                </div>
                            </div>
                        }
                    })}
                </div>
            })}

            <div class="ak-player-timeline-hit" data-ak-player-track="">
                <input type="range" class="ak-player-timeline-input"
                    data-ak-player-scrubber=""
                    aria-label=label
                    aria-valuetext=move || format!(
                        "{} of {}",
                        format_player_time(safe_time.get()),
                        format_player_time(safe_duration.get())
                    )
                    min="0"
                    max=move || safe_duration.get().to_string()
                    step="any"
                    value=move || safe_time.get().to_string()
                    prop:value=move || safe_time.get().to_string()
                    disabled=move || disabled.get()
                    on:input:capture=move |event| {
                        if let Ok(value) = event_target_value(&event).parse::<f64>()
                            && value.is_finite()
                            && let Some(callback) = on_seek
                        {
                            callback.run(value.clamp(0.0, safe_duration.get()));
                        }
                    } />
                {(show_hover_preview || on_hover.is_some()).then(|| view! {
                    <input type="hidden" data-ak-player-hover-input=""
                        on:input:capture=move |event| {
                            let raw = event_target_value(&event);
                            let parsed = if raw.is_empty() {
                                None
                            } else {
                                raw.parse::<f64>()
                                    .ok()
                                    .filter(|v| v.is_finite())
                                    .map(|v| v.clamp(0.0, safe_duration.get()))
                            };
                            hover_time.set(parsed);
                            if let Some(callback) = on_hover {
                                callback.run(parsed);
                            }
                        } />
                })}

                <div class="ak-player-segments" data-side="before" aria-hidden="true">
                    {move || {
                        normalized.get().into_iter().enumerate().map(|(index, seg)| {
                            view! {
                                <div class="ak-player-segment"
                                    data-ak-segment-index=index.to_string()
                                    data-marked=seg.marked.then_some("")
                                    style:flex-grow=format!("{:.6}", seg.weight.max(0.001))>
                                    <div class="ak-player-segment-track">
                                        <span class="ak-player-segment-fill"></span>
                                    </div>
                                </div>
                            }
                        }).collect_view()
                    }}
                </div>

                <div class="ak-player-segments" data-side="after" aria-hidden="true">
                    {move || {
                        let segs = normalized.get();
                        let buf = buffered.get();
                        segs.into_iter().enumerate().map(|(index, seg)| {
                            let buffers = segment_buffer_slices(seg.start, seg.end, &buf);
                            view! {
                                <div class="ak-player-segment"
                                    data-ak-segment-index=index.to_string()
                                    data-marked=seg.marked.then_some("")
                                    style:flex-grow=format!("{:.6}", seg.weight.max(0.001))>
                                    <div class="ak-player-segment-track">
                                        {buffers.into_iter().map(|(left, width)| view! {
                                            <span class="ak-player-segment-buffer"
                                                style:inset-inline-start=format!("{left:.3}%")
                                                style:inline-size=format!("{width:.3}%")></span>
                                        }).collect_view()}
                                    </div>
                                </div>
                            }
                        }).collect_view()
                    }}
                </div>

                <div class="ak-player-thumb" aria-hidden="true">
                    <span class="ak-player-thumb-dot"></span>
                    <svg class="ak-player-thumb-ring" viewBox="0 0 24 24">
                        <circle class="ak-player-thumb-ring-track" cx="12" cy="12" r="9" stroke-width="2.5" />
                        <circle class="ak-player-thumb-ring-arc" cx="12" cy="12" r="9" stroke-width="2.5"
                            pathLength="100" stroke-dasharray="28 72" stroke-linecap="round" />
                    </svg>
                </div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_segments_and_fills_gaps() {
        let segs = vec![
            TimelineSegment::new("intro", "Intro", 15.0, 45.0).with_marked(true),
            TimelineSegment::new("outro", "Outro", 100.0, 120.0).with_marked(true),
        ];
        let result = normalize_segments(120.0, &segs);
        assert_eq!(result.len(), 4);
        assert_eq!(
            (result[0].start, result[0].end, result[0].marked),
            (0.0, 15.0, false)
        );
        assert_eq!(
            (result[1].start, result[1].end, result[1].marked),
            (15.0, 45.0, true)
        );
        assert_eq!(
            (result[2].start, result[2].end, result[2].marked),
            (45.0, 100.0, false)
        );
        assert_eq!(
            (result[3].start, result[3].end, result[3].marked),
            (100.0, 120.0, true)
        );
    }

    #[test]
    fn clips_buffered_ranges_inside_segments() {
        let buffered = vec![
            BufferedRange::new(0.0, 50.0),
            BufferedRange::new(60.0, 90.0),
        ];
        let slices = segment_buffer_slices(20.0, 70.0, &buffered);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].0 - 0.0).abs() < 1e-6);
        assert!((slices[0].1 - 60.0).abs() < 1e-6);
        assert!((slices[1].0 - 80.0).abs() < 1e-6);
        assert!((slices[1].1 - 20.0).abs() < 1e-6);
    }
}
